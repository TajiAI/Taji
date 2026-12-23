//! The hub's platform products a plugin reads with [`Cx::get`](crate::Cx::get), each a
//! [`Platform`]. A row is what `GET /get/<product>` answers, the kernel's derived
//! figures included: one field per column of `schema/wire.json`'s
//! `x-taji.products.<product>.columns` (`tests/hub.rs` holds them to it), a
//! `Timestamp` column in epoch microseconds and a `Date32` one `YYYY-MM-DD`.

use std::fmt::Write;
use std::marker::PhantomData;
use std::time::Duration;

use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::Refusal;

/// A platform product: its `GET /get/<PRODUCT>` word and its row.
pub trait Platform {
    /// The product's word.
    const PRODUCT: &'static str;
    /// One row of its answer.
    type Row: DeserializeOwned;
}

/// A platform product the kernel serves on [`Cx::stream`](crate::Cx::stream).
pub trait Streamable: Platform {}

/// A [`Streamable`] product paced by `every`: `chains` at most once a cell, `depth` each
/// symbol's last book at every close, or every book where `every` is absent; the others are
/// lossless, every row sent, so `every` does not apply to them.
pub trait Sampled: Streamable {}

/// A span of feed sequence numbers dropped before the next batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    /// First dropped sequence number, inclusive.
    pub from_seq: u64,
    /// Last dropped sequence number, inclusive.
    pub to_seq: u64,
}

/// What a `depth` book covers, as `GET /get/depth`'s `scope` metadata states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    /// Price levels per side; `None` where the vendor does not say.
    pub levels: Option<u16>,
    /// ISO 10383 MIC codes of the venues the book is from; `None` where the vendor does not say.
    pub venues: Option<Vec<String>>,
}

/// One `get` or `stream` batch: its rows, the instant it was knowable, any gap before it,
/// a chain's spot, a depth book's symbol and scope, the book's `shut`, a `get`'s next-page cursor, the tape's provider and sample mark, or its feed's delay.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch<P: Platform> {
    /// The answer's rows.
    pub rows: Vec<P::Row>,
    /// When the answer was knowable, UTC seconds.
    pub knowable_utc: i64,
    /// When the answer was knowable, epoch milliseconds; a `get`'s is `knowable_utc` to the second.
    pub knowable_ms: i64,
    /// The symbol a `depth` frame is the book of; `None` on the other products and on a `get`.
    pub symbol: Option<String>,
    /// Why `symbol`'s book is gone (a `depth` stream's lapse), with no rows; the stream goes on.
    pub shut: Option<String>,
    /// Rows of a lossless product dropped before this batch; never set on `chains` or `depth`.
    pub gap: Option<Gap>,
    /// The underlying's price, where the answer states one.
    pub spot: Option<Decimal>,
    /// What a `depth` answer's books cover, where its provider states it.
    pub scope: Option<Scope>,
    /// A `get` the kernel clamped (`limit`, 5,000 unasked and 10,000 at most): `rows` are a
    /// page, and `Query::cursor` of this reads the next. Never set on a stream.
    pub cursor: Option<String>,
    /// The provider word whose rows these are, where the kernel names it (a trades batch).
    pub provider: Option<String>,
    /// The rows are a provider's conflated sample of its tape, not the whole of it.
    pub sampled: bool,
    /// How late the underlying's feed runs, in seconds, where the kernel marks it delayed (a
    /// `chains` batch off Yahoo's `delayed` feed): a figure off these rows is delayed by as much.
    pub delay_s: Option<i64>,
}

/// A query of `P`, as `GET /get/<product>?<query>` takes it.
#[derive(Debug, Clone)]
pub struct Query<P> {
    pairs: Vec<(String, String)>,
    product: PhantomData<fn() -> P>,
}

impl<P: Platform> Query<P> {
    /// A query of `symbols` (`"index:$SPX"`, comma-separated for several, or an [`Item`](crate::Item)).
    pub fn of(symbols: impl Into<String>) -> Self {
        Self {
            pairs: vec![("symbols".into(), symbols.into())],
            product: PhantomData,
        }
    }

    /// Rows from `t`, UTC seconds, inclusive.
    pub fn from(self, t: i64) -> Self {
        self.word("from", &t.to_string())
    }

    /// Rows before `t`, UTC seconds.
    pub fn to(self, t: i64) -> Self {
        self.word("to", &t.to_string())
    }

    /// The answer as it was knowable at `t`, UTC seconds.
    pub fn at(self, t: i64) -> Self {
        self.word("at", &t.to_string())
    }

