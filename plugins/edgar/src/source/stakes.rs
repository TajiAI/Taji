//! `ownership_stakes`: a symbol's Schedule 13D and 13G history off its
//! filings index, or the market's newest schedules, each filing read for its
//! reporting persons through edgartools ([`crate::Edgar::schedule`]).

use std::str::FromStr;

use crate::{Filing, Schedule, Who, accepted_utc};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{knowable, ownership_stakes};
use taji_plugin::vendor::brokerage::traits::Raw;

use super::Edgar;
use super::cusip;
use super::filings::{indexed, knowable_at, latest_indexed, latest_of};
use super::fundamentals::date;
use super::raw::{Need, OWNERSHIP_STAKES_FORMAT, Pages, Step, fetch_page};
use taji_plugin::Cx;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;
use taji_plugin::vendor::read::unit_at;

/// A read's rows: `limit`'s default.
const LIMIT: usize = 100;

/// SEC's names of the schedules, before and after its December 2024 change;
/// an amendment's name ends `/A`.
const FORMS: [&str; 4] = ["SC 13D", "SC 13G", "SCHEDULE 13D", "SCHEDULE 13G"];

fn base(form: &str) -> &str {
    form.strip_suffix("/A").unwrap_or(form)
}

/// The `forms` word's kinds (`13D`, `13G`), both without.
fn kinds(ask: &Unit) -> Vec<String> {
    let listed: Vec<String> = ask
        .words
        .get("forms")
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_uppercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if listed.is_empty() {
        vec!["13D".into(), "13G".into()]
    } else {
        listed
    }
}

fn wanted(form: &str, kinds: &[String]) -> bool {
    FORMS.contains(&base(form)) && kinds.iter().any(|k| base(form).contains(k.as_str()))
}

/// One row of a body, with what links it to its chain.
struct Line {
    row: Value,
    /// The reporting person (CIK, else name) and the issuer's CIK.
    chain: (String, String),
    filed: String,
    accession: String,
    amendment: bool,
}

/// `ask`'s stakes: with a symbol, its filings index cut to the schedules
/// filed on it, else the market's newest ([`latest`]); filings are read
/// newest first until `limit` rows (a row of each reporting person) are held. A schedule filed by the
/// symbol's company on another issuer is dropped. Without a symbol a row's
/// `symbol` is its cover's CUSIP's ([`cusip::symbols`]).
pub(super) async fn raw(
    source: &Edgar,
    cx: &Cx,
    ask: &Unit,
    symbol: Option<&str>,
) -> Result<Raw, VendorError> {
    let limit = ask.limit.unwrap_or(LIMIT);
    let mut pages = Pages::new(taji_plugin::clock::now().as_second());
    match symbol {
        Some(symbol) => {
            indexed(
                source,
                cx,
                &mut pages,
                &Who::Symbol(symbol.to_string()),
                ask.to,
            )
            .await?;
        }
        None => {
            let forms = market_forms(ask);
            let at = unit_at(ask, pages.at());
            latest_indexed(source, cx, &mut pages, &forms, limit, at).await?;
        }
    }
    while let Step::Need(need) = assemble(&pages, ask, symbol)? {
        match *need {
            Need::Symbols(cusips) => {
                let symbols = cusip::symbols(source, cx, &cusips).await;
                pages.joined("symbols", json!(symbols))?;
            }
            need => fetch_page(source, cx, &mut pages, &need).await?,
        }
    }
    let at = pages.at();
    pages.narrow(|all| schedules(all, ask, symbol.is_some(), at))?;
    Ok(pages.into_raw(OWNERSHIP_STAKES_FORMAT))
}

/// The schedules a market-wide ask reads.
fn market_forms(ask: &Unit) -> Vec<&'static str> {
    let kinds = kinds(ask);
    FORMS
        .into_iter()
        .filter(|f| kinds.iter().any(|k| f.contains(k.as_str())))
        .collect()
}

/// The schedules of `all` that `ask` reads at `at`, a `filer`'s or the market's.
fn schedules(all: Vec<Filing>, ask: &Unit, filer: bool, at: i64) -> Vec<Filing> {
    let limit = ask.limit.unwrap_or(LIMIT);
    let kinds = kinds(ask);
    let span = |f: &Filing| {
        let known = knowable_at(f);
        ask.from.is_none_or(|from| known >= from) && ask.to.is_none_or(|to| known < to)
    };
    if filer {
        return all
            .into_iter()
            .filter(|f| wanted(&f.form, &kinds) && span(f))
            .take(limit)
            .collect();
    }
    latest_of(all, limit, unit_at(ask, at))
        .into_iter()
        .filter(|f| span(f))
        .take(limit)
        .collect()
}

