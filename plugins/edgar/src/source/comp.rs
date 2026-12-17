//! `executive_comp`: a symbol's DEF 14A summary compensation tables off its
//! filings index, each proxy read through edgartools
//! ([`crate::Edgar::comp`]).

use crate::{Table, Who, accepted_utc};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{executive_comp, knowable};
use taji_plugin::vendor::brokerage::traits::Raw;

use super::Edgar;
use super::filings::{indexed, knowable_at};
use super::fundamentals::date;
use super::raw::{EXECUTIVE_COMP_FORMAT, Need, Pages, Step, fetch_page};
use taji_plugin::Cx;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;

/// The form a table is read from.
const FORM: &str = "DEF 14A";

/// A read's span without a `from`: back this many years from its `to` (now
/// without).
const YEARS: i32 = 5;

/// `symbol`'s DEF 14As knowable in `[from, to)`, newest first, each a row per
/// executive and fiscal year its table states. A proxy whose table edgartools
/// cannot read has no rows, its accession logged.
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
    while let Step::Need(need) = assemble(&pages, ask, symbol)? {
        fetch_page(source, cx, &mut pages, &need).await?;
    }
    let at = pages.at();
    pages.narrow(|all| proxies(all, ask, at))?;
    Ok(pages.into_raw(EXECUTIVE_COMP_FORMAT))
}

/// The proxies of `all` in `ask`'s span, its default read at `at`.
fn proxies(all: Vec<crate::Filing>, ask: &Unit, at: i64) -> Vec<crate::Filing> {
    let to = ask.to;
    let from = ask.from.unwrap_or_else(|| {
        let end = to.unwrap_or(at);
        jiff::Timestamp::from_second(end)
            .ok()
            .and_then(|at| at.in_tz("America/New_York").ok())
            .and_then(|at| at.checked_sub(jiff::Span::new().years(YEARS)).ok())
            .map_or(0, |at| at.timestamp().as_second())
    });
    all.into_iter()
        .filter(|f| {
            let known = knowable_at(f);
            f.form == FORM && known >= from && to.is_none_or(|to| known < to)
        })
        .collect()
}

/// `ask`'s proxies from its pages.
pub(super) fn assemble(pages: &Pages, ask: &Unit, symbol: &str) -> Result<Step, VendorError> {
    let mut rows = Vec::new();
    for f in &proxies(pages.filings()?, ask, pages.at()) {
        let Some(page) = pages.item(&f.accession) else {
            return Ok(Step::Need(Box::new(Need::Comp(f.clone()))));
        };
        let table: Table = serde_json::from_value(page.clone())
            .map_err(|e| VendorError::Vendor(format!("edgar: a table unreadable: {e}")))?;
        if let Some(why) = &table.error {
            log::warn!(
                "edgar: {} has no summary compensation table: {why}",
                f.accession
            );
        }
        let accepted = table.accepted.as_deref().and_then(accepted_utc);
        for pay in table.rows {
            let Some(name) = pay.name else { continue };
            rows.push(json!({
                "accession": f.accession, "accepted_utc": accepted.or_else(|| index_accepted(f)),
                "filed": f.filed, "year": pay.year, "name": name, "title": pay.title,
                "salary": pay.salary, "bonus": pay.bonus, "stock_awards": pay.stock_awards,
                "option_awards": pay.option_awards, "non_equity": pay.non_equity,
                "other": pay.other, "total": pay.total,
                "pension_change": pay.pension_change,
            }));
        }
    }
    Ok(Step::Done(json!({ "symbol": symbol, "rows": rows })))
}

/// The index's acceptance of `f`, UTC seconds.
fn index_accepted(f: &crate::Filing) -> Option<i64> {
    f.accepted
        .as_deref()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.timestamp())
}

/// The words that open an executive's title in a summary compensation table's
/// name cell.
const TITLE_WORDS: &str = "Executive Senior Vice President Chairman Chair Chief CEO CFO COO \
    General Former Corporate Group Director Managing Principal Treasurer Secretary Controller EVP \
    SVP Co-Founder Founder Interim Head Global";

/// The person and their title off a name cell edgartools splits wherever the
/// filing wraps it (`Sam B. Example Executive Vice` / `President and CEO
/// Microsoft Commercial`): the name up to its first title word, each word's
/// footnote mark (`Sample5`) dropped, the rest of the cell before `title`;
/// `None` for a cell that opens with a title word, which names no one (MSFT's
/// 2022 proxy, `Executive Vice`, its name in the row before).
fn person(name: &str, title: Option<&str>) -> Option<(String, Option<String>)> {
    let words: Vec<&str> = name
        .split_whitespace()
        .map(|w| w.trim_end_matches(|c: char| c.is_ascii_digit() || "*†‡§".contains(c)))
        .filter(|w| !w.is_empty())
        .collect();
    let cut = words
        .iter()
        .position(|w| {
            TITLE_WORDS
                .split_whitespace()
                .any(|t| t == w.trim_end_matches(','))
        })
        .unwrap_or(words.len());
    if cut == 0 {
        return None;
    }
    let rest = words[cut..].join(" ");
    let title = match (rest.is_empty(), title) {
        (true, title) => title.map(str::to_string),
        (false, Some(title)) => Some(format!("{rest} {title}")),
        (false, None) => Some(rest),
    };
    Some((words[..cut].join(" "), title))
}

