//! `insider_trades`: Forms 3, 4 and 5 through edgartools
//! ([`crate::Edgar::ownership`]), a row per Table I or II line with its
//! `kind`, `value` and `pct_holdings_change` ([`insider_trades_rows`]). The
//! kernel computes `cluster`, `return_since`, the words and the `summary`
//! after the read's cut.

use std::collections::HashMap;

use crate::{Filing, Who};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{insider_trades::Row, knowable};
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::filings::{holdings_change, insider_kind, sifted, untitled_role};

use super::Edgar;
use super::filings::{indexed, latest_indexed, latest_of};
use super::fundamentals::date;
use super::raw::{INSIDER_TRADES_FORMAT, Need, Pages, Step, failed, fetch_page};
use taji_plugin::Cx;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;

/// The ownership forms a symbol's or an insider's read takes.
const FORMS: [&str; 6] = ["3", "4", "5", "3/A", "4/A", "5/A"];

/// New filings one read parses at most; the rest wait for the next read.
const CAP: usize = 200;

/// A symbol's or an insider's default span, and the feed's default count.
const DEFAULT_DAYS: i64 = 365;
const DEFAULT_FEED: usize = 100;

/// A stored answer is reused this long ([`products`]' `Filings` bound), so the
/// rest of a capped read is asked after it.
const REUSE_S: i64 = 300;

/// `at`'s New York date.
fn new_york_day(at: i64) -> Option<NaiveDate> {
    let d = jiff::Timestamp::from_second(at)
        .ok()?
        .in_tz("America/New_York")
        .ok()?
        .date();
    NaiveDate::from_ymd_opt(
        i32::from(d.year()),
        u32::from(d.month().unsigned_abs()),
        u32::from(d.day().unsigned_abs()),
    )
}

/// `ask` as a body of `filings`, each [`crate::Edgar::ownership`]'s
/// values, newest first: `symbol`'s forms in `[from, to)` (default the last
/// 365 days), else the `insider` CIK's across issuers, else the market's
/// newest `limit` Form 4s (default 100). A filing the ask's previous answer
/// holds is not read again; past [`CAP`] new ones, or behind a rate limit
/// after some landed, the body answers those with `rest_after`.
pub(super) async fn raw(
    source: &Edgar,
    cx: &Cx,
    ask: &Unit,
    symbol: Option<&str>,
) -> Result<Raw, VendorError> {
    let now = taji_plugin::clock::now().as_second();
    let mut pages = Pages::new(now);
    match who_of(ask, symbol)? {
        None => {
            let limit = most(ask, DEFAULT_FEED);
            latest_indexed(source, cx, &mut pages, &["4"], limit, ask.to).await?;
        }
        Some(who) => indexed(source, cx, &mut pages, &who, ask.to).await?,
    }
    let held: HashMap<String, Value> = cx
        .newest(ask, i64::MAX)
        .and_then(|(_, body)| body["filings"].as_array().cloned())
        .into_iter()
        .flatten()
        .filter_map(|f| Some((f["accession"].as_str()?.to_string(), f)))
        .collect();
    let (mut parsed, mut fetched) = (0, 0);
    while let Step::Need(need) = assemble(&pages, ask, symbol)? {
        let Need::Ownership(filing) = &*need else {
            return Err(VendorError::Vendor(
                "edgar: insider_trades needs filings".into(),
            ));
        };
        if let Some(f) = held.get(&filing.accession) {
            pages.held(&filing.accession, f)?;
            parsed += 1;
            continue;
        }
        if fetched == CAP {
            pages.joined(REST_AFTER, json!(now + REUSE_S))?;
            continue;
        }
        fetched += 1;
        match fetch_page(source, cx, &mut pages, &need).await {
            Ok(()) => parsed += 1,
            Err(VendorError::RateLimited { retry_after_ms }) if parsed > 0 => {
                let wait = i64::try_from(retry_after_ms.div_ceil(1000)).unwrap_or(i64::MAX);
                pages.joined(REST_AFTER, json!(now + wait))?;
            }
            Err(e @ VendorError::RateLimited { .. }) => return Err(e),
            Err(why) => {
                log::warn!("edgar: {} unread ({why})", filing.accession);
                pages.failed(&filing.accession)?;
            }
        }
    }
    let market = who_of(ask, symbol)?.is_none();
    pages.narrow(|all| of_ask(all, ask, market, now))?;
    Ok(pages.into_raw(INSIDER_TRADES_FORMAT))
}