/// `ask`'s stakes from its pages: filings are taken newest first until `limit`
/// rows are held, and a market-wide row's `symbol` is its CUSIP's.
pub(super) fn assemble(
    pages: &Pages,
    ask: &Unit,
    symbol: Option<&str>,
) -> Result<Step, VendorError> {
    let limit = ask.limit.unwrap_or(LIMIT);
    let filings = schedules(pages.filings()?, ask, symbol.is_some(), pages.at());
    let mut lines = Vec::new();
    for f in &filings {
        if lines.len() >= limit {
            break;
        }
        let Some(page) = pages.item(&f.accession) else {
            return Ok(Step::Need(Box::new(Need::Schedule(f.clone()))));
        };
        let schedule: Schedule = serde_json::from_value(page.clone())
            .map_err(|e| VendorError::Vendor(format!("edgar: a schedule unreadable: {e}")))?;
        if let Some(why) = &schedule.error {
            log::warn!("edgar: {} is no readable schedule: {why}", f.accession);
            continue;
        }
        if symbol.is_some() && schedule.issuer_cik.as_ref().is_some_and(|c| *c != f.cik) {
            continue;
        }
        lines.extend(lines_of(f, &schedule, symbol));
    }
    if symbol.is_none() {
        let cusips: Vec<String> = lines
            .iter()
            .filter_map(|l| l.row["cusip"].as_str().map(str::to_string))
            .collect();
        let Some(symbols) = pages.lookup("symbols") else {
            return Ok(Step::Need(Box::new(Need::Symbols(cusips))));
        };
        for line in &mut lines {
            line.row["symbol"] = line.row["cusip"]
                .as_str()
                .and_then(|c| symbols.get(c))
                .cloned()
                .unwrap_or(Value::Null);
        }
    }
    link(&mut lines);
    let rows: Vec<Value> = lines.into_iter().map(|l| l.row).collect();
    Ok(Step::Done(json!({ "symbol": symbol, "rows": rows })))
}

/// A filing's rows, one per reporting person; a header-only filing names its
/// filers, and a filing naming none its company.
fn lines_of(f: &Filing, s: &Schedule, symbol: Option<&str>) -> Vec<Line> {
    let accepted = s.accepted.as_deref().and_then(accepted_utc).or_else(|| {
        f.accepted
            .as_deref()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.timestamp())
    });
    let issuer_cik = s.issuer_cik.clone().unwrap_or_else(|| f.cik.clone());
    let amendment = f.form.ends_with("/A");
    type Person = (Option<String>, String, Option<i64>, Option<String>);
    let mut persons: Vec<Person> = s
        .persons
        .iter()
        .filter_map(|p| Some((p.cik.clone(), p.name.clone()?, p.shares, p.percent.clone())))
        .collect();
    if persons.is_empty()
        && let Some(name) = &f.company
    {
        persons.push((None, name.clone(), None, None));
    }
    persons
        .into_iter()
        .map(|(cik, name, shares, percent)| Line {
            chain: (
                cik.clone().unwrap_or_else(|| name.clone()),
                issuer_cik.clone(),
            ),
            filed: f.filed.clone(),
            accession: f.accession.clone(),
            amendment,
            row: json!({
                "accession": f.accession, "issuer_cik": issuer_cik, "issuer_name": s.issuer_name,
                "cusip": s.cusip, "symbol": symbol, "accepted_utc": accepted, "filed": f.filed,
                "form": f.form, "filer_name": name, "filer_cik": cik, "event_date": s.event_date,
                "shares": shares, "pct_of_class": percent, "active": f.form.contains("13D"),
                "purpose": s.purpose, "amends": null, "amendment_number": s.amendment_number,
                "url": f.url,
            }),
        })
        .collect()
}

/// Each amendment's `amends`: the earliest non-amendment of its chain filed
/// before it among `lines`, null where the read holds none.
fn link(lines: &mut [Line]) {
    let originals: Vec<Option<String>> = lines
        .iter()
        .map(|l| {
            if !l.amendment {
                return None;
            }
            lines
                .iter()
                .filter(|o| {
                    !o.amendment
                        && o.chain == l.chain
                        && (&o.filed, &o.accession) < (&l.filed, &l.accession)
                })
                .min_by(|a, b| (&a.filed, &a.accession).cmp(&(&b.filed, &b.accession)))
                .map(|o| o.accession.clone())
        })
        .collect();
    for (line, original) in lines.iter_mut().zip(originals) {
        line.row["amends"] = original.map_or(Value::Null, Value::from);
    }
}

