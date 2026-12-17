//! `holdings`, three reads. By filer: a fund's 13F-HR for a report period
//! off its filings through edgartools, each line's change against the prior
//! report, and the fund's figures ([`build`]). By symbol, every filer's lines
//! for the symbol's CUSIPs, and with neither, the directory (the largest
//! funds, the most bought and sold): both off SEC's Form 13F data sets held in
//! the store (`taji_trading::hub::store::holdings`), the newest two filled by a
//! read ([`fill`]), older ones by a `/fetch`. A quarter is held when the set
//! whose window holds its deadline (45 days on) is ([`held_quarters`]); a
//! symbol's read first puts the 13F-HRs filed after the newest set's window
//! beside the sets' lines, each read once ([`top_up`]). The report is the
//! period's newest 13F-HR or restating 13F-HR/A knowable at the read's
//! instant plus every additive (`NEW HOLDINGS`) 13F-HR/A filed after it; a
//! line is one (CUSIP, put/call) in dollars. The body carries the kernel's
//! figures, and the summary rides the batch's `summary` metadata.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Instant;

use crate::{DataSet, Filing, Report, Who};
use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::brokerage::reference;
use taji_plugin::vendor::brokerage::traits::Raw;

use super::Edgar;
use super::filings::{indexed, knowable_at};
use super::fundamentals::date;
use super::raw::{HOLDINGS_FORMAT, Need, Pages, Step, fetch_page, ready};
use super::{cusip, error, listing, listing_key};
use taji_plugin::Cx;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;
use taji_plugin::vendor::holdings as sets_store;

const RETURNS: [&str; 2] = ["13F-HR", "13F-HR/A"];
const NOTICES: [&str; 2] = ["13F-NT", "13F-NT/A"];

/// What is under `Other`: a line whose symbol or sector no listing states.
const OTHER: &str = "Other";

type Key = (String, Option<String>);

/// One line of a report, from the filing that stated it.
#[derive(Debug, Clone)]
struct Position {
    cusip: String,
    put_call: Option<String>,
    issuer: Option<String>,
    class_title: Option<String>,
    principal: bool,
    shares: Decimal,
    value: Decimal,
    accession: String,
    filed: Option<NaiveDate>,
    knowable_utc: i64,
    ambiguous: bool,
}

/// A report period's lines, with the filing that leads them.
#[derive(Debug)]
struct Composite {
    filer_name: Option<String>,
    lead: Filing,
    lead_knowable: i64,
    positions: BTreeMap<Key, Position>,
}

fn period_key(filing: &Filing) -> Option<&str> {
    filing.period.as_deref()
}

/// `filing`'s positions, one call to edgartools.
async fn fetch(source: &Edgar, cx: &Cx, filing: &Filing) -> Result<Report, VendorError> {
    let edgar = source.client()?;
    cx.call(async { edgar.report(filing).await.map_err(error) })
        .await
}

/// Whether `form` with `report`'s amendment type adds to its period's report
/// rather than replacing it.
fn additive(form: &str, report: &Report) -> bool {
    form == "13F-HR/A"
        && report
            .amendment
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("NEW HOLDINGS"))
}

/// The report of `returns`, a period's 13F-HR and 13F-HR/A knowable at the
/// read, newest first: back from the newest to the first that is not an
/// additive amendment, its lines and those of each later amendment.
fn compose(pages: &Pages, returns: &[&Filing]) -> Result<Step<Option<Composite>>, VendorError> {
    let mut taken: Vec<(&Filing, Report)> = Vec::new();
    for filing in returns {
        let Some(page) = pages.item(&filing.accession) else {
            return Ok(Step::Need(Box::new(Need::Report((*filing).clone()))));
        };
        let report: Report = serde_json::from_value(page.clone())
            .map_err(|e| VendorError::Vendor(format!("edgar: a report unreadable: {e}")))?;
        let adds = additive(&filing.form, &report);
        taken.push((filing, report));
        if !adds {
            break;
        }
    }
    let Some((lead, _)) = taken.last() else {
        return Ok(Step::Done(None));
    };
    let lead = (*lead).clone();
    let filer_name = taken.iter().find_map(|(_, r)| r.filer_name.clone());
    let mut positions: BTreeMap<Key, Position> = BTreeMap::new();
    for (filing, report) in &taken {
        for line in &report.lines {
            let held = positions
                .entry((line.cusip.clone(), line.put_call.clone()))
                .or_insert_with(|| Position {
                    cusip: line.cusip.clone(),
                    put_call: line.put_call.clone(),
                    issuer: line.issuer.clone(),
                    class_title: line.class_title.clone(),
                    principal: line.principal,
                    shares: Decimal::ZERO,
                    value: Decimal::ZERO,
                    accession: filing.accession.clone(),
                    filed: date(&json!(filing.filed)),
                    knowable_utc: knowable_at(filing),
                    ambiguous: false,
                });
            held.shares += Decimal::from(line.shares);
            held.value += Decimal::from(line.value);
            held.ambiguous |= report.ambiguous;
        }
    }
    Ok(Step::Done(Some(Composite {
        filer_name,
        lead_knowable: knowable_at(&lead),
        lead,
        positions,
    })))
}

fn dec(d: Decimal) -> String {
    d.round_dp(10).normalize().to_string()
}

fn pct(part: Decimal, whole: Decimal) -> Option<Decimal> {
    (!whole.is_zero()).then(|| part / whole * Decimal::ONE_HUNDRED)
}

