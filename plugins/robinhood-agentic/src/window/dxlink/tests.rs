//! Frames shaped as the 2026-11-04 HAR's, their figures made up; no token is in any.

use rust_decimal::Decimal;
use serde_json::json;

use taji_plugin::vendor::brokerage::reference::depth;

use super::*;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

#[test]
fn a_frame_is_its_feed_rows_a_keepalive_or_other() {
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
    let Frame::Rows { channel: 1, rows } = frame(
        r#"{"type": "FEED_DATA", "channel": 1, "data": [
            {"askPrice": 0.65, "askSize": "NaN", "askTime": 0, "bidPrice": 0.6, "bidSize": "NaN", "bidTime": 0, "eventSymbol": ".SPXW261104C7690", "eventType": "Quote"},
            {"price": 100.05, "dayVolume": 1000.0, "eventSymbol": "BE", "eventType": "TradeETH", "time": 1800000000000}
        ]}"#,
    ) else {
        panic!("rows")
    };
    assert_eq!(keyed(&rows[0]), Some((Kind::Quote, ".SPXW261104C7690")));
    assert_eq!(px::from_json(&rows[0]["askSize"]), None, "NaN is absent");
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
                bid_size: Some(d("200")),
                ask_size: Some(d("300")),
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
                bid_size: None,
                ask_size: None,
                at_ms: None
            }
        ))
    );
    let option = json!({"askPrice": 1.25, "askSize": "NaN", "askTime": 0, "bidPrice": 1.2, "bidSize": "NaN", "bidTime": 1800000000000_i64, "eventSymbol": ".SPY261224C500", "eventType": "Quote"});
    assert_eq!(
        quote(&option),
        Some((
            ".SPY261224C500",
            Book {
                bid: Some(d("1.2")),
                ask: Some(d("1.25")),
                bid_size: None,
                ask_size: None,
                at_ms: Some(1_800_000_000_000)
            }
        )),
        "an option's reads as any symbol's"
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
    let option = json!({"price": 1.22, "dayVolume": 40.0, "eventSymbol": ".SPY261224C500", "eventType": "Trade", "time": 1800000000500_i64});
    assert_eq!(
        print(&option),
        Some((
            ".SPY261224C500",
            Print {
                price: d("1.22"),
                at_ms: Some(1_800_000_000_500),
                day_volume: Some(d("40"))
            }
        )),
        "an option's reads as any symbol's"
    );
    let quote_row = json!({"bidPrice": 1.0, "eventSymbol": "SPX", "eventType": "Quote"});
    assert_eq!(print(&quote_row), None);
}

fn order_row(index: i64, side: &str, price: Value, size: f64, flags: u64) -> Value {
    json!({"eventType": "Order", "eventSymbol": "/MESH27:XCME", "eventFlags": flags, "index": index, "orderSide": side, "price": price, "size": size, "source": "GLBX", "time": 1_800_000_000_000_i64 + index, "sequence": 0})
}

fn orders(rows: &[Value]) -> Vec<OrderRow> {
    rows.iter().map(|row| order(row).unwrap().1).collect()
}

/// `(side, level, price, size)` of each row.
fn levels(rows: &[depth::Row]) -> Vec<(&str, i64, Decimal, Decimal)> {
    rows.iter()
        .map(|r| {
            (
                r.side.as_deref().unwrap(),
                r.level,
                r.price.unwrap(),
                r.size.unwrap(),
            )
        })
        .collect()
}

#[test]
fn an_order_row_is_its_index_side_price_size_source_and_flags() {
    let row = order_row(7, "BUY", json!(6100.25), 3.0, 4);
    assert_eq!(
        order(&row),
        Some((
            "/MESH27:XCME",
            OrderRow {
                index: 7,
                side: Some(BookSide::Bid),
                price: Some(d("6100.25")),
                size: Some(d("3")),
                source: "GLBX".into(),
                at_ms: Some(1_800_000_000_007),
                flags: Flags::of(&json!({"eventFlags": 4})),
            }
        ))
    );
    // Live Legend rows send `index` as a 64-bit decimal string and `side` instead of `orderSide` (seen live 2026-12-21).
    let live = json!({
        "eventType": "Order",
        "eventSymbol": "/MESH27:XCME",
        "eventFlags": 0,
        "index": "7382910485710293841",
        "side": "SELL",
        "price": 6100.25,
        "size": 5,
        "source": "GLBX",
        "time": 1_800_000_000_000_i64,
        "sequence": 0,
    });
    assert_eq!(
        order(&live),
        Some((
            "/MESH27:XCME",
            OrderRow {
                index: 7_382_910_485_710_293_841,
                side: Some(BookSide::Ask),
                price: Some(d("6100.25")),
                size: Some(d("5")),
                source: "GLBX".into(),
                at_ms: Some(1_800_000_000_000),
                flags: Flags::of(&json!({"eventFlags": 0})),
            }
        ))
    );
    let (_, sell) = order(&order_row(8, "SELL", json!(6100.5), 1.0, 0)).unwrap();
    assert_eq!(sell.side, Some(BookSide::Ask));
    assert!(sell.rests());
    let (_, end) = order(&order_row(0, "UNDEFINED", json!("NaN"), 0.0, 14)).unwrap();
    assert_eq!((end.side, end.price), (None, None));
    assert!(!end.rests(), "an empty snapshot's marker");
    let mut no_index = order_row(1, "BUY", json!(1.0), 1.0, 0);
    no_index["index"] = Value::Null;
    assert_eq!(order(&no_index), None);
    assert_eq!(
        order(&json!({"eventType": "Quote", "eventSymbol": "AAPL", "index": 1})),
        None
    );
}

