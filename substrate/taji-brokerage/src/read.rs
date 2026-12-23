//! The data read contract: what a client asks the hub ([`Get`], [`Policy`],
//! [`StreamAsk`]) and what it answers ([`Answer`], [`Update`], [`ReadError`]),
//! for the Rust caller, the wire and MCP alike. The model and its reasons:
//! `docs/architecture/data.md`. Types only: a [`Get`] is read by `Hub::get(&Get, &Policy,
//! now)`, the store's answer or a [`Miss`] (`hub::got` as [`Got`]), or by
//! `Hub::fetch(&Get, &Policy, &Paid)`, the walk off each provider;
//! `Hub::stream(&StreamAsk, &Policy)` is the live feed. The stored products
//! (`bars`, `chains`), `quotes` and the tick spans answer Arrow rows
//! ([`bars_schema`], [`chains_schema`], [`quotes_schema`], [`trades_schema`]);
//! an empty answer is a zero-row batch on its schema.
//!
//! Time is UTC seconds in a field ending `_utc`; a price or size a decision
//! reads is a [`Decimal`] string; absent is `null`. `ProviderId`,
//! `InstrumentClass`, `Timeframe`, `Adjustment` and `EquitySession` ride as
//! their wire words.

use std::collections::BTreeMap;
use std::sync::Arc;

use arrow::array::RecordBatch;
use arrow::datatypes::{DataType, Field, Schema, SchemaRef, TimeUnit};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_types::{Adjustment, OHLCV, Timeframe};

use crate::capabilities::{DataProduct, EquitySession};
use crate::chain::{ChainRow, Expiry};
use crate::data_request::{
    FIAT, InstrumentClass, ProviderId, adjustment_of_word, adjustment_word, dated_future_parts_at,
    is_continuous, is_dated_future, is_future_option, parse_legs,
};
use crate::intent::{Instrument, Leg, Side, option_parts};
use crate::reference::counted;

/// Who may set what: the wire and MCP set `provider` and `refresh`, the wire `wait`, `first`, `by_order` and `composite`; `fetch`
/// sets `buy` and `dry_run`; a seat sets `lagged` and `prefer` (its own
/// pick), as a chart sets `prefer` (its stream's); `store_only` is for a caller reading only the store;
/// the kernel sets `lane` and `live_only`, the hub's series and pages set `joins`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Policy {
    /// A pin: only this provider, or an account handle resolved to one.
    #[serde(with = "provider_word::option")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "provider_word::option::schema")
    )]
    pub provider: Option<ProviderId>,
    /// A caller's lift, above `link.prefer.data`: a seat's own pick, a chart's stream provider.
    #[serde(with = "provider_word::option")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "provider_word::option::schema")
    )]
    pub prefer: Option<ProviderId>,
    pub buy: bool,
    /// Price the ask, fetch nothing.
    pub dry_run: bool,
    /// Ask the vendor even where the store answers: a now read inside its freshness
    /// window, a bars span over what is held.
    pub refresh: bool,
    /// Admit delayed feeds behind real-time ones.
    pub lagged: bool,
    /// A stream on no delayed plan, `lagged` or not, at open or after a
    /// reroute; a tick its vendor marks delayed lapses it.
    #[serde(skip)]
    pub live_only: bool,
    /// An order is placed on this stream: no plugin's process feeds it, at
    /// open or after a reroute.
    #[serde(skip)]
    pub acts: bool,
    /// A live book off a provider that builds it order by order alone
    /// (`Facts::by_order`): a depth read's `by_order` word.
    #[serde(skip)]
    pub by_order: bool,
    /// Every routed provider's live book summed: a depth read's `composite` word.
    #[serde(skip)]
    pub composite: bool,
    /// Answer from the store alone; never a vendor.
    pub store_only: bool,
    /// A joined read reads every candidate inline, never answering `pending`.
    #[serde(default)]
    pub wait: bool,
    /// A search answers off the first of its providers to answer, joining no other's rows.
    #[serde(default)]
    pub first: bool,
    /// The store workers this read's queries wait on: never a client's word.
    #[serde(skip)]
    pub lane: Lane,
    /// The instants whose joins a composed read checks, both ends included;
    /// `None`, the read's interior. Set where a read meets bars its reader
    /// already holds.
    #[serde(skip)]
    pub joins: Option<(i64, i64)>,
}

/// Which of the store's worker queues a read's queries take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Lane {
    /// A live seat's, an exit's or a watch's: a worker reserved for it.
    Live,
    /// The window's and MCP's.
    #[default]
    Interactive,
    /// A `fetch`: its own workers, so it never takes the others'.
    Bulk,
    /// Inline on the caller's thread, in no queue.
    Run,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StreamAsk {
    pub product: DataProduct,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<String>"))]
    pub symbols: Vec<Subject>,
    /// Bars only: the timeframe folded from the 1m upstream.
    #[serde(with = "timeframe_word::option")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "timeframe_word::option::schema")
    )]
    pub timeframe: Option<Timeframe>,
    /// Backfill closed rows from here (a prior answer's `through_utc`) before live rows.
    pub since_utc: Option<i64>,
    /// The session the consumer asked, `None` each item's
    /// [`EquitySession::default_for`]: an equity's routes the stream and cuts
    /// what it hears; another class's streams every session it trades.
    #[serde(
        default,
        with = "session_wire::option",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub session: Option<EquitySession>,
    pub words: BTreeMap<String, String>,
}

impl StreamAsk {
    /// The session `class`'s items stream under: the asked one, else its
    /// [`EquitySession::default_for`] at this ask's timeframe (daily when none).
    #[must_use]
    pub fn session_for(&self, class: InstrumentClass) -> EquitySession {
        self.session.unwrap_or_else(|| {
            EquitySession::default_for(class, self.timeframe.unwrap_or(Timeframe::Daily))
        })
    }
}

/// `Err` only for a refusal of the whole ask: `bad_ask`, `budget`, `not_linked`
/// of a pinned provider, `fetch_first` on the whole span, `not_served` for every
/// class group. Everything else is per symbol in `missing`. On the wire: 200
/// when any part answered, else the first `missing` error's status and body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Answer {
    pub product: DataProduct,
    /// One per symbol that answered, in the asked order. A product keyed by no symbol
    /// answers one part per (class, provider) that answered, `symbol: None`.
    pub parts: Vec<Part>,
    /// One per symbol that did not, with why.
    pub missing: Vec<Missing>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Part {
    /// The asked item, its `Display` form on the wire; `None` for a product
    /// keyed by no symbol.
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub symbol: Option<Subject>,
    /// `None` for a part of no instrument class (a `series:` item, the
    /// economic calendar).
    #[serde(with = "class_word::option")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "class_word::option::schema")
    )]
    pub class: Option<InstrumentClass>,
    /// Who served it. `None` only for a part read from a custom dataset.
    #[serde(with = "provider_word::option")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "provider_word::option::schema")
    )]
    pub provider: Option<ProviderId>,
    pub source: Source,
    pub fetched_at_utc: Option<i64>,
    /// Span reads: every row the provider serves in `[from_utc, through_utc)` is in
    /// `rows` (the end of the last closed bar, or the limit's cut). Page or stream on from it.
    pub through_utc: Option<i64>,
    pub count: usize,
    /// `limit` cut the rows; ask again from `through_utc`.
    pub clamped: bool,
    pub rows: Rows,
    /// A partial answer. A span part's `rows` are always contiguous from the ask's
    /// `from_utc`: a refused uncovered head refuses the whole part (it goes to
    /// `missing`); a refused tail (a rate limit mid-fetch) is this partial answer.
    pub error: Option<ReadError>,
    /// `dry_run`: what the uncovered span costs, `rows` the product's shape empty
    /// (a zero-row batch, `Native([])`), `count` 0. Else what this read
    /// spent, if anything.
    #[serde(default, with = "usd_string::option")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub cost_usd: Option<Decimal>,
    /// A composed equity bars part: which provider's series answers each
    /// stretch of `rows`, in time order. Empty for every other part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
    /// An empty part: each provider asked before it, and why none answered rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<Tried>,
}

impl Part {
    /// The provider a read after this one is pinned to: none where composed,
    /// so it crosses the seams.
    #[must_use]
    pub fn pin(&self) -> Option<ProviderId> {
        self.provider.filter(|_| self.segments.is_empty())
    }
}

/// One provider's stretch of a stitched part (composed bars, a tick span over
/// days), `[from_utc, to_utc)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Segment {
    /// Who answered this stretch.
    #[serde(with = "provider_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
    pub provider: ProviderId,
    /// The stretch's start, Unix seconds, inclusive.
    pub from_utc: i64,
    /// The stretch's end, Unix seconds, exclusive.
    pub to_utc: i64,
}

/// `Store` what the store answered (a held span or a stored now answer);
/// `Vendor` a round trip this read made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Store,
    Vendor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Missing {
    pub product: DataProduct,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub symbol: Subject,
    /// The stream subscription's, where it has one.
    #[serde(with = "timeframe_word::option")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "timeframe_word::option::schema")
    )]
    pub timeframe: Option<Timeframe>,
    pub error: ReadError,
}

/// Serialized untagged: the client knows the product it asked. Read back, an
/// object is `Series` and an array `Native`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum Rows {
    /// The typed products' rows, Arrow inside the hub, never JSON: bars on
    /// [`bars_schema`] ([`BarsMeta`] in its metadata), chains and an option's
    /// quote on [`chains_schema`] ([`ChainMeta`]'s), quotes now and a
    /// `quotes` span on [`quotes_schema`], a `trades` span on
    /// [`trades_schema`], and the reference and tick products on theirs
    /// ([`crate::reference`]). An empty part is a zero-row batch.
    #[serde(skip)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Batch(RecordBatch),
    /// A registered table's rows ([`DataProduct::Series`]), UTC seconds:
    /// `values` one column each, in `columns`' order.
    Series {
        columns: Vec<String>,
        t: Vec<i64>,
        knowable_utc: Vec<i64>,
        values: Vec<Vec<f64>>,
    },
    /// Every other product: the vendor's rows, each stamped `ts_utc`.
    Native(Vec<Value>),
    /// `quotes` with `legs`: the leg set's net, typed inside the hub; the
    /// wire answers it on [`legs_schema`].
    #[serde(skip)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Legs(crate::spread::Net),
}

impl Rows {
    /// The batch a typed product's part holds; `None` for any other rows.
    #[must_use]
    pub fn batch(&self) -> Option<&RecordBatch> {
        match self {
            Self::Batch(batch) => Some(batch),
            _ => None,
        }
    }
}

/// A quote: the top of book. `ts_event` is the vendor's instant in
/// ns at its own precision, never Taji's; `ts_init` when Taji took it; both ride
/// as decimal strings of nanoseconds, past a JSON number's 2^53.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QuoteTick {
    pub symbol: String,
    #[serde(with = "class_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "class_word::schema"))]
    pub class: InstrumentClass,
    #[serde(with = "provider_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
    pub provider: ProviderId,
    pub bid_price: Option<Decimal>,
    pub ask_price: Option<Decimal>,
    pub bid_size: Option<Decimal>,
    pub ask_size: Option<Decimal>,
    #[serde(default, with = "ns_string::option")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub ts_event: Option<i64>,
    #[serde(with = "ns_string")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub ts_init: i64,
    /// Whether the vendor says the tick is delayed; null where it does not say.
    pub delayed: Option<bool>,
    /// Whether the vendor says the symbol is halted; null where it does not say.
    #[serde(default)]
    pub halted: Option<bool>,
    /// The session the vendor says the quote is of (`pre`, `regular`, `post`,
    /// `24h`); null where it does not say. Never off the clock.
    #[serde(default)]
    pub session: Option<String>,
    /// The day's volume so far, in shares or units, as the vendor states it;
    /// null where it does not say. The vendor's own tally, not Taji's minute sum
    /// (`quotes::session_volume`).
    #[serde(default)]
    pub volume: Option<Decimal>,
    /// The day's figures the vendor states beside it; null where it states none.
    #[serde(default)]
    pub day: Option<StatedDay>,
}

/// The regular session's day as the vendor states it, never Taji's: its
/// previous close and its last regular price's move off that close. A figure
/// an extended-hours trade moves is none of these.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StatedDay {
    pub prev_close: Option<Decimal>,
    pub change: Option<Decimal>,
    /// `change` in percent of `prev_close`.
    pub change_pct: Option<Decimal>,
}

impl QuoteTick {
    /// `quote` with the day its vendor states, `[prev_close, change,
    /// change_pct]`: a quote of no book where it is `None` (an index has none),
    /// stamped `ts_init`; `quote` as it was where none of the three is stated.
    #[must_use]
    pub fn with_day(
        quote: Option<Self>,
        (symbol, class, provider): (&str, InstrumentClass, ProviderId),
        [prev_close, change, change_pct]: [Option<Decimal>; 3],
        ts_init: i64,
        delayed: Option<bool>,
    ) -> Option<Self> {
        let day = StatedDay {
            prev_close,
            change,
            change_pct,
        };
        if day == StatedDay::default() {
            return quote;
        }
        let quote = quote.unwrap_or_else(|| Self {
            symbol: symbol.to_string(),
            class,
            provider,
            bid_price: None,
            ask_price: None,
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init,
            delayed,
            halted: None,
            session: None,
            volume: None,
            day: None,
        });
        Some(Self {
            day: Some(day),
            ..quote
        })
    }
}

/// A trade print, plus `exchange` (an ISO 10383 MIC, only where the
/// vendor states one) and `conditions` (the vendor's codes as text).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TradeTick {
    pub symbol: String,
    #[serde(with = "class_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "class_word::schema"))]
    pub class: InstrumentClass,
    #[serde(with = "provider_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
    pub provider: ProviderId,
    pub price: Decimal,
    pub size: Option<Decimal>,
    pub exchange: Option<String>,
    pub conditions: Vec<String>,
    #[serde(default, with = "ns_string::option")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub ts_event: Option<i64>,
    #[serde(with = "ns_string")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub ts_init: i64,
    /// As [`QuoteTick::delayed`].
    pub delayed: Option<bool>,
    /// Whether the provider's reading of `conditions` lets this print set the
    /// last sale (an odd lot or an out-of-sequence print does not); null where
    /// the provider does not say.
    pub last_eligible: Option<bool>,
    /// The side that initiated the print, only where the venue states it.
    #[serde(default)]
    pub aggressor: Option<Aggressor>,
    /// Whether the print was reported to a FINRA facility (TRF, ADF, ORF), not
    /// an exchange; null where the source does not say.
    #[serde(default)]
    pub off_exchange: Option<bool>,
    /// The bid standing at the print as the provider states it; null where it states none.
    #[serde(default)]
    pub bid: Option<Decimal>,
    /// The ask standing at the print, as `bid`.
    #[serde(default)]
    pub ask: Option<Decimal>,
    /// The kernel's side of the print ([`crate::side`]). Never a provider's: the hub sets it on every print it serves.
    #[serde(skip)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    pub side: Option<crate::side::TradeSide>,
}

/// One option print as its provider states it, and the consolidated quote
/// standing at it. The kernel classes the side and computes the premium.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionPrint {
    /// The underlying asked, `Subject::key` (as `trades`).
    pub symbol: String,
    /// The OCC-21 contract, any spelling `Instrument::of_symbol` reads (no `O:`).
    pub contract: String,
    pub price: Decimal,
    pub size: Option<Decimal>,
    pub bid: Option<Decimal>,
    pub ask: Option<Decimal>,
    /// As the vendor states it for the contract; never assumed.
    pub multiplier: Option<Decimal>,
    pub exchange: Option<String>,
    /// The source's codes as given; `None` where it states none.
    pub conditions: Option<Vec<String>>,
    #[serde(with = "ns_string")]
    pub ts_event: i64,
    #[serde(with = "ns_string")]
    pub ts_init: i64,
    pub delayed: Option<bool>,
}

/// A product's row whose optional columns a provider may fill: the vocabulary
/// a source's `Facts.fills` names, held to its decoders.
pub trait Filled {
    /// What this row states of [`fills_of`] its product.
    fn filled(&self) -> Vec<&'static str>;
}

/// The names of `set` whose value is there.
fn named(set: &[(&'static str, bool)]) -> Vec<&'static str> {
    set.iter()
        .filter(|(_, on)| *on)
        .map(|(name, _)| *name)
        .collect()
}

/// The optional columns a provider fills of a `bars` row.
pub const BAR_FILLS: &[&str] = &["vwap", "trade_count", "up_volume", "down_volume"];

impl Filled for OHLCV {
    fn filled(&self) -> Vec<&'static str> {
        named(&[
            ("vwap", self.vwap.is_some()),
            ("trade_count", self.trade_count.is_some()),
            ("up_volume", self.up_volume.is_some()),
            ("down_volume", self.down_volume.is_some()),
        ])
    }
}

/// The optional columns a provider fills of a `trades` print; `ts_event` is a
/// stamp and `side` the kernel's, so neither is one.
pub const TRADE_FILLS: &[&str] = &[
    "size",
    "exchange",
    "conditions",
    "delayed",
    "last_eligible",
    "aggressor",
    "off_exchange",
    "bid",
    "ask",
];

impl Filled for TradeTick {
    fn filled(&self) -> Vec<&'static str> {
        named(&[
            ("size", self.size.is_some()),
            ("exchange", self.exchange.is_some()),
            ("conditions", !self.conditions.is_empty()),
            ("delayed", self.delayed.is_some()),
            ("last_eligible", self.last_eligible.is_some()),
            ("aggressor", self.aggressor.is_some()),
            ("off_exchange", self.off_exchange.is_some()),
            ("bid", self.bid.is_some()),
            ("ask", self.ask.is_some()),
        ])
    }
}

/// The optional columns a provider fills of a `quotes` row ([`quotes_schema`]):
/// the book's, its last print's, then its day's.
pub const QUOTE_FILLS: &[&str] = &[
    "bid",
    "ask",
    "bid_size",
    "ask_size",
    "delayed",
    "halted",
    "session",
    "last",
    "last_exchange",
    "last_conditions",
    "volume",
    "prev_close",
    "change",
    "change_pct",
];

impl Filled for QuoteTick {
    fn filled(&self) -> Vec<&'static str> {
        let day = self.day.unwrap_or_default();
        named(&[
            ("bid", self.bid_price.is_some()),
            ("ask", self.ask_price.is_some()),
            ("bid_size", self.bid_size.is_some()),
            ("ask_size", self.ask_size.is_some()),
            ("delayed", self.delayed.is_some()),
            ("halted", self.halted.is_some()),
            ("session", self.session.is_some()),
            ("volume", self.volume.is_some()),
            ("prev_close", day.prev_close.is_some()),
            ("change", day.change.is_some()),
            ("change_pct", day.change_pct.is_some()),
        ])
    }
}

/// A quote now: its book's columns, then its last print's.
impl Filled for (Option<QuoteTick>, Option<TradeTick>) {
    fn filled(&self) -> Vec<&'static str> {
        let mut filled = self.0.as_ref().map_or_else(Vec::new, Filled::filled);
        if let Some(print) = &self.1 {
            filled.extend(named(&[
                ("last", true),
                ("last_exchange", print.exchange.is_some()),
                ("last_conditions", !print.conditions.is_empty()),
                ("delayed", print.delayed.is_some()),
            ]));
        }
        filled
    }
}

/// The optional columns a provider fills of an `option_flow` print.
pub const OPTION_FLOW_FILLS: &[&str] = &[
    "size",
    "bid",
    "ask",
    "multiplier",
    "exchange",
    "conditions",
    "delayed",
];

impl Filled for OptionPrint {
    fn filled(&self) -> Vec<&'static str> {
        named(&[
            ("size", self.size.is_some()),
            ("bid", self.bid.is_some()),
            ("ask", self.ask.is_some()),
            ("multiplier", self.multiplier.is_some()),
            ("exchange", self.exchange.is_some()),
            ("conditions", self.conditions.is_some()),
            ("delayed", self.delayed.is_some()),
        ])
    }
}

/// The optional columns of `product`'s rows a provider may declare it fills,
/// `statistics`' the `Stat` words; none of a registered table's.
#[must_use]
pub fn fills_of(product: DataProduct) -> &'static [&'static str] {
    use crate::reference as r;
    match product {
        DataProduct::Bars => BAR_FILLS,
        DataProduct::Trades => TRADE_FILLS,
        DataProduct::Quotes => QUOTE_FILLS,
        DataProduct::Chains => crate::chain::CHAIN_FILLS,
        DataProduct::OptionFlow => OPTION_FLOW_FILLS,
        DataProduct::Depth => r::depth::FILLS,
        DataProduct::CorporateActions => r::corporate_actions::FILLS,
        DataProduct::News => r::news::FILLS,
        DataProduct::Screener => r::screener::FILLS,
        DataProduct::Fundamentals => r::fundamentals::FILLS,
        DataProduct::Earnings => r::earnings::FILLS,
        DataProduct::Filings => r::filings::FILLS,
        DataProduct::FilingSections => r::filing_sections::FILLS,
        DataProduct::InsiderTrades => r::insider_trades::FILLS,
        DataProduct::Holdings => r::holdings::FILLS,
        DataProduct::OwnershipStakes => r::ownership_stakes::FILLS,
        DataProduct::ExecutiveComp => r::executive_comp::FILLS,
        DataProduct::PoliticalTrades => r::political_trades::FILLS,
        DataProduct::Estimates => r::estimates::FILLS,
        DataProduct::Ratings => r::ratings::FILLS,
        DataProduct::Transcripts => r::transcripts::FILLS,
        DataProduct::Search => r::search::FILLS,
        DataProduct::Statistics => r::Stat::WORDS,
        DataProduct::Imbalance => r::imbalance::FILLS,
        DataProduct::Status => r::status::FILLS,
        DataProduct::Instrument => r::instrument::FILLS,
        DataProduct::Details => r::details::FILLS,
        DataProduct::Economic => r::economic::FILLS,
        DataProduct::Ipos => r::ipos::FILLS,
        DataProduct::IndexDaily => r::index_daily::FILLS,
        DataProduct::Constituents => r::constituents::FILLS,
        DataProduct::Series | DataProduct::Registered(_) => &[],
    }
}

/// The side of a trade that initiated it, as a venue states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Aggressor {
    Buy,
    Sell,
}

impl Aggressor {
    /// The wire word.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }
}

/// What a row or a read whose credential is sealed in an unopened vault says.
pub const VAULT_LOCKED: &str = "vault locked: unlock in Taji's window";