/// The page `rest_after` rides on.
const REST_AFTER: &str = "rest_after";

/// Whose filings `ask` reads: `symbol`'s, else the `insider`'s; `None` for
/// the market's newest.
fn who_of(ask: &Unit, symbol: Option<&str>) -> Result<Option<Who>, VendorError> {
    let insider = match ask.words.get("insider") {
        Some(cik) => Some(
            cik.trim()
                .parse::<u64>()
                .map_err(|_| VendorError::Ask(format!("insider is a CIK in digits: {cik}")))?,
        ),
        None => None,
    };
    Ok(match (symbol, insider) {
        (None, None) => None,
        (Some(symbol), _) => Some(Who::Symbol(symbol.to_string())),
        (None, Some(cik)) => Some(Who::Cik(cik)),
    })
}

/// The body of `ask`'s pages: a filing each [`crate::Edgar::ownership`]
/// page holds, in the index's order, and the instant a read cut short by a
/// cap or a rate limit holds the rest of them back until.
pub(super) fn assemble(
    pages: &Pages,
    ask: &Unit,
    symbol: Option<&str>,
) -> Result<Step, VendorError> {
    let market = who_of(ask, symbol)?.is_none();
    let filings = of_ask(pages.filings()?, ask, market, pages.at());
    let rest_after = pages.lookup(REST_AFTER).cloned().unwrap_or(Value::Null);
    let mut parsed = Vec::new();
    for filing in &filings {
        match pages.item(&filing.accession) {
            Some(page) if failed(page) => {}
            Some(page) => parsed.push(page.clone()),
            None if !rest_after.is_null() => break,
            None => return Ok(Step::Need(Box::new(Need::Ownership(filing.clone())))),
        }
    }
    Ok(Step::Done(
        json!({ "symbol": symbol, "filings": parsed, "rest_after": rest_after }),
    ))
}

/// The most filings `ask` reads: its `limit`, a filing holding a trade or more,
/// but no fewer than the `usual` where the kernel has yet to keep their trades.
fn most(ask: &Unit, usual: usize) -> usize {
    match ask.limit {
        Some(limit) if sifted(ask) => limit.max(usual),
        limit => limit.unwrap_or(usual),
    }
}

/// The filings of `all` that `ask` reads at `at`: the `market`'s newest, else
/// a filer's in the span.
fn of_ask(all: Vec<Filing>, ask: &Unit, market: bool, at: i64) -> Vec<Filing> {
    if market {
        return latest_of(all, most(ask, DEFAULT_FEED), ask.to);
    }
    let to = ask.to.unwrap_or(at);
    let from = ask.from.unwrap_or(to - DEFAULT_DAYS * 86_400);
    let (first, last) = (new_york_day(from), new_york_day(to));
    all.into_iter()
        .filter(|f| FORMS.contains(&f.form.as_str()))
        .filter(|f| {
            let filed = date(&json!(f.filed));
            filed >= first && filed <= last
        })
        .take(most(ask, usize::MAX))
        .collect()
}