/// The `ownership_stakes` rows `raw` (a [`read`] body) holds, each knowable at
/// its header's acceptance, else the index's, else the end of its filing
/// date, else `first_seen`.
pub(crate) fn stakes_rows(raw: &Value, first_seen: i64) -> Vec<ownership_stakes::Row> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let filed = date(&r["filed"]);
            Some(ownership_stakes::Row {
                accession: text(&r["accession"])?,
                issuer_cik: text(&r["issuer_cik"])?,
                issuer_name: text(&r["issuer_name"]),
                cusip: text(&r["cusip"]),
                symbol: text(&r["symbol"]),
                item: None,
                knowable_utc: knowable(r["accepted_utc"].as_i64(), filed, first_seen),
                filed,
                form: text(&r["form"])?,
                filer_name: text(&r["filer_name"])?,
                filer_cik: text(&r["filer_cik"]),
                event_date: date(&r["event_date"]),
                shares: r["shares"].as_i64().map(Decimal::from),
                pct_of_class: r["pct_of_class"]
                    .as_str()
                    .and_then(|p| Decimal::from_str(p).ok()),
                active: r["active"].as_bool(),
                purpose: text(&r["purpose"]),
                amends: text(&r["amends"]),
                amendment_number: r["amendment_number"].as_i64(),
                url: text(&r["url"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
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

    /// A filer's chain: an original, its amendment, a second filer's
    /// amendment whose original is not read, and a header-only one.
    fn edgar(name: &str, args: &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let row = |accession: &str, form: &str, filed: &str, accepted: Option<&str>| {
            json!({"accession": accession, "cik": "320193", "company": "Apple Inc.", "form": form,
                "filed": filed, "accepted": accepted, "period": null, "items": [],
                "primary_doc_description": null, "url": null})
        };
        let text = |i: usize| args[i].as_str().unwrap_or_default();
        Ok(match name {
            "index" => json!([
                row(
                    "a-3",
                    "SCHEDULE 13D/A",
                    "2025-03-01",
                    Some("2025-03-01T21:00:00+00:00")
                ),
                row("b-1", "SC 13G/A", "2024-02-01", None),
                row("a-2", "SC 13D/A", "2024-01-01", None),
                row("k-1", "10-K", "2023-12-01", None),
                row("a-1", "SC 13D", "2023-01-01", None),
                row("t-1", "SC 13G", "2005-02-14", None),
                row("o-1", "SC 13D", "2000-01-01", None),
            ]),
            "latest" => {
                let limit =
                    usize::try_from(args[1].as_u64().unwrap_or_default()).unwrap_or_default();
                let forms = (args[0].as_array().into_iter().flatten()).enumerate();
                let rows = forms.map(|(i, form)| {
                    let form = form.as_str().unwrap_or_default();
                    row(
                        &format!("m-{i}"),
                        form,
                        "2025-03-01",
                        Some("2025-03-01T21:00:00+00:00"),
                    )
                });
                rows.take(limit).collect()
            }
            "schedule" => {
                let (accession, form) = (text(0), text(3));
                match accession {
                    "o-1" => json!({"accession": accession, "accepted": null, "error": null,
                        "structured": true, "issuer_cik": "883780",
                        "persons": [{"cik": "320193", "name": "Apple", "shares": 1, "percent": "1.0"}]}),
                    "t-1" => {
                        json!({"accession": accession, "accepted": "2005-02-14 11:50:00", "error": null,
                        "structured": false, "issuer_cik": "320193",
                        "persons": [{"cik": "1000002", "name": "HOLDER BANK", "shares": null, "percent": null}]})
                    }
                    _ => {
                        let person = |cik: Option<&str>, name: &str| json!({"cik": cik, "name": name, "shares": 100, "percent": "7.8"});
                        let persons = if accession.starts_with('a') {
                            vec![
                                person(Some("111"), "Holder Capital"),
                                person(None, "Holder Jr"),
                            ]
                        } else {
                            vec![person(Some("222"), "Other")]
                        };
                        json!({"accession": accession, "accepted": "2025-03-01 16:00:00", "error": null,
                            "structured": true, "issuer_cik": "320193", "issuer_name": "Apple Inc",
                            "cusip": "000000AA0", "event_date": "2025-02-20",
                            "purpose": form.contains("13D").then_some("Item 4"), "amendment_number": 2,
                            "persons": persons})
                    }
                }
            }
            _ => return Err(crate::source::testing::no_function(name)),
        })
    }

    fn seated() -> (crate::source::testing::Seat, Arc<Edgar>) {
        crate::source::testing::edgar_over(crate::source::testing::edgar_fake(edgar))
    }

    fn ask(words: &[(&str, &str)]) -> Unit {
        let mut ask = crate::source::testing::now_ask(
            taji_plugin::vendor::brokerage::DataProduct::OwnershipStakes,
            taji_plugin::vendor::brokerage::InstrumentClass::Equity,
        );
        ask.words = words
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        ask
    }

    fn amends(rows: &[Value]) -> Vec<(&str, &str, Option<&str>)> {
        rows.iter()
            .map(|r| {
                (
                    r["accession"].as_str().unwrap(),
                    r["filer_name"].as_str().unwrap(),
                    r["amends"].as_str(),
                )
            })
            .collect()
    }

    /// Schedules of both eras are read, a 10-K and the company's own filing on
    /// another issuer are not; an amendment names its chain's earliest original
    /// within the read, null where that was cut away; a header-only filing is
    /// one unstructured row.
    #[tokio::test]
    async fn a_symbols_schedules_link_each_amendment_to_its_original() {
        let (hub, edgar) = seated();
        let cx = hub.cx(crate::provider());
        let body = read(&edgar, &cx, &ask(&[]), Some("AAPL"))
            .await
            .expect("read");
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(
            amends(rows),
            [
                ("a-3", "Holder Capital", Some("a-1")),
                ("a-3", "Holder Jr", Some("a-1")),
                ("b-1", "Other", None),
                ("a-2", "Holder Capital", Some("a-1")),
                ("a-2", "Holder Jr", Some("a-1")),
                ("a-1", "Holder Capital", None),
                ("a-1", "Holder Jr", None),
                ("t-1", "HOLDER BANK", None),
            ]
        );
        assert_eq!(rows[0]["active"], true);
        assert_eq!(rows[2]["active"], false);
        assert_eq!(rows[0]["filer_cik"], "111");
        assert_eq!(rows[1]["filer_cik"], Value::Null);
        assert_eq!(rows[0]["symbol"], "AAPL");
        let last = &rows[7];
        assert_eq!(last["shares"], Value::Null);
        let batch = stakes_rows(&body, 1_790_000_000);
        assert_eq!(batch.len(), 8);
        assert_eq!(batch[0].shares, Some(Decimal::from(100)));
        assert_eq!(
            batch[0].pct_of_class,
            Some(Decimal::from_str("7.8").unwrap())
        );
        assert_eq!(batch[0].knowable_utc, 1_740_862_800);
        assert_eq!(batch[7].filer_cik.as_deref(), Some("1000002"));
    }

    /// `forms=13D` keeps both eras' 13Ds and no 13G; `limit` stops the read
    /// at the filing that fills it; `from` leaves an amendment's original out of the read.
    #[tokio::test]
    async fn forms_limit_and_from_cut_the_filings_read() {
        let (hub, edgar) = seated();
        let cx = hub.cx(crate::provider());
        let only_d = read(&edgar, &cx, &ask(&[("forms", "13d")]), Some("AAPL"))
            .await
            .expect("read");
        let forms: Vec<&str> = only_d["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["form"].as_str().unwrap())
            .collect();
        assert!(forms.iter().all(|f| f.contains("13D")) && forms.len() == 6);
        let mut one = ask(&[]);
        one.limit = Some(1);
        let body = read(&edgar, &cx, &one, Some("AAPL")).await.expect("read");
        assert_eq!(amends(body["rows"].as_array().unwrap())[0].0, "a-3");
        assert_eq!(body["rows"].as_array().unwrap().len(), 2);
        let mut recent = ask(&[]);
        recent.from = Some(1_704_067_200 + 1);
        let body = read(&edgar, &cx, &recent, Some("AAPL"))
            .await
            .expect("read");
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|r| r["amends"].is_null()));
    }

    /// Without a symbol the market's newest schedules of the kinds asked are
    /// read, each row's symbol its cover CUSIP's.
    #[tokio::test]
    async fn the_markets_newest_schedules_carry_their_cusips_symbol() {
        let (hub, edgar) = seated();
        let cx = hub.cx(crate::provider());
        taji_trading::hub::fake::execute(
            &hub.store,
            "INSERT INTO listings (symbol, class, delisted, built_utc, cusip)
             VALUES ('AAPL', 'equity', false, 1, '000000AA0')",
        )
        .expect("listings");
        let both = read(&edgar, &cx, &ask(&[]), None).await.expect("read");
        let rows = both["rows"].as_array().unwrap();
        let forms: Vec<&str> = rows.iter().map(|r| r["form"].as_str().unwrap()).collect();
        assert_eq!(forms, FORMS);
        assert!(rows.iter().all(|r| r["symbol"] == "AAPL"));
        let g = read(&edgar, &cx, &ask(&[("forms", "13G")]), None)
            .await
            .expect("read");
        assert_eq!(g["rows"].as_array().unwrap().len(), 2);
    }
}