/// One body: `{"error": <code>, "reason": <words>, …fields}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ReadError {
    BadAsk {
        reason: String,
    },
    /// No credential, or it did not read.
    NotLinked {
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        reason: String,
    },
    /// A credential sealed in the vault this session has not opened.
    VaultLocked {
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        reason: String,
    },
    /// The vendor lists no such symbol.
    NotListed {
        symbol: String,
        reason: String,
        /// Each provider the read asked or passed over, and why it did not
        /// answer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<Tried>,
    },
    /// `reason` is today's `"<p>: <why>; …"`.
    NotServed {
        product: DataProduct,
        /// `None` for a product of no instrument class.
        #[serde(with = "class_word::option")]
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "class_word::option::schema")
        )]
        class: Option<InstrumentClass>,
        skipped: Vec<Skipped>,
        reason: String,
        /// Each provider the read asked or passed over, and why it did not
        /// answer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<Tried>,
    },
    FetchFirst {
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        /// The gaps' hull.
        from: i64,
        to: i64,
        /// Every span the store lacks; empty where the path has none.
        #[cfg_attr(feature = "schema", schemars(with = "Vec<serde_json::Value>"))]
        gaps: Vec<Gap>,
        /// What buying them costs, `None` where no provider prices it.
        #[serde(default, with = "usd_string::option")]
        #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
        quote_usd: Option<Decimal>,
        reason: String,
    },
    /// A buy a data budget refuses: the device's, or on a plugin's buy the
    /// plugin's own, which `reason` names; `reason` says how the user raises it.
    Budget {
        /// The provider the buy is from, `null` where none is named.
        #[serde(default, with = "provider_word::option")]
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "provider_word::option::schema")
        )]
        provider: Option<ProviderId>,
        /// What the pull log and the buys held before this one have spent
        /// against that budget: a plugin's, its own pulls and buys.
        #[serde(with = "usd_string")]
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        spent_usd: Decimal,
        /// The data budget that refused it.
        #[serde(with = "usd_string")]
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        budget_usd: Decimal,
        /// What the buy would cost.
        #[serde(with = "usd_string")]
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        quote_usd: Decimal,
        reason: String,
    },
    /// A `cursor` the kernel no longer holds.
    CursorExpired {
        reason: String,
    },
    NoReplay {
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        reason: String,
    },
    RateLimited {
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        rest_after: Option<i64>,
        reason: String,
        /// Each provider the read asked or passed over, and why it did not
        /// answer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<Tried>,
    },
    Vendor {
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        reason: String,
        /// Each provider the read asked or passed over, and why it did not
        /// answer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<Tried>,
    },
    /// A seat's read unanswered within its `timeout_s`.
    Timeout {
        after_s: u32,
        reason: String,
    },
    /// A styled bars read past its row cap, or over a span past `limit`.
    TooManyRows {
        reason: String,
    },
    /// A [`Get`] whose `to` is past its `at`.
    Lookahead {
        at: i64,
        to: i64,
        reason: String,
    },
    /// Rows with no column saying when they became known, so a read at an
    /// instant cannot cut them: the kernel's defect, never a pass.
    Unknowable {
        reason: String,
    },
    /// A joined read's candidate still reading behind it: only ever on an
    /// error part, its figures absent until a `changed` frame.
    Pending {
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        reason: String,
    },
    /// Two providers' bars disagree where a composed series joins them at
    /// `at`, after the older side was fetched again: ask again from `at`.
    Seam {
        /// The higher-ranked side, then the lower.
        #[serde(with = "provider_word::list")]
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "provider_word::list::schema")
        )]
        providers: Vec<ProviderId>,
        at: i64,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Skipped {
    #[serde(with = "provider_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
    pub provider: ProviderId,
    pub reason: String,
    /// Passed over as serving no continuous future: in-process only, the wire
    /// reading it as any `not_served`.
    #[serde(skip)]
    pub continuous: bool,
}

/// A provider a read asked or passed over, and why it did not answer:
/// passed over, failed, or `empty` (it answered no rows).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Tried {
    /// The provider.
    #[serde(with = "provider_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
    pub provider: ProviderId,
    /// Why it answered no rows.
    pub why: String,
}

impl ReadError {
    /// The providers tried before this refusal, on the refusals that carry them.
    pub fn tried_mut(&mut self) -> Option<&mut Vec<Tried>> {
        match self {
            Self::NotListed { tried, .. }
            | Self::NotServed { tried, .. }
            | Self::RateLimited { tried, .. }
            | Self::Vendor { tried, .. } => Some(tried),
            _ => None,
        }
    }

    /// Whether a provider passed the read over as serving no continuous
    /// future ([`Skipped::continuous`]).
    #[must_use]
    pub fn no_continuous(&self) -> bool {
        matches!(self, Self::NotServed { skipped, .. } if skipped.iter().any(|s| s.continuous))
    }

    /// The serde tag: the `error` word of its JSON.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::BadAsk { .. } => "bad_ask",
            Self::NotLinked { .. } => "not_linked",
            Self::VaultLocked { .. } => "vault_locked",
            Self::NotListed { .. } => "not_listed",
            Self::NotServed { .. } => "not_served",
            Self::FetchFirst { .. } => "fetch_first",
            Self::Budget { .. } => "budget",
            Self::CursorExpired { .. } => "cursor_expired",
            Self::NoReplay { .. } => "no_replay",
            Self::RateLimited { .. } => "rate_limited",
            Self::Vendor { .. } => "vendor",
            Self::Timeout { .. } => "timeout",
            Self::TooManyRows { .. } => "too_many_rows",
            Self::Lookahead { .. } => "lookahead",
            Self::Unknowable { .. } => "unknowable",
            Self::Pending { .. } => "pending",
            Self::Seam { .. } => "seam",
        }
    }

    /// The HTTP status the wire answers this refusal with.
    #[must_use]
    pub const fn status(&self) -> u16 {
        match self {
            Self::Pending { .. } => 202,
            Self::BadAsk { .. } | Self::Lookahead { .. } => 400,
            Self::Budget { .. } => 402,
            Self::NotListed { .. } => 404,
            Self::CursorExpired { .. } => 410,
            Self::FetchFirst { .. } | Self::VaultLocked { .. } | Self::Seam { .. } => 409,
            Self::NotLinked { .. } | Self::NoReplay { .. } | Self::TooManyRows { .. } => 422,
            Self::RateLimited { .. } => 429,
            Self::Unknowable { .. } => 500,
            Self::NotServed { .. } => 501,
            Self::Vendor { .. } => 502,
            Self::Timeout { .. } => 504,
        }
    }
}

/// The `to` a read left open ends at: through `now`'s own second, so a
/// `[from, to)` span reads a row stamped within it as a read at now does.
#[must_use]
pub const fn open_end(now: i64) -> i64 {
    now + 1
}

/// One read of a product over `[from, to)`, cut at `at` (`None` is now): the
/// one ask `Hub::get` and `Hub::fetch` read. A bars read with no `from` is a
/// tail: each symbol's last `limit` rows ending at `to`; any other product's
/// is a read at now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Get {
    pub product: DataProduct,
    #[serde(with = "provider_word::option")]
    pub provider: Option<ProviderId>,
    /// A read naming no symbol's class (a search, a market feed); a read of
    /// `symbols` names none, each item its own.
    #[serde(with = "class_word::option")]
    pub class: Option<InstrumentClass>,
    /// Bars' symbols, a chain's underlyings, or a series' tables.
    pub symbols: Vec<Subject>,
    #[serde(with = "timeframe_word::option")]
    pub timeframe: Option<Timeframe>,
    /// `None` is the serving provider's basis, as `get/bars` reads it.
    #[serde(with = "adjustment_wire::option")]
    pub adjustment: Option<Adjustment>,
    /// `None` is each item's [`EquitySession::default_for`]; read it through
    /// [`Self::session_for`].
    #[serde(
        default,
        with = "session_wire::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub session: Option<EquitySession>,
    /// The product's other words (a chain's `expiry`, `dte`, `legs`, …),
    /// validated against `DataProduct::takes`.
    pub words: BTreeMap<String, String>,
    /// Rows per symbol (a chain's whole snapshots); `None` is unbounded.
    pub limit: Option<usize>,
    pub from: Option<i64>,
    pub to: i64,
    pub at: Option<i64>,
}

impl Get {
    /// A read of `product` over `symbols` ending at `to`, every other field
    /// empty: no provider, class, timeframe, basis, session, limit, `from`,
    /// `at` or words.
    #[must_use]
    pub fn new(product: DataProduct, symbols: Vec<Subject>, to: i64) -> Self {
        Self {
            product,
            provider: None,
            class: None,
            symbols,
            timeframe: None,
            adjustment: None,
            session: None,
            words: BTreeMap::new(),
            limit: None,
            from: None,
            to,
            at: None,
        }
    }

    /// The session `class`'s items read under: the asked one, else its
    /// [`EquitySession::default_for`] at this read's timeframe (daily when none).
    #[must_use]
    pub fn session_for(&self, class: InstrumentClass) -> EquitySession {
        self.session.unwrap_or_else(|| {
            EquitySession::default_for(class, self.timeframe.unwrap_or(Timeframe::Daily))
        })
    }
}

/// One item of a read's `symbols`, parsed once at the edge from `kind:text`
/// (split on the first `:`). The kind is the asker's word, never read off the
/// spelling; a spread's legs ride in one item, `spread:buy:1:<occ>,sell:1:<occ>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    /// The seven [`InstrumentClass`] kinds; an index holds its `$`.
    Instrument(Instrument),
    /// A continuous future as spelled (`@ES`, `ES1!`, `ES.c.0`), case kept.
    Continuous { spelling: String },
    /// A parent symbol, `<root>.FUT` (`ES.FUT`).
    Parent { root: String },
    /// 1 to 4 option legs: one prices a payoff; bars and quotes take 2 to 4.
    Spread(Vec<Leg>),
    /// A product with no instrument class (`GDP`), or a registered table
    /// (`vix@2`), case kept.
    Series { id: String },
}

impl Serialize for Subject {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Subject {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

fn kinds() -> String {
    let mut kinds: Vec<&str> = InstrumentClass::ALL.map(InstrumentClass::wire).to_vec();
    kinds.extend(["continuous", "parent", "spread", "series"]);
    kinds.join(" ")
}

fn is_leg(item: &str) -> bool {
    let item = item.to_ascii_lowercase();
    item.starts_with("buy:") || item.starts_with("sell:")
}

fn is_root(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

fn is_fiat(code: &str) -> bool {
    FIAT.contains(&code)
}

/// `BASE/QUOTE`, each side ASCII letters and digits.
fn pair_of(text: &str) -> Option<(&str, &str)> {
    text.split_once('/').filter(|(base, quote)| {
        [base, quote]
            .iter()
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    })
}

impl std::str::FromStr for Subject {
    type Err = String;

    fn from_str(item: &str) -> Result<Self, String> {
        let item = item.trim();
        if item.is_empty() {
            return Err("an empty item".into());
        }
        let Some((kind, text)) = item.split_once(':') else {
            return Err(format!(
                "{item}: name its kind, as equity:{item} (kinds: {})",
                kinds()
            ));
        };
        let (kind, text) = (kind.trim().to_ascii_lowercase(), text.trim());
        let bad = |why: &str| format!("{item}: {why}");
        if text.is_empty() {
            return Err(bad("nothing after the kind"));
        }
        let upper = text.to_ascii_uppercase();
        let instrument = match kind.as_str() {
            "equity" if is_root(&upper) => Instrument::Equity { symbol: upper },
            "equity" if upper.starts_with('$') => return Err(bad("an index is index:SPX")),
            "equity" => return Err(bad("letters, digits, '.' and '-' only")),
            "index" => {
                let root = upper.strip_prefix('$').unwrap_or(&upper);
                let root = root.strip_suffix(".X").unwrap_or(root);
                if !is_root(root) {
                    return Err(bad("letters, digits, '.' and '-' only"));
                }
                Instrument::Index {
                    symbol: format!("${root}"),
                }
            }
            "future" if is_continuous(text) => {
                return Err(bad(&format!("a continuous future is continuous:{text}")));
            }
            "future" => {
                let digits = upper.bytes().rev().take_while(u8::is_ascii_digit).count();
                if digits == 1 && is_dated_future(&upper) {
                    let (head, year) = upper.split_at(upper.len() - 1);
                    return Err(bad(&format!(
                        "name the year in two digits, as future:{head}2{year}"
                    )));
                }
                // Two year digits name the year: no clock is read.
                let (root, year, month) = dated_future_parts_at(&upper, 0)
                    .filter(|_| digits == 2)
                    .ok_or_else(|| bad("not a dated contract such as ESZ26"))?;
                Instrument::Future {
                    root: root.into(),
                    year,
                    month,
                }
            }
            "option" => {
                let (root, expiry, strike, right) =
                    option_parts(&upper).ok_or_else(|| bad("not an OCC or dated-root option"))?;
                Instrument::Option {
                    root,
                    expiry,
                    strike,
                    right,
                }
            }
            "future_option" if is_future_option(&upper) => {
                Instrument::FutureOption { contract: upper }
            }
            "future_option" => return Err(bad("not a future option such as NQZ26 C30750")),
            "crypto" if pair_of(&upper).is_some_and(|(b, q)| is_fiat(b) && is_fiat(q)) => {
                return Err(bad("two currencies are forex:"));
            }
            "crypto" if pair_of(&upper).is_some() => Instrument::Crypto { pair: upper },
            "crypto" => return Err(bad("not a BASE/QUOTE pair")),
            "forex" if pair_of(&upper).is_some_and(|(b, q)| is_fiat(b) && is_fiat(q)) => {
                Instrument::Forex { pair: upper }
            }
            "forex" => return Err(bad("not a pair of two ISO 4217 codes")),
            "continuous" if is_continuous(text) => {
                // Upper case as every kind, but the roll rule keeps its
                // lower `.c.` (`es.c.0` is `ES.c.0`): one spelling per roll.
                let spelling = match upper.rsplit_once(".C.") {
                    Some((root, n)) => format!("{root}.c.{n}"),
                    None => upper,
                };
                return Ok(Self::Continuous { spelling });
            }
            "continuous" => return Err(bad("not @ES, ES1! or ES.c.0")),
            "parent" => {
                return match upper.strip_suffix(".FUT").filter(|root| is_root(root)) {
                    Some(root) => Ok(Self::Parent { root: root.into() }),
                    None => Err(bad("a parent is <ROOT>.FUT, as parent:ES.FUT")),
                };
            }
            "series" => {
                return if text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'@'))
                {
                    Ok(Self::Series { id: text.into() })
                } else {
                    Err(bad("letters, digits, '_', '.', '-' and '@' only"))
                };
            }
            "spread" => {
                let legs = parse_legs(&upper).map_err(|why| bad(&why))?;
                return if (1..=4).contains(&legs.len()) {
                    Ok(Self::Spread(legs))
                } else {
                    Err(bad("a spread is 1 to 4 legs"))
                };
            }
            "buy" | "sell" => {
                return Err(bad(
                    "a leg follows a spread: spread:buy:1:<occ>,sell:1:<occ>",
                ));
            }
            _ => return Err(bad(&format!("no kind {kind}; kinds: {}", kinds()))),
        };
        Ok(Self::Instrument(instrument))
    }
}

/// An [`Instrument`] as its item, `kind:text`: a spread leg's spelling, read
/// back by [`Subject`]'s parse.
pub mod item {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::{Instrument, Subject};

    /// # Errors
    /// The serializer's.
    pub fn serialize<S: Serializer>(instrument: &Instrument, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&Subject::Instrument(instrument.clone()))
    }

    /// # Errors
    /// Text that is not one instrument's item, in the parse's words.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Instrument, D::Error> {
        match String::deserialize(d)?.parse::<Subject>() {
            Ok(Subject::Instrument(instrument)) => Ok(instrument),
            Ok(other) => Err(serde::de::Error::custom(format!(
                "{other}: an instrument's item, as option:SPY261016P00500000"
            ))),
            Err(why) => Err(serde::de::Error::custom(why)),
        }
    }
}

impl std::fmt::Display for Subject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.kind(), self.key())
    }
}

impl Subject {
    /// The word before the item's `:`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Instrument(i) => i.class().wire(),
            Self::Continuous { .. } => "continuous",
            Self::Parent { .. } => "parent",
            Self::Spread(_) => "spread",
            Self::Series { .. } => "series",
        }
    }

    /// What a source routes by; `None` for a series.
    #[must_use]
    pub fn class(&self) -> Option<InstrumentClass> {
        match self {
            Self::Instrument(i) => Some(i.class()),
            Self::Continuous { .. } | Self::Parent { .. } => Some(InstrumentClass::Future),
            Self::Spread(_) => Some(InstrumentClass::Option),
            Self::Series { .. } => None,
        }
    }

    /// An option's underlying as an item: an index option root's index
    /// (`SPXW` is `index:$SPX`), any other root's equity; `None` for any
    /// other item.
    #[must_use]
    pub fn underlying(&self) -> Option<Self> {
        let Self::Instrument(Instrument::Option { root, .. }) = self else {
            return None;
        };
        let symbol = crate::chain::underlying_of(root).to_string();
        Some(Self::Instrument(
            if crate::facts::is_index_option_root(root) {
                Instrument::Index {
                    symbol: format!("${symbol}"),
                }
            } else {
                Instrument::Equity { symbol }
            },
        ))
    }

    /// The store's and the vendors' text for the item, without its kind.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Instrument(i) => i.id(),
            Self::Continuous { spelling } => spelling.clone(),
            Self::Parent { root } => format!("{root}.FUT"),
            Self::Series { id } => id.clone(),
            Self::Spread(legs) => legs
                .iter()
                .map(|leg| {
                    let side = match leg.side {
                        Side::Buy => "buy",
                        Side::Sell => "sell",
                    };
                    format!("{side}:{}:{}", leg.ratio, leg.instrument.id())
                })
                .collect::<Vec<_>>()
                .join(","),
        }
    }
}

/// The class a chain of `underlying` is read as: an equity's or an index's
/// options, a dated future's future options; `None` for any other item.
#[must_use]
pub fn chain_class(underlying: &Subject) -> Option<InstrumentClass> {
    match underlying {
        Subject::Instrument(
            i @ (Instrument::Equity { .. } | Instrument::Index { .. } | Instrument::Future { .. }),
        ) => Some(class_read(DataProduct::Chains, i.class())),
        _ => None,
    }
}

/// The class `product` is read at on an item of `class`: a chain's or an
/// option flow's an equity's or index's `option`, a future's `future_option`;
/// any other product, `class` itself.
#[must_use]
pub fn class_read(product: DataProduct, class: InstrumentClass) -> InstrumentClass {
    match (product, class) {
        (
            DataProduct::Chains | DataProduct::OptionFlow,
            InstrumentClass::Equity | InstrumentClass::Index,
        ) => InstrumentClass::Option,
        (DataProduct::Chains | DataProduct::OptionFlow, InstrumentClass::Future) => {
            InstrumentClass::FutureOption
        }
        _ => class,
    }
}

/// The class `product` reads `item` as: a chain's or an option flow's its
/// options' ([`chain_class`]), else the item's own.
#[must_use]
pub fn read_class(product: DataProduct, item: &Subject) -> Option<InstrumentClass> {
    match product {
        DataProduct::Chains | DataProduct::OptionFlow => chain_class(item),
        _ => item.class(),
    }
}

/// Whether `product` reads `item`, the one check every edge makes (HTTP, the
/// socket, the SDK): a chain an optionable underlying ([`chain_class`]); a
/// `series:` table only a product of no instrument class, which reads
/// nothing else; a `spread:` bars and quotes; a `continuous:` the market
/// products a continuous symbology serves and an instrument read, which says
/// the contract it trades as; a `parent:` an instrument read, a
/// search, and the venue's statistics and imbalance.
///
/// # Errors
/// Why not, naming the item.
pub fn takes(product: DataProduct, item: &Subject) -> Result<(), String> {
    use DataProduct::{
        Bars, Chains, Depth, Imbalance, Instrument, OptionFlow, Quotes, Search, Statistics, Trades,
    };
    let classed = !matches!(
        product,
        DataProduct::Series | DataProduct::Economic | DataProduct::Ipos
    );
    let word = product.wire();
    match item {
        _ if product == Chains => chain_class(item).map(drop).ok_or_else(|| {
            "a chain's underlying is an equity:, an index: or a dated future:".to_string()
        }),
        _ if product == OptionFlow => matches!(chain_class(item), Some(InstrumentClass::Option))
            .then_some(())
            .ok_or_else(|| "an option flow's underlying is an equity: or an index:".to_string()),
        Subject::Series { .. } if classed => Err("a registered table is read as get/series".into()),
        Subject::Series { .. } => Ok(()),
        _ if !classed => Err(format!("{word} takes series: tables")),
        Subject::Instrument(_) => Ok(()),
        Subject::Spread(legs) if matches!(product, Bars | Quotes) => match legs.as_slice() {
            [one] => Err(format!(
                "{word} take a one-leg spread as option:{}",
                one.instrument.id()
            )),
            _ => Ok(()),
        },
        Subject::Continuous { .. }
            if matches!(
                product,
                Bars | Trades | Quotes | Depth | Statistics | Imbalance | Instrument
            ) =>
        {
            Ok(())
        }
        Subject::Parent { .. } if matches!(product, Instrument | Search | Statistics | Imbalance) => {
            Ok(())
        }
        Subject::Parent { .. } => Err(format!(
            "{word} take a dated future or continuous:; a parent mixes every contract into one series"
        )),
        _ => Err(format!("{word} take no {}:", item.kind())),
    }
    .map_err(|why| format!("{item}: {why}"))
}

/// `symbols` split on `,` into [`Subject`]: a `buy:` or `sell:` item continues
/// the spread before it, and an item named twice is read once.
///
/// # Errors
/// The first item off the grammar, in words.
pub fn parse_symbols(raw: &str) -> Result<Vec<Subject>, String> {
    let mut items: Vec<String> = Vec::new();
    for item in raw.split(',').map(str::trim) {
        if !is_leg(item) {
            items.push(item.to_string());
            continue;
        }
        match items.last_mut() {
            Some(last) if last.to_ascii_lowercase().starts_with("spread:") => {
                last.push(',');
                last.push_str(item);
            }
            _ => {
                return Err(format!(
                    "{item}: a leg follows a spread: spread:buy:1:<occ>,sell:1:<occ>"
                ));
            }
        }
    }
    let mut subjects: Vec<Subject> = Vec::new();
    for item in items {
        let item: Subject = item.parse()?;
        if !subjects.contains(&item) {
            subjects.push(item);
        }
    }
    Ok(subjects)
}

/// `raw` as exactly one item ([`parse_symbols`]): what a verb or a binding
/// names.
///
/// # Errors
/// An item off the grammar, or none or more than one.
pub fn parse_item(raw: &str) -> Result<Subject, String> {
    match <[Subject; 1]>::try_from(parse_symbols(raw)?) {
        Ok([item]) => Ok(item),
        Err(items) => Err(format!("{raw}: one item, not {}", items.len())),
    }
}

