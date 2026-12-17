//! Kraken's v2 frames as the platform's rows: a `book` frame folded into a
//! [`PriceBook`] and checked against its checksum, a `trade` frame as prints.
//! A price and size are read as the digits the server wrote (`RawValue`), since
//! the checksum hashes them with their trailing zeros.

use std::str::FromStr;

use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::value::RawValue;
use taji_plugin::vendor::TickEvent;
use taji_plugin::vendor::book::{BookSide, PriceBook};
use taji_plugin::vendor::brokerage::{Aggressor, InstrumentClass, TradeTick};
use taji_plugin::vendor::ticks;

/// One envelope: a data frame names its channel and `type`, a reply its `method`.
#[derive(Deserialize)]
pub struct Frame<'a> {
    pub channel: Option<&'a str>,
    #[serde(rename = "type")]
    pub kind: Option<&'a str>,
    pub method: Option<&'a str>,
    pub success: Option<bool>,
    pub error: Option<&'a str>,
    #[serde(borrow)]
    pub data: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Level<'a> {
    #[serde(borrow)]
    price: &'a RawValue,
    #[serde(borrow)]
    qty: &'a RawValue,
}

#[derive(Deserialize)]
struct BookData<'a> {
    #[serde(default, borrow)]
    bids: Vec<Level<'a>>,
    #[serde(default, borrow)]
    asks: Vec<Level<'a>>,
    checksum: Option<u64>,
    timestamp: Option<&'a str>,
}

#[derive(Deserialize)]
struct TradeData<'a> {
    symbol: &'a str,
    side: Option<&'a str>,
    #[serde(borrow)]
    price: &'a RawValue,
    #[serde(borrow)]
    qty: &'a RawValue,
    timestamp: Option<&'a str>,
}

/// A number as the server wrote it, its scale kept.
fn number(raw: &RawValue) -> Option<Decimal> {
    let text = raw.get();
    Decimal::from_str(text)
        .or_else(|_| Decimal::from_scientific(text))
        .ok()
}

fn stamp(at: Option<&str>) -> Option<i64> {
    let at = at?.parse::<jiff::Timestamp>().ok()?;
    i64::try_from(at.as_nanosecond()).ok()
}

/// What a `book` frame did to the book.
#[derive(Debug, PartialEq, Eq)]
pub enum Folded {
    /// Applied and the checksum matched; the frame's instant (ns), if stated.
    Ok(Option<i64>),
    /// Applied and the checksum did not match: the book is no longer the vendor's.
    Mismatch,
    /// Not a `book` frame, or one with no usable data.
    Skipped,
}

/// A `book` frame's levels folded into `book`: a snapshot resets it first, each
/// level sets its size (zero removes), the book is cut to [`crate::LEVELS`], and
/// the top ten are hashed against the frame's `checksum`.
pub fn fold(book: &mut PriceBook, kind: &str, data: &RawValue) -> Folded {
    let Ok(frames) = serde_json::from_str::<Vec<BookData>>(data.get()) else {
        return Folded::Skipped;
    };
    let mut result = Folded::Skipped;
    for frame in frames {
        if kind == "snapshot" {
            book.clear();
        }
        for (side, levels) in [(BookSide::Bid, &frame.bids), (BookSide::Ask, &frame.asks)] {
            for level in levels {
                if let (Some(price), Some(size)) = (number(level.price), number(level.qty)) {
                    book.set(side, price, size);
                }
            }
        }
        book.trim(crate::LEVELS);
        result = match frame.checksum {
            Some(sum) if u64::from(checksum(book)) != sum => Folded::Mismatch,
            _ => Folded::Ok(stamp(frame.timestamp)),
        };
        if result == Folded::Mismatch {
            break;
        }
    }
    result
}

/// A level's digits as the doc writes them: the number with no point and no
/// leading zeros, its trailing zeros kept.
fn digits(n: Decimal, out: &mut String) {
    let text = n.to_string().replace('.', "");
    out.push_str(text.trim_start_matches('0'));
}

/// The book's CRC32 as Kraken defines it: the top 10 asks (low to high) then
/// the top 10 bids (high to low), each level's price then size as [`digits`]
/// (docs.kraken.com/api/docs/guides/spot-ws-book-v2, fetched 2026-12-10).
pub fn checksum(book: &PriceBook) -> u32 {
    let mut text = String::new();
    for side in [BookSide::Ask, BookSide::Bid] {
        for (price, size) in book.top(side, 10) {
            digits(price, &mut text);
            digits(size, &mut text);
        }
    }
    crc32fast::hash(text.as_bytes())
}

/// A `trade` frame's prints for `symbol`, the taker's side as the aggressor
/// (docs.kraken.com/api/docs/websocket-v2/trade, fetched 2026-12-10).
pub fn trades(symbol: &str, data: &RawValue, ts_init: i64) -> Vec<TickEvent> {
    let Ok(prints) = serde_json::from_str::<Vec<TradeData>>(data.get()) else {
        return Vec::new();
    };
    prints
        .into_iter()
        .filter(|p| p.symbol == symbol)
        .filter_map(|p| {
            let aggressor = match p.side {
                Some("buy") => Some(Aggressor::Buy),
                Some("sell") => Some(Aggressor::Sell),
                _ => None,
            };
            let at = (stamp(p.timestamp), ts_init);
            print(symbol, (number(p.price)?, number(p.qty)), aggressor, at).map(TickEvent::Trade)
        })
        .collect()
}

