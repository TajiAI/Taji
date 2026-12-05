//! Extended-print conformance: each equity tick source's own mapper, fed a
//! frame of an after-hours print, answers a trade at that print's price and
//! instant, in `extended` and out of `regular`. A source whose extended ticks
//! are wrong (the 2026-10-29 frozen SPY spot) fails here, not in an alert.
//! A frame holding two lasts (Robinhood, Schwab) carries an extended last
//! newer than its regular one; a per-print vendor one print at 18:16 ET.

use std::collections::VecDeque;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde_json::json;
use taji_brokerage::{DataProduct, EquitySession, InstrumentClass, ProviderId, TradeTick};

use crate::hub::in_equity_session;
use crate::hub::products::{Span, reads};
use crate::hub::stream::TickEvent;

/// 2026-09-15 18:16 ET, the extended print.
const EVENING: i64 = 1_789_510_560;
/// 2026-09-15 16:00 ET, the regular last a two-last frame also holds.
const CLOSE: i64 = 1_789_502_400;
/// When Taji took the frame (ns).
const NOW: i64 = (EVENING + 1) * 1_000_000_000;
const SPY: &str = "SPY";
const EQUITY: InstrumentClass = InstrumentClass::Equity;
const PRICE: &str = "100.00";

/// Every provider.
fn every() -> [ProviderId; 14] {
    [
        taji_alpaca::provider(),
        taji_tradestation::provider(),
        taji_databento::provider(),
        taji_robinhood::provider(),
        taji_robinhood_web::provider(),
        taji_massive::provider(),
        taji_ibkr::provider(),
        taji_schwab::provider(),
        taji_tradovate::provider(),
        taji_edgar::provider(),
        taji_fred::provider(),
        taji_yahoo::provider(),
        cboe_daily::provider(),
        ProviderId::SYNTHETIC,
    ]
}

type Case = fn() -> Option<TradeTick>;

/// `provider`'s extended-print case: its mapper's trade off its fixture.
fn case(provider: ProviderId) -> Option<Case> {
    let cases: [(ProviderId, Case); 8] = [
        (taji_alpaca::provider(), alpaca),
        (taji_tradestation::provider(), tradestation),
        (taji_robinhood::provider(), robinhood),
        (taji_robinhood_web::provider(), robinhood_web),
        (taji_massive::provider(), massive),
        (taji_ibkr::provider(), ibkr),
        (taji_schwab::provider(), schwab),
        (taji_yahoo::provider(), yahoo),
    ];
    (cases.into_iter())
        .find(|(p, _)| *p == provider)
        .map(|(_, case)| case)
}

fn alpaca() -> Option<TradeTick> {
    let env = json!({
        "T": "t", "S": SPY, "i": 1001_u64, "x": "P",
        "p": 100.00, "s": 100, "c": ["@", "T"], "z": "B",
        "t": "2026-09-15T22:16:00Z",
    });
    match taji_alpaca::source::tick_event(SPY, EQUITY, &env, NOW)? {
        TickEvent::Trade(trade) => Some(trade),
        _ => None,
    }
}

fn tradestation() -> Option<TradeTick> {
    let q = json!({
        "Symbol": SPY, "Last": PRICE, "LastSize": "100",
        "TradeTime": "2026-09-15T22:16:00Z", "Bid": "99.95", "Ask": "100.05",
        "BidSize": "300", "AskSize": "200", "Close": "100.50",
        "MarketFlags": {"IsDelayed": false, "IsHalted": false},
    });
    taji_tradestation::source::quote_ticks(SPY, EQUITY, &q, NOW).1
}

fn robinhood() -> Option<TradeTick> {
    let row = json!({
        "symbol": SPY,
        "last_trade_price": "100.50", "last_trade_at_utc": CLOSE,
        "last_extended_price": PRICE, "last_extended_at_utc": EVENING,
        "bid": "99.95", "bid_at_utc": EVENING, "ask": "100.05", "ask_at_utc": EVENING,
    });
    taji_robinhood_reads::quote_row((SPY, EQUITY, taji_robinhood::provider()), &row, NOW).1
}