/// A span the store does not hold, which a read needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gap {
    pub product: DataProduct,
    #[serde(with = "provider_word")]
    pub provider: ProviderId,
    pub symbol: Subject,
    #[serde(with = "timeframe_word::option")]
    pub timeframe: Option<Timeframe>,
    pub from: i64,
    pub to: i64,
    /// The basis a `fetch` of the gap buys; `None` where the product has none.
    #[serde(
        default,
        with = "adjustment_wire::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub adjustment: Option<Adjustment>,
    #[serde(with = "session_wire")]
    pub session: EquitySession,
}

/// A read the store cannot answer whole: what it lacks, and what buying it
/// costs (`None` where no provider prices it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Miss {
    pub gaps: Vec<Gap>,
    #[serde(default, with = "usd_string::option")]
    pub quote_usd: Option<Decimal>,
    /// The vendor's refusal, where one refused; `None` for a `store_only` gap.
    #[serde(default)]
    pub reason: Option<String>,
}

/// One held series: its spans and rows (a chain's spans one a day held).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct HeldSpan {
    pub product: DataProduct,
    /// The provider word the series is held from.
    #[serde(with = "provider_word")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
    pub provider: ProviderId,
    /// The item as a read spells it, `equity:AAPL`.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub symbol: Subject,
    /// `null` on a chain.
    #[serde(with = "timeframe_word::option")]
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "timeframe_word::option::schema")
    )]
    pub timeframe: Option<Timeframe>,
    /// The price basis: `raw`, `split`, `split-spinoff` or `split-dividend-spinoff`.
    #[serde(with = "adjustment_wire")]
    #[cfg_attr(feature = "schema", schemars(schema_with = "adjustment_wire::schema"))]
    pub adjustment: Adjustment,
    pub spans: Vec<SessionSpan>,
    /// Rows summed over the spans.
    pub rows: usize,
}

/// One held `[from, to)` and the session whose minutes it holds, `None` on a
/// chain or a span held in no one session. An extended span covers the regular,
/// but on 1h and 4h, where the regular session's bars start at 09:30 and the
/// others' on the clock, a span covers only its own grid.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SessionSpan {
    /// UTC seconds the span starts at, inclusive.
    pub from: i64,
    /// UTC seconds the span ends at, exclusive.
    pub to: i64,
    /// The session whose minutes the span holds: `regular`, `extended`, `24h`, `pre` or `post`; `null` on a chain or a span held in no one session.
    #[serde(with = "session_wire::option")]
    #[cfg_attr(feature = "schema", schemars(with = "Option<String>"))]
    pub session: Option<EquitySession>,
}

/// `Hub::get`'s answer: rows ([`bars_schema`], [`chains_schema`],
/// [`series_schema`]), a zero-row batch where none, or what is missing.
#[derive(Debug, Clone, PartialEq)]
pub enum Got {
    Rows(RecordBatch),
    Miss(Miss),
}

pub fn utc_micros(name: &str) -> Field {
    Field::new(
        name,
        DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
        false,
    )
}

/// `fields`, each stating its unit as a column of `product` ([`counted`]).
fn units(product: &str, fields: Vec<Field>) -> impl Iterator<Item = Field> {
    fields.into_iter().map(move |f| counted(product, f))
}

/// Bars as rows: `knowable` the instant a reader may act on the bar.
#[must_use]
pub fn bars_schema() -> SchemaRef {
    let mut fields = vec![
        Field::new("symbol", DataType::Utf8, false),
        Field::new("provider", DataType::Utf8, true),
        utc_micros("start_dt"),
        utc_micros("knowable"),
    ];
    for name in ["open", "high", "low", "close"] {
        fields.push(Field::new(name, DEC, false));
    }
    fields.push(Field::new("volume", DEC, false));
    for name in ["vwap", "trade_count", "up_volume", "down_volume"] {
        fields.push(Field::new(name, DEC, true));
    }
    Arc::new(Schema::new(units("bars", fields).collect::<Vec<_>>()))
}

/// Chain snapshots as rows, [`chain_fields`] each, then the kernel's
/// [`CHAIN_DERIVED`] figures, which no store holds.
#[must_use]
pub fn chains_schema() -> SchemaRef {
    let mut fields = vec![
        Field::new("underlying", DataType::Utf8, false),
        Field::new("provider", DataType::Utf8, true),
        utc_micros("snapshot_dt"),
    ];
    fields.extend(chain_fields());
    fields.extend(CHAIN_DERIVED.map(|name| Field::new(name, DEC, true)));
    Arc::new(Schema::new(units("chains", fields).collect::<Vec<_>>()))
}

/// A leg set's net (`quotes` with `legs`), a row per leg in leg order: the
/// set's own `provider`, `feed` and net (`net_bid`, `net_ask`, `net_mid`,
/// under zero a credit, and `net_ts`, the oldest leg's quote, null where a leg's has no time) on every row,
/// then the leg as `kind.Spread.legs` takes it (`instrument` its item, `side`
/// `Buy` or `Sell`, `ratio`) and its quoted row: `underlying`, then
/// [`chain_fields`], `spot` the price the rows were modelled at
/// ([`crate::spread::Net`]).
#[must_use]
pub fn legs_schema() -> SchemaRef {
    let set = vec![
        Field::new("provider", DataType::Utf8, false),
        Field::new("feed", DataType::Utf8, true),
        Field::new("net_bid", DEC, false),
        Field::new("net_ask", DEC, false),
        Field::new("net_mid", DEC, false),
        utc_micros("net_ts").with_nullable(true),
        Field::new("instrument", DataType::Utf8, false),
        Field::new("side", DataType::Utf8, false),
        Field::new("ratio", DataType::UInt32, false),
        Field::new("underlying", DataType::Utf8, false),
    ];
    let fields = units("legs", set).chain(units("chains", chain_fields()));
    Arc::new(Schema::new(fields.collect::<Vec<_>>()))
}

/// Quotes as rows, one a symbol: `ts` the book's instant (else the trade's
/// where it has no bid or ask), `ts_init` (Int64 ns) when the kernel received
/// its ticks (a span's tick, its vendor receive instant), `provider` who served it, `delayed` whether it
/// runs late and `delay_s` how many seconds ([`with_delay`]), `halted` and `session` ([`QuoteTick`]'s), each null where the
/// answer does not say, `last_ts` its last trade's
/// own instant (null where the vendor dates none), `last_exchange` and
/// `last_conditions` (empty where none stated) that trade's; each figure null
/// where it states none.
/// Then its day figures ([`QUOTE_DAY`]): `prev_close`, `change` and
/// `change_pct` the vendor's where it states them ([`StatedDay`]) of the session
/// (`quotes::standing`), every other the kernel's; `market_session`,
/// `next_session` and `next_at`, off the calendar; and `computed`, the names of
/// the day figures the kernel worked out in that row (empty where all is stated).
#[must_use]
pub fn quotes_schema() -> SchemaRef {
    let mut fields = vec![
        Field::new("symbol", DataType::Utf8, false),
        utc_micros("ts"),
        Field::new("ts_init", DataType::Int64, false),
        Field::new("provider", DataType::Utf8, true),
        Field::new("delayed", DataType::Boolean, true),
        Field::new("delay_s", DataType::Int32, true),
        Field::new("halted", DataType::Boolean, true),
        Field::new("session", DataType::Utf8, true),
    ];
    for name in ["bid", "ask", "last"] {
        fields.push(Field::new(name, DEC, true));
    }
    for name in ["bid_size", "ask_size"] {
        fields.push(Field::new(name, DEC, true));
    }
    fields.push(utc_micros("book_ts").with_nullable(true));
    fields.push(utc_micros("last_ts").with_nullable(true));
    fields.push(Field::new("last_exchange", DataType::Utf8, true));
    fields.push(Field::new(
        "last_conditions",
        DataType::List(Arc::new(Field::new_list_field(DataType::Utf8, true))),
        false,
    ));
    fields.push(Field::new("volume", DEC, true));
    fields.extend(QUOTE_DAY.map(|name| Field::new(name, DEC, true)));
    for name in ["market_session", "next_session"] {
        fields.push(Field::new(name, DataType::Utf8, true));
    }
    fields.push(utc_micros("next_at").with_nullable(true));
    fields.push(Field::new(
        "computed",
        DataType::List(Arc::new(Field::new_list_field(DataType::Utf8, true))),
        false,
    ));
    Arc::new(Schema::new(units("quotes", fields).collect::<Vec<_>>()))
}

/// A `trades` span's rows, one per [`TradeTick`]: `ts_event` the venue's
/// instant (null where the vendor dates none) and `ts_init` when it was
/// taken (a history span's vendor receive instant), both Int64 ns; `price`
/// and `size` decimal; `conditions` the vendor's codes; `aggressor` `buy` or `sell`
/// where the vendor states it; `side` 1 buyer-, −1 seller-initiated and `side_by` how
/// (`stated`, `quote`, `tick`), the kernel's ([`crate::side`]), each null where nothing
/// decides; `delay_s` as [`quotes_schema`]'s. The part names the provider.
#[must_use]
pub fn trades_schema() -> SchemaRef {
    let fields = vec![
        Field::new("symbol", DataType::Utf8, false),
        Field::new("ts_event", DataType::Int64, true),
        Field::new("ts_init", DataType::Int64, false),
        Field::new("price", DEC, false),
        Field::new("size", DEC, true),
        Field::new("exchange", DataType::Utf8, true),
        Field::new(
            "conditions",
            DataType::List(Arc::new(Field::new_list_field(DataType::Utf8, true))),
            false,
        ),
        Field::new("delayed", DataType::Boolean, true),
        Field::new("delay_s", DataType::Int32, true),
        Field::new("aggressor", DataType::Utf8, true),
        Field::new("side", DataType::Int64, true),
        Field::new("side_by", DataType::Utf8, true),
        Field::new("off_exchange", DataType::Boolean, true),
    ];
    Arc::new(Schema::new(units("trades", fields).collect::<Vec<_>>()))
}

/// `ticks` as a [`trades_schema`] batch.
///
/// # Panics
/// Never: the columns are the schema's.
#[must_use]
pub fn trades_batch(ticks: &[TradeTick]) -> RecordBatch {
    use arrow::array::{ArrayRef, BooleanArray, Int64Array, ListArray, StringArray, StringBuilder};
    let mut codes = StringBuilder::new();
    for code in ticks.iter().flat_map(|t| &t.conditions) {
        codes.append_value(code);
    }
    let conditions = ListArray::new(
        Arc::new(Field::new_list_field(DataType::Utf8, true)),
        arrow::buffer::OffsetBuffer::from_lengths(ticks.iter().map(|t| t.conditions.len())),
        Arc::new(codes.finish()),
        None,
    );
    let columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from_iter_values(
            ticks.iter().map(|t| &t.symbol),
        )),
        Arc::new(Int64Array::from(
            ticks.iter().map(|t| t.ts_event).collect::<Vec<_>>(),
        )),
        Arc::new(Int64Array::from_iter_values(
            ticks.iter().map(|t| t.ts_init),
        )),
        Arc::new(dec_array(ticks.iter().map(|t| Some(t.price)))),
        Arc::new(dec_array(ticks.iter().map(|t| t.size))),
        Arc::new(StringArray::from(
            ticks
                .iter()
                .map(|t| t.exchange.as_deref())
                .collect::<Vec<_>>(),
        )),
        Arc::new(conditions),
        Arc::new(BooleanArray::from(
            ticks.iter().map(|t| t.delayed).collect::<Vec<_>>(),
        )),
        Arc::new(arrow::array::Int32Array::new_null(ticks.len())),
        Arc::new(StringArray::from(
            ticks
                .iter()
                .map(|t| t.aggressor.map(Aggressor::word))
                .collect::<Vec<_>>(),
        )),
        Arc::new(Int64Array::from(
            ticks
                .iter()
                .map(|t| t.side.map(|s| s.sign))
                .collect::<Vec<_>>(),
        )),
        Arc::new(StringArray::from(
            ticks
                .iter()
                .map(|t| t.side.map(|s| s.by.word()))
                .collect::<Vec<_>>(),
        )),
        Arc::new(BooleanArray::from(
            ticks.iter().map(|t| t.off_exchange).collect::<Vec<_>>(),
        )),
    ];
    RecordBatch::try_new(trades_schema(), columns).expect("the trades schema's columns")
}

/// `batch` (a [`quotes_schema`] or [`trades_schema`] batch) with `delay_s` on each row whose
/// `delayed` is true: the seconds the kernel says its provider runs late. Any other batch, or
/// `None`, as it is.
#[must_use]
pub fn with_delay(batch: RecordBatch, delay_s: Option<i64>) -> RecordBatch {
    use arrow::array::{Array, ArrayRef, BooleanArray, Int32Array};
    let schema = batch.schema();
    let (Some(late), Ok(at)) = (delay_s, schema.index_of("delay_s")) else {
        return batch;
    };
    let Some(delayed) = (schema.column_with_name("delayed"))
        .and_then(|(i, _)| batch.column(i).as_any().downcast_ref::<BooleanArray>())
    else {
        return batch;
    };
    let Some(held) = batch.column(at).as_any().downcast_ref::<Int32Array>() else {
        return batch;
    };
    let late = i32::try_from(late).ok();
    let stamped: Int32Array = (0..batch.num_rows())
        .map(|i| {
            if delayed.is_valid(i) && delayed.value(i) {
                late
            } else {
                held.is_valid(i).then(|| held.value(i))
            }
        })
        .collect();
    let mut columns: Vec<ArrayRef> = batch.columns().to_vec();
    columns[at] = Arc::new(stamped);
    RecordBatch::try_new(schema, columns).expect("one column replaced in kind")
}

/// One second of the recorder's tape of prints: every print received in the
/// second ending at `ts_init` (ns), its prices null where none printed, and
/// the volume the kernel sided buy and sell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TapedPrints {
    pub symbol: String,
    pub ts_init: i64,
    pub open: Option<Decimal>,
    pub high: Option<Decimal>,
    pub low: Option<Decimal>,
    pub close: Option<Decimal>,
    pub volume: Decimal,
    pub buy_volume: Decimal,
    pub sell_volume: Decimal,
    pub trades: i64,
}

/// A `trades` span of the recorder's tape (`tape=1s`), a row a second
/// ([`TapedPrints`]).
#[must_use]
pub fn trades_tape_schema() -> SchemaRef {
    let fields = vec![
        Field::new("symbol", DataType::Utf8, false),
        Field::new("ts_init", DataType::Int64, false),
        Field::new("open", DEC, true),
        Field::new("high", DEC, true),
        Field::new("low", DEC, true),
        Field::new("close", DEC, true),
        Field::new("volume", DEC, false),
        Field::new("buy_volume", DEC, false),
        Field::new("sell_volume", DEC, false),
        Field::new("trades", DataType::Int64, false),
    ];
    Arc::new(Schema::new(
        units("trades_tape", fields).collect::<Vec<_>>(),
    ))
}

/// `rows` as a [`trades_tape_schema`] batch.
///
/// # Panics
/// Never: the columns are the schema's.
#[must_use]
pub fn trades_tape_batch(rows: &[TapedPrints]) -> RecordBatch {
    use arrow::array::{ArrayRef, Int64Array, StringArray};
    let dec = |pick: fn(&TapedPrints) -> Option<Decimal>| -> ArrayRef {
        Arc::new(dec_array(rows.iter().map(pick)))
    };
    let columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from_iter_values(
            rows.iter().map(|r| &r.symbol),
        )),
        Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.ts_init))),
        dec(|r| r.open),
        dec(|r| r.high),
        dec(|r| r.low),
        dec(|r| r.close),
        dec(|r| Some(r.volume)),
        dec(|r| Some(r.buy_volume)),
        dec(|r| Some(r.sell_volume)),
        Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.trades))),
    ];
    RecordBatch::try_new(trades_tape_schema(), columns).expect("the tape schema's columns")
}

/// A quote's day figures: the vendor's where it states one of the session
/// (`quotes::standing`), else the kernel's `quotes::figures`.
pub const QUOTE_DAY: [&str; 6] = [
    "prev_close",
    "change",
    "change_pct",
    "session_close",
    "session_change",
    "session_change_pct",
];

/// Every column of a [`ChainRow`] but `underlying`, then `spot` (the
/// underlying at the snapshot) and `listed` (false for a row outside an
/// ask's strikes, read only to price a held leg). `right` is `call` or
/// `put`; each [`crate::facts::Facts`] member but `expiry` (the row's own) a
/// column of its own, `ticks` and `spread_ticks` lists of `{from, increment}`
/// rungs, `settlement`, `style` and `expiry_type` their serde words; the `p_*`
/// columns the [`crate::chain::Probability`].
#[must_use]
pub fn chain_fields() -> Vec<Field> {
    let mut fields = vec![
        Field::new("contract", DataType::Utf8, false),
        Field::new("root", DataType::Utf8, false),
        Field::new("expiry", DataType::Date32, false),
        Field::new("strike", DEC, false),
        Field::new("right", DataType::Utf8, false),
        Field::new("listed", DataType::Boolean, false),
        Field::new("tradable", DataType::Boolean, true),
        utc_micros("ts").with_nullable(true),
        utc_micros("last_ts").with_nullable(true),
        Field::new("ticks", ticks_type(), true),
        Field::new("spread_ticks", ticks_type(), true),
        utc_micros("last_trade_at").with_nullable(true),
        Field::new("first_notice", DataType::Date32, true),
        Field::new("settlement", DataType::Utf8, true),
        Field::new("style", DataType::Utf8, true),
        Field::new("expiry_type", DataType::Utf8, true),
        Field::new("qty_step", DEC, true),
        Field::new("min_qty", DEC, true),
    ];
    for name in CHAIN_PRICES {
        fields.push(Field::new(name, DEC, true));
    }
    for name in CHAIN_COUNTS {
        fields.push(Field::new(name, DEC, true));
    }
    for name in CHAIN_FIGURES {
        fields.push(Field::new(name, DEC, true));
    }
    fields.push(Field::new(
        "computed",
        DataType::List(Arc::new(Field::new_list_field(DataType::Utf8, true))),
        false,
    ));
    fields
}

fn ticks_type() -> DataType {
    DataType::List(Arc::new(Field::new_list_field(
        DataType::Struct(crate::reference::rung_fields()),
        true,
    )))
}

/// `ladders` as a [`ticks_type`] column, null where `None`.
fn ticks_array(ladders: &[Option<&crate::facts::Ticks>]) -> arrow::array::ArrayRef {
    use arrow::array::{ListArray, StructArray};
    use arrow::buffer::{NullBuffer, OffsetBuffer};
    let rungs = || ladders.iter().flatten().flat_map(|t| t.0.iter());
    let values = StructArray::new(
        crate::reference::rung_fields(),
        vec![
            Arc::new(dec_array(rungs().map(|r| Some(r.from)))),
            Arc::new(dec_array(rungs().map(|r| Some(r.increment)))),
        ],
        None,
    );
    Arc::new(ListArray::new(
        Arc::new(Field::new_list_field(
            DataType::Struct(crate::reference::rung_fields()),
            true,
        )),
        OffsetBuffer::from_lengths(ladders.iter().map(|t| t.map_or(0, |t| t.0.len()))),
        Arc::new(values),
        Some(NullBuffer::from_iter(ladders.iter().map(Option::is_some))),
    ))
}

/// A fact's serde word.
fn word<T: Serialize>(fact: Option<T>) -> Option<String> {
    match serde_json::to_value(fact?) {
        Ok(Value::String(word)) => Some(word),
        _ => None,
    }
}

const CHAIN_PRICES: [&str; 6] = ["multiplier", "bid", "ask", "mid", "last", "spot"];

const CHAIN_COUNTS: [&str; 5] = [
    "volume",
    "open_interest",
    "bid_size",
    "ask_size",
    "last_size",
];

/// [`crate::chain::RowFigures`]' fields, in order.
pub const CHAIN_DERIVED: [&str; 11] = [
    "intrinsic",
    "time_value",
    "to_breakeven_pct",
    "distance",
    "distance_pct",
    "spread_pct",
    "bid_yield_pct",
    "ask_yield_pct",
    "bid_yield_ann_pct",
    "ask_yield_ann_pct",
    "iv_spread",
];

const CHAIN_FIGURES: [&str; 18] = [
    "iv",
    "bid_iv",
    "ask_iv",
    "delta",
    "gamma",
    "theta",
    "vega",
    "rho",
    "theo",
    "std_dev",
    "breakeven",
    "p_itm",
    "p_otm",
    "p_be",
    "p_itm_iv",
    "p_otm_iv",
    "p_be_iv",
    "p_be_short_iv",
];

/// A part batch's schema metadata keys, which the door re-keys by symbol:
/// bars' [`meta::TIMEFRAME`] (the timeframe's serde word), [`meta::ADJUSTMENT`]
/// and [`meta::DATASET_ID`] where the part states one; a chain's
/// [`meta::EXPIRIES`] (JSON), [`meta::SPOT`] (a decimal) and [`meta::FEED`]; any
/// part's [`meta::SUMMARY`].
pub mod meta {
    pub const TIMEFRAME: &str = "timeframe";
    pub const ADJUSTMENT: &str = "adjustment";
    pub const DATASET_ID: &str = "dataset_id";
    pub const EXPIRIES: &str = "expiries";
    pub const SPOT: &str = "spot";
    pub const FEED: &str = "feed";
    /// A depth answer's book scope (`{"levels": n|null, "venues": [..]|null}`).
    pub const SCOPE: &str = "scope";
    /// A part's figures that are not rows, a JSON object.
    pub const SUMMARY: &str = "summary";

    /// `batch`'s metadata value at `key`.
    #[must_use]
    pub fn of<'a>(batch: &'a arrow::array::RecordBatch, key: &str) -> Option<&'a str> {
        batch.schema_ref().metadata().get(key).map(String::as_str)
    }

    /// A bars batch's timeframe, off its [`TIMEFRAME`] word.
    #[must_use]
    pub fn timeframe(batch: &arrow::array::RecordBatch) -> Option<taji_types::Timeframe> {
        let word = of(batch, TIMEFRAME)?;
        serde_json::from_value(serde_json::Value::String(word.to_string())).ok()
    }
}

/// A chain snapshot's own columns in [`chains_schema`] (`snapshot_dt` UTC
/// µs), and its [`meta`]: `expiries`, `spot`, and `feed`, which of the
/// provider's feeds quoted the rows, `None`
/// for a provider with one feed or a held snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainMeta {
    pub underlying: String,
    pub provider: Option<ProviderId>,
    pub snapshot_dt: i64,
    pub spot: Option<Decimal>,
    pub expiries: Vec<Expiry>,
    pub feed: Option<String>,
}

/// A bars part's own columns in [`bars_schema`], and its [`meta`].
#[derive(Debug, Clone, PartialEq)]
pub struct BarsMeta {
    pub symbol: String,
    pub provider: Option<ProviderId>,
    pub timeframe: Timeframe,
    pub adjustment: Option<String>,
    pub dataset_id: Option<String>,
}