#[test]
fn a_book_serves_nothing_until_its_snapshot_ends_across_frames() {
    let mut book = book::Book::new("/MESH27:XCME");
    assert_eq!(
        book.frame(&orders(&[order_row(9, "BUY", json!(6099.0), 1.0, 0)])),
        None,
        "before a snapshot"
    );
    let begun = orders(&[
        order_row(1, "BUY", json!(6100.0), 2.0, 4),
        order_row(2, "BUY", json!(6100.0), 3.0, 0),
    ]);
    assert_eq!(book.frame(&begun), None, "a snapshot not yet ended");
    let ended = orders(&[
        order_row(3, "BUY", json!(6099.75), 1.0, 0),
        order_row(4, "SELL", json!(6100.5), 4.0, 0),
        order_row(5, "SELL", json!(6100.25), 6.0, 8),
    ]);
    let rows = book.frame(&ended).unwrap();
    assert_eq!(
        levels(&rows),
        [
            ("bid", 0, d("6100"), d("5")),
            ("bid", 1, d("6099.75"), d("1")),
            ("ask", 0, d("6100.25"), d("6")),
            ("ask", 1, d("6100.5"), d("4")),
        ],
        "orders at one price are one level; the row before the snapshot is gone"
    );
    assert!(
        rows.iter()
            .all(|r| r.symbol == "/MESH27:XCME" && r.ts_event == 1_800_000_000_009_000_000)
    );
}

#[test]
fn after_its_snapshot_a_book_folds_each_frame_once() {
    let mut book = book::Book::new("/MESH27:XCME");
    let snapshot = orders(&[
        order_row(1, "BUY", json!(6100.0), 2.0, 4),
        order_row(2, "SELL", json!(6100.25), 3.0, 0),
        order_row(3, "SELL", json!(6100.5), 1.0, 8),
    ]);
    assert_eq!(book.frame(&snapshot).map(|rows| rows.len()), Some(3));
    let update = orders(&[
        order_row(1, "BUY", json!(6100.0), 7.0, 0),
        order_row(2, "UNDEFINED", json!("NaN"), 0.0, 2),
        order_row(3, "SELL", json!(6100.5), 0.0, 0),
        order_row(4, "BUY", json!(6099.75), 1.0, 0),
    ]);
    assert_eq!(
        levels(&book.frame(&update).unwrap()),
        [
            ("bid", 0, d("6100"), d("7")),
            ("bid", 1, d("6099.75"), d("1"))
        ],
        "a removal and a zero size delete by index; a set replaces"
    );
    assert_eq!(book.frame(&[]), None, "a frame with no row");
    let again = orders(&[order_row(5, "SELL", json!(6101.0), 2.0, 4 | 8)]);
    assert_eq!(
        levels(&book.frame(&again).unwrap()),
        [("ask", 0, d("6101"), d("2"))],
        "a new snapshot replaces the book"
    );
    let empty = orders(&[order_row(0, "UNDEFINED", json!("NaN"), 0.0, 4 | 8 | 2)]);
    assert_eq!(book.frame(&empty), Some(vec![]), "an empty snapshot");
}

#[test]
fn a_snapshot_closed_while_pending_ends_with_its_transaction() {
    let mut book = book::Book::new("/MESH27:XCME");
    let closed = orders(&[
        order_row(1, "BUY", json!(6100.0), 2.0, 4),
        order_row(2, "SELL", json!(6100.25), 3.0, 8 | 1),
    ]);
    assert_eq!(book.frame(&closed), None, "its transaction pending");
    let done = orders(&[order_row(2, "SELL", json!(6100.25), 5.0, 0)]);
    assert_eq!(
        levels(&book.frame(&done).unwrap()),
        [
            ("bid", 0, d("6100"), d("2")),
            ("ask", 0, d("6100.25"), d("5"))
        ]
    );
}

