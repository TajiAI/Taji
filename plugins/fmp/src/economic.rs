//! FMP's economic calendar, for the kernel's `economic` read: every country's
//! releases over a span, each figure in the unit FMP names beside it. A zero
//! print comes as a blank, and stays one: a blank is also a figure not out.

use std::collections::BTreeSet;

use chrono::NaiveDateTime;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::releases::{self, Event, Measure};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Unit, VendorError, read};

use crate::Client;
use crate::calendar::calendar;
use crate::source::trading;

/// Its names of the kernel's headline events.
pub(crate) static HEADLINE: &[(&str, &[&str])] = &[
    ("nfp.payrolls", &["Non Farm Payrolls"]),
    ("nfp.unemployment", &["Unemployment Rate"]),
    ("nfp.earnings", &["Average Hourly Earnings MoM"]),
    ("cpi.mom", &["Inflation Rate MoM"]),
    ("cpi.yoy", &["Inflation Rate YoY"]),
    ("cpi.core_mom", &["Core Inflation Rate MoM"]),
    ("cpi.core_yoy", &["Core Inflation Rate YoY"]),
    ("ppi.mom", &["Producer Price Index MoM"]),
    ("jolts.openings", &["JOLTs Job Openings"]),
    ("eci.qoq", &["Employment Cost Index QoQ"]),
    ("import_prices.mom", &["Import Prices MoM"]),
    ("claims.initial", &["Initial Jobless Claims"]),
    ("claims.continuing", &["Continuing Jobless Claims"]),
    ("gdp.qoq", &["GDP Growth Rate QoQ"]),
    ("pce.price_mom", &["PCE Price Index MoM"]),
    ("pce.core_mom", &["Core PCE Price Index MoM"]),
    ("pce.core_yoy", &["Core PCE Price Index YoY"]),
    ("pce.spending_mom", &["Personal Spending MoM"]),
    ("pce.income_mom", &["Personal Income MoM"]),
    ("trade.balance", &["Balance of Trade"]),
    ("retail.mom", &["Retail Sales MoM"]),
    ("retail.ex_auto_mom", &["Retail Sales Ex Autos MoM"]),
    ("housing_starts.starts", &["Housing Starts"]),
    ("housing_starts.permits", &["Building Permits"]),
    ("new_home_sales.sales", &["New Home Sales"]),
    ("durable_goods.mom", &["Durable Goods Orders MoM"]),
    ("factory_orders.mom", &["Factory Orders MoM"]),
    ("construction.mom", &["Construction Spending MoM"]),
    ("industrial_production.mom", &["Industrial Production MoM"]),
    ("industrial_production.capacity", &["Capacity Utilization"]),
    ("fomc.rate", &["Fed Interest Rate Decision"]),
];

/// The calendar's events of `ask`, its countries kept here: FMP takes none.
pub(crate) async fn read(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let (first, last, countries) = releases::events_asked(ask)
        .ok_or_else(|| VendorError::NoSource("fmp reads no economic series".into()))?;
    let found = calendar(client, "/stable/economic-calendar", &[], (first, last))
        .await
        .map_err(trading)?;
    let mut events: Vec<Event> = found.iter().filter_map(event).collect();
    // Another series can share a dated one's name and instant, with no period:
    // U-6 is an `Unemployment Rate` beside `Unemployment Rate (Feb)`.
    let dated: BTreeSet<(i64, String, String)> = (events.iter())
        .filter(|event| event.period.is_some())
        .map(key)
        .collect();
    events.retain(|event| event.period.is_some() || !dated.contains(&key(event)));
    events.retain(|event| countries.is_empty() || countries.contains(&event.country));
    Ok(json!({ "rows": events.iter().map(releases::event_row).collect::<Vec<_>>() }))
}

fn key(event: &Event) -> (i64, String, String) {
    (event.time, event.country.clone(), event.name.clone())
}

/// `row` as an event, its figures as FMP's `unit` says: `%`, or a level in
/// `K`, `M`, `B` or `T`, money or a count unsaid; none on an index.
fn event(row: &Value) -> Option<Event> {
    let (name, period) = named(row["event"].as_str()?);
    let country = read::text(&row["country"])?;
    let at = NaiveDateTime::parse_from_str(row["date"].as_str()?, "%Y-%m-%d %H:%M:%S").ok()?;
    let figure = |field: &str| px::from_json(&row[field]).map(|figure| figure.to_string());
    let unit = row["unit"].as_str();
    let event = Event {
        name: name.into(),
        // ISO's code of the United Kingdom.
        country: if country == "UK" {
            "GB".into()
        } else {
            country
        },
        time: at.and_utc().timestamp(),
        period: period.map(String::from),
        actual: figure("actual"),
        estimate: figure("estimate"),
        prior: figure("previous"),
        revised_from: None,
        measure: unit.filter(|unit| *unit == "%").map(|_| Measure::Percent),
    };
    let ones = match unit {
        Some("K") => 3,
        Some("M") => 6,
        Some("B") => 9,
        Some("T") => 12,
        _ => return Some(event),
    };
    Some(Event {
        measure: Some(Measure::Level),
        ..event.counted(Decimal::from(10_i64.pow(ones)))
    })
}

/// `event`'s name, and the month, quarter or week it ends in
/// (`Unemployment Rate (Feb)`); any other ending, a year, is the name's.
fn named(event: &str) -> (&str, Option<&str>) {
    const PERIODS: [&str; 16] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "Q1",
        "Q2", "Q3", "Q4",
    ];
    let event = event.trim();
    (event.strip_suffix(')'))
        .and_then(|event| event.rsplit_once(" ("))
        .filter(|(_, word)| PERIODS.contains(&word.split('/').next().unwrap_or_default()))
        .map_or((event, None), |(name, word)| (name.trim_end(), Some(word)))
}

#[cfg(test)]
mod tests;