/// `bars` of one series as a [`bars_schema`] batch, `knowable` each bar's
/// (UTC seconds), `meta` its metadata.
///
/// # Errors
/// The first bar whose price [`DEC`] cannot carry, or whose volume is
/// negative ([`Unpriced::reason`]): never a dropped row or a 0.
///
/// # Panics
/// Never: each bar is checked first.
pub fn bars_part_batch(
    meta: &BarsMeta,
    bars: &[OHLCV],
    knowable: &[i64],
) -> Result<RecordBatch, String> {
    use arrow::array::{ArrayRef, StringArray, TimestampMicrosecondArray};
    for bar in bars {
        let fields = [
            ("open", bar.open),
            ("high", bar.high),
            ("low", bar.low),
            ("close", bar.close),
            ("volume", bar.volume),
        ];
        let unfit = fields.into_iter().find(|&(field, v)| {
            dec_mantissa(v).is_none() || (field == "volume" && v < Decimal::ZERO)
        });
        if let Some((field, _)) = unfit {
            let at = Unpriced {
                series: 0,
                open: bar.time * 1_000_000,
                field,
            };
            return Err(at.reason(&meta.symbol));
        }
    }
    let n = bars.len();
    let utc = |v: Vec<i64>| -> ArrayRef {
        Arc::new(TimestampMicrosecondArray::from(v).with_timezone("UTC"))
    };
    let mut columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from(vec![meta.symbol.as_str(); n])),
        Arc::new(StringArray::from(vec![
            meta.provider.map(ProviderId::wire);
            n
        ])),
        utc(bars.iter().map(|bar| bar.time * 1_000_000).collect()),
        utc(knowable.iter().map(|k| k * 1_000_000).collect()),
    ];
    let column =
        |f: fn(&OHLCV) -> Option<Decimal>| -> ArrayRef { Arc::new(dec_array(bars.iter().map(f))) };
    columns.extend([
        column(|bar| Some(bar.open)),
        column(|bar| Some(bar.high)),
        column(|bar| Some(bar.low)),
        column(|bar| Some(bar.close)),
        column(|bar| Some(bar.volume)),
        column(|bar| bar.vwap),
        column(|bar| bar.trade_count),
        column(|bar| bar.up_volume),
        column(|bar| bar.down_volume),
    ]);
    let mut said = std::collections::HashMap::new();
    if let Ok(Value::String(word)) = serde_json::to_value(meta.timeframe) {
        said.insert(meta::TIMEFRAME.to_string(), word);
    }
    for (key, value) in [
        (meta::ADJUSTMENT, &meta.adjustment),
        (meta::DATASET_ID, &meta.dataset_id),
    ] {
        if let Some(value) = value {
            said.insert(key.to_string(), value.clone());
        }
    }
    let schema = Arc::new(bars_schema().as_ref().clone().with_metadata(said));
    Ok(RecordBatch::try_new(schema, columns).expect("the bars schema's columns"))
}

/// A bars stream's rows: [`bars_schema`], then `closed`.
#[must_use]
pub fn bars_stream_schema() -> SchemaRef {
    let mut fields = bars_schema()
        .fields()
        .iter()
        .map(|f| f.as_ref().clone())
        .collect::<Vec<_>>();
    fields.push(Field::new("closed", DataType::Boolean, false));
    Arc::new(Schema::new(fields))
}

/// `rows` (bar, `knowable` UTC seconds, closed, the row's provider) as a
/// [`bars_stream_schema`] batch, `meta` its metadata (its `provider` unused:
/// each row names its own), `vwap` null.
///
/// # Errors
/// As [`bars_part_batch`].
pub fn bars_stream_batch(
    meta: &BarsMeta,
    rows: &[(OHLCV, i64, bool, Option<ProviderId>)],
) -> Result<RecordBatch, String> {
    use arrow::array::{ArrayRef, BooleanArray, StringArray};
    let bars: Vec<OHLCV> = rows
        .iter()
        .map(|row| OHLCV {
            vwap: None,
            ..row.0
        })
        .collect();
    let knowable: Vec<i64> = rows.iter().map(|row| row.1).collect();
    let part = bars_part_batch(meta, &bars, &knowable)?;
    let mut columns: Vec<ArrayRef> = part.columns().to_vec();
    columns[1] = Arc::new(StringArray::from_iter(
        rows.iter().map(|row| row.3.map(ProviderId::wire)),
    ));
    columns.push(Arc::new(BooleanArray::from_iter(
        rows.iter().map(|row| Some(row.2)),
    )));
    let schema = bars_stream_schema()
        .as_ref()
        .clone()
        .with_metadata(part.schema().metadata().clone());
    Ok(RecordBatch::try_new(Arc::new(schema), columns).expect("the stream schema's columns"))
}

/// A [`bars_schema`] batch's rows as bars, `vwap`, `trade_count`, `up_volume`
/// and `down_volume` its columns' (`None` where a batch lacks one); any other
/// batch has none.
#[must_use]
pub fn ohlcv(batch: &RecordBatch) -> Vec<OHLCV> {
    use arrow::array::{Array, Decimal128Array, TimestampMicrosecondArray};
    let dec = |name: &str| {
        batch
            .column_by_name(name)
            .and_then(|c| c.as_any().downcast_ref::<Decimal128Array>())
    };
    let (Some(start), Some(o), Some(h), Some(l), Some(c), Some(v), Some(vwap)) = (
        batch
            .column_by_name("start_dt")
            .and_then(|c| c.as_any().downcast_ref::<TimestampMicrosecondArray>()),
        dec("open"),
        dec("high"),
        dec("low"),
        dec("close"),
        dec("volume"),
        dec("vwap"),
    ) else {
        return Vec::new();
    };
    let (trade_count, up_volume, down_volume) =
        (dec("trade_count"), dec("up_volume"), dec("down_volume"));
    // Every column but the vendor's optional ones is non-null in the schema.
    let f = |column: &Decimal128Array, i: usize| dec_at(column, i).unwrap_or_default();
    (0..batch.num_rows())
        .map(|i| OHLCV {
            time: start.value(i).div_euclid(1_000_000),
            open: f(o, i),
            high: f(h, i),
            low: f(l, i),
            close: f(c, i),
            volume: f(v, i),
            vwap: dec_at(vwap, i),
            trade_count: trade_count.and_then(|c| dec_at(c, i)),
            up_volume: up_volume.and_then(|c| dec_at(c, i)),
            down_volume: down_volume.and_then(|c| dec_at(c, i)),
        })
        .collect()
}

/// A [`bars_schema`] batch's `knowable` column, UTC seconds.
#[must_use]
pub fn knowable(batch: &RecordBatch) -> Vec<i64> {
    use arrow::array::TimestampMicrosecondArray;
    batch
        .column_by_name("knowable")
        .and_then(|c| c.as_any().downcast_ref::<TimestampMicrosecondArray>())
        .map(|k| {
            k.values()
                .iter()
                .map(|us| us.div_euclid(1_000_000))
                .collect()
        })
        .unwrap_or_default()
}

/// One [`quotes_schema`] row: `ts` and `last_ts` UTC µs.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct QuoteRow {
    pub symbol: String,
    /// The book's instant (its `ts_event`, else when Taji took it) where
    /// it has a bid or ask, else the trade's.
    pub ts: i64,
    /// When the kernel received its ticks, ns: the later of the two.
    pub ts_init: i64,
    #[serde(with = "provider_word::option")]
    pub provider: Option<ProviderId>,
    pub delayed: Option<bool>,
    /// How many seconds late a `delayed` row runs, the kernel's ([`with_delay`]).
    pub delay_s: Option<i32>,
    pub halted: Option<bool>,
    /// The vendor's session word ([`QuoteTick::session`]).
    pub session: Option<String>,
    pub bid: Option<Decimal>,
    pub ask: Option<Decimal>,
    pub last: Option<Decimal>,
    pub bid_size: Option<Decimal>,
    pub ask_size: Option<Decimal>,
    /// The book's own `ts_event`; null where the vendor dates none, a book
    /// of unknown age.
    pub book_ts: Option<i64>,
    /// The trade's own `ts_event`; null where the vendor dates none.
    pub last_ts: Option<i64>,
    /// The trade's [`TradeTick::exchange`].
    pub last_exchange: Option<String>,
    /// The trade's [`TradeTick::conditions`].
    pub last_conditions: Vec<String>,
    /// The day's volume so far ([`QuoteTick::volume`]): the vendor's tally,
    /// not the kernel's minute-bar sum.
    pub volume: Option<Decimal>,
    /// The vendor's where its quote states them ([`StatedDay`]) of the session
    /// (`quotes::standing`), else the kernel's, as `change` and `change_pct` are.
    pub prev_close: Option<Decimal>,
    pub change: Option<Decimal>,
    pub change_pct: Option<Decimal>,
    /// The session's regular close once it ended, the price a `change` the
    /// kernel worked out is of.
    pub session_close: Option<Decimal>,
    pub session_change: Option<Decimal>,
    pub session_change_pct: Option<Decimal>,
    /// The calendar's session word at the read (`pre`, `regular`, `post`,
    /// `closed`), the kernel's day figure.
    pub market_session: Option<String>,
    pub next_session: Option<String>,
    /// UTC µs.
    pub next_at: Option<i64>,
    /// The [`QUOTE_DAY`] figures the kernel worked out in this row, by name.
    pub computed: Vec<String>,
}

impl QuoteRow {
    /// `symbol`'s best bid and ask (`q`) and last trade (`t`) off `provider`.
    #[must_use]
    pub fn of_ticks(
        symbol: &str,
        provider: Option<ProviderId>,
        q: Option<&QuoteTick>,
        t: Option<&TradeTick>,
    ) -> Self {
        let micros = |ts_event: Option<i64>, ts_init: i64| ts_event.unwrap_or(ts_init) / 1_000;
        let book = q.filter(|q| q.bid_price.is_some() || q.ask_price.is_some());
        let day = q.and_then(|q| q.day).unwrap_or_default();
        let ts = book
            .map(|q| micros(q.ts_event, q.ts_init))
            .or(t.map(|t| micros(t.ts_event, t.ts_init)))
            .or(q.map(|q| micros(q.ts_event, q.ts_init)))
            .unwrap_or_default();
        Self {
            symbol: symbol.to_string(),
            ts,
            ts_init: [q.map(|q| q.ts_init), t.map(|t| t.ts_init)]
                .into_iter()
                .flatten()
                .max()
                .unwrap_or_default(),
            provider,
            delayed: [q.and_then(|q| q.delayed), t.and_then(|t| t.delayed)]
                .into_iter()
                .flatten()
                .reduce(|a, b| a || b),
            halted: q.and_then(|q| q.halted),
            session: q.and_then(|q| q.session.clone()),
            bid: q.and_then(|q| q.bid_price),
            ask: q.and_then(|q| q.ask_price),
            last: t.map(|t| t.price),
            bid_size: q.and_then(|q| q.bid_size),
            ask_size: q.and_then(|q| q.ask_size),
            book_ts: book.and_then(|q| q.ts_event).map(|ns| ns / 1_000),
            last_ts: t.and_then(|t| t.ts_event).map(|ns| ns / 1_000),
            last_exchange: t.and_then(|t| t.exchange.clone()),
            last_conditions: t.map(|t| t.conditions.clone()).unwrap_or_default(),
            volume: q.and_then(|q| q.volume),
            prev_close: day.prev_close,
            change: day.change,
            change_pct: day.change_pct,
            ..Self::default()
        }
    }

    /// Row `i` of a [`quotes_schema`] batch; `None` for any other batch or
    /// row.
    #[must_use]
    pub fn of(batch: &RecordBatch, i: usize) -> Option<Self> {
        use arrow::array::{
            Array, AsArray, BooleanArray, Decimal128Array, Int64Array, StringArray,
            TimestampMicrosecondArray,
        };
        if i >= batch.num_rows() || batch.schema().fields() != quotes_schema().fields() {
            return None;
        }
        let text = |name: &str| {
            let c = batch
                .column_by_name(name)?
                .as_any()
                .downcast_ref::<StringArray>()?;
            c.is_valid(i).then(|| c.value(i).to_string())
        };
        let dec = |name: &str| {
            let c = batch
                .column_by_name(name)?
                .as_any()
                .downcast_ref::<Decimal128Array>()?;
            dec_at(c, i)
        };
        let utc = |name: &str| {
            let c = batch
                .column_by_name(name)?
                .as_any()
                .downcast_ref::<TimestampMicrosecondArray>()?;
            c.is_valid(i).then(|| c.value(i))
        };
        let flag = |name: &str| {
            let c = batch
                .column_by_name(name)?
                .as_any()
                .downcast_ref::<BooleanArray>()?;
            c.is_valid(i).then(|| c.value(i))
        };
        let words = |name: &str| -> Option<Vec<String>> {
            let c = batch
                .column_by_name(name)?
                .as_any()
                .downcast_ref::<arrow::array::ListArray>()?
                .value(i);
            Some(
                c.as_string::<i32>()
                    .iter()
                    .flatten()
                    .map(str::to_string)
                    .collect(),
            )
        };
        let ts_init = batch
            .column_by_name("ts_init")?
            .as_any()
            .downcast_ref::<Int64Array>()?;
        Some(Self {
            symbol: text("symbol")?,
            ts: utc("ts")?,
            ts_init: ts_init.value(i),
            provider: text("provider").as_deref().and_then(ProviderId::from_wire),
            delayed: flag("delayed"),
            delay_s: batch
                .column_by_name("delay_s")?
                .as_any()
                .downcast_ref::<arrow::array::Int32Array>()
                .and_then(|c| c.is_valid(i).then(|| c.value(i))),
            halted: flag("halted"),
            session: text("session"),
            bid: dec("bid"),
            ask: dec("ask"),
            last: dec("last"),
            bid_size: dec("bid_size"),
            ask_size: dec("ask_size"),
            book_ts: utc("book_ts"),
            last_ts: utc("last_ts"),
            last_exchange: text("last_exchange"),
            last_conditions: words("last_conditions")?,
            volume: dec("volume"),
            prev_close: dec("prev_close"),
            change: dec("change"),
            change_pct: dec("change_pct"),
            session_close: dec("session_close"),
            session_change: dec("session_change"),
            session_change_pct: dec("session_change_pct"),
            market_session: text("market_session"),
            next_session: text("next_session"),
            next_at: utc("next_at"),
            computed: words("computed")?,
        })
    }

    /// Whether it states a bid, an ask or a last.
    #[must_use]
    pub fn priced(&self) -> bool {
        self.bid.is_some() || self.ask.is_some() || self.last.is_some()
    }
}

/// `rows` as a [`quotes_schema`] batch.
///
/// # Panics
/// Never: the columns are the schema's.
#[must_use]
pub fn quotes_batch(rows: &[QuoteRow]) -> RecordBatch {
    use arrow::array::{
        ArrayRef, BooleanArray, Int64Array, ListBuilder, StringArray, StringBuilder,
        TimestampMicrosecondArray,
    };
    let utc = |v: Vec<Option<i64>>| -> ArrayRef {
        Arc::new(TimestampMicrosecondArray::from(v).with_timezone("UTC"))
    };
    let dec = |f: fn(&QuoteRow) -> Option<Decimal>| -> ArrayRef {
        Arc::new(dec_array(rows.iter().map(f)))
    };
    let words = |f: fn(&QuoteRow) -> &[String]| -> ArrayRef {
        let mut list = ListBuilder::new(StringBuilder::new());
        for r in rows {
            for word in f(r) {
                list.values().append_value(word);
            }
            list.append(true);
        }
        Arc::new(list.finish())
    };
    let columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from_iter_values(
            rows.iter().map(|r| &r.symbol),
        )),
        utc(rows.iter().map(|r| Some(r.ts)).collect()),
        Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.ts_init))),
        Arc::new(StringArray::from(
            rows.iter()
                .map(|r| r.provider.map(ProviderId::wire))
                .collect::<Vec<_>>(),
        )),
        Arc::new(BooleanArray::from(
            rows.iter().map(|r| r.delayed).collect::<Vec<_>>(),
        )),
        Arc::new(arrow::array::Int32Array::from(
            rows.iter().map(|r| r.delay_s).collect::<Vec<_>>(),
        )),
        Arc::new(BooleanArray::from(
            rows.iter().map(|r| r.halted).collect::<Vec<_>>(),
        )),
        Arc::new(StringArray::from(
            rows.iter()
                .map(|r| r.session.as_deref())
                .collect::<Vec<_>>(),
        )),
        dec(|r| r.bid),
        dec(|r| r.ask),
        dec(|r| r.last),
        dec(|r| r.bid_size),
        dec(|r| r.ask_size),
        utc(rows.iter().map(|r| r.book_ts).collect()),
        utc(rows.iter().map(|r| r.last_ts).collect()),
        Arc::new(StringArray::from(
            rows.iter()
                .map(|r| r.last_exchange.as_deref())
                .collect::<Vec<_>>(),
        )),
        words(|r| &r.last_conditions),
        dec(|r| r.volume),
        dec(|r| r.prev_close),
        dec(|r| r.change),
        dec(|r| r.change_pct),
        dec(|r| r.session_close),
        dec(|r| r.session_change),
        dec(|r| r.session_change_pct),
        Arc::new(StringArray::from(
            rows.iter()
                .map(|r| r.market_session.as_deref())
                .collect::<Vec<_>>(),
        )),
        Arc::new(StringArray::from(
            rows.iter()
                .map(|r| r.next_session.as_deref())
                .collect::<Vec<_>>(),
        )),
        utc(rows.iter().map(|r| r.next_at).collect()),
        words(|r| &r.computed),
    ];
    RecordBatch::try_new(quotes_schema(), columns).expect("the quotes schema's columns")
}

/// One chain row as a stream carries it ([`chains_schema`]): its
/// snapshot's `spot`, and `listed` as [`chain_fields`] says.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainLine {
    pub row: ChainRow,
    pub listed: bool,
    pub spot: Option<Decimal>,
}

const EPOCH: jiff::civil::Date = jiff::civil::date(1970, 1, 1);

/// A `Date32` day as a date; `None` past `jiff`'s.
fn day(days: i32) -> Option<jiff::civil::Date> {
    EPOCH
        .checked_add(jiff::Span::new().try_days(days).ok()?)
        .ok()
}

/// `lines` as [`chain_fields`]' columns.
///
/// # Errors
/// The first row whose strike [`dec_array`] cannot carry.
pub fn chain_columns(lines: &[ChainLine]) -> Result<Vec<arrow::array::ArrayRef>, String> {
    use arrow::array::{
        Array, ArrayRef, BooleanArray, Date32Array, ListBuilder, StringArray, StringBuilder,
        TimestampMicrosecondArray,
    };
    let rows = || lines.iter().map(|l| &l.row);
    let strike = dec_array(rows().map(|r| Some(r.strike)));
    if let Some(r) = (0..strike.len())
        .find(|&j| strike.is_null(j))
        .map(|j| &lines[j].row)
    {
        let at = r.ts.map_or_else(String::new, |t| format!(" at {t}"));
        return Err(format!(
            "{}{at}: strike {} is no price",
            r.contract, r.strike
        ));
    }
    let dec = |f: &dyn Fn(&ChainLine) -> Option<Decimal>| -> ArrayRef {
        Arc::new(dec_array(lines.iter().map(f)))
    };
    let p = |f: fn(&crate::chain::Probability) -> Option<Decimal>| -> ArrayRef {
        Arc::new(dec_array(
            rows().map(|r| r.probability.as_ref().and_then(f)),
        ))
    };
    let mut computed = ListBuilder::new(StringBuilder::new());
    for r in rows() {
        for name in &r.computed {
            computed.values().append_value(name);
        }
        computed.append(true);
    }
    let days = |d: jiff::civil::Date| EPOCH.until(d).map_or(0, |span| span.get_days());
    Ok(vec![
        Arc::new(StringArray::from_iter_values(rows().map(|r| &r.contract))),
        Arc::new(StringArray::from_iter_values(rows().map(|r| &r.root))),
        Arc::new(Date32Array::from_iter_values(
            rows().map(|r| days(r.expiry)),
        )),
        Arc::new(strike),
        Arc::new(StringArray::from_iter_values(rows().map(
            |r| match r.right {
                crate::intent::OptionRight::Call => "call",
                crate::intent::OptionRight::Put => "put",
            },
        ))),
        Arc::new(BooleanArray::from(
            lines.iter().map(|l| l.listed).collect::<Vec<_>>(),
        )),
        Arc::new(BooleanArray::from(
            rows().map(|r| r.tradable).collect::<Vec<_>>(),
        )),
        Arc::new(
            TimestampMicrosecondArray::from(
                rows()
                    .map(|r| r.ts.map(jiff::Timestamp::as_microsecond))
                    .collect::<Vec<_>>(),
            )
            .with_timezone("UTC"),
        ),
        Arc::new(
            TimestampMicrosecondArray::from(
                rows()
                    .map(|r| r.last_ts.map(jiff::Timestamp::as_microsecond))
                    .collect::<Vec<_>>(),
            )
            .with_timezone("UTC"),
        ),
        ticks_array(&rows().map(|r| r.facts.ticks.as_ref()).collect::<Vec<_>>()),
        ticks_array(
            &rows()
                .map(|r| r.facts.spread_ticks.as_ref())
                .collect::<Vec<_>>(),
        ),
        Arc::new(
            TimestampMicrosecondArray::from(
                rows()
                    .map(|r| r.facts.last_trade_at.map(jiff::Timestamp::as_microsecond))
                    .collect::<Vec<_>>(),
            )
            .with_timezone("UTC"),
        ),
        Arc::new(Date32Array::from(
            rows()
                .map(|r| r.facts.first_notice.map(days))
                .collect::<Vec<_>>(),
        )),
        Arc::new(StringArray::from(
            rows().map(|r| word(r.facts.settlement)).collect::<Vec<_>>(),
        )),
        Arc::new(StringArray::from(
            rows().map(|r| word(r.facts.style)).collect::<Vec<_>>(),
        )),
        Arc::new(StringArray::from(
            rows()
                .map(|r| word(r.facts.expiry_type))
                .collect::<Vec<_>>(),
        )),
        dec(&|l| l.row.facts.qty_step),
        dec(&|l| l.row.facts.min_qty),
        dec(&|l| l.row.facts.multiplier),
        dec(&|l| l.row.bid),
        dec(&|l| l.row.ask),
        dec(&|l| l.row.mid),
        dec(&|l| l.row.last),
        dec(&|l| l.spot),
        Arc::new(count_array(rows().map(|r| r.volume))),
        Arc::new(count_array(rows().map(|r| r.open_interest))),
        Arc::new(count_array(rows().map(|r| r.bid_size))),
        Arc::new(count_array(rows().map(|r| r.ask_size))),
        Arc::new(count_array(rows().map(|r| r.last_size))),
        dec(&|l| l.row.iv),
        dec(&|l| l.row.bid_iv),
        dec(&|l| l.row.ask_iv),
        dec(&|l| l.row.delta),
        dec(&|l| l.row.gamma),
        dec(&|l| l.row.theta),
        dec(&|l| l.row.vega),
        dec(&|l| l.row.rho),
        dec(&|l| l.row.theo),
        dec(&|l| l.row.std_dev),
        dec(&|l| l.row.breakeven),
        p(|p| p.itm),
        p(|p| p.otm),
        p(|p| p.be),
        p(|p| p.itm_iv),
        p(|p| p.otm_iv),
        p(|p| p.be_iv),
        p(|p| p.be_short_iv),
        Arc::new(computed.finish()),
    ])
}