    /// At most `n` rows.
    pub fn limit(self, n: u64) -> Self {
        self.word("limit", &n.to_string())
    }

    /// The next page of a clamped read: a [`Batch::cursor`], in place of every other word, which the kernel refuses beside it.
    pub fn cursor(mut self, id: &str) -> Self {
        self.pairs.clear();
        self.word("cursor", id)
    }

    /// Any other query word (`timeframe`, `session`), as the product takes it.
    pub fn word(mut self, name: &str, value: &str) -> Self {
        self.pairs.push((name.into(), value.into()));
        self
    }

    pub(crate) fn check(&self) -> Result<(), Refusal> {
        let has = |k: &str| self.pairs.iter().any(|(name, _)| name == k);
        if has("at") && has("every") {
            return Err(Refusal::new(
                400,
                "bad_ask",
                "`at` and `every` are exclusive: use `at` for a past read or `every` for a stream",
            ));
        }
        Ok(())
    }

    pub(crate) fn encoded(&self) -> String {
        let mut q = String::new();
        for (i, (k, v)) in self.pairs.iter().enumerate() {
            if i > 0 {
                q.push('&');
            }
            q.push_str(&escape(k));
            q.push('=');
            q.push_str(&escape(v));
        }
        q
    }
}

impl<P: Sampled> Query<P> {
    /// Sample interval of a stream, to the millisecond; the kernel's range is `depth` 0.1 s to
    /// an hour and `chains` 1 s to an hour. `depth` without it streams every event.
    pub fn every(self, every: Duration) -> Self {
        let ms = every.as_millis();
        let secs = if ms.is_multiple_of(1000) {
            (ms / 1000).to_string()
        } else {
            format!("{}.{:03}", ms / 1000, ms % 1000)
                .trim_end_matches('0')
                .to_owned()
        };
        self.word("every", &secs)
    }
}

impl Query<Depth> {
    /// Fold the book to `n` ticks a row (1 to 1000), each row a multiple of the step.
    pub fn ticks(self, n: u16) -> Self {
        self.word("ticks", &n.to_string())
    }

    /// At most `n` rows a side.
    pub fn levels(self, n: u16) -> Self {
        self.word("levels", &n.to_string())
    }

    /// The book built order by order, off a provider that builds one; refused where none is.
    pub fn by_order(self) -> Self {
        self.word("by_order", "1")
    }

    /// Every linked venue's book of a crypto item summed into one, provider `composite`; with no `provider`, `by_order` or `extended`.
    pub fn composite(self) -> Self {
        self.word("composite", "1")
    }

    /// Keep levels that left a full side's window, off a sliced plugin stream (`every` and `ticks`).
    pub fn extended(self) -> Self {
        self.word("extended", "1")
    }
}

/// Percent-encodes all but RFC 3986's unreserved bytes.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// `GET /get/bars`.
#[derive(Debug, Clone, Copy)]
pub struct Bars;
/// `GET /get/quotes`.
#[derive(Debug, Clone, Copy)]
pub struct Quotes;
/// `GET /get/trades`.
#[derive(Debug, Clone, Copy)]
pub struct Trades;
/// `GET /get/depth`.
#[derive(Debug, Clone, Copy)]
pub struct Depth;
/// `GET /get/chains`.
#[derive(Debug, Clone, Copy)]
pub struct Chains;

impl Platform for Bars {
    const PRODUCT: &'static str = "bars";
    type Row = Bar;
}
impl Platform for Quotes {
    const PRODUCT: &'static str = "quotes";
    type Row = Quote;
}
impl Platform for Trades {
    const PRODUCT: &'static str = "trades";
    type Row = Trade;
}
impl Platform for Depth {
    const PRODUCT: &'static str = "depth";
    type Row = DepthLevel;
}
impl Platform for Chains {
    const PRODUCT: &'static str = "chains";
    type Row = Chain;
}
impl Streamable for Trades {}
impl Streamable for Depth {}
impl Streamable for Chains {}
impl Sampled for Depth {}
impl Sampled for Chains {}

macro_rules! of {
    ($($product:ident),*) => {$(
        impl $product {
            /// A query of `item` (`"index:$SPX"` or an [`Item`](crate::Item)).
            pub fn of(item: impl Into<String>) -> Query<Self> {
                Query::of(item)
            }
        }
    )*};
}
of!(Bars, Quotes, Trades, Depth, Chains);

/// A `GET /get/bars` row: one bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub symbol: String,
    pub provider: Option<String>,
    pub start_dt: i64,
    pub knowable: i64,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub volume: Decimal,
    pub vwap: Option<Decimal>,
    pub trade_count: Option<Decimal>,
    pub up_volume: Option<Decimal>,
    pub down_volume: Option<Decimal>,
}

