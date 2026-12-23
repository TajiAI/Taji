//! `fake`'s filings, fundamentals, news, earnings, corporate-action, IPO and
//! economic-calendar rows for [`crate::fake::SYMBOL`]: one or two rows each,
//! all known before [`crate::book::OPEN`], so any read after it sees them. A
//! body is `{"rows": [...]}`, each row its product's canonical JSON beside the
//! `ts_utc` the store keys it by.

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::releases::{self, CALENDAR};
use taji_plugin::vendor::{Rows, Unit, VendorError};

/// Fri 2026-11-06 21:00Z, when the quarter's filings were known.
const FILED: i64 = 1_793_998_800;
/// Mon 2026-11-09 21:00Z, after the close the quarter was reported.
const REPORTED: i64 = 1_794_258_000;
/// Tue 2026-11-10 12:00Z.
const ANNOUNCED: i64 = 1_794_312_000;
/// Thu 2026-11-12 13:30Z, 08:30 ET.
pub const RELEASED: i64 = 1_794_490_200;
/// Fri 2026-11-13 13:30Z, the harness day's release.
const RELEASED_TODAY: i64 = RELEASED + 86_400;

pub const ACCESSION: &str = "0000000001-26-000007";

/// `product`'s rows, as the fake's vendor would answer them; none for a
/// product it does not list.
fn table(product: DataProduct) -> Option<Vec<Value>> {
    let item = "equity:FAKE";
    let rows = match product {
        DataProduct::Filings => vec![json!({
            "ts_utc": FILED, "accession": ACCESSION, "cik": "1234567", "company": "Fake Corp",
            "symbols": ["FAKE"], "knowable_utc": FILED, "filed": "2026-11-06",
            "period": "2026-09-30", "form": "10-Q", "title": "Quarterly report",
            "items": [], "flags": [],
        })],
        DataProduct::FilingSections => vec![json!({
            "ts_utc": FILED, "accession": ACCESSION, "knowable_utc": FILED, "id": "item-2",
            "title": "Management's discussion", "level": 1,
            "text": "Revenue grew on FAKE demand.", "added": ["Revenue grew."], "removed": [],
            "prior_accession": "0000000001-26-000003", "prior_filed": "2026-08-06",
        })],
        DataProduct::Fundamentals => vec![json!({
            "ts_utc": FILED, "symbol": "FAKE", "item": item, "knowable_utc": FILED,
            "kind": "income", "period": "quarterly", "period_end_date": "2026-09-30",
            "fiscal_year": 2026, "fiscal_quarter": 3, "line": "revenue", "value": "1250000",
            "unit": "usd", "accession": ACCESSION,
        })],
        DataProduct::ExecutiveComp => vec![json!({
            "ts_utc": FILED, "accession": "0000000001-26-000005", "symbol": "FAKE", "item": item,
            "knowable_utc": FILED, "filed": "2026-04-20", "year": 2025, "name": "Ada Fakeman",
            "title": "CEO", "salary": "1000000", "total": "5250000",
        })],
        DataProduct::InsiderTrades => vec![json!({
            "ts_utc": REPORTED, "accession": "0000000001-26-000009", "line": 1,
            "issuer_cik": "1234567", "issuer_name": "Fake Corp", "symbol": "FAKE", "item": item,
            "knowable_utc": REPORTED, "filed": "2026-11-09", "form": "4",
            "insider_name": "Bob Insider", "insider_cik": "7654321", "insider_role": "CFO",
            "director": false, "officer": true, "ten_percent": false, "date": "2026-11-06",
            "code": "P", "kind": "buy", "security": "Common Stock", "derivative": false,
            "shares": "500", "price": "99.50", "value": "49750", "owned_after": "12500",
            "direct": true,
        })],
        DataProduct::OwnershipStakes => vec![json!({
            "ts_utc": REPORTED, "accession": "0000000001-26-000011", "issuer_cik": "1234567",
            "issuer_name": "Fake Corp", "cusip": "000000000", "symbol": "FAKE", "item": item,
            "knowable_utc": REPORTED, "filed": "2026-11-09", "form": "SC 13D",
            "filer_name": "Big Holder LP", "filer_cik": "5550001", "event_date": "2026-11-05",
            "shares": "2500000", "pct_of_class": "7.5", "active": true, "purpose": "Investment",
        })],
        DataProduct::Holdings => vec![json!({
            "ts_utc": REPORTED, "accession": "0000000001-26-000013", "filer_cik": "5550002",
            "filer_name": "Fake Capital", "quarter": "2026-09-30", "knowable_utc": REPORTED,
            "filed": "2026-11-09", "symbol": "FAKE", "item": item, "cusip": "000000000",
            "issuer": "FAKE CORP", "class_title": "COM", "principal": false, "shares": "10000",
            "value": "1011500", "change_shares": "2000", "status": "added",
        })],
        DataProduct::News => vec![json!({
            "ts_utc": REPORTED, "id": "news-1", "symbols": ["FAKE"], "knowable_utc": REPORTED,
            "published_utc": REPORTED, "headline": "Fake Corp raises its outlook",
            "url": "https://example.invalid/news/1", "source": "Fake Wire",
        })],
        DataProduct::Earnings => vec![json!({
            "ts_utc": REPORTED, "symbol": "FAKE", "item": item, "knowable_utc": REPORTED,
            "report_date": "2026-11-09", "timing": "amc", "fiscal_year": 2026,
            "fiscal_period": "Q3", "eps_estimate": "1.50", "eps_actual": "1.65",
        })],
        DataProduct::CorporateActions => vec![json!({
            "ts_utc": ANNOUNCED, "id": "ca-1", "symbol": "FAKE", "item": item,
            "knowable_utc": ANNOUNCED, "caev": "DVCA", "announce_date": "2026-11-10",
            "ex_date": "2026-11-12", "pay_date": "2026-11-20", "amount": "0.25",
            "currency": "usd",
        })],
        DataProduct::Ipos => vec![json!({
            "ts_utc": ANNOUNCED, "symbol": "NEWC", "item": "equity:NEWC",
            "knowable_utc": ANNOUNCED, "company": "Newco Inc", "exchange": "NASDAQ",
            "status": "expected", "listing_date": "2026-11-14", "price_low": "14",
            "price_high": "16", "currency": "usd",
        })],
        _ => return None,
    };
    Some(rows)
}

