//! Frames shaped as the 2026-11-04 HAR's, their figures made up; no token is in any.

use rust_decimal::Decimal;
use serde_json::json;

use super::*;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

#[test]
fn a_frame_but_rows_and_a_keepalive_is_other() {
    assert_eq!(
        frame(r#"{"type": "KEEPALIVE", "channel": 0}"#),
        Frame::Keepalive
    );
    for text in [
        r#"{"type": "AUTH_STATE", "channel": 0, "state": "AUTHORIZED"}"#,
        r#"{"type": "SETUP", "channel": 0, "keepaliveTimeout": 60, "acceptKeepaliveTimeout": 60, "version": "1.0-2.8.6", "source": "rh_md"}"#,
        "not json",
    ] {
        assert_eq!(frame(text), Frame::Other, "{text}");
    }
}

#[test]
fn feed_rows_are_the_vendors_objects_and_nan_is_absent() {
    let Frame::Rows { channel: 1, rows } = frame(
        r#"{"type": "FEED_DATA", "channel": 1, "data": [
            {"askPrice": 0.65, "askSize": "NaN", "askTime": 0, "bidPrice": 0.6, "bidSize": "NaN", "bidTime": 0, "eventSymbol": ".SPXW261104C7690", "eventType": "Quote"},
            {"price": 100.05, "dayVolume": 1000.0, "eventSymbol": "BE", "eventType": "TradeETH", "time": 1800000000000}
        ]}"#,
    ) else {
        panic!("rows")
    };
    assert_eq!(keyed(&rows[0]), Some((Kind::Quote, ".SPXW261104C7690")));
    assert_eq!(px::from_json(&rows[0]["askSize"]), None);
    assert_eq!(keyed(&rows[1]), Some((Kind::TradeEth, "BE")));
}

#[test]
fn a_candle_is_its_bar_and_a_removal_or_end_marker_is_none() {
    let snapshot = json!({"close": 1.5, "eventFlags": 4, "eventSymbol": ".SPXW261104C7690{=2m,a=m,price=mark}", "eventType": "Candle", "eventTime": 0, "high": 2.0, "impVolatility": "NaN", "low": 0.5, "open": 1.0, "openInterest": "NaN", "time": 1793826000000_i64, "volume": "NaN", "vwap": 1.25, "sequence": 0, "count": 100});
    let (symbol, bar) = candle(&snapshot).unwrap();
    let bar = bar.unwrap();
    assert_eq!(symbol, ".SPXW261104C7690");
    assert_eq!(bar.time, 1_793_826_000);
    assert_eq!(
        (bar.open, bar.high, bar.low, bar.close),
        (d("1"), d("2"), d("0.5"), d("1.5"))
    );
    assert_eq!(bar.volume, Decimal::ZERO, "a mark candle's NaN volume");
    assert_eq!(bar.trade_count, Some(d("100")));
    for end in [10, 18] {
        let marker = json!({"close": "NaN", "eventFlags": end, "eventSymbol": "AAPL{=m,tho=false,a=m}", "eventType": "Candle", "eventTime": 0, "high": "NaN", "low": "NaN", "open": "NaN", "time": 1793786487000_i64, "volume": "NaN", "count": 0});
        assert_eq!(candle(&marker), Some(("AAPL", None)));
    }
    let removed = json!({"close": 1, "eventFlags": 2, "eventSymbol": "AAPL{=m,tho=false,a=m}", "eventType": "Candle", "high": 1, "low": 1, "open": 1, "time": 1793786487000_i64, "volume": 5});
    assert_eq!(candle(&removed), Some(("AAPL", None)));
    let quote = json!({"eventSymbol": "AAPL", "eventType": "Quote"});
    assert_eq!(candle(&quote), None);
}