/// A `GET /get/quotes` row: an item's book top and last print, with the kernel's session figures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub symbol: String,
    pub ts: i64,
    pub ts_init: i64,
    pub provider: Option<String>,
    pub delayed: Option<bool>,
    pub delay_s: Option<i32>,
    pub halted: Option<bool>,
    pub session: Option<String>,
    pub bid: Option<Decimal>,
    pub ask: Option<Decimal>,
    pub last: Option<Decimal>,
    pub bid_size: Option<Decimal>,
    pub ask_size: Option<Decimal>,
    pub book_ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub last_exchange: Option<String>,
    pub last_conditions: Vec<String>,
    pub volume: Option<Decimal>,
    pub prev_close: Option<Decimal>,
    pub change: Option<Decimal>,
    pub change_pct: Option<Decimal>,
    pub session_close: Option<Decimal>,
    pub session_change: Option<Decimal>,
    pub session_change_pct: Option<Decimal>,
    pub market_session: Option<String>,
    pub next_session: Option<String>,
    pub next_at: Option<i64>,
    /// The day figures above that Taji worked out; the rest are the provider's.
    #[serde(default)]
    pub computed: Vec<String>,
}

/// A `GET /get/trades` row: one print.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trade {
    pub symbol: String,
    pub ts_event: Option<i64>,
    pub ts_init: i64,
    pub price: Decimal,
    pub size: Option<Decimal>,
    pub exchange: Option<String>,
    pub conditions: Vec<String>,
    pub delayed: Option<bool>,
    pub delay_s: Option<i32>,
    pub aggressor: Option<String>,
    /// The kernel's side: 1 buyer-initiated, -1 seller-initiated; null where nothing decides.
    pub side: Option<i64>,
    /// How `side` was reached: `stated`, `quote` or `tick`.
    pub side_by: Option<String>,
    pub off_exchange: Option<bool>,
}

/// A `GET /get/depth` row: one level of one side of the book.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DepthLevel {
    pub symbol: String,
    pub ts_event: i64,
    pub ts_init: i64,
    pub side: Option<String>,
    pub level: i64,
    pub price: Option<Decimal>,
    pub size: Option<Decimal>,
    pub count: Option<i64>,
    pub peak: Option<Decimal>,
    pub step: Option<Decimal>,
    /// The level is from an order book the kernel doubts.
    #[serde(default)]
    pub suspect: Option<bool>,
    /// The largest single order resting at the level.
    #[serde(default)]
    pub largest: Option<Decimal>,
    /// The earliest `ts_event` (ns) among the level's orders.
    #[serde(default)]
    pub oldest: Option<i64>,
    /// Size shown again at the level by iceberg refills since the last frame.
    #[serde(default)]
    pub refilled: Option<Decimal>,
    /// The newest instant (ns, Taji's clock) the source stood behind the level.
    #[serde(default)]
    pub confirmed: Option<i64>,
    /// The kernel's judgement of the book's feed: `behind`, `stale` or `lost`; null where live.
    #[serde(default)]
    pub feed: Option<String>,
    /// On a composite book alone: the providers whose books the frame sums, comma-separated.
    #[serde(default)]
    pub venues: Option<String>,
    /// On a composite book alone: the joined providers whose book is not in the frame, comma-separated; null where none is.
    #[serde(default)]
    pub missing: Option<String>,
}

