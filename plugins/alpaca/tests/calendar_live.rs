//! Alpaca's published NYSE schedule a year ahead against the rule calendar
//! (`taji_plugin::vendor::types::calendar`); a date they disagree on is named. Credentials
//! from the environment or `.env`, never printed; without them the test prints SKIP:
//!
//!   ALPACA_API_KEY=… ALPACA_API_SECRET=… cargo test -p taji-alpaca --test calendar_live -- --ignored --nocapture

mod common;

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, NaiveDate, NaiveTime};
use serde_json::Value;
use taji_alpaca::{AlpacaClient, PAPER_TRADING_URL};
use taji_plugin::vendor::types::calendar::{ExchangeCalendar, MarketDay, UsEquitiesCalendar};

type Hours = (NaiveTime, NaiveTime);

fn local_time(row: &Value, field: &str) -> NaiveTime {
    row[field]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .unwrap_or_else(|| panic!("{field} is not an offset-stamped time; first row: {row}"))
        .time()
}

fn show(hours: Option<Hours>) -> String {
    hours.map_or("closed".into(), |(open, close)| {
        format!("{}-{}", open.format("%H:%M"), close.format("%H:%M"))
    })
}

#[tokio::test]
#[ignore = "reads Alpaca's calendar with ALPACA_API_KEY / ALPACA_API_SECRET"]
async fn the_rule_calendar_matches_alpacas_year_ahead() {
    const WORD: &str = "the_rule_calendar_matches_alpacas_year_ahead";
    let env = |name| {
        let value = taji_live::env::secret(name);
        if value.is_none() {
            taji_live::cell("alpaca", "all", WORD, &format!("SKIP no {name}"));
        }
        value
    };
    let Some((key, secret)) = (|| Some((env("ALPACA_API_KEY")?, env("ALPACA_API_SECRET")?)))()
    else {
        return;
    };
    let client = AlpacaClient::new(
        common::login(key, secret),
        PAPER_TRADING_URL,
        std::sync::Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    );
    let today =
        chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).date_naive();
    let end = today + Duration::days(365);
    let rows = client
        .calendar(&today.to_string(), &end.to_string())
        .await
        .unwrap_or_else(|e| panic!("calendar: {e}"));
    assert!(!rows.is_empty(), "Alpaca listed no trading day");

    let mut alpaca: BTreeMap<NaiveDate, Hours> = BTreeMap::new();
    for row in &rows {
        let date = row["date"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| panic!("date is not YYYY-MM-DD; first row: {}", rows[0]));
        alpaca.insert(
            date,
            (local_time(row, "core_start"), local_time(row, "core_end")),
        );
    }

    let rules = UsEquitiesCalendar::INSTANCE;
    let mut lines = Vec::new();
    let mut date = today;
    while date <= end {
        let rule = match rules.classify(date) {
            MarketDay::FullSession | MarketDay::EarlyClose { .. } => rules.rth_bounds(date),
            _ => None,
        };
        let theirs = alpaca.get(&date).copied();
        if theirs != rule {
            lines.push(format!(
                "{date}: alpaca {}, rule {}",
                show(theirs),
                show(rule)
            ));
        }
        date += Duration::days(1);
    }
    println!(
        "{} trading days from {today} to {end}, {} disagreements",
        alpaca.len(),
        lines.len()
    );
    assert!(
        lines.is_empty(),
        "{}\nan announced closure belongs in calendar.rs's one-off table",
        lines.join("\n")
    );
}