/// [`CHAIN_DERIVED`] as columns: each line's [`crate::chain::figures`] at its
/// own `spot` and `dte`.
#[must_use]
pub fn chain_figure_columns(
    lines: &[ChainLine],
    dte: impl Fn(&ChainLine) -> Option<u32>,
) -> Vec<arrow::array::ArrayRef> {
    use crate::chain::RowFigures;
    let figures: Vec<RowFigures> = lines
        .iter()
        .map(|l| crate::chain::figures(&l.row, l.spot, dte(l)))
        .collect();
    let column = |f: fn(&RowFigures) -> Option<Decimal>| -> arrow::array::ArrayRef {
        Arc::new(dec_array(figures.iter().map(f)))
    };
    vec![
        column(|f| f.intrinsic),
        column(|f| f.time_value),
        column(|f| f.to_breakeven_pct),
        column(|f| f.distance),
        column(|f| f.distance_pct),
        column(|f| f.spread_pct),
        column(|f| f.bid_yield_pct),
        column(|f| f.ask_yield_pct),
        column(|f| f.bid_yield_ann_pct),
        column(|f| f.ask_yield_ann_pct),
        column(|f| f.iv_spread),
    ]
}

/// `rows` of one snapshot as a [`chains_schema`] batch, each `listed`,
/// `meta`'s [`meta`] keys in its metadata.
///
/// # Errors
/// [`chain_columns`]'.
///
/// # Panics
/// Never: the columns are the schema's; expiries always serialize.
pub fn chain_batch(meta: ChainMeta, rows: &[ChainRow]) -> Result<RecordBatch, String> {
    use arrow::array::{ArrayRef, StringArray, TimestampMicrosecondArray};
    let n = rows.len();
    let lines: Vec<ChainLine> = rows
        .iter()
        .map(|row| ChainLine {
            row: row.clone(),
            listed: true,
            spot: meta.spot,
        })
        .collect();
    let mut columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from(vec![meta.underlying.as_str(); n])),
        Arc::new(StringArray::from(vec![
            meta.provider.map(ProviderId::wire);
            n
        ])),
        Arc::new(TimestampMicrosecondArray::from(vec![meta.snapshot_dt; n]).with_timezone("UTC")),
    ];
    columns.extend(chain_columns(&lines)?);
    let dte = |line: &ChainLine| {
        meta.expiries
            .iter()
            .find(|e| e.expiry == line.row.expiry && e.root == line.row.root)
            .map(|e| e.dte)
    };
    columns.extend(chain_figure_columns(&lines, dte));
    let mut said = std::collections::HashMap::from([(
        meta::EXPIRIES.to_string(),
        serde_json::to_string(&meta.expiries).expect("expiries serialize"),
    )]);
    if let Some(spot) = meta.spot {
        said.insert(meta::SPOT.to_string(), spot.normalize().to_string());
    }
    if let Some(feed) = meta.feed {
        said.insert(meta::FEED.to_string(), feed);
    }
    let schema = Arc::new(chains_schema().as_ref().clone().with_metadata(said));
    Ok(RecordBatch::try_new(schema, columns).expect("the chain schema's columns"))
}

/// `net` as a [`legs_schema`] batch.
///
/// # Errors
/// A net figure or a leg's row [`DEC`] cannot carry.
///
/// # Panics
/// Never: the columns are the schema's.
pub fn legs_batch(net: &crate::spread::Net) -> Result<RecordBatch, String> {
    use arrow::array::{ArrayRef, StringArray, TimestampMicrosecondArray, UInt32Array};
    let n = net.legs.len();
    let figure = |name: &str, value: Decimal| -> Result<ArrayRef, String> {
        let mantissa =
            dec_mantissa(value).ok_or_else(|| format!("{name} {value} is out of range"))?;
        Ok(Arc::new(
            arrow::array::Decimal128Array::from(vec![mantissa; n])
                .with_precision_and_scale(38, 10)
                .expect("38, 10 is a valid decimal"),
        ))
    };
    let lines: Vec<ChainLine> = net
        .legs
        .iter()
        .map(|leg| ChainLine {
            row: leg.row.clone(),
            listed: true,
            spot: net.spot,
        })
        .collect();
    let mut columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from(vec![net.provider.wire(); n])),
        Arc::new(StringArray::from(vec![net.feed.as_deref(); n])),
        figure("net_bid", net.net.bid)?,
        figure("net_ask", net.net.ask)?,
        figure("net_mid", net.net.mid)?,
        Arc::new(
            TimestampMicrosecondArray::from(vec![net.net.ts.map(|ts| ts.as_microsecond()); n])
                .with_timezone("UTC"),
        ),
        Arc::new(StringArray::from_iter_values((net.legs.iter()).map(
            |leg| Subject::Instrument(leg.instrument.clone()).to_string(),
        ))),
        Arc::new(StringArray::from_iter_values(net.legs.iter().map(
            |leg| match leg.side {
                crate::intent::Side::Buy => "Buy",
                crate::intent::Side::Sell => "Sell",
            },
        ))),
        Arc::new(UInt32Array::from_iter_values(
            net.legs.iter().map(|leg| leg.ratio),
        )),
        Arc::new(StringArray::from_iter_values(
            net.legs.iter().map(|leg| leg.row.underlying.as_str()),
        )),
    ];
    columns.extend(chain_columns(&lines)?);
    Ok(RecordBatch::try_new(legs_schema(), columns).expect("the legs schema's columns"))
}

/// The [`chain_fields`] of a [`chains_schema`]
/// batch, typed.
#[derive(Clone, Debug)]
pub struct ChainColumns<'a> {
    pub underlying: Option<&'a arrow::array::StringArray>,
    pub contract: &'a arrow::array::StringArray,
    pub root: &'a arrow::array::StringArray,
    expiry: &'a arrow::array::Date32Array,
    strike: &'a arrow::array::Decimal128Array,
    right: &'a arrow::array::StringArray,
    pub listed: &'a arrow::array::BooleanArray,
    tradable: &'a arrow::array::BooleanArray,
    ts: &'a arrow::array::TimestampMicrosecondArray,
    last_ts: &'a arrow::array::TimestampMicrosecondArray,
    ticks: &'a arrow::array::ListArray,
    spread_ticks: &'a arrow::array::ListArray,
    last_trade_at: &'a arrow::array::TimestampMicrosecondArray,
    first_notice: &'a arrow::array::Date32Array,
    settlement: &'a arrow::array::StringArray,
    style: &'a arrow::array::StringArray,
    expiry_type: &'a arrow::array::StringArray,
    qty_step: &'a arrow::array::Decimal128Array,
    min_qty: &'a arrow::array::Decimal128Array,
    /// [`CHAIN_PRICES`] then [`CHAIN_FIGURES`], in their order.
    decimals: Vec<&'a arrow::array::Decimal128Array>,
    /// [`CHAIN_DERIVED`], in order; none on a stream's rows.
    derived: Vec<Option<&'a arrow::array::Decimal128Array>>,
    volume: &'a arrow::array::Decimal128Array,
    open_interest: &'a arrow::array::Decimal128Array,
    bid_size: &'a arrow::array::Decimal128Array,
    ask_size: &'a arrow::array::Decimal128Array,
    last_size: &'a arrow::array::Decimal128Array,
    computed: &'a arrow::array::ListArray,
}

impl<'a> ChainColumns<'a> {
    /// `batch`'s.
    ///
    /// # Errors
    /// A column it lacks or holds in another type, or the first row with no
    /// strike, an expiry past `jiff`'s dates, or a right neither `call` nor
    /// `put`: a malformed row is refused, never read as a guess.
    pub fn of(batch: &'a RecordBatch) -> Result<Self, String> {
        use arrow::array::Array;
        fn named<'b, T: 'static>(batch: &'b RecordBatch, name: &str) -> Result<&'b T, String> {
            batch
                .column_by_name(name)
                .and_then(|c| c.as_any().downcast_ref::<T>())
                .ok_or_else(|| format!("no chain column {name}"))
        }
        let c = Self {
            underlying: named(batch, "underlying").ok(),
            contract: named(batch, "contract")?,
            root: named(batch, "root")?,
            expiry: named(batch, "expiry")?,
            strike: named(batch, "strike")?,
            right: named(batch, "right")?,
            listed: named(batch, "listed")?,
            tradable: named(batch, "tradable")?,
            ts: named(batch, "ts")?,
            last_ts: named(batch, "last_ts")?,
            ticks: named(batch, "ticks")?,
            spread_ticks: named(batch, "spread_ticks")?,
            last_trade_at: named(batch, "last_trade_at")?,
            first_notice: named(batch, "first_notice")?,
            settlement: named(batch, "settlement")?,
            style: named(batch, "style")?,
            expiry_type: named(batch, "expiry_type")?,
            qty_step: named(batch, "qty_step")?,
            min_qty: named(batch, "min_qty")?,
            decimals: CHAIN_PRICES
                .iter()
                .chain(&CHAIN_FIGURES)
                .map(|n| named(batch, n))
                .collect::<Result<_, _>>()?,
            derived: CHAIN_DERIVED.iter().map(|n| named(batch, n).ok()).collect(),
            volume: named(batch, "volume")?,
            open_interest: named(batch, "open_interest")?,
            bid_size: named(batch, "bid_size")?,
            ask_size: named(batch, "ask_size")?,
            last_size: named(batch, "last_size")?,
            computed: named(batch, "computed")?,
        };
        for i in 0..batch.num_rows() {
            let contract = c.contract.value(i);
            if dec_at(c.strike, i).is_none() {
                return Err(format!("{contract}: no strike"));
            }
            if c.expiry.is_null(i) || day(c.expiry.value(i)).is_none() {
                return Err(format!("{contract}: expiry day {}", c.expiry.value(i)));
            }
            if c.right.is_null(i) || !matches!(c.right.value(i), "call" | "put") {
                return Err(format!("{contract}: right {:?}", c.right.value(i)));
            }
            for (name, column) in [
                ("volume", c.volume),
                ("open_interest", c.open_interest),
                ("bid_size", c.bid_size),
                ("ask_size", c.ask_size),
                ("last_size", c.last_size),
            ] {
                if column.is_valid(i) && count_at(column, i).is_none() {
                    let figure = dec_at(column, i).map_or_else(String::new, |d| d.to_string());
                    return Err(format!("{contract}: {name} {figure} is no whole count"));
                }
            }
        }
        Ok(c)
    }

    /// Row `i` of the decimal column `name`: `multiplier`, `bid`, `ask`,
    /// `mid`, `last`, `spot`, a greek, `theo`, `std_dev`, a `p_*` or a
    /// [`CHAIN_DERIVED`] figure (null on a stream's rows, which carry none).
    ///
    /// # Panics
    /// A `name` that is none of them.
    #[must_use]
    pub fn dec(&self, name: &str, i: usize) -> Option<Decimal> {
        if let Some(k) = CHAIN_DERIVED.iter().position(|n| *n == name) {
            return self.derived[k].and_then(|column| dec_at(column, i));
        }
        let k = CHAIN_PRICES
            .iter()
            .chain(&CHAIN_FIGURES)
            .position(|n| *n == name)
            .unwrap_or_else(|| panic!("{name}: no decimal chain column"));
        dec_at(self.decimals[k], i)
    }

    /// # Panics
    /// Never: [`ChainColumns::of`] checks each row's.
    #[must_use]
    pub fn strike(&self, i: usize) -> Decimal {
        dec_at(self.strike, i).expect("of checks each strike")
    }

    /// # Panics
    /// Never: [`ChainColumns::of`] checks each row's.
    #[must_use]
    pub fn expiry(&self, i: usize) -> jiff::civil::Date {
        day(self.expiry.value(i)).expect("of checks each expiry")
    }

    /// [`ChainColumns::of`] admits `call` and `put` only.
    #[must_use]
    pub fn right(&self, i: usize) -> crate::intent::OptionRight {
        if self.right.value(i) == "put" {
            crate::intent::OptionRight::Put
        } else {
            crate::intent::OptionRight::Call
        }
    }

    #[must_use]
    pub fn tradable(&self, i: usize) -> Option<bool> {
        use arrow::array::Array;
        (!self.tradable.is_null(i)).then(|| self.tradable.value(i))
    }

    #[must_use]
    pub fn ts(&self, i: usize) -> Option<jiff::Timestamp> {
        instant(self.ts, i)
    }

    #[must_use]
    pub fn last_ts(&self, i: usize) -> Option<jiff::Timestamp> {
        instant(self.last_ts, i)
    }

    /// Row `i`'s facts, its `expiry` the row's.
    #[must_use]
    pub fn facts(&self, i: usize) -> crate::facts::Facts {
        use arrow::array::{Array, AsArray};
        let ticks = |column: &arrow::array::ListArray| {
            if column.is_null(i) {
                return None;
            }
            let rungs = column.value(i);
            let rungs = rungs.as_struct();
            let (from, increment) = (
                rungs
                    .column(0)
                    .as_primitive::<arrow::datatypes::Decimal128Type>(),
                rungs
                    .column(1)
                    .as_primitive::<arrow::datatypes::Decimal128Type>(),
            );
            (0..rungs.len())
                .map(|j| {
                    Some(crate::facts::Rung {
                        from: dec_at(from, j)?,
                        increment: dec_at(increment, j)?,
                    })
                })
                .collect::<Option<Vec<_>>>()
                .map(crate::facts::Ticks)
        };
        fn from_word<T: serde::de::DeserializeOwned>(
            column: &arrow::array::StringArray,
            i: usize,
        ) -> Option<T> {
            use arrow::array::Array;
            column
                .is_valid(i)
                .then(|| serde_json::from_value(Value::String(column.value(i).to_string())).ok())
                .flatten()
        }
        crate::facts::Facts {
            multiplier: self.dec("multiplier", i),
            ticks: ticks(self.ticks),
            spread_ticks: ticks(self.spread_ticks),
            expiry: Some(self.expiry(i)),
            last_trade_at: (!self.last_trade_at.is_null(i))
                .then(|| jiff::Timestamp::from_microsecond(self.last_trade_at.value(i)).ok())
                .flatten(),
            first_notice: (!self.first_notice.is_null(i))
                .then(|| day(self.first_notice.value(i)))
                .flatten(),
            settlement: from_word(self.settlement, i),
            style: from_word(self.style, i),
            expiry_type: from_word(self.expiry_type, i),
            qty_step: dec_at(self.qty_step, i),
            min_qty: dec_at(self.min_qty, i),
        }
    }

    /// [`ChainColumns::of`] admits whole counts only.
    #[must_use]
    pub fn volume(&self, i: usize) -> Option<u64> {
        count_at(self.volume, i)
    }

    /// [`ChainColumns::of`] admits whole counts only.
    #[must_use]
    pub fn open_interest(&self, i: usize) -> Option<u64> {
        count_at(self.open_interest, i)
    }

    #[must_use]
    pub fn computed(&self, i: usize) -> Vec<String> {
        use arrow::array::AsArray;
        self.computed
            .value(i)
            .as_string::<i32>()
            .iter()
            .flatten()
            .map(str::to_string)
            .collect()
    }

    /// Row `i` as a [`ChainRow`], `underlying` its column's where the batch
    /// has one, else its root's ([`crate::chain::underlying_of`]); a
    /// probability with no figure is none.
    #[must_use]
    pub fn row(&self, i: usize) -> ChainRow {
        let p = |name| self.dec(name, i);
        let probability = crate::chain::Probability {
            itm: p("p_itm"),
            otm: p("p_otm"),
            be: p("p_be"),
            itm_iv: p("p_itm_iv"),
            otm_iv: p("p_otm_iv"),
            be_iv: p("p_be_iv"),
            be_short_iv: p("p_be_short_iv"),
        };
        let stated = [
            probability.itm,
            probability.otm,
            probability.be,
            probability.itm_iv,
            probability.otm_iv,
            probability.be_iv,
            probability.be_short_iv,
        ]
        .iter()
        .any(Option::is_some);
        let root = self.root.value(i).to_string();
        ChainRow {
            contract: self.contract.value(i).to_string(),
            underlying: self.underlying.map_or_else(
                || crate::chain::underlying_of(&root).to_string(),
                |u| u.value(i).to_string(),
            ),
            expiry: self.expiry(i),
            strike: self.strike(i),
            right: self.right(i),
            facts: self.facts(i),
            tradable: self.tradable(i),
            ts: self.ts(i),
            last_ts: self.last_ts(i),
            bid: p("bid"),
            ask: p("ask"),
            mid: p("mid"),
            last: p("last"),
            volume: self.volume(i),
            open_interest: self.open_interest(i),
            bid_size: count_at(self.bid_size, i),
            ask_size: count_at(self.ask_size, i),
            last_size: count_at(self.last_size, i),
            iv: p("iv"),
            bid_iv: p("bid_iv"),
            ask_iv: p("ask_iv"),
            delta: p("delta"),
            gamma: p("gamma"),
            theta: p("theta"),
            vega: p("vega"),
            rho: p("rho"),
            theo: p("theo"),
            std_dev: p("std_dev"),
            breakeven: p("breakeven"),
            probability: stated.then_some(probability),
            computed: self.computed(i),
            root,
        }
    }
}

/// Row `i` of a UTC µs column, `None` where null.
fn instant(column: &arrow::array::TimestampMicrosecondArray, i: usize) -> Option<jiff::Timestamp> {
    use arrow::array::Array;
    (!column.is_null(i))
        .then(|| jiff::Timestamp::from_microsecond(column.value(i)).ok())
        .flatten()
}

/// A [`chains_schema`] batch's rows back as
/// [`ChainRow`]s ([`ChainColumns::row`]).
///
/// # Errors
/// [`ChainColumns::of`]'s.
pub fn chain_rows(batch: &RecordBatch) -> Result<Vec<ChainRow>, String> {
    let c = ChainColumns::of(batch)?;
    Ok((0..batch.num_rows()).map(|i| c.row(i)).collect())
}

/// Registered tables' rows, long: one row a value, every column of every
/// table row in the table's column order, rows by knowable then timestamp.
#[must_use]
pub fn series_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("series", DataType::Utf8, false),
        utc_micros("knowable"),
        utc_micros("timestamp"),
        Field::new("column", DataType::Utf8, false),
        Field::new("value", DataType::Float64, false),
    ]))
}

/// `batch` as one Arrow IPC stream.
///
/// # Panics
/// Never: writing into a `Vec` does not fail.
#[must_use]
pub fn encode_ipc(batch: &RecordBatch) -> Vec<u8> {
    let mut out = Vec::new();
    let mut stream = arrow::ipc::writer::StreamWriter::try_new(&mut out, &batch.schema())
        .expect("a schema into memory");
    stream.write(batch).expect("a batch into memory");
    stream.finish().expect("an end into memory");
    drop(stream);
    out
}

/// A price column: every vendor's places fit 10, and 38 is DuckDB's widest.
pub const DEC: DataType = DataType::Decimal128(38, 10);

/// `price` as a [`DEC`] value's mantissa, rounded half-even to 10 places;
/// `None` for one that cannot take 10 places (|v| ≥ ~7.9e18).
#[must_use]
pub fn dec_mantissa(price: Decimal) -> Option<i128> {
    let mut price =
        price.round_dp_with_strategy(10, rust_decimal::RoundingStrategy::MidpointNearestEven);
    price.rescale(10);
    (price.scale() == 10).then(|| price.mantissa())
}

/// Whole counts as a [`DEC`] column: a `u64`'s mantissa is exact at 10
/// places, past [`dec_mantissa`]'s range too.
#[must_use]
pub fn count_array(counts: impl IntoIterator<Item = Option<u64>>) -> arrow::array::Decimal128Array {
    counts
        .into_iter()
        .map(|n| n.map(|n| i128::from(n) * SCALE))
        .collect::<arrow::array::Decimal128Array>()
        .with_precision_and_scale(38, 10)
        .expect("38, 10 is a valid decimal")
}

/// Row `i` of a [`DEC`] column as a whole count; `None` where null,
/// fractional, negative or past `u64`.
#[must_use]
pub fn count_at(column: &arrow::array::Decimal128Array, i: usize) -> Option<u64> {
    use arrow::array::Array;
    let m = column.is_valid(i).then(|| column.value(i))?;
    (m % SCALE == 0)
        .then(|| u64::try_from(m / SCALE).ok())
        .flatten()
}

/// `DEC`'s 10 places as a mantissa factor.
const SCALE: i128 = 10_000_000_000;

/// The first of a bar's open, high, low, close and volume no bars column
/// carries: past [`dec_mantissa`]'s range, or a negative volume. A fraction
/// stays (a coin's); the producer rounds any other (`taji_types::px::count`).
/// `None` for a bar it carries whole.
#[must_use]
pub fn unfit(bar: [Decimal; 5]) -> Option<&'static str> {
    let fields = ["open", "high", "low", "close", "volume"];
    (0..5)
        .find(|&k| dec_mantissa(bar[k]).is_none() || k == 4 && bar[4] < Decimal::ZERO)
        .map(|k| fields[k])
}

/// A bar [`bars_schema`] cannot carry: `field` of series `series`'s bar
/// opening at `open` (UTC µs) is what [`unfit`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unpriced {
    pub series: u32,
    pub open: i64,
    pub field: &'static str,
}

impl Unpriced {
    /// The refusal's words, `symbol` the series'.
    #[must_use]
    pub fn reason(&self, symbol: &str) -> String {
        let at = jiff::Timestamp::from_microsecond(self.open)
            .map_or_else(|_| self.open.to_string(), |t| t.to_string());
        let what = if self.field == "volume" {
            "volume"
        } else {
            "price"
        };
        format!("{symbol}'s bar at {at}: its {} is no {what}", self.field)
    }
}

/// `prices` as a [`DEC`] column ([`dec_mantissa`]); one it cannot carry is
/// null.
#[must_use]
pub fn dec_array(
    prices: impl IntoIterator<Item = Option<Decimal>>,
) -> arrow::array::Decimal128Array {
    prices
        .into_iter()
        .map(|price| price.and_then(dec_mantissa))
        .collect::<arrow::array::Decimal128Array>()
        .with_precision_and_scale(38, 10)
        .expect("38, 10 is a valid decimal")
}