/// `current`'s lines with their change against `prior` (none without a prior
/// report: nothing is compared), the lines `prior` held that `current` does
/// not as sold out, and the fund's summary. `symbols` maps a CUSIP to its
/// symbol and `sectors` a symbol to its listing's sector.
fn build(
    filer: u64,
    quarter: &str,
    current: &Composite,
    prior: Option<(&str, &Composite)>,
    symbols: &HashMap<String, String>,
    sectors: &HashMap<String, String>,
) -> (Vec<Value>, Value) {
    let total: Decimal = current.positions.values().map(|p| p.value).sum();
    let row = |p: &Position, change: Option<(Decimal, Option<Decimal>, &str)>| {
        json!({
            "accession": p.accession,
            "filer_cik": filer.to_string(),
            "filer_name": current.filer_name,
            "quarter": quarter,
            "knowable_utc": p.knowable_utc,
            "filed": p.filed.map(|d| d.to_string()),
            "symbol": symbols.get(&p.cusip),
            "cusip": p.cusip,
            "issuer": p.issuer,
            "class_title": p.class_title,
            "put_call": p.put_call,
            "principal": p.principal,
            "shares": dec(p.shares),
            "value": dec(p.value),
            "change_shares": change.map(|(c, _, _)| dec(c)),
            "change_pct": change.and_then(|(_, c, _)| c).map(dec),
            "status": change.map(|(_, _, s)| s),
            "pct_of_portfolio": pct(p.value, total).map(dec),
        })
    };

    let mut bought = Decimal::ZERO;
    let mut sold = Decimal::ZERO;
    let mut ranked: Vec<&Position> = current.positions.values().collect();
    ranked.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.cusip.cmp(&b.cusip)));
    let mut rows: Vec<Value> = Vec::new();
    for p in &ranked {
        let change = prior.map(|(_, before)| {
            let key = (p.cusip.clone(), p.put_call.clone());
            let Some(was) = before.positions.get(&key) else {
                if !p.shares.is_zero() {
                    bought += p.value;
                }
                return (p.shares, None, "new");
            };
            let changed = change(p.shares, was.shares);
            let by = changed.0;
            if by.is_sign_positive() && !by.is_zero() && !p.shares.is_zero() {
                bought += by * p.value / p.shares;
            } else if by.is_sign_negative() && !was.shares.is_zero() {
                sold += by.abs() * was.value / was.shares;
            }
            changed
        });
        rows.push(row(p, change));
    }
    if let Some((_, before)) = prior {
        let mut gone: Vec<&Position> = before
            .positions
            .iter()
            .filter(|(key, _)| !current.positions.contains_key(*key))
            .map(|(_, p)| p)
            .collect();
        gone.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.cusip.cmp(&b.cusip)));
        for was in gone {
            sold += was.value;
            let out = Position {
                shares: Decimal::ZERO,
                value: Decimal::ZERO,
                accession: current.lead.accession.clone(),
                filed: date(&json!(current.lead.filed)),
                knowable_utc: current.lead_knowable,
                ambiguous: false,
                ..was.clone()
            };
            let change = (-was.shares, pct(-was.shares, was.shares), "sold_out");
            rows.push(row(&out, Some(change)));
        }
    }

    let mut by_sector: BTreeMap<&str, Decimal> = BTreeMap::new();
    for p in current.positions.values() {
        let sector = symbols
            .get(&p.cusip)
            .and_then(|symbol| sectors.get(symbol))
            .map_or(OTHER, String::as_str);
        *by_sector.entry(sector).or_default() += p.value;
    }
    let mut by_sector: Vec<(&str, Decimal)> = by_sector.into_iter().collect();
    by_sector.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let top: Decimal = ranked.iter().take(10).map(|p| p.value).sum();
    let turnover = prior.and_then(|(_, before)| {
        let before: Decimal = before.positions.values().map(|p| p.value).sum();
        pct(bought.min(sold), (total + before) / Decimal::TWO)
    });
    let summary = json!({
        "value": dec(total),
        "positions": current.positions.len(),
        "top10_pct": pct(top, total).map(dec),
        "turnover": turnover.map(dec),
        "sectors": by_sector
            .iter()
            .filter_map(|(name, value)| Some(json!({"name": name, "pct": dec(pct(*value, total)?)})))
            .collect::<Vec<_>>(),
    });
    (rows, summary)
}

/// `ask`'s asked `quarter`, a period end.
fn asked_quarter(ask: &Unit) -> Result<Option<NaiveDate>, VendorError> {
    ask.words
        .get("quarter")
        .map(|q| {
            NaiveDate::parse_from_str(q, "%Y-%m-%d")
                .map_err(|_| VendorError::Ask(format!("quarter {q}: a date, yyyy-mm-dd")))
        })
        .transpose()
}

/// `ask` through its read off the sets, which nothing keeps: by symbol
/// ([`by_symbol`]) or neither ([`directory`]), once the sets are filled. A
/// `filer`'s is [`raw`].
pub(super) async fn read(source: &Edgar, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    let at = ask
        .to
        .unwrap_or_else(|| taji_plugin::clock::now().as_second());
    let quarter = asked_quarter(ask)?;
    let wanted = quarters(ask)?;
    fill(
        source,
        cx,
        wanted.unwrap_or(PUBLISHED),
        wanted.is_some(),
        at,
    )
    .await?;
    match ask.asked.as_ref().and_then(super::spell) {
        Some(symbol) => by_symbol(source, cx, &symbol, quarter, at).await,
        None => directory(source, cx, quarter, at).await,
    }
}

/// The CIK of the `filer` `ask` reads.
fn filer_of(ask: &Unit) -> Result<u64, VendorError> {
    if ask.asked.is_some() {
        return Err(VendorError::Ask(
            "holdings: filer or symbols, not both".into(),
        ));
    }
    ask.words
        .get("filer")
        .and_then(|w| w.trim().parse::<u64>().ok())
        .ok_or_else(|| VendorError::Ask("filer: a CIK in digits".into()))
}

/// `ask`'s filer's reports as the store keeps them raw ([`Pages`]): its
/// index, then the reports [`assemble`] lacks, and the symbols and sectors it
/// joins to the lines.
pub(super) async fn raw(source: &Edgar, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let filer = filer_of(ask)?;
    asked_quarter(ask)?;
    let now = taji_plugin::clock::now().as_second();
    let mut pages = Pages::new(now);
    indexed(
        source,
        cx,
        &mut pages,
        &Who::Cik(filer),
        Some(ask.to.unwrap_or(now)),
    )
    .await?;
    while let Step::Need(need) = assemble(&pages, ask)? {
        match *need {
            Need::Symbols(cusips) => {
                let symbols = cusip::symbols(source, cx, &cusips).await;
                pages.joined("symbols", json!(symbols))?;
            }
            Need::Sectors(symbols) => {
                let sectors = cx
                    .listed_sectors(symbols.into_iter().collect())
                    .unwrap_or_else(|why| {
                        log::warn!("listings: {why}");
                        HashMap::new()
                    });
                pages.joined("sectors", json!(sectors))?;
            }
            need => fetch_page(source, cx, &mut pages, &need).await?,
        }
    }
    let at = ask.to.unwrap_or(now);
    pages.narrow(|all| all.into_iter().filter(|f| reported(f, at)).collect())?;
    Ok(pages.into_raw(HOLDINGS_FORMAT))
}

/// Whether `f` is a report or notice of a period, knowable at `at`.
fn reported(f: &Filing, at: i64) -> bool {
    (RETURNS.contains(&f.form.as_str()) || NOTICES.contains(&f.form.as_str()))
        && period_key(f).is_some()
        && knowable_at(f) <= at
}

/// A lookup page's map.
fn lookup(pages: &Pages, key: &str) -> Option<HashMap<String, String>> {
    serde_json::from_value(pages.lookup(key)?.clone()).ok()
}