/// `ask`'s body: its product's rows inside `[from, to)` by `ts_utc`, else the
/// economic calendar's events inside it; `None` for a product this file does
/// not serve.
pub fn read(ask: &Unit) -> Option<Result<Value, VendorError>> {
    if ask.product == DataProduct::Economic {
        return Some(economic(ask));
    }
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let rows: Vec<Value> = table(ask.product)?
        .into_iter()
        .filter(|row| (from..to).contains(&row["ts_utc"].as_i64().unwrap_or_default()))
        .collect();
    Some(Ok(json!({ "rows": rows })))
}

/// The calendar's events in `[from, to)`: "Fake Index MoM", US, 08:30 ET
/// on [`RELEASED`]'s day, the next, and on each of [`crate::drift::releases`].
fn economic(ask: &Unit) -> Result<Value, VendorError> {
    if !ask.words.contains_key(CALENDAR) {
        return Err(VendorError::NoSource(
            "fake lists the calendar alone".into(),
        ));
    }
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let rows: Vec<Value> = ([RELEASED, RELEASED_TODAY]
        .into_iter()
        .chain(crate::drift::releases()))
    .filter(|time| (from..to).contains(time))
    .map(|time| {
        releases::event_row(&releases::Event {
            name: "Fake Index MoM".into(),
            country: "US".into(),
            time,
            period: Some("Oct".into()),
            actual: Some("1.5".into()),
            estimate: Some("1.2".into()),
            prior: Some("0.9".into()),
            revised_from: None,
            measure: Some(releases::Measure::Percent),
        })
    })
    .collect();
    Ok(json!({ "rows": rows }))
}

/// `raw`'s typed rows of `product`, each body row less the `ts_utc` the
/// store keys it by; the rest through [`crate::reference::rows`].
pub fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Filings => Rows::Filings(typed(raw)),
        DataProduct::FilingSections => Rows::FilingSections(typed(raw)),
        DataProduct::Fundamentals => Rows::Fundamentals(typed(raw)),
        DataProduct::ExecutiveComp => Rows::ExecutiveComp(typed(raw)),
        DataProduct::InsiderTrades => Rows::InsiderTrades(typed(raw)),
        DataProduct::OwnershipStakes => Rows::OwnershipStakes(typed(raw)),
        DataProduct::Holdings => Rows::Holdings(typed(raw)),
        DataProduct::News => Rows::News(typed(raw)),
        DataProduct::Earnings => Rows::Earnings(typed(raw)),
        DataProduct::CorporateActions => Rows::CorporateActions(typed(raw)),
        DataProduct::Ipos => Rows::Ipos(typed(raw)),
        other => crate::reference::rows(other, raw, seen),
    }
}

fn typed<R: DeserializeOwned>(raw: &Value) -> Vec<R> {
    (raw["rows"].as_array().into_iter().flatten())
        .map(|row| {
            let mut row = row.clone();
            row.as_object_mut().expect("an object").remove("ts_utc");
            serde_json::from_value(row).unwrap_or_else(|e| panic!("fake wrote a bad row: {e}"))
        })
        .collect()
}