/// Row `i` of a [`DEC`] column, or a narrower decimal's (the store's), at its
/// own scale, trailing zeros trimmed; `None` where null.
#[must_use]
pub fn dec_at(column: &arrow::array::Decimal128Array, i: usize) -> Option<Decimal> {
    use arrow::array::Array;
    if column.is_null(i) {
        return None;
    }
    Decimal::try_from_i128_with_scale(column.value(i), u32::try_from(column.scale()).ok()?)
        .ok()
        .map(|price| price.normalize())
}

/// One IPC stream's batches as one.
///
/// # Errors
/// Bytes that are no stream.
pub fn decode_ipc(bytes: &[u8]) -> Result<RecordBatch, String> {
    let reader =
        arrow::ipc::reader::StreamReader::try_new(bytes, None).map_err(|e| e.to_string())?;
    let schema = reader.schema();
    let batches = reader
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    arrow::compute::concat_batches(&schema, &batches).map_err(|e| e.to_string())
}

/// What a `Feed` yields. A request-level refusal is `Hub::stream`'s `Err`; a
/// symbol's arrives as [`Update::Refused`]. Serialized, `event` is the tag;
/// a `Batch`, and a trade off a `trades` stream ([`trades_batch`]), reach
/// the wire as Arrow.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "event", rename_all = "snake_case")]
// A frame is built once and handed on; boxing a tick buys nothing.
#[allow(clippy::large_enum_variant)]
pub enum Update {
    /// A bar's window finished: what a caller saw.
    Closed {
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        symbol: Subject,
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        #[serde(with = "timeframe_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "timeframe_word::schema"))]
        timeframe: Timeframe,
        bar: Bar,
    },
    /// An in-progress republish of the current window, revised in place by
    /// (symbol, timeframe, bar.t). Kept apart from `Closed`, not a flag, as
    /// `hub/feed.rs` `FeedEvent` explains.
    Forming {
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        symbol: Subject,
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        #[serde(with = "timeframe_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "timeframe_word::schema"))]
        timeframe: Timeframe,
        bar: Bar,
    },
    Quote(QuoteTick),
    /// A `trades` print. Corrections and retractions are not typed yet.
    Trade(TradeTick),
    /// Every other product: one frame of `symbol`'s rows on the product's
    /// schema, a got row's (`depth`, `status`, `imbalance`, `statistics`
    /// [`crate::reference`]'s, `chains` [`chains_schema`]). Arrow, never JSON.
    #[serde(skip)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Batch {
        product: DataProduct,
        symbol: Subject,
        provider: ProviderId,
        batch: RecordBatch,
    },
    /// A tick hold read too slowly: `n` prints were dropped before the next
    /// update, never another frame; whether its session would have kept them
    /// is not known, so `n` counts them all.
    #[serde(skip)]
    #[cfg_attr(feature = "schema", schemars(skip))]
    Lost {
        product: DataProduct,
        symbol: Subject,
        n: u64,
    },
    /// That subscription's upstream ended; nothing restarts it.
    Lapsed {
        product: DataProduct,
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        symbol: Subject,
        #[serde(with = "timeframe_word::option")]
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "timeframe_word::option::schema")
        )]
        timeframe: Option<Timeframe>,
        reason: String,
    },
    /// That subscription's source does not publish now, for `reason` (its
    /// provider and hours). Not terminal: the subscription stays open, and its
    /// next row is the resume.
    Shut {
        product: DataProduct,
        #[cfg_attr(feature = "schema", schemars(with = "String"))]
        symbol: Subject,
        #[serde(with = "timeframe_word::option")]
        #[cfg_attr(
            feature = "schema",
            schemars(schema_with = "timeframe_word::option::schema")
        )]
        timeframe: Option<Timeframe>,
        #[serde(with = "provider_word")]
        #[cfg_attr(feature = "schema", schemars(schema_with = "provider_word::schema"))]
        provider: ProviderId,
        reason: String,
    },
    /// That subscription was refused before any row, or every provider's plan
    /// refused it mid-stream.
    Refused(Missing),
}

/// A stream bar: `t` epoch seconds, `o`..`v` exact decimal strings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Bar {
    pub t: i64,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub o: Decimal,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub h: Decimal,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub l: Decimal,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub c: Decimal,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub v: Decimal,
}

/// Drops `vwap`, which no stream consumer reads.
impl From<OHLCV> for Bar {
    fn from(bar: OHLCV) -> Self {
        Self {
            t: bar.time,
            o: bar.open,
            h: bar.high,
            l: bar.low,
            c: bar.close,
            v: bar.volume,
        }
    }
}

impl From<Bar> for OHLCV {
    fn from(bar: Bar) -> Self {
        Self {
            time: bar.t,
            open: bar.o,
            high: bar.h,
            low: bar.l,
            close: bar.c,
            volume: bar.v,
            vwap: None,
            ..OHLCV::default()
        }
    }
}

#[cfg(feature = "schema")]
fn words_schema(words: &[&str], nullable: bool) -> schemars::Schema {
    let mut values: Vec<Value> = words.iter().map(|w| Value::from(*w)).collect();
    let kind = if nullable {
        values.push(Value::Null);
        serde_json::json!(["string", "null"])
    } else {
        Value::from("string")
    };
    let mut map = serde_json::Map::new();
    map.insert("type".into(), kind);
    map.insert("enum".into(), Value::Array(values));
    schemars::Schema::from(map)
}

/// [`ProviderId`] as its wire word: `chain::provider_word`, plus its schema.
pub mod provider_word {
    pub use crate::chain::provider_word::{deserialize, serialize};

    #[cfg(feature = "schema")]
    fn word_schema(nullable: bool) -> schemars::Schema {
        let kind = if nullable {
            serde_json::json!(["string", "null"])
        } else {
            serde_json::Value::from("string")
        };
        schemars::json_schema!({ "type": kind, "pattern": "^[a-z0-9_-]+$" })
    }

    #[cfg(feature = "schema")]
    pub fn schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        word_schema(false)
    }

    pub mod list {
        use crate::data_request::ProviderId;

        pub fn serialize<S: serde::Serializer>(ps: &[ProviderId], s: S) -> Result<S::Ok, S::Error> {
            s.collect_seq(ps.iter().map(|p| p.wire()))
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Vec<ProviderId>, D::Error> {
            <Vec<String> as serde::Deserialize>::deserialize(d)?
                .iter()
                .map(|word| ProviderId::register(word).map_err(serde::de::Error::custom))
                .collect()
        }

        #[cfg(feature = "schema")]
        pub fn schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
            let mut map = serde_json::Map::new();
            map.insert("type".into(), "array".into());
            map.insert(
                "items".into(),
                serde_json::Value::from(super::schema(generator)),
            );
            schemars::Schema::from(map)
        }
    }

    pub mod option {
        use crate::data_request::ProviderId;

        pub fn serialize<S: serde::Serializer>(
            p: &Option<ProviderId>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            match p {
                Some(p) => s.serialize_str(p.wire()),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Option<ProviderId>, D::Error> {
            <Option<String> as serde::Deserialize>::deserialize(d)?
                .map(|word| ProviderId::register(&word).map_err(serde::de::Error::custom))
                .transpose()
        }

        #[cfg(feature = "schema")]
        pub fn schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            super::word_schema(true)
        }
    }
}

/// [`InstrumentClass`] as its wire word ([`InstrumentClass::wire`]).
pub mod class_word {
    use crate::data_request::InstrumentClass;

    pub fn serialize<S: serde::Serializer>(c: &InstrumentClass, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(c.wire())
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<InstrumentClass, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        InstrumentClass::of_wire(&word)
            .ok_or_else(|| serde::de::Error::custom(format!("no class {word}")))
    }

    #[cfg(feature = "schema")]
    pub fn words() -> Vec<&'static str> {
        InstrumentClass::ALL.iter().map(|c| c.wire()).collect()
    }

    #[cfg(feature = "schema")]
    pub fn schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        super::words_schema(&words(), false)
    }

    pub mod option {
        use crate::data_request::InstrumentClass;

        pub fn serialize<S: serde::Serializer>(
            c: &Option<InstrumentClass>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            match c {
                Some(c) => s.serialize_str(c.wire()),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Option<InstrumentClass>, D::Error> {
            <Option<String> as serde::Deserialize>::deserialize(d)?
                .map(|word| {
                    InstrumentClass::of_wire(&word)
                        .ok_or_else(|| serde::de::Error::custom(format!("no class {word}")))
                })
                .transpose()
        }

        #[cfg(feature = "schema")]
        pub fn schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            super::super::words_schema(&super::words(), true)
        }
    }
}

/// [`Timeframe`] as its `Display` word (`1m`, `D`), one of the ten canonical
/// timeframes; a `Multi` has no word here.
pub mod timeframe_word {
    use taji_types::{CANONICAL_TIMEFRAMES, Timeframe};

    pub fn serialize<S: serde::Serializer>(tf: &Timeframe, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(tf)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Timeframe, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        of_word(&word)
    }

    fn of_word<E: serde::de::Error>(word: &str) -> Result<Timeframe, E> {
        CANONICAL_TIMEFRAMES
            .into_iter()
            .find(|tf| tf.to_string() == word)
            .ok_or_else(|| E::custom(format!("no timeframe {word}")))
    }

    #[cfg(feature = "schema")]
    pub fn words() -> Vec<&'static str> {
        ["1m", "5m", "15m", "30m", "1h", "4h", "D", "W", "M", "Y"].to_vec()
    }

    #[cfg(feature = "schema")]
    pub fn schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        super::words_schema(&words(), false)
    }

    pub mod option {
        use taji_types::Timeframe;

        pub fn serialize<S: serde::Serializer>(
            tf: &Option<Timeframe>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            match tf {
                Some(tf) => s.collect_str(tf),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Option<Timeframe>, D::Error> {
            <Option<String> as serde::Deserialize>::deserialize(d)?
                .map(|word| super::of_word(&word))
                .transpose()
        }

        #[cfg(feature = "schema")]
        pub fn schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
            super::super::words_schema(&super::words(), true)
        }
    }
}

/// [`Adjustment`] as its wire word ([`adjustment_word`]).
pub mod adjustment_wire {
    use taji_types::Adjustment;

