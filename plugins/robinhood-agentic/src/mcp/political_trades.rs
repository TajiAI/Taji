//! `get_politician_trades` as `political_trades` rows, by symbol: the tool's
//! `trades[]` of `politician_name`, `party`, `position`, `asset_type`,
//! `symbol`, `transaction_type`, `amount_range {min, max}`, `transaction_date`,
//! `disclosure_date`, `source`.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::reference::{self, political_trades};
use taji_plugin::vendor::brokerage::{InstrumentClass, Subject};

use crate::mcp::calls::{McpError, data_of, rows_of};

pub const FORMAT: &str = "robinhood.political_trades.v1";

const TOOL: &str = "get_politician_trades";

/// The frame's trades, or the shape refusal where it carries none.
///
/// # Errors
/// [`McpError`] for a refusal, or a frame with no `trades`.
pub fn check(frame: &Value) -> Result<(), McpError> {
    rows_of(TOOL, &data_of(TOOL, frame)?, "trades").map(drop)
}

fn word(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn decimal(v: &Value) -> Option<Decimal> {
    match v {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

fn date(v: &Value) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(v.as_str()?.get(..10)?, "%Y-%m-%d").ok()
}

/// The chamber a `position` names; any other position states none.
fn chamber(position: &str) -> Option<&'static str> {
    let position = position.to_lowercase();
    if position.contains("senat") {
        Some("senate")
    } else if position.contains("representative") || position.contains("house") {
        Some("house")
    } else {
        None
    }
}

fn kind(transaction: &str) -> &'static str {
    let transaction = transaction.to_lowercase();
    if transaction.starts_with("purchase") || transaction.starts_with("buy") {
        "buy"
    } else if transaction.starts_with("sale") || transaction.starts_with("sell") {
        "sell"
    } else if transaction.starts_with("exchange") {
        "exchange"
    } else {
        "other"
    }
}

/// One frame's trades as rows, known from the disclosure's day's end, else
/// `seen`; a trade with no politician is dropped. The tool pages 25 rows and
/// takes no cursor, so no trade past the first page is ever read.
#[must_use]
pub fn rows(frame: &Value, seen: i64) -> Vec<political_trades::Row> {
    let Ok(data) = data_of(TOOL, frame) else {
        return Vec::new();
    };
    (data["trades"].as_array().into_iter().flatten())
        .filter_map(|trade| {
            let filed = date(&trade["disclosure_date"]);
            let symbol = word(&trade["symbol"]);
            Some(political_trades::Row {
                politician: word(&trade["politician_name"])?,
                party: word(&trade["party"]),
                chamber: word(&trade["position"])
                    .and_then(|p| chamber(&p))
                    .map(str::to_string),
                item: symbol
                    .as_deref()
                    .and_then(|s| Subject::of_row(InstrumentClass::Equity, s).ok())
                    .map(|item| item.to_string()),
                symbol,
                knowable_utc: reference::knowable(None, filed, seen),
                filed,
                date: date(&trade["transaction_date"]),
                kind: word(&trade["transaction_type"]).map(|t| kind(&t).to_string()),
                asset: word(&trade["asset_type"]),
                amount_min: decimal(&trade["amount_range"]["min"]),
                amount_max: decimal(&trade["amount_range"]["max"]),
                source: word(&trade["source"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frame() -> Value {
        json!({"result": {"structuredContent": {"data": {"has_more": true, "trades": [
            {"politician_name": "Member A", "party": "Party X", "position": "Senator",
             "asset_type": "EQUITY", "symbol": "SYNA", "transaction_type": "BUY",
             "amount_range": {"min": "1001", "max": "15000"},
             "transaction_date": "2026-03-02", "disclosure_date": "2026-03-20",
             "source": "Synthetic Disclosures"},
            {"politician_name": "Member B", "position": "Representative",
             "symbol": "SYNA", "transaction_type": "SELL",
             "amount_range": {"min": 50_000_001, "max": null},
             "transaction_date": "2026-03-03", "disclosure_date": "2026-03-21"},
            {"politician_name": "Member A", "position": "Senator", "symbol": "SYNA",
             "transaction_type": "BUY", "amount_range": {"min": "1001", "max": "15000"},
             "transaction_date": "2026-03-04", "disclosure_date": "2026-03-20"},
            {"party": "Party Y", "symbol": "SYNA"}
        ]}}}})
    }

    #[test]
    fn political_trades_map_each_field_to_its_column() {
        let frame = frame();
        check(&frame).unwrap();
        let rows = rows(&frame, 99);
        assert_eq!(
            rows.len(),
            3,
            "one member's two trades disclosed on one day are two rows"
        );
        let a = &rows[0];
        assert_eq!(a.politician, "Member A");
        assert_eq!(a.party.as_deref(), Some("Party X"));
        assert_eq!(a.chamber.as_deref(), Some("senate"));
        assert_eq!(a.symbol.as_deref(), Some("SYNA"));
        assert_eq!(a.kind.as_deref(), Some("buy"));
        assert_eq!(a.asset.as_deref(), Some("EQUITY"));
        assert_eq!(a.amount_min, Some(Decimal::from(1001)));
        assert_eq!(a.amount_max, Some(Decimal::from(15000)));
        assert_eq!(a.date, NaiveDate::from_ymd_opt(2026, 3, 2));
        assert_eq!(a.filed, NaiveDate::from_ymd_opt(2026, 3, 20));
        assert_eq!(a.source.as_deref(), Some("Synthetic Disclosures"));
        assert_eq!(a.knowable_utc, reference::knowable(None, a.filed, 99));
        let b = &rows[1];
        assert_eq!(b.chamber.as_deref(), Some("house"));
        assert_eq!(b.kind.as_deref(), Some("sell"));
        assert_eq!(b.amount_min, Some(Decimal::from(50_000_001)));
        assert_eq!(b.amount_max, None);
        assert_eq!(b.party, None);
    }

    #[test]
    fn political_trades_frame_without_trades_is_a_shape_error() {
        let frame = json!({"result": {"structuredContent": {"data": {}}}});
        assert!(check(&frame).is_err());
        assert!(rows(&frame, 1).is_empty());
    }
}