/// The `executive_comp` rows `raw` (a [`read`] body) holds, each knowable at
/// its header's acceptance, else the index's, else the end of its filing
/// date, else `first_seen`. A row names the [`person`], none no row. A figure
/// the table leaves blank is null.
pub(crate) fn comp_rows(raw: &Value, first_seen: i64) -> Vec<executive_comp::Row> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let symbol = text(&raw["symbol"]);
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let filed = date(&r["filed"]);
            let dollars = |key: &str| r[key].as_i64().map(Decimal::from);
            let filed_name = text(&r["name"])?;
            let (name, title) = person(&filed_name, text(&r["title"]).as_deref())?;
            Some(executive_comp::Row {
                accession: text(&r["accession"])?,
                symbol: symbol.clone()?,
                item: String::new(),
                knowable_utc: knowable(r["accepted_utc"].as_i64(), filed, first_seen),
                filed,
                year: r["year"].as_i64(),
                name,
                title,
                salary: dollars("salary"),
                bonus: dollars("bonus"),
                stock_awards: dollars("stock_awards"),
                option_awards: dollars("option_awards"),
                non_equity: dollars("non_equity"),
                other: dollars("other"),
                total: dollars("total"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {

    use super::*;

    async fn read(source: &Edgar, cx: &Cx, ask: &Unit, symbol: &str) -> Result<Value, VendorError> {
        let raw = raw(source, cx, ask, symbol).await?;
        let pages = Pages::of(&raw.pages).map_err(VendorError::Vendor)?;
        assemble(&pages, ask, symbol)?
            .done()
            .map_err(VendorError::Vendor)
    }

    /// Two proxies, a table in the second and none in the first; a cell the
    /// table leaves blank is null.
    fn edgar(name: &str, args: &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let row = |accession: &str, form: &str, filed: &str, accepted: Option<&str>| {
            json!({"accession": accession, "cik": "320193", "company": "Apple Inc.", "form": form,
                "filed": filed, "accepted": accepted, "period": null, "items": [],
                "primary_doc_description": null, "url": null})
        };
        Ok(match name {
            "index" => json!([
                row(
                    "p-2",
                    "DEF 14A",
                    "2026-01-08",
                    Some("2026-01-08T21:30:00+00:00")
                ),
                row("a-1", "DEFA14A", "2025-06-01", None),
                row("p-1", "DEF 14A", "2025-01-10", None),
                row("p-0", "DEF 14A", "2019-01-10", None),
            ]),
            "comp" if args[0] == "p-1" => json!({"accession": "p-1", "accepted": null, "rows": [],
                "error": "no summary compensation table"}),
            "comp" => {
                json!({"accession": args[0], "accepted": "2026-01-08 16:30:00", "error": null, "rows": [
                {"name": "Pat Example", "title": "CEO", "year": 2025, "salary": 3_000_000, "bonus": null,
                 "stock_awards": 57_000_000, "option_awards": null, "non_equity": 12_000_000,
                 "pension_change": 7, "other": 1_500_000, "total": 74_000_000}]})
            }
            _ => return Err(crate::source::testing::no_function(name)),
        })
    }

    /// A row of Sam Example in its 2024 and 2025 proxies, the
    /// cell split two ways, and a footnote mark on a name: each row names the
    /// person, the title the rest of the cell, the cell kept as filed; a cell
    /// naming no one is no row.
    #[test]
    fn a_row_names_the_person_however_the_cell_splits() {
        let pay = |accession: &str, name: &str, title: &str| {
            json!({ "accession": accession, "accepted_utc": 1, "filed": "2025-10-21", "year": 2024,
                "name": name, "title": title, "salary": 1_000_000, "total": 23_000_000 })
        };
        let raw = json!({ "symbol": "MSFT", "rows": [
            pay("a-24", "Sam B. Example Executive Vice President and", "Chief Commercial Officer"),
            pay("a-25", "Sam B. Example Executive Vice", "President and CEO Microsoft Commercial"),
            pay("a-23", "Chris D. Sample5 Executive Vice", "President, Business Development"),
            pay("a-26", "Pat Example", "Chief Executive Officer"),
            pay("a-22", "Executive Vice", "President, Business Development"),
        ]});
        let rows = comp_rows(&raw, 1);
        let named: Vec<(&str, Option<&str>)> = rows
            .iter()
            .map(|r| (r.name.as_str(), r.title.as_deref()))
            .collect();
        assert_eq!(
            named,
            [
                (
                    "Sam B. Example",
                    Some("Executive Vice President and Chief Commercial Officer")
                ),
                (
                    "Sam B. Example",
                    Some("Executive Vice President and CEO Microsoft Commercial")
                ),
                (
                    "Chris D. Sample",
                    Some("Executive Vice President, Business Development")
                ),
                ("Pat Example", Some("Chief Executive Officer")),
            ]
        );
    }

    /// The proxies in the span are read, an amendment of another form and one
    /// before the default five years are not; an unreadable table is no rows;
    /// a blank cell is null and every figure as filed.
    #[tokio::test]
    async fn a_symbols_proxies_answer_their_tables() {
        let (hub, edgar) =
            crate::source::testing::edgar_over(crate::source::testing::edgar_fake(edgar));
        let ask = crate::source::testing::now_ask(
            taji_plugin::vendor::brokerage::DataProduct::ExecutiveComp,
            taji_plugin::vendor::brokerage::InstrumentClass::Equity,
        );
        let cx = hub.cx(crate::provider());
        let body = read(&edgar, &cx, &ask, "AAPL").await.expect("read");
        assert_eq!(body["rows"].as_array().unwrap().len(), 1);
        let rows = comp_rows(&body, 1_790_000_000);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(
            (row.accession.as_str(), row.symbol.as_str(), row.year),
            ("p-2", "AAPL", Some(2025))
        );
        assert_eq!(row.knowable_utc, 1_767_907_800);
        assert_eq!(
            (row.salary, row.bonus),
            (Some(Decimal::from(3_000_000)), None)
        );
        assert_eq!(row.total, Some(Decimal::from(74_000_000)));
    }
}