    #[cfg(feature = "schema")]
    pub fn schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let words: Vec<&str> = (crate::data_request::ADJUSTMENTS)
            .map(super::adjustment_word)
            .to_vec();
        super::words_schema(&words, false)
    }

    pub fn serialize<S: serde::Serializer>(a: &Adjustment, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(super::adjustment_word(*a))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Adjustment, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        super::adjustment_of_word(&word)
            .ok_or_else(|| serde::de::Error::custom(format!("no adjustment {word}")))
    }

    pub mod option {
        use taji_types::Adjustment;

        pub fn serialize<S: serde::Serializer>(
            a: &Option<Adjustment>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            match a {
                Some(a) => super::serialize(a, s),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Option<Adjustment>, D::Error> {
            <Option<String> as serde::Deserialize>::deserialize(d)?
                .map(|word| {
                    super::super::adjustment_of_word(&word)
                        .ok_or_else(|| serde::de::Error::custom(format!("no adjustment {word}")))
                })
                .transpose()
        }
    }
}

/// [`EquitySession`] as its wire word.
pub mod session_wire {
    use crate::capabilities::EquitySession;

    pub fn serialize<S: serde::Serializer>(e: &EquitySession, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(e.wire())
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<EquitySession, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        EquitySession::of_wire(&word)
            .ok_or_else(|| serde::de::Error::custom(format!("no session {word}")))
    }

    pub mod option {
        use crate::capabilities::EquitySession;

        pub fn serialize<S: serde::Serializer>(
            e: &Option<EquitySession>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            match e {
                Some(e) => s.serialize_str(e.wire()),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Option<EquitySession>, D::Error> {
            <Option<String> as serde::Deserialize>::deserialize(d)?
                .map(|word| {
                    EquitySession::of_wire(&word)
                        .ok_or_else(|| serde::de::Error::custom(format!("no session {word}")))
                })
                .transpose()
        }
    }
}

/// A dollar figure as a decimal string (`0.1` is `"0.1"`, `2` is `"2"`).
pub mod usd_string {
    use rust_decimal::Decimal;

    pub fn text(v: Decimal) -> String {
        v.normalize().to_string()
    }

    pub fn serialize<S: serde::Serializer>(v: &Decimal, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&text(*v))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Decimal, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        word.parse()
            .map_err(|_| serde::de::Error::custom(format!("no dollars {word}")))
    }

    pub mod option {
        use rust_decimal::Decimal;

        pub fn serialize<S: serde::Serializer>(
            v: &Option<Decimal>,
            s: S,
        ) -> Result<S::Ok, S::Error> {
            match v {
                Some(v) => s.serialize_str(&super::text(*v)),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Option<Decimal>, D::Error> {
            <Option<String> as serde::Deserialize>::deserialize(d)?
                .map(|word| {
                    word.parse()
                        .map_err(|_| serde::de::Error::custom(format!("no dollars {word}")))
                })
                .transpose()
        }
    }
}

/// Nanoseconds as a decimal string.
pub mod ns_string {
    pub fn serialize<S: serde::Serializer>(v: &i64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.to_string())
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        word.parse()
            .map_err(|_| serde::de::Error::custom(format!("no nanoseconds {word}")))
    }

    pub mod option {
        pub fn serialize<S: serde::Serializer>(v: &Option<i64>, s: S) -> Result<S::Ok, S::Error> {
            match v {
                Some(v) => s.serialize_str(&v.to_string()),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: serde::Deserializer<'de>>(
            d: D,
        ) -> Result<Option<i64>, D::Error> {
            <Option<String> as serde::Deserialize>::deserialize(d)?
                .map(|word| {
                    word.parse()
                        .map_err(|_| serde::de::Error::custom(format!("no nanoseconds {word}")))
                })
                .transpose()
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_one_leg_spread_is_priced_but_never_read_as_bars_or_quotes() {
        let one: Subject = format!("spread:sell:1:{OCC}").parse().unwrap();
        for product in [DataProduct::Bars, DataProduct::Quotes] {
            let why = takes(product, &one).unwrap_err();
            assert!(why.contains(&format!("option:{OCC}")), "{why}");
        }
    }

    #[test]
    fn each_product_takes_only_its_items() {
        use DataProduct::{
            Bars, Chains, Imbalance, Instrument, News, OptionFlow, Quotes, Search, Series, Trades,
        };
        let spread = format!("spread:buy:1:{OCC},sell:1:{OCC2}");
        let cases = [
            (Bars, "equity:AAPL", true),
            (Chains, "index:SPX", true),
            (Chains, "future:ESZ26", true),
            (Chains, "option:AAPL260925C00120000", false),
            (Chains, "continuous:ES.c.0", false),
            (Series, "series:GDP", true),
            (Bars, "series:GDP", false),
            (Series, "equity:AAPL", false),
            (Bars, spread.as_str(), true),
            (Quotes, spread.as_str(), true),
            (Trades, spread.as_str(), false),
            (OptionFlow, "equity:SPY", true),
            (OptionFlow, "index:SPX", true),
            (OptionFlow, "future:ESZ26", false),
            (OptionFlow, "option:SPY261218C00600000", false),
            (OptionFlow, spread.as_str(), false),
            (Trades, "continuous:ES.c.0", true),
            (Instrument, "continuous:ES.c.0", true),
            (News, "continuous:ES.c.0", false),
            (Instrument, "parent:ES.FUT", true),
            (Search, "parent:ES.FUT", true),
            (Imbalance, "parent:ES.FUT", true),
            (Bars, "parent:ES.FUT", false),
        ];
        for (product, item, taken) in cases {
            let item: Subject = item.parse().unwrap();
            let got = takes(product, &item);
            assert_eq!(got.is_ok(), taken, "{} {item}: {got:?}", product.wire());
            if let Err(why) = got {
                assert!(why.starts_with(&format!("{item}: ")), "{why}");
            }
        }
    }

    use super::*;
    use serde_json::json;

    const OCC: &str = "AAPL260925C00120000";
    const OCC2: &str = "AAPL260925C00130000";

    /// (the wire item, its `Display`, its class word, its key).
    fn spellings() -> Vec<(String, String, Option<&'static str>, String)> {
        let spread = format!("buy:1:{OCC},sell:2:{OCC2}");
        let t = |item: &str, shown: &str, class: Option<&'static str>, key: &str| {
            (item.to_string(), shown.to_string(), class, key.to_string())
        };
        vec![
            t("equity:AAPL", "equity:AAPL", Some("equity"), "AAPL"),
            t("equity:aapl", "equity:AAPL", Some("equity"), "AAPL"),
            t("equity:BRK.B", "equity:BRK.B", Some("equity"), "BRK.B"),
            t("index:SPX", "index:$SPX", Some("index"), "$SPX"),
            t("index:$SPX", "index:$SPX", Some("index"), "$SPX"),
            t("index:$SPX.X", "index:$SPX", Some("index"), "$SPX"),
            t("index:SPX.X", "index:$SPX", Some("index"), "$SPX"),
            t("future:ESZ26", "future:ESZ26", Some("future"), "ESZ26"),
            t(
                "option:AAPL260925C00120000",
                "option:AAPL260925C00120000",
                Some("option"),
                OCC,
            ),
            t(
                "option:aapl260925c00120000",
                "option:AAPL260925C00120000",
                Some("option"),
                OCC,
            ),
            t(
                "option:SPXW  260925P05000000",
                "option:SPXW260925P05000000",
                Some("option"),
                "SPXW260925P05000000",
            ),
            t(
                "option:AAPL 261218C300",
                "option:AAPL261218C00300000",
                Some("option"),
                "AAPL261218C00300000",
            ),
            t(
                "future_option:NQZ26 C30750",
                "future_option:NQZ26 C30750",
                Some("future_option"),
                "NQZ26 C30750",
            ),
            t(
                "crypto:btc/usd",
                "crypto:BTC/USD",
                Some("crypto"),
                "BTC/USD",
            ),
            t("forex:eur/usd", "forex:EUR/USD", Some("forex"), "EUR/USD"),
            t(
                "continuous:ES.c.0",
                "continuous:ES.c.0",
                Some("future"),
                "ES.c.0",
            ),
            t("continuous:@ES", "continuous:@ES", Some("future"), "@ES"),
            t("continuous:ES1!", "continuous:ES1!", Some("future"), "ES1!"),
            t("parent:ES.FUT", "parent:ES.FUT", Some("future"), "ES.FUT"),
            t("parent:es.fut", "parent:ES.FUT", Some("future"), "ES.FUT"),
            t("series:GDP", "series:GDP", None, "GDP"),
            t(
                "series:gdp_Real-1.x",
                "series:gdp_Real-1.x",
                None,
                "gdp_Real-1.x",
            ),
            t(
                &format!("spread:{spread}"),
                &format!("spread:{spread}"),
                Some("option"),
                &spread,
            ),
            t(
                &format!("SPREAD:BUY:1:{OCC},Sell:2:{OCC2}"),
                &format!("spread:{spread}"),
                Some("option"),
                &spread,
            ),
            t(
                &format!("spread:sell:1:{OCC}"),
                &format!("spread:sell:1:{OCC}"),
                Some("option"),
                &format!("sell:1:{OCC}"),
            ),
        ]
    }

    #[test]
    fn every_spelling_the_wire_takes_parses_with_its_kind() {
        for (item, shown, class, key) in spellings() {
            let subject: Subject = item.parse().unwrap_or_else(|e| panic!("{item}: {e}"));
            assert_eq!(subject.to_string(), shown, "{item}");
            assert_eq!(subject.class().map(InstrumentClass::wire), class, "{item}");
            assert_eq!(subject.key(), key, "{item}");
        }
    }

    #[test]
    fn display_parses_back_to_the_same_item() {
        for (item, ..) in spellings() {
            let subject: Subject = item.parse().unwrap();
            assert_eq!(
                subject.to_string().parse::<Subject>().unwrap(),
                subject,
                "{item}"
            );
            assert_eq!(parse_symbols(&subject.to_string()).unwrap(), vec![subject]);
        }
    }

    #[test]
    fn the_parts_are_the_instruments() {
        let Subject::Instrument(Instrument::Option {
            root,
            expiry,
            strike,
            right,
        }) = "option:AAPL 261218C300".parse().unwrap()
        else {
            panic!("not an option");
        };
        assert_eq!(root, "AAPL");
        assert_eq!(expiry, jiff::civil::date(2026, 12, 18));
        assert_eq!(strike, Decimal::from(300));
        assert_eq!(right, crate::intent::OptionRight::Call);
        assert_eq!(
            "future:MNQZ26".parse::<Subject>().unwrap(),
            Subject::Instrument(Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12
            })
        );
    }

    #[test]
    fn a_mixed_list_keeps_order_and_a_spread_takes_its_legs() {
        let raw = format!(
            "equity:AAPL,index:SPX,spread:buy:1:{OCC},sell:1:{OCC2},equity:MSFT,equity:aapl,continuous:ES.c.0"
        );
        let subjects = parse_symbols(&raw).unwrap();
        let shown: Vec<String> = subjects.iter().map(ToString::to_string).collect();
        assert_eq!(
            shown,
            [
                "equity:AAPL",
                "index:$SPX",
                &format!("spread:buy:1:{OCC},sell:1:{OCC2}"),
                "equity:MSFT",
                "continuous:ES.c.0",
            ]
        );
        assert!(matches!(&subjects[2], Subject::Spread(legs) if legs.len() == 2));
        assert_eq!(parse_symbols(&shown.join(",")).unwrap(), subjects);
    }

    #[test]
    fn a_kind_is_never_read_off_the_spelling() {
        let rejected = [
            ("AAPL", "equity:AAPL"),
            ("$SPX", "equity:$SPX"),
            ("ESZ26", "equity:ESZ26"),
            ("equity:$SPX", "index:"),
            ("future:@ES", "continuous:"),
            ("future:ES.c.0", "continuous:"),
            ("future:ESZ6", "future:ESZ26"),
        ];
        for (raw, names) in rejected {
            let why = parse_symbols(raw).unwrap_err();
            assert!(why.contains(names), "{raw}: {why}");
        }
    }

    #[test]
    fn a_pair_of_two_currencies_is_forex_not_crypto() {
        let why = parse_symbols("crypto:EUR/USD").unwrap_err();
        assert!(why.contains("forex:"), "{why}");
        assert!(parse_symbols("crypto:XAU/USD,crypto:BTC/EUR").is_ok());
    }

    #[test]
    fn a_parent_is_a_root_dot_fut() {
        for raw in [
            "parent:ES",
            "parent:.FUT",
            "parent:E S.FUT",
            "parent:ES.FUTURE",
        ] {
            let why = parse_symbols(raw).unwrap_err();
            assert!(why.contains("parent:ES.FUT"), "{raw}: {why}");
        }
        assert_eq!(
            "parent:es.fut".parse::<Subject>().unwrap(),
            Subject::Parent { root: "ES".into() }
        );
    }

    #[test]
    fn a_series_id_is_word_characters() {
        for raw in ["series:G DP", "series:GD$P", "series:A/B", "series:é"] {
            assert!(parse_symbols(raw).is_err(), "{raw} parsed");
        }
    }

    #[test]
    fn an_unknown_kind_lists_the_kinds() {
        let why = parse_symbols("stock:AAPL").unwrap_err();
        for kind in [
            "equity",
            "index",
            "future",
            "option",
            "crypto",
            "future_option",
            "forex",
            "continuous",
            "parent",
            "spread",
            "series",
        ] {
            assert!(why.contains(kind), "{kind} missing from {why}");
        }
    }

    #[test]
    fn each_malformed_item_is_refused() {
        let spread = |n: usize| {
            let legs: Vec<String> = (0..n)
                .map(|i| format!("buy:1:AAPL260925C{:08}", 120_000 + i * 1000))
                .collect();
            format!("spread:{}", legs.join(","))
        };
        let refused = [
            "",
            "equity:AAPL,,equity:MSFT",
            "equity:",
            "equity:AA PL",
            "index:",
            "future:AAPL",
            "future:ESZ26 C6500",
            "option:AAPL",
            "option:ESZ26",
            "future_option:ESZ26",
            "crypto:BTC",
            "forex:BTC/USD",
            "forex:EUR/XXX",
            "continuous:AAPL",
            "continuous:ESZ26",
            "spread:buy:1:AAPL",
            "spread:buy:0:AAPL260925C00120000,sell:1:AAPL260925C00130000",
            "spread:hold:1:AAPL260925C00120000,sell:1:AAPL260925C00130000",
            &spread(5),
        ];
        for raw in refused {
            assert!(parse_symbols(raw).is_err(), "{raw} parsed");
        }
        assert_eq!(parse_symbols(&spread(1)).unwrap().len(), 1);
        assert_eq!(parse_symbols(&spread(4)).unwrap().len(), 1);
    }

    #[test]
    fn an_orphan_leg_is_refused() {
        for raw in [
            format!("buy:1:{OCC}"),
            format!("equity:AAPL,sell:1:{OCC}"),
            format!("spread:buy:1:{OCC},sell:1:{OCC2},equity:AAPL,buy:1:{OCC}"),
        ] {
            let why = parse_symbols(&raw).unwrap_err();
            assert!(why.contains("leg"), "{raw}: {why}");
        }
        assert!("sell:1:AAPL260925C00120000".parse::<Subject>().is_err());
    }

    fn provider_error(provider: ProviderId) -> [ReadError; 5] {
        let reason = "r".to_string();
        [
            ReadError::NotLinked {
                provider,
                reason: reason.clone(),
            },
            ReadError::VaultLocked {
                provider,
                reason: reason.clone(),
            },
            ReadError::FetchFirst {
                provider,
                from: 0,
                to: 60,
                gaps: Vec::new(),
                quote_usd: None,
                reason: reason.clone(),
            },
            ReadError::RateLimited {
                tried: Vec::new(),
                provider,
                rest_after: Some(1_790_000_060),
                reason: reason.clone(),
            },
            ReadError::Vendor {
                tried: Vec::new(),
                provider,
                reason,
            },
        ]
    }

    #[test]
    fn each_refusal_has_its_status() {
        let reason = || "r".to_string();
        let p = ProviderId::register("alpaca").expect("a provider id");
        let cases = [
            (ReadError::BadAsk { reason: reason() }, 400),
            (
                ReadError::NotLinked {
                    provider: p,
                    reason: reason(),
                },
                422,
            ),
            (
                ReadError::VaultLocked {
                    provider: p,
                    reason: reason(),
                },
                409,
            ),
            (
                ReadError::NotListed {
                    tried: Vec::new(),
                    symbol: "ZZZZ".into(),
                    reason: reason(),
                },
                404,
            ),
            (
                ReadError::NotServed {
                    tried: Vec::new(),
                    product: DataProduct::Bars,
                    class: Some(InstrumentClass::Forex),
                    skipped: Vec::new(),
                    reason: reason(),
                },
                501,
            ),
            (
                ReadError::FetchFirst {
                    provider: p,
                    from: 0,
                    to: 60,
                    gaps: Vec::new(),
                    quote_usd: None,
                    reason: reason(),
                },
                409,
            ),
            (
                ReadError::Budget {
                    provider: None,
                    spent_usd: Decimal::ONE,
                    budget_usd: Decimal::TWO,
                    quote_usd: Decimal::from(3),
                    reason: reason(),
                },
                402,
            ),
            (ReadError::CursorExpired { reason: reason() }, 410),
            (ReadError::Unknowable { reason: reason() }, 500),
            (
                ReadError::NoReplay {
                    provider: p,
                    reason: reason(),
                },
                422,
            ),
            (
                ReadError::RateLimited {
                    tried: Vec::new(),
                    provider: p,
                    rest_after: None,
                    reason: reason(),
                },
                429,
            ),
            (
                ReadError::Vendor {
                    tried: Vec::new(),
                    provider: p,
                    reason: reason(),
                },
                502,
            ),
            (
                ReadError::Timeout {
                    after_s: 60,
                    reason: reason(),
                },
                504,
            ),
        ];
        for (error, status) in cases {
            assert_eq!(error.status(), status, "{error:?}");
            assert_eq!(
                serde_json::to_value(&error).unwrap()["error"],
                error.code(),
                "{error:?}"
            );
        }
    }

    #[test]
    fn enums_ride_as_their_wire_words() {
        let part = Part {
            tried: Vec::new(),
            symbol: Some("equity:SPY".parse().unwrap()),
            class: Some(InstrumentClass::Equity),
            provider: Some(ProviderId::register("alpaca").expect("a provider id")),
            source: Source::Store,
            fetched_at_utc: None,
            through_utc: None,
            count: 0,
            clamped: false,
            rows: Rows::Native(Vec::new()),
            error: None,
            cost_usd: None,
            segments: Vec::new(),
        };
        let text = serde_json::to_string(&part).unwrap();
        assert!(
            text.contains(r#""class":"equity","provider":"alpaca""#),
            "{text}"
        );
        let missing = Missing {
            product: DataProduct::Bars,
            symbol: "equity:SPY".parse().unwrap(),
            timeframe: Some(Timeframe::Daily),
            error: ReadError::BadAsk { reason: "r".into() },
        };
        let text = serde_json::to_string(&missing).unwrap();
        assert!(text.contains(r#""timeframe":"D""#), "{text}");
        let robinhood = serde_json::to_value(ReadError::Vendor {
            tried: Vec::new(),
            provider: ProviderId::register("robinhood-agentic").expect("a provider id"),
            reason: "r".into(),
        })
        .unwrap();
        assert_eq!(
            robinhood,
            json!({"error": "vendor", "provider": "robinhood-agentic", "reason": "r"})
        );
    }

    fn round_trips<T>(value: &T)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let json = serde_json::to_value(value).unwrap();
        let back: T = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(&back, value, "{json}");
    }

    fn quote() -> QuoteTick {
        QuoteTick {
            volume: None,
            day: None,
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider: ProviderId::register("alpaca").expect("a provider id"),
            bid_price: Some(Decimal::new(50_020, 2)),
            ask_price: None,
            bid_size: Some(Decimal::new(3, 0)),
            ask_size: None,
            ts_event: Some(59_123_456_789),
            ts_init: 60_000_000_000,
            delayed: Some(false),
            halted: Some(true),
            session: Some("24h".into()),
        }
    }

    fn trade() -> TradeTick {
        TradeTick {
            symbol: "SPY".into(),
            class: InstrumentClass::Equity,
            provider: ProviderId::register("alpaca").expect("a provider id"),
            price: Decimal::new(50_025, 2),
            size: None,
            exchange: None,
            conditions: vec!["@".into()],
            ts_event: None,
            ts_init: 60_000_000_000,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }
    }

    /// A taped second of prints rides its batch: a quiet second's prices
    /// null, its volumes zero.
    #[test]
    fn taped_prints_ride_their_batch() {
        use arrow::array::{Array, AsArray};
        let busy = TapedPrints {
            symbol: "SPY".into(),
            ts_init: 60_000_000_000,
            open: Some(Decimal::new(50_025, 2)),
            high: Some(Decimal::new(50_030, 2)),
            low: Some(Decimal::new(50_020, 2)),
            close: Some(Decimal::new(50_021, 2)),
            volume: Decimal::from(9),
            buy_volume: Decimal::from(5),
            sell_volume: Decimal::from(3),
            trades: 4,
        };
        let quiet = TapedPrints {
            symbol: "SPY".into(),
            ts_init: 61_000_000_000,
            ..TapedPrints::default()
        };
        let batch = trades_tape_batch(&[busy, quiet]);
        assert_eq!(batch.schema(), trades_tape_schema());
        let dec = |name: &str, i| dec_at(batch[name].as_any().downcast_ref().unwrap(), i);
        assert_eq!(dec("open", 0), Some(Decimal::new(50_025, 2)));
        assert_eq!(dec("sell_volume", 0), Some(Decimal::from(3)));
        assert!(batch["close"].is_null(1));
        assert_eq!(dec("volume", 1), Some(Decimal::ZERO));
        let trades = batch["trades"].as_primitive::<arrow::datatypes::Int64Type>();
        assert_eq!((trades.value(0), trades.value(1)), (4, 0));
    }

    /// A trades span's ticks read back off their batch: `ts_event` null
    /// where undated, the conditions a list.
    #[test]
    fn trades_ride_their_batch() {
        use arrow::array::{Array, AsArray};
        let dated = TradeTick {
            ts_event: Some(59_000_000_000),
            size: Some(Decimal::new(3, 0)),
            conditions: Vec::new(),
            aggressor: Some(Aggressor::Sell),
            off_exchange: Some(true),
            side: Some(crate::side::TradeSide {
                sign: 1,
                by: crate::side::SideBy::Stated,
            }),
            ..trade()
        };
        let batch = trades_batch(&[trade(), dated]);
        assert_eq!(batch.schema(), trades_schema());
        let events = batch.column_by_name("ts_event").unwrap();
        assert!(events.is_null(0));
        assert_eq!(
            events
                .as_primitive::<arrow::datatypes::Int64Type>()
                .value(1),
            59_000_000_000
        );
        let codes = batch.column_by_name("conditions").unwrap().as_list::<i32>();
        assert_eq!(codes.value(0).as_string::<i32>().value(0), "@");
        assert_eq!(codes.value(1).len(), 0);
        let prices = batch.column_by_name("price").unwrap();
        assert_eq!(
            dec_at(prices.as_any().downcast_ref().unwrap(), 0),
            Some(Decimal::new(50_025, 2))
        );
        let sides = batch
            .column_by_name("aggressor")
            .unwrap()
            .as_string::<i32>();
        assert!(sides.is_null(0));
        assert_eq!(sides.value(1), "sell");
        let side = batch.column_by_name("side").unwrap();
        assert!(side.is_null(0));
        assert_eq!(
            side.as_primitive::<arrow::datatypes::Int64Type>().value(1),
            1
        );
        let by = batch.column_by_name("side_by").unwrap().as_string::<i32>();
        assert!(by.is_null(0));
        assert_eq!(by.value(1), "stated");
        let off = batch.column_by_name("off_exchange").unwrap().as_boolean();
        assert!(off.is_null(0));
        assert!(off.value(1));
        let back = decode_ipc(&encode_ipc(&batch)).unwrap();
        assert_eq!(back, batch);
    }

    #[test]
    fn rows_round_trip_each_variant() {
        let rows = [
            Rows::Native(vec![json!({"ts_utc": 60, "headline": "h"})]),
            Rows::Native(Vec::new()),
        ];
        for rows in &rows {
            round_trips(rows);
        }
    }

    /// A batch is the hub's alone: it never prints.
    #[test]
    fn a_batch_never_prints() {
        let batch = RecordBatch::new_empty(bars_schema());
        assert!(serde_json::to_value(Rows::Batch(batch)).is_err());
    }

    /// Bars read back off their batch exactly, `vwap` too, `meta` in its
    /// metadata; a close past the column's range or a negative volume
    /// refuses the batch naming its bar.
    #[test]
    fn bars_round_trip_their_batch() {
        let dec = |s: &str| s.parse::<Decimal>().unwrap();
        let bars = [
            OHLCV {
                time: 1_704_292_200,
                open: dec("186"),
                high: dec("187.1234567891"),
                low: dec("185"),
                close: dec("186.5"),
                volume: dec("100"),
                vwap: Some(dec("186.25")),
                trade_count: Some(dec("534")),
                up_volume: Some(dec("60")),
                down_volume: Some(dec("40")),
            },
            OHLCV {
                time: 1_704_292_260,
                open: dec("0.1"),
                high: dec("0.3"),
                low: dec("0.1"),
                close: dec("0.2"),
                volume: dec("0.5"),
                vwap: None,
                ..OHLCV::default()
            },
        ];
        let meta = BarsMeta {
            symbol: "AAPL".into(),
            provider: Some(ProviderId::register("alpaca").expect("a provider id")),
            timeframe: Timeframe::OneMinute,
            adjustment: Some("split-spinoff".into()),
            dataset_id: None,
        };
        let batch = bars_part_batch(&meta, &bars, &[1_704_292_260, 1_704_292_320]).unwrap();
        assert_eq!(ohlcv(&batch), bars);
        assert_eq!(knowable(&batch), vec![1_704_292_260, 1_704_292_320]);
        assert_eq!(meta::of(&batch, meta::TIMEFRAME), Some("1m"));
        assert_eq!(meta::of(&batch, meta::ADJUSTMENT), Some("split-spinoff"));
        assert_eq!(meta::of(&batch, meta::DATASET_ID), None);
        let wide = OHLCV {
            close: Decimal::from(10u64.pow(19)),
            ..bars[0]
        };
        assert_eq!(
            bars_part_batch(&meta, &[wide], &[0]).err().as_deref(),
            Some("AAPL's bar at 2024-01-03T14:30:00Z: its close is no price")
        );
        let negative = OHLCV {
            volume: -Decimal::ONE,
            ..bars[0]
        };
        assert_eq!(
            bars_part_batch(&meta, &[negative], &[0]).err().as_deref(),
            Some("AAPL's bar at 2024-01-03T14:30:00Z: its volume is no volume")
        );
        assert_eq!(
            bars_part_batch(&meta, &[], &[]).map(|b| b.num_rows()),
            Ok(0)
        );
    }

    /// The stream batch is the part batch's rows with a provider and `closed`
    /// each, and refuses what the part batch refuses, in its words.
    #[test]
    fn a_stream_batch_is_the_parts_columns_and_closed() {
        let dec = |s: &str| s.parse::<Decimal>().unwrap();
        let bar = OHLCV {
            time: 1_704_292_260,
            open: dec("0.1"),
            high: dec("0.3"),
            low: dec("0.1"),
            close: dec("0.2"),
            volume: dec("0.5"),
            vwap: None,
            ..OHLCV::default()
        };
        let meta = BarsMeta {
            symbol: "AAPL".into(),
            provider: None,
            timeframe: Timeframe::OneMinute,
            adjustment: Some("raw".into()),
            dataset_id: None,
        };
        let rows = [
            (
                bar,
                7,
                true,
                Some(ProviderId::register("alpaca").expect("a provider id")),
            ),
            (bar, 8, false, None),
        ];
        let batch = bars_stream_batch(&meta, &rows).unwrap();
        assert_eq!(batch.schema().fields(), bars_stream_schema().fields());
        assert_eq!(meta::of(&batch, meta::ADJUSTMENT), Some("raw"));
        assert_eq!(knowable(&batch), vec![7, 8]);
        let provider = batch.column_by_name("provider").unwrap();
        let provider = provider
            .as_any()
            .downcast_ref::<arrow::array::StringArray>()
            .unwrap();
        assert_eq!(
            (provider.value(0), arrow::array::Array::is_null(provider, 1)),
            ("alpaca", true)
        );
        let negative = OHLCV {
            volume: -Decimal::ONE,
            ..bar
        };
        assert_eq!(
            bars_stream_batch(&meta, &[(negative, 0, true, None)]).err(),
            bars_part_batch(&meta, &[negative], &[0]).err()
        );
    }

    /// A quote row reads back off its batch.
    #[test]
    fn a_quote_row_round_trips_its_batch() {
        let row = QuoteRow::of_ticks(
            "SPY",
            Some(ProviderId::register("alpaca").expect("a provider id")),
            Some(&quote()),
            Some(&trade()),
        );
        // The book's own instant, though the trade was taken later; the trade
        // states no `ts_event`, so no `last_ts`.
        assert_eq!(
            (row.ts, row.book_ts, row.last_ts),
            (59_123_456, Some(59_123_456), None)
        );
        // An undated book's row is dated when it was taken; its `book_ts`
        // stays null, its age unknown.
        let undated = QuoteTick {
            ts_event: None,
            ..quote()
        };
        let undated = QuoteRow::of_ticks("SPY", None, Some(&undated), None);
        assert_eq!((undated.ts, undated.book_ts), (60_000_000, None));
        assert_eq!(row.ts_init, 60_000_000_000);
        assert_eq!(
            (row.halted, row.session.as_deref()),
            (Some(true), Some("24h"))
        );
        let dated = TradeTick {
            ts_event: Some(59_900_000_000),
            ..trade()
        };
        let dated = QuoteRow::of_ticks(
            "SPY",
            Some(ProviderId::register("alpaca").expect("a provider id")),
            None,
            Some(&dated),
        );
        assert_eq!((dated.ts, dated.last_ts), (59_900_000, Some(59_900_000)));
        assert_eq!(
            (row.last_exchange.as_deref(), row.last_conditions.as_slice()),
            (None, ["@".to_string()].as_slice())
        );
        let batch = quotes_batch(std::slice::from_ref(&row));
        assert_eq!(QuoteRow::of(&batch, 0), Some(row));
        assert_eq!(QuoteRow::of(&batch, 1), None);
    }

    #[test]
    fn inputs_and_refusals_round_trip() {
        let g = Get {
            timeframe: Some(Timeframe::OneMinute),
            limit: Some(5_000),
            from: Some(1_704_153_600),
            ..Get::new(
                DataProduct::Bars,
                parse_symbols("equity:AAPL,index:SPX,future:ESZ26").unwrap(),
                1_704_240_000,
            )
        };
        round_trips(&g);
        assert_eq!(serde_json::to_value(&g).unwrap()["timeframe"], json!("1m"));
        assert_eq!(
            serde_json::to_value(&g).unwrap()["symbols"],
            json!(["equity:AAPL", "index:$SPX", "future:ESZ26"])
        );
        let mut bare = serde_json::to_value(&g).unwrap();
        bare["symbols"] = json!(["AAPL"]);
        let why = serde_json::from_value::<Get>(bare).unwrap_err().to_string();
        assert!(why.contains("equity:AAPL"), "{why}");
        round_trips(&Get::new(DataProduct::Search, Vec::new(), 1_704_240_000));
        round_trips(&Policy {
            provider: Some(ProviderId::register("tradestation").expect("a provider id")),
            prefer: Some(ProviderId::register("robinhood-agentic").expect("a provider id")),
            buy: true,
            dry_run: true,
            ..Policy::default()
        });
        round_trips(&Policy::default());
        assert_eq!(
            serde_json::to_value(Policy {
                prefer: Some(ProviderId::register("alpaca").expect("a provider id")),
                ..Policy::default()
            })
            .unwrap()["prefer"],
            json!("alpaca")
        );
        round_trips(&StreamAsk {
            product: DataProduct::Bars,
            symbols: parse_symbols("continuous:ES.c.0").unwrap(),
            timeframe: Some(Timeframe::FiveMinute),
            since_utc: Some(1_704_153_600),
            session: Some(EquitySession::H24),
            words: BTreeMap::new(),
        });
        let mut refusals = vec![
            ReadError::BadAsk { reason: "r".into() },
            ReadError::NotListed {
                tried: Vec::new(),
                symbol: "ZZZZ".into(),
                reason: "r".into(),
            },
            ReadError::NotServed {
                tried: Vec::new(),
                product: DataProduct::Bars,
                class: Some(InstrumentClass::FutureOption),
                skipped: vec![Skipped {
                    provider: ProviderId::register("databento").expect("a provider id"),
                    reason: "no plan".into(),
                    continuous: false,
                }],
                reason: "databento: no plan".into(),
            },
            ReadError::Budget {
                provider: None,
                spent_usd: Decimal::ONE,
                budget_usd: Decimal::TWO,
                quote_usd: Decimal::from(3),
                reason: "r".into(),
            },
            ReadError::CursorExpired { reason: "r".into() },
            ReadError::NoReplay {
                provider: ProviderId::register("schwab").expect("a provider id"),
                reason: "r".into(),
            },
        ];
        refusals.extend(provider_error(
            ProviderId::register("ibkr").expect("a provider id"),
        ));
        for refusal in &refusals {
            round_trips(refusal);
        }
    }

    /// A bars batch, cursor metadata and a null vwap included, comes back from
    /// its IPC stream as it went.
    #[test]
    fn a_bars_batch_round_trips_its_ipc_stream() {
        use arrow::array::{ArrayRef, StringArray, TimestampMicrosecondArray};
        let utc = |v: Vec<i64>| -> ArrayRef {
            Arc::new(TimestampMicrosecondArray::from(v).with_timezone("UTC"))
        };
        let prices = |v: [i64; 2]| -> ArrayRef {
            Arc::new(dec_array(v.map(|cents| Some(Decimal::new(cents, 2)))))
        };
        let schema = bars_schema()
            .as_ref()
            .clone()
            .with_metadata(std::collections::HashMap::from([(
                "cursor".to_string(),
                "abc".to_string(),
            )]));
        let batch = RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(StringArray::from(vec!["AAPL", "AAPL"])),
                Arc::new(StringArray::from(vec![Some("alpaca"), None])),
                utc(vec![0, 60_000_000]),
                utc(vec![60_000_000, 120_000_000]),
                prices([100, 200]),
                prices([150, 250]),
                prices([50, 150]),
                prices([125, 225]),
                Arc::new(count_array([Some(10), Some(20)])),
                Arc::new(dec_array([Some(Decimal::new(11, 1)), None])),
                Arc::new(count_array([Some(534), None])),
                Arc::new(count_array([Some(6), Some(8)])),
                Arc::new(dec_array([None, Some(Decimal::new(25, 1))])),
            ],
        )
        .expect("the bars schema's columns");
        let back = decode_ipc(&encode_ipc(&batch)).expect("a stream");
        assert_eq!(back, batch);
        assert_eq!(back.schema().metadata()["cursor"], "abc");
    }

    /// Each schema's columns: (name, type, nullable).
    fn columns(schema: &SchemaRef) -> Vec<(String, DataType, bool)> {
        schema
            .fields()
            .iter()
            .map(|f| (f.name().clone(), f.data_type().clone(), f.is_nullable()))
            .collect()
    }

    fn col(name: &str, t: &DataType, nullable: bool) -> (String, DataType, bool) {
        (name.to_string(), t.clone(), nullable)
    }

    #[test]
    fn bars_and_quotes_are_decimal_prices_volumes_and_sizes() {
        let utc = DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()));
        let s = DataType::Utf8;
        let list_of_text = DataType::List(Arc::new(Field::new_list_field(s.clone(), true)));
        assert_eq!(
            columns(&bars_schema()),
            [
                col("symbol", &s, false),
                col("provider", &s, true),
                col("start_dt", &utc, false),
                col("knowable", &utc, false),
                col("open", &DEC, false),
                col("high", &DEC, false),
                col("low", &DEC, false),
                col("close", &DEC, false),
                col("volume", &DEC, false),
                col("vwap", &DEC, true),
                col("trade_count", &DEC, true),
                col("up_volume", &DEC, true),
                col("down_volume", &DEC, true),
            ]
        );
        assert_eq!(
            columns(&quotes_schema()),
            [
                col("symbol", &s, false),
                col("ts", &utc, false),
                col("ts_init", &DataType::Int64, false),
                col("provider", &s, true),
                col("delayed", &DataType::Boolean, true),
                col("delay_s", &DataType::Int32, true),
                col("halted", &DataType::Boolean, true),
                col("session", &s, true),
                col("bid", &DEC, true),
                col("ask", &DEC, true),
                col("last", &DEC, true),
                col("bid_size", &DEC, true),
                col("ask_size", &DEC, true),
                col("book_ts", &utc, true),
                col("last_ts", &utc, true),
                col("last_exchange", &s, true),
                col("last_conditions", &list_of_text, false),
                col("volume", &DEC, true),
                col("prev_close", &DEC, true),
                col("change", &DEC, true),
                col("change_pct", &DEC, true),
                col("session_close", &DEC, true),
                col("session_change", &DEC, true),
                col("session_change_pct", &DEC, true),
                col("market_session", &s, true),
                col("next_session", &s, true),
                col("next_at", &utc, true),
                col("computed", &list_of_text, false),
            ]
        );
    }

    /// The day a quote states rides its row, nothing `computed` yet; the names
    /// the kernel adds survive the batch.
    #[test]
    fn a_quotes_stated_day_folds_into_its_row() {
        let day = StatedDay {
            prev_close: Some(Decimal::from(100)),
            change: Some(Decimal::from(2)),
            change_pct: Some(Decimal::from(2)),
        };
        let q = QuoteTick {
            day: Some(day),
            ..quote()
        };
        round_trips(&q);
        for name in ["prev_close", "change", "change_pct"] {
            assert!(q.filled().contains(&name), "{name}");
            assert!(!quote().filled().contains(&name), "{name}");
        }
        let mut row = QuoteRow::of_ticks("SPY", None, Some(&q), None);
        assert_eq!(
            (row.prev_close, row.change, row.change_pct),
            (day.prev_close, day.change, day.change_pct)
        );
        assert!(row.computed.is_empty());
        row.computed = vec!["session_close".into(), "session_change".into()];
        let plain = QuoteRow::of_ticks("SPY", None, Some(&quote()), None);
        assert_eq!(plain.prev_close, None);
        let batch = quotes_batch(&[row.clone(), plain.clone()]);
        assert_eq!(QuoteRow::of(&batch, 0), Some(row));
        assert_eq!(QuoteRow::of(&batch, 1), Some(plain));
    }

    /// A symbol with no book (an index) still carries its stated day, its row
    /// dated by its trade; where no figure is stated no quote is made up.
    #[test]
    fn a_stated_day_needs_no_book() {
        let of = (
            "SPX",
            InstrumentClass::Index,
            ProviderId::register("alpaca").expect("a provider id"),
        );
        let stated = [Some(Decimal::from(100)), None, None];
        let q = QuoteTick::with_day(None, of, stated, 60_000_000_000, Some(false));
        let q = q.expect("a quote of no book");
        assert_eq!((q.bid_price, q.ask_price), (None, None));
        assert_eq!(q.day.and_then(|day| day.prev_close), stated[0]);
        let printed = TradeTick {
            ts_event: Some(59_900_000_000),
            ..trade()
        };
        let row = QuoteRow::of_ticks("SPX", None, Some(&q), Some(&printed));
        assert_eq!(
            (row.ts, row.book_ts, row.prev_close),
            (59_900_000, None, stated[0])
        );
        let with = |book: Option<QuoteTick>, day| QuoteTick::with_day(book, of, day, 1, None);
        assert_eq!(with(None, [None; 3]), None);
        assert_eq!(with(Some(quote()), [None; 3]), Some(quote()));
        let booked = with(Some(quote()), stated).expect("the quote");
        assert_eq!((booked.bid_price, booked.day), (quote().bid_price, q.day));
    }

    /// A quote's day volume rides its row and survives the batch; one that states none is null.
    #[test]
    fn a_quotes_day_volume_folds_into_its_row() {
        let mut q = quote();
        q.volume = Some(Decimal::new(1_234_567, 0));
        assert!(q.filled().contains(&"volume"));
        let row = QuoteRow::of_ticks("SPY", None, Some(&q), None);
        assert_eq!(row.volume, Some(Decimal::new(1_234_567, 0)));
        let back = QuoteRow::of(&quotes_batch(&[row]), 0).expect("a quotes row");
        assert_eq!(back.volume, Some(Decimal::new(1_234_567, 0)));
        assert_eq!(
            QuoteRow::of_ticks("SPY", None, Some(&quote()), None).volume,
            None
        );
    }

    /// A delayed row carries the kernel's seconds late, a live row none, and a
    /// row read back keeps them.
    #[test]
    fn a_delayed_row_says_how_late() {
        let row = |delayed| QuoteRow {
            symbol: "ESZ26".into(),
            delayed: Some(delayed),
            last: Some(Decimal::ONE),
            ..QuoteRow::default()
        };
        let batch = with_delay(quotes_batch(&[row(true), row(false)]), Some(600));
        let read = |i| QuoteRow::of(&batch, i).expect("a quotes row").delay_s;
        assert_eq!((read(0), read(1)), (Some(600), None));
        let print = |delayed| TradeTick {
            symbol: "ESZ26".into(),
            class: InstrumentClass::Future,
            provider: ProviderId::register("yahoo").expect("a provider id"),
            price: Decimal::ONE,
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: None,
            ts_init: 1,
            delayed: Some(delayed),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        };
        let prints = with_delay(trades_batch(&[print(true), print(false)]), Some(600));
        let late = prints["delay_s"]
            .as_any()
            .downcast_ref::<arrow::array::Int32Array>()
            .expect("Int32");
        assert_eq!(late.iter().collect::<Vec<_>>(), [Some(600), None]);
    }

    /// Every product's fill vocabulary names an optional column of its wire
    /// rows: a nullable or list column of its schema, a print's of its JSON.
    #[test]
    fn each_fill_names_an_optional_column() {
        let optional = |schema: SchemaRef, name: &str| {
            schema
                .field_with_name(name)
                .is_ok_and(|f| f.is_nullable() || matches!(f.data_type(), DataType::List(_)))
        };
        for (schema, fills) in [
            (bars_schema(), BAR_FILLS),
            (quotes_schema(), QUOTE_FILLS),
            (chains_schema(), crate::chain::CHAIN_FILLS),
        ] {
            for name in fills {
                assert!(optional(schema.clone(), name), "{name}");
            }
        }
        let print = serde_json::to_value(TradeTick {
            symbol: "X".into(),
            class: InstrumentClass::Equity,
            provider: ProviderId::register("alpaca").expect("a provider id"),
            price: Decimal::ONE,
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: None,
            ts_init: 1,
            delayed: None,
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        })
        .unwrap();
        for name in TRADE_FILLS {
            assert!(
                print
                    .get(name)
                    .is_some_and(|v| v.is_null() || v == &json!([])),
                "{name}"
            );
        }
        for name in OPTION_FLOW_FILLS {
            assert!(
                optional(crate::reference::option_flow::schema(), name),
                "{name}"
            );
        }
        assert_eq!(
            crate::reference::depth::FILLS,
            [
                "side",
                "price",
                "size",
                "count",
                "peak",
                "step",
                "suspect",
                "largest",
                "oldest",
                "refilled",
                "confirmed",
                "feed",
                "venues",
                "missing"
            ]
        );
    }

    #[test]
    fn chains_carry_every_chain_row_column() {
        let rungs = ticks_type();
        let utc = DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()));
        let s = DataType::Utf8;
        let mut fields = vec![
            col("contract", &s, false),
            col("root", &s, false),
            col("expiry", &DataType::Date32, false),
            col("strike", &DEC, false),
            col("right", &s, false),
            col("listed", &DataType::Boolean, false),
            col("tradable", &DataType::Boolean, true),
            col("ts", &utc, true),
            col("last_ts", &utc, true),
            col("ticks", &rungs, true),
            col("spread_ticks", &rungs, true),
            col("last_trade_at", &utc, true),
            col("first_notice", &DataType::Date32, true),
            col("settlement", &s, true),
            col("style", &s, true),
            col("expiry_type", &s, true),
            col("qty_step", &DEC, true),
            col("min_qty", &DEC, true),
        ];
        for name in ["multiplier", "bid", "ask", "mid", "last", "spot"] {
            fields.push(col(name, &DEC, true));
        }
        fields.push(col("volume", &DEC, true));
        for name in ["open_interest", "bid_size", "ask_size", "last_size"] {
            fields.push(col(name, &DEC, true));
        }
        for name in [
            "iv",
            "bid_iv",
            "ask_iv",
            "delta",
            "gamma",
            "theta",
            "vega",
            "rho",
            "theo",
            "std_dev",
            "breakeven",
            "p_itm",
            "p_otm",
            "p_be",
            "p_itm_iv",
            "p_otm_iv",
            "p_be_iv",
            "p_be_short_iv",
        ] {
            fields.push(col(name, &DEC, true));
        }
        fields.push(col(
            "computed",
            &DataType::List(Arc::new(Field::new_list_field(s.clone(), true))),
            false,
        ));
        let mut chains = vec![
            col("underlying", &s, false),
            col("provider", &s, true),
            col("snapshot_dt", &utc, false),
        ];
        chains.extend(fields);
        chains.extend(CHAIN_DERIVED.map(|name| col(name, &DEC, true)));
        assert_eq!(columns(&chains_schema()), chains);
    }

    /// Every figure a row can state, a probability and computed names
    /// included, comes back from the batch as it went.
    #[test]
    fn a_chain_row_round_trips_its_batch() {
        let mut full = ChainRow::listing("SPX", "SPXW261016P05700000").unwrap();
        let d = |v: i64, scale: u32| Some(Decimal::new(v, scale));
        full.facts = crate::facts::Facts::table(&full.instrument());
        full.facts.multiplier = d(100, 0);
        full.facts.last_trade_at = jiff::Timestamp::from_microsecond(1_791_421_200_000_001).ok();
        full.facts.first_notice = Some(jiff::civil::date(2026, 9, 30));
        full.facts.style = Some(crate::facts::Style::European);
        full.facts.expiry_type = Some(crate::facts::ExpiryType::Weekly);
        full.tradable = Some(true);
        full.ts = jiff::Timestamp::from_microsecond(1_791_421_200_123_456).ok();
        full.last_ts = jiff::Timestamp::from_microsecond(1_791_421_100_000_000).ok();
        (full.bid, full.ask, full.last) = (d(1205, 2), d(1235, 2), d(122, 1));
        full = full.with_mid();
        (full.volume, full.open_interest) = (Some(1_234), Some(u64::MAX / 2));
        (full.bid_size, full.ask_size, full.last_size) = (Some(12), Some(0), Some(3));
        (full.iv, full.bid_iv, full.ask_iv) = (d(1834, 4), d(18, 2), d(19, 2));
        (full.delta, full.gamma, full.theta) = (d(-4_123_456_789, 10), d(12, 4), d(-35, 1));
        (full.vega, full.rho, full.theo, full.std_dev) = (d(41, 1), d(-2, 2), d(1221, 2), d(9, 0));
        full.breakeven = d(571_735, 2);
        full.probability = Some(crate::chain::Probability {
            itm: d(31, 2),
            otm: d(69, 2),
            be: None,
            itm_iv: d(3, 1),
            otm_iv: None,
            be_iv: d(28, 2),
            be_short_iv: d(72, 2),
        });
        full.computed = vec!["bid_iv".into(), "ask_iv".into()];
        let mut bare = ChainRow::listing("SPX", "SPX261120C06000000").unwrap();
        bare.facts.expiry = Some(bare.expiry);
        let rows = vec![full, bare];
        let meta = ChainMeta {
            underlying: "SPX".into(),
            provider: Some(ProviderId::register("tradestation").expect("a provider id")),
            snapshot_dt: 1_791_421_200_000_000,
            spot: d(571_225, 2),
            expiries: Vec::new(),
            feed: Some("opra".into()),
        };
        let batch = chain_batch(meta, &rows).unwrap();
        assert_eq!(batch.schema().fields(), chains_schema().fields());
        assert_eq!(batch.num_columns(), chain_fields().len() + 3 + 11);
        assert_eq!(meta::of(&batch, meta::EXPIRIES), Some("[]"));
        assert_eq!(meta::of(&batch, meta::SPOT), Some("5712.25"));
        assert_eq!(meta::of(&batch, meta::FEED), Some("opra"));
        assert_eq!(
            chain_rows(&decode_ipc(&encode_ipc(&batch)).unwrap()),
            Ok(rows)
        );
    }

    /// A batch's figure columns are the row's [`crate::chain::figures`] at the
    /// batch's spot and the `dte` its `expiries` serve; null without either.
    #[test]
    fn a_chain_batch_carries_the_rows_figures() {
        let mut row = ChainRow::listing("SPY", "SPY261016C00098000").unwrap();
        row.mid = Some(Decimal::new(220, 2));
        let expiry = |dte| crate::chain::Expiry {
            expiry: row.expiry,
            root: "SPY".into(),
            settlement: None,
            expiry_type: None,
            dte,
            atm_strike: None,
        };
        let meta = |spot, expiries| ChainMeta {
            underlying: "SPY".into(),
            provider: None,
            snapshot_dt: 0,
            spot,
            expiries,
            feed: None,
        };
        let batch = chain_batch(
            meta(Some(Decimal::from(100)), vec![expiry(30)]),
            &[row.clone()],
        )
        .unwrap();
        let at = |name: &str| {
            dec_at(
                batch
                    .column_by_name(name)
                    .unwrap()
                    .as_any()
                    .downcast_ref()
                    .unwrap(),
                0,
            )
        };
        assert_eq!(at("intrinsic"), Some(Decimal::from(2)));
        // Off the mid (2.20) where the row states no breakeven.
        assert_eq!(at("time_value"), Some(Decimal::new(20, 2)));
        assert_eq!(at("to_breakeven_pct"), Some(Decimal::new(20, 2)));
        let bare = chain_batch(meta(None, Vec::new()), &[row]).unwrap();
        for name in CHAIN_DERIVED {
            let column: &arrow::array::Decimal128Array = bare
                .column_by_name(name)
                .unwrap()
                .as_any()
                .downcast_ref()
                .unwrap();
            assert_eq!(dec_at(column, 0), None, "{name}");
        }
    }

    /// A strike no column carries refuses the batch; a right or expiry no
    /// row can mean, or a fractional count, refuses its read, never read as
    /// a call, 1970 or a truncated count.
    #[test]
    fn a_malformed_chain_row_is_refused_not_guessed() {
        use arrow::array::{ArrayRef, Date32Array, StringArray};
        let mut row = ChainRow::listing("SPX", "SPX261120C06000000").unwrap();
        let meta = ChainMeta {
            underlying: "SPX".into(),
            provider: None,
            snapshot_dt: 0,
            spot: None,
            expiries: Vec::new(),
            feed: None,
        };
        let good = chain_batch(meta.clone(), std::slice::from_ref(&row)).unwrap();
        let with = |name: &str, column: ArrayRef| {
            let k = good.schema().index_of(name).unwrap();
            let mut columns = good.columns().to_vec();
            columns[k] = column;
            RecordBatch::try_new(good.schema(), columns).unwrap()
        };
        let sideways = with("right", Arc::new(StringArray::from(vec!["sideways"])));
        assert_eq!(
            chain_rows(&sideways),
            Err(r#"SPX261120C06000000: right "sideways""#.into())
        );
        let far = with("expiry", Arc::new(Date32Array::from(vec![i32::MAX])));
        assert_eq!(
            chain_rows(&far),
            Err(format!("SPX261120C06000000: expiry day {}", i32::MAX))
        );
        let half = with(
            "open_interest",
            Arc::new(dec_array([Some(Decimal::new(125, 1))])),
        );
        assert_eq!(
            chain_rows(&half),
            Err("SPX261120C06000000: open_interest 12.5 is no whole count".into())
        );
        row.strike = Decimal::MAX;
        assert_eq!(
            chain_batch(meta, &[row]),
            Err(format!(
                "SPX261120C06000000: strike {} is no price",
                Decimal::MAX
            ))
        );
    }

    /// A Taji figure past 10 places rounds half-even; one too large for 10
    /// places is null.
    #[test]
    fn a_price_column_rounds_half_even_and_nulls_what_it_cannot_hold() {
        let column = dec_array([
            Some(Decimal::new(125, 11)),
            Some(Decimal::new(135, 11)),
            Some(Decimal::new(8_000_000_000_000_000_000, 0)),
            Some(Decimal::new(7_000_000_000_000_000_000, 0)),
        ]);
        assert_eq!(dec_at(&column, 0), Some(Decimal::new(12, 10)));
        assert_eq!(dec_at(&column, 1), Some(Decimal::new(14, 10)));
        assert_eq!(dec_at(&column, 2), None);
        assert_eq!(
            dec_at(&column, 3),
            Some(Decimal::new(7_000_000_000_000_000_000, 0))
        );
    }

    #[test]
    fn a_price_column_holds_ten_places_exactly() {
        let prices = [
            Some(Decimal::new(1_234_567_890_123, 10)),
            Some(Decimal::new(1875, 1)),
            None,
            Some(Decimal::MAX),
        ];
        let column = dec_array(prices);
        assert_eq!(arrow::array::Array::data_type(&column), &DEC);
        assert_eq!(dec_at(&column, 0), prices[0]);
        assert_eq!(dec_at(&column, 1).unwrap().to_string(), "187.5");
        assert_eq!((dec_at(&column, 2), dec_at(&column, 3)), (None, None));
    }

    #[test]
    fn policy_lane_is_kernel_set() {
        let policy: Policy = serde_json::from_value(json!({
            "provider": null, "prefer": null, "buy": false, "dry_run": false,
            "refresh": false, "lagged": false, "store_only": false, "lane": "live",
        }))
        .unwrap();
        assert_eq!(policy.lane, Lane::Interactive);
        assert_eq!(Policy::default().lane, Lane::Interactive);
    }

    /// A dollar figure rides as a decimal string and a tick instant as a string
    /// of nanoseconds, both ways; `null` stays `null`.
    #[test]
    fn money_and_tick_instants_are_strings() {
        let usd = |word: &str| word.parse::<Decimal>().unwrap();
        assert_eq!(usd_string::text(usd("0.1")), "0.1");
        assert_eq!(usd_string::text(usd("2.00")), "2");
        assert_eq!(usd_string::text(usd("0.105")), "0.105");
        let budget = ReadError::Budget {
            provider: None,
            spent_usd: usd("1.5"),
            budget_usd: Decimal::TWO,
            quote_usd: usd("0.25"),
            reason: "r".into(),
        };
        let body = serde_json::to_value(&budget).expect("JSON");
        assert_eq!(
            (&body["spent_usd"], &body["budget_usd"], &body["quote_usd"]),
            (&json!("1.5"), &json!("2"), &json!("0.25"))
        );
        assert_eq!(
            serde_json::from_value::<ReadError>(body).expect("parses"),
            budget
        );
        let miss = Miss {
            gaps: Vec::new(),
            quote_usd: None,
            reason: None,
        };
        assert_eq!(
            serde_json::to_value(&miss).expect("JSON")["quote_usd"],
            Value::Null
        );
        let mut tick = quote();
        tick.ts_event = Some(1_792_503_000_123_456_789);
        tick.ts_init = 1_792_503_000_200_000_000;
        let body = serde_json::to_value(&tick).expect("JSON");
        assert_eq!(body["ts_event"], json!("1792503000123456789"));
        assert_eq!(body["ts_init"], json!("1792503000200000000"));
        assert_eq!(
            serde_json::from_value::<QuoteTick>(body).expect("parses"),
            tick
        );
    }

    #[test]
    fn a_word_no_plugin_registered_decodes_as_its_id() {
        let word = "w1-unregistered";
        assert_eq!(ProviderId::from_wire(word), None);
        let body = json!({
            "error": "fetch_first",
            "provider": word,
            "from": 1_700_000_000_i64,
            "to": 1_700_003_600_i64,
            "gaps": [{
                "product": "bars",
                "provider": word,
                "symbol": "equity:AAPL",
                "timeframe": "1m",
                "session": "regular",
                "from": 1_700_000_000_i64,
                "to": 1_700_003_600_i64
            }],
            "quote_usd": "1.5",
            "reason": "held to the tail"
        });
        let err: ReadError = serde_json::from_value(body.clone()).expect("decodes fetch_first");
        assert_eq!(serde_json::to_value(&err).unwrap(), body);

        let opt_word = "w1-opt-unregistered";
        assert_eq!(ProviderId::from_wire(opt_word), None);
        let policy_body = json!({
            "provider": opt_word,
            "prefer": null,
            "buy": false,
            "dry_run": false,
            "refresh": false,
            "lagged": false,
            "store_only": false,
            "wait": false,
            "first": false
        });
        let policy: Policy = serde_json::from_value(policy_body.clone()).expect("decodes option");
        assert_eq!(serde_json::to_value(policy).unwrap(), policy_body);

        let list_word = "w1-list-unregistered";
        assert_eq!(ProviderId::from_wire(list_word), None);
        let seam_body = json!({
            "error": "seam",
            "providers": [list_word, "synthetic"],
            "at": 1_700_000_000_i64,
            "reason": "joined"
        });
        let seam: ReadError = serde_json::from_value(seam_body.clone()).expect("decodes list");
        assert_eq!(serde_json::to_value(&seam).unwrap(), seam_body);

        let mut bad_body = body;
        bad_body["provider"] = json!("W1_bad");
        assert!(serde_json::from_value::<ReadError>(bad_body).is_err());
        let mut bad_policy = policy_body;
        bad_policy["provider"] = json!("W1_bad");
        assert!(serde_json::from_value::<Policy>(bad_policy).is_err());
        let mut bad_seam = seam_body;
        bad_seam["providers"] = json!(["W1_bad"]);
        assert!(serde_json::from_value::<ReadError>(bad_seam).is_err());
    }
}
