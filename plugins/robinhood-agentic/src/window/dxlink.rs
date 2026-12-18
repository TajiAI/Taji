//! dxLink's server frames as Legend's page receives them on its md socket, which the window's tap reads: a frame,
//! a row's kind and symbol, its flags, a candle's bar, a `Quote` row's book, a `Trade` or `TradeETH` row's print and
//! an `Order` row, which [`book::Book`] folds into a symbol's depth.
//!
//! The protocol is dxFeed's; every row here is one the web app received in the 2026-11-04 HAR, `Greeks`, `Summary`,
//! `Configuration`, `Underlying` and `Series` in the 2026-12-03 one. Data is `FULL` (an object per row, keyed by
//! field). A number the vendor has none for is the string `"NaN"`, read as absent.

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::book::BookSide;
use taji_plugin::vendor::types::{OHLCV, px};

// T7's tap is its first caller.
#[cfg_attr(not(test), allow(dead_code))]
pub mod book;

/// The event kinds Legend's page receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Quote,
    Trade,
    /// A print outside regular hours.
    TradeEth,
    Candle,
    /// One order of a book.
    Order,
    /// An option's IV and greeks, dxFeed's Black-Scholes.
    Greeks,
    /// A day's open, high, low and close, an option's open interest.
    Summary,
    /// An underlying's option statistics, the figures in its `attachment`.
    Configuration,
    /// An underlying's 30-day IV and its day's call and put volume.
    Underlying,
    /// The IV of each option expiration.
    Series,
}

impl Kind {
    pub const ALL: [Self; 10] = [
        Self::Quote,
        Self::Trade,
        Self::TradeEth,
        Self::Candle,
        Self::Order,
        Self::Greeks,
        Self::Summary,
        Self::Configuration,
        Self::Underlying,
        Self::Series,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Quote => "Quote",
            Self::Trade => "Trade",
            Self::TradeEth => "TradeETH",
            Self::Candle => "Candle",
            Self::Order => "Order",
            Self::Greeks => "Greeks",
            Self::Summary => "Summary",
            Self::Configuration => "Configuration",
            Self::Underlying => "Underlying",
            Self::Series => "Series",
        }
    }

    /// A row's kind by its `eventType`.
    #[must_use]
    pub fn of_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// A server frame, as far as the tap reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// `FEED_DATA` rows, `FULL` objects, and the channel they came on.
    Rows {
        channel: u64,
        rows: Vec<Value>,
    },
    Keepalive,
    /// Anything else (`SETUP`, `AUTH_STATE`, …).
    Other,
}

/// One text frame. A frame that is not a JSON object is [`Frame::Other`].
#[must_use]
pub fn frame(text: &str) -> Frame {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return Frame::Other;
    };
    match frame["type"].as_str().unwrap_or_default() {
        "FEED_DATA" => Frame::Rows {
            channel: frame["channel"].as_u64().unwrap_or_default(),
            rows: frame["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row.is_object())
                .cloned()
                .collect(),
        },
        "KEEPALIVE" => Frame::Keepalive,
        _ => Frame::Other,
    }
}

/// A row's `eventType` and `eventSymbol`.
#[must_use]
pub fn keyed(row: &Value) -> Option<(Kind, &str)> {
    Some((
        Kind::of_name(row["eventType"].as_str()?)?,
        row["eventSymbol"].as_str()?,
    ))
}

/// A row's dxFeed `eventFlags`, as a snapshot reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags(u64);

impl Flags {
    const PENDING: u64 = 0x01;
    const REMOVE: u64 = 0x02;
    const BEGIN: u64 = 0x04;
    const END: u64 = 0x08;
    const SNIP: u64 = 0x10;

    #[must_use]
    pub fn of(row: &Value) -> Self {
        Self(row["eventFlags"].as_u64().unwrap_or_default())
    }

    /// The snapshot begins here: what was collected before it is void.
    #[must_use]
    pub const fn begins(self) -> bool {
        self.0 & Self::BEGIN != 0
    }

    /// The snapshot's last row, snipped or not.
    #[must_use]
    pub const fn closes(self) -> bool {
        self.0 & (Self::END | Self::SNIP) != 0
    }

    /// A transaction's row but its last.
    #[must_use]
    pub const fn pending(self) -> bool {
        self.0 & Self::PENDING != 0
    }

    /// The snapshot is whole: its last row, with nothing pending.
    #[must_use]
    pub const fn ends(self) -> bool {
        self.closes() && !self.pending()
    }

    /// A removal or an end marker: no bar.
    #[must_use]
    pub const fn sentinel(self) -> bool {
        self.0 & Self::REMOVE != 0
    }
}

/// A `Candle` row: the instrument's symbol (the attributes cut off), and its
/// bar, `None` for a removal or the snapshot's end marker (`NaN` prices).
/// `eventTime` is always 0 here, so the bar's start is `time`.
#[must_use]
pub fn candle(row: &Value) -> Option<(&str, Option<OHLCV>)> {
    let (Kind::Candle, symbol) = keyed(row)? else {
        return None;
    };
    let symbol = symbol.split_once('{').map_or(symbol, |(base, _)| base);
    Some((
        symbol,
        (!Flags::of(row).sentinel()).then(|| bar(row)).flatten(),
    ))
}