fn robinhood_web() -> Option<TradeTick> {
    let row = json!({
        "price": 100.00, "dayVolume": 100_000.0, "eventSymbol": SPY,
        "eventType": "TradeETH", "time": EVENING * 1_000,
    });
    taji_robinhood_web::source::row_pair((SPY, EQUITY), &row, NOW).1
}

fn massive() -> Option<TradeTick> {
    let element = json!({
        "ev": "T", "sym": SPY, "x": 4, "i": "1001",
        "p": 100.00, "s": 100, "c": [12], "t": EVENING * 1_000,
    });
    taji_massive::source::print((SPY, EQUITY), &element, false, NOW)
}

fn ibkr() -> Option<TradeTick> {
    let point = json!({
        "symbol": SPY,
        "latest_trade": {"price": 100.00, "size": 100, "at_utc": EVENING, "exchange": "ARCA"},
        "latest_quote": {"bid": 99.95, "ask": 100.05, "bid_size": 300, "ask_size": 200},
        "delayed": false,
    });
    taji_ibkr::source::quote_row(SPY, EQUITY, &point, NOW).1
}

fn schwab() -> Option<TradeTick> {
    let row = json!({
        "key": SPY,
        "LAST_PRICE": 100.00, "LAST_SIZE": 100, "TRADE_TIME_MILLIS": EVENING * 1_000,
        "REGULAR_MARKET_LAST_PRICE": 100.5, "REGULAR_MARKET_TRADE_MILLIS": CLOSE * 1_000,
        "BID_PRICE": 99.95, "ASK_PRICE": 100.05, "QUOTE_TIME_MILLIS": EVENING * 1_000,
    });
    taji_schwab::source::level_one_row(SPY, EQUITY, &row, NOW).1
}

fn yahoo() -> Option<TradeTick> {
    let p = taji_yahoo::stream::Pricing {
        id: SPY.into(),
        price: 100.00,
        time: EVENING * 1_000,
        last_size: Some(100),
        price_hint: Some(2),
    };
    taji_yahoo::source::print(SPY, EQUITY, &p, NOW, &mut VecDeque::new())
}

#[test]
fn every_equity_tick_source_maps_an_extended_print() {
    let price = Decimal::from_str(PRICE).expect("a price");
    for provider in every() {
        let Some(case) = case(provider) else { continue };
        let trade = case().unwrap_or_else(|| panic!("{}: no trade", provider.wire()));
        let at = trade.ts_event.map(|ns| ns.div_euclid(1_000_000_000));
        assert_eq!(
            (trade.price, at),
            (price, Some(EVENING)),
            "{}",
            provider.wire()
        );
        let at = at.expect("an instant");
        assert!(
            in_equity_session(EquitySession::Extended, at),
            "{}",
            provider.wire()
        );
        assert!(
            !in_equity_session(EquitySession::Regular, at),
            "{}",
            provider.wire()
        );
    }
}

/// The cases are exactly the providers that stream equity quotes or prints.
#[test]
fn every_equity_tick_source_has_an_extended_case() {
    let streams = |provider: ProviderId| {
        reads(provider).iter().any(|&(class, product, span)| {
            class == EQUITY
                && matches!(product, DataProduct::Quotes | DataProduct::Trades)
                && span == Span::Live
        })
    };
    let derived: Vec<&str> = every()
        .into_iter()
        .filter(|p| streams(*p))
        .map(ProviderId::wire)
        .collect();
    let cased: Vec<&str> = every()
        .into_iter()
        .filter(|p| case(*p).is_some())
        .map(ProviderId::wire)
        .collect();
    assert_eq!(derived, cased);
}

/// `every()` covers every built-in source, so a newly seated source cannot be
/// skipped by `every_equity_tick_source_has_an_extended_case`.
#[test]
fn every_built_in_source_is_in_every() {
    let listed = every();
    for source in crate::hub::Vendors::builtin().seat().0 {
        let id = source.facts().id;
        assert!(
            listed.iter().any(|p| p.wire() == id),
            "{id} missing from extended::every()"
        );
    }
}