/// `ask`'s filer's report for the asked `quarter` (a period end), else the
/// newest knowable at the read's instant: `{filer_cik, rows, summary}`, rows
/// none and no summary for a filer with no 13F-HR, and a `notice` summary
/// naming a 13F-NT, which carries no lines.
pub(super) fn assemble(pages: &Pages, ask: &Unit) -> Result<Step, VendorError> {
    let filer = filer_of(ask)?;
    let at = ask.to.unwrap_or_else(|| pages.at());
    let quarter = asked_quarter(ask)?.map(|q| q.to_string());
    let empty = json!({ "filer_cik": filer.to_string(), "rows": [] });

    let all = pages.filings()?;
    let known: Vec<&Filing> = all.iter().filter(|f| reported(f, at)).collect();
    let mut periods: Vec<&str> = known.iter().filter_map(|f| period_key(f)).collect();
    periods.sort_unstable_by(|a, b| b.cmp(a));
    periods.dedup();
    let Some(period) = (match &quarter {
        Some(q) => periods.iter().copied().find(|p| *p == q.as_str()),
        None => periods.first().copied(),
    }) else {
        return Ok(Step::Done(empty));
    };
    let returns_of = |period: &str| -> Vec<&Filing> {
        let mut found: Vec<&Filing> = known
            .iter()
            .copied()
            .filter(|f| period_key(f) == Some(period) && RETURNS.contains(&f.form.as_str()))
            .collect();
        found.sort_by_key(|f| std::cmp::Reverse((knowable_at(f), f.accession.clone())));
        found
    };
    let returns = returns_of(period);
    let Some(current) = ready!(compose(pages, &returns)) else {
        let notice = known
            .iter()
            .filter(|f| period_key(f) == Some(period))
            .max_by_key(|f| (knowable_at(f), f.accession.clone()));
        return Ok(Step::Done(match notice {
            Some(f) => json!({ "filer_cik": filer.to_string(), "rows": [], "summary": {
                "notice": { "accession": f.accession, "form": f.form, "filed": f.filed } } }),
            None => empty,
        }));
    };
    let before = periods
        .iter()
        .copied()
        .filter(|p| *p < period)
        .find(|p| !returns_of(p).is_empty());
    let prior = match before {
        Some(before) => ready!(compose(pages, &returns_of(before))).map(|c| (before, c)),
        None => None,
    };

    let cusips: HashSet<String> = current
        .positions
        .values()
        .chain(prior.iter().flat_map(|(_, c)| c.positions.values()))
        .map(|p| p.cusip.clone())
        .collect();
    let Some(symbols) = lookup(pages, "symbols") else {
        return Ok(Step::Need(Box::new(Need::Symbols(
            cusips.into_iter().collect(),
        ))));
    };
    let Some(sectors) = lookup(pages, "sectors") else {
        return Ok(Step::Need(Box::new(Need::Sectors(
            symbols.values().cloned().collect(),
        ))));
    };
    let (rows, summary) = build(
        filer,
        period,
        &current,
        prior.as_ref().map(|(q, c)| (*q, c)),
        &symbols,
        &sectors,
    );
    Ok(Step::Done(
        json!({ "filer_cik": filer.to_string(), "rows": rows, "summary": summary }),
    ))
}

/// The `holdings` rows `raw` (a [`read`] body) holds; a line without an
/// accession, CUSIP or knowable instant is dropped.
pub(crate) fn holdings_rows(raw: &Value, _first_seen: i64) -> Vec<reference::holdings::Row> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let number = |v: &Value| v.as_str().and_then(|s| s.parse::<Decimal>().ok());
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(reference::holdings::Row {
                accession: text(&r["accession"])?,
                filer_cik: text(&r["filer_cik"])?,
                filer_name: text(&r["filer_name"]),
                quarter: date(&r["quarter"]),
                knowable_utc: r["knowable_utc"].as_i64().filter(|k| *k > 0)?,
                filed: date(&r["filed"]),
                symbol: text(&r["symbol"]),
                item: None,
                cusip: text(&r["cusip"])?,
                issuer: text(&r["issuer"]),
                class_title: text(&r["class_title"]),
                put_call: text(&r["put_call"]),
                principal: r["principal"].as_bool(),
                shares: number(&r["shares"]),
                value: number(&r["value"]),
                change_shares: number(&r["change_shares"]),
                change_pct: number(&r["change_pct"]),
                status: text(&r["status"]),
                pct_of_portfolio: number(&r["pct_of_portfolio"]),
                pct_of_shares_out: number(&r["pct_of_shares_out"]),
            })
        })
        .collect()
}

/// The sets a read fills: the newest two, about 200 MB.
const PUBLISHED: usize = 2;
/// The most a `/fetch` holds.
const MOST: usize = 8;
/// A 13F-HR is due 45 days after its quarter's end.
const DEADLINE: chrono::Days = chrono::Days::new(45);

/// `ask`'s `quarters`, the newest sets a `/fetch` holds.
fn quarters(ask: &Unit) -> Result<Option<usize>, VendorError> {
    ask.words
        .get("quarters")
        .map(|n| match n.trim().parse::<usize>() {
            Ok(n) if (1..=MOST).contains(&n) => Ok(n),
            _ => Err(VendorError::Ask(format!("quarters {n}: 1 to {MOST}"))),
        })
        .transpose()
}

fn store_error(e: String) -> VendorError {
    VendorError::Vendor(format!("13F sets: {e}"))
}

fn held(cx: &Cx) -> Result<Vec<sets_store::HeldSet>, VendorError> {
    cx.sets()?.held().map_err(store_error)
}

/// SEC's sets newest first, as listed through `at` ([`listing`]).
async fn listed(source: &Edgar, cx: &Cx, at: i64) -> Result<Vec<DataSet>, VendorError> {
    let key = listing_key(DataProduct::Holdings, "sets".into());
    let mut sets = listing(
        cx,
        &key,
        at,
        |s: &DataSet| s.name.clone(),
        |_| async {
            let edgar = source.client()?;
            cx.call(async { edgar.sets().await.map_err(error) }).await
        },
    )
    .await?;
    sets.sort_by_key(|set| std::cmp::Reverse(set.end));
    Ok(sets)
}

/// The newest `want` sets SEC lists through `at` held, each absent one
/// loaded, one load at a time. A read that holds a set answers what is held
/// while another load runs, and a failure after a set is held is logged; a
/// read holding none, and a `/fetch` (`asked`), waits on the load and fails
/// with it.
async fn fill(
    source: &Edgar,
    cx: &Cx,
    want: usize,
    asked: bool,
    at: i64,
) -> Result<(), VendorError> {
    let strict = asked || held(cx)?.is_empty();
    let _loading = if strict {
        source.sets.lock().await
    } else {
        match source.sets.try_lock() {
            Ok(loading) => loading,
            Err(_) => return Ok(()),
        }
    };
    let filled = async {
        let sets = listed(source, cx, at).await?;
        let held: HashSet<String> = held(cx)?.into_iter().map(|s| s.name).collect();
        for set in sets.iter().take(want).filter(|s| !held.contains(&s.name)) {
            load(source, cx, set).await?;
        }
        Ok(())
    }
    .await;
    match filled {
        Err(e) if !asked && !held(cx)?.is_empty() => {
            log::warn!("edgar: a 13F set did not load, answering what is held: {e}");
            Ok(())
        }
        filled => filled,
    }
}

/// Where a set is staged under the worker's data, which its Python
/// writes, deleted after each load.
const STAGING: &str = "13f";

/// `set` staged under [`STAGING`], loaded in one transaction, the staging
/// deleted either way.
async fn load(source: &Edgar, cx: &Cx, set: &DataSet) -> Result<(), VendorError> {
    let sets = cx.sets()?;
    let mut pull = sets.pull(&set.name).map_err(store_error)?;
    pull.call(json!({"method": "GET", "url": set.url, "params": {}}));
    let lines = loaded(source, cx, &*sets, set).await;
    pull.ended(lines.as_ref().copied());
    sets.taken_in(&set.name);
    lines.map(drop)
}

