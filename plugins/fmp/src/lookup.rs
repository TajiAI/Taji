//! What FMP says a listing is: a text search over its symbols and names, and
//! a stock's `profile`, one answer both the `instrument` and the `details`
//! rows are mapped off.

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::details::Kind;
use taji_plugin::vendor::brokerage::{InstrumentClass, reference};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Unit, VendorError, read};

use crate::source::trading;
use crate::{Client, provider, spell};

/// The rows a search asks for: FMP lists other markets' beside the US's, so
/// fewer would leave no US one.
const LISTED: &str = "50";

/// What FMP finds for the ask's text: its symbols, or, where none of those is
/// one Taji spells, its names. One request where the text is a symbol.
pub(crate) async fn search(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let text = ask.words.get("search").map_or("", String::as_str);
    let mut rows = Vec::new();
    for route in ["/stable/search-symbol", "/stable/search-name"] {
        let query = [("query", text.to_string()), ("limit", LISTED.to_string())];
        let (_, found) = client.get(route, &query).await.map_err(trading)?;
        rows.extend(found.into_iter().filter(|row| listed(row).is_some()));
        if !rows.is_empty() {
            break;
        }
    }
    rows.truncate(ask.limit.unwrap_or(25));
    Ok(json!({ "rows": rows }))
}

/// A search row's symbol in Taji's spelling; `None` for another market's (a
/// `.` suffix, `AAPL.DE`) or another class's.
fn listed(row: &Value) -> Option<String> {
    let symbol = read::text(&row["symbol"])?;
    let equity = !matches!(row["exchange"].as_str()?, "CRYPTO" | "FOREX" | "INDEX");
    (equity && !symbol.contains(['.', '^'])).then(|| symbol.replace('-', "."))
}

/// Each `search` body row, known when fetched. FMP says no kind.
pub(crate) fn search_rows(raw: &Value, seen: i64) -> Vec<reference::search::Row> {
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(|row| {
            Some(reference::search::Row {
                symbol: listed(row)?,
                knowable_utc: seen,
                provider: Some(provider().wire().into()),
                name: read::text(&row["name"]),
                class: Some(InstrumentClass::Equity.wire().into()),
                exchange: read::text(&row["exchange"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The ask's symbol and FMP's `profile` of it.
pub(crate) async fn profile(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let item =
        (ask.asked.as_ref()).ok_or_else(|| VendorError::Ask("a symbol is required".into()))?;
    let none = || VendorError::NoSource(format!("fmp profiles no {item}"));
    let symbol = spell(item).ok_or_else(none)?;
    let (_, rows) =
        (client.get("/stable/profile", &[("symbol", symbol)]).await).map_err(trading)?;
    let profile = rows.into_iter().next().ok_or_else(none)?;
    Ok(json!({ "symbol": item.key(), "profile": profile }))
}

fn date(value: &Value) -> Option<chrono::NaiveDate> {
    value.as_str()?.parse().ok()
}

/// A listing's kind, which FMP states as two flags.
fn kind(profile: &Value) -> Option<String> {
    let kind = match (profile["isEtf"].as_bool()?, profile["isFund"].as_bool()?) {
        (true, _) => Kind::Etf,
        (_, true) => Kind::Fund,
        _ => Kind::Stock,
    };
    serde_json::to_value(kind)
        .ok()?
        .as_str()
        .map(str::to_string)
}

/// The `instrument` row of a [`profile`] body, known when fetched.
pub(crate) fn instrument_rows(raw: &Value, seen: i64) -> Vec<reference::instrument::Row> {
    let of = &raw["profile"];
    (read::text(&raw["symbol"]).into_iter())
        .map(|symbol| reference::instrument::Row {
            symbol,
            knowable_utc: seen,
            class: Some(InstrumentClass::Equity.wire().into()),
            kind: kind(of),
            exchange: read::text(&of["exchange"]),
            currency: read::text(&of["currency"]),
            tradable: of["isActivelyTrading"].as_bool(),
            listed_date: date(&of["ipoDate"]),
            ..Default::default()
        })
        .collect()
}

/// The `details` row of a [`profile`] body, known when fetched. FMP's
/// `averageVolume` names no period, so no average is served.
pub(crate) fn details_rows(raw: &Value, seen: i64) -> Vec<reference::details::Row> {
    let of = &raw["profile"];
    let text = |key: &str| read::text(&of[key]);
    let figure = |key: &str| px::from_json(&of[key]);
    let (low_52w, high_52w) = (of["range"].as_str())
        .and_then(|range| range.split_once('-'))
        .map_or((None, None), |(low, high)| {
            (low.trim().parse().ok(), high.trim().parse().ok())
        });
    (read::text(&raw["symbol"]).into_iter())
        .map(|symbol| reference::details::Row {
            symbol,
            knowable_utc: seen,
            name: text("companyName"),
            kind: kind(of),
            exchange: text("exchange"),
            currency: text("currency"),
            country: text("country"),
            sector: text("sector"),
            industry: text("industry"),
            description: text("description"),
            ceo: text("ceo"),
            headquarters: read::place(&of["city"], &of["state"]),
            employees: (of["fullTimeEmployees"].as_str()).and_then(|n| n.parse().ok()),
            homepage: text("website"),
            cusip: text("cusip"),
            cik: text("cik"),
            logo_url: text("image").filter(|_| of["defaultImage"] == false),
            list_date: date(&of["ipoDate"]),
            tradable: of["isActivelyTrading"].as_bool(),
            market_cap: figure("marketCap"),
            beta: figure("beta"),
            high_52w,
            low_52w,
            dividend_per_share: figure("lastDividend"),
            ..Default::default()
        })
        .collect()
}

#[cfg(test)]
mod tests;