/// The `insider_trades` rows `raw` (a [`read`] body) holds, a row per line,
/// knowable at its filing's header acceptance, else the end of its filing
/// date, else `first_seen`. `shares` and `value` are signed, a disposal
/// negative.
pub(crate) fn insider_trades_rows(raw: &Value, first_seen: i64) -> Vec<Row> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let decimal = |v: &Value| v.as_str().and_then(|s| s.parse::<Decimal>().ok());
    let asked = text(&raw["symbol"]);
    let mut rows = Vec::new();
    for f in raw["filings"].as_array().into_iter().flatten() {
        let (Some(accession), Some(issuer_cik), Some(form)) = (
            text(&f["accession"]),
            text(&f["issuer_cik"]),
            text(&f["form"]),
        ) else {
            continue;
        };
        let filed = date(&f["filed"]);
        let accepted = f["accepted"].as_str().and_then(crate::accepted_utc);
        let owner = &f["owner"];
        let flag = |name: &str| owner[name].as_bool();
        let role = text(&owner["title"])
            .unwrap_or_else(|| untitled_role(flag("director"), flag("ten_percent")).to_string());
        let lines = f["lines"].as_array().into_iter().flatten();
        for (line, l) in (1..).zip(lines) {
            let code = text(&l["code"]).unwrap_or_default();
            let disposed = l["acquired_disposed"].as_str() == Some("D");
            let shares = decimal(&l["shares"]).map(|s| if disposed { -s } else { s });
            let price = decimal(&l["price"]);
            let owned_after = decimal(&l["owned_after"]);
            rows.push(Row {
                accession: accession.clone(),
                line,
                issuer_cik: issuer_cik.clone(),
                issuer_name: text(&f["issuer_name"]),
                symbol: asked
                    .clone()
                    .or_else(|| text(&f["symbol"]).map(|s| s.to_uppercase())),
                knowable_utc: knowable(accepted, filed, first_seen),
                filed,
                form: form.clone(),
                insider_name: text(&owner["name"]).unwrap_or_default(),
                insider_cik: text(&owner["cik"]),
                insider_role: Some(role.clone()),
                director: flag("director"),
                officer: flag("officer"),
                ten_percent: flag("ten_percent"),
                date: date(&l["date"]),
                kind: Some(insider_kind(&code).to_string()),
                code,
                security: text(&l["security"]),
                derivative: l["derivative"].as_bool(),
                value: shares.zip(price).map(|(s, p)| s * p),
                shares,
                price,
                owned_after,
                direct: l["direct"].as_bool(),
                plan_10b5_1: f["plan_10b5_1"].as_bool(),
                pct_holdings_change: (shares.zip(owned_after))
                    .and_then(|(shares, after)| holdings_change(shares, after)),
                url: text(&f["url"]),
                ..Default::default()
            });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use super::*;

    async fn read(
        edgar: &Edgar,
        cx: &Cx,
        ask: &Unit,
        symbol: Option<&str>,
    ) -> Result<Value, VendorError> {
        let raw = raw(edgar, cx, ask, symbol).await?;
        let pages = Pages::of(&raw.pages).map_err(VendorError::Vendor)?;
        assemble(&pages, ask, symbol)?
            .done()
            .map_err(VendorError::Vendor)
    }
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    /// One filing's values as `insiders.py` answers them.
    fn filing(accession: &str, accepted: &str, owner: (&str, &str), lines: Value) -> Value {
        json!({ "accession": accession, "form": "4", "filed": &accepted[..10],
            "url": format!("https://www.sec.gov/{accession}"), "accepted": accepted, "issuer_cik": "320193",
            "issuer_name": "Apple Inc.", "symbol": "aapl", "plan_10b5_1": true,
            "owner": { "cik": owner.0, "name": owner.1, "director": false, "officer": true,
                       "ten_percent": false, "title": null },
            "lines": lines })
    }

    fn line(
        date: &str,
        code: &str,
        shares: &str,
        disposed: bool,
        price: Option<&str>,
        after: &str,
    ) -> Value {
        json!({ "derivative": false, "security": "Common Stock", "date": date, "code": code, "shares": shares,
            "acquired_disposed": if disposed { "D" } else { "A" }, "price": price, "owned_after": after,
            "direct": true })
    }

    /// A buy, a sale, a gift, a derivative exercise, a Form 3 holding, a sale
    /// of half and a first buy: the kind off the code, shares and value signed,
    /// the change a percent of the holding before the line, none where nothing
    /// was held, known at the header's New York acceptance; a filing with no
    /// issuer has no rows.
    #[test]
    fn a_line_is_a_row_with_its_kind_signed_value_and_holdings_change() {
        let lines = json!([
            line("2026-10-01", "P", "1000", false, Some("200.5"), "5000"),
            line("2026-10-02", "S", "2000", true, Some("210"), "3000"),
            line("2026-10-02", "G", "100", true, Some("0"), "2900"),
            { "derivative": true, "security": "Restricted Stock Unit", "date": "2026-10-01", "code": "M",
              "shares": "500", "acquired_disposed": "D", "price": null, "owned_after": "0", "direct": true },
            { "derivative": false, "security": "Common Stock", "date": "2026-10-01", "code": "holding",
              "shares": null, "acquired_disposed": null, "price": null, "owned_after": "34155", "direct": false },
            line("2026-10-02", "S", "100", true, Some("1"), "100"),
            line("2026-10-02", "P", "10", false, Some("1"), "10"),
        ]);
        let body = json!({ "symbol": null, "filings": [
            filing("a", "2026-10-05 18:40:00", ("1000001", "Example Pat Q"), lines),
            { "accession": "none", "form": "4", "filed": "2026-10-05", "issuer_cik": null, "lines": [] },
        ]});
        let rows = insider_trades_rows(&body, 1);
        assert_eq!(rows.len(), 7);
        let kinds: Vec<_> = rows.iter().map(|r| r.kind.as_deref().unwrap()).collect();
        assert_eq!(
            kinds,
            ["buy", "sell", "gift", "exercise", "other", "sell", "buy"]
        );
        assert_eq!(
            rows.iter().map(|r| r.line).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 7]
        );
        let (buy, sell) = (&rows[0], &rows[1]);
        assert_eq!(
            buy.knowable_utc,
            crate::accepted_utc("2026-10-05 18:40:00").unwrap()
        );
        assert_eq!(buy.symbol.as_deref(), Some("AAPL"));
        assert_eq!(buy.issuer_name.as_deref(), Some("Apple Inc."));
        assert_eq!(
            (buy.shares, buy.value),
            (Some(dec("1000")), Some(dec("200500")))
        );
        assert_eq!(buy.pct_holdings_change, Some(dec("25")));
        assert_eq!(
            (sell.shares, sell.value),
            (Some(dec("-2000")), Some(dec("-420000")))
        );
        assert_eq!(sell.pct_holdings_change, Some(dec("-40")));
        assert_eq!(buy.insider_role.as_deref(), Some("Other"));
        assert_eq!((buy.plan_10b5_1, buy.officer), (Some(true), Some(true)));
        let exercise = &rows[3];
        assert_eq!(
            (exercise.derivative, exercise.price, exercise.value),
            (Some(true), None, None)
        );
        let holding = &rows[4];
        assert_eq!(holding.code, "holding");
        assert_eq!(
            (holding.shares, holding.price, holding.owned_after),
            (None, None, Some(dec("34155")))
        );
        assert_eq!(holding.direct, Some(false));
        assert_eq!(rows[5].pct_holdings_change, Some(dec("-50")));
        assert_eq!(rows[6].pct_holdings_change, None, "none was held");
        assert!(taji_plugin::vendor::brokerage::reference::insider_trades::to_batch(&rows).is_ok());
    }

    /// AAPL's index (Form 4s and a 4/A in 2099, a 10-K, one filed in 2096),
    /// insider 7's (Form 4s on two issuers and a 144) and the market's feed;
    /// `parse` answers its call count as `n`, the issuer as the accession's
    /// head.
    fn edgar() -> impl Fn(&str, &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let calls = std::sync::atomic::AtomicU64::new(0);
        move |name, args| {
            let row = |accession: &str, cik: u64, form: &str, filed: &str| {
                json!({"accession": accession, "cik": cik.to_string(), "company": null, "form": form,
                    "filed": filed, "accepted": null, "period": null, "items": [],
                    "primary_doc_description": null, "url": null})
            };
            let text = |i: usize| args[i].as_str().unwrap_or_default();
            Ok(match name {
                "index" if args[0] == "AAPL" => json!([
                    row("320193-3", 320_193, "4", "2099-01-03"),
                    row("320193-k", 320_193, "10-K", "2099-01-02"),
                    row("320193-2", 320_193, "4/A", "2099-01-02"),
                    row("320193-1", 320_193, "4", "2099-01-01"),
                    row("320193-0", 320_193, "4", "2096-01-01"),
                ]),
                "index" => json!([
                    row("320193-9", 7, "4", "2099-01-02"),
                    row("789019-9", 7, "4", "2099-01-01"),
                    row("789019-x", 7, "144", "2099-01-01"),
                ]),
                "latest" => {
                    let form = args[0][0].as_str().unwrap_or_default();
                    let limit = args[1].as_u64().unwrap_or_default();
                    (0..limit)
                        .map(|i| row(&format!("1-{i}"), 1, form, "2099-01-01"))
                        .collect()
                }
                "parse" => {
                    let n = calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    let (form, filed, accession) = (text(2), text(3), text(4));
                    let issuer = accession.split('-').next().unwrap_or_default();
                    Value::String(
                        json!({"accession": accession, "n": n, "form": form, "filed": filed, "url": null,
                            "accepted": null, "issuer_cik": issuer, "symbol": null,
                            "plan_10b5_1": null, "owner": {"cik": "7", "name": "Seven"},
                            "lines": [{"code": "P", "shares": "1", "price": "2", "date": filed}]})
                        .to_string(),
                    )
                }
                _ => return Err(crate::source::testing::no_function(name)),
            })
        }
    }

    fn seated() -> (crate::source::testing::Seat, Arc<Edgar>) {
        crate::source::testing::edgar_over(crate::source::testing::edgar_fake(edgar()))
    }

    fn ask(symbol: Option<&str>, words: &[(&str, &str)], at: i64) -> Unit {
        Unit {
            product: DataProduct::InsiderTrades,
            class: InstrumentClass::Equity,
            asked: symbol.map(|s| format!("equity:{s}").parse().unwrap()),
            from: None,
            to: Some(at),
            limit: None,
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            refresh: false,
        }
    }

    fn of<'a>(body: &'a Value, field: &str) -> Vec<&'a Value> {
        body["filings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| &f[field])
            .collect()
    }

    /// 2099-02-01. A symbol's read answers its ownership forms of the last 365
    /// days, an amendment its own, and a second parses only the filing its
    /// previous answer lacks. An insider's answers their forms across issuers;
    /// the feed the market's newest Form 4s, `limit` of them. A `limit` beside a
    /// word the kernel keeps the trades by leaves out no filing usually read. An
    /// insider not in digits is refused.
    #[tokio::test]
    async fn a_read_is_a_symbols_an_insiders_or_the_markets_newest() {
        let (hub, edgar) = seated();
        let cx = hub.cx(crate::provider());
        let at = crate::accepted_utc("2099-02-01 12:00:00").unwrap();
        let aapl = ask(Some("AAPL"), &[], at);
        let body = read(&edgar, &cx, &aapl, Some("AAPL")).await.unwrap();
        assert_eq!(of(&body, "accession"), ["320193-3", "320193-2", "320193-1"]);
        assert_eq!(of(&body, "n"), [1, 2, 3]);
        assert!(body["rest_after"].is_null());
        let mut held = body.clone();
        held["filings"].as_array_mut().unwrap().remove(0);
        let key = taji_trading::hub::fake::key(&aapl, crate::provider());
        hub.store.append(&key, at, &held).unwrap();
        hub.store.settled().expect("landed");
        let again = read(&edgar, &cx, &aapl, Some("AAPL")).await.unwrap();
        assert_eq!(of(&again, "accession"), of(&body, "accession"));
        assert_eq!(of(&again, "n"), [4, 2, 3]);

        let body = read(&edgar, &cx, &ask(None, &[("insider", "7")], at), None)
            .await
            .unwrap();
        let rows = insider_trades_rows(&body, 1);
        let issuers: HashSet<&str> = rows.iter().map(|r| r.issuer_cik.as_str()).collect();
        assert_eq!(issuers, HashSet::from(["320193", "789019"]));
        assert_eq!(rows.len(), 2);

        let mut feed = ask(None, &[], at);
        feed.to = None;
        feed.limit = Some(3);
        let body = read(&edgar, &cx, &feed, None).await.unwrap();
        assert_eq!(of(&body, "accession"), ["1-0", "1-1", "1-2"]);
        for (symbol, word, want) in [
            (None, ("kinds", "sell"), DEFAULT_FEED),
            (Some("AAPL"), ("kinds", "sell"), 3),
            (Some("AAPL"), ("insider", "7"), 3),
            (None, ("insider", "7"), 1),
        ] {
            let mut one = ask(symbol, &[word], at);
            one.limit = Some(1);
            one.to = one.to.filter(|_| symbol.is_some() || word.0 == "insider");
            let body = read(&edgar, &cx, &one, symbol).await.unwrap();
            assert_eq!(of(&body, "accession").len(), want, "{symbol:?} {word:?}");
        }

        let refused = read(&edgar, &cx, &ask(None, &[("insider", "x")], at), None).await;
        assert!(matches!(refused, Err(VendorError::Ask(_))));
    }
}