/// [`load`]'s work: the lines written.
async fn loaded(
    source: &Edgar,
    cx: &Cx,
    sets: &dyn sets_store::Sets,
    set: &DataSet,
) -> Result<usize, VendorError> {
    let edgar = source.client()?;
    let dir = edgar.data().join(STAGING);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| store_error(format!("{}: {e}", dir.display())))?;
    let started = Instant::now();
    let loaded = async {
        cx.call(async { edgar.load(&set.url, &dir).await.map_err(error) })
            .await?;
        let now = taji_plugin::clock::now().as_second();
        sets.load(&set.name, set.end, &dir, now)
            .map_err(|e| store_error(format!("{}: {e}", set.name)))
    }
    .await;
    let _ = std::fs::remove_dir_all(&dir);
    let lines = loaded?;
    log::info!(
        "edgar: 13F set {} loaded, {lines} lines in {:.1} s",
        set.name,
        started.elapsed().as_secs_f64()
    );
    Ok(lines)
}

/// What a `/fetch` of `ask`'s `quarters` downloads: `{bytes, sets: [{name,
/// bytes}]}`, each absent set's `Content-Length` (`bytes` null where SEC
/// states none, and not summed).
pub(crate) async fn quote(source: &Edgar, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    let want = quarters(ask)?.unwrap_or(PUBLISHED);
    let sets = listed(source, cx, taji_plugin::clock::now().as_second()).await?;
    let held: HashSet<String> = held(cx)?.into_iter().map(|s| s.name).collect();
    let absent: Vec<&DataSet> = sets
        .iter()
        .take(want)
        .filter(|s| !held.contains(&s.name))
        .collect();
    let urls: Vec<String> = absent.iter().map(|s| s.url.clone()).collect();
    let edgar = source.client()?;
    let sizes = if urls.is_empty() {
        Vec::new()
    } else {
        cx.call(async { edgar.sizes(&urls).await.map_err(error) })
            .await?
    };
    Ok(json!({
        "bytes": sizes.iter().flatten().sum::<u64>(),
        "sets": absent.iter().zip(&sizes).map(|(s, b)| json!({"name": s.name, "bytes": b})).collect::<Vec<_>>(),
    }))
}

/// The most filings one read tops up: 262 on 2026-10-28, two months past the
/// June to August set's window.
const TOPUP_MOST: usize = 400;

/// The 13F-HRs and 13F-HR/As filed after `newest` (the newest held set's
/// window end) through `at`'s day, each read once into the store beside the
/// sets' lines ([`sets_store::Sets::put`]), oldest first. The listing ([`listing`])
/// runs to today: originals through the end of the quarter holding the day
/// after `newest` (a later one reports a quarter no set holds yet),
/// amendments through today, a later read listing only the days from the
/// held listing's end on. At most [`TOPUP_MOST`] are read. A failed listing
/// or read is logged and leaves its filings out, for a later read to retry.
async fn top_up(source: &Edgar, cx: &Cx, newest: NaiveDate, at: i64) {
    let Some(start) = newest.succ_opt().filter(|start| *start <= new_york_day(at)) else {
        return;
    };
    let today = new_york_day(taji_plugin::clock::now().as_second());
    let key = listing_key(DataProduct::Holdings, format!("filed_after={newest}"));
    let listed = listing(
        cx,
        &key,
        at,
        |f: &Filing| f.accession.clone(),
        |through| async move {
            let from = through.map_or(start, |through| new_york_day(through).max(start));
            let edgar = source.client()?;
            cx.call(async {
                edgar
                    .filed(from, quarter_end(start), today)
                    .await
                    .map_err(error)
            })
            .await
        },
    )
    .await;
    let mut filings = match listed {
        Ok(filings) => filings,
        Err(e) => {
            log::warn!("edgar: no 13F top-up past {newest}: {e}");
            return;
        }
    };
    filings.sort_by(|a, b| (&a.filed, &a.accession).cmp(&(&b.filed, &b.accession)));
    if filings.len() > TOPUP_MOST {
        log::warn!(
            "edgar: {} 13Fs past {newest}, the first {TOPUP_MOST} read",
            filings.len()
        );
    }
    filings.truncate(TOPUP_MOST);
    let through = new_york_day(at).to_string();
    filings.retain(|f| f.filed <= through);
    let read = cx
        .sets()
        .and_then(|sets| Ok((held_accessions(&*sets, &filings)?, sets)));
    let (held, sets) = match read {
        Ok(read) => read,
        Err(e) => {
            log::warn!("edgar: 13F top-up unread: {e}");
            return;
        }
    };
    for filing in filings.iter().filter(|f| !held.contains(&f.accession)) {
        let report = match sets.pull(&filing.accession).map_err(store_error) {
            Ok(mut pull) => {
                pull.call(json!({ "op": "report" }));
                let report = fetch(source, cx, filing).await;
                pull.ended(report.as_ref().map(|report| report.lines.len()));
                report
            }
            Err(e) => Err(e),
        };
        match report {
            Ok(report) => {
                let put = sets.put(filing, &report);
                sets.taken_in(&filing.accession);
                if let Err(e) = put {
                    log::warn!("edgar: 13F {} not stored: {e}", filing.accession);
                }
            }
            Err(e @ VendorError::RateLimited { .. }) => {
                log::warn!("edgar: 13F top-up stopped: {e}");
                break;
            }
            Err(e) => log::warn!("edgar: 13F {} unread: {e}", filing.accession),
        }
    }
}

/// The accessions among `filings` whose lines `holdings_13f` holds.
fn held_accessions(
    sets: &dyn sets_store::Sets,
    filings: &[Filing],
) -> Result<HashSet<String>, VendorError> {
    let accessions: Vec<String> = filings.iter().map(|f| f.accession.clone()).collect();
    Ok(sets
        .held_accessions(&accessions)
        .map_err(store_error)?
        .into_iter()
        .collect())
}

/// The last day of the calendar quarter holding `day`.
fn quarter_end(day: NaiveDate) -> NaiveDate {
    let start =
        NaiveDate::from_ymd_opt(day.year(), day.month0() / 3 * 3 + 1, 1).expect("a month's first");
    start
        .checked_add_months(chrono::Months::new(3))
        .and_then(|next| next.pred_opt())
        .expect("a quarter within the calendar")
}

/// The quarter ends whose deadline falls in a held set's window, oldest
/// first.
fn held_quarters(held: &[sets_store::HeldSet]) -> Vec<NaiveDate> {
    let mut quarters = BTreeSet::new();
    for (start, end) in held.iter().filter_map(|s| crate::window(&s.name)) {
        let mut q = quarter_end(start - DEADLINE);
        while q + DEADLINE <= end {
            if q + DEADLINE >= start {
                quarters.insert(q);
            }
            q = quarter_end(q.succ_opt().expect("a day after"));
        }
    }
    quarters.into_iter().collect()
}

/// The New York date of `at`: a line filed before it is knowable at `at`
/// (`reference::knowable`'s next New York midnight).
fn new_york_day(at: i64) -> NaiveDate {
    jiff::Timestamp::from_second(at)
        .ok()
        .and_then(|ts| ts.in_tz("America/New_York").ok())
        .and_then(|z| {
            let d = z.date();
            NaiveDate::from_ymd_opt(
                i32::from(d.year()),
                u32::from(d.month().unsigned_abs()),
                u32::from(d.day().unsigned_abs()),
            )
        })
        .unwrap_or_default()
}

