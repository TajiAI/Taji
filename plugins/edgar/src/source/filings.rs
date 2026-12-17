//! The `filings` index: a symbol's filings through edgartools
//! ([`crate::Edgar`]) filtered by its words, EDGAR's full-text search,
//! each row's flags and event, and the shared seams the SEC products read
//! through, the filer's whole index ([`indexed`]) and the newest filings of a
//! form ([`latest_indexed`]).

use std::collections::HashMap;

use crate::{Filing, Who};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::brokerage::reference::{self, knowable};
use taji_plugin::vendor::brokerage::traits::Raw;

use super::Edgar;
use super::fundamentals::date;
use super::raw::{FILINGS_FORMAT, Pages, Step, call, who_json};
use super::{Fresh, Listed, accession_of, error, listing_key, listing_with};
use taji_plugin::Cx;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;

/// Every filing of `who` and of the filers of its history, newest first
/// ([`crate::Edgar::index`]), as listed through `at` (now without):
/// the store's listing, else SEC's whole index appended to it. Forms, spans
/// and counts are the caller's filters.
///
/// # Errors
/// A vendor refusal, or no seated edgartools.
pub(crate) async fn index(
    source: &Edgar,
    cx: &Cx,
    who: &Who,
    at: Option<i64>,
) -> Result<Vec<Filing>, VendorError> {
    let mut rows = index_listing(source, cx, who, at).await?.rows;
    newest_first(&mut rows);
    Ok(rows)
}

async fn index_listing(
    source: &Edgar,
    cx: &Cx,
    who: &Who,
    at: Option<i64>,
) -> Result<Listed<Filing>, VendorError> {
    let words = match who {
        Who::Symbol(symbol) => symbol.clone(),
        Who::Cik(cik) => format!("cik{cik}"),
    };
    let at = at.unwrap_or_else(|| taji_plugin::clock::now().as_second());
    let key = listing_key(DataProduct::Filings, words);
    listing_with(cx, &key, at, accession_of, |_| async {
        let edgar = source.client()?;
        let calls = cx
            .call(async { edgar.index_pages(who).await.map_err(error) })
            .await?;
        let texts: Vec<&String> = calls.iter().map(|(_, text)| text).collect();
        Ok(Fresh {
            rows: crate::index_of(&texts).map_err(error)?,
            pages: calls
                .into_iter()
                .map(|(who, text)| (call("index", json!({ "who": who_json(&who) })), text))
                .collect(),
        })
    })
    .await
}

/// `who`'s index ([`index`]) as pages: the store's listing, then the calls.
///
/// # Errors
/// As [`index`].
pub(super) async fn indexed(
    source: &Edgar,
    cx: &Cx,
    pages: &mut Pages,
    who: &Who,
    at: Option<i64>,
) -> Result<(), VendorError> {
    let kept = index_listing(source, cx, who, at).await?;
    pages.listing(&kept.stored, kept.pages)
}

/// The newest `limit` filings of `forms` market-wide
/// ([`crate::Edgar::latest`]), as pages: the store's listing, then the
/// call, as listed through the read's instant. `at` is [`latest_of`]'s.
///
/// # Errors
/// As [`index`].
pub(super) async fn latest_indexed(
    source: &Edgar,
    cx: &Cx,
    pages: &mut Pages,
    forms: &[&str],
    limit: usize,
    at: Option<i64>,
) -> Result<(), VendorError> {
    let before = at.and_then(new_york_day);
    let words = format!("latest={}&limit={limit}&before={before:?}", forms.join(","));
    let key = listing_key(DataProduct::Filings, words);
    let read_at = at.unwrap_or_else(|| taji_plugin::clock::now().as_second());
    let kept = listing_with(cx, &key, read_at, accession_of, |_| async {
        let edgar = source.client()?;
        let text = cx
            .call(async { edgar.latest_json(forms, limit, before).await.map_err(error) })
            .await?;
        let params = json!({ "forms": forms, "limit": limit, "before": before });
        Ok(Fresh {
            rows: crate::filings_of(&text).map_err(error)?,
            pages: vec![(call("latest", params), text)],
        })
    })
    .await?;
    pages.listing(&kept.stored, kept.pages)
}

/// The newest `limit` of `rows` (a [`latest_indexed`] listing), newest first.
/// With `at`, those filed before its New York day, so each is knowable at
/// it; a row knowable after it is dropped.
pub(super) fn latest_of(mut rows: Vec<Filing>, limit: usize, at: Option<i64>) -> Vec<Filing> {
    newest_first(&mut rows);
    rows.truncate(limit);
    if let Some(at) = at {
        rows.retain(|f| knowable_at(f) <= at);
    }
    rows
}

/// `rows` as SEC's index orders them: newest filed, then newest accepted.
pub(super) fn newest_first(rows: &mut [Filing]) {
    rows.sort_by(|a, b| (&b.filed, &b.accepted).cmp(&(&a.filed, &a.accepted)));
}

/// When `filing` is knowable: its acceptance, else the end of its filing date.
pub(super) fn knowable_at(filing: &Filing) -> i64 {
    let accepted = filing
        .accepted
        .as_deref()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.timestamp());
    knowable(accepted, date(&json!(filing.filed)), i64::MAX)
}

/// A read's rows: `limit`'s default.
const LIMIT: usize = 100;

/// EFTS's first day, a text read's `from` without one.
const EFTS_FROM: &str = "2001-01-01";

/// The 8-K items a row flags: non-reliance on past statements, an officer or
/// director change.
pub(crate) const FLAGGED: [&str; 2] = ["4.02", "5.02"];

/// The index words a read filters on: `forms` (an amendment its own form),
/// `items` (any of them), `period` (the period of report), and `from`/`to`
/// on when a filing is knowable.
struct Filter {
    forms: Option<Vec<String>>,
    items: Option<Vec<String>>,
    period: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
}

