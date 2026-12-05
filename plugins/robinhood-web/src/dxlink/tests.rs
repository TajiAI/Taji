//! Frames shaped as the 2026-11-04 HAR's, their figures made up; no token is in any.

use rust_decimal::Decimal;
use serde_json::json;

use super::*;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

#[test]
fn the_setup_frames_are_the_web_apps() {
    assert_eq!(
        setup(),
        json!({"acceptKeepaliveTimeout": 60, "channel": 0, "keepaliveTimeout": 60, "type": "SETUP", "version": "0.1-DXF-JS/0.5.1"})
    );
    assert_eq!(
        channel_request(Kind::Quote),
        json!({"channel": 1, "parameters": {"contract": "AUTO"}, "service": "FEED", "type": "CHANNEL_REQUEST"})
    );
    assert_eq!(
        feed_setup(Kind::Quote),
        json!({"channel": 1, "type": "FEED_SETUP", "acceptAggregationPeriod": 0.25, "acceptEventFields": {"Quote": ["askPrice", "askSize", "askTime", "bidPrice", "bidSize", "bidTime", "eventSymbol", "eventType"]}})
    );
    assert_eq!(
        feed_setup(Kind::Candle)["acceptEventFields"]["Candle"],
        json!([
            "close",
            "eventFlags",
            "eventSymbol",
            "eventType",
            "eventTime",
            "high",
            "impVolatility",
            "low",
            "open",
            "openInterest",
            "time",
            "volume",
            "vwap",
            "sequence",
            "count"
        ])
    );
}

#[test]
fn a_candle_entry_carries_what_its_remove_repeats() {
    let minutes = |symbol, class| {
        Entry::candles(symbol, class, Timeframe::OneMinute, 1_793_826_000_000).unwrap()
    };
    let option = minutes(
        ".SPXW261104C7690",
        Series::Instrument(InstrumentClass::Option),
    );
    let equity = minutes("AAPL", Series::Instrument(InstrumentClass::Equity));
    assert_eq!(
        subscription(Kind::Candle, &[option.clone(), equity], &[], true),
        json!({"type": "FEED_SUBSCRIPTION", "channel": 7, "reset": true, "add": [
            {"type": "Candle", "symbol": ".SPXW261104C7690{=m,a=m}", "fromTime": 1_793_826_000_000_i64, "instrumentType": "option"},
            {"type": "Candle", "symbol": "AAPL{=m,tho=false,a=m}", "fromTime": 1_793_826_000_000_i64, "instrumentType": "equity"},
        ]})
    );
    assert_eq!(
        subscription(Kind::Candle, &[], &[option], false)["remove"],
        json!([{"type": "Candle", "symbol": ".SPXW261104C7690{=m,a=m}", "fromTime": 1_793_826_000_000_i64, "instrumentType": "option"}])
    );
    assert_eq!(
        subscription(Kind::Trade, &[Entry::new(Kind::Trade, "SPX")], &[], false),
        json!({"type": "FEED_SUBSCRIPTION", "channel": 3, "add": [{"type": "Trade", "symbol": "SPX"}]})
    );
}