/// The held quarters whose deadline has passed at `at`, oldest first.
fn quarters_at(held: &[sets_store::HeldSet], at: i64) -> Vec<NaiveDate> {
    let today = new_york_day(at);
    held_quarters(held)
        .into_iter()
        .filter(|q| *q + DEADLINE < today)
        .collect()
}

/// The answer's quarter and the one before it: `asked` where held, else the
/// newest.
fn answer_quarters(
    quarters: &[NaiveDate],
    asked: Option<NaiveDate>,
) -> Option<(NaiveDate, Option<NaiveDate>)> {
    let i = match asked {
        Some(q) => quarters.iter().position(|h| *h == q)?,
        None => quarters.len().checked_sub(1)?,
    };
    Some((quarters[i], i.checked_sub(1).map(|p| quarters[p])))
}

fn decimal(text: &str) -> Decimal {
    text.parse().unwrap_or_default()
}

/// The `summary` fields of a symbol's read: the newest filing date of a
/// `quarters` report held knowable at `at`, and the newest set's window end.
fn coverage(
    sets: &dyn sets_store::Sets,
    held: &[sets_store::HeldSet],
    quarters: &[NaiveDate],
    at: i64,
) -> Result<(Value, Value), VendorError> {
    let latest = if quarters.is_empty() {
        Vec::new()
    } else {
        sets.latest_filed(quarters, at, new_york_day(at))
            .map_err(store_error)?
    };
    Ok((
        json!(latest.into_iter().flatten().next()),
        json!(held.first().map(|s| s.window_end.to_string())),
    ))
}

/// A report's accession in a sets read.
struct Accession {
    filer: i64,
    name: Option<String>,
    quarter: NaiveDate,
    filed: NaiveDate,
    knowable: i64,
    total: Decimal,
}

/// A (filer, quarter)'s report: its accessions newest first, the total of
/// its lines, and its positions in the read's CUSIPs.
#[derive(Default)]
struct Held {
    accessions: Vec<(NaiveDate, String)>,
    name: Option<String>,
    total: Decimal,
    positions: BTreeMap<Key, Position>,
}

/// A line's change against `was`: shares, percent (none off zero) and status.
fn change(shares: Decimal, was: Decimal) -> (Decimal, Option<Decimal>, &'static str) {
    let change = shares - was;
    let status = match change.cmp(&Decimal::ZERO) {
        std::cmp::Ordering::Greater => "added",
        std::cmp::Ordering::Less => "reduced",
        std::cmp::Ordering::Equal => "unchanged",
    };
    (change, pct(change, was), status)
}

/// Whether `p` is a share position, not principal or an option: what counts
/// toward institutional ownership.
fn owned(p: &Position) -> bool {
    !p.principal && p.put_call.is_none()
}

/// Every filer's lines for `symbol`'s CUSIPs in the answer's quarter, each
/// line's change against the filer's report the quarter before, and the
/// summary over every held quarter: `{symbol, rows, summary}`. The top-up
/// ([`top_up`]) composes with the sets as a filer's own filings do: an
/// original or restatement replaces its quarter's report, an additive
/// amendment supplements it.
/// `pct_of_shares_out` and `institutional_pct` are the reference read's, off
/// the symbol's share count (`summary.quarters[].shares` its input).
async fn by_symbol(
    source: &Edgar,
    cx: &Cx,
    symbol: &str,
    asked: Option<NaiveDate>,
    at: i64,
) -> Result<Value, VendorError> {
    let sets = cx.sets()?;
    let held = sets.held().map_err(store_error)?;
    let listed = cx.listed_cusip(symbol).unwrap_or_else(|why| {
        log::warn!("listings: {why}");
        None
    });
    let cusips: Vec<String> = match &listed {
        Some(cusip) => vec![cusip.clone()],
        None => {
            let edgar = source.client()?;
            cx.call(async { edgar.cusips(symbol).await.map_err(error) })
                .await?
        }
    }
    .into_iter()
    .filter(|c| sets_store::is_cusip(c))
    .collect();
    let quarters = quarters_at(&held, at);
    if let Some(newest) = held.first()
        && !quarters.is_empty()
        && !cusips.is_empty()
    {
        top_up(source, cx, newest.window_end, at).await;
    }
    let (latest_filed, published) = coverage(&*sets, &held, &quarters, at)?;
    let summary = |cusip: Option<&String>, quarters: Vec<Value>| json!({ "cusip": cusip, "quarters": quarters, "latest_filed": latest_filed, "published": published });
    if quarters.is_empty() || cusips.is_empty() {
        let cusip = listed.as_ref().or(cusips.first());
        return Ok(json!({ "symbol": symbol, "rows": [], "summary": summary(cusip, Vec::new()) }));
    }

    let day = new_york_day(at);
    let accessions: HashMap<String, Accession> = sets
        .accessions(&quarters, at, day, &cusips)
        .map_err(store_error)?
        .into_iter()
        .filter_map(
            |(accession, filer, name, quarter, filed, total, accepted)| {
                let filed = NaiveDate::parse_from_str(&filed, "%Y-%m-%d").ok()?;
                Some((
                    accession,
                    Accession {
                        filer,
                        name,
                        quarter: NaiveDate::parse_from_str(&quarter, "%Y-%m-%d").ok()?,
                        filed,
                        knowable: reference::knowable(accepted, Some(filed), at),
                        total: decimal(&total),
                    },
                ))
            },
        )
        .collect();
    let mut lines = sets
        .lines(&quarters, at, day, &cusips)
        .map_err(store_error)?;
    let mut reports: BTreeMap<(i64, NaiveDate), Held> = BTreeMap::new();
    for (accession, a) in &accessions {
        let report = reports.entry((a.filer, a.quarter)).or_default();
        report.accessions.push((a.filed, accession.clone()));
        report.total += a.total;
        report.name = report.name.take().or_else(|| a.name.clone());
    }
    for report in reports.values_mut() {
        report.accessions.sort_by(|a, b| b.cmp(a));
    }
    // Newest filing first: a line's accession is the newest that states it.
    let filed = |accession: &str| accessions.get(accession).map(|a| a.filed);
    lines.sort_by(|a, b| filed(&b.0).cmp(&filed(&a.0)).then_with(|| b.0.cmp(&a.0)));
    let mut most: HashMap<String, usize> = HashMap::new();
    for (accession, cusip, put_call, issuer, class_title, principal, shares, value, ambiguous) in
        lines
    {
        let Some(a) = accessions.get(&accession) else {
            continue;
        };
        *most.entry(cusip.clone()).or_default() += 1;
        let report = reports.entry((a.filer, a.quarter)).or_default();
        let held = report
            .positions
            .entry((cusip.clone(), put_call.clone()))
            .or_insert_with(|| Position {
                cusip,
                put_call,
                issuer,
                class_title,
                principal,
                shares: Decimal::ZERO,
                value: Decimal::ZERO,
                knowable_utc: a.knowable,
                filed: Some(a.filed),
                accession: accession.clone(),
                ambiguous: false,
            });
        held.shares += decimal(&shares);
        held.value += decimal(&value);
        held.ambiguous |= ambiguous;
    }
    let cusip = listed.or_else(|| {
        cusips
            .iter()
            .max_by_key(|c| {
                (
                    most.get(*c).copied().unwrap_or(0),
                    std::cmp::Reverse((*c).clone()),
                )
            })
            .cloned()
    });

    let mut rows: Vec<(Decimal, i64, Value)> = Vec::new();
    let answered = answer_quarters(&quarters, asked);
    for ((filer, quarter, prior), report) in reports.iter().filter_map(|((filer, q), report)| {
        let (quarter, prior) = answered.filter(|(answer, _)| answer == q)?;
        Some(((filer, quarter, prior), report))
    }) {
        let before = prior.and_then(|p| reports.get(&(*filer, p)));
        let row = |p: &Position, change: Option<(Decimal, Option<Decimal>, &str)>| {
            json!({
                "accession": p.accession,
                "filer_cik": filer.to_string(),
                "filer_name": report.name,
                "quarter": quarter.to_string(),
                "knowable_utc": p.knowable_utc,
                "filed": p.filed.map(|d| d.to_string()),
                "symbol": symbol,
                "cusip": p.cusip,
                "issuer": p.issuer,
                "class_title": p.class_title,
                "put_call": p.put_call,
                "principal": p.principal,
                "shares": dec(p.shares),
                "value": dec(p.value),
                "change_shares": change.map(|(c, _, _)| dec(c)),
                "change_pct": change.and_then(|(_, c, _)| c).map(dec),
                "status": change.map(|(_, _, s)| s),
                "pct_of_portfolio": pct(p.value, report.total).map(dec),
            })
        };
        for p in report.positions.values() {
            let status =
                before.map(
                    |was| match was.positions.get(&(p.cusip.clone(), p.put_call.clone())) {
                        Some(w) => change(p.shares, w.shares),
                        None => (p.shares, None, "new"),
                    },
                );
            rows.push((p.value, *filer, row(p, status)));
        }
        let Some(was) = before else { continue };
        let Some((filed, lead)) = report.accessions.last().cloned() else {
            continue;
        };
        for (key, w) in &was.positions {
            if report.positions.contains_key(key) {
                continue;
            }
            let out = Position {
                shares: Decimal::ZERO,
                value: Decimal::ZERO,
                accession: lead.clone(),
                filed: Some(filed),
                knowable_utc: accessions.get(&lead).map_or_else(
                    || reference::knowable(None, Some(filed), at),
                    |a| a.knowable,
                ),
                ambiguous: false,
                ..w.clone()
            };
            rows.push((
                Decimal::ZERO,
                *filer,
                row(
                    &out,
                    Some((-w.shares, pct(-w.shares, w.shares), "sold_out")),
                ),
            ));
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let figures: Vec<Value> = quarters
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let before = i.checked_sub(1).map(|p| quarters[p]);
            let mut holders = BTreeSet::new();
            let mut shares = Decimal::ZERO;
            let mut counts = [0_u64; 4];
            for ((filer, _), report) in reports.iter().filter(|((_, held), _)| held == q) {
                let was = before.and_then(|b| reports.get(&(*filer, b)));
                for p in report.positions.values().filter(|p| owned(p)) {
                    if !p.shares.is_zero() {
                        holders.insert(*filer);
                        shares += p.shares;
                    }
                    if let Some(was) = was {
                        match was.positions.get(&(p.cusip.clone(), None)) {
                            None => counts[0] += 1,
                            Some(w) => match change(p.shares, w.shares).2 {
                                "added" => counts[1] += 1,
                                "reduced" => counts[2] += 1,
                                _ => {}
                            },
                        }
                    }
                }
                for (key, _) in was
                    .into_iter()
                    .flat_map(|w| &w.positions)
                    .filter(|(_, w)| owned(w))
                {
                    if !report.positions.contains_key(key) {
                        counts[3] += 1;
                    }
                }
            }
            let count = |n: u64| before.map(|_| n);
            json!({
                "quarter": q.to_string(),
                "institutional_pct": null,
                "holders": holders.len(),
                "new": count(counts[0]),
                "added": count(counts[1]),
                "reduced": count(counts[2]),
                "sold_out": count(counts[3]),
                "shares": dec(shares),
            })
        })
        .collect();
    Ok(json!({
        "symbol": symbol,
        "rows": rows.into_iter().map(|(_, _, row)| row).collect::<Vec<_>>(),
        "summary": summary(cusip.as_ref(), figures),
    }))
}