#[test]
fn snapshot_flags_read_as_measured() {
    let flags = |bits: u64| Flags::of(&json!({"eventFlags": bits}));
    assert!(flags(4).begins() && !flags(4).ends());
    for end in [10, 18] {
        assert!(flags(end).ends() && flags(end).sentinel(), "{end}");
    }
    assert!(
        flags(9).closes() && flags(9).pending() && !flags(9).ends(),
        "an end still pending"
    );
    assert!(!flags(0).begins() && !flags(0).ends() && !flags(0).sentinel());
    assert_eq!(Flags::of(&json!({})), flags(0));
}

#[test]
fn a_trades_day_volume_is_the_vendors_tally_and_nan_or_another_kind_is_none() {
    let trade = |kind: &str, volume: Value| json!({"eventType": kind, "eventSymbol": "BE", "price": 100.05, "dayVolume": volume});
    assert_eq!(
        day_volume(&trade("Trade", json!(1000.0))),
        Some(1000.into())
    );
    assert_eq!(
        day_volume(&trade("TradeETH", json!(7.0))),
        None,
        "extended hours' alone"
    );
    assert_eq!(day_volume(&trade("Trade", json!("NaN"))), None);
    assert_eq!(day_volume(&trade("Trade", json!(-1.0))), None);
    assert_eq!(day_volume(&trade("Summary", json!(5.0))), None);
    assert_eq!(
        day_volume(&json!({"eventType": "Trade", "eventSymbol": "BE", "price": 1.0})),
        None
    );
}

#[test]
fn a_quote_row_is_its_bid_and_ask_at_the_later_side_time() {
    let row = json!({"askPrice": 190.12, "askSize": 300.0, "askTime": 1_800_000_001_000_i64, "bidPrice": 190.1, "bidSize": 200.0, "bidTime": 1_800_000_000_500_i64, "eventSymbol": "AAPL", "eventType": "Quote"});
    assert_eq!(
        quote(&row),
        Some((
            "AAPL",
            Book {
                bid: Some(d("190.1")),
                ask: Some(d("190.12")),
                at_ms: Some(1_800_000_001_000),
            }
        ))
    );
    let one_sided = json!({"askPrice": "NaN", "askTime": 0, "bidPrice": 5.5, "bidTime": 0, "eventSymbol": "BE", "eventType": "Quote"});
    assert_eq!(
        quote(&one_sided),
        Some((
            "BE",
            Book {
                bid: Some(d("5.5")),
                ask: None,
                at_ms: None
            }
        ))
    );
    let empty =
        json!({"askPrice": 0, "bidPrice": "NaN", "eventSymbol": "BE", "eventType": "Quote"});
    assert_eq!(quote(&empty), None, "no side");
    let trade = json!({"price": 1.0, "eventSymbol": "BE", "eventType": "Trade"});
    assert_eq!(quote(&trade), None);
}

#[test]
fn trade_and_trade_eth_rows_are_size_less_prints_the_trade_rows_with_the_day_volume() {
    for (kind, day_volume) in [("Trade", Some(d("51234567"))), ("TradeETH", None)] {
        let row = json!({"dayVolume": 51_234_567.0, "price": 190.11, "time": 1_800_000_002_000_i64, "eventSymbol": "AAPL", "eventType": kind});
        assert_eq!(
            print(&row),
            Some((
                "AAPL",
                Print {
                    price: d("190.11"),
                    at_ms: Some(1_800_000_002_000),
                    day_volume,
                }
            )),
            "{kind}"
        );
    }
    let no_price = json!({"dayVolume": 1.0, "price": "NaN", "time": 1, "eventSymbol": "SPX", "eventType": "Trade"});
    assert_eq!(print(&no_price), None);
    let index = json!({"dayVolume": "NaN", "price": 6800.5, "time": 0, "eventSymbol": "SPX", "eventType": "Trade"});
    assert_eq!(
        print(&index),
        Some((
            "SPX",
            Print {
                price: d("6800.5"),
                at_ms: None,
                day_volume: None
            }
        ))
    );
    let quote_row = json!({"bidPrice": 1.0, "eventSymbol": "SPX", "eventType": "Quote"});
    assert_eq!(print(&quote_row), None);
}