/// A `GET /get/chains` row: one contract, with the figures the kernel derives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chain {
    pub underlying: String,
    pub provider: Option<String>,
    pub snapshot_dt: i64,
    pub contract: String,
    pub root: String,
    pub expiry: String,
    pub strike: Decimal,
    pub right: String,
    pub listed: bool,
    pub tradable: Option<bool>,
    pub ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub ticks: Option<Vec<Tick>>,
    pub spread_ticks: Option<Vec<Tick>>,
    pub last_trade_at: Option<i64>,
    pub first_notice: Option<String>,
    pub settlement: Option<String>,
    pub style: Option<String>,
    pub expiry_type: Option<String>,
    pub qty_step: Option<Decimal>,
    pub min_qty: Option<Decimal>,
    pub multiplier: Option<Decimal>,
    pub bid: Option<Decimal>,
    pub ask: Option<Decimal>,
    pub mid: Option<Decimal>,
    pub last: Option<Decimal>,
    pub spot: Option<Decimal>,
    pub volume: Option<Decimal>,
    pub open_interest: Option<Decimal>,
    pub bid_size: Option<Decimal>,
    pub ask_size: Option<Decimal>,
    pub last_size: Option<Decimal>,
    pub iv: Option<Decimal>,
    pub bid_iv: Option<Decimal>,
    pub ask_iv: Option<Decimal>,
    pub delta: Option<Decimal>,
    pub gamma: Option<Decimal>,
    pub theta: Option<Decimal>,
    pub vega: Option<Decimal>,
    pub rho: Option<Decimal>,
    pub theo: Option<Decimal>,
    pub std_dev: Option<Decimal>,
    pub breakeven: Option<Decimal>,
    pub p_itm: Option<Decimal>,
    pub p_otm: Option<Decimal>,
    pub p_be: Option<Decimal>,
    pub p_itm_iv: Option<Decimal>,
    pub p_otm_iv: Option<Decimal>,
    pub p_be_iv: Option<Decimal>,
    pub p_be_short_iv: Option<Decimal>,
    pub computed: Vec<String>,
    pub intrinsic: Option<Decimal>,
    pub time_value: Option<Decimal>,
    pub to_breakeven_pct: Option<Decimal>,
    pub distance: Option<Decimal>,
    pub distance_pct: Option<Decimal>,
    pub spread_pct: Option<Decimal>,
    pub bid_yield_pct: Option<Decimal>,
    pub ask_yield_pct: Option<Decimal>,
    pub bid_yield_ann_pct: Option<Decimal>,
    pub ask_yield_ann_pct: Option<Decimal>,
    pub iv_spread: Option<Decimal>,
}

/// One band of a contract's tick table: `increment` from price `from` up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tick {
    pub from: Decimal,
    pub increment: Decimal,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_is_seconds_to_the_millisecond() {
        let asked = |d| Depth::of("equity:AAPL").every(d).encoded();
        assert_eq!(
            asked(Duration::from_millis(250)),
            "symbols=equity%3AAAPL&every=0.25"
        );
        assert!(asked(Duration::from_secs(60)).ends_with("&every=60"));
        assert!(asked(Duration::from_millis(1500)).ends_with("&every=1.5"));
        assert!(asked(Duration::from_millis(1005)).ends_with("&every=1.005"));
    }

    #[test]
    fn ticks_and_levels_reach_the_query() {
        assert_eq!(
            Depth::of("equity:AAPL").ticks(5).levels(10).encoded(),
            "symbols=equity%3AAAPL&ticks=5&levels=10"
        );
    }

    #[test]
    fn by_order_reaches_the_query() {
        assert_eq!(
            Depth::of("crypto:BTC/USD").by_order().encoded(),
            "symbols=crypto%3ABTC%2FUSD&by_order=1"
        );
    }

    #[test]
    fn composite_reaches_the_query() {
        assert_eq!(
            Depth::of("crypto:BTC/USD").ticks(1).composite().encoded(),
            "symbols=crypto%3ABTC%2FUSD&ticks=1&composite=1"
        );
    }

    #[test]
    fn a_composite_rows_venues_and_missing_read_and_default_null() {
        let row = |extra: serde_json::Value| {
            let mut v = serde_json::json!({"symbol": "BTC/USD", "ts_event": 1, "ts_init": 1,
                "side": "bid", "level": 0, "price": "100", "size": "2", "count": null,
                "peak": null, "step": null});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<DepthLevel>(v).unwrap()
        };
        let joined = row(serde_json::json!({"venues": "venue_a,venue_b", "missing": "venue_c"}));
        assert_eq!(joined.venues.as_deref(), Some("venue_a,venue_b"));
        assert_eq!(joined.missing.as_deref(), Some("venue_c"));
        let one = row(serde_json::json!({}));
        assert_eq!((one.venues, one.missing), (None, None));
    }

    // The kernel's `a_rust_plugins_extended_depth_stream_is_accepted` takes this query.
    #[test]
    fn extended_reaches_the_query() {
        let q = Depth::of("crypto:BTC/USD")
            .ticks(1)
            .extended()
            .every(Duration::from_millis(100));
        assert_eq!(
            q.encoded(),
            "symbols=crypto%3ABTC%2FUSD&ticks=1&extended=1&every=0.1"
        );
    }

    // The SDK's `rust_decimal` features reach the kernel in a workspace build, which reads numbers too.
    #[test]
    fn a_decimal_reads_from_a_number_or_a_string() {
        let tick: Tick =
            serde_json::from_value(serde_json::json!({"from": 10, "increment": "0.01"})).unwrap();
        assert_eq!(
            tick,
            Tick {
                from: Decimal::from(10),
                increment: Decimal::new(1, 2)
            }
        );
    }
}