/// A `Quote` row's book: each side `None` where `NaN`, absent or zero, and the later of its sides' times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Book {
    pub bid: Option<Decimal>,
    pub ask: Option<Decimal>,
    /// UTC ms; `None` where both times are 0 or absent.
    pub at_ms: Option<i64>,
}

/// A `Quote` row's symbol and book; `None` for another kind or a row with neither side.
#[must_use]
pub fn quote(row: &Value) -> Option<(&str, Book)> {
    let (Kind::Quote, symbol) = keyed(row)? else {
        return None;
    };
    let side =
        |key: &str| px::from_json(&row[key]).filter(|p| p.is_sign_positive() && !p.is_zero());
    let at = |key: &str| row[key].as_i64().filter(|ms| *ms > 0);
    let book = Book {
        bid: side("bidPrice"),
        ask: side("askPrice"),
        at_ms: at("bidTime").max(at("askTime")),
    };
    (book.bid.is_some() || book.ask.is_some()).then_some((symbol, book))
}

/// A `Trade` or `TradeETH` row's print: no size, which Legend does not ask for (n22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Print {
    pub price: Decimal,
    /// UTC ms; `None` where 0 or absent.
    pub at_ms: Option<i64>,
    /// [`day_volume`]: a `Trade` row's alone.
    pub day_volume: Option<Decimal>,
}

/// A `Trade` or `TradeETH` row's symbol and print; `None` for another kind or a row with no price.
#[must_use]
pub fn print(row: &Value) -> Option<(&str, Print)> {
    let (Kind::Trade | Kind::TradeEth, symbol) = keyed(row)? else {
        return None;
    };
    let print = Print {
        price: px::from_json(&row["price"]).filter(|p| p.is_sign_positive())?,
        at_ms: row["time"].as_i64().filter(|ms| *ms > 0),
        day_volume: day_volume(row),
    };
    Some((symbol, print))
}

/// The day's volume so far off a `Trade` row's `dayVolume`, the vendor's own tally; `None` where it is `NaN`, absent
/// or negative, and off a `TradeETH` row, whose `dayVolume` counts the extended hours alone.
#[must_use]
pub fn day_volume(row: &Value) -> Option<Decimal> {
    let (Kind::Trade, _) = keyed(row)? else {
        return None;
    };
    px::from_json(&row["dayVolume"]).filter(|volume| !volume.is_sign_negative())
}

/// An `Order` row of Legend's Level 2: one order, or one price level of an aggregate source, keyed by `index`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderRow {
    /// Unique within its symbol and source.
    pub index: i64,
    /// `None` where `orderSide` is neither `BUY` nor `SELL`.
    pub side: Option<BookSide>,
    /// `None` where `NaN`, absent or not positive.
    pub price: Option<Decimal>,
    /// `None` where `NaN`, absent or negative.
    pub size: Option<Decimal>,
    /// The book it belongs to: `NTV`, `GLBX`, `AGGREGATE`, ….
    pub source: String,
    /// UTC ms; `None` where 0 or absent.
    pub at_ms: Option<i64>,
    pub flags: Flags,
}

impl OrderRow {
    /// A resting order: not a removal, on a side, at a price, of a size.
    #[must_use]
    pub fn rests(&self) -> bool {
        !self.flags.sentinel()
            && self.side.is_some()
            && self.price.is_some()
            && self.size.is_some_and(|size| !size.is_zero())
    }
}

/// An `Order` row's symbol and order; `None` for another kind or a row with no `index`.
#[cfg_attr(not(test), allow(dead_code))]
#[must_use]
pub fn order(row: &Value) -> Option<(&str, OrderRow)> {
    let (Kind::Order, symbol) = keyed(row)? else {
        return None;
    };
    let order = OrderRow {
        index: row["index"].as_i64()?,
        side: match row["orderSide"].as_str() {
            Some("BUY") => Some(BookSide::Bid),
            Some("SELL") => Some(BookSide::Ask),
            _ => None,
        },
        price: px::from_json(&row["price"]).filter(|p| p.is_sign_positive() && !p.is_zero()),
        size: px::from_json(&row["size"]).filter(|s| !s.is_sign_negative()),
        source: row["source"].as_str().unwrap_or_default().to_string(),
        at_ms: row["time"].as_i64().filter(|ms| *ms > 0),
        flags: Flags::of(row),
    };
    Some((symbol, order))
}

/// A candle's bar. A mark candle's or an index's volume is `NaN`, read as 0
/// as Massive's index bars are; a negative one is no bar.
fn bar(row: &Value) -> Option<OHLCV> {
    let volume = px::from_json(&row["volume"]).unwrap_or_default();
    let volume = px::count("robinhood", volume, false)
        .map_err(|e| log::warn!("{e}"))
        .ok()?;
    Some(OHLCV {
        time: row["time"].as_i64()?.div_euclid(1000),
        open: px::from_json(&row["open"])?,
        high: px::from_json(&row["high"])?,
        low: px::from_json(&row["low"])?,
        close: px::from_json(&row["close"])?,
        volume,
        vwap: px::from_json(&row["vwap"]),
        trade_count: px::from_json(&row["count"]).filter(|n| !n.is_zero()),
        ..OHLCV::default()
    })
}

#[cfg(test)]
mod tests;