#[test]
fn the_control_frames_parse() {
    assert_eq!(
        frame(r#"{"type": "AUTH_STATE", "channel": 0, "state": "UNAUTHORIZED"}"#),
        Frame::Authorized(false)
    );
    assert_eq!(
        frame(r#"{"type": "AUTH_STATE", "channel": 0, "state": "AUTHORIZED"}"#),
        Frame::Authorized(true)
    );
    assert_eq!(
        frame(
            r#"{"type": "CHANNEL_OPENED", "channel": 3, "service": "FEED", "version": 1, "parameters": {"contract": "AUTO", "subFormat": "LIST"}}"#
        ),
        Frame::Opened(3)
    );
    assert_eq!(
        frame(
            r#"{"type": "SETUP", "channel": 0, "keepaliveTimeout": 60, "acceptKeepaliveTimeout": 60, "version": "1.0-2.8.6", "source": "rh_md"}"#
        ),
        Frame::Other
    );
    assert_eq!(
        frame(
            r#"{"type": "ERROR", "channel": 0, "error": "UNAUTHORIZED", "message": "token expired"}"#
        ),
        Frame::Error {
            channel: 0,
            words: "UNAUTHORIZED: token expired".into()
        }
    );
    assert_eq!(frame("not json"), Frame::Other);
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
fn each_period_is_spelled_as_the_web_app_asks_it() {
    let spelled = |symbol, class, timeframe| {
        Entry::candles(symbol, class, timeframe, 0).map(|entry| entry.symbol)
    };
    let (equity, index, option) = (
        Series::Instrument(InstrumentClass::Equity),
        Series::Instrument(InstrumentClass::Index),
        Series::Instrument(InstrumentClass::Option),
    );
    assert_eq!(
        spelled("SPX", index, Timeframe::OneMinute).as_deref(),
        Some("SPX{=m,tho=false,a=m}")
    );
    assert_eq!(
        spelled("AAPL", equity, Timeframe::FiveMinute).as_deref(),
        Some("AAPL{=5m,tho=false,a=m}")
    );
    assert_eq!(
        spelled("AAPL", equity, Timeframe::OneHour).as_deref(),
        Some("AAPL{=h,tho=false,a=m}")
    );
    assert_eq!(
        spelled("SPX", index, Timeframe::Daily).as_deref(),
        Some("SPX{=d,a=m}")
    );
    assert_eq!(
        spelled(".SPXW261104C7690", option, Timeframe::FiveMinute).as_deref(),
        Some(".SPXW261104C7690{=5m,a=m}")
    );
    assert_eq!(
        spelled("AAPL", equity, Timeframe::ThirtyMinute).as_deref(),
        Some("AAPL{=30m,tho=false,a=m}")
    );
    assert_eq!(
        spelled("AAPL", equity, Timeframe::FourHour).as_deref(),
        Some("AAPL{=4h,tho=false,a=m}")
    );
    for unserved in [Timeframe::FifteenMinute, Timeframe::Weekly] {
        assert_eq!(spelled("AAPL", equity, unserved), None, "{unserved}");
    }
    let history = Entry {
        kind: Kind::History,
        ..Entry::candles("SPX", index, Timeframe::Daily, 0).unwrap()
    };
    assert_eq!(
        subscription(Kind::History, &[history], &[], false),
        json!({"type": "FEED_SUBSCRIPTION", "channel": 9, "add": [
            {"type": "Candle", "symbol": "SPX{=d,a=m}", "fromTime": 0, "instrumentType": "index"},
        ]})
    );
    assert_eq!(
        feed_setup(Kind::History)["acceptEventFields"]["Candle"],
        feed_setup(Kind::Candle)["acceptEventFields"]["Candle"]
    );
}

#[test]
fn snapshot_flags_read_as_measured() {
    let flags = |bits: u64| Flags::of(&json!({"eventFlags": bits}));
    assert!(flags(4).begins() && !flags(4).ends());
    for end in [10, 18] {
        assert!(flags(end).ends() && flags(end).sentinel(), "{end}");
    }
    assert!(flags(18).snipped() && !flags(10).snipped());
    assert!(
        flags(9).closes() && flags(9).pending() && !flags(9).ends(),
        "an end still pending"
    );
    assert!(!flags(0).begins() && !flags(0).ends() && !flags(0).sentinel());
    assert_eq!(Flags::of(&json!({})), flags(0));
}

#[test]
fn each_served_class_names_its_instrument_type_and_an_unserved_none() {
    use InstrumentClass::{Crypto, Equity, Forex, Future, FutureOption, Index, Option};
    for (series, want) in [
        (Series::Instrument(Equity), Some("equity")),
        (Series::Instrument(Option), Some("option")),
        (Series::Instrument(Index), Some("index")),
        (Series::Instrument(Future), Some("future")),
        (Series::Instrument(Crypto), Some("crypto")),
        (Series::FuturesRoot, Some("futures_product")),
        (Series::Instrument(FutureOption), None),
        (Series::Instrument(Forex), None),
    ] {
        assert_eq!(instrument_type(series), want, "{series:?}");
        let entry = Entry::candles("X", series, Timeframe::OneMinute, 0);
        assert_eq!(entry.is_some(), want.is_some(), "{series:?}");
    }
}

/// A futures root's series is the web app's frame on every period, daily too; a
/// crypto pair's names no session.
#[test]
fn a_futures_root_and_a_pair_are_spelled_as_the_web_app_asks_them() {
    let spelled = |symbol, series, timeframe| {
        Entry::candles(symbol, series, timeframe, 0).map(|entry| entry.symbol)
    };
    for (timeframe, period) in [
        (Timeframe::OneMinute, "m"),
        (Timeframe::FiveMinute, "5m"),
        (Timeframe::Daily, "d"),
    ] {
        assert_eq!(
            spelled("/MNQ:XCME", Series::FuturesRoot, timeframe),
            Some(format!(
                "/MNQ:XCME{{={period},tho=false,a=m,cfmc=category}}"
            ))
        );
    }
    let pair = Series::Instrument(InstrumentClass::Crypto);
    assert_eq!(
        spelled("BTC/USD:CXBITS", pair, Timeframe::OneMinute).as_deref(),
        Some("BTC/USD:CXBITS{=m,a=m}")
    );
    assert_eq!(Series::FuturesRoot.class(), InstrumentClass::Future);
}

#[test]
fn a_book_entry_names_its_source_and_its_remove_repeats_it() {
    let book = Entry::order("BTC/USD:CXBITS", "AGGREGATE");
    assert_eq!(
        subscription(Kind::Order, &[], &[book], false),
        json!({"type": "FEED_SUBSCRIPTION", "channel": 11, "remove": [
            {"type": "Order", "symbol": "BTC/USD:CXBITS", "source": "AGGREGATE"},
        ]})
    );
}
