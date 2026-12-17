//! `fake`'s depth and trades for [`crate::fake::SYMBOL`]: a two-level book and
//! three prints, all stamped inside the first minute of Fri 2026-11-13's
//! regular session, so any read after it knows them; and a wall tape, four
//! buys at the live call wall just after [`crate::drift::LIVE_CROSS`], which
//! only the trades stream sends.

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{Rows, Unit, VendorError, ticks};

/// The session's open, 14:30:00Z.
pub const OPEN: i64 = 1_794_580_200;
/// The book's levels as `(side, level, price in cents, size)`, best first.
pub const BOOK: [(&str, i64, i64, i64); 4] = [
    ("bid", 0, 10_110, 300),
    ("bid", 1, 10_100, 200),
    ("ask", 0, 10_120, 400),
    ("ask", 1, 10_130, 100),
];
/// The prints as `(seconds past OPEN, price in cents, size)`.
pub const PRINTS: [(i64, i64, i64); 3] = [(1, 10_115, 10), (2, 10_116, 20), (3, 10_117, 30)];

/// The wall tape as `(ms past LIVE_CROSS, price in cents, size)`: buyer-led
/// prints at [`crate::drift::live_levels`]' second call wall, 890 in all.
pub const WALL: [(i64, i64, i64); 4] = [
    (65_000, 10_050, 190),
    (65_200, 10_050, 230),
    (65_400, 10_050, 260),
    (65_600, 10_050, 210),
];

const NS: i64 = 1_000_000_000;

/// `ask`'s body: a depth ask the book's rows, a trades ask the prints inside
/// `[from, to)`.
pub fn read(ask: &Unit) -> Result<Value, VendorError> {
    match ask.product {
        DataProduct::Depth => Ok(
            json!({ "rows": BOOK.map(|(side, level, price, size)| json!({
            "symbol": crate::fake::SYMBOL,
            "ts_utc": OPEN,
            "ts_event": OPEN * NS,
            "ts_init": OPEN * NS,
            "side": side,
            "level": level,
            "price": Decimal::new(price, 2).to_string(),
            "size": size.to_string(),
        })) }),
        ),
        DataProduct::Trades => {
            let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
            let of = (
                crate::fake::SYMBOL,
                InstrumentClass::Equity,
                crate::fake::provider(),
            );
            let rows = PRINTS
                .iter()
                .filter(|(t, ..)| (from..to).contains(&(OPEN + t)))
                .map(|&(t, price, size)| {
                    let at = (OPEN + t) * NS;
                    ticks::trade_tick(
                        of,
                        (Decimal::new(price, 2), Some(Decimal::from(size))),
                        (Some(at), at),
                        Some(false),
                    )
                });
            Ok(json!({ "rows": ticks::span_rows(of, DataProduct::Trades, rows) }))
        }
        other => Err(VendorError::NoSource(format!(
            "fake reads no {}",
            other.wire()
        ))),
    }
}

/// `raw`'s depth rows: each body row less the `ts_utc` the hub stamps it by.
pub fn rows(product: DataProduct, raw: &Value, _seen: i64) -> Rows {
    match product {
        DataProduct::Depth => Rows::Depth(
            raw["rows"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| {
                    let mut row = row.clone();
                    row.as_object_mut().expect("a row object").remove("ts_utc");
                    serde_json::from_value(row).expect("fake's depth row decodes")
                })
                .collect(),
        ),
        _ => Rows::None,
    }
}