#[test]
fn greeks_and_a_summary_are_read_by_field_and_nan_is_absent() {
    let row = json!({"delta": 0.52, "gamma": 0.01, "rho": "NaN", "theta": -0.04, "vega": 0.2, "volatility": 0.31, "time": 1800000000000_i64, "eventSymbol": ".SPY261224C500", "eventType": "Greeks"});
    let (symbol, g) = greeks(&row).unwrap();
    assert_eq!(symbol, ".SPY261224C500");
    assert_eq!(
        (g.iv, g.delta, g.theta, g.rho),
        (Some(d("0.31")), Some(d("0.52")), Some(d("-0.04")), None)
    );
    assert_eq!(g.at_ms, Some(1_800_000_000_000));
    let none = json!({"delta": "NaN", "eventSymbol": ".X", "eventType": "Greeks"});
    assert_eq!(greeks(&none), None);

    let row = json!({"dayClosePrice": "NaN", "dayHighPrice": 1.5, "dayLowPrice": 1.0, "dayOpenPrice": 1.1, "openInterest": 812.0, "prevDayClosePrice": 1.2, "prevDayVolume": 30.0, "eventSymbol": ".SPY261224C500", "eventType": "Summary"});
    let (_, day) = summary(&row).unwrap();
    assert_eq!(
        (
            day.open,
            day.high,
            day.low,
            day.close,
            day.prev_close,
            day.prev_volume,
            day.open_interest
        ),
        (
            Some(d("1.1")),
            Some(d("1.5")),
            Some(d("1")),
            None,
            Some(d("1.2")),
            Some(d("30")),
            Some(d("812"))
        )
    );
}

#[test]
fn an_underlyings_statistics_are_its_underlying_configuration_and_series_rows() {
    let row = json!({"callVolume": 1000.0, "putVolume": 900.0, "volatility": 0.22, "time": 1800000000000_i64, "eventSymbol": "SPY", "eventType": "Underlying"});
    let (symbol, stats) = underlying(&row).unwrap();
    assert_eq!(symbol, "SPY");
    assert_eq!(
        (stats.iv, stats.call_volume, stats.put_volume),
        (Some(d("0.22")), Some(d("1000")), Some(d("900")))
    );

    let delta: Vec<f64> = (1..=10).map(f64::from).collect();
    let row = json!({"eventSymbol": "SPY{type=optstat}", "eventType": "Configuration", "attachment": {
        "iv": 0.2, "hv": 0.18, "52wIVHigh": 0.4, "52wIVLow": 0.1, "52wHVHigh": 0.35, "52wHVLow": "NaN", "ivPercentile": 55.0,
        "callVolume": 1000.0, "putVolume": 900.0, "putCallRatio": 0.9, "vwap": 500.5,
        "callBelowBidFrac": 0.1, "callBetweenMarketFrac": 0.6, "callOverAskFrac": 0.3,
        "putBelowBidFrac": 0.2, "putBetweenMarketFrac": 0.5, "putOverAskFrac": 0.3,
        "totalBelowBidFrac": 0.15, "totalBetweenMarketFrac": 0.55, "totalOverAskFrac": 0.3,
        "perDeltaCall": delta, "perDeltaPut": ["NaN", 2.0]}});
    let (symbol, stat) = optstat(&row).unwrap();
    assert_eq!(symbol, "SPY");
    assert_eq!(
        (stat.iv, stat.hv, stat.iv_high_52w, stat.hv_low_52w),
        (Some(d("0.2")), Some(d("0.18")), Some(d("0.4")), None)
    );
    assert_eq!(
        (stat.put_call_ratio, stat.vwap, stat.total_over_ask),
        (Some(d("0.9")), Some(d("500.5")), Some(d("0.3")))
    );
    assert_eq!(stat.per_delta_call.len(), 10);
    assert_eq!(stat.per_delta_put, [None, Some(d("2"))]);
    let other =
        json!({"eventSymbol": "SPY{type=other}", "eventType": "Configuration", "attachment": {}});
    assert_eq!(optstat(&other), None);

    let row = json!({"expiration": 20_450, "volatility": 0.27, "eventSymbol": "SPY", "eventType": "Series"});
    let (_, expiry) = series(&row).unwrap();
    assert_eq!((expiry.expiration, expiry.iv), (20_450, d("0.27")));
    assert_eq!(
        series(
            &json!({"expiration": 20_450, "volatility": "NaN", "eventSymbol": "SPY", "eventType": "Series"})
        ),
        None
    );
}