/// One print of `symbol`, the socket's and the REST's alike.
pub fn print(
    symbol: &str,
    (price, qty): (Decimal, Option<Decimal>),
    aggressor: Option<Aggressor>,
    at: (Option<i64>, i64),
) -> Option<TradeTick> {
    let of = (symbol, InstrumentClass::Crypto, crate::provider());
    let tick = ticks::trade_tick(of, (price, qty), at, None)?;
    Some(TradeTick { aggressor, ..tick })
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::vendor::brokerage::DataProduct;
    use taji_plugin::vendor::brokerage::read::Filled;

    /// The guide's worked example (docs.kraken.com/api/docs/guides/spot-ws-book-v2,
    /// fetched 2026-12-10): ten levels a side and the checksum its page states.
    const SNAPSHOT: &str = r#"{"channel":"book","type":"snapshot","data":[{"symbol":"BTC/USD",
"bids":[{"price":45283.5,"qty":0.10000000},{"price":45283.4,"qty":1.54582015},{"price":45282.1,"qty":0.10000000},{"price":45281.0,"qty":0.10000000},{"price":45280.3,"qty":1.54592586},{"price":45279.0,"qty":0.07990000},{"price":45277.6,"qty":0.03310103},{"price":45277.5,"qty":0.30000000},{"price":45277.3,"qty":1.54602737},{"price":45276.6,"qty":0.15445238}],
"asks":[{"price":45285.2,"qty":0.00100000},{"price":45286.4,"qty":1.54571953},{"price":45286.6,"qty":1.54571109},{"price":45289.6,"qty":1.54560911},{"price":45290.2,"qty":0.15890660},{"price":45291.8,"qty":1.54553491},{"price":45294.7,"qty":0.04454749},{"price":45296.1,"qty":0.35380000},{"price":45297.5,"qty":0.09945542},{"price":45299.5,"qty":0.18772827}],
"checksum":3310070434,"timestamp":"2026-01-01T00:00:00.500000Z"}]}"#;

    fn frame(text: &str) -> (String, Box<RawValue>) {
        let f: Frame = serde_json::from_str(text).unwrap();
        (f.kind.unwrap().to_string(), f.data.unwrap().to_owned())
    }

    fn snapshot() -> PriceBook {
        let (kind, data) = frame(SNAPSHOT);
        let mut book = PriceBook::default();
        assert_eq!(
            fold(&mut book, &kind, &data),
            Folded::Ok(Some(1_767_225_600_500_000_000))
        );
        book
    }

    #[test]
    fn a_snapshot_whose_checksum_matches_folds() {
        assert_eq!(checksum(&snapshot()), 3_310_070_434);
    }

    #[test]
    fn a_checksum_that_does_not_match_is_a_mismatch() {
        let (kind, data) = frame(&SNAPSHOT.replace("3310070434", "3310070435"));
        assert_eq!(
            fold(&mut PriceBook::default(), &kind, &data),
            Folded::Mismatch
        );
    }

    /// An update sets a level, a zero size removes one, and the checksum is
    /// over the book after the whole message.
    #[test]
    fn an_update_folds_and_is_checked_over_the_book_after_it() {
        let mut book = snapshot();
        let mut want = snapshot();
        want.set(BookSide::Bid, "45283.5".parse().unwrap(), Decimal::ZERO);
        want.set(
            BookSide::Ask,
            "45285.1".parse().unwrap(),
            "0.50000000".parse().unwrap(),
        );
        let update = format!(
            r#"{{"channel":"book","type":"update","data":[{{"symbol":"BTC/USD",
"bids":[{{"price":45283.5,"qty":0.00000000}}],"asks":[{{"price":45285.1,"qty":0.50000000}}],
"checksum":{},"timestamp":"2026-01-01T00:00:01.000000Z"}}]}}"#,
            checksum(&want)
        );
        let (kind, data) = frame(&update);
        assert!(matches!(fold(&mut book, &kind, &data), Folded::Ok(Some(_))));
        assert_eq!(book.best_bid().unwrap().0, "45283.4".parse().unwrap());
        assert_eq!(book.best_ask().unwrap().0, "45285.1".parse().unwrap());
    }

    #[test]
    fn a_trade_states_its_takers_side() {
        let text = r#"{"channel":"trade","type":"update","data":[
{"symbol":"BTC/USD","side":"buy","price":50000.5,"qty":0.25,"ord_type":"market","trade_id":1,"timestamp":"2026-01-01T00:00:00.100000Z"},
{"symbol":"BTC/USD","side":"sell","price":50000.0,"qty":1.5,"ord_type":"limit","trade_id":2,"timestamp":"2026-01-01T00:00:00.200000Z"}]}"#;
        let f: Frame = serde_json::from_str(text).unwrap();
        let events = trades("BTC/USD", f.data.unwrap(), 7);
        let ticks: Vec<TradeTick> = events
            .into_iter()
            .map(|e| match e {
                TickEvent::Trade(t) => t,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            ticks.iter().map(|t| t.aggressor).collect::<Vec<_>>(),
            [Some(Aggressor::Buy), Some(Aggressor::Sell)]
        );
        assert_eq!(ticks[0].price, "50000.5".parse().unwrap());
        assert_eq!(ticks[0].ts_event, Some(1_767_225_600_100_000_000));
        let filled = ticks.iter().flat_map(Filled::filled);
        crate::source::assert_fills(InstrumentClass::Crypto, DataProduct::Trades, filled);
    }

    #[test]
    fn the_folded_book_fills_what_facts_declares() {
        let rows = snapshot().rows("BTC/USD", 1, 2);
        crate::source::assert_fills(
            InstrumentClass::Crypto,
            DataProduct::Depth,
            rows.iter().flat_map(Filled::filled),
        );
    }
}
