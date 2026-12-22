//! dxLink's server frames as Legend's page receives them on its md socket, which the window's tap reads: a frame,
//! a row's kind and symbol, its flags, a candle's bar, a `Quote` row's book, a `Trade` or `TradeETH` row's print and
//! an `Order` row, which [`book::Book`] folds into a symbol's depth, and an option's `Greeks`, `Summary`, an underlying's
//! `Underlying`, `Configuration` (`optstat`) and `Series`. An option is keyed as dxLink spells it (`.SPY261224C500`);
//! its `Quote` and size-less `Trade` rows read as any other symbol's.
//!
//! The protocol is dxFeed's; every row here is one the web app received in the 2026-11-04 HAR, `Greeks`, `Summary`,
//! `Configuration`, `Underlying` and `Series` in the 2026-12-03 one. Data is `FULL` (an object per row, keyed by
//! field). A number the vendor has none for is the string `"NaN"`, read as absent.

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::book::BookSide;
use taji_plugin::vendor::types::{OHLCV, px};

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
    /// A day's open, high, low and close, a future's or an option's open interest.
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

/// A `Candle` row's `impVolatility`, `None` where `NaN` or absent: an equity's implied volatility at the bar's close.
#[must_use]
pub fn implied(row: &Value) -> Option<Decimal> {
    num(&row["impVolatility"])
}

/// A `Quote` row's book: each side `None` where `NaN`, absent or zero, and the later of its sides' times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Book {
    pub bid: Option<Decimal>,
    pub ask: Option<Decimal>,
    /// Each stated side's size.
    pub bid_size: Option<Decimal>,
    pub ask_size: Option<Decimal>,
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
    let (bid, ask) = (side("bidPrice"), side("askPrice"));
    let book = Book {
        bid,
        ask,
        bid_size: bid.and_then(|_| side("bidSize")),
        ask_size: ask.and_then(|_| side("askSize")),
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
#[must_use]
pub fn order(row: &Value) -> Option<(&str, OrderRow)> {
    let (Kind::Order, symbol) = keyed(row)? else {
        return None;
    };
    let order = OrderRow {
        // Live Legend sends 64-bit order indices as decimal strings and names the side field `side`.
        index: row["index"]
            .as_i64()
            .or_else(|| row["index"].as_str()?.parse().ok())?,
        side: match row["orderSide"].as_str().or_else(|| row["side"].as_str()) {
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

/// A number off `value` as [`px::from_json`] reads it, `None` where `NaN` or absent.
fn num(value: &Value) -> Option<Decimal> {
    px::from_json(value)
}

/// A row's `time`, UTC ms; `None` where 0 or absent.
#[must_use]
pub fn at_ms(row: &Value) -> Option<i64> {
    row["time"].as_i64().filter(|ms| *ms > 0)
}

/// An option's `Greeks` row: dxFeed's Black-Scholes IV and greeks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Greeks {
    pub iv: Option<Decimal>,
    pub delta: Option<Decimal>,
    pub gamma: Option<Decimal>,
    pub theta: Option<Decimal>,
    pub vega: Option<Decimal>,
    pub rho: Option<Decimal>,
    pub at_ms: Option<i64>,
}

/// A `Greeks` row's symbol and figures; `None` for another kind or a row with none.
#[must_use]
pub fn greeks(row: &Value) -> Option<(&str, Greeks)> {
    let (Kind::Greeks, symbol) = keyed(row)? else {
        return None;
    };
    let greeks = Greeks {
        iv: num(&row["volatility"]),
        delta: num(&row["delta"]),
        gamma: num(&row["gamma"]),
        theta: num(&row["theta"]),
        vega: num(&row["vega"]),
        rho: num(&row["rho"]),
        at_ms: at_ms(row),
    };
    let any = [
        greeks.iv,
        greeks.delta,
        greeks.gamma,
        greeks.theta,
        greeks.vega,
        greeks.rho,
    ]
    .iter()
    .any(Option::is_some);
    any.then_some((symbol, greeks))
}

/// A `Summary` row: a day's open, high, low and close, the previous day's close and volume, a future's or an option's
/// open interest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    pub open: Option<Decimal>,
    pub high: Option<Decimal>,
    pub low: Option<Decimal>,
    pub close: Option<Decimal>,
    pub prev_close: Option<Decimal>,
    pub prev_volume: Option<Decimal>,
    pub open_interest: Option<Decimal>,
}

/// A `Summary` row's symbol and day; `None` for another kind or a row with none of its figures.
#[must_use]
pub fn summary(row: &Value) -> Option<(&str, Day)> {
    let (Kind::Summary, symbol) = keyed(row)? else {
        return None;
    };
    let price = |key: &str| num(&row[key]).filter(|p| p.is_sign_positive());
    let count = |key: &str| num(&row[key]).filter(|n| !n.is_sign_negative());
    let day = Day {
        open: price("dayOpenPrice"),
        high: price("dayHighPrice"),
        low: price("dayLowPrice"),
        close: price("dayClosePrice"),
        prev_close: price("prevDayClosePrice"),
        prev_volume: count("prevDayVolume"),
        open_interest: count("openInterest"),
    };
    let any = [
        day.open,
        day.high,
        day.low,
        day.close,
        day.prev_close,
        day.prev_volume,
        day.open_interest,
    ]
    .iter()
    .any(Option::is_some);
    any.then_some((symbol, day))
}

/// An `Underlying` row: its 30-day IV and the day's call and put volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub iv: Option<Decimal>,
    pub call_volume: Option<Decimal>,
    pub put_volume: Option<Decimal>,
    pub at_ms: Option<i64>,
}

/// An `Underlying` row's symbol and figures; `None` for another kind or a row with none.
#[must_use]
pub fn underlying(row: &Value) -> Option<(&str, Stats)> {
    let (Kind::Underlying, symbol) = keyed(row)? else {
        return None;
    };
    let count = |key: &str| num(&row[key]).filter(|n| !n.is_sign_negative());
    let stats = Stats {
        iv: num(&row["volatility"]),
        call_volume: count("callVolume"),
        put_volume: count("putVolume"),
        at_ms: at_ms(row),
    };
    [stats.iv, stats.call_volume, stats.put_volume]
        .iter()
        .any(Option::is_some)
        .then_some((symbol, stats))
}

/// A `Configuration` row's `optstat` attachment, whole: each figure `None` where `NaN` or absent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OptStat {
    pub iv: Option<Decimal>,
    pub hv: Option<Decimal>,
    pub iv_high_52w: Option<Decimal>,
    pub iv_low_52w: Option<Decimal>,
    pub hv_high_52w: Option<Decimal>,
    pub hv_low_52w: Option<Decimal>,
    pub iv_percentile: Option<Decimal>,
    pub call_volume: Option<Decimal>,
    pub put_volume: Option<Decimal>,
    pub put_call_ratio: Option<Decimal>,
    pub vwap: Option<Decimal>,
    /// The share of volume that printed below the bid, between bid and ask, or over the ask.
    pub call_below_bid: Option<Decimal>,
    pub call_between: Option<Decimal>,
    pub call_over_ask: Option<Decimal>,
    pub put_below_bid: Option<Decimal>,
    pub put_between: Option<Decimal>,
    pub put_over_ask: Option<Decimal>,
    pub total_below_bid: Option<Decimal>,
    pub total_between: Option<Decimal>,
    pub total_over_ask: Option<Decimal>,
    /// Volume by delta bucket, in the vendor's order, a bucket `None` where `NaN`.
    pub per_delta_call: Vec<Option<Decimal>>,
    pub per_delta_put: Vec<Option<Decimal>>,
}