/// The directory at the answer's quarter: `{rows: [], summary: {funds,
/// most_bought, most_sold}}`, the 50 largest filers by report total and the
/// 20 CUSIPs most bought and most sold by net value against the quarter
/// before, over filers with a report in both, share lines only (an option's
/// value is its underlying's).
async fn directory(
    source: &Edgar,
    cx: &Cx,
    asked: Option<NaiveDate>,
    at: i64,
) -> Result<Value, VendorError> {
    let sets = cx.sets()?;
    let held = sets.held().map_err(store_error)?;
    let quarters = quarters_at(&held, at);
    let empty =
        json!({ "rows": [], "summary": { "funds": [], "most_bought": [], "most_sold": [] } });
    let (Some((quarter, prior)), Some(newest)) = (answer_quarters(&quarters, asked), held.first())
    else {
        return Ok(empty);
    };
    let (day, through) = (new_york_day(at), newest.window_end);
    let funds: Vec<Value> = sets
        .funds(quarter, at, day, through)
        .map_err(store_error)?
        .into_iter()
        .map(|(filer, name, value, positions)| {
            json!({ "filer_cik": filer.to_string(), "filer_name": name, "value": dec(decimal(&value)),
                    "positions": positions, "quarter": quarter.to_string() })
        })
        .collect();
    let Some(prior) = prior else {
        return Ok(
            json!({ "rows": [], "summary": { "funds": funds, "most_bought": [], "most_sold": [] } }),
        );
    };
    let mut flows = sets
        .flows(prior, quarter, at, day, through)
        .map_err(store_error)?;
    flows.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let bought: Vec<_> = flows.iter().filter(|f| f.2 > 0.0).take(20).collect();
    let sold: Vec<_> = flows.iter().rev().filter(|f| f.2 < 0.0).take(20).collect();
    let named: Vec<String> = bought.iter().chain(&sold).map(|f| f.0.clone()).collect();
    let symbols = cusip::symbols(source, cx, &named).await;
    let item =
        |(cusip, issuer, net, buying, selling): &&(String, Option<String>, f64, i64, i64)| {
            json!({
                "cusip": cusip,
                "symbol": symbols.get(cusip),
                "issuer": issuer,
                "net_value": Decimal::from_f64(*net).map(|n| dec(n.round_dp(2))),
                "funds_buying": buying,
                "funds_selling": selling,
            })
        };
    Ok(json!({ "rows": [], "summary": {
        "funds": funds,
        "most_bought": bought.iter().map(item).collect::<Vec<_>>(),
        "most_sold": sold.iter().map(item).collect::<Vec<_>>(),
    }}))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::source::testing::Seat;
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
    use taji_trading::hub::fake;
    use taji_trading::hub::store::Store;

    async fn read_filer(edgar: &Edgar, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        let raw = raw(edgar, cx, ask).await?;
        let pages = Pages::of(&raw.pages).map_err(VendorError::Vendor)?;
        assemble(&pages, ask)?.done().map_err(VendorError::Vendor)
    }

    /// Plain values. Filer 1's reports: 2026-06-30 (A) and 2026-03-31 (B);
    /// 2025-12-31 holds a notice only.
    fn fund(name: &str, args: &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let row = |accession: &str, form: &str, filed: &str, accepted: &str, period: &str| {
            json!({"accession": accession, "cik": "1", "company": "Fixture Capital", "form": form,
                "filed": filed, "accepted": accepted, "period": period, "items": [],
                "primary_doc_description": null, "url": null})
        };
        let line = |cusip: &str, shares: i64, value: i64| {
            json!({"cusip": cusip, "put_call": null, "issuer": format!("{cusip} Inc"),
                "class_title": "COM", "principal": false, "shares": shares, "value": value})
        };
        Ok(match name {
            "index" if args[0] == 1 => json!([
                row(
                    "A",
                    "13F-HR",
                    "2026-08-13",
                    "2026-08-13T20:00:00+00:00",
                    "2026-06-30"
                ),
                row(
                    "B",
                    "13F-HR",
                    "2026-05-14",
                    "2026-05-14T20:00:00+00:00",
                    "2026-03-31"
                ),
                row(
                    "NT",
                    "13F-NT",
                    "2026-02-12",
                    "2026-02-12T20:00:00+00:00",
                    "2025-12-31"
                ),
            ]),
            "index" => json!([]),
            "report" => {
                let accession = args[4].as_str().unwrap_or_default();
                let lines = match accession {
                    "A" => [
                        line("000000AA0", 150, 33000),
                        line("000000BB8", 30, 12000),
                        line("000000EE2", 40, 5000),
                        line("999999999", 200, 1200),
                    ],
                    "B" => [
                        line("000000AA0", 100, 20000),
                        line("000000BB8", 50, 20000),
                        line("000000FF9", 10, 2000),
                        line("999999999", 200, 1000),
                    ],
                    _ => {
                        return Err(taji_plugin::vendor::python::CallError::Python(format!(
                            "KeyError: '{accession}'"
                        )));
                    }
                };
                json!({"accession": accession, "filer_name": "Fixture Capital LP", "amendment": null,
                    "ambiguous": accession == "B", "lines": lines})
            }
            "tickers" => {
                let found = (args[0].as_array().into_iter().flatten())
                    .filter(|c| *c == "000000EE2")
                    .map(|c| (c.as_str().unwrap_or_default().to_string(), "NVDA".into()));
                Value::Object(found.collect())
            }
            _ => return Err(crate::source::testing::no_function(name)),
        })
    }

    fn seated(
        answer: fn(&str, &Value) -> Result<Value, taji_plugin::vendor::python::CallError>,
    ) -> (Seat, Arc<Edgar>) {
        crate::source::testing::edgar_over(crate::source::testing::edgar_fake(answer))
    }

    fn ask(filer: &str, words: &[(&str, &str)], at: Option<i64>) -> Unit {
        let mut ask =
            crate::source::testing::now_ask(DataProduct::Holdings, InstrumentClass::Equity);
        ask.words.insert("filer".into(), filer.into());
        ask.words
            .extend(words.iter().map(|(k, v)| ((*k).into(), (*v).into())));
        ask.to = at;
        ask
    }

    fn by_cusip(body: &Value) -> HashMap<String, Value> {
        body["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|r| (r["cusip"].as_str().expect("cusip").to_string(), r.clone()))
            .collect()
    }

    fn seed_listings(store: &Store) {
        fake::execute(
            store,
            "INSERT INTO listings (symbol, class, delisted, built_utc, cusip, sector) VALUES
             ('AAPL', 'equity', false, 1, '000000AA0', 'Information Technology'),
             ('MSFT', 'equity', false, 1, '000000BB8', 'Information Technology')",
        )
        .expect("listings");
    }

    /// A line's change is its shares less the prior report's, a new line has
    /// no percent, a prior line the report lacks is a row of zero shares, and
    /// the summary's figures are their documented formulas.
    #[tokio::test]
    async fn a_filers_latest_quarter_answers_every_line_with_status_and_the_summary() {
        let (hub, edgar) = seated(fund);
        let cx = hub.cx(crate::provider());
        seed_listings(&hub.store);
        let body = read_filer(&edgar, &cx, &ask("0000000001", &[], None))
            .await
            .expect("read");
        let rows = by_cusip(&body);
        assert_eq!(rows.len(), 5, "{body}");
        let status = |cusip: &str| rows[cusip]["status"].as_str().expect("status").to_string();
        assert_eq!(status("000000AA0"), "added");
        assert_eq!(status("000000BB8"), "reduced");
        assert_eq!(status("000000EE2"), "new");
        assert_eq!(status("999999999"), "unchanged");
        assert_eq!(status("000000FF9"), "sold_out");
        let aapl = &rows["000000AA0"];
        assert_eq!(
            (
                aapl["symbol"].as_str(),
                aapl["change_shares"].as_str(),
                aapl["change_pct"].as_str()
            ),
            (Some("AAPL"), Some("50"), Some("50"))
        );
        assert_eq!(aapl["pct_of_portfolio"], "64.453125");
        assert_eq!(rows["000000BB8"]["change_pct"], "-40");
        assert_eq!(rows["000000EE2"]["change_pct"], Value::Null);
        assert_eq!(rows["000000EE2"]["symbol"], "NVDA");
        let gone = &rows["000000FF9"];
        assert_eq!(
            (
                gone["shares"].as_str(),
                gone["value"].as_str(),
                gone["change_shares"].as_str(),
                gone["change_pct"].as_str()
            ),
            (Some("0"), Some("0"), Some("-10"), Some("-100"))
        );
        assert_eq!(
            (gone["accession"].as_str(), gone["quarter"].as_str()),
            (Some("A"), Some("2026-06-30"))
        );

        // bought 11,000 + 5,000, sold 8,000 + 2,000: 10,000 of an average 47,100.
        let summary = &body["summary"];
        assert_eq!(summary["value"], "51200");
        assert_eq!(summary["positions"], 4);
        assert_eq!(summary["top10_pct"], "100");
        assert!(
            summary["turnover"]
                .as_str()
                .unwrap()
                .starts_with("21.23142250"),
            "{summary}"
        );
        assert_eq!(
            summary["sectors"],
            json!([{"name": "Information Technology", "pct": "87.890625"}, {"name": "Other", "pct": "12.109375"}])
        );

        let batch = taji_trading::hub::fake::typed(
            DataProduct::Holdings,
            InstrumentClass::Equity,
            Some(crate::provider()),
            &body,
        )
        .expect("typed");
        assert_eq!(batch.num_rows(), 5);
        let said = taji_plugin::vendor::brokerage::read::meta::of(
            &batch,
            taji_plugin::vendor::brokerage::read::meta::SUMMARY,
        );
        assert_eq!(
            serde_json::from_str::<Value>(said.expect("summary")).unwrap(),
            *summary
        );
    }

    /// A quarter asked for is that report, its change against the one before
    /// (none without one: nothing is compared), and a unit that was a guess
    /// is said on its lines.
    #[tokio::test]
    async fn an_asked_quarter_without_a_prior_compares_nothing() {
        let (hub, edgar) = seated(fund);
        let cx = hub.cx(crate::provider());
        let body = read_filer(&edgar, &cx, &ask("1", &[("quarter", "2026-03-31")], None))
            .await
            .expect("read");
        let rows = by_cusip(&body);
        assert_eq!(rows.len(), 4);
        let aapl = &rows["000000AA0"];
        assert_eq!(
            (&aapl["status"], &aapl["change_shares"], &aapl["change_pct"]),
            (&Value::Null, &Value::Null, &Value::Null)
        );
        assert_eq!(body["summary"]["turnover"], Value::Null);
        assert_eq!(body["summary"]["value"], "43000");
    }

    /// A notice names itself in the summary and has no rows; a filer with no
    /// 13F, an unknown quarter and a read before every report are rows none,
    /// no summary.
    #[tokio::test]
    async fn a_notice_and_an_absent_report_have_no_rows() {
        let (hub, edgar) = seated(fund);
        let cx = hub.cx(crate::provider());
        let notice = read_filer(&edgar, &cx, &ask("1", &[("quarter", "2025-12-31")], None))
            .await
            .expect("read");
        assert!(notice["rows"].as_array().unwrap().is_empty());
        assert_eq!(
            notice["summary"],
            json!({"notice": {"accession": "NT", "form": "13F-NT", "filed": "2026-02-12"}})
        );
        for ask in [
            ask("2", &[], None),
            ask("1", &[("quarter", "2024-12-31")], None),
            ask("1", &[], Some(1_700_000_000)),
        ] {
            let body = read_filer(&edgar, &cx, &ask).await.expect("read");
            assert!(body["rows"].as_array().unwrap().is_empty(), "{body}");
            assert!(body.get("summary").is_none(), "{body}");
        }
    }

    /// One period's reports: a restatement replaces what it follows, an
    /// additive amendment supplements the report before it.
    fn amended(name: &str, args: &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let row = |accession: &str, form: &str, accepted: &str| {
            json!({"accession": accession, "cik": "1", "company": null, "form": form, "filed": accepted,
                "accepted": format!("{accepted}T20:00:00+00:00"), "period": "2026-06-30", "items": [],
                "primary_doc_description": null, "url": null})
        };
        let line = |cusip: &str, shares: i64| {
            json!({"cusip": cusip, "put_call": null, "issuer": null, "class_title": null,
                "principal": false, "shares": shares, "value": shares * 10})
        };
        Ok(match name {
            "index" => json!([
                row("R", "13F-HR/A", "2026-08-20"),
                row("N", "13F-HR/A", "2026-08-10"),
                row("O", "13F-HR", "2026-08-01"),
            ]),
            "report" => {
                let accession = args[4].as_str().unwrap_or_default();
                let (amendment, lines) = match accession {
                    "O" => (None, vec![line("X", 10)]),
                    "N" => (Some("NEW HOLDINGS"), vec![line("Y", 5)]),
                    "R" => (Some("RESTATEMENT"), vec![line("X", 12), line("Z", 1)]),
                    _ => {
                        return Err(taji_plugin::vendor::python::CallError::Python(format!(
                            "KeyError: '{accession}'"
                        )));
                    }
                };
                json!({"accession": accession, "filer_name": null, "amendment": amendment,
                    "ambiguous": false, "lines": lines})
            }
            "tickers" => json!({}),
            _ => return Err(crate::source::testing::no_function(name)),
        })
    }

    /// The read at an instant sees only what was accepted by it.
    #[tokio::test]
    async fn a_restatement_replaces_and_an_additive_amendment_adds() {
        let (hub, edgar) = seated(amended);
        let cx = hub.cx(crate::provider());
        let at = |day: &str| {
            Some(
                format!("{day}T23:00:00Z")
                    .parse::<jiff::Timestamp>()
                    .unwrap()
                    .as_second(),
            )
        };
        let held = |body: &Value| {
            let mut held: Vec<(String, String, String)> = by_cusip(body)
                .into_iter()
                .map(|(cusip, r)| {
                    let said = |k: &str| r[k].as_str().unwrap().to_string();
                    (cusip, said("shares"), said("accession"))
                })
                .collect();
            held.sort();
            held
        };
        let line = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let cases = [
            (
                "2026-08-25",
                vec![line("X", "12", "R"), line("Z", "1", "R")],
            ),
            (
                "2026-08-15",
                vec![line("X", "10", "O"), line("Y", "5", "N")],
            ),
            ("2026-08-05", vec![line("X", "10", "O")]),
            ("2026-07-30", vec![]),
        ];
        for (day, want) in cases {
            let body = read_filer(&edgar, &cx, &ask("1", &[], at(day)))
                .await
                .expect("read");
            assert_eq!(held(&body), want, "at {day}");
        }
    }

    /// A filer and a symbol together, and a malformed word, are the ask's.
    #[tokio::test]
    async fn a_symbol_is_not_a_filer() {
        let (hub, edgar) = seated(fund);
        let cx = hub.cx(crate::provider());
        let mut by_symbol = ask("1", &[], None);
        by_symbol.asked = "equity:AAPL".parse().ok();
        assert!(matches!(
            read_filer(&edgar, &cx, &by_symbol).await,
            Err(VendorError::Ask(_))
        ));
        let bad = ask("apple", &[], None);
        assert!(matches!(
            read_filer(&edgar, &cx, &bad).await,
            Err(VendorError::Ask(_))
        ));
        let bad = ask("1", &[("quarter", "2026-Q2")], None);
        assert!(matches!(
            read_filer(&edgar, &cx, &bad).await,
            Err(VendorError::Ask(_))
        ));
        let mut bad =
            crate::source::testing::now_ask(DataProduct::Holdings, InstrumentClass::Equity);
        bad.words.insert("quarters".into(), "9".into());
        assert!(matches!(
            read(&edgar, &cx, &bad).await,
            Err(VendorError::Ask(_))
        ));
    }

    fn evening(day: &str) -> Option<i64> {
        Some(
            format!("{day}T23:00:00Z")
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_second(),
        )
    }

    #[test]
    fn a_quarter_is_held_by_the_set_holding_its_deadline() {
        let set = |name: &str| sets_store::HeldSet {
            name: name.into(),
            window_end: NaiveDate::from_ymd_opt(2000, 1, 1).unwrap(),
            loaded_utc: 0,
        };
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(
            held_quarters(&[set("01jun2026-31aug2026"), set("01mar2026-31may2026")]),
            [d("2026-03-31"), d("2026-06-30")]
        );
        // A two-month window and a calendar quarter's set.
        assert_eq!(
            held_quarters(&[set("01jan2024-29feb2024")]),
            [d("2023-12-31")]
        );
        assert_eq!(held_quarters(&[set("2023q4")]), [d("2023-09-30")]);
        let at = |day: &str| evening(day).unwrap();
        let both = [set("01jun2026-31aug2026"), set("01mar2026-31may2026")];
        assert_eq!(quarters_at(&both, at("2026-08-14")), [d("2026-03-31")]);
        assert_eq!(
            quarters_at(&both, at("2026-08-15")),
            [d("2026-03-31"), d("2026-06-30")]
        );
        assert_eq!(
            quarters_at(&both, at("2026-05-01")),
            Vec::<NaiveDate>::new()
        );
    }
}