impl Filter {
    fn of(ask: &Unit) -> Self {
        let list = |word: &str| {
            ask.words.get(word).map(|v| {
                v.split(',')
                    .map(|s| s.trim().to_uppercase())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
        };
        Self {
            forms: list("forms"),
            items: list("items"),
            period: ask.words.get("period").map(|p| p.trim().to_string()),
            from: ask.from,
            to: ask.to,
        }
    }

    fn keeps(&self, f: &Filing) -> bool {
        let known = knowable_at(f);
        self.forms
            .as_ref()
            .is_none_or(|forms| forms.contains(&f.form))
            && self
                .items
                .as_ref()
                .is_none_or(|items| f.items.iter().any(|i| items.contains(i)))
            && self
                .period
                .as_ref()
                .is_none_or(|p| f.period.as_ref() == Some(p))
            && self.from.is_none_or(|from| known >= from)
            && self.to.is_none_or(|to| known < to)
    }
}

/// `f`'s values in a read body.
fn row_of(f: &Filing) -> Value {
    json!({ "accession": f.accession, "cik": f.cik, "company": f.company, "form": f.form,
        "filed": f.filed, "accepted": f.accepted, "period": f.period, "items": f.items,
        "primary_doc_description": f.primary_doc_description, "url": f.url,
        "fiscal_year_end": f.fiscal_year_end })
}

/// `ask`'s filings by full text, which nothing keeps: one EFTS page
/// ([`search`]).
pub(super) async fn read(
    source: &Edgar,
    cx: &Cx,
    ask: &Unit,
    symbol: Option<&str>,
) -> Result<Value, VendorError> {
    let query = (ask.words.get("text")).ok_or_else(|| VendorError::Vendor("no text".into()))?;
    search(source, cx, ask, symbol, query, ask.limit.unwrap_or(LIMIT)).await
}

/// `symbol`'s index as the store keeps it raw ([`Pages`]).
pub(super) async fn raw(
    source: &Edgar,
    cx: &Cx,
    ask: &Unit,
    symbol: &str,
) -> Result<Raw, VendorError> {
    let mut pages = Pages::new(taji_plugin::clock::now().as_second());
    indexed(
        source,
        cx,
        &mut pages,
        &Who::Symbol(symbol.to_string()),
        ask.to,
    )
    .await?;
    pages.narrow(|all| {
        let mut kept: Vec<Filing> = answered(&all, ask).cloned().collect();
        kept.extend(all.into_iter().filter(anchors));
        kept
    })?;
    Ok(pages.into_raw(FILINGS_FORMAT))
}

/// The rows of `all` that `ask`'s filters and `limit` leave.
fn answered<'a>(all: &'a [Filing], ask: &Unit) -> impl Iterator<Item = &'a Filing> + use<'a> {
    let filter = Filter::of(ask);
    all.iter()
        .filter(move |f| filter.keeps(f))
        .take(ask.limit.unwrap_or(LIMIT))
}

/// Whether [`event`] places an 8-K by `f`.
fn anchors(f: &Filing) -> bool {
    matches!(f.form.as_str(), "10-Q" | "10-K")
}

/// `symbol`'s index, newest first, filtered by the index words and cut to
/// `limit` (100 without), a body of `rows` each one [`crate::Filing`]'s
/// values and `anchors`, every 10-Q and 10-K of the unfiltered index
/// (`period`, `filed`) that [`event`] places an 8-K by. An unknown symbol has
/// none.
pub(super) fn assemble(pages: &Pages, ask: &Unit, symbol: &str) -> Result<Step, VendorError> {
    let all = pages.filings()?;
    let rows: Vec<Value> = answered(&all, ask).map(row_of).collect();
    let anchors: Vec<Value> = all
        .iter()
        .filter(|f| anchors(f))
        .map(|f| json!({ "period": f.period, "filed": f.filed }))
        .collect();
    Ok(Step::Done(
        json!({ "symbol": symbol, "rows": rows, "anchors": anchors }),
    ))
}

/// The filings among `accessions` an index listing in the store holds.
fn listed(cx: &Cx, accessions: &[&str]) -> Vec<Filing> {
    // A listing's row is its filing's JSON, the accession matched as written.
    let wanted: Vec<String> = accessions
        .iter()
        .filter(|a| a.chars().all(|c| c.is_ascii_digit() || c == '-'))
        .map(|a| format!("\"accession\":\"{a}\""))
        .collect();
    cx.rows_holding(DataProduct::Filings, &wanted)
        .unwrap_or_else(|why| {
            log::warn!("edgar: listings unread ({why})");
            Vec::new()
        })
        .iter()
        .filter_map(|row| serde_json::from_str(row).ok())
        .collect()
}

/// The New York date of `at`, UTC seconds.
fn new_york_day(at: i64) -> Option<chrono::NaiveDate> {
    let day = jiff::Timestamp::from_second(at)
        .ok()?
        .in_tz("America/New_York")
        .ok()?
        .date();
    chrono::NaiveDate::from_ymd_opt(day.year().into(), day.month() as u32, day.day() as u32)
}

/// One EFTS page of `query` over `symbol`'s filings or every company's, filed
/// within the ask's span (EFTS's first day to today without), then filtered
/// as an index read. A hit is accepted when its issuer's index, read for a
/// symbol, else one the store holds, holds its accession. `total` is EFTS's.
async fn search(
    source: &Edgar,
    cx: &Cx,
    ask: &Unit,
    symbol: Option<&str>,
    query: &str,
    limit: usize,
) -> Result<Value, VendorError> {
    let today = taji_plugin::clock::now().as_second();
    let start = ask
        .from
        .and_then(new_york_day)
        .unwrap_or_else(|| EFTS_FROM.parse().expect("a date"));
    // `to` is exclusive: its date is the day before the instant's.
    let end = new_york_day(ask.to.map_or(today, |to| to - 1)).unwrap_or(start);
    let filter = Filter::of(ask);
    let forms = filter.forms.clone().unwrap_or_default();
    let who = symbol.map(|s| Who::Symbol(s.to_string()));
    let edgar = source.client()?;
    let found = cx
        .call(async {
            edgar
                .search(query, &forms, who.as_ref(), (start, end.max(start)), limit)
                .await
                .map_err(error)
        })
        .await?;
    let mut accepted: HashMap<String, String> = HashMap::new();
    let mut add = |rows: &[Filing]| {
        for f in rows {
            if let Some(at) = &f.accepted {
                accepted.insert(f.accession.clone(), at.clone());
            }
        }
    };
    if let Some(who) = &who {
        add(&index(source, cx, who, ask.to).await?);
    } else {
        let accessions: Vec<&str> = found
            .hits
            .iter()
            .map(|h| h.filing.accession.as_str())
            .collect();
        add(&listed(cx, &accessions));
    }
    let rows: Vec<Value> = found
        .hits
        .into_iter()
        .map(|mut hit| {
            hit.filing.accepted = accepted.get(&hit.filing.accession).cloned();
            hit
        })
        .filter(|hit| filter.keeps(&hit.filing))
        .take(limit)
        .map(|hit| {
            let mut row = row_of(&hit.filing);
            row["symbols"] = json!(hit.symbols);
            if let Some(s) = hit.snippet {
                row["snippet_before"] = s.before.into();
                row["snippet_hit"] = s.hit.into();
                row["snippet_after"] = s.after.into();
            }
            row
        })
        .collect();
    Ok(json!({ "symbol": symbol, "text": query, "total": found.total, "rows": rows }))
}

/// SEC's names of the Form 8-K items (Form 8-K, General Instructions B).
const ITEMS: &[(&str, &str)] = &[
    ("1.01", "Entry into a Material Definitive Agreement"),
    ("1.02", "Termination of a Material Definitive Agreement"),
    ("1.03", "Bankruptcy or Receivership"),
    (
        "1.04",
        "Mine Safety - Reporting of Shutdowns and Patterns of Violations",
    ),
    ("1.05", "Material Cybersecurity Incidents"),
    ("2.01", "Completion of Acquisition or Disposition of Assets"),
    ("2.02", "Results of Operations and Financial Condition"),
    (
        "2.03",
        "Creation of a Direct Financial Obligation or an Obligation under an Off-Balance Sheet \
         Arrangement of a Registrant",
    ),
    (
        "2.04",
        "Triggering Events That Accelerate or Increase a Direct Financial Obligation or an \
         Obligation under an Off-Balance Sheet Arrangement",
    ),
    ("2.05", "Costs Associated with Exit or Disposal Activities"),
    ("2.06", "Material Impairments"),
    (
        "3.01",
        "Notice of Delisting or Failure to Satisfy a Continued Listing Rule or Standard; Transfer \
         of Listing",
    ),
    ("3.02", "Unregistered Sales of Equity Securities"),
    (
        "3.03",
        "Material Modification to Rights of Security Holders",
    ),
    ("4.01", "Changes in Registrant's Certifying Accountant"),
    (
        "4.02",
        "Non-Reliance on Previously Issued Financial Statements or a Related Audit Report or \
         Completed Interim Review",
    ),
    ("5.01", "Changes in Control of Registrant"),
    (
        "5.02",
        "Departure of Directors or Certain Officers; Election of Directors; Appointment of Certain \
         Officers; Compensatory Arrangements of Certain Officers",
    ),
    (
        "5.03",
        "Amendments to Articles of Incorporation or Bylaws; Change in Fiscal Year",
    ),
    (
        "5.04",
        "Temporary Suspension of Trading Under Registrant's Employee Benefit Plans",
    ),
    (
        "5.05",
        "Amendments to the Registrant's Code of Ethics, or Waiver of a Provision of the Code of \
         Ethics",
    ),
    ("5.06", "Change in Shell Company Status"),
    (
        "5.07",
        "Submission of Matters to a Vote of Security Holders",
    ),
    ("5.08", "Shareholder Director Nominations"),
    ("6.01", "ABS Informational and Computational Material"),
    ("6.02", "Change of Servicer or Trustee"),
    (
        "6.03",
        "Change in Credit Enhancement or Other External Support",
    ),
    ("6.04", "Failure to Make a Required Distribution"),
    ("6.05", "Securities Act Updating Disclosure"),
    ("6.06", "Static Pool"),
    ("7.01", "Regulation FD Disclosure"),
    ("8.01", "Other Events"),
    ("9.01", "Financial Statements and Exhibits"),
];

/// How far a 10-Q's or 10-K's period of report may sit from its quarter's
/// nominal end: a 52/53-week year ends on a weekday near it, and a
/// 12/12/12/16-week one ends its Q3 three weeks before. Nominal ends are at
/// least 84 days apart, so the nearest within this is unique.
const NEAR_DAYS: i64 = 31;

/// The fiscal quarter ends about `near`: for each fiscal year ending in
/// `near`'s year or either side, its end (`year_end`, `MMDD`) and the days 3,
/// 6 and 9 months before it, each with its quarter and fiscal year.
fn quarter_ends(year_end: &str, near: chrono::NaiveDate) -> Vec<(chrono::NaiveDate, u32, i32)> {
    use chrono::{Datelike, Months, NaiveDate};
    let (Ok(month), Ok(day)) = (
        year_end.get(..2).unwrap_or("").parse::<u32>(),
        year_end.get(2..4).unwrap_or("").parse::<u32>(),
    ) else {
        return Vec::new();
    };
    let mut ends = Vec::new();
    for year in near.year() - 1..=near.year() + 1 {
        // A February 29 year end is the 28th in a common year.
        let Some(end) = NaiveDate::from_ymd_opt(year, month, day)
            .or_else(|| NaiveDate::from_ymd_opt(year, month, day.checked_sub(1)?))
        else {
            continue;
        };
        for (quarter, months) in [(4, 0), (3, 3), (2, 6), (1, 9)] {
            if let Some(at) = end.checked_sub_months(Months::new(months)) {
                ends.push((at, quarter, year));
            }
        }
    }
    ends
}

/// The fiscal quarter, and its fiscal year, a report's `period` closes: the
/// nominal end nearest it within [`NEAR_DAYS`].
fn quarter_of(year_end: &str, period: chrono::NaiveDate) -> Option<(u32, i32)> {
    quarter_ends(year_end, period)
        .into_iter()
        .filter(|(end, ..)| (*end - period).num_days().abs() <= NEAR_DAYS)
        .min_by_key(|(end, ..)| (*end - period).num_days().abs())
        .map(|(_, q, year)| (q, year))
}

/// A row's event, its kind and title: `earnings` on an 8-K carrying item
/// 2.02 and on each 10-Q and 10-K, titled by its fiscal quarter as the filer
/// reports it, by its period's month (an 8-K's filing month) where the filer
/// states no fiscal year end or no end is near; `corporate` on every other
/// 8-K, titled by SEC's name of its first item but 9.01. Other forms have none.
/// A 10-Q's or 10-K's quarter is the nominal end nearest its period
/// ([`quarter_of`]). A 2.02 8-K's is that of the first of `reports` (period,
/// filed) whose period is before the 8-K's filing date and that is filed on or
/// after it, else the quarter after that of the latest report whose period is
/// before it (its own report not yet filed), else the latest nominal end
/// before its filing date.
fn event(
    form: &str,
    items: &[String],
    period: Option<chrono::NaiveDate>,
    filed: Option<chrono::NaiveDate>,
    year_end: Option<&str>,
    reports: &[(chrono::NaiveDate, chrono::NaiveDate)],
) -> Option<(&'static str, Option<String>)> {
    let report = matches!(form, "10-Q" | "10-K");
    if form == "8-K" && !items.iter().any(|i| i == "2.02") {
        let first = items.iter().find(|i| *i != "9.01").or(items.first());
        let title = first.map(|code| {
            ITEMS
                .iter()
                .find(|(c, _)| c == code)
                .map_or_else(|| format!("Item {code}"), |(_, name)| (*name).to_string())
        });
        return Some(("corporate", title));
    }
    if !report && form != "8-K" {
        return None;
    }
    let anchor = if report { period } else { filed };
    let quarter = anchor.zip(year_end).and_then(|(at, year_end)| {
        if report {
            return quarter_of(year_end, at);
        }
        let following = reports
            .iter()
            .filter(|(p, f)| *p < at && *f >= at)
            .min_by_key(|(_, f)| *f)
            .and_then(|(p, _)| quarter_of(year_end, *p));
        let after_last = || {
            let (p, _) = reports
                .iter()
                .filter(|(p, _)| *p < at)
                .max_by_key(|(p, _)| *p)?;
            let (q, year) = quarter_of(year_end, *p)?;
            Some(if q == 4 { (1, year + 1) } else { (q + 1, year) })
        };
        following.or_else(after_last).or_else(|| {
            quarter_ends(year_end, at)
                .into_iter()
                .filter(|(end, ..)| *end < at)
                .max_by_key(|(end, ..)| *end)
                .map(|(_, q, year)| (q, year))
        })
    });
    let title = match (quarter, anchor) {
        (Some((q, year)), _) => format!("Earnings, Q{q} FY{year}"),
        (None, Some(at)) => format!("Earnings, {}", at.format("%Y-%m")),
        (None, None) => return Some(("earnings", None)),
    };
    Some(("earnings", Some(title)))
}

/// The `filings` rows `raw` (a [`read`] body) holds, each knowable at its
/// acceptance, else the end of its filing date, else `first_seen`; flagged
/// by its [`FLAGGED`] items, and an index row placed in its [`event`].
pub(crate) fn filings_rows(raw: &Value, first_seen: i64) -> Vec<reference::filings::Row> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let symbols: Vec<String> = text(&raw["symbol"]).into_iter().collect();
    let searched = raw["text"].is_string();
    // A read's `anchors` are the unfiltered index's reports; a body without
    // them places by its own rows.
    let pairs = |rows: &Value, reports_only: bool| -> Vec<(chrono::NaiveDate, chrono::NaiveDate)> {
        rows.as_array()
            .into_iter()
            .flatten()
            .filter(|r| !reports_only || matches!(r["form"].as_str(), Some("10-Q" | "10-K")))
            .filter_map(|r| Some((date(&r["period"])?, date(&r["filed"])?)))
            .collect()
    };
    let reports = if raw["anchors"].is_array() {
        pairs(&raw["anchors"], false)
    } else {
        pairs(&raw["rows"], true)
    };
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let filed = date(&r["filed"]);
            let period = date(&r["period"]);
            let accepted = r["accepted"]
                .as_str()
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .map(|at| at.timestamp());
            let form = text(&r["form"])?;
            let items: Vec<String> = r["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(text)
                .collect();
            let (event_kind, event_title) = if searched {
                (None, None)
            } else {
                event(
                    &form,
                    &items,
                    period,
                    filed,
                    r["fiscal_year_end"].as_str(),
                    &reports,
                )
                .map_or((None, None), |(kind, title)| {
                    (Some(kind.to_string()), title)
                })
            };
            let accession = text(&r["accession"])?;
            let cik = text(&r["cik"])?;
            // Titles repeat (three 5.02 8-Ks, each year's vote), so a corporate
            // event is its filing; an earnings event is its filer's quarter.
            let event_id = match (event_kind.as_deref(), &event_title) {
                (Some("corporate"), _) => Some(accession.clone()),
                (Some("earnings"), Some(title)) => Some(format!("{cik}:{title}")),
                _ => None,
            };
            Some(reference::filings::Row {
                accession,
                cik,
                company: text(&r["company"]),
                symbols: match r["symbols"].as_array() {
                    Some(listed) => listed.iter().filter_map(text).collect(),
                    None => symbols.clone(),
                },
                knowable_utc: knowable(accepted, filed, first_seen),
                filed,
                period,
                form,
                title: text(&r["primary_doc_description"]),
                flags: items
                    .iter()
                    .filter(|i| FLAGGED.contains(&i.as_str()))
                    .cloned()
                    .collect(),
                items,
                url: text(&r["url"]),
                event_kind,
                event_title,
                event_id,
                // A match at a document's edge has an empty side.
                snippet_before: r["snippet_before"].as_str().map(str::to_string),
                snippet_hit: text(&r["snippet_hit"]),
                snippet_after: r["snippet_after"].as_str().map(str::to_string),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    async fn indexed_read(
        edgar: &Edgar,
        cx: &Cx,
        ask: &Unit,
        symbol: &str,
    ) -> Result<Value, VendorError> {
        let raw = raw(edgar, cx, ask, symbol).await?;
        let pages = Pages::of(&raw.pages).map_err(VendorError::Vendor)?;
        assemble(&pages, ask, symbol)?
            .done()
            .map_err(VendorError::Vendor)
    }

    async fn latest(
        edgar: &Edgar,
        cx: &Cx,
        forms: &[&str],
        limit: usize,
        at: Option<i64>,
    ) -> Result<Vec<Filing>, VendorError> {
        let mut pages = Pages::new(at.unwrap_or_else(|| taji_plugin::clock::now().as_second()));
        latest_indexed(edgar, cx, &mut pages, forms, limit, at).await?;
        Ok(latest_of(pages.filings()?, limit, at))
    }

    const SEEN: i64 = 1_790_000_000;

    /// Plain values; each call answers its own number, so a repeat that
    /// shows the first's was held.
    fn edgar() -> impl Fn(&str, &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let calls = std::sync::atomic::AtomicU64::new(0);
        move |name, args| {
            let row = |accession: &str, filed: &str, accepted: Option<&str>| {
                json!({"accession": accession, "cik": "320193", "company": "Apple Inc.", "form": "4",
                    "filed": filed, "accepted": accepted, "period": null, "items": [],
                    "primary_doc_description": null, "url": null})
            };
            let call = || calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            Ok(match name {
                "index" => json!([row(&format!("a-{}", call()), "2024-02-29", None)]),
                "latest" => {
                    let rows = [
                        row(
                            &format!("b-{}", call()),
                            "2024-03-01",
                            Some("2024-03-01T15:00:00+00:00"),
                        ),
                        row("old-2", "2024-02-29", None),
                        row("old-1", "2024-02-28", None),
                    ];
                    let before = args[2].as_str();
                    let limit =
                        usize::try_from(args[1].as_u64().unwrap_or_default()).unwrap_or_default();
                    (rows.into_iter())
                        .filter(|r| {
                            !r["accepted"].is_null()
                                || before.is_none_or(|before| r["filed"].as_str() < Some(before))
                        })
                        .take(limit)
                        .collect()
                }
                _ => return Err(crate::source::testing::no_function(name)),
            })
        }
    }

    fn seated() -> (crate::source::testing::Seat, Arc<Edgar>) {
        crate::source::testing::edgar_over(crate::source::testing::edgar_fake(edgar()))
    }

    fn accessions(rows: &[Filing]) -> Vec<&str> {
        rows.iter().map(|f| f.accession.as_str()).collect()
    }

    /// A filer's index, by symbol or by CIK, is stored listed through the
    /// instant it was asked: a read at or before it answers from the store,
    /// a later one lists again and appends; the `filings` read is the
    /// index's rows cut to `limit`.
    #[tokio::test]
    async fn an_index_is_listed_through_its_instant_per_filer() {
        let (hub, edgar) = seated();
        let cx = hub.cx(crate::provider());
        let aapl = Who::Symbol("AAPL".into());
        let asked = taji_plugin::clock::now().as_second();
        assert_eq!(
            accessions(&index(&edgar, &cx, &aapl, None).await.unwrap()),
            ["a-1"]
        );
        hub.store.settled().expect("landed");
        let held = index(&edgar, &cx, &aapl, Some(asked)).await.unwrap();
        assert_eq!(accessions(&held), ["a-1"]);
        let later = index(&edgar, &cx, &aapl, Some(asked + 86_400))
            .await
            .unwrap();
        assert_eq!(accessions(&later), ["a-1", "a-2"]);
        hub.store.settled().expect("landed");
        let by_cik = index(&edgar, &cx, &Who::Cik(320_193), None).await.unwrap();
        assert_eq!(accessions(&by_cik), ["a-3"]);
        hub.store.settled().expect("landed");
        let mut one = ask(Some("AAPL"), &[]);
        (one.limit, one.to) = (Some(1), Some(asked));
        let body = indexed_read(&edgar, &cx, &one, "AAPL").await.unwrap();
        assert_eq!(body["rows"][0]["accession"], "a-1");
    }

    /// A feed answers newest first; at an instant it holds only what was
    /// filed on earlier New York days, each knowable by then.
    #[tokio::test]
    async fn the_latest_at_an_instant_are_filings_knowable_by_it() {
        let (hub, edgar) = seated();
        let cx = hub.cx(crate::provider());
        let now = latest(&edgar, &cx, &["4"], 3, None).await.unwrap();
        assert_eq!(accessions(&now), ["b-1", "old-2", "old-1"]);
        hub.store.settled().expect("landed");
        // 2024-02-29 12:00 ET: the index holds the days before it, and the
        // row accepted on the 1st is cut though the stand-in sends it.
        let at = 1_709_226_000;
        let past = latest(&edgar, &cx, &["4"], 3, Some(at)).await.unwrap();
        assert_eq!(accessions(&past), ["old-1"]);
        assert!(past.iter().all(|f| knowable_at(f) <= at));
    }

    fn day(text: &str) -> i64 {
        knowable(None, Some(text.parse().unwrap()), SEEN)
    }

    /// `filings.py`'s values as rows: known at the acceptance, else the end
    /// of the filing date; an empty text is null; a row without an accession
    /// is dropped.
    #[test]
    fn a_filing_is_known_at_its_acceptance_else_the_end_of_its_filing_date() {
        let body = json!({ "symbol": "AAPL", "rows": [
            { "accession": "0000000001-25-000001", "cik": "320193", "company": "Apple Inc.",
              "form": "10-K", "filed": "2025-10-31", "accepted": "2025-10-31T10:00:00+00:00",
              "period": "2025-09-27", "items": [], "primary_doc_description": "10-K",
              "url": "https://www.sec.gov/Archives/edgar/data/320193/000000000125000001/0000000001-25-000001-index.html" },
            { "accession": "0000000001-25-000002", "cik": "320193", "company": "Apple Inc.",
              "form": "8-K", "filed": "2025-10-30", "accepted": null, "period": null,
              "items": ["2.02", "9.01"], "primary_doc_description": "", "url": null },
            { "accession": null, "cik": "320193", "form": "4", "filed": "2025-10-29", "items": [] },
        ]});
        let rows = filings_rows(&body, SEEN);
        assert_eq!(rows.len(), 2);
        let (k, eight) = (&rows[0], &rows[1]);
        assert_eq!(k.knowable_utc, 1_761_904_800);
        assert_eq!(k.symbols, ["AAPL"]);
        assert_eq!(k.period, Some("2025-09-27".parse().unwrap()));
        assert_eq!(k.title.as_deref(), Some("10-K"));
        assert_eq!(eight.knowable_utc, day("2025-10-30"));
        assert_eq!(eight.items, ["2.02", "9.01"]);
        assert_eq!((eight.title.as_deref(), eight.period), (None, None));
        assert!(eight.flags.is_empty() && eight.snippet_hit.is_none());
        assert!(reference::filings::to_batch(&rows).is_ok());
    }

    fn filing(
        accession: &str,
        form: &str,
        filed: &str,
        period: Option<&str>,
        items: &[&str],
    ) -> Value {
        json!({ "accession": accession, "cik": "320193", "company": "Apple Inc.", "form": form,
            "filed": filed, "accepted": null, "period": period, "items": items,
            "primary_doc_description": null, "url": null, "fiscal_year_end": "0926" })
    }

    type Event = (String, Option<String>, Option<String>, Vec<String>);

    fn events(body: &Value) -> Vec<Event> {
        filings_rows(body, SEEN)
            .into_iter()
            .map(|r| (r.accession, r.event_kind, r.event_title, r.flags))
            .collect()
    }

    fn placed(kind: &str, title: &str) -> (Option<String>, Option<String>) {
        (Some(kind.into()), Some(title.into()))
    }

    /// AAPL's year ends late in September (`0926`, 52/53-week): each 10-Q
    /// and 10-K and the 2.02 8-K after it share an earnings title, a 10-K is
    /// Q4, the first quarter of a fiscal year is in the calendar year before
    /// it ends; every other 8-K is its own corporate event, flagged by 4.02
    /// and 5.02; other forms have none.
    #[test]
    fn a_report_and_its_earnings_release_share_an_event() {
        let body = json!({ "symbol": "AAPL", "rows": [
            filing("q1", "10-Q", "2026-01-30", Some("2025-12-27"), &[]),
            filing("q1-8k", "8-K", "2026-01-29", None, &["2.02", "9.01"]),
            filing("fy", "10-K", "2025-10-31", Some("2025-09-27"), &[]),
            filing("fy-8k", "8-K", "2025-10-30", None, &["2.02", "9.01"]),
            filing("officer", "8-K", "2025-09-10", None, &["9.01", "5.02"]),
            filing("restated", "8-K", "2025-08-20", None, &["4.02", "8.01"]),
            filing("exhibits", "8-K", "2025-08-15", None, &["9.01"]),
            filing("q3", "10-Q", "2025-08-01", Some("2025-06-28"), &[]),
            filing("q3-8k", "8-K", "2025-07-31", None, &["2.02", "9.01"]),
            filing("insider", "4", "2025-07-30", None, &[]),
            filing("amended", "10-K/A", "2025-07-29", Some("2024-09-28"), &[]),
        ]});
        let got: Vec<_> = events(&body)
            .into_iter()
            .map(|(accession, kind, title, flags)| (accession, (kind, title), flags))
            .collect();
        let none = (None, None);
        let want = [
            ("q1", placed("earnings", "Earnings, Q1 FY2026"), vec![]),
            ("q1-8k", placed("earnings", "Earnings, Q1 FY2026"), vec![]),
            ("fy", placed("earnings", "Earnings, Q4 FY2025"), vec![]),
            ("fy-8k", placed("earnings", "Earnings, Q4 FY2025"), vec![]),
            (
                "officer",
                placed(
                    "corporate",
                    "Departure of Directors or Certain Officers; Election of Directors; \
                     Appointment of Certain Officers; Compensatory Arrangements of Certain Officers",
                ),
                vec!["5.02".to_string()],
            ),
            (
                "restated",
                placed(
                    "corporate",
                    "Non-Reliance on Previously Issued Financial Statements or a Related Audit \
                     Report or Completed Interim Review",
                ),
                vec!["4.02".to_string()],
            ),
            (
                "exhibits",
                placed("corporate", "Financial Statements and Exhibits"),
                vec![],
            ),
            ("q3", placed("earnings", "Earnings, Q3 FY2025"), vec![]),
            ("q3-8k", placed("earnings", "Earnings, Q3 FY2025"), vec![]),
            ("insider", none.clone(), vec![]),
            ("amended", none, vec![]),
        ];
        for ((accession, event, flags), (a, e, f)) in got.iter().zip(&want) {
            assert_eq!((accession.as_str(), event, flags), (*a, e, f));
        }
        assert_eq!(got.len(), want.len());
    }

    /// Three 5.02 8-Ks share a title but are three corporate events; a
    /// report and its 2.02 release are one earnings event.
    #[test]
    fn same_titled_filings_are_distinct_events_and_a_quarter_is_one() {
        let body = json!({ "symbol": "AAPL", "rows": [
            filing("o3", "8-K", "2025-09-10", None, &["5.02"]),
            filing("o2", "8-K", "2024-09-10", None, &["5.02"]),
            filing("o1", "8-K", "2023-09-10", None, &["5.02"]),
            filing("q1", "10-Q", "2026-01-30", Some("2025-12-27"), &[]),
            filing("q1-8k", "8-K", "2026-01-29", None, &["2.02"]),
            filing("insider", "4", "2025-07-30", None, &[]),
        ]});
        let ids: Vec<_> = filings_rows(&body, SEEN)
            .into_iter()
            .map(|r| (r.event_title, r.event_id))
            .collect();
        assert_eq!(ids[0].0, ids[1].0);
        assert_eq!(ids[1].0, ids[2].0);
        let corporate: Vec<_> = ids[..3].iter().map(|(_, id)| id.clone()).collect();
        assert_eq!(
            corporate,
            ["o3", "o2", "o1"].map(|a| Some(a.to_string())).to_vec()
        );
        assert_eq!(ids[3].1, ids[4].1);
        assert!(ids[3].1.is_some());
        assert_ne!(ids[3].1, ids[0].1);
        assert_eq!(ids[5].1, None);
    }

    /// No fiscal year end: a report is titled by its period's month, an 8-K
    /// by its filing month. A February 29 year end closes a common year on
    /// the 28th.
    #[test]
    fn without_a_year_end_an_event_is_titled_by_its_month() {
        let mut q = filing("q", "10-Q", "2025-08-01", Some("2025-06-28"), &[]);
        let mut eight = filing("e", "8-K", "2025-07-31", None, &["2.02"]);
        q["fiscal_year_end"] = Value::Null;
        eight["fiscal_year_end"] = Value::Null;
        let mut leap = filing("l", "10-K", "2025-04-20", Some("2025-02-28"), &[]);
        leap["fiscal_year_end"] = "0229".into();
        let got = events(&json!({ "symbol": "X", "rows": [q, eight, leap] }));
        assert_eq!(got[0].2.as_deref(), Some("Earnings, 2025-06"));
        assert_eq!(got[1].2.as_deref(), Some("Earnings, 2025-07"));
        assert_eq!(got[2].2.as_deref(), Some("Earnings, Q4 FY2025"));
    }

    /// COST's FY2026 as SEC states it (`fiscalYearEnd` 0830): quarters of
    /// 12/12/12/16 weeks, so Q3 ends 2026-05-10, three weeks before its
    /// nominal May 31. Each (accession, form, filed, period, items).
    type CostRow = (
        &'static str,
        &'static str,
        &'static str,
        Option<&'static str>,
        &'static [&'static str],
    );
    const COST: [CostRow; 11] = [
        ("k26", "10-K", "2026-10-07", Some("2026-08-30"), &[]),
        ("k26-8k", "8-K", "2026-09-24", None, &["2.02", "9.01"]),
        ("q3", "10-Q", "2026-06-03", Some("2026-05-10"), &[]),
        ("q3-8k", "8-K", "2026-05-28", None, &["2.02", "9.01"]),
        ("q2", "10-Q", "2026-03-11", Some("2026-02-15"), &[]),
        ("q2-8k", "8-K", "2026-03-05", None, &["2.02", "9.01"]),
        ("q1", "10-Q", "2025-12-17", Some("2025-11-23"), &[]),
        ("q1-8k", "8-K", "2025-12-11", None, &["2.02", "9.01"]),
        ("k25", "10-K", "2025-10-08", Some("2025-08-31"), &[]),
        ("k25-8k", "8-K", "2025-09-25", None, &["2.02", "9.01"]),
        ("buyback", "8-K", "2025-09-01", None, &["8.01"]),
    ];

    fn costco(keep: impl Fn(&str) -> bool) -> Vec<Value> {
        COST.iter()
            .filter(|(accession, ..)| keep(accession))
            .map(|(accession, form, filed, period, items)| {
                let mut row = filing(accession, form, filed, *period, items);
                row["fiscal_year_end"] = "0830".into();
                row
            })
            .collect()
    }

    fn titles(rows: Vec<Value>) -> Vec<(String, Option<String>)> {
        events(&json!({ "symbol": "COST", "rows": rows }))
            .into_iter()
            .map(|(accession, _, title, _)| (accession, title))
            .collect()
    }

    /// A report is the quarter nearest its period within 31 days and a 2.02
    /// 8-K the quarter of the report that follows it, so COST's 16-week Q4
    /// leaves Q3 whole.
    #[test]
    fn a_filers_own_quarters_title_its_reports_and_releases() {
        let want = [
            ("k26", "Q4 FY2026"),
            ("k26-8k", "Q4 FY2026"),
            ("q3", "Q3 FY2026"),
            ("q3-8k", "Q3 FY2026"),
            ("q2", "Q2 FY2026"),
            ("q2-8k", "Q2 FY2026"),
            ("q1", "Q1 FY2026"),
            ("q1-8k", "Q1 FY2026"),
            ("k25", "Q4 FY2025"),
            ("k25-8k", "Q4 FY2025"),
        ];
        let got = titles(costco(|_| true));
        for (accession, quarter) in want {
            let title = got.iter().find(|(a, _)| a == accession).unwrap().1.clone();
            assert_eq!(title, Some(format!("Earnings, {quarter}")), "{accession}");
        }
    }

    /// A release whose report is not filed yet is the quarter after the
    /// latest report; one in a filtered page is placed by the whole index.
    #[test]
    fn a_release_is_placed_by_reports_filed_or_not_yet() {
        let got = titles(costco(|a| a != "q3"));
        let release = got.iter().find(|(a, _)| a == "q3-8k").unwrap();
        assert_eq!(release.1.as_deref(), Some("Earnings, Q3 FY2026"));
        let reports: Vec<Value> = costco(|_| true)
            .iter()
            .filter(|r| r["form"] != "8-K")
            .map(|r| json!({ "period": r["period"], "filed": r["filed"] }))
            .collect();
        let body =
            json!({ "symbol": "COST", "rows": costco(|a| a == "q3-8k"), "anchors": reports });
        assert_eq!(events(&body)[0].2.as_deref(), Some("Earnings, Q3 FY2026"));
    }

    /// A filing row of AAPL's, as `filings.py` answers one.
    fn reads_row(
        accession: &str,
        form: &str,
        filed: &str,
        accepted: Option<&str>,
        period: Option<&str>,
        items: &[&str],
    ) -> Value {
        json!({"accession": accession, "cik": "320193", "company": "Apple Inc.", "form": form,
            "filed": filed, "accepted": accepted, "period": period, "items": items,
            "primary_doc_description": null, "url": null, "fiscal_year_end": "0926"})
    }

    /// Python's `str` of a list of texts.
    fn listed_as_python(texts: &Value) -> String {
        let texts: Vec<String> = (texts.as_array().into_iter().flatten())
            .map(|t| format!("'{}'", t.as_str().unwrap_or_default()))
            .collect();
        format!("[{}]", texts.join(", "))
    }

    fn reads(name: &str, args: &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let row = reads_row;
        Ok(match name {
            "index" => json!([
                row(
                    "k",
                    "10-K",
                    "2025-10-31",
                    Some("2025-10-31T10:00:00+00:00"),
                    Some("2025-09-27"),
                    &[]
                ),
                row(
                    "e",
                    "8-K",
                    "2025-10-30",
                    Some("2025-10-30T20:30:00+00:00"),
                    None,
                    &["2.02", "9.01"]
                ),
                row("o", "8-K", "2025-09-10", None, None, &["5.02"]),
                row("a", "4/A", "2025-09-01", None, None, &[]),
            ]),
            "search" => {
                let who = match &args[2] {
                    Value::Null => "None".to_string(),
                    Value::String(who) => who.clone(),
                    who => who.to_string(),
                };
                let asked = format!(
                    "{} {who} {} {} {}",
                    listed_as_python(&args[1]),
                    args[3].as_str().unwrap_or_default(),
                    args[4].as_str().unwrap_or_default(),
                    args[5]
                );
                let hit = |filing: Value, symbols: &[&str]| {
                    json!({"filing": filing, "symbols": symbols,
                        "snippet": {"before": "on ", "hit": "Tariff", "after": asked}})
                };
                let mut msft = row("m", "10-K", "2025-07-30", None, Some("2025-06-30"), &[]);
                msft["cik"] = json!("789019");
                msft["company"] = json!("Microsoft Corp");
                msft["fiscal_year_end"] = Value::Null;
                let mut found = vec![
                    hit(
                        row("k", "10-K", "2025-10-31", None, Some("2025-09-27"), &[]),
                        &["AAPL"],
                    ),
                    hit(msft, &["MSFT"]),
                ];
                if !args[2].is_null() {
                    found.truncate(1);
                }
                json!({"total": 3854, "hits": found})
            }
            _ => return Err(crate::source::testing::no_function(name)),
        })
    }

    fn seated_with(
        answer: fn(&str, &Value) -> Result<Value, taji_plugin::vendor::python::CallError>,
    ) -> (crate::source::testing::Seat, Arc<Edgar>) {
        crate::source::testing::edgar_over(crate::source::testing::edgar_fake(answer))
    }

    fn ask(symbol: Option<&str>, words: &[(&str, &str)]) -> Unit {
        Unit {
            product: taji_plugin::vendor::brokerage::DataProduct::Filings,
            class: taji_plugin::vendor::brokerage::InstrumentClass::Equity,
            asked: symbol.map(|s| format!("equity:{s}").parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            refresh: false,
        }
    }

    fn row_accessions(body: &Value) -> Vec<&str> {
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["accession"].as_str().unwrap())
            .collect()
    }

    /// The index words filter in Rust: `forms` exactly (an amendment its own
    /// form), `items` any, `period`, and `from`/`to` on `knowable_utc`.
    #[tokio::test]
    async fn the_index_words_filter_a_symbols_filings() {
        let (hub, edgar) = seated_with(reads);
        let cx = hub.cx(crate::provider());
        let read_with = |words: &'static [(&'static str, &'static str)]| {
            let (edgar, cx) = (edgar.clone(), hub.cx(crate::provider()));
            async move {
                indexed_read(&edgar, &cx, &ask(Some("AAPL"), words), "AAPL")
                    .await
                    .unwrap()
            }
        };
        assert_eq!(row_accessions(&read_with(&[]).await), ["k", "e", "o", "a"]);
        assert_eq!(
            row_accessions(&read_with(&[("forms", "8-K")]).await),
            ["e", "o"]
        );
        assert_eq!(
            row_accessions(&read_with(&[("forms", "4/a,10-k")]).await),
            ["k", "a"]
        );
        assert_eq!(
            row_accessions(&read_with(&[("items", "5.02,4.02")]).await),
            ["o"]
        );
        assert_eq!(
            row_accessions(&read_with(&[("period", "2025-09-27")]).await),
            ["k"]
        );
        let mut span = ask(Some("AAPL"), &[]);
        // From the 8-K's acceptance to the 10-K's: the 8-K alone.
        (span.from, span.to) = (Some(1_761_856_200), Some(1_761_904_800));
        let body = indexed_read(&edgar, &cx, &span, "AAPL").await.unwrap();
        assert_eq!(row_accessions(&body), ["e"]);
        span.limit = Some(1);
        span.from = None;
        span.to = None;
        assert_eq!(
            row_accessions(&indexed_read(&edgar, &cx, &span, "AAPL").await.unwrap()),
            ["k"]
        );
    }

    /// A text read is one EFTS page over every company without a symbol, its
    /// span both ends (EFTS's first day without `from`), `total` EFTS's; a
    /// hit names SEC's tickers for its CIK and is accepted where its
    /// issuer's index, read for a symbol, holds it; its rows have no event.
    #[tokio::test]
    async fn a_text_read_searches_every_company_or_one() {
        let (hub, edgar) = seated_with(reads);
        let cx = hub.cx(crate::provider());
        let all = read(
            &edgar,
            &cx,
            &ask(None, &[("text", "tariff"), ("forms", "10-K")]),
            None,
        )
        .await
        .unwrap();
        assert_eq!(all["total"], 3854);
        assert_eq!(row_accessions(&all), ["k", "m"]);
        assert_eq!(all["rows"][1]["symbols"], json!(["MSFT"]));
        assert_eq!(all["rows"][0]["accepted"], Value::Null);
        let rows = filings_rows(&all, SEEN);
        assert_eq!(rows[1].symbols, ["MSFT"]);
        assert_eq!(rows[0].knowable_utc, day("2025-10-31"));
        assert_eq!(
            (
                rows[0].snippet_before.as_deref(),
                rows[0].snippet_hit.as_deref()
            ),
            (Some("on "), Some("Tariff"))
        );
        assert!(rows.iter().all(|r| r.event_kind.is_none()));
        let today = new_york_day(taji_plugin::clock::now().as_second()).unwrap();
        assert_eq!(
            rows[0].snippet_after.as_deref(),
            Some(format!("['10-K'] None 2001-01-01 {today} 100").as_str())
        );
        let mut one = ask(Some("AAPL"), &[("text", "tariff")]);
        one.to = Some(1_793_073_600); // 2026-10-27 00:00 ET
        let aapl = read(&edgar, &cx, &one, Some("AAPL")).await.unwrap();
        assert_eq!(row_accessions(&aapl), ["k"]);
        let rows = filings_rows(&aapl, SEEN);
        assert_eq!(rows[0].knowable_utc, 1_761_904_800);
        assert_eq!(
            rows[0].snippet_after.as_deref(),
            Some("[] AAPL 2001-01-01 2026-10-26 100")
        );
    }
    /// AAPL's index under SEC's accession numbers, and a search whose hits are
    /// one of them and a filing no index holds.
    fn listed_index(
        name: &str,
        _: &Value,
    ) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let row = |accession: &str, filed: &str, accepted: Option<&str>| {
            reads_row(accession, "10-K", filed, accepted, None, &[])
        };
        let hit = |filing: Value| json!({"filing": filing, "symbols": [], "snippet": null});
        Ok(match name {
            "index" => json!([row(
                "0000000001-25-000001",
                "2025-10-31",
                Some("2025-10-31T10:00:00+00:00")
            )]),
            "search" => json!({"total": 2, "hits": [
                hit(row("0000000001-25-000001", "2025-10-31", None)),
                hit(row("0000000002-25-000001", "2025-07-30", None)),
            ]}),
            _ => return Err(crate::source::testing::no_function(name)),
        })
    }

    /// A text read with no symbol takes a hit's acceptance from an index the
    /// store holds, matched by its accession; a hit no stored index holds has
    /// none, and an accession no stored row holds lists nothing.
    #[tokio::test]
    async fn a_text_hit_takes_its_acceptance_from_a_stored_index() {
        let (hub, edgar) = seated_with(listed_index);
        let cx = hub.cx(crate::provider());
        let one = ask(Some("AAPL"), &[]);
        indexed_read(&edgar, &cx, &one, "AAPL").await.unwrap();
        hub.store.settled().expect("landed");
        let all = read(&edgar, &cx, &ask(None, &[("text", "tariff")]), None)
            .await
            .unwrap();
        assert_eq!(
            row_accessions(&all),
            ["0000000001-25-000001", "0000000002-25-000001"]
        );
        assert_eq!(all["rows"][0]["accepted"], "2025-10-31T10:00:00+00:00");
        assert_eq!(all["rows"][1]["accepted"], Value::Null);
        let held = listed(&cx, &["0000000001-25-000001"]);
        assert_eq!(held.len(), 1);
        assert!(listed(&cx, &["0000000000-00-000000"]).is_empty());
    }
}