/// A `Configuration` row's underlying (the `{type=optstat}` cut off) and its attachment; `None` for another kind,
/// another `type` or a row with no attachment object.
#[must_use]
pub fn optstat(row: &Value) -> Option<(&str, OptStat)> {
    let (Kind::Configuration, symbol) = keyed(row)? else {
        return None;
    };
    let (symbol, attributes) = symbol.split_once('{')?;
    if attributes.trim_end_matches('}') != "type=optstat" {
        return None;
    }
    let a = row["attachment"].as_object()?;
    let get = |key: &str| a.get(key).and_then(num);
    let buckets = |key: &str| {
        a.get(key)
            .and_then(Value::as_array)
            .map(|b| b.iter().map(num).collect())
            .unwrap_or_default()
    };
    Some((
        symbol,
        OptStat {
            iv: get("iv"),
            hv: get("hv"),
            iv_high_52w: get("52wIVHigh"),
            iv_low_52w: get("52wIVLow"),
            hv_high_52w: get("52wHVHigh"),
            hv_low_52w: get("52wHVLow"),
            iv_percentile: get("ivPercentile"),
            call_volume: get("callVolume"),
            put_volume: get("putVolume"),
            put_call_ratio: get("putCallRatio"),
            vwap: get("vwap"),
            call_below_bid: get("callBelowBidFrac"),
            call_between: get("callBetweenMarketFrac"),
            call_over_ask: get("callOverAskFrac"),
            put_below_bid: get("putBelowBidFrac"),
            put_between: get("putBetweenMarketFrac"),
            put_over_ask: get("putOverAskFrac"),
            total_below_bid: get("totalBelowBidFrac"),
            total_between: get("totalBetweenMarketFrac"),
            total_over_ask: get("totalOverAskFrac"),
            per_delta_call: buckets("perDeltaCall"),
            per_delta_put: buckets("perDeltaPut"),
        },
    ))
}

/// A `Series` row: one expiration's IV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expiry {
    /// dxFeed's `expiration`, as sent: an integer, read by whoever maps it to a date.
    pub expiration: i64,
    pub iv: Decimal,
}

/// A `Series` row's underlying and expiry; `None` for another kind or a row with no expiration or IV.
#[must_use]
pub fn series(row: &Value) -> Option<(&str, Expiry)> {
    let (Kind::Series, symbol) = keyed(row)? else {
        return None;
    };
    let expiry = Expiry {
        expiration: row["expiration"].as_i64()?,
        iv: num(&row["volatility"])?,
    };
    Some((symbol, expiry))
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
