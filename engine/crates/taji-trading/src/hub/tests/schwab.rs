//! Schwab's source tests that read hub-private items: they stay beside the hub.

use serde_json::json;
use taji_brokerage::DataProduct;
use taji_schwab::source::{found, rows};

pub(super) mod chain_tests;
pub(super) mod raw_tests;

const NOW: i64 = 1_790_000_000;

#[test]
fn a_fundamental_listing_is_a_details_row_and_a_search_input() {
    let listing = json!({"instruments": [{"symbol": "SPY", "description": "SPDR S&P 500",
        "cusip": "000000BB0", "assetType": "ETF",
        "fundamental": {"symbol": "SPY", "peRatio": 27.5, "high52": 600.1, "low52": 480.2,
            "avg10DaysVolume": 50_000_000, "dividendYield": 1.21, "dividendAmount": 7.0,
            "dividendDate": "2026-09-19 00:00:00.0", "marketCap": 1.0}}]});
    let [row] = rows::details_rows(&listing, NOW).try_into().unwrap();
    assert_eq!(
        (
            row.name.as_deref(),
            row.kind.as_deref(),
            row.cusip.as_deref()
        ),
        (Some("SPDR S&P 500"), Some("etf"), Some("000000BB0"))
    );
    assert_eq!(row.pe, Some("27.5".parse().unwrap()));
    assert_eq!(row.market_cap, None);
    let found = found(std::slice::from_ref(&listing), 25);
    assert_eq!(
        crate::hub::reference::inputs(
            taji_schwab::provider(),
            DataProduct::Search,
            &json!({ "rows": found }),
        ),
        [listing]
    );
}
