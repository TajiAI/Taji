//! TradeStation's reads. Bars ride the hub's cache-first history and its bar
//! upstream; a leg set's quotes are [`quote_legs`] (a `legs` read); a point quote
//! is [`quote`], a live one [`open_ticks`]. [`raw_read`] answers `get/quotes` (the
//! latest; a pair spelled `BTC/USD` is asked as `BTCUSD`), `chains`,
//! `get/instrument` (the v3 symbol details; a root's listed contracts asked
//! as a `parent:` item, as a future search's `contracts`; a crypto pair, which
//! the vendor classes `FOREX`, is `BTC/USD`; a future option states no expiry
//! or strike), and `get/search` on
//! crypto pairs and, over v2, equities, indexes and future options.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use bytes::Bytes;
use chrono::{Datelike, NaiveDate};
use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;
use futures_util::{FutureExt, StreamExt};
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::chain::{
    ChainRow, Expiry, Probability, bare_underlying, roots_of, underlying_of,
};
use taji_plugin::vendor::brokerage::data_request::{Access, CostClass, Interval, ProviderCap};
use taji_plugin::vendor::brokerage::details::{Kind, PriceFormat};
use taji_plugin::vendor::brokerage::facts::{self, ExpiryType, Facts};
use taji_plugin::vendor::brokerage::intent::{Instrument, occ_symbol};
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw};
use taji_plugin::vendor::brokerage::{
    DataProduct, InstrumentClass, OptionRight, QuoteTick, ReadError, Subject, TradeTick,
    canonical_symbol, reference,
};
use taji_plugin::vendor::chain::{self, ChainWindow};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, bar_start, px};
use taji_plugin::vendor::{
    self as plugin, ClassGrant, Day, Env, Native, Pair, Plan, Pulled, Seated, Source, Span,
    TickAsk, TickEvent, TickTx, Unit, VendorError, Words, read, ticks,
};
use tokio::sync::mpsc;

use crate::auth::TokenStore;
use crate::error::TsError;
use crate::fold::FoldState;
use crate::http::TsClient;
use crate::livestream::{TsBarStream, TsBarStreamConfig};
use crate::quotes::{
    MAX_QUOTE_STREAM_SYMBOLS, SpreadGreeksRequest, SpreadLeg, SpreadLegDirection, SpreadLegs,
};
use crate::reconnect::{Action, ReconnectPolicy, Reconnector};
use crate::stream::{Frame, FrameReader};

type Rowed = Result<Vec<(Subject, Result<Pair, ReadError>)>, VendorError>;

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Option bars and each point quote measured on SIM 2026-09-23, expirations,
/// strikes, the crypto pairs and a future option's quote and search 2026-09-24,
/// equity tick bars, crypto and future quotes and future depth streamed
/// 2026-09-28, each class's symbol details (`instrument`) the same day, and
/// live option bars 2026-09-29 (`plugins/tradestation/README.md`); equity and
/// option depth are wired on an assumed market-data subscription, unmeasured.
/// A pair's bars, asked as `BTCUSD`, 2026-09-30: 30 1m, 21 daily stamped
/// 16:59 ET (20:59Z in EDT, 21:59Z in EST), and 197 streamed 1m frames in
/// 90 s. `EURUSD` and `ESZ26 C7600` bars, 1m, 5m, 30m and daily, 2026-10-31;
/// no forex quote or stream is measured. Index and future-option quote
/// streams, future tick bars and the index search ride the same paths as the
/// classes measured. `statistics` is the point quote's figures: the MNQU26
/// frame and `$SPX.X` (`an_index_quote_is_the_vendors_object`). A crypto pair's
/// symbol details (`BTCUSD`) 2026-11-01,
/// and a future option's (`ESZ26 C7600`)
/// 2026-11-01, which states no expiry or strike. A future option's live bars,
/// `ESZ26 P7700` 2026-11-02.
pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Forex, DataProduct::Bars, Span::History),
    (
        InstrumentClass::FutureOption,
        DataProduct::Bars,
        Span::History,
    ),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::History),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
    (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    (InstrumentClass::Index, DataProduct::Bars, Span::Live),
    (InstrumentClass::Option, DataProduct::Bars, Span::Live),
    (InstrumentClass::FutureOption, DataProduct::Bars, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Equity, DataProduct::Depth, Span::Live),
    (InstrumentClass::Future, DataProduct::Depth, Span::Live),
    (InstrumentClass::Option, DataProduct::Depth, Span::Live),
    (InstrumentClass::Future, DataProduct::Trades, Span::Live),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Index, DataProduct::Search, Span::History),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        Span::Live,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Search,
        Span::History,
    ),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Search, Span::History),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Now),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        Span::Now,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Chains,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Index,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
    (InstrumentClass::Future, DataProduct::Details, Span::History),
    (InstrumentClass::Option, DataProduct::Details, Span::History),
    (InstrumentClass::Index, DataProduct::Details, Span::History),
    (InstrumentClass::Crypto, DataProduct::Details, Span::History),
    (
        InstrumentClass::FutureOption,
        DataProduct::Details,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Index,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        Span::History,
    ),
];

const BAR: &[&str] = &["trade_count", "up_volume", "down_volume"];

/// One `Quote` schema serves every class (api.tradestation.com/docs/specification `Quote`,
/// fetched 2026-12-04).
const QUOTE: &[&str] = &[
    "bid",
    "ask",
    "bid_size",
    "ask_size",
    "delayed",
    "halted",
    "last",
    "prev_close",
    "change",
];

/// [`QUOTE`] less `change`: an equity's `NetChange` moves after hours ([`quote_ticks`]).
const EQUITY_QUOTE: &[&str] = &[
    "bid",
    "ask",
    "bid_size",
    "ask_size",
    "delayed",
    "halted",
    "last",
    "prev_close",
];

const DEPTH: &[&str] = &["side", "price", "size", "count"];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`taji_plugin::vendor::assert_fills`]). A class
/// states a field only where the vendor's docs or a recording the README or
/// ARCHITECTURE cites show it.
pub(crate) const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (InstrumentClass::Forex, DataProduct::Bars, BAR),
    (InstrumentClass::FutureOption, DataProduct::Bars, BAR),
    (InstrumentClass::Crypto, DataProduct::Bars, BAR),
    (InstrumentClass::Equity, DataProduct::Bars, BAR),
    (InstrumentClass::Future, DataProduct::Bars, BAR),
    (InstrumentClass::Index, DataProduct::Bars, BAR),
    (InstrumentClass::Option, DataProduct::Bars, BAR),
    (InstrumentClass::Equity, DataProduct::Quotes, EQUITY_QUOTE),
    (InstrumentClass::Index, DataProduct::Quotes, QUOTE),
    (InstrumentClass::Future, DataProduct::Quotes, QUOTE),
    (InstrumentClass::Option, DataProduct::Quotes, QUOTE),
    (InstrumentClass::FutureOption, DataProduct::Quotes, QUOTE),
    // A pair's book answers `"0"` (SIM, 2026-09-24): no bid, ask or size.
    (
        InstrumentClass::Crypto,
        DataProduct::Quotes,
        &["delayed", "last", "prev_close", "change"],
    ),
    // The tick-bar stream states a print's price and volume alone.
    (InstrumentClass::Equity, DataProduct::Trades, &["size"]),
    (InstrumentClass::Future, DataProduct::Trades, &["size"]),
    (InstrumentClass::Equity, DataProduct::Depth, DEPTH),
    (InstrumentClass::Future, DataProduct::Depth, DEPTH),
    (InstrumentClass::Option, DataProduct::Depth, DEPTH),
    // History's rows: the expiry's type, the book, last, volume and open interest off `quotes/`;
    // live's, off `stream/options/chains`: the figures the legacy options engine states (no
    // `x-ts-feature-options-pricing` header is sent).
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "expiry_type",
            "bid",
            "ask",
            "last",
            "volume",
            "open_interest",
            "iv",
            "delta",
            "gamma",
            "theta",
            "vega",
            "rho",
            "theo",
            "std_dev",
            "p_itm",
            "p_otm",
            "p_be",
            "p_itm_iv",
            "p_otm_iv",
            "p_be_iv",
        ],
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Chains,
        &["multiplier"],
    ),
    // An index's and a pair's `Exchange` and `Currency` are in the schema; a future option's
    // recorded details (ARCHITECTURE § The vendor) state neither. None of the three records a
    // quantity format.
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "multiplier",
            "quantity_step",
            "min_quantity",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "multiplier",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "multiplier",
            "quantity_step",
            "min_quantity",
            "expiry_date",
            "underlying",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "multiplier",
            "quantity_step",
            "min_quantity",
            "expiry_date",
            "underlying",
            "strike",
            "right",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        &["class", "kind", "exchange", "currency", "tick_size"],
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Instrument,
        &["class", "kind", "tick_size", "multiplier", "underlying"],
    ),
    // A symbol's details, and the 52-week range its quote states (equity, index, future).
    (
        InstrumentClass::Equity,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "currency",
            "country",
            "price_decimals",
            "high_52w",
            "low_52w",
            "high_52w_date",
            "low_52w_date",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "currency",
            "country",
            "price_decimals",
            "high_52w",
            "low_52w",
            "high_52w_date",
            "low_52w_date",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "currency",
            "country",
            "price_decimals",
            "price_fraction",
            "expiry_date",
            "underlying",
            "high_52w",
            "low_52w",
            "high_52w_date",
            "low_52w_date",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Details,
        &[
            "kind",
            "exchange",
            "currency",
            "price_decimals",
            "expiry_date",
            "underlying",
            "strike",
            "right",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Details,
        &["kind", "exchange", "currency", "price_decimals"],
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Details,
        &["kind", "underlying"],
    ),
    // The `Stat` words a quote states; its `VWAP` and a future's price limits are unmeasured
    // (`VWAP` is `"0"` on `$SPX.X` and an option), so none is declared.
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &["high_52w", "low_52w"],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Statistics,
        &["high_52w", "low_52w"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        &["high_52w", "low_52w", "open_interest"],
    ),
    // A v2 search row names its class by `Category`; a future option's recorded row states
    // no `Description`, `Exchange` or `Underlying`.
    (
        InstrumentClass::Equity,
        DataProduct::Search,
        &["provider", "name", "class", "exchange"],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "exchange"],
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Search,
        &["provider", "class", "kind", "expiry_date"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Search,
        &["provider", "class", "kind"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Search,
        &["provider", "class", "kind"],
    ),
];

/// The reads its `details_rows` maps.
pub(crate) const DETAILS_FROM: &[DataProduct] = &[DataProduct::Instrument, DataProduct::Statistics];

/// The words this source honours that not every provider does.
pub(crate) const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Chains, Span::Live, "expiry"),
    (DataProduct::Chains, Span::Live, "right"),
    (DataProduct::Chains, Span::Live, "strike_min"),
    (DataProduct::Chains, Span::Live, "strike_max"),
    (DataProduct::Search, Span::History, "members"),
    (DataProduct::Search, Span::History, "lists"),
];

/// [`Raw::format`] of an `instrument` answer: a `symbols` batch, after a root's
/// v2 search where the ask is a root's contracts.
pub const INSTRUMENT_FORMAT: &str = "tradestation.instrument.v1";
/// [`Raw::format`] of a `statistics` answer: the point quote, none where the ask
/// has a `from`.
pub const STATISTICS_FORMAT: &str = "tradestation.statistics.v1";
/// [`Raw::format`] of a `search` answer: a v2 search, suggest or symbol-list
/// body, or the crypto pair list.
pub const SEARCH_FORMAT: &str = "tradestation.search.v1";
/// [`Raw::format`] of a `chains` answer: an option chain's calls in order (the
/// underlying's quote, each root's expirations, each expiration's strikes, the
/// legs' quotes) then what no answer states, `{"chain_read": ...}`; a future
/// option's is the one v2 search.
pub const CHAINS_FORMAT: &str = "tradestation.chains.v1";

fn format_of(product: DataProduct) -> Option<&'static str> {
    match product {
        DataProduct::Instrument => Some(INSTRUMENT_FORMAT),
        DataProduct::Statistics => Some(STATISTICS_FORMAT),
        DataProduct::Search => Some(SEARCH_FORMAT),
        DataProduct::Chains => Some(CHAINS_FORMAT),
        _ => None,
    }
}

/// The raw formats [`parse`] reads.
const FORMATS: [&str; 4] = [
    INSTRUMENT_FORMAT,
    STATISTICS_FORMAT,
    SEARCH_FORMAT,
    CHAINS_FORMAT,
];

/// TradeStation's bars row.
static CAP: ProviderCap = ProviderCap {
    // The futures data plane, the equity bars fallback behind Alpaca, and
    // an index source: `$SPX.X` 1-minute measured 2026-09-15
    // (`plugins/tradestation/README.md`); an OCC contract's 1m and daily
    // measured on SIM 2026-09-23; a pair's (`BTCUSD`) 2026-09-30; `EURUSD` and
    // `ESZ26 C7600` 2026-10-31.
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Future,
        InstrumentClass::Index,
        InstrumentClass::Option,
        InstrumentClass::Crypto,
        InstrumentClass::Forex,
        InstrumentClass::FutureOption,
    ],
    intervals: &Interval::FROM_MINUTE,
    // A read's latency follows its bars, barely: 81 ms at 50, 128 at 5,000
    // (`plugins/tradestation/README.md`); 20,000 session minutes of 1m answered
    // 400. Native 1h and 4h follow the span instead (400 regular 4h bars
    // in one read ~950 ms, 2026-11-02): cut at 30m's span.
    first: &[
        (Interval::OneMinute, 5_000),
        (Interval::FiveMinute, 4_000),
        (Interval::HalfHour, 333),
        (Interval::Hour, 166),
        (Interval::FourHour, 41),
    ],
    narrowed: &[],
    depth: &[],
    // TradeStation bars state no basis (the wire reports null); the table assumes split-spinoff.
    adjustments: &[Adjustment::SplitSpinoff],
    volumeless: &[],
    cost: CostClass::Free,
    rate_per_min: 100,
    // 5m and 30m native in every class; equity 1h and 4h in regular and
    // extended, futures' every tier.
    native: &[
        (
            InstrumentClass::Equity,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Index,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Option,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Crypto,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::FutureOption,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Forex,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Equity,
            &[EquitySession::Regular, EquitySession::Extended],
            &[Interval::Hour, Interval::FourHour],
        ),
        (
            InstrumentClass::Future,
            &EquitySession::ALL,
            &[
                Interval::FiveMinute,
                Interval::HalfHour,
                Interval::Hour,
                Interval::FourHour,
            ],
        ),
    ],
    clip_s: &[],
    // A bar states no basis at all.
    basisless: true,
    forms_day: true,
};

/// What TradeStation declares.
pub static FACTS: plugin::Facts = plugin::Facts {
    id: "tradestation",
    seat: plugin::Seat::Venue,
    reads: READS,
    fills: FILLS,
    words: WORDS,
    details_from: DETAILS_FROM,
    // An option's is `USOptPreAndPost` (`hist.rs`, README 2026-12-02).
    sessions: &[
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Extended,
            &[DataProduct::Bars],
        ),
        (
            InstrumentClass::Option,
            taji_plugin::vendor::brokerage::EquitySession::Extended,
            &[DataProduct::Bars],
        ),
    ],
    // A point listing.
    symbology: |symbology, futures| match symbology {
        "parent" => Ok(()),
        _ => (plugin::Facts::NONE.symbology)(symbology, futures),
    },
    lists: &[InstrumentClass::Future],
    lists_members: &[InstrumentClass::Equity],
    finds_none: &[InstrumentClass::Future],
    inputs,
    formats: &FORMATS,
    // Its concurrency limits are on streams alone, which pass no gate.
    permits: 40,
    // A plan is per exchange on the classes the arm's bind probes
    // ([`probe_tier`]). An unprobed one still streams, ranked after a known
    // real-time plan.
    gated: &[
        InstrumentClass::Equity,
        InstrumentClass::Index,
        InstrumentClass::Future,
        InstrumentClass::Option,
    ],
    unknown_streams: &DataProduct::ALL,
    now_only: &[
        (InstrumentClass::Index, DataProduct::Search),
        (InstrumentClass::FutureOption, DataProduct::Search),
        (InstrumentClass::Crypto, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::Option, DataProduct::Details),
        (InstrumentClass::Index, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::FutureOption, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Instrument),
        (InstrumentClass::Future, DataProduct::Instrument),
        (InstrumentClass::Option, DataProduct::Instrument),
        (InstrumentClass::Index, DataProduct::Instrument),
        (InstrumentClass::Crypto, DataProduct::Instrument),
        (InstrumentClass::FutureOption, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::Fundamentals),
        (InstrumentClass::Index, DataProduct::Fundamentals),
        (InstrumentClass::Future, DataProduct::Fundamentals),
        (InstrumentClass::Option, DataProduct::Fundamentals),
        (InstrumentClass::Crypto, DataProduct::Fundamentals),
        (InstrumentClass::FutureOption, DataProduct::Fundamentals),
        (InstrumentClass::Forex, DataProduct::Fundamentals),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Index, DataProduct::Screener),
        (InstrumentClass::Future, DataProduct::Screener),
        (InstrumentClass::Option, DataProduct::Screener),
        (InstrumentClass::Crypto, DataProduct::Screener),
        (InstrumentClass::FutureOption, DataProduct::Screener),
        (InstrumentClass::Forex, DataProduct::Screener),
        (InstrumentClass::Equity, DataProduct::Ipos),
        (InstrumentClass::Index, DataProduct::Ipos),
        (InstrumentClass::Future, DataProduct::Ipos),
        (InstrumentClass::Option, DataProduct::Ipos),
        (InstrumentClass::Crypto, DataProduct::Ipos),
        (InstrumentClass::FutureOption, DataProduct::Ipos),
        (InstrumentClass::Forex, DataProduct::Ipos),
    ],
    parse,
    rows: typed_rows,
    bars: Some((crate::hist::BARS_FORMAT, bars)),
    bars_cap: Some(&CAP),
    quote_batch: crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS,
    // `stream/options/quotes`, until its sign-in's option-quote places fill.
    streams_spreads: true,
    offer: Some(&crate::offer::OFFER),
    // `stream/marketdepth/aggregates` is asked with no `maxlevels` (OpenAPI 2026-12-01: default 20).
    // MNQZ26 streamed 10 levels a side (SIM, 2026-12-02); equity and option depth are unmeasured,
    // this login not entitled.
    book: &[
        (
            InstrumentClass::Equity,
            plugin::BookScope {
                levels: None,
                venues: None,
            },
        ),
        (
            InstrumentClass::Future,
            plugin::BookScope {
                levels: Some(10),
                venues: None,
            },
        ),
        (
            InstrumentClass::Option,
            plugin::BookScope {
                levels: None,
                venues: None,
            },
        ),
    ],
    ..plugin::Facts::NONE
};

/// What its mapper reads of a `product` body: a `search`'s symbol names and
/// the class the read stamped on the body, else every row's `raw` as one
/// `Symbols` frame.
fn inputs(product: DataProduct, body: &Value) -> Vec<Value> {
    let rows = || body["rows"].as_array().into_iter().flatten();
    if product == DataProduct::Search {
        let names: Vec<&Value> = rows().filter_map(|row| row.get("symbol")).collect();
        return if names.is_empty() {
            vec![body["rows"].clone()]
        } else {
            vec![json!({ "SymbolNames": names, "class": body["class"] })]
        };
    }
    vec![json!({ "Symbols": rows().map(|row| row["raw"].clone()).collect::<Vec<_>>() })]
}

/// `raw`'s typed rows of `product`.
fn typed_rows(product: DataProduct, raw: &Value, seen: i64) -> plugin::Rows {
    match product {
        DataProduct::Instrument => plugin::Rows::Instrument(instrument_rows(raw, seen)),
        DataProduct::Search => plugin::Rows::Search(search_rows(raw, seen)),
        DataProduct::Details => plugin::Rows::Details(details_rows(raw, seen)),
        DataProduct::Statistics => plugin::Rows::Statistics(statistics_rows(raw, seen)),
        _ => plugin::Rows::None,
    }
}

/// `item`'s bars in `pages`, cut to the session and span `pulled` asked.
fn bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    crate::hist::parse_bars(
        format,
        pages,
        item,
        pulled.timeframe,
        pulled.session,
        pulled.span,
    )
    .map_err(|e| e.to_string())
}

/// The name the hub's market-data clients file their rate-limit observations
/// under.
pub(crate) const TS_CALLER: &str = "taji";

/// TradeStation as a [`Source`]: the read client beside the bar stream the hub
/// holds as its seat, both off the stored sign-in's one token store and
/// budgets, which its arms share.
#[derive(Default)]
pub struct TradeStation {
    /// The seat's stream, which the hub holds, and the read client that lives
    /// as long as it: a relink or an unlink that drops the stream ends reads.
    seated: Mutex<Option<(Weak<TsBarStream>, Arc<TsClient>)>>,
    /// The client a test seats, which every read goes through.
    #[cfg(any(test, feature = "test-support"))]
    held: Option<Arc<TsClient>>,
    /// The fake vendor a test's seat points its read client at.
    #[cfg(any(test, feature = "test-support"))]
    at: Option<String>,
}

impl TradeStation {
    /// A TradeStation whose every read goes to the server at `base` on
    /// `limits`, its token seeded. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn on(base: &str, limits: Arc<crate::ratelimit::RateLimits>) -> Self {
        Self {
            held: Some(Arc::new(test_client(base, limits))),
            ..Self::default()
        }
    }

    /// A TradeStation seated off the vault's sign-in as any is, its read
    /// client going to the server at `base` on a seeded token. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn at(base: &str) -> Self {
        Self {
            at: Some(base.to_string()),
            ..Self::default()
        }
    }

    /// The read client and the bar stream off the stored sign-in, the host
    /// behind them kept warm while the stream lives. Inside the hub's runtime.
    fn build(&self, cx: &Cx) -> Result<(Arc<TsClient>, Arc<TsBarStream>), VendorError> {
        let (tokens, limits) = sign_in(cx)?;
        let client = Arc::new(self.read_client(tokens.clone(), limits.clone()));
        // NO total timeout, deliberately: `reqwest`'s bounds the FULL
        // response body, and a bar stream's body never completes, so a
        // REST-shaped client tears a healthy session down mid-stream. Market
        // data is not order flow: the stream endpoint is LIVE-host-only by
        // construction (`crate::v3_url` is pinned to `API_BASE`)
        // whatever host its orders take.
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| VendorError::ClientBuild)?;
        let streaming = TsClient::with_http(TS_CALLER, http, tokens, limits);
        let cfg =
            TsBarStreamConfig::for_session(Arc::new(
                || read::in_session(taji_plugin::clock::now()),
            ));
        let stream = Arc::new(TsBarStream::new(Arc::new(streaming), cfg));
        let warm = client.clone();
        cx.keep_warm(&stream, crate::http::WARM_EVERY, move |_| {
            let warm = warm.clone();
            async move { warm.warm().await }
        });
        Ok((client, stream))
    }

    /// The read client over the sign-in's `tokens` and `limits`; a test's
    /// seat points it at its fake vendor.
    fn read_client(
        &self,
        tokens: TokenStore,
        limits: Arc<crate::ratelimit::RateLimits>,
    ) -> TsClient {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(base) = &self.at {
            return test_client(base, limits);
        }
        TsClient::new(TS_CALLER, tokens, limits)
    }

    /// The read client the seat built while the vault reads the sign-in,
    /// asked anew at each read, so a vault locked in place refuses them as it
    /// does not the bars read through the seat. A read builds none: only
    /// [`Source::seat`] and [`Source::history`] build a client.
    fn client(&self, cx: &Cx) -> Result<Arc<TsClient>, VendorError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(held) = &self.held {
            return Ok(held.clone());
        }
        cx.stored()?;
        (lock(&self.seated).as_ref())
            .filter(|(stream, _)| stream.strong_count() > 0)
            .map(|(_, client)| client.clone())
            .ok_or(VendorError::NoStoredCredentials)
    }
}

/// A read client on `base` and `limits` with a seeded token. Tests only.
#[cfg(any(test, feature = "test-support"))]
fn test_client(base: &str, limits: Arc<crate::ratelimit::RateLimits>) -> TsClient {
    use crate::auth::{ACCESS_TOKEN, CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
    let (_, login) = taji_plugin::vendor::brokerage::egress::harness::fixed(
        "tradestation",
        &[CLIENT_ID, REFRESH_TOKEN],
        &[
            (CLIENT_ID, "id"),
            (CLIENT_SECRET, "s"),
            (REFRESH_TOKEN, "r"),
            (ACCESS_TOKEN, "TSTESTTOKEN"),
        ],
    );
    let mut tokens = TokenStore::new(login, reqwest::Client::new());
    tokens.seed_for_test(std::time::Duration::from_secs(3_600));
    TsClient::new(TS_CALLER, tokens, limits).with_test_base(base)
}

/// The probe's symbols that need no contract picked: an equity, an index, the
/// continuous future.
const PROBED: [(&str, InstrumentClass); 3] = [
    ("AAPL", InstrumentClass::Equity),
    ("$SPX.X", InstrumentClass::Index),
    ("@ES", InstrumentClass::Future),
];

/// Quote [`PROBED`] and one near SPY contract on the live host and seat each
/// class's grant off its answer ([`grants_of`]). A failed probe seats nothing.
///
/// # Errors
/// The vendor's, or a SPY chain that names no contract.
pub async fn probe_tier(cx: &Cx, client: &TsClient) -> Result<(), VendorError> {
    let get = |url: String| async move { client.get_json(&url).await.map_err(ts_error) };
    let mut probed: Vec<(String, InstrumentClass)> = PROBED
        .iter()
        .map(|(symbol, class)| ((*symbol).to_string(), *class))
        .collect();
    probed.push((near_option(get).await?, InstrumentClass::Option));
    let symbols: Vec<String> = probed.iter().map(|(symbol, _)| symbol.clone()).collect();
    let body = get(crate::quotes::quotes_url(&symbols).map_err(ts_error)?).await?;
    cx.seat_grants(grants_of(&body, &probed).map_err(ts_error)?);
    Ok(())
}

/// SPY's nearest expiry's call at the middle of its strike list, spelled as
/// a quote asks it.
async fn near_option<F: Future<Output = Result<Value, VendorError>>>(
    get: impl Fn(String) -> F,
) -> Result<String, VendorError> {
    let none = || VendorError::Vendor("tradestation: the SPY chain names no contract".into());
    let body = get(crate::quotes::expirations_url("SPY")).await?;
    let (expiry, root, _) = (expirations_of(&body, "SPY").into_iter().next()).ok_or_else(none)?;
    let strikes = strikes_of(&get(crate::quotes::strikes_url("SPY", Some(expiry))).await?);
    let strike = *strikes.get(strikes.len() / 2).ok_or_else(none)?;
    let row = occ_symbol(&root, expiry, strike, OptionRight::Call)
        .and_then(|occ| ChainRow::listing("SPY", &occ))
        .ok_or_else(none)?;
    crate::options_broker::leg_symbol(&row.instrument())
        .map_err(|e| VendorError::Vendor(format!("tradestation: {e}")))
}

/// Each probed `(symbol, class)`'s grant off one `quotes/{symbols}` body: a
/// quote `IsDelayed` is delayed (10 minutes for CME, 15 for the rest), any
/// other quote real-time, a `Not entitled` error refused; any other error
/// seats nothing.
fn grants_of(
    body: &Value,
    probed: &[(String, InstrumentClass)],
) -> Result<BTreeMap<InstrumentClass, Option<ClassGrant>>, TsError> {
    use crate::quotes::QuoteRefusalReason as Why;
    let batch = crate::quotes::decode_quotes_response(body)?;
    Ok(probed
        .iter()
        .filter_map(|(symbol, class)| {
            let refusal = batch.refused.iter().find(|r| &r.symbol == symbol);
            let access = match refusal.map(|r| &r.reason) {
                None if batch.resolved.iter().any(|q| &q.symbol == symbol) => Access::Realtime,
                None => return None,
                Some(Why::Delayed) => Access::Delayed {
                    late_s: if *class == InstrumentClass::Future {
                        600
                    } else {
                        900
                    },
                },
                Some(Why::VendorRejected(words)) if not_entitled(words) => Access::Refused,
                Some(Why::VendorRejected(_)) => return None,
            };
            let grant = ClassGrant {
                access: Some(access),
                ..ClassGrant::default()
            };
            Some((*class, Some(grant)))
        })
        .collect())
}

/// A token store on the hub's login and its budgets, while the vault reads
/// the stored sign-in: a vault locked in place refuses here though the table
/// still holds the login its seat holds.
fn sign_in(cx: &Cx) -> Result<(TokenStore, Arc<crate::ratelimit::RateLimits>), VendorError> {
    cx.stored()?;
    let login = cx
        .login(Some(Env::Live))
        .ok_or(VendorError::NoStoredCredentials)?;
    let limits = crate::auth::limits(&login);
    Ok((TokenStore::new(login, crate::venue::http()?), limits))
}

#[taji_plugin::async_trait]
impl Source for TradeStation {
    fn facts(&self) -> &'static plugin::Facts {
        &FACTS
    }

    /// Every sign-in's budgets this process drew on, by its client id's last
    /// four: the arms' and the hub's clients share each.
    fn rate_limits(&self) -> Vec<(String, Vec<taji_plugin::vendor::brokerage::queue::Spend>)> {
        crate::auth::rate_limits()
    }

    /// The token host and the data host, and a test's fake vendor beside
    /// them; each env's order host is the venue arm's.
    fn hosts(&self) -> Vec<String> {
        let data = [crate::SIGNIN_BASE, crate::API_BASE];
        let hosts = data
            .map(|base| {
                base.split_once("://")
                    .map_or(base, |(_, host)| host)
                    .to_owned()
            })
            .into_iter();
        #[cfg(any(test, feature = "test-support"))]
        let hosts = hosts.chain(
            (self.at.as_deref())
                .and_then(|base| Some(reqwest::Url::parse(base).ok()?.host_str()?.to_owned())),
        );
        hosts.collect()
    }

    /// The bar stream, the hub's live client, and the read client beside it,
    /// built anew at each seat so a relink's sign-in is the one read. No
    /// sign-in, nothing.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let mut seated = lock(&self.seated);
        match self.build(cx) {
            Ok((client, stream)) => {
                *seated = Some((Arc::downgrade(&stream), client));
                Some(Seated {
                    history: None,
                    live: Some(stream),
                    kept: false,
                })
            }
            Err(why) => {
                log::warn!("hub: tradestation streams nothing ({why})");
                *seated = None;
                None
            }
        }
    }

    /// No plan: the arm's bind probes each class's grant ([`probe_tier`]).
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    /// The bars client off the stored sign-in, on its budgets.
    fn history(&self, cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        let (tokens, limits) = sign_in(cx)?;
        Ok(Arc::new(crate::hist::TsBars::new(
            TS_CALLER, tokens, limits,
        )))
    }

    async fn quote(
        &self,
        cx: &Cx,
        item: &Subject,
        _words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        let quote = quote(self, cx, item).await?;
        let class = (item.class())
            .ok_or_else(|| VendorError::Vendor(format!("{item} is no instrument")))?;
        Ok(quote_ticks(&item.key(), class, &quote, now))
    }

    async fn quotes_now(
        &self,
        cx: &Cx,
        class: InstrumentClass,
        items: &[Subject],
        now: i64,
    ) -> Rowed {
        quotes_now(self, cx, class, items, now).await
    }

    async fn quote_legs(
        &self,
        cx: &Cx,
        rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        quote_legs(self, cx, rows).await.map(|()| None)
    }

    async fn forming_day(
        &self,
        cx: &Cx,
        item: &Subject,
        open: i64,
    ) -> Result<Option<Day>, VendorError> {
        Ok(day_of(&quote(self, cx, item).await?, open))
    }

    /// An ask [`raw_read`] keeps no answer of: refused. The vendor holds no
    /// quote history, so a `quotes` ask with a `from` is another provider's.
    async fn read(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(ask.product.wire().to_string()))
    }

    async fn raw_read(&self, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
        raw_read(self, cx, ask).await
    }

    fn open_ticks(
        &self,
        cx: &Cx,
        ask: &TickAsk,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        open_ticks(self, cx, ask, tx)
    }

    fn open_spread(
        &self,
        cx: &Cx,
        ask: &TickAsk,
        legs: &[taji_plugin::vendor::brokerage::intent::Leg],
        tx: TickTx,
        native: Native,
    ) -> Result<tokio::task::AbortHandle, VendorError> {
        open_spread(self, cx, ask, legs, tx, native)
    }
}

/// What a stored ask is answered from: the one place its endpoint is chosen,
/// for [`raw_read`] to fetch and [`parse`] to read back.
#[derive(Clone, Copy)]
enum Shape {
    /// A root's contracts: the v2 search, then one `symbols` batch of what it lists.
    Contracts,
    /// One `symbols` batch of the asked symbol.
    Details,
    /// The asked symbol's point quote.
    Quote,
    /// The crypto pair list.
    Pairs,
    /// The v2 search of future options.
    FutureOptions,
    /// The v2 search of indexes.
    Indexes,
    /// A v2 symbol list's members.
    Members,
    /// The v2 symbol list catalog.
    Lists,
    /// The v2 suggest or search of equities.
    Suggest,
    /// An option chain: quote, expirations, strikes, legs' quotes.
    Chain,
    /// A future option's chain: the v2 search on the dated future.
    FutureChain,
}

fn shape(ask: &Unit) -> Option<Shape> {
    let class = ask.class;
    let words = &ask.words;
    Some(match ask.product {
        DataProduct::Instrument | DataProduct::Search
            if class == InstrumentClass::Future
                && (ask.product == DataProduct::Search || is_parent(ask)) =>
        {
            Shape::Contracts
        }
        DataProduct::Instrument
            if matches!(
                class,
                InstrumentClass::Equity
                    | InstrumentClass::Future
                    | InstrumentClass::Option
                    | InstrumentClass::Index
                    | InstrumentClass::Crypto
                    | InstrumentClass::FutureOption
            ) =>
        {
            Shape::Details
        }
        // The vendor holds no statistics history, as IBKR's future arm.
        DataProduct::Statistics
            if matches!(
                class,
                InstrumentClass::Equity | InstrumentClass::Index | InstrumentClass::Future
            ) =>
        {
            Shape::Quote
        }
        DataProduct::Search if class == InstrumentClass::Crypto => Shape::Pairs,
        // v2 suggest "Does not return Options symbols": a future option is the
        // search on its root, which the vendor does not match partially.
        DataProduct::Search if class == InstrumentClass::FutureOption => Shape::FutureOptions,
        DataProduct::Search if class == InstrumentClass::Index => Shape::Indexes,
        DataProduct::Search
            if class == InstrumentClass::Equity && words.contains_key("members") =>
        {
            Shape::Members
        }
        DataProduct::Search if class == InstrumentClass::Equity && words.contains_key("lists") => {
            Shape::Lists
        }
        DataProduct::Search if class == InstrumentClass::Equity => Shape::Suggest,
        // The v3 option endpoints answer 400 for a future option: its chain is
        // the v2 search on the dated future.
        DataProduct::Chains if class == InstrumentClass::FutureOption => Shape::FutureChain,
        DataProduct::Chains if class == InstrumentClass::Option => Shape::Chain,
        _ => return None,
    })
}

fn is_parent(ask: &Unit) -> bool {
    matches!(ask.asked, Some(Subject::Parent { .. }))
}

/// The products [`Source::read`] refuses, answered raw where the store keeps
/// them (`products::kept`): [`parse`] is their other half.
async fn raw_read(ts: &TradeStation, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    let (shape, format) = (shape(ask)?, format_of(ask.product)?);
    Some(raw_of(ts, cx, ask, shape, format).await)
}

/// `url` as the vendor sent it, one call.
async fn get_raw(
    cx: &Cx,
    client: &TsClient,
    format: &'static str,
    url: &str,
) -> Result<Raw, VendorError> {
    cx.call(async { client.get_raw(format, url).await.map_err(ts_error) })
        .await
}

async fn raw_of(
    ts: &TradeStation,
    cx: &Cx,
    ask: &Unit,
    shape: Shape,
    format: &'static str,
) -> Result<Raw, VendorError> {
    let symbol = || {
        (ask.asked.as_ref())
            .ok_or_else(|| VendorError::Vendor("a symbol is required".into()))
            .and_then(spell)
    };
    let word = |name: &str| ask.words.get(name).map_or("", String::as_str);
    let client = ts.client(cx);
    match shape {
        Shape::Contracts => {
            let root = match &ask.asked {
                Some(Subject::Parent { root }) if ask.product == DataProduct::Instrument => {
                    root.clone()
                }
                _ => word("contracts").to_string(),
            };
            let client = client?;
            let url = crate::v2::search_url(client.base(), &futures_criteria(&root));
            let mut raw = get_raw(cx, &client, format, &url).await?;
            let names = listed(&page(&raw.pages, 0).map_err(VendorError::Vendor)?);
            if names.is_empty() {
                return Ok(raw);
            }
            let url = crate::symbols::symbols_url(&names).map_err(ts_error)?;
            let batch = get_raw(cx, &client, format, &url).await?;
            raw.request.extend(batch.request);
            raw.pages.extend(batch.pages);
            Ok(raw)
        }
        Shape::Details => {
            let client = client?;
            let url = crate::symbols::symbols_url(&[symbol()?]).map_err(ts_error)?;
            let mut raw = get_raw(cx, &client, format, &url).await?;
            // Refused before the pull keeps it: another provider's to answer.
            let first = page(&raw.pages, 0).map_err(VendorError::Vendor)?;
            let stated = instrument(&first, None, 0)?;
            // A continuous series' details name its contract (`Underlying`),
            // whose own details state the expiry the statement holds to.
            let contract = stated["rows"][0]["trades_as"].as_str();
            if let Some(contract) = contract.and_then(|item| item.parse::<Subject>().ok()) {
                let url = crate::symbols::symbols_url(&[spell(&contract)?]).map_err(ts_error)?;
                let batch = get_raw(cx, &client, format, &url).await?;
                raw.request.extend(batch.request);
                raw.pages.extend(batch.pages);
            }
            Ok(raw)
        }
        Shape::Quote => {
            if ask.from.is_some() {
                return Ok(Raw {
                    format,
                    request: Vec::new(),
                    pages: Vec::new(),
                });
            }
            let url = crate::quotes::quotes_url(&[symbol()?]).map_err(ts_error)?;
            get_raw(cx, &*client?, format, &url).await
        }
        Shape::Pairs => {
            let url = crate::quotes::crypto_pairs_url();
            get_raw(cx, &*client?, format, &url).await
        }
        Shape::FutureOptions => {
            let client = client?;
            let criteria = match ask.words.get("criteria") {
                Some(criteria) => criteria.clone(),
                None => format!("C=FO&R={}", word("search")),
            };
            let url = crate::v2::search_url(client.base(), &criteria);
            get_raw(cx, &client, format, &url).await
        }
        Shape::Indexes => {
            let client = client?;
            let url = crate::v2::search_url(client.base(), &index_criteria(ask));
            get_raw(cx, &client, format, &url).await
        }
        Shape::Members => {
            let (id, client) = (word("members"), client?);
            let url = crate::v2::symbollist_members_url(client.base(), id);
            cx.call(async {
                client.get_raw(format, &url).await.map_err(|e| match e {
                    TsError::Api { status: 404, .. } => {
                        VendorError::Ask(format!("TradeStation has no symbol list {id}"))
                    }
                    e => ts_error(e),
                })
            })
            .await
        }
        Shape::Lists => {
            let client = client?;
            let url = crate::v2::symbollists_url(client.base());
            get_raw(cx, &client, format, &url).await
        }
        Shape::Chain => chain_raw(ts, cx, ask, format).await,
        Shape::FutureChain => {
            let (client, symbol) = (client?, symbol()?);
            let url = crate::v2::search_url(client.base(), &format!("C=FO&R={symbol}"));
            get_raw(cx, &client, format, &url).await
        }
        Shape::Suggest => {
            let client = client?;
            let url = match ask.words.get("criteria") {
                Some(criteria) => crate::v2::search_url(client.base(), criteria),
                None => crate::v2::suggest_url(
                    client.base(),
                    word("search"),
                    Some(ask.limit.unwrap_or(25).min(100) as u32),
                    Some("Category eq 'Stock'"),
                ),
            };
            get_raw(cx, &client, format, &url).await
        }
    }
}

/// The `at`th JSON document of `pages`, each entry of which may hold several
/// back to back (a stored body is its calls' answers joined).
fn page(pages: &[Bytes], at: usize) -> Result<Value, String> {
    pages
        .iter()
        .flat_map(|body| serde_json::Deserializer::from_slice(body).into_iter::<Value>())
        .nth(at)
        .ok_or("no answer")?
        .map_err(|e| TsError::from(e).to_string())
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live
/// read's and a replay's one parse, one arm per [`Shape`].
///
/// # Errors
/// A format this does not read, or a body that is not its answer.
pub(crate) fn parse(
    format: &str,
    pages: &[Bytes],
    ask: &Unit,
    at_utc: i64,
) -> Result<Value, String> {
    let shape = (format_of(ask.product) == Some(format))
        .then(|| shape(ask))
        .flatten()
        .ok_or_else(|| format!("no parser for {format}"))?;
    let word = |name: &str| ask.words.get(name).map_or("", String::as_str);
    let words = |e: VendorError| e.to_string();
    let found = match shape {
        Shape::Contracts => {
            let Ok(batch) = page(pages, 1) else {
                return Ok(json!({ "rows": [] }));
            };
            let mut rows = rows(&batch, at_utc).map_err(words)?;
            let dated = rows.clone();
            trade_as(&mut rows, &dated);
            Ok(json!({ "rows": continuous_first(rows) }))
        }
        Shape::Details => {
            instrument(&page(pages, 0)?, page(pages, 1).ok().as_ref(), at_utc).map_err(words)
        }
        Shape::Quote if ask.from.is_some() => Ok(json!({ "rows": [] })),
        Shape::Quote => {
            let item = ask.asked.as_ref().ok_or("a symbol is required")?;
            let quote = answered(&page(pages, 0)?, &spell(item).map_err(words)?).map_err(words)?;
            Ok(json!({ "rows": [{
                "ts_utc": at_utc,
                "symbol": item.key(),
                "raw": quote,
            }] }))
        }
        Shape::Pairs => Ok(pairs_found(&page(pages, 0)?, word("search"))),
        Shape::FutureOptions | Shape::Suggest => suggested(page(pages, 0)?).map_err(words),
        Shape::Indexes => index_found(page(pages, 0)?).map_err(words),
        Shape::Members => Ok(json!({ "rows": members(&page(pages, 0)?, ask.limit) })),
        Shape::Lists => {
            Ok(json!({ "rows": symbol_lists(&page(pages, 0)?, word("lists"), ask.limit) }))
        }
        Shape::Chain => chain_answer(pages, ask, at_utc),
        Shape::FutureChain => future_chain(&page(pages, 0)?, ask, at_utc),
    };
    // A list names symbols and no category: the class is the one it was asked as.
    found.map(|mut body| {
        if matches!(
            shape,
            Shape::Contracts | Shape::Pairs | Shape::Members | Shape::Lists
        ) {
            body["class"] = ask.class.wire().into();
        }
        body
    })
}

/// A root's dated futures off the v2 search: the category is `FU` (or
/// `Future`); `C=F` answers 400 `Invalid search criteria` (2026-10-08).
fn futures_criteria(root: &str) -> String {
    format!("C=FU&R={}", root.trim().to_ascii_uppercase())
}

/// The v2 search's criteria for an index: the ask's own, else `C=IDX` with
/// `N` matching part of the name.
pub(crate) fn index_criteria(ask: &Unit) -> String {
    match (ask.words.get("criteria"), ask.words.get("search")) {
        (Some(criteria), _) => criteria.clone(),
        (None, Some(name)) if !name.is_empty() => format!("C=IDX&N={name}"),
        (None, _) => "C=IDX".to_string(),
    }
}

async fn get(ts: &TradeStation, cx: &Cx, url: &str) -> Result<Value, VendorError> {
    fetch(cx, &*ts.client(cx)?, url).await
}

async fn fetch(cx: &Cx, client: &TsClient, url: &str) -> Result<Value, VendorError> {
    cx.call(async { client.get_json(url).await.map_err(ts_error) })
        .await
}

/// `GET /v3/marketdata/quotes/{symbol}` for `item`, [`spell`]ed: the vendor's
/// quote object as it came.
async fn quote(ts: &TradeStation, cx: &Cx, item: &Subject) -> Result<Value, VendorError> {
    let spelled = spell(item)?;
    let url = crate::quotes::quotes_url(std::slice::from_ref(&spelled)).map_err(ts_error)?;
    answered(&get(ts, cx, &url).await?, &spelled)
}

/// An equity's forming day off its [`quote`], for the session opening at
/// `open`: the quote's `Open`, `High`, `Low`, `Last` (the close) and `Volume` as sent,
/// where its `TradeTime` is at or after `open` and on `open`'s New York date:
/// before that the figures may still be the session before's. `as_of` is the
/// `TradeTime` second.
fn day_of(q: &Value, open: i64) -> Option<Day> {
    let as_of = ticks::rfc3339_ns(&q["TradeTime"])?.div_euclid(1_000_000_000);
    let et_date = |t: i64| {
        let ts = jiff::Timestamp::from_second(t).ok()?;
        Some(ts.in_tz("America/New_York").ok()?.date())
    };
    if as_of < open || et_date(as_of)? != et_date(open)? {
        return None;
    }
    let figure = |key| px::from_json(&q[key]);
    Some(Day {
        bar: OHLCV {
            time: bar_start(open, Timeframe::Daily),
            open: figure("Open")?,
            high: figure("High")?,
            low: figure("Low")?,
            close: figure("Last")?,
            volume: figure("Volume")?,
            ..OHLCV::default()
        },
        provider: crate::provider(),
        as_of,
    })
}

/// `symbols` off one `quotes/{symbols}` call, each spelled the vendor's way
/// ([`spelled`]), as rows ([`batch_rows`]); one it cannot spell is refused.
async fn quotes_now(
    ts: &TradeStation,
    cx: &Cx,
    class: InstrumentClass,
    items: &[Subject],
    now: i64,
) -> Rowed {
    let mut rows = Vec::new();
    let mut asked = Vec::new();
    for item in items {
        match spell(item) {
            Ok(spelling) => asked.push((item.clone(), spelling)),
            Err(e) => rows.push((item.clone(), Err(refused(e.to_string())))),
        }
    }
    if asked.is_empty() {
        return Ok(rows);
    }
    let spellings: Vec<String> = asked.iter().map(|(_, spelling)| spelling.clone()).collect();
    let url = crate::quotes::quotes_url(&spellings).map_err(ts_error)?;
    rows.extend(batch_rows(&get(ts, cx, &url).await?, class, &asked, now)?);
    Ok(rows)
}

fn refused(reason: String) -> ReadError {
    ReadError::Vendor {
        tried: Vec::new(),
        provider: crate::provider(),
        reason,
    }
}

/// One asked item's pair, or its refusal.
type SymbolRow = (Subject, Result<Pair, ReadError>);

/// One `quotes/{symbols}` body as rows by asked symbol, `asked` each
/// (symbol, spelling): a quote the decode refuses (delayed, or in the
/// vendor's `Errors`) is that symbol's refusal; one the body lacks is left out.
fn batch_rows(
    body: &Value,
    class: InstrumentClass,
    asked: &[(Subject, String)],
    now: i64,
) -> Result<Vec<SymbolRow>, VendorError> {
    let batch = crate::quotes::decode_quotes_response(body).map_err(ts_error)?;
    let quotes = body["Quotes"].as_array().map_or(&[][..], Vec::as_slice);
    Ok(asked
        .iter()
        .filter_map(|(item, spelling)| {
            if let Some(no) = batch.refused.iter().find(|r| &r.symbol == spelling) {
                let reason = format!("tradestation refused {item}: {:?}", no.reason);
                return Some((item.clone(), Err(refused(reason))));
            }
            let quote = quotes.iter().find(|q| q["Symbol"] == spelling.as_str())?;
            Some((
                item.clone(),
                Ok(quote_ticks(&item.key(), class, quote, now)),
            ))
        })
        .collect())
}

/// `item` in the vendor's grammar ([`crate::spell`]), or why it
/// has none.
fn spell(item: &Subject) -> Result<String, VendorError> {
    crate::spell(item).map_err(ts_error)
}

/// `stream/marketdepth/aggregates` of `item`, spelled as the vendor takes it.
fn depth_url(item: &Subject) -> Result<String, VendorError> {
    Ok(crate::quotes::depth_stream_url(&spell(item)?))
}

/// `stream/options/chains` of `ask`'s underlying, spelled as [`chain`]
/// spells it, on its `expiry`, `right` and strikes.
pub fn chain_url(ask: &TickAsk) -> Result<String, VendorError> {
    let class = (ask.asked.class())
        .ok_or_else(|| VendorError::Ask(format!("{} is no chain underlying", ask.asked)))?;
    Ok(crate::quotes::chain_stream_url(
        &chain_spelled(&bare_underlying(&ask.asked.key()), class)?,
        ask.expiry,
        ask.right,
        (ask.strike_min, ask.strike_max),
    ))
}

/// A chain's root, of its underlying's `class`, as the option endpoints take
/// it: an index's `$ROOT.X`.
fn chain_spelled(root: &str, class: InstrumentClass) -> Result<String, VendorError> {
    if class != InstrumentClass::Index {
        return Ok(root.to_string());
    }
    spell(&Subject::Instrument(
        taji_plugin::vendor::brokerage::Instrument::Index {
            symbol: format!("${root}"),
        },
    ))
}

/// One live stream on the live host, relayed until every consumer detaches
/// or the reconnect policy stops: `quotes` a member of its class's quote
/// group ([`spawn_groups`]: `stream/quotes`, up to 100 symbols a
/// connection), `depth` (`stream/marketdepth/aggregates`), `chains`
/// (`stream/options/chains` on the ask's `expiry`, else the vendor's next),
/// equity and future `trades` (v2 one-tick bars) and a `spread:` item's
/// quotes ([`open_spread`]). A capped stream (depth, option chains) whose
/// sign-in cap is full is refused before it opens.
fn open_ticks(
    ts: &TradeStation,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let symbol = spell(&ask.asked)?;
    let spawn = |task| cx.spawn(task);
    if ask.product == DataProduct::Quotes {
        let open = live_opener(ts.client(cx)?);
        return Ok(join(
            &quote_groups(&spawn),
            &spawn,
            (&ask.asked.key(), ask.class),
            symbol,
            tx,
            open,
        ));
    }
    let (url, rows): (String, MakeRows) = match ask.product {
        DataProduct::Depth => (
            depth_url(&ask.asked)?,
            Box::new(|symbol, _, _| {
                let symbol = symbol.to_string();
                Box::new(move |frame, now| depth_frame(frame, &symbol, now).into_iter().collect())
            }),
        ),
        DataProduct::Chains => {
            let ask = ask.clone();
            (
                chain_url(&ask)?,
                Box::new(move |_, _, cx| {
                    let (cx, ask) = (cx.clone(), ask.clone());
                    Box::new(move |frame, now| {
                        chain_row(frame, secs(now))
                            .filter(|row| !ask.narrows(row))
                            .and_then(|row| cx.chain_frame(row, secs(now)))
                            .into_iter()
                            .collect()
                    })
                }),
            )
        }
        DataProduct::Trades
            if matches!(ask.class, InstrumentClass::Equity | InstrumentClass::Future) =>
        {
            (
                crate::v2::tickbars_url(ts.client(cx)?.base(), &symbol),
                Box::new(|symbol, class, _| {
                    let symbol = symbol.to_string();
                    Box::new(move |frame, now| {
                        let print = tickbar_print(frame, (&symbol, class), now);
                        print.map(TickEvent::Trade).into_iter().collect()
                    })
                }),
            )
        }
        _ => return Err(VendorError::NoSource(ask.product.wire().to_string())),
    };
    let client = ts.client(cx)?;
    if let Some(why) = full(client.limits(), &url) {
        return Ok(refuse_stream(cx, tx, why));
    }
    Ok(cx.spawn(relay(
        cx.clone(),
        client,
        (ask.asked.key(), ask.class),
        url,
        tx,
        rows,
        None,
    )))
}

/// `legs` streamed as one instrument, `stream/options/quotes` (a sell a
/// negative `Ratio`, each leg's ratio its magnitude): rows of the venue's net
/// bid and ask and their sizes ([`spread_rows`]). An open that loses the last
/// place to another between this check and its own composes the spread
/// instead ([`Cx::composed`]), `native` then false.
///
/// # Errors
/// `NoSource` while the sign-in's option-quote places are full, or a leg it
/// cannot spell: the hub composes the spread instead.
fn open_spread(
    ts: &TradeStation,
    cx: &Cx,
    ask: &TickAsk,
    legs: &[taji_plugin::vendor::brokerage::intent::Leg],
    tx: TickTx,
    native: Native,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let client = ts.client(cx)?;
    let url = spread_url(legs).map_err(|e| VendorError::NoSource(e.to_string()))?;
    if let Some(why) = full(client.limits(), &url) {
        return Err(VendorError::NoSource(why));
    }
    let (composer, legs, symbol) = (cx.clone(), legs.to_vec(), ask.asked.key());
    Ok(cx.spawn(async move {
        let first = match client.get_stream(&url).await {
            // `get_stream` refuses a URL this module built only for its cap.
            Err(TsError::InvalidRequest(why)) => {
                log::info!("hub: {symbol} composed on tradestation: {why}");
                native.store(false, Ordering::Relaxed);
                return composer.composed(legs, tx).await;
            }
            first => first,
        };
        let at = (symbol, InstrumentClass::Option);
        relay(
            composer,
            client,
            at,
            url,
            tx,
            Box::new(spread_rows),
            Some(first),
        )
        .await;
    }))
}

/// The vendor's legs of `legs`, in order, spelled as an order names them.
fn spread_legs(
    legs: &[taji_plugin::vendor::brokerage::intent::Leg],
) -> Result<SpreadLegs, TsError> {
    let legs = (legs.iter())
        .map(|leg| {
            let direction = match leg.side {
                taji_plugin::vendor::brokerage::intent::Side::Buy => SpreadLegDirection::Long,
                taji_plugin::vendor::brokerage::intent::Side::Sell => SpreadLegDirection::Short,
            };
            let symbol = crate::options_broker::leg_symbol(&leg.instrument)
                .map_err(|e| TsError::InvalidRequest(e.to_string()))?;
            SpreadLeg::new(direction, symbol)?.times(leg.ratio)
        })
        .collect::<Result<Vec<_>, _>>()?;
    SpreadLegs::new(legs)
}

fn spread_url(legs: &[taji_plugin::vendor::brokerage::intent::Leg]) -> Result<String, TsError> {
    Ok(crate::quotes::spread_stream_url(
        &spread_legs(legs)?,
        SpreadGreeksRequest::Enabled,
    ))
}

/// A spread stream's frames as the spread's quotes, `symbol` its key: the
/// venue's net `Bid` and `Ask` as stated, and their sizes. Its `Last`,
/// `Open`, `High`, `Low`, `Close`, `PreviousClose` and `Volume` are dropped:
/// no combo's (`High` below `Low` on a credit condor). A frame whose legs are not
/// the asked ones, or that does not decode, lapses the stream, naming it.
fn spread_rows(symbol: &str, class: InstrumentClass, _: &Cx) -> Rows {
    let asked = match format!("spread:{symbol}").parse() {
        Ok(Subject::Spread(legs)) => spread_legs(&legs).ok(),
        _ => None,
    };
    let symbol = symbol.to_string();
    Box::new(move |frame, now| {
        if frame.get("Heartbeat").is_some() || frame.get("StreamStatus").is_some() {
            return Vec::new();
        }
        let checked = crate::quotes::decode_spread_quote(frame).and_then(|quote| match &asked {
            Some(legs) => quote.verify_echo(legs),
            None => Ok(()),
        });
        if let Err(e) = checked {
            return vec![TickEvent::Lapsed(format!(
                "{symbol}: tradestation's spread frame refused: {e}"
            ))];
        }
        let figure = |key: &str| px::from_json(&frame[key]);
        ticks::quote_tick(
            (&symbol, class, crate::provider()),
            [
                figure("Bid"),
                figure("Ask"),
                figure("BidSize"),
                figure("AskSize"),
            ],
            (None, now),
            None,
        )
        .map(TickEvent::Quote)
        .into_iter()
        .collect()
    })
}

/// The words of the cap `url`'s stream would open against, when it is full.
fn full(limits: &crate::ratelimit::RateLimits, url: &str) -> Option<String> {
    let cap = limits.cap_for(crate::ratelimit::op(false, url))?;
    cap.full().map(|full| full.to_string())
}

/// A task that tells `tx`'s consumers their stream is refused, 400 as a budget
/// to narrow is.
fn refuse_stream(cx: &Cx, tx: TickTx, why: String) -> tokio::task::AbortHandle {
    cx.spawn(async move {
        let _ = tx.send(TickEvent::Refused { status: 400, why });
    })
}

/// One data frame's events taken at `ts_init` (ns), none for a heartbeat or a
/// status frame. Built fresh per connection: a quote folds deltas, and a
/// reconnect starts a new book.
type Rows = Box<dyn FnMut(&Value, i64) -> Vec<TickEvent> + Send>;

/// A connection's [`Rows`] of the asked `(symbol, class)`, on the source's `Cx`.
type MakeRows = Box<dyn Fn(&str, InstrumentClass, &Cx) -> Rows + Send + Sync>;

/// How long a connection must stay open to count as progress for the
/// reconnect policy. Every open that succeeds sends an opening burst (a quote's
/// book, a chain's rows, a tick bar's `barsback`) and heartbeats, so a frame
/// count would reset the backoff on each one and a stream that fails after
/// opening would redial at once, forever.
const PROVED_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

/// `opened`'s connection, as the progress [`Reconnector::on_stream_end`] reads.
fn proved(opened: Option<tokio::time::Instant>) -> u64 {
    u64::from(opened.is_some_and(|at| at.elapsed() >= PROVED_AFTER))
}

/// `ns` floored to the second.
fn secs(ns: i64) -> i64 {
    ns.div_euclid(1_000_000_000)
}

/// Connect (`first`, an open already made), frame, forward, reconnect per
/// `crate::reconnect`, a wait to reconnect a `Shut`; a stop, or a
/// row's `Lapsed`, is the one `Lapsed`. An open the vendor answers 401 `not
/// entitled` is the plan's refusal, the one `PlanRefused`.
async fn relay(
    cx: Cx,
    client: Arc<TsClient>,
    (symbol, class): (String, InstrumentClass),
    url: String,
    tx: TickTx,
    rows: MakeRows,
    mut first: Option<Result<reqwest::Response, TsError>>,
) {
    let mut reconnector = Reconnector::new(ReconnectPolicy::default());
    let deadline = reconnector.policy().read_deadline;
    let why = loop {
        let mut opened_at = None;
        let opened = match first.take() {
            Some(opened) => opened,
            None => client.get_stream(&url).await,
        };
        let err = match opened {
            Err(e) => Some(e),
            Ok(mut resp) => {
                opened_at = Some(tokio::time::Instant::now());
                let mut reader = FrameReader::new();
                let mut row = rows(&symbol, class, &cx);
                'read: loop {
                    let trading = || read::trade_live(&symbol, class, taji_plugin::clock::now());
                    let bytes = match read_or_stall(resp.chunk(), deadline, trading).await {
                        Err(e) => break Some(e),
                        Ok(Err(e)) => break Some(e.into()),
                        Ok(Ok(None)) => break None,
                        Ok(Ok(Some(bytes))) => bytes,
                    };
                    let frames = match reader.push(&bytes) {
                        Ok(frames) => frames,
                        Err(e) => break Some(e),
                    };
                    for frame in frames {
                        let value = match frame.into_data() {
                            Ok(value) => value,
                            Err(e) => break 'read Some(e),
                        };
                        for event in row(&value, ticks::now_ns()) {
                            let end = matches!(event, TickEvent::Lapsed(_));
                            if tx.send(event).is_err() || end {
                                return;
                            }
                        }
                    }
                }
            }
        };
        if let Some(e) = err.as_ref().filter(|e| entitlement_refused(e)) {
            let _ = tx.send(TickEvent::PlanRefused(e.to_string()));
            return;
        }
        match reconnector.on_stream_end(proved(opened_at), err.as_ref()) {
            Action::Stop { reason } => break reason,
            Action::ReconnectNow => {}
            Action::ReconnectAfter { delay, .. } => {
                let why = err.map_or_else(|| "it ended unread".into(), |e| e.to_string());
                if tx
                    .send(TickEvent::Shut(format!("reconnecting: {why}")))
                    .is_err()
                {
                    return;
                }
                tokio::time::sleep(delay).await;
            }
        }
    };
    log::warn!("hub: a TradeStation stream at {url} LAPSED: {why}");
    let _ = tx.send(TickEvent::Lapsed(why));
}

/// Whether `e` is the vendor's 401 `not entitled`: the plan's refusal of a
/// stream, not a dead token.
fn entitlement_refused(e: &TsError) -> bool {
    matches!(e, TsError::Api { status: 401, message }
        | TsError::StreamControl { status: Some(401), message }
        if not_entitled(message))
}

fn not_entitled(words: &str) -> bool {
    words.to_lowercase().contains("not entitled")
}

/// A read's vendor error, the plan's refusal when [`entitlement_refused`].
fn ts_error(e: TsError) -> VendorError {
    if entitlement_refused(&e) {
        VendorError::PlanRefused(format!("tradestation: {e}"))
    } else {
        VendorError::Vendor(e.to_string())
    }
}

/// `symbol` (Taji's spelling, `spelled` the vendor's) joined to its class's
/// quote group; the handle's abort leaves it.
fn join(
    groups: &mpsc::UnboundedSender<Msg>,
    spawn: Spawn,
    (symbol, class): (&str, InstrumentClass),
    spelled: String,
    tx: TickTx,
    open: Opener,
) -> tokio::task::AbortHandle {
    static IDS: AtomicU64 = AtomicU64::new(0);
    struct Leave(u64, mpsc::UnboundedSender<Msg>);
    impl Drop for Leave {
        fn drop(&mut self) {
            let _ = self.1.send(Msg::Leave(self.0));
        }
    }
    let id = IDS.fetch_add(1, Ordering::Relaxed);
    let _ = groups.send(Msg::Join {
        id,
        class,
        spelled,
        symbol: symbol.to_string(),
        tx,
        open,
    });
    let leave = Leave(id, groups.clone());
    spawn(Box::pin(async move {
        let _leave = leave;
        std::future::pending::<()>().await;
    }))
}

/// A task spawned onto the hub's runtime ([`Cx::spawn`]), or a test's.
type Spawn<'a> = &'a dyn Fn(BoxFuture<'static, ()>) -> tokio::task::AbortHandle;

/// A quote group's connection, as a test fakes it: a URL to its byte chunks.
pub(crate) type Opener = Arc<
    dyn Fn(String) -> BoxFuture<'static, Result<BoxStream<'static, Chunk>, TsError>> + Send + Sync,
>;

type Chunk = Result<Vec<u8>, TsError>;

/// The live opener: `get_stream` off the seat's read client, its body as
/// chunks.
fn live_opener(client: Arc<TsClient>) -> Opener {
    Arc::new(move |url| {
        let client = client.clone();
        Box::pin(async move {
            let resp = client.get_stream(&url).await?;
            let chunks = futures_util::stream::unfold(Some(resp), |resp| async move {
                let mut resp = resp?;
                match resp.chunk().await {
                    Ok(Some(bytes)) => Some((Ok(bytes.to_vec()), Some(resp))),
                    Ok(None) => None,
                    Err(e) => Some((Err(e.into()), None)),
                }
            });
            Ok(chunks.boxed())
        })
    })
}

/// The quiet after a group's last join before the one reopen they cost: the
/// vendor takes no symbol onto an open stream, and the hub joins a list one
/// symbol at a time, tens of ms apart (120 equities, SIM, 2026-10-19).
const COALESCE: std::time::Duration = std::time::Duration::from_millis(250);

/// The vendor's words for a symbol it does not list, inside a multi-symbol
/// quote stream (SIM, 2026-10-19); the futures teardown says `FAILED` alone.
const INVALID_SYMBOL: &str = "INVALID SYMBOL";

/// The least time between a group's opens for joins: 500 opens per 5 min is
/// the sign-in's whole quote-stream budget.
const REOPEN_GAP: std::time::Duration = std::time::Duration::from_secs(1);

/// The quote-group manager's inbox.
pub(crate) enum Msg {
    Join {
        id: u64,
        class: InstrumentClass,
        spelled: String,
        symbol: String,
        tx: TickTx,
        open: Opener,
    },
    Leave(u64),
    /// Group `.0`'s window `.1` closed; a later one supersedes it.
    Reopen(u64, u64),
    /// Connection `.1` of group `.0` saw the vendor end one symbol.
    Failed(u64, u64, String, String),
    /// Connection `.1` of group `.0` stopped for good.
    Stopped(u64, u64, String),
}

/// Members' routing by vendor spelling: each Taji symbol, its class and its
/// members' ids and channels.
type Routes = HashMap<String, Vec<(String, InstrumentClass, Vec<(u64, TickTx)>)>>;

struct Member {
    spelled: String,
    symbol: String,
    tx: TickTx,
}

struct Group {
    class: InstrumentClass,
    members: BTreeMap<u64, Member>,
    /// The spellings the open URL carries, leavers included until a reopen.
    url: BTreeSet<String>,
    routes: Arc<Mutex<Routes>>,
    conn: Option<(u64, tokio::task::AbortHandle)>,
    open: Opener,
    /// The latest coalesce window's number.
    due: u64,
    /// A symbol failed: reopen without it though no join is waiting.
    dropped: bool,
    opened: Option<tokio::time::Instant>,
    /// When the oldest join or failure still waiting for a reopen came.
    pending: Option<tokio::time::Instant>,
}

impl Group {
    fn wanted(&self) -> BTreeSet<String> {
        self.members.values().map(|m| m.spelled.clone()).collect()
    }

    fn publish(&self) {
        let mut routes = Routes::new();
        for (id, m) in &self.members {
            let symbols = routes.entry(m.spelled.clone()).or_default();
            let tx = (*id, m.tx.clone());
            match symbols.iter_mut().find(|(symbol, ..)| *symbol == m.symbol) {
                Some((.., txs)) => txs.push(tx),
                None => symbols.push((m.symbol.clone(), self.class, vec![tx])),
            }
        }
        *lock(&self.routes) = routes;
    }

    fn close(&mut self) {
        if let Some((_, conn)) = self.conn.take() {
            conn.abort();
        }
    }
}

/// A manager's unwind drops its groups: their connections go with them.
impl Drop for Group {
    fn drop(&mut self) {
        self.close();
    }
}

/// The process's one quote-group manager, respawned by `spawn` when the last
/// one's runtime ended.
fn quote_groups(spawn: Spawn) -> mpsc::UnboundedSender<Msg> {
    static GROUPS: Mutex<Option<mpsc::UnboundedSender<Msg>>> = Mutex::new(None);
    let mut held = lock(&GROUPS);
    if let Some(tx) = held.as_ref().filter(|tx| !tx.is_closed()) {
        return tx.clone();
    }
    let tx = spawn_groups(spawn);
    *held = Some(tx.clone());
    tx
}

/// One task owning every quote group: per class, at most
/// `MAX_QUOTE_STREAM_SYMBOLS` spellings a connection, filled first.
fn spawn_groups(spawn: Spawn) -> mpsc::UnboundedSender<Msg> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let me = tx.clone();
    spawn(Box::pin(async move {
        let (mut groups, mut of) = (BTreeMap::<u64, Group>::new(), HashMap::<u64, u64>::new());
        let (mut next_group, mut next_conn) = (0u64, 0u64);
        while let Some(msg) = rx.recv().await {
            match msg {
                Msg::Join {
                    id,
                    class,
                    spelled,
                    symbol,
                    tx,
                    open,
                } => {
                    let room = |g: &Group| {
                        g.class == class
                            && (g.members.values().any(|m| m.spelled == spelled)
                                || g.wanted().len() < MAX_QUOTE_STREAM_SYMBOLS)
                    };
                    let gid = match groups.iter().find(|(_, g)| room(g)) {
                        Some((gid, _)) => *gid,
                        None => {
                            next_group += 1;
                            groups.insert(
                                next_group,
                                Group {
                                    class,
                                    members: BTreeMap::new(),
                                    url: BTreeSet::new(),
                                    routes: Arc::default(),
                                    conn: None,
                                    open: open.clone(),
                                    due: 0,
                                    dropped: false,
                                    opened: None,
                                    pending: None,
                                },
                            );
                            next_group
                        }
                    };
                    let group = groups.get_mut(&gid).expect("found or made");
                    group.open = open;
                    group.members.insert(
                        id,
                        Member {
                            spelled,
                            symbol,
                            tx,
                        },
                    );
                    of.insert(id, gid);
                    group.publish();
                    if !group.wanted().is_subset(&group.url) {
                        schedule(group, gid, &me);
                    }
                }
                Msg::Leave(id) => {
                    let Some(gid) = of.remove(&id) else { continue };
                    let Some(group) = groups.get_mut(&gid) else {
                        continue;
                    };
                    group.members.remove(&id);
                    group.publish();
                    if group.members.is_empty() {
                        group.close();
                        groups.remove(&gid);
                    }
                }
                Msg::Reopen(gid, window) => {
                    let Some(group) = groups.get_mut(&gid).filter(|g| g.due == window) else {
                        continue;
                    };
                    group.pending = None;
                    let wanted = group.wanted();
                    if group.conn.is_some() && !group.dropped && wanted.is_subset(&group.url) {
                        continue;
                    }
                    group.close();
                    next_conn += 1;
                    let url: Vec<String> = wanted.iter().cloned().collect();
                    let run = connection(
                        (gid, next_conn),
                        url,
                        group.routes.clone(),
                        group.open.clone(),
                        me.clone(),
                    );
                    let (conn, me) = (next_conn, me.clone());
                    // A panic would leave the members waiting on a channel
                    // nothing feeds: it stops the connection as a stop does.
                    let task = tokio::spawn(async move {
                        if std::panic::AssertUnwindSafe(run)
                            .catch_unwind()
                            .await
                            .is_err()
                        {
                            let _ = me.send(Msg::Stopped(gid, conn, "panicked".into()));
                        }
                    });
                    (group.url, group.dropped) = (wanted, false);
                    group.conn = Some((next_conn, task.abort_handle()));
                    group.opened = Some(tokio::time::Instant::now());
                }
                Msg::Failed(gid, conn, spelled, why) => {
                    let Some(group) = groups
                        .get_mut(&gid)
                        .filter(|g| g.conn.as_ref().is_some_and(|(c, _)| *c == conn))
                    else {
                        continue;
                    };
                    let reason = format!("tradestation ended {spelled}: {why}");
                    group.members.retain(|id, m| {
                        let keep = m.spelled != spelled;
                        if !keep {
                            let _ = m.tx.send(TickEvent::Lapsed(reason.clone()));
                            of.remove(id);
                        }
                        keep
                    });
                    group.publish();
                    if group.members.is_empty() {
                        group.close();
                        groups.remove(&gid);
                    } else {
                        group.dropped = true;
                        schedule(group, gid, &me);
                    }
                }
                Msg::Stopped(gid, conn, why) => {
                    let current = groups
                        .get(&gid)
                        .and_then(|g| g.conn.as_ref())
                        .is_some_and(|(c, _)| *c == conn);
                    if !current {
                        continue;
                    }
                    let mut group = groups.remove(&gid).expect("checked");
                    let event = if not_entitled(&why) {
                        TickEvent::PlanRefused(why)
                    } else {
                        TickEvent::Lapsed(why)
                    };
                    for (id, m) in std::mem::take(&mut group.members) {
                        let _ = m.tx.send(event.clone());
                        of.remove(&id);
                    }
                }
            }
        }
    }));
    tx
}

/// `group`'s reopen once [`COALESCE`] passes with no later schedule, or
/// [`REOPEN_GAP`] after the oldest waiting one, whichever is first; never
/// sooner than [`REOPEN_GAP`] after its last open.
fn schedule(group: &mut Group, gid: u64, me: &mpsc::UnboundedSender<Msg>) {
    let now = tokio::time::Instant::now();
    let first = *group.pending.get_or_insert(now);
    let mut at = (now + COALESCE).min(first + REOPEN_GAP);
    if let Some(opened) = group.opened {
        at = at.max(opened + REOPEN_GAP);
    }
    group.due += 1;
    let (me, window) = (me.clone(), group.due);
    tokio::spawn(async move {
        tokio::time::sleep_until(at).await;
        let _ = me.send(Msg::Reopen(gid, window));
    });
}

/// One group's `stream/quotes` connection, demuxed by each frame's `Symbol`
/// to its symbols' folds ([`quote_pair`]), each member sent a trade only when
/// new to it ([`ticks::fresh`]): one joining an open connection hears no
/// snapshot, only deltas, so its first frame's trade is the book's last
/// print. Reconnects per `crate::reconnect`, every fold anew. A `{Symbol,
/// Error}` frame naming the symbol invalid or not entitled ends that symbol
/// alone, and the manager reopens the group without it; the plan's 401 `not
/// entitled` stops
/// the group; any other error, a bare `FAILED` at the session's teardown
/// included, reconnects the group with every member, each shut while a
/// reconnect waits.
async fn connection(
    (gid, conn): (u64, u64),
    url: Vec<String>,
    routes: Arc<Mutex<Routes>>,
    open: Opener,
    manager: mpsc::UnboundedSender<Msg>,
) {
    let mut reconnector = Reconnector::new(ReconnectPolicy::default());
    let deadline = reconnector.policy().read_deadline;
    let address = match crate::quotes::stream_url(&url) {
        Ok(address) => address,
        Err(e) => {
            let _ = manager.send(Msg::Stopped(gid, conn, e.to_string()));
            return;
        }
    };
    let trading = || {
        let now = taji_plugin::clock::now();
        lock(&routes)
            .values()
            .flatten()
            .any(|(symbol, class, _)| read::trade_live(symbol, *class, now))
    };
    let why = loop {
        let (mut opened_at, mut failed) = (None, false);
        log::info!(
            "hub: TradeStation stream/quotes opens {} symbols",
            url.len()
        );
        let err = match open(address.clone()).await {
            Err(e) => Some(e),
            Ok(mut chunks) => {
                opened_at = Some(tokio::time::Instant::now());
                let mut reader = FrameReader::new();
                let mut folds: HashMap<(String, String), (FoldState, HashMap<u64, ticks::Sent>)> =
                    HashMap::new();
                'read: loop {
                    let bytes = match read_or_stall(chunks.next(), deadline, &trading).await {
                        Err(e) => break Some(e),
                        Ok(None) => break None,
                        Ok(Some(Err(e))) => break Some(e),
                        Ok(Some(Ok(bytes))) => bytes,
                    };
                    let frames = match reader.push(&bytes) {
                        Ok(frames) => frames,
                        Err(e) => break Some(e),
                    };
                    for frame in frames {
                        let value = match frame {
                            Frame::Data(value) => value,
                            Frame::Control {
                                message,
                                symbol: Some(symbol),
                                ..
                            } if message.contains(INVALID_SYMBOL) || not_entitled(&message) => {
                                failed = true;
                                let _ = manager.send(Msg::Failed(gid, conn, symbol, message));
                                continue;
                            }
                            Frame::Control {
                                status, message, ..
                            } => break 'read Some(TsError::StreamControl { status, message }),
                        };
                        let Some(key) = value.get("Symbol").and_then(Value::as_str) else {
                            continue;
                        };
                        let members = lock(&routes).get(key).cloned();
                        for (symbol, class, txs) in members.into_iter().flatten() {
                            let (fold, sent) =
                                folds.entry((key.to_string(), symbol.clone())).or_default();
                            let now = ticks::now_ns();
                            let Some(pair) = quote_pair(fold, &value, (&symbol, class), now) else {
                                continue;
                            };
                            sent.retain(|id, _| txs.iter().any(|(member, _)| member == id));
                            for (id, tx) in &txs {
                                let pair = ticks::fresh(pair.clone(), sent.entry(*id).or_default());
                                for event in ticks::events(pair) {
                                    let _ = tx.send(event);
                                }
                            }
                        }
                    }
                }
            }
        };
        // The manager reopens without the failed symbol.
        if failed {
            return;
        }
        if let Some(e) = err.as_ref().filter(|e| entitlement_refused(e)) {
            break e.to_string();
        }
        match reconnector.on_stream_end(proved(opened_at), err.as_ref()) {
            Action::Stop { reason } => break reason,
            Action::ReconnectNow => {}
            Action::ReconnectAfter { delay, .. } => {
                let why = err.map_or_else(|| "it ended unread".into(), |e| e.to_string());
                let shut = TickEvent::Shut(format!("reconnecting: {why}"));
                for (_, _, txs) in lock(&routes).values().flatten() {
                    for (_, tx) in txs {
                        let _ = tx.send(shut.clone());
                    }
                }
                tokio::time::sleep(delay).await;
            }
        }
    };
    log::warn!(
        "hub: a TradeStation quote group of {} LAPSED: {why}",
        url.len()
    );
    let _ = manager.send(Msg::Stopped(gid, conn, why));
}

/// `read`'s output, or a stall when `deadline` passes in silence while
/// `trading()` (any symbol on the connection [`read::trade_live`]s);
/// outside every session the same read is re-armed, since a closed market is
/// silent.
async fn read_or_stall<T>(
    read: impl Future<Output = T>,
    deadline: std::time::Duration,
    trading: impl Fn() -> bool,
) -> Result<T, TsError> {
    let mut read = std::pin::pin!(read);
    loop {
        match tokio::time::timeout(deadline, &mut read).await {
            Ok(out) => return Ok(out),
            Err(_) if !trading() => {}
            Err(_) => {
                return Err(TsError::StreamStalled {
                    elapsed_secs: deadline.as_secs(),
                });
            }
        }
    }
}

/// `frame` folded onto `fold` ([`FoldState`]): the [`quote_ticks`] of
/// `symbol` off the whole book after it, none until the book has a price.
fn quote_pair(
    fold: &mut FoldState,
    frame: &Value,
    (symbol, class): (&str, InstrumentClass),
    now: i64,
) -> Option<Pair> {
    let key = frame.get("Symbol").and_then(Value::as_str)?;
    let book = Value::Object(fold.fold(key, frame).fields().clone().into_iter().collect());
    ["Bid", "Ask", "Last"]
        .iter()
        .any(|key| book.get(key).is_some())
        .then(|| quote_ticks(symbol, class, &book, now))
}

/// A `stream/marketdepth/aggregates` frame of `symbol` received at `now` (ns) as its
/// depth frame ([`depth_rows`]); a heartbeat is none.
fn depth_frame(frame: &Value, symbol: &str, now: i64) -> Option<TickEvent> {
    ticks::batched(
        "tradestation book",
        reference::depth::to_batch(&depth_rows(frame, symbol, secs(now))),
    )
}

/// A one-tick bar (`TickbarDefinition`: `Close`, `TotalVolume`, `Status`,
/// `TimeStamp` as `/Date(ms)/`, recorded 2026-09-28) as one print of
/// `(symbol, class)` at the vendor's own instant.
fn tickbar_print(
    frame: &Value,
    (symbol, class): (&str, InstrumentClass),
    ts_init: i64,
) -> Option<TradeTick> {
    // `END_OF_SESSION_CLOSE` (bit 4) closes the session on a zero bar, no print.
    if frame["Status"].as_u64()? & (1 << 4) != 0 {
        return None;
    }
    let ms = vendor_ms(&frame["TimeStamp"])?;
    ticks::print(
        frame,
        (symbol, class, crate::provider()),
        ("Close", "TotalVolume", ""),
        (Some(ms * 1_000_000), ts_init),
    )
}

/// A single-leg `Spread` frame (one strike of the chain) as its `ChainRow`,
/// stamped on receipt.
pub fn chain_row(frame: &Value, now: i64) -> Option<ChainRow> {
    let [leg] = frame["Legs"].as_array()?.as_slice() else {
        return None;
    };
    let contract = Instrument::of_symbol(leg["Symbol"].as_str()?)?;
    let mut row = ChainRow::listing(&id_root(&contract), &contract.id())?;
    row.underlying = underlying_of(&row.root).to_string();
    row.ts = jiff::Timestamp::from_second(now).ok();
    row.bid = px::from_json(&frame["Bid"]);
    row.ask = px::from_json(&frame["Ask"]);
    row.last = px::from_json(&frame["Last"]);
    row.volume = read::count(&frame["Volume"]).ok()?;
    row.open_interest = read::count(&frame["DailyOpenInterest"]).ok()?;
    row.iv = px::from_json(&frame["ImpliedVolatility"]);
    row.delta = px::from_json(&frame["Delta"]);
    row.gamma = px::from_json(&frame["Gamma"]);
    row.theta = px::from_json(&frame["Theta"]);
    row.vega = px::from_json(&frame["Vega"]);
    row.rho = px::from_json(&frame["Rho"]);
    row.theo = px::from_json(&frame["TheoreticalValue"]);
    row.std_dev = px::from_json(&frame["StandardDeviation"]);
    row.probability = probability(frame);
    Some(row.with_mid())
}

/// A one-leg frame's six probabilities, `None` on a frame carrying none (every
/// multi-leg frame measured).
fn probability(frame: &Value) -> Option<Probability> {
    let p = Probability {
        itm: px::from_json(&frame["ProbabilityITM"]),
        otm: px::from_json(&frame["ProbabilityOTM"]),
        be: px::from_json(&frame["ProbabilityBE"]),
        itm_iv: px::from_json(&frame["ProbabilityITM_IV"]),
        otm_iv: px::from_json(&frame["ProbabilityOTM_IV"]),
        be_iv: px::from_json(&frame["ProbabilityBE_IV"]),
        be_short_iv: None,
    };
    [p.itm, p.otm, p.be, p.itm_iv, p.otm_iv, p.be_iv]
        .iter()
        .any(Option::is_some)
        .then_some(p)
}

/// The vendor's quote object as a `quotes` pair (`docs/architecture/data.md` § How do live bars and ticks arrive?). Its
/// numbers are decimal text, taken exactly; one that does not parse is `None`,
/// and so is a bid or ask of `"0"`, which a crypto pair answers for an empty
/// book. The object stamps the last print alone (`TradeTime`), so the quote's
/// `ts_event` is `None`; `halted` is `MarketFlags.IsHalted`. Its day is
/// `PreviousClose` and `NetChange`, but an equity's change: it is the last
/// price's, after hours too. `NetChangePct` leaves the pair, a percentage on a
/// snapshot (`"3.5"`) and a fraction on the stream (`"0.035"`), the
/// specification says.
pub fn quote_ticks(symbol: &str, class: InstrumentClass, q: &Value, ts_init: i64) -> Pair {
    let num = |key: &str| px::from_json(&q[key]);
    let side = |key: &str| num(key).filter(|px| *px > rust_decimal::Decimal::ZERO);
    let (provider, delayed) = (crate::provider(), q["MarketFlags"]["IsDelayed"] == true);
    let quote = QuoteTick {
        volume: None,
        day: None,
        symbol: symbol.to_string(),
        class,
        provider,
        bid_price: side("Bid"),
        ask_price: side("Ask"),
        bid_size: num("BidSize"),
        ask_size: num("AskSize"),
        ts_event: None,
        ts_init,
        delayed: Some(delayed),
        halted: q["MarketFlags"]["IsHalted"].as_bool(),
        session: None,
    };
    let held = [
        quote.bid_price,
        quote.ask_price,
        quote.bid_size,
        quote.ask_size,
    ]
    .iter()
    .any(Option::is_some);
    let trade = num("Last").and_then(|price| {
        ticks::whole_trade(TradeTick {
            symbol: symbol.to_string(),
            class,
            provider,
            price,
            size: num("LastSize"),
            exchange: None,
            conditions: Vec::new(),
            ts_event: ticks::rfc3339_ns(&q["TradeTime"]),
            ts_init,
            delayed: Some(delayed),
            // Every TradeStation print judges a stop; v3 Quote/QuoteStream states no sale condition anyway (https://api.tradestation.com/docs/specification/, fetched 2026-12-02).
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        })
    });
    let day = [
        num("PreviousClose").filter(|px| !px.is_zero()),
        num("NetChange").filter(|_| class != InstrumentClass::Equity),
        None,
    ];
    let book = held.then_some(quote).and_then(ticks::whole_quote);
    let of = (symbol, class, provider);
    (
        QuoteTick::with_day(book, of, day, ts_init, Some(delayed)),
        trade,
    )
}

/// `part`'s calls after `raw`'s.
fn joined(raw: &mut Raw, part: Raw) {
    raw.request.extend(part.request);
    raw.pages.extend(part.pages);
}

/// The calls of the chain under each root asked (`root`, else every root of the
/// underlying: `SPX` is `$SPX.X` and `$SPXW.X`), in order: the underlying's quote,
/// each root's expirations, each expiration inside the window's strikes, then
/// (where the window keeps at most `CHAIN_QUOTED`) the contracts' quotes. Then what
/// no answer states: whether the quote answered, the roots whose expirations did,
/// the root and expiry each strikes call asked, a refused root's warning (when more than one is asked) and the instant the
/// last call answered. A spot the vendor refuses is no spot.
async fn chain_raw(
    ts: &TradeStation,
    cx: &Cx,
    ask: &Unit,
    format: &'static str,
) -> Result<Raw, VendorError> {
    let (underlying, class) = read::underlying(ask)?;
    let window = read::chain_window(ask, taji_plugin::clock::now().as_second())?;
    let asked = |root: &str| chain_spelled(root, class);
    let roots = window
        .root
        .clone()
        .map_or_else(|| roots_of(&underlying), |root| vec![root]);
    let several = roots.len() > 1 || window.root.is_some();
    let client = ts.client(cx)?;
    let spot = async {
        let url = crate::quotes::quotes_url(&[spell(ask.asked.as_ref()?).ok()?]).ok()?;
        get_raw(cx, &client, format, &url).await.ok()
    };
    let expirations = async {
        let (mut answered, mut warnings) = (Vec::new(), Vec::new());
        for root in &roots {
            let url = crate::quotes::expirations_url(&asked(root)?);
            match get_raw(cx, &client, format, &url).await {
                Ok(answer) => answered.push((root.clone(), answer)),
                Err(e) if several => warnings.push(format!("tradestation {root}: {e}")),
                Err(e) => return Err(e),
            }
        }
        Ok((answered, warnings))
    };
    let (spot, expirations) = tokio::join!(spot, expirations);
    let (expirations, warnings) = expirations?;
    let mut raw = Raw {
        format,
        request: Vec::new(),
        pages: Vec::new(),
    };
    let quoted_spot = spot.is_some();
    let spot = spot.and_then(|answer| {
        let spot = page(&answer.pages, 0).ok().zip(ask.asked.as_ref());
        joined(&mut raw, answer);
        spot.and_then(|(body, item)| spot_in(&body, item))
    });
    let mut bodies = Vec::new();
    for (root, answer) in expirations {
        bodies.push((root, page(&answer.pages, 0).map_err(VendorError::Vendor)?));
        joined(&mut raw, answer);
    }
    let mut strikes_asked: Vec<(String, jiff::civil::Date)> = Vec::new();
    if window.strikes != Some(0) {
        let mut strikes = Vec::new();
        for (root, body) in &bodies {
            for (expiry, ..) in expirations_in(body, root, &window) {
                let url = crate::quotes::strikes_url(&asked(root)?, Some(expiry));
                let answer = get_raw(cx, &client, format, &url).await?;
                strikes.push(page(&answer.pages, 0).map_err(VendorError::Vendor)?);
                strikes_asked.push((root.clone(), expiry));
                joined(&mut raw, answer);
            }
        }
        let rows = contracts_of(&bodies, &strikes_asked, &mut strikes.iter(), &underlying)
            .map_err(VendorError::Vendor)?;
        let rows = to_quote(rows, spot, &window);
        if rows.len() <= CHAIN_QUOTED {
            let max = crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS;
            for batch in rows.chunks(max) {
                let symbols: Vec<String> = leg_symbols(batch, &mut Vec::new())
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                if symbols.is_empty() {
                    continue;
                }
                let url = crate::quotes::quotes_url(&symbols).map_err(ts_error)?;
                joined(&mut raw, get_raw(cx, &client, format, &url).await?);
            }
        }
    }
    let answered_us = taji_plugin::clock::now().as_microsecond();
    let roots: Vec<&String> = bodies.iter().map(|(root, _)| root).collect();
    let strikes: Vec<Value> = strikes_asked
        .iter()
        .map(|(root, expiry)| json!({"root": root, "expiry": expiry}))
        .collect();
    let told = json!({"chain_read": {
        "spot": quoted_spot, "roots": roots, "strikes": strikes, "warnings": warnings,
        "answered_us": answered_us,
    }});
    raw.pages.push(Bytes::from(told.to_string()));
    Ok(raw)
}

/// The chain [`chain_raw`]'s `pages` answer, windowed at `at_utc` and stamped when
/// its last call answered, so nothing reads it knowable before it was; each leg's
/// quote is stamped there too.
///
/// # Errors
/// A body without its `chain_read`, or short of an answer its calls imply.
fn chain_answer(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let words = |e: VendorError| e.to_string();
    let (underlying, _) = read::underlying(ask).map_err(words)?;
    let window = read::chain_window(ask, at_utc).map_err(words)?;
    let answers: Vec<Value> = pages
        .iter()
        .flat_map(|body| serde_json::Deserializer::from_slice(body).into_iter::<Value>())
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let Some((told, answers)) = answers.split_last() else {
        return Err("no chain_read in the answer".into());
    };
    let told = told
        .get("chain_read")
        .ok_or("no chain_read in the answer")?;
    let answered_us = told["answered_us"]
        .as_i64()
        .ok_or("no answered_us in the answer")?;
    let at = jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?;
    let mut warnings: Vec<String> =
        serde_json::from_value(told["warnings"].clone()).map_err(|e| e.to_string())?;
    let roots: Vec<String> =
        serde_json::from_value(told["roots"].clone()).map_err(|e| e.to_string())?;
    let mut answers = answers.iter();
    let spot = match told["spot"] == true {
        true => {
            let body = answers.next().ok_or("the quote's answer is missing")?;
            ask.asked.as_ref().and_then(|item| spot_in(body, item))
        }
        false => None,
    };
    let mut bodies = Vec::new();
    for root in roots {
        let body = answers.next().ok_or("an expirations answer is missing")?;
        bodies.push((root, body.clone()));
    }
    let provider = crate::provider();
    let mut body = if window.strikes == Some(0) {
        let listed = bodies
            .iter()
            .flat_map(|(root, body)| expirations_in(body, root, &window))
            .map(|(expiry, root, kind)| Expiry {
                expiry_type: kind,
                ..Expiry::listed(expiry, root, window.today)
            })
            .collect();
        chain::listing_body(&underlying, provider, spot, listed, &window, warnings)
    } else {
        let asked: Vec<(String, jiff::civil::Date)> = told["strikes"]
            .as_array()
            .ok_or("no strikes calls in the answer")?
            .iter()
            .map(|call| {
                let root = call["root"]
                    .as_str()
                    .ok_or("a strikes call names no root")?;
                let expiry = call["expiry"].as_str().and_then(|d| d.parse().ok());
                Ok((
                    root.to_string(),
                    expiry.ok_or("a strikes call names no expiry")?,
                ))
            })
            .collect::<Result<_, String>>()?;
        let rows = contracts_of(&bodies, &asked, &mut answers, &underlying)?;
        let mut rows = to_quote(rows, spot, &window);
        if rows.len() <= CHAIN_QUOTED {
            let max = crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS;
            for batch in rows.chunks_mut(max) {
                let symbols = leg_symbols(batch, &mut warnings);
                if symbols.iter().all(String::is_empty) {
                    continue;
                }
                let quotes = answers.next().ok_or("a quotes answer is missing")?;
                quote_batch(quotes, batch, &symbols, at).map_err(words)?;
            }
        }
        chain::chain_body(&underlying, provider, spot, rows, &window, warnings)
    };
    body["ts"] = json!(at);
    Ok(body)
}

/// The underlying `item`'s last price in its `quotes/` answer.
fn spot_in(body: &Value, item: &Subject) -> Option<rust_decimal::Decimal> {
    let quote = answered(body, &spell(item).ok()?).ok()?;
    px::from_json(&quote["Last"])
}

/// The contracts the roots' `options/expirations` answers and `strikes` (one answer
/// per `(root, expiry)` of `asked`, in order) list. The pairing is what the calls
/// asked, never a window recomputed.
fn contracts_of<'a>(
    bodies: &[(String, Value)],
    asked: &[(String, jiff::civil::Date)],
    strikes: &mut impl Iterator<Item = &'a Value>,
    underlying: &str,
) -> Result<Vec<ChainRow>, String> {
    let mut rows = Vec::new();
    for (root, expiry) in asked {
        let body = bodies
            .iter()
            .find_map(|(r, body)| (r == root).then_some(body))
            .ok_or_else(|| format!("no {root} expirations in the answer"))?;
        let (_, listed_root, kind) = expirations_of(body, root)
            .into_iter()
            .find(|(date, ..)| date == expiry)
            .ok_or_else(|| format!("{root} lists no {expiry}"))?;
        let answer = strikes.next().ok_or("a strikes answer is missing")?;
        for strike in strikes_of(answer) {
            for right in [OptionRight::Call, OptionRight::Put] {
                let Some(mut row) = occ_symbol(&listed_root, *expiry, strike, right)
                    .and_then(|occ| ChainRow::listing(underlying, &occ))
                else {
                    continue;
                };
                row.facts.expiry_type = kind;
                rows.push(row);
            }
        }
    }
    Ok(rows)
}

/// The contracts a chain read quotes: the asked right's, each expiry's `strikes`
/// nearest `spot`.
fn to_quote(
    mut rows: Vec<ChainRow>,
    spot: Option<rust_decimal::Decimal>,
    window: &ChainWindow,
) -> Vec<ChainRow> {
    rows.retain(|r| window.right.is_none_or(|right| right == r.right));
    match window.strikes {
        Some(n) => chain::centred(rows, spot, n),
        None => rows,
    }
}

/// The most contracts a chain read quotes, 100 a call.
const CHAIN_QUOTED: usize = 500;

/// `options/expirations`' dates inside `window`, each with the root it lists
/// (`root` where the vendor names none) and its type.
fn expirations_in(
    body: &Value,
    root: &str,
    window: &ChainWindow,
) -> Vec<(jiff::civil::Date, String, Option<ExpiryType>)> {
    let mut all = expirations_of(body, root);
    all.retain(|(date, ..)| (window.from..=window.to).contains(date));
    all
}

/// Every date `options/expirations` lists, as [`expirations_in`].
fn expirations_of(
    body: &Value,
    root: &str,
) -> Vec<(jiff::civil::Date, String, Option<ExpiryType>)> {
    body["Expirations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let date: jiff::civil::Date = e["Date"].as_str()?.get(..10)?.parse().ok()?;
            let kind = match e["Type"].as_str() {
                Some("Monthly") => Some(ExpiryType::Regular),
                Some("Weekly") => Some(ExpiryType::Weekly),
                Some("Quarterly") => Some(ExpiryType::Quarterly),
                _ => None,
            };
            let listed = e["Root"].as_str().unwrap_or(root).to_string();
            Some((date, listed, kind))
        })
        .collect()
}

/// `options/strikes`' single-leg strikes, the first of each row.
fn strikes_of(body: &Value) -> Vec<rust_decimal::Decimal> {
    body["Strikes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| px::from_json(s.as_array()?.first()?))
        .collect()
}

/// Each row's book off `quotes/{symbols}` (`fetch`), 100 a call, stamped on
/// receipt, the vendor's `TradeTime` (the last print's) its `last_ts`, which
/// dates a spread's leg (`net_book_ts`). Spelled by
/// `options_broker::leg_symbol`, the order path's own speller, so a quote and
/// an order never name two contracts; a row it refuses stays a listing and is
/// a `warnings` line.
async fn quote_chain<F: Future<Output = Result<Value, VendorError>>>(
    fetch: impl Fn(String) -> F,
    rows: &mut [ChainRow],
    warnings: &mut Vec<String>,
) -> Result<(), VendorError> {
    let max = crate::quotes::MAX_QUOTE_SNAPSHOT_SYMBOLS;
    for batch in rows.chunks_mut(max) {
        let symbols = leg_symbols(batch, warnings);
        let asked: Vec<String> = symbols.iter().filter(|s| !s.is_empty()).cloned().collect();
        if asked.is_empty() {
            continue;
        }
        let url = crate::quotes::quotes_url(&asked).map_err(ts_error)?;
        let body = fetch(url).await?;
        quote_batch(&body, batch, &symbols, taji_plugin::clock::now())?;
    }
    Ok(())
}

/// `batch`'s legs spelled for `quotes/`. An empty spelling matches no vendor
/// quote, so its row stays a listing, said in `warnings`.
fn leg_symbols(batch: &[ChainRow], warnings: &mut Vec<String>) -> Vec<String> {
    batch
        .iter()
        .map(|r| {
            crate::options_broker::leg_symbol(&r.instrument()).unwrap_or_else(|e| {
                warnings.push(format!("tradestation: {e}"));
                String::new()
            })
        })
        .collect()
}

/// One `quotes/{symbols}` body onto the rows `symbols` spells, in order. A leg
/// the vendor refused, delayed or left out stays a listing.
pub fn quote_batch(
    body: &Value,
    rows: &mut [ChainRow],
    symbols: &[String],
    at: jiff::Timestamp,
) -> Result<(), VendorError> {
    let quotes = crate::quotes::decode_quotes_response(body).map_err(ts_error)?;
    for (row, symbol) in rows.iter_mut().zip(symbols) {
        if let Some(q) = quotes.resolved.iter().find(|q| &q.symbol == symbol)
            && let Err(why) = quoted(row, q, at)
        {
            log::warn!("tradestation: {} stays a listing ({why})", row.contract);
        }
    }
    Ok(())
}

/// One vendor quote onto its row; a side of `0` is no side.
///
/// # Errors
/// A fractional count ([`read::whole_count`]), the row untouched.
fn quoted(row: &mut ChainRow, q: &crate::quotes::Quote, at: jiff::Timestamp) -> Result<(), String> {
    let count = |v| read::whole_count(Some(v));
    let (volume, open_interest) = (count(q.volume)?, count(q.daily_open_interest)?);
    row.ts = Some(at);
    row.last_ts = jiff::Timestamp::from_microsecond(q.trade_time.timestamp_micros()).ok();
    row.bid = Some(q.bid).filter(|p| *p > rust_decimal::Decimal::ZERO);
    row.ask = Some(q.ask).filter(|p| *p > rust_decimal::Decimal::ZERO);
    row.last = Some(q.last);
    row.volume = volume;
    row.open_interest = open_interest;
    row.mid = row.clone().with_mid().mid;
    Ok(())
}

/// The legs off `quotes/{symbols}` ([`quote_chain`]), each spelled
/// TradeStation's way, each leg's figures off its own one-leg spread stream
/// ([`leg_greeks`]), each leg's facts its `instrument` row through
/// [`Cx::instrument_facts`], held the session: a net costs one quote call
/// and one stream per leg.
async fn quote_legs(ts: &TradeStation, cx: &Cx, rows: &mut [ChainRow]) -> Result<(), VendorError> {
    let client = &ts.client(cx)?;
    legs_quoted(
        rows,
        move |url: String| async move { fetch(cx, client, &url).await },
        move |legs: SpreadLegs| async move { spread_frame(client, &legs).await },
        move |instrument: Instrument| async move { cx.instrument_facts(&instrument).await },
    )
    .await
}

async fn legs_quoted<Q, G, A>(
    rows: &mut [ChainRow],
    fetch: impl Fn(String) -> Q,
    frame: impl Fn(SpreadLegs) -> G,
    facts: impl Fn(Instrument) -> A,
) -> Result<(), VendorError>
where
    Q: Future<Output = Result<Value, VendorError>>,
    G: Future<Output = Result<Value, VendorError>>,
    A: Future<Output = Facts>,
{
    let mut refused = Vec::new();
    quote_chain(fetch, rows, &mut refused).await?;
    if !refused.is_empty() {
        return Err(VendorError::Vendor(refused.join("; ")));
    }
    for row in rows.iter_mut() {
        if let Err(e) = leg_greeks(row, &frame).await {
            log::warn!("hub: no TradeStation figures for {}: {e}", row.contract);
        }
        row.facts = facts(row.instrument()).await;
    }
    Ok(())
}

/// The vendor's figures ride its streams only, never `quotes/`: a one-leg
/// spread stream's frame carries that leg's greeks, `TheoreticalValue`,
/// `StandardDeviation` and probabilities.
async fn leg_greeks<G: Future<Output = Result<Value, VendorError>>>(
    row: &mut ChainRow,
    frame: &impl Fn(SpreadLegs) -> G,
) -> Result<(), VendorError> {
    let symbol = crate::options_broker::leg_symbol(&row.instrument())
        .map_err(|e| VendorError::Vendor(e.to_string()))?;
    let legs = SpreadLegs::new(vec![
        SpreadLeg::new(SpreadLegDirection::Long, symbol).map_err(ts_error)?,
    ])
    .map_err(ts_error)?;
    let frame = frame(legs.clone()).await?;
    crate::quotes::decode_spread_quote(&frame)
        .and_then(|quote| quote.verify_echo(&legs))
        .map_err(ts_error)?;
    row.iv = px::from_json(&frame["ImpliedVolatility"]);
    row.delta = px::from_json(&frame["Delta"]);
    row.gamma = px::from_json(&frame["Gamma"]);
    row.theta = px::from_json(&frame["Theta"]);
    row.vega = px::from_json(&frame["Vega"]);
    row.rho = px::from_json(&frame["Rho"]);
    row.theo = px::from_json(&frame["TheoreticalValue"]);
    row.std_dev = px::from_json(&frame["StandardDeviation"]);
    row.probability = probability(&frame);
    Ok(())
}

/// The first quote frame on `legs`' spread stream, greeks enabled, within
/// [`LEG_FRAME_WAIT`]; the connection closes on return.
async fn spread_frame(client: &TsClient, legs: &SpreadLegs) -> Result<Value, VendorError> {
    let url = crate::quotes::spread_stream_url(legs, SpreadGreeksRequest::Enabled);
    let first = async {
        let mut resp = client.get_stream(&url).await?;
        let mut reader = FrameReader::new();
        while let Some(bytes) = resp.chunk().await? {
            for frame in reader.push(&bytes)? {
                let v = frame.into_data()?;
                if v.get("Heartbeat").is_none() && v.get("StreamStatus").is_none() {
                    return Ok(Some(v));
                }
            }
        }
        Ok::<_, TsError>(None)
    };
    match tokio::time::timeout(LEG_FRAME_WAIT, first).await {
        Ok(Ok(Some(frame))) => Ok(frame),
        Ok(Ok(None)) => Err(VendorError::Vendor(
            "the spread stream ended unanswered".into(),
        )),
        Ok(Err(e)) => Err(ts_error(e)),
        Err(_) => Err(VendorError::Vendor(format!(
            "no spread frame in {} s",
            LEG_FRAME_WAIT.as_secs()
        ))),
    }
}

const LEG_FRAME_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// An option leg's OCC root, its underlying field.
fn id_root(instrument: &Instrument) -> String {
    match instrument {
        Instrument::Option { root, .. } => root.clone(),
        other => other.id(),
    }
}

/// The search's `FutureOption` rows as the future's chain inside the ask's
/// window: the contract spelled as the vendor's `Name` (`NQZ26 C30750`), its
/// expiry `ExpirationDate`'s New York date; no quote, so no spot. The vendor's
/// row cap is unmeasured, so nothing here claims the chain is whole.
fn future_chain(search: &Value, ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let words = |e: VendorError| e.to_string();
    let (underlying, _) = read::underlying(ask).map_err(words)?;
    let window = read::chain_window(ask, at_utc).map_err(words)?;
    let rows = future_options(search, &underlying);
    let provider = crate::provider();
    let mut body = chain::chain_body(&underlying, provider, None, rows, &window, Vec::new());
    body["ts"] = json!(jiff::Timestamp::from_second(at_utc).map_err(|e| e.to_string())?);
    Ok(body)
}

/// The search's `FutureOption` rows as listings under `underlying`.
fn future_options(search: &Value, underlying: &str) -> Vec<ChainRow> {
    search
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["Category"] == "FutureOption")
        .filter_map(|row| {
            let expiry = jiff::Timestamp::from_millisecond(vendor_ms(&row["ExpirationDate"])?)
                .ok()?
                .in_tz("America/New_York")
                .ok()?
                .date();
            let mut listed = ChainRow::new(
                read::text(&row["Name"])?,
                underlying,
                read::text(&row["Root"])?,
                expiry,
                px::from_json(&row["StrikePrice"])?,
                right_of(&row["OptionType"])?,
            );
            listed.facts.multiplier = px::from_json(&row["PointValue"]);
            Some(listed)
        })
        .collect()
}

/// The pairs whose name holds `search`, case-blind; every pair for an empty one.
fn pairs_found(pairs: &Value, search: &str) -> Value {
    let search = search.to_ascii_uppercase();
    let rows: Vec<Value> = pairs["SymbolNames"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| name.contains(&search))
        .map(|name| json!({"symbol": name, "tradable": false}))
        .collect();
    json!({ "rows": rows })
}

/// The contracts a v2 search on a root lists, in the vendor's order: the
/// `Future` rows' `Name` spelled as a dated contract or as the root's own
/// continuous one (`@MNQ`; not `@MNQZ26` nor the `.D` session variants it
/// also lists), at most one symbols batch.
fn listed(search: &Value) -> Vec<String> {
    search
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["Category"] == "Future")
        .filter_map(|row| row["Name"].as_str())
        .filter(|name| {
            taji_plugin::vendor::brokerage::is_dated_future(name)
                || (taji_plugin::vendor::brokerage::is_continuous(name)
                    && !name.ends_with(".D")
                    && !taji_plugin::vendor::brokerage::is_dated_future(
                        name.trim_start_matches('@'),
                    ))
        })
        .map(str::to_string)
        .take(crate::symbols::MAX_SYMBOL_DETAIL_SYMBOLS)
        .collect()
}

/// A root's search: its continuous row first and never orderable, then the
/// dated rows in the vendor's order.
fn continuous_first(rows: Vec<Value>) -> Vec<Value> {
    let (mut continuous, dated): (Vec<Value>, Vec<Value>) = rows.into_iter().partition(|row| {
        row["symbol"]
            .as_str()
            .is_some_and(taji_plugin::vendor::brokerage::is_continuous)
    });
    for row in &mut continuous {
        row["tradable"] = false.into();
    }
    continuous.extend(dated);
    continuous
}

/// A one-symbol `symbols` batch as the `instrument` row ([`trade_as`]), its
/// contract's expiry read off `contract`, that contract's own batch; a
/// symbol the vendor lists under `Errors` is another provider's to answer.
fn instrument(body: &Value, contract: Option<&Value>, now: i64) -> Result<Value, VendorError> {
    let mut found = rows(body, now)?;
    if found.is_empty() {
        return Err(VendorError::NoSource(DataProduct::Instrument.wire().into()));
    }
    found.truncate(1);
    let dated = contract.map_or(Ok(Vec::new()), |batch| rows(batch, now))?;
    trade_as(&mut found, &dated);
    Ok(json!({ "rows": found }))
}

/// Each continuous row in `found` trades as the contract its `Underlying`
/// names now (`NQZ26` for `@NQ`) through that contract's `ExpirationDate`
/// among `dated`'s rows, else no stated date: the one read's row and a
/// root's listing's alike.
fn trade_as(found: &mut [Value], dated: &[Value]) {
    for row in found {
        let raw = &row["raw"];
        let Some(contract) = raw["Underlying"]
            .as_str()
            .filter(|_| {
                raw["Symbol"]
                    .as_str()
                    .is_some_and(taji_plugin::vendor::brokerage::is_continuous)
            })
            .map(canonical_symbol)
        else {
            continue;
        };
        row["until"] = dated
            .iter()
            .find(|held| held["symbol"] == contract.as_str())
            .map_or(Value::Null, |held| held["expiry"].clone());
        row["trades_as"] = Subject::of_row(InstrumentClass::Future, &contract)
            .map_or(Value::Null, |item| item.to_string().into());
    }
}

/// A `symbols` batch's resolved rows, each the symbol's details as the
/// `instrument` row, which a search row is too: its `facts` the vendor's
/// `PointValue`, `Increment` or `IncrementSchedule`, and `QuantityFormat`.
fn rows(body: &Value, now: i64) -> Result<Vec<Value>, VendorError> {
    let batch = crate::symbols::decode_symbols_response(body).map_err(ts_error)?;
    let figure = |x: f64| px::from_json(&Value::from(x)).map(|d| d.normalize());
    Ok(batch
        .resolved
        .into_iter()
        .map(|detail| {
            let schedule: Option<Vec<facts::Rung>> = detail
                .tick_schedule
                .iter()
                .map(|(from, increment)| {
                    Some(facts::Rung {
                        from: figure(*from)?,
                        increment: figure(*increment)?,
                    })
                })
                .collect();
            let stated = Facts {
                multiplier: detail.multiplier.and_then(figure),
                ticks: schedule
                    .filter(|rungs| !rungs.is_empty())
                    .map(facts::Ticks)
                    .or_else(|| detail.tick.and_then(figure).map(facts::Ticks::one)),
                qty_step: detail.qty_increment.and_then(figure),
                min_qty: detail.min_qty.and_then(figure),
                ..Facts::default()
            };
            json!({
                "ts_utc": now,
                "symbol": crypto_pair(&detail.raw)
                    .unwrap_or_else(|| canonical_symbol(&detail.symbol)),
                "exchange": detail.exchange,
                "name": detail.raw["Description"],
                "expiry": detail.expiration.map(|date| date.to_string()),
                "facts": stated,
                "max_qty": null,
                "min_notional": null,
                "tradable": null,
                "halted": null,
                "shortable": null,
                "easy_to_borrow": null,
                "fractionable": null,
                "raw": detail.raw,
            })
        })
        .collect())
}

/// The vendor's search or suggest rows as sent; the OpenAPI types neither.
fn suggested(body: Value) -> Result<Value, VendorError> {
    if !body.is_array() {
        return Err(VendorError::Vendor("suggest answered a non-array".into()));
    }
    Ok(json!({ "rows": body }))
}

/// A v2 symbol list's members as listing rows, in the vendor's order; the
/// list's own index, which the vendor lists first (`$INX` on `SP500`), is not
/// a member. The first `limit`.
fn members(answer: &Value, limit: Option<usize>) -> Vec<Value> {
    answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row["Name"].as_str()?, row)))
        .filter(|(name, _)| !name.starts_with('$'))
        .take(limit.unwrap_or(usize::MAX))
        .map(|(name, row)| {
            json!({
                "symbol": canonical_symbol(name),
                "exchange": row["Exchange"],
                "name": row["Description"],
                "tradable": null,
                "expiry": null,
                "facts": {},
            })
        })
        .collect()
}

/// The v2 symbol lists whose `ID` or `Name` holds `text`, case-blind, `all`
/// every one, each a row of `kind` `list` whose `symbol` is the id `members`
/// takes. The first `limit`.
fn symbol_lists(catalog: &Value, text: &str, limit: Option<usize>) -> Vec<Value> {
    let text = text.to_lowercase();
    let holds = |field: &Value| {
        field
            .as_str()
            .is_some_and(|f| f.to_lowercase().contains(&text))
    };
    catalog
        .as_array()
        .into_iter()
        .flatten()
        .filter(|list| list["ID"].is_string())
        .filter(|list| text == "all" || holds(&list["ID"]) || holds(&list["Name"]))
        .take(limit.unwrap_or(usize::MAX))
        .map(|list| {
            json!({
                "symbol": list["ID"],
                "name": list["Name"],
                "kind": "list",
                "category": list["Category"],
                "subcategory": list["Subcategory"],
                "path": list["Path"],
                "tradable": false,
                "expiry": null,
                "facts": {},
            })
        })
        .collect()
}

/// An index search's rows, each `Name` in Taji's spelling (`$SPX.X` is `$SPX`).
fn index_found(body: Value) -> Result<Value, VendorError> {
    let mut found = suggested(body)?;
    for row in found["rows"].as_array_mut().into_iter().flatten() {
        if let Some(name) = row["Name"].as_str() {
            row["Name"] = canonical_symbol(name).into();
        }
    }
    Ok(found)
}

/// The one quote object in a snapshot body, or the vendor's refusal of it.
fn answered(body: &Value, symbol: &str) -> Result<Value, VendorError> {
    let batch = crate::quotes::decode_quotes_response(body).map_err(ts_error)?;
    if let Some(refused) = batch.refused.first() {
        return Err(VendorError::Vendor(format!(
            "TradeStation refused {symbol}: {:?}",
            refused.reason
        )));
    }
    body["Quotes"]
        .as_array()
        .and_then(|quotes| quotes.first())
        .cloned()
        .ok_or_else(|| VendorError::Vendor(format!("TradeStation holds no quote for {symbol}")))
}

/// The pair a crypto symbol-details entry states. The vendor classes
/// `BTCUSD` (on `GDAX`) `FOREX` as it does `EURUSD`; `Currency` is the quote
/// side, and a base that is no fiat code ([`InstrumentClass::of_symbol`]) makes
/// the pair crypto, spelled `BTC/USD`.
fn crypto_pair(entry: &Value) -> Option<String> {
    if entry["AssetType"] != "FOREX" {
        return None;
    }
    slashed(entry["Symbol"].as_str()?, entry["Currency"].as_str()?)
}

/// `symbol` spelled `BASE/QUOTE` where it is a crypto pair quoted in `quote`.
fn slashed(symbol: &str, quote: &str) -> Option<String> {
    let symbol = symbol.trim().to_ascii_uppercase();
    let quote = quote.trim().to_ascii_uppercase();
    let base = symbol
        .strip_suffix(quote.as_str())
        .filter(|b| !b.is_empty())?;
    let pair = format!("{base}/{quote}");
    (InstrumentClass::of_symbol(&pair) == InstrumentClass::Crypto).then_some(pair)
}

/// An entry's `AssetType` as the class and kind words; a bond has no class.
fn class_kind(entry: &Value) -> (Option<InstrumentClass>, Option<String>) {
    let asset_type = &entry["AssetType"];
    let class = match asset_type.as_str() {
        Some("STOCK" | "MUTUALFUND" | "MONEYMARKETFUND") => Some(InstrumentClass::Equity),
        Some("INDEX") => Some(InstrumentClass::Index),
        Some("FUTURE") => Some(InstrumentClass::Future),
        Some("STOCKOPTION" | "INDEXOPTION") => Some(InstrumentClass::Option),
        Some("FUTUREOPTION") => Some(InstrumentClass::FutureOption),
        Some("FOREX") if crypto_pair(entry).is_some() => Some(InstrumentClass::Crypto),
        Some("FOREX") => Some(InstrumentClass::Forex),
        _ => None,
    };
    (class, kind_of(asset_type, class).and_then(kind_word))
}

/// The kind `AssetType` states: a fund or a bond, else the class's own (an
/// equity's `STOCK` covers ETFs, so it states none).
fn kind_of(asset_type: &Value, class: Option<InstrumentClass>) -> Option<Kind> {
    match asset_type.as_str() {
        Some("MUTUALFUND" | "MONEYMARKETFUND") => Some(Kind::Fund),
        Some("BOND") => Some(Kind::Bond),
        _ => class.and_then(Kind::of_class),
    }
}

/// The `PriceFormat` block's display: decimals, or 1/`Fraction` parts.
fn price_format(format: &Value) -> Option<PriceFormat> {
    let part = |key: &str| format[key].as_str().and_then(|n| n.parse().ok());
    match format["Format"].as_str() {
        Some("Decimal") => Some(PriceFormat {
            decimals: part("Decimals"),
            fraction: None,
        }),
        Some("Fraction" | "SubFraction") => Some(PriceFormat {
            decimals: None,
            fraction: part("Fraction"),
        }),
        _ => None,
    }
}

/// A v2 `/Date(ms)/` stamp as epoch milliseconds.
fn vendor_ms(value: &Value) -> Option<i64> {
    value
        .as_str()?
        .strip_prefix("/Date(")?
        .strip_suffix(")/")?
        .parse()
        .ok()
}

fn kind_word(kind: Kind) -> Option<String> {
    serde_json::to_value(kind).ok()?.as_str().map(str::to_owned)
}

/// A vendor `ExpirationDate` (`2026-03-20T00:00:00Z`, the time ignored); the
/// year-1 sentinel of a continuous symbol is no date.
fn expiry_date(value: &Value) -> Option<NaiveDate> {
    let date: NaiveDate = value.as_str()?.get(..10)?.parse().ok()?;
    (date.year() > 1).then_some(date)
}

fn right_of(value: &Value) -> Option<OptionRight> {
    match value.as_str()?.to_ascii_lowercase().as_str() {
        "call" => Some(OptionRight::Call),
        "put" => Some(OptionRight::Put),
        _ => None,
    }
}

fn right_word(value: &Value) -> Option<String> {
    Some(
        match right_of(value)? {
            OptionRight::Call => "call",
            OptionRight::Put => "put",
        }
        .to_owned(),
    )
}

/// The `symbols` batch's resolved entries, each with a `Symbol`.
fn symbol_entries(raw: &Value) -> impl Iterator<Item = (String, &Value)> {
    raw["Symbols"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let symbol = read::text(&entry["Symbol"])?;
            Some((
                crypto_pair(entry).unwrap_or_else(|| canonical_symbol(&symbol)),
                entry,
            ))
        })
}

/// A `symbols` batch (`GET /v3/marketdata/symbols`, now only) as `instrument`
/// rows. `tick_size` is `Simple`'s `Increment` or the lowest rung of
/// `Schedule`, whose rungs are `tick_schedule`; `PointValue` is the
/// multiplier. The batch states no listing, halt or tradability. The venue's
/// `Exchange` is its name, not a MIC. `Errors` entries are no rows.
pub(crate) fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
    symbol_entries(raw)
        .map(|(symbol, entry)| {
            let (class, kind) = class_kind(entry);
            let format = &entry["PriceFormat"];
            let mut rungs: Vec<reference::TickRung> = format["IncrementSchedule"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|rung| {
                    Some(reference::TickRung {
                        from: px::from_json(&rung["StartsAt"])?,
                        increment: px::from_json(&rung["Increment"])?,
                    })
                })
                .collect::<Option<_>>()
                .unwrap_or_default();
            rungs.sort_by_key(|rung| rung.from);
            let scheduled = format["IncrementStyle"] == "Schedule";
            let tick_size = if scheduled {
                rungs.first().map(|rung| rung.increment)
            } else {
                px::from_json(&format["Increment"])
            };
            reference::instrument::Row {
                symbol,
                knowable_utc: reference::knowable(None, None, first_seen),
                class: class.map(|c| c.wire().to_owned()),
                kind,
                exchange: read::text(&entry["Exchange"]),
                currency: read::text(&entry["Currency"]),
                tick_size,
                tick_schedule: if scheduled { rungs } else { Vec::new() },
                multiplier: px::from_json(&format["PointValue"]),
                quantity_step: px::from_json(&entry["QuantityFormat"]["Increment"]),
                min_quantity: px::from_json(&entry["QuantityFormat"]["MinimumTradeQuantity"]),
                expiry_date: expiry_date(&entry["ExpirationDate"]),
                underlying: read::text(&entry["Underlying"]),
                strike: px::from_json(&entry["StrikePrice"]),
                right: right_word(&entry["OptionType"]),
                ..Default::default()
            }
        })
        .collect()
}

/// A `symbols` batch as `details` rows: the symbol-info block (name,
/// exchange, currency, country, price display, contract terms); the vendor
/// states no profile statistic. `country` is spelled `US` only for
/// `United States`, the one name Taji reads. A quote (an entry with
/// `High52Week` or `Low52Week`) maps the 52-week range and its UTC dates alone.
pub(crate) fn details_rows(raw: &Value, first_seen: i64) -> Vec<reference::details::Row> {
    symbol_entries(raw)
        .map(|(symbol, entry)| {
            if entry.get("High52Week").is_some() || entry.get("Low52Week").is_some() {
                let figure = |key: &str| px::from_json(&entry[key]).filter(|n| !n.is_zero());
                let date = |key: &str| {
                    let at = entry[key].as_str()?;
                    Some(
                        chrono::DateTime::parse_from_rfc3339(at)
                            .ok()?
                            .naive_utc()
                            .date(),
                    )
                };
                return reference::details::Row {
                    symbol,
                    knowable_utc: reference::knowable(None, None, first_seen),
                    high_52w: figure("High52Week"),
                    low_52w: figure("Low52Week"),
                    high_52w_date: date("High52WeekTimestamp"),
                    low_52w_date: date("Low52WeekTimestamp"),
                    ..Default::default()
                };
            }
            let (class, kind) = class_kind(entry);
            let format = &entry["PriceFormat"];
            let display = price_format(format).unwrap_or_default();
            reference::details::Row {
                symbol,
                knowable_utc: reference::knowable(None, None, first_seen),
                name: read::text(&entry["Description"]),
                kind,
                exchange: read::text(&entry["Exchange"]),
                currency: read::text(&entry["Currency"]),
                // A pair's `Country` is its quote currency's (`EURUSD` states it too).
                country: (entry["Country"] == "United States"
                    && class != Some(InstrumentClass::Crypto))
                .then(|| "US".into()),
                price_decimals: display.decimals.map(i64::from),
                price_fraction: display.fraction.map(i64::from),
                expiry_date: expiry_date(&entry["ExpirationDate"]),
                underlying: read::text(&entry["Underlying"]),
                strike: px::from_json(&entry["StrikePrice"]),
                right: right_word(&entry["OptionType"]),
                ..Default::default()
            }
        })
        .collect()
}

/// A quote's `statistics` rows, one per figure it states: the 52-week
/// extremes (`ts_ref` their stamp), the session `VWAP`, a future's `MaxPrice`
/// and `MinPrice` (its daily limits) and `DailyOpenInterest`. A figure that
/// does not parse, is `0` (`$SPX.X` answers `"VWAP": "0"`) or, for the open
/// interest, is no whole count, has no row. Every row is initiated at
/// `first_seen`.
pub(crate) fn statistics_rows(raw: &Value, first_seen: i64) -> Vec<reference::statistics::Row> {
    use reference::Stat;
    let Some(init) = first_seen.checked_mul(1_000_000_000) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (symbol, quote) in symbol_entries(raw) {
        let figure = |key: &str| px::from_json(&quote[key]).filter(|n| !n.is_zero());
        let mut push = |stat, price, quantity, ts_ref| {
            out.push(reference::statistics::Row {
                symbol: symbol.clone(),
                ts_event: init,
                ts_init: init,
                ts_ref,
                stat: Some(stat),
                price,
                quantity,
                ..Default::default()
            });
        };
        for (stat, key, stamp) in [
            (Stat::High52w, "High52Week", Some("High52WeekTimestamp")),
            (Stat::Low52w, "Low52Week", Some("Low52WeekTimestamp")),
            (Stat::Vwap, "VWAP", None),
            (Stat::HighLimit, "MaxPrice", None),
            (Stat::LowLimit, "MinPrice", None),
        ] {
            if let Some(price) = figure(key) {
                let ts_ref = stamp.and_then(|k| ticks::rfc3339_ns(&quote[k]));
                push(stat, Some(price), None, ts_ref);
            }
        }
        if let Ok(Some(count)) = read::count(&quote["DailyOpenInterest"])
            && count > 0
        {
            push(Stat::OpenInterest, None, Some(count.into()), None);
        }
    }
    out
}

/// The v2 search or suggest answer (an array of `Name`, `Category` rows,
/// now only) or a symbol-named list (`{"SymbolNames", "class"}`: crypto pairs,
/// a symbol list's members, a root's futures) as `search` rows. The v2
/// `Category` is the class, a list's is the one it was read as; a pair names no
/// exchange and is spelled `BTC/USD` (the list is USD-quoted, SIM 2026-09-24).
/// A row without a `Name` is dropped.
pub(crate) fn search_rows(raw: &Value, first_seen: i64) -> Vec<reference::search::Row> {
    let provider = Some(crate::provider().wire().to_owned());
    let knowable_utc = reference::knowable(None, None, first_seen);
    let word = |class: InstrumentClass| {
        (
            Some(class.wire().to_owned()),
            Kind::of_class(class).and_then(kind_word),
        )
    };
    if let Some(pairs) = raw["SymbolNames"].as_array() {
        let read_as = raw["class"].as_str().and_then(InstrumentClass::of_wire);
        let (class, kind) = read_as.map_or((None, None), word);
        return pairs
            .iter()
            .filter_map(read::text)
            .map(|name| reference::search::Row {
                symbol: (read_as == Some(InstrumentClass::Crypto))
                    .then(|| slashed(&name, "USD"))
                    .flatten()
                    .unwrap_or_else(|| canonical_symbol(&name)),
                knowable_utc,
                provider: provider.clone(),
                class: class.clone(),
                kind: kind.clone(),
                ..Default::default()
            })
            .collect();
    }
    raw.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let name = read::text(&row["Name"])?;
            let (class, kind) = match row["Category"].as_str()?.to_ascii_lowercase().as_str() {
                "stock" => word(InstrumentClass::Equity),
                "index" => word(InstrumentClass::Index),
                "future" => word(InstrumentClass::Future),
                "futureoption" => word(InstrumentClass::FutureOption),
                "stockoption" | "indexoption" => word(InstrumentClass::Option),
                "crypto" => word(InstrumentClass::Crypto),
                "forex" => word(InstrumentClass::Forex),
                _ => (None, None),
            };
            let expiry_date = vendor_ms(&row["ExpirationDate"])
                .and_then(|ms| jiff::Timestamp::from_second(ms / 1000).ok())
                .and_then(|ts| ts.in_tz("America/New_York").ok())
                .and_then(|z| {
                    let d = z.date();
                    chrono::NaiveDate::from_ymd_opt(
                        i32::from(d.year()),
                        u32::from(d.month().unsigned_abs()),
                        u32::from(d.day().unsigned_abs()),
                    )
                })
                .filter(|date| date.year() > 1);
            Some(reference::search::Row {
                symbol: canonical_symbol(&name),
                knowable_utc,
                provider: provider.clone(),
                name: read::text(&row["Description"]),
                class,
                kind,
                exchange: read::text(&row["Exchange"]),
                underlying: read::text(&row["Underlying"]),
                expiry_date,
                ..Default::default()
            })
        })
        .collect()
}

/// A `stream/marketdepth/aggregates` frame (`{Bids, Asks}` of `{Price,
/// TotalSize, TotalOrderCount, LatestTime, ..}`, one per price, best first) of
/// `symbol` as `depth` rows, level 0 the best price on each side, stamped at
/// the level's `LatestTime` (venue time). A zero-size level is no level; one
/// without a price or time is dropped. `received` is the receive second the
/// stream floored, so `ts_init` is the next second's start: never before Taji
/// held the book.
pub(crate) fn depth_rows(raw: &Value, symbol: &str, received: i64) -> Vec<reference::depth::Row> {
    let ns = |secs: i64| secs.checked_mul(1_000_000_000).filter(|ns| *ns > 0);
    let Some(ts_init) = received.checked_add(1).and_then(ns) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (side, key) in [("bid", "Bids"), ("ask", "Asks")] {
        let mut level = 0;
        for entry in raw[key].as_array().into_iter().flatten() {
            let at = entry["LatestTime"]
                .as_str()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .and_then(|t| t.timestamp_nanos_opt())
                .filter(|ns| *ns > 0);
            let (Some(ts_event), Some(price)) = (at, px::from_json(&entry["Price"])) else {
                continue;
            };
            let size = px::from_json(&entry["TotalSize"]);
            if size == Some(rust_decimal::Decimal::ZERO) {
                continue;
            }
            out.push(reference::depth::Row {
                symbol: symbol.to_owned(),
                ts_event,
                ts_init,
                side: Some(side.to_owned()),
                level,
                price: Some(price),
                size,
                count: entry["TotalOrderCount"].as_i64(),
                ..Default::default()
            });
            level += 1;
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use taji_plugin::vendor::brokerage::read::Filled;

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    pub(crate) fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        taji_plugin::vendor::assert_fills(
            &super::FACTS,
            class,
            product,
            rows.iter().flat_map(R::filled),
        );
    }

    #[test]
    fn depth_states_its_book_scope() {
        use taji_plugin::vendor::BookScope;
        use taji_plugin::vendor::brokerage::InstrumentClass::{Equity, Future, Option};
        let none = BookScope {
            levels: None,
            venues: None,
        };
        let ten = BookScope {
            levels: Some(10),
            venues: None,
        };
        assert_eq!(
            super::FACTS.book,
            &[(Equity, none), (Future, ten), (Option, none)]
        );
    }

    /// A real-time quote seats its class real-time, a delayed one delayed by
    /// its exchange's rule, a `Not entitled` error refused, and an unasked
    /// class nothing.
    #[test]
    fn a_probes_quotes_seat_each_classs_grant() {
        use taji_plugin::vendor::brokerage::InstrumentClass::{Equity, Future, Index, Option};
        use taji_plugin::vendor::brokerage::data_request::Access;
        let quote = |symbol: &str, delayed: bool| {
            serde_json::json!({
                "Symbol": symbol, "Bid": "1", "BidSize": "1", "Ask": "1", "AskSize": "1",
                "Last": "1", "LastSize": "1", "Volume": "1", "DailyOpenInterest": "0",
                "TradeTime": "2026-11-19T15:00:00Z",
                "MarketFlags": {"IsBats": false, "IsDelayed": delayed, "IsHalted": false, "IsHardToBorrow": false},
            })
        };
        let body = serde_json::json!({
            "Quotes": [quote("AAPL", false), quote("@ES", true)],
            "Errors": [{"Symbol": "$SPX.X", "Error": "Not entitled"}],
        });
        let probed = [
            ("AAPL".to_string(), Equity),
            ("$SPX.X".to_string(), Index),
            ("@ES".to_string(), Future),
        ];
        let grants = super::grants_of(&body, &probed).expect("decoded");
        let access = |class| grants[&class].as_ref().and_then(|g| g.access);
        assert_eq!(access(Equity), Some(Access::Realtime));
        assert_eq!(access(Index), Some(Access::Refused));
        assert_eq!(access(Future), Some(Access::Delayed { late_s: 600 }));
        assert!(!grants.contains_key(&Option));
    }

    /// The vendor's depth refusal is the plan's; a 401 of any other words, or
    /// another status, is not.
    #[test]
    fn a_401_not_entitled_is_the_plans_refusal() {
        let api = |status, message: &str| TsError::Api {
            status,
            message: message.into(),
        };
        assert!(super::entitlement_refused(&api(
            401,
            "Unauthorized: Market depth is not entitled."
        )));
        assert!(!super::entitlement_refused(&api(
            401,
            "Unauthorized: token expired"
        )));
        assert!(!super::entitlement_refused(&api(
            403,
            "Market depth is not entitled."
        )));
        assert!(!super::entitlement_refused(&TsError::InvalidRequest(
            "not entitled".into()
        )));
        assert!(super::entitlement_refused(&TsError::StreamControl {
            status: Some(401),
            message: "not entitled".into(),
        }));
    }

    /// A REST read's 401 `not entitled` is the plan's refusal; an expired
    /// token's 401 is the vendor's error.
    #[test]
    fn a_401_not_entitled_read_is_a_plan_refusal() {
        let api = |message: &str| TsError::Api {
            status: 401,
            message: message.into(),
        };
        assert!(matches!(
            super::ts_error(api("Unauthorized: Market depth is not entitled.")),
            taji_plugin::vendor::VendorError::PlanRefused(_)
        ));
        assert!(matches!(
            super::ts_error(api("Unauthorized: token expired")),
            taji_plugin::vendor::VendorError::Vendor(_)
        ));
    }

    use serde_json::{Value, json};

    use std::sync::{Arc, Mutex};

    use crate::error::TsError;
    use futures_util::StreamExt;
    use tokio::sync::{broadcast, mpsc};

    use super::{
        COALESCE, ChainWindow, ExpiryType, Msg, Opener, REOPEN_GAP, Routes, answered, chain_row,
        connection, contracts_of, depth_rows, details_rows, expirations_in, future_options,
        futures_criteria, index_found, instrument, instrument_rows, join, leg_symbols, listed,
        pairs_found, quote_batch, quote_ticks, read_or_stall, rows, search_rows, spawn_groups,
        statistics_rows, strikes_of, suggested, tickbar_print,
    };
    use taji_plugin::vendor::brokerage::reference;
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass, QuoteTick};
    use taji_plugin::vendor::{TickEvent, TickRx, tick_channel};

    /// A silent stream stalls inside its session and waits out the night:
    /// Globex is shut at 17:30 ET.
    #[tokio::test(start_paused = true)]
    async fn silence_is_a_stall_only_while_the_market_trades() {
        let deadline = std::time::Duration::from_secs(30);
        // Tue 2026-09-15, EDT.
        let (shut, open) = (1_789_507_800, 1_789_480_800);
        let trading =
            |now| move || taji_trading::hub::trade_live("ESZ26", InstrumentClass::Future, now);
        let silent = read_or_stall(std::future::pending::<()>(), deadline, trading(shut));
        assert!(
            tokio::time::timeout(deadline * 4, silent).await.is_err(),
            "silence at 17:30 ET read as a stall"
        );
        let silent = read_or_stall(std::future::pending::<()>(), deadline, trading(open));
        assert!(matches!(
            silent.await,
            Err(crate::error::TsError::StreamStalled { .. })
        ));
    }

    /// The window's ask is the URL's strikes and right, and a row beyond
    /// them (the vendor's 50 spreads either side reach past) is dropped.
    #[test]
    fn a_chain_ask_narrows_the_stream_and_its_rows() {
        let ask = taji_plugin::vendor::TickAsk {
            class: InstrumentClass::Option,
            product: taji_plugin::vendor::brokerage::DataProduct::Chains,
            asked: "index:$SPX.X".parse().unwrap(),
            from: None,
            expiry: Some(jiff::civil::date(2026, 12, 8)),
            right: Some(taji_plugin::vendor::brokerage::OptionRight::Put),
            strike_min: Some(7400.into()),
            strike_max: Some(7420.into()),
            words: Default::default(),
            session: taji_plugin::vendor::brokerage::EquitySession::Regular,
        };
        assert!(super::chain_url(&ask).unwrap().ends_with(
            "?expiration=12-08-2026&optionType=Put&priceCenter=7410&strikeProximity=50"
        ));
        let row = |strike: u32, right: char| {
            let symbol = format!("SPXW 261208{right}{strike}");
            let frame =
                json!({"Legs": [{"Symbol": symbol}], "Volume": "0", "DailyOpenInterest": "0"});
            super::chain_row(&frame, 0).unwrap()
        };
        assert!(!ask.narrows(&row(7410, 'P')));
        assert!(ask.narrows(&row(7430, 'P')));
        assert!(ask.narrows(&row(7410, 'C')));
    }

    #[test]
    fn a_roots_futures_are_searched_under_fu() {
        assert_eq!(futures_criteria(" mnq "), "C=FU&R=MNQ");
    }

    /// A root's search lists its dated `Future` rows, not its options.
    #[test]
    fn a_roots_listing_is_its_future_rows() {
        let search = json!([
            {"Name": "MNQZ26", "Category": "Future"},
            {"Name": "MNQZ26 C30750", "Category": "FutureOption"},
            {"Name": "MNQH27", "Category": "Future"},
        ]);
        assert_eq!(listed(&search), ["MNQZ26", "MNQH27"]);
        assert!(listed(&json!({"Error": "none"})).is_empty());
    }

    /// The 14 `Future` rows `C=FU&R=MNQ` answered on SIM (2026-10-08): the
    /// root's continuous `@MNQ` stays; `@MNQZ26` and the `.D` day-session
    /// variants are no contract.
    #[test]
    fn a_roots_listing_is_its_dated_contracts_only() {
        let search: Value = [
            "@MNQ",
            "@MNQ.D",
            "@MNQZ26",
            "@MNQZ26.D",
            "MNQZ26",
            "MNQZ26.D",
            "MNQH27",
            "MNQH27.D",
            "MNQM27",
            "MNQM27.D",
            "MNQU27",
            "MNQU27.D",
            "MNQZ27",
            "MNQZ27.D",
        ]
        .iter()
        .map(|name| json!({"Name": name, "Category": "Future"}))
        .collect();
        assert_eq!(
            listed(&search),
            ["@MNQ", "MNQZ26", "MNQH27", "MNQM27", "MNQU27", "MNQZ27"]
        );
    }

    /// A `Schedule` `PriceFormat` (v3 spec: `Increment` "applies to the `Simple`
    /// Increment Style only") prices each price by its schedule row: a 0.5523
    /// limit under $1 and a 2.53 one are on tick, a 1.005 is not.
    #[test]
    fn a_scheduled_increment_is_weighed_by_its_schedule() {
        let symbol = json!({"Symbol": "XYZ", "Root": "XYZ", "AssetType": "STOCK",
            "PriceFormat": {"Format": "Decimal", "Decimals": "4", "IncrementStyle": "Schedule",
                "Increment": "0.01", "PointValue": "1", "IncrementSchedule": [
                    {"Increment": "0.0001", "StartsAt": "0"},
                    {"Increment": "0.01", "StartsAt": "1"}]}});
        let body = instrument(&json!({"Symbols": [symbol], "Errors": []}), None, 7).unwrap();
        let facts = taji_trading::route::AssetFacts::of(&body["rows"][0]);
        let on = |px: &str| facts.on_tick(rust_decimal::Decimal::from_str_exact(px).unwrap());
        assert!(on("0.5523") && on("2.53") && on("1"));
        assert!(!on("1.005") && !on("0.00005"));
    }

    #[test]
    fn a_depth_stream_is_asked_as_spelled() {
        assert_eq!(
            super::depth_url(&"equity:AAPL".parse().unwrap()).unwrap(),
            "https://api.tradestation.com/v3/marketdata/stream/marketdepth/aggregates/AAPL"
        );
        let option = super::depth_url(&"option:AAPL261218C00330000".parse().unwrap()).unwrap();
        assert!(
            option.ends_with("/marketdepth/aggregates/AAPL%20261218C330"),
            "{option}"
        );
    }

    /// Each connection a fake opener made: its URL and the sender feeding it.
    type Conns = Arc<Mutex<Vec<(String, mpsc::UnboundedSender<Result<Vec<u8>, TsError>>)>>>;

    fn fake() -> (Opener, Conns) {
        let conns: Conns = Arc::default();
        let held = conns.clone();
        let open: Opener = Arc::new(move |url| {
            let (tx, rx) = mpsc::unbounded_channel();
            held.lock().unwrap().push((url, tx));
            let chunks = futures_util::stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|chunk| (chunk, rx))
            });
            Box::pin(async move { Ok(chunks.boxed()) })
        });
        (open, conns)
    }

    /// Each open's symbols, in order.
    fn opened(conns: &Conns) -> Vec<Vec<String>> {
        conns
            .lock()
            .unwrap()
            .iter()
            .map(|(url, _)| {
                let list = url.rsplit('/').next().unwrap();
                list.split(',').map(str::to_string).collect()
            })
            .collect()
    }

    fn feed(conns: &Conns, at: usize, frame: Value) {
        let line = format!("{frame}\n").into_bytes();
        conns.lock().unwrap()[at].1.send(Ok(line)).unwrap();
    }

    /// `task` on the test's runtime.
    fn here(task: futures_util::future::BoxFuture<'static, ()>) -> tokio::task::AbortHandle {
        tokio::spawn(task).abort_handle()
    }

    /// `symbol` joined to `groups` as an equity, with its receiver.
    fn member(
        groups: &mpsc::UnboundedSender<Msg>,
        open: &Opener,
        symbol: &str,
    ) -> (tokio::task::AbortHandle, TickRx) {
        let (tx, rx) = tick_channel(4096);
        let held = join(
            groups,
            &here,
            (symbol, InstrumentClass::Equity),
            symbol.to_string(),
            tx,
            open.clone(),
        );
        (held, rx)
    }

    async fn window() {
        tokio::time::sleep(COALESCE * 3).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hundred_and_one_symbols_open_two_connections() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let held: Vec<_> = (0..101)
            .map(|n| member(&groups, &open, &format!("S{n:03}")))
            .collect();
        window().await;
        let sizes: Vec<usize> = opened(&conns).iter().map(Vec::len).collect();
        assert_eq!(sizes, [100, 1]);
        drop(held);
    }

    /// The hub joins a list a symbol at a time, tens of ms apart (120
    /// equities joined over 10 s on SIM, 2026-10-19): joins closer than the
    /// window cost one open however long they run.
    #[tokio::test(start_paused = true)]
    async fn joins_paced_inside_the_window_open_once() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let mut held = Vec::new();
        for n in 0..10 {
            held.push(member(&groups, &open, &format!("S{n}")));
            tokio::time::sleep(COALESCE / 3).await;
        }
        window().await;
        assert_eq!(opened(&conns).len(), 1, "{:?}", opened(&conns));
    }

    /// Joins further apart than the window reopen the group at most once a
    /// `REOPEN_GAP`, the last open holding every member.
    #[tokio::test(start_paused = true)]
    async fn joins_paced_past_the_window_reopen_at_most_once_a_gap() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let mut held = Vec::new();
        let start = tokio::time::Instant::now();
        for n in 0..6 {
            held.push(member(&groups, &open, &format!("S{n}")));
            tokio::time::sleep(COALESCE * 8 / 5).await;
        }
        window().await;
        let opens = opened(&conns);
        let bound = 1 + (start.elapsed().as_millis() / REOPEN_GAP.as_millis()) as usize;
        assert!(
            opens.len() <= bound,
            "{} opens over {:?}",
            opens.len(),
            start.elapsed()
        );
        assert_eq!(opens.last().map(Vec::len), Some(6));
    }

    #[tokio::test(start_paused = true)]
    async fn joins_inside_one_window_open_once() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let _held: Vec<_> = ["A", "B", "C", "D", "E"]
            .iter()
            .map(|s| member(&groups, &open, s))
            .collect();
        window().await;
        assert_eq!(opened(&conns), [["A", "B", "C", "D", "E"]]);
    }

    /// A leave opens nothing, and the last one closes the connection; a join
    /// and leave inside one window open nothing at all.
    #[tokio::test(start_paused = true)]
    async fn a_leave_opens_nothing_and_the_last_closes() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (a, _ra) = member(&groups, &open, "A");
        let (b, _rb) = member(&groups, &open, "B");
        window().await;
        a.abort();
        window().await;
        assert_eq!(opened(&conns).len(), 1);
        assert!(!conns.lock().unwrap()[0].1.is_closed());
        b.abort();
        taji_trading::hub::fake::settle("the connection closed", || {
            conns.lock().unwrap()[0].1.is_closed()
        })
        .await;

        let (c, _rc) = member(&groups, &open, "C");
        c.abort();
        window().await;
        assert_eq!(opened(&conns).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn each_symbols_frames_reach_its_own_members_alone() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        let (_b, mut rb) = member(&groups, &open, "B");
        window().await;
        feed(&conns, 0, json!({"Symbol": "A", "Bid": "1", "Ask": "2"}));
        feed(&conns, 0, json!({"Heartbeat": 1}));
        feed(&conns, 0, json!({"Symbol": "B", "Bid": "3", "Ask": "4"}));
        window().await;
        let quote = |rx: &mut TickRx| match rx.try_recv() {
            Ok(TickEvent::Quote(q)) => (q.symbol, q.bid_price.unwrap().to_string()),
            other => panic!("{other:?}"),
        };
        assert_eq!(quote(&mut ra), ("A".to_string(), "1".to_string()));
        assert_eq!(quote(&mut rb), ("B".to_string(), "3".to_string()));
        assert!(ra.try_recv().is_err() && rb.try_recv().is_err());
    }

    /// The vendor's invalid-symbol frame (SIM, 2026-10-19) lapses that symbol
    /// alone; the group reopens without it.
    #[tokio::test(start_paused = true)]
    async fn an_invalid_symbol_lapses_it_alone_and_reopens_without_it() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        let (_b, mut rb) = member(&groups, &open, "B");
        window().await;
        feed(
            &conns,
            0,
            json!({"Symbol": "A", "Error": "FAILED, INVALID SYMBOL"}),
        );
        window().await;
        assert!(
            matches!(ra.try_recv(), Ok(TickEvent::Lapsed(why)) if why.contains("INVALID SYMBOL"))
        );
        assert!(rb.try_recv().is_err());
        assert_eq!(opened(&conns), [vec!["A", "B"], vec!["B"]]);
        feed(&conns, 1, json!({"Symbol": "B", "Bid": "3", "Ask": "4"}));
        window().await;
        assert!(matches!(rb.try_recv(), Ok(TickEvent::Quote(_))));
    }

    /// A join and leave of a new symbol inside one window, on an open group,
    /// leave its URL as it was: no reopen.
    #[tokio::test(start_paused = true)]
    async fn a_join_and_leave_inside_one_window_leave_an_open_group_be() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, _ra) = member(&groups, &open, "A");
        window().await;
        let (b, _rb) = member(&groups, &open, "B");
        b.abort();
        window().await;
        assert_eq!(opened(&conns), [["A"]]);
        assert!(!conns.lock().unwrap()[0].1.is_closed());
    }

    /// A connection that panics lapses its members rather than leaving them
    /// waiting on a channel nothing feeds.
    #[tokio::test(start_paused = true)]
    async fn a_panicking_connection_lapses_its_members() {
        let open: Opener = Arc::new(|_| Box::pin(async { panic!("the opener broke") }));
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        window().await;
        assert!(
            matches!(ra.try_recv(), Ok(TickEvent::Lapsed(why)) if why.contains("panicked")),
            "the member was left waiting"
        );
    }

    /// A manager that panics takes its connections down with it: a member's
    /// stream ends rather than flowing on with no manager to leave it.
    #[tokio::test(start_paused = true)]
    async fn a_panicking_manager_ends_its_members_streams() {
        struct Boom;
        impl Drop for Boom {
            fn drop(&mut self) {
                panic!("the manager broke");
            }
        }
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        window().await;
        assert_eq!(opened(&conns).len(), 1);
        let (boom, inner) = (Boom, open.clone());
        let broken: Opener = Arc::new(move |url| {
            let _boom = &boom;
            inner(url)
        });
        let (_b, _rb) = member(&groups, &broken, "B");
        drop(broken);
        // C's opener replaces B's, the last hold on `Boom`.
        let (_c, _rc) = member(&groups, &open, "C");
        taji_trading::hub::fake::settle("A's stream ended", || {
            matches!(ra.try_recv(), Err(broadcast::error::TryRecvError::Closed))
        })
        .await;
    }

    /// Two members on one symbol each get its trade.
    #[tokio::test(start_paused = true)]
    async fn two_members_on_one_symbol_both_get_its_trade() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        let (_b, mut rb) = member(&groups, &open, "A");
        window().await;
        feed(
            &conns,
            0,
            json!({"Symbol": "A", "Bid": "1", "Ask": "2", "Last": "1.5",
                "LastSize": "100", "TradeTime": "2026-10-08T14:30:00Z"}),
        );
        window().await;
        for rx in [&mut ra, &mut rb] {
            let events: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
            assert!(
                events.iter().any(|e| matches!(e, TickEvent::Trade(_))),
                "{events:?}"
            );
        }
    }

    /// A member joining an open connection gets no snapshot from the vendor,
    /// only deltas: its first frame still carries the book's last print, while
    /// the member that already heard it gets the quote alone. The frames are
    /// a `stream/quotes` option's (`plugins/tradestation/README.md`: decimal
    /// text, `TradeTime` the last print), the delta moving the bid alone.
    #[tokio::test(start_paused = true)]
    async fn a_member_joining_an_open_option_quote_gets_its_last_print() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let option = |groups: &mpsc::UnboundedSender<Msg>| {
            let (tx, rx) = tick_channel(64);
            let symbol = ("SPXW261119C07230000", InstrumentClass::Option);
            let held = join(
                groups,
                &here,
                symbol,
                "SPXW 261119C7230".into(),
                tx,
                open.clone(),
            );
            (held, rx)
        };
        let (_a, mut ra) = option(&groups);
        window().await;
        feed(
            &conns,
            0,
            json!({"Symbol": "SPXW 261119C7230", "Bid": "5.50", "BidSize": "10",
                "Ask": "5.60", "AskSize": "12", "Last": "5.55", "LastSize": "1",
                "TradeTime": "2026-11-19T19:31:05Z", "Volume": "1000",
                "MarketFlags": {"IsBats": false, "IsDelayed": false, "IsHalted": false,
                    "IsHardToBorrow": false}}),
        );
        window().await;
        let (_b, mut rb) = option(&groups);
        window().await;
        feed(
            &conns,
            0,
            json!({"Symbol": "SPXW 261119C7230", "Bid": "5.40", "BidSize": "8"}),
        );
        window().await;
        assert_eq!(opened(&conns).len(), 1, "the join reopened the group");
        let heard = |rx: &mut TickRx| -> Vec<String> {
            std::iter::from_fn(|| rx.try_recv().ok())
                .map(|e| match e {
                    TickEvent::Trade(t) => format!("trade {}", t.price),
                    TickEvent::Quote(q) => format!("quote {}", q.bid_price.unwrap()),
                    other => format!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(heard(&mut ra), ["trade 5.55", "quote 5.50", "quote 5.40"]);
        assert_eq!(heard(&mut rb), ["trade 5.55", "quote 5.40"]);
    }

    /// A failure from a connection the group already replaced lapses nobody.
    #[tokio::test(start_paused = true)]
    async fn a_stale_connections_failure_lapses_nobody() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        window().await;
        let (_b, _rb) = member(&groups, &open, "B");
        taji_trading::hub::fake::settle("the group reopened", || opened(&conns).len() == 2).await;
        let _ = groups.send(Msg::Failed(
            1,
            1,
            "A".into(),
            "FAILED, INVALID SYMBOL".into(),
        ));
        window().await;
        assert!(
            matches!(ra.try_recv(), Err(broadcast::error::TryRecvError::Empty)),
            "a stale connection lapsed A"
        );
    }

    /// A connection reports an invalid symbol and leaves routing to the
    /// manager, which may know it stale.
    #[tokio::test]
    async fn an_invalid_symbol_leaves_the_routes_to_the_manager() {
        let (open, conns) = fake();
        let (tx, _rx) = tick_channel(4);
        let routes = Arc::new(Mutex::new(Routes::from([(
            "A".to_string(),
            vec![("A".to_string(), InstrumentClass::Equity, vec![(0, tx)])],
        )])));
        let (manager, mut inbox) = mpsc::unbounded_channel();
        let run = connection((1, 1), vec!["A".into()], routes.clone(), open, manager);
        tokio::spawn(run);
        taji_trading::hub::fake::settle("the connection opened", || opened(&conns).len() == 1)
            .await;
        feed(
            &conns,
            0,
            json!({"Symbol": "A", "Error": "FAILED, INVALID SYMBOL"}),
        );
        assert!(matches!(inbox.recv().await, Some(Msg::Failed(1, 1, ..))));
        assert!(routes.lock().unwrap().contains_key("A"));
    }

    /// The plan's 401 on a group's open stops the group, every member hearing
    /// the refusal, with no redial.
    #[tokio::test(start_paused = true)]
    async fn a_quote_group_its_plan_refuses_stops_with_a_plan_refusal() {
        let opens = Arc::new(Mutex::new(0usize));
        let held = opens.clone();
        let open: Opener = Arc::new(move |_| {
            *held.lock().unwrap() += 1;
            Box::pin(async {
                Err(TsError::Api {
                    status: 401,
                    message: "Unauthorized: not entitled".into(),
                })
            })
        });
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        let (_b, mut rb) = member(&groups, &open, "B");
        for rx in [&mut ra, &mut rb] {
            let heard = tokio::time::timeout(REOPEN_GAP * 3, rx.recv()).await;
            assert!(
                matches!(heard, Ok(Ok(TickEvent::PlanRefused(_)))),
                "{heard:?}"
            );
        }
        tokio::time::sleep(REOPEN_GAP * 2).await;
        assert_eq!(*opens.lock().unwrap(), 1);
    }

    /// A quote group waiting to reconnect (a 429) shuts every member, said,
    /// until its next row.
    #[tokio::test(start_paused = true)]
    async fn a_quote_group_waiting_to_reconnect_shuts_every_member() {
        let open: Opener = Arc::new(|_| {
            Box::pin(async {
                Err(TsError::Api {
                    status: 429,
                    message: "Too Many Requests".into(),
                })
            })
        });
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        let (_b, mut rb) = member(&groups, &open, "B");
        for rx in [&mut ra, &mut rb] {
            let heard = tokio::time::timeout(REOPEN_GAP * 3, rx.recv()).await;
            assert!(
                matches!(&heard, Ok(Ok(TickEvent::Shut(why))) if why.starts_with("reconnecting: ")),
                "{heard:?}"
            );
        }
    }

    /// One symbol's `not entitled` lapses that symbol; the group reopens with
    /// the rest.
    #[tokio::test(start_paused = true)]
    async fn a_symbol_not_entitled_lapses_that_symbol_only() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        let (_b, mut rb) = member(&groups, &open, "B");
        window().await;
        feed(&conns, 0, json!({"Symbol": "A", "Error": "Not entitled"}));
        taji_trading::hub::fake::settle("the group reopened", || opened(&conns).len() == 2).await;
        assert_eq!(opened(&conns)[1], vec!["B".to_string()]);
        assert!(matches!(ra.try_recv(), Ok(TickEvent::Lapsed(_))));
        assert!(matches!(
            rb.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ));
    }

    /// Joins every 200 ms, inside the window each time, still open by
    /// `REOPEN_GAP` after the first, and no more often than once a gap.
    #[tokio::test(start_paused = true)]
    async fn a_steady_stream_of_joins_opens_within_a_gap() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let mut held = Vec::new();
        let start = tokio::time::Instant::now();
        let mut first = None;
        for n in 0..15 {
            held.push(member(&groups, &open, &format!("S{n:02}")));
            tokio::time::sleep(COALESCE * 4 / 5).await;
            if first.is_none() && !opened(&conns).is_empty() {
                first = Some(start.elapsed());
            }
        }
        window().await;
        let first = first.expect("an open while joins kept arriving");
        assert!(first <= REOPEN_GAP + COALESCE, "first open at {first:?}");
        let bound = 1 + (start.elapsed().as_millis() / REOPEN_GAP.as_millis()) as usize;
        let opens = opened(&conns);
        assert!(
            opens.len() <= bound,
            "{} opens over {:?}",
            opens.len(),
            start.elapsed()
        );
        assert_eq!(opens.last().map(Vec::len), Some(15));
    }

    /// A connection that opens, sends its snapshot and a heartbeat, then
    /// fails has proved nothing: the group waits to reconnect, said, rather
    /// than redialling at once.
    #[tokio::test(start_paused = true)]
    async fn a_group_failing_after_its_snapshot_waits_to_reconnect() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        window().await;
        feed(&conns, 0, json!({"Symbol": "A", "Bid": "1", "Ask": "2"}));
        feed(
            &conns,
            0,
            json!({"Heartbeat": 1, "Timestamp": "2026-11-30T15:00:00Z"}),
        );
        feed(
            &conns,
            0,
            json!({"Error": "InternalServerError", "Message": "Failed to retrieve quote(s)."}),
        );
        let shut = tokio::time::timeout(REOPEN_GAP * 3, async {
            loop {
                if let Ok(TickEvent::Shut(why)) = ra.recv().await {
                    return why;
                }
            }
        })
        .await;
        assert!(
            matches!(&shut, Ok(why) if why.starts_with("reconnecting: ")),
            "{shut:?}"
        );
    }

    /// An envelope error with no symbol reconnects the group, every fold anew:
    /// the ask the first book held is gone from the second.
    #[tokio::test(start_paused = true)]
    async fn a_groups_error_reconnects_it_and_resets_every_fold() {
        let (open, conns) = fake();
        let groups = spawn_groups(&here);
        let (_a, mut ra) = member(&groups, &open, "A");
        window().await;
        feed(&conns, 0, json!({"Symbol": "A", "Bid": "1", "Ask": "2"}));
        feed(
            &conns,
            0,
            json!({"Error": "InternalServerError", "Message": "Failed to retrieve quote(s)."}),
        );
        taji_trading::hub::fake::settle("the group reconnected", || opened(&conns).len() == 2)
            .await;
        assert_eq!(opened(&conns)[1], ["A"]);
        feed(&conns, 1, json!({"Symbol": "A", "Bid": "3"}));
        window().await;
        let books: Vec<_> = std::iter::from_fn(|| ra.try_recv().ok())
            .filter_map(|e| match e {
                TickEvent::Quote(q) => Some((q.bid_price, q.ask_price)),
                _ => None,
            })
            .collect();
        let px = |n| Some(rust_decimal::Decimal::new(n, 0));
        assert_eq!(books, [(px(1), px(2)), (px(3), None)]);
    }

    /// SPY's `tickbars/SPY/1/1` shaped as the live host's 2026-09-28 23:38Z answer
    /// (figures made up): the one bar back, a print at its `TimeStamp`, then the session's end
    /// on a zero bar.
    #[test]
    fn a_tick_bar_is_one_print() {
        let spy = ("SPY", InstrumentClass::Equity);
        let print = tickbar_print(
            &json!({"Close": 500.5, "Status": 67108877, "TimeStamp": "/Date(1790625599000)/", "TotalVolume": 200}),
            spy,
            7,
        )
        .expect("a print");
        assert_eq!(
            (print.price, print.size, print.ts_event, print.ts_init),
            (
                rust_decimal::Decimal::new(5005, 1),
                Some(rust_decimal::Decimal::new(200, 0)),
                Some(1_790_625_599_000_000_000),
                7
            )
        );
        assert!(print.conditions.is_empty() && print.exchange.is_none());
        let end = json!({"Close": 0.0, "Status": 872415253, "TimeStamp": "/Date(1790625600000)/", "TotalVolume": 0});
        assert_eq!(tickbar_print(&end, spy, 7), None);
        assert_eq!(tickbar_print(&json!({"Heartbeat": 1}), spy, 7), None);
    }

    /// `$SPX.X` shaped as SIM's 2026-09-23 answer, its figures made up.
    fn spx_quote() -> Value {
        json!({"Symbol": "$SPX.X", "Open": "5000", "High": "5010.5",
            "Low": "4990.5", "PreviousClose": "5000.5", "Last": "5005.5", "Ask": "5006",
            "AskSize": "0", "Bid": "5005", "BidSize": "0", "NetChange": "5",
            "NetChangePct": "0.1", "High52Week": "5100",
            "High52WeekTimestamp": "2026-08-13T00:00:00Z", "Low52Week": "4000",
            "Low52WeekTimestamp": "2026-03-30T00:00:00Z", "Volume": "1000000",
            "PreviousVolume": "2000000", "Close": "5005.5", "DailyOpenInterest": "0",
            "Restrictions": [], "TradeTime": "2026-09-23T18:38:40Z", "TickSizeTier": "0",
            "MarketFlags": {"IsDelayed": false, "IsHardToBorrow": false, "IsBats": false,
            "IsHalted": false}, "LastSize": "100", "LastVenue": "CBOE", "VWAP": "0"})
    }

    /// `$SPX.X`: the object goes out as it came.
    #[test]
    fn an_index_quote_is_the_vendors_object() {
        let body = json!({"Quotes": [spx_quote()]});
        let quote = answered(&body, "$SPX.X").expect("a quote");
        assert_eq!(quote["Last"], "5005.5");
        assert_eq!(quote["TradeTime"], "2026-09-23T18:38:40Z");
    }

    /// AAPL shaped as SIM's 2026-09-23 answer, its figures made up.
    fn aapl_quote() -> Value {
        json!({"Symbol": "AAPL", "Open": "100", "High": "101.5", "Low": "99.5",
            "PreviousClose": "100", "Last": "100.5", "Ask": "100.55", "AskSize": "120",
            "Bid": "100.45", "BidSize": "120", "Volume": "1000000",
            "PreviousVolume": "2000000", "Close": "100.5",
            "TradeTime": "2026-09-23T23:59:29Z", "LastSize": "100", "LastVenue": "ARCX",
            "MarketFlags": {"IsDelayed": false}})
    }

    #[test]
    fn a_quote_pair_reads_the_vendors_text_and_invents_nothing() {
        let (book, trade) = quote_ticks(
            "AAPL",
            InstrumentClass::Equity,
            &aapl_quote(),
            1_800_000_000,
        );
        let px = |n, scale| rust_decimal::Decimal::new(n, scale);
        let trade = trade.expect("a trade");
        assert_eq!(trade.price, px(10_050, 2));
        assert_eq!(trade.ts_event, Some(1_790_207_969_000_000_000));
        let book = book.expect("a book");
        assert_eq!(book.ask_price, Some(px(10_055, 2)));
        assert_eq!(book.ts_event, None);
        assert_eq!(book.delayed, Some(false));
        assert_eq!(
            quote_ticks("X", InstrumentClass::Equity, &json!({}), 0),
            (None, None)
        );
        // BTCUSD shaped as SIM's 2026-09-24 answer.
        let (book, trade) = quote_ticks(
            "BTCUSD",
            InstrumentClass::Crypto,
            &json!({"Last": "50000.5", "Bid": "0", "Ask": "0"}),
            0,
        );
        assert_eq!(trade.map(|t| t.price), Some(px(5_000_050, 2)));
        assert_eq!(book, None::<QuoteTick>);
    }

    /// The day a quote states: its previous close for every class, its change
    /// but for an equity, whose `NetChange` follows the after-hours last; the
    /// percent, whose unit differs on the stream, for none. A pair with an
    /// empty book still states it.
    #[test]
    fn a_quotes_day_is_its_regular_sessions() {
        let px = |n, scale| Some(rust_decimal::Decimal::new(n, scale));
        let day = |class, quote: &Value| {
            let day = quote_ticks("X", class, quote, 0).0?.day?;
            Some((day.prev_close, day.change, day.change_pct))
        };
        let mut late = aapl_quote();
        late["Last"] = "103".into();
        late["NetChange"] = "3".into();
        late["NetChangePct"] = "3".into();
        assert_eq!(
            day(InstrumentClass::Equity, &late),
            Some((px(100, 0), None, None))
        );
        assert_eq!(
            day(InstrumentClass::Index, &spx_quote()),
            Some((px(50_005, 1), px(5, 0), None))
        );
        assert_eq!(
            day(InstrumentClass::Option, &option_quote()),
            Some((px(24, 1), px(1, 1), None))
        );
        let mut pair = json!({"Last": "50000.5", "Bid": "0", "Ask": "0",
            "PreviousClose": "50000", "NetChange": "0.5"});
        assert_eq!(
            day(InstrumentClass::Crypto, &pair),
            Some((px(50_000, 0), px(5, 1), None))
        );
        pair["PreviousClose"] = "0".into();
        pair["NetChange"] = Value::Null;
        assert_eq!(
            day(InstrumentClass::Crypto, &pair),
            None,
            "no close is none"
        );
    }

    #[test]
    fn a_chain_is_the_windows_expirations_and_their_strikes() {
        let day = jiff::civil::date;
        let window = ChainWindow {
            from: day(2026, 9, 25),
            to: day(2026, 9, 25),
            root: None,
            strikes: Some(20),
            right: None,
            today: day(2026, 9, 24),
            band: taji_trading::hub::store::chain::StrikeBand::default(),
            keep: taji_trading::hub::store::chain::ChainKeep::default(),
        };
        let expirations = json!({"Expirations": [
            {"Date": "2026-09-25T00:00:00Z", "Type": "Weekly", "Root": "SPY"},
            {"Date": "2026-10-16T00:00:00Z", "Type": "Monthly", "Root": "SPY"}]});
        assert_eq!(
            expirations_in(&expirations, "SPY", &window),
            [(
                day(2026, 9, 25),
                "SPY".to_string(),
                Some(ExpiryType::Weekly)
            )]
        );
        assert_eq!(
            strikes_of(&json!({"SpreadType": "Single", "Strikes": [["500"], ["505"]]})),
            [
                rust_decimal::Decimal::from(500),
                rust_decimal::Decimal::from(505)
            ]
        );
    }

    #[test]
    fn a_pair_search_filters_the_vendors_list() {
        let pairs = json!({"SymbolNames": ["ETHUSD", "LTCUSD", "BCHUSD", "BTCUSD"]});
        assert_eq!(
            pairs_found(&pairs, "btc"),
            json!({"rows": [{"symbol": "BTCUSD", "tradable": false}]})
        );
        assert_eq!(pairs_found(&pairs, "")["rows"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn a_suggest_answer_is_its_rows_and_a_non_array_is_refused() {
        let rows = json!([{"Name": "AAPL", "Category": "Stock"}]);
        assert_eq!(suggested(rows.clone()).unwrap(), json!({ "rows": rows }));
        let err = suggested(json!({"Message": "no"})).expect_err("not an array");
        assert!(err.to_string().contains("non-array"), "{err}");
    }

    #[test]
    fn a_symbol_the_vendor_rejects_is_refused() {
        let body = json!({"Quotes": [], "Errors": [{"Symbol": "NOPE", "Error": "INVALID SYMBOL"}]});
        let err = answered(&body, "NOPE").expect_err("refused");
        assert!(err.to_string().contains("NOPE"), "{err}");
    }

    const SEEN: i64 = 1_790_000_000;

    fn dec(text: &str) -> Option<rust_decimal::Decimal> {
        Some(text.parse().unwrap())
    }

    /// A `Schedule` option's symbol details (SPXW-shaped, SIM 2026-10-08).
    fn spxw_put() -> Value {
        json!({"Symbol": "SPXW 261008P7705", "Root": "SPXW",
            "AssetType": "INDEXOPTION", "Exchange": "CBOE", "Currency": "USD",
            "ExpirationDate": "2026-10-08T00:00:00Z", "OptionType": "PUT",
            "StrikePrice": "7705", "Underlying": "$SPX.X",
            "PriceFormat": {"Format": "Decimal", "Decimals": "2", "IncrementStyle": "Schedule",
                "IncrementSchedule": [{"Increment": "0.10", "StartsAt": "3"},
                    {"Increment": "0.05", "StartsAt": "0"}], "PointValue": "100"},
            "QuantityFormat": {"Increment": "1", "MinimumTradeQuantity": "1"}})
    }

    /// A `Schedule` option row: `tick_size` is the lowest rung, the schedule is
    /// the rungs ordered by price, and the strike and right are the contract's.
    #[test]
    fn a_scheduled_increment_is_the_instruments_tick_schedule() {
        let body = json!({"Symbols": [spxw_put()]});
        let option = details_rows(&body, SEEN).remove(0);
        assert_eq!(
            (
                option.underlying.as_deref(),
                option.strike,
                option.right.as_deref()
            ),
            (Some("$SPX.X"), dec("7705"), Some("put"))
        );
        assert_eq!(
            option.expiry_date,
            chrono::NaiveDate::from_ymd_opt(2026, 10, 8)
        );
        let row = instrument_rows(&body, SEEN).remove(0);
        let rung = |from, increment| reference::TickRung {
            from: dec(from).unwrap(),
            increment: dec(increment).unwrap(),
        };
        assert_eq!(
            row.tick_schedule,
            vec![rung("0", "0.05"), rung("3", "0.10")]
        );
        assert_eq!((row.tick_size, row.multiplier), (dec("0.05"), dec("100")));
        assert_eq!(
            (
                row.class.as_deref(),
                row.kind.as_deref(),
                row.right.as_deref()
            ),
            (Some("option"), Some("option"), Some("put"))
        );
        assert_eq!(
            (row.strike, row.underlying.as_deref()),
            (dec("7705"), Some("$SPX.X"))
        );
        assert_eq!(
            row.expiry_date,
            chrono::NaiveDate::from_ymd_opt(2026, 10, 8)
        );
    }

    /// The vendor's aggregates frame is one row per price level, best first:
    /// `TotalSize` and `TotalOrderCount` as the level's size and count, stamped
    /// at `LatestTime`; a zero-size level is no level and a level without a
    /// price or time is dropped.
    #[test]
    fn a_levels_aggregate_is_one_row() {
        let level = |t: &str, price: &str, size: &str, count: i64| json!({"EarliestTime": "2022-06-28T12:00:00Z", "LatestTime": t, "Side": "Bid", "Price": price, "TotalSize": size, "BiggestSize": size, "SmallestSize": "1", "NumParticipants": 3, "TotalOrderCount": count});
        let frame = json!({
            "Bids": [level("2022-06-28T12:34:58Z", "100.5", "150", 7),
                     level("2022-06-28T12:34:57Z", "100.25", "30", 1),
                     level("2022-06-28T12:34:57Z", "100", "0", 0),
                     {"LatestTime": "2022-06-28T12:34:57Z", "TotalSize": "9"},
                     {"Price": "99.75", "TotalSize": "9"},
                     level("2022-06-28T12:34:55Z", "99.5", "5", 2)],
            "Asks": [level("2022-06-28T12:34:56Z", "100.75", "10", 1)]});
        let rows = depth_rows(&frame, "AAPL", SEEN);
        assert_eq!(rows.len(), 4, "the zero-size level is no level");
        let top = &rows[0];
        assert_eq!(
            (top.side.as_deref(), top.level, top.price),
            (Some("bid"), 0, dec("100.5"))
        );
        assert_eq!((top.size, top.count), (dec("150"), Some(7)));
        assert_eq!(top.ts_event, 1_656_419_698_000_000_000);
        assert_eq!(top.ts_init, (SEEN + 1) * 1_000_000_000);
        assert_eq!(
            (rows[1].level, rows[1].price, rows[1].size),
            (1, dec("100.25"), dec("30"))
        );
        assert_eq!(
            (rows[2].level, rows[2].price, rows[2].count),
            (2, dec("99.5"), Some(2))
        );
        assert_eq!((rows[3].side.as_deref(), rows[3].level), (Some("ask"), 0));
    }

    /// A schedule with a rung that does not parse states no ladder and no
    /// tick, never a partial one.
    #[test]
    fn a_schedule_with_a_bad_rung_is_no_schedule() {
        let body = json!({"Symbols": [{"Symbol": "XYZ", "AssetType": "STOCK",
            "PriceFormat": {"IncrementStyle": "Schedule", "IncrementSchedule": [
                {"Increment": "n/a", "StartsAt": "0"}, {"Increment": "0.10", "StartsAt": "3"}]}}]});
        let row = instrument_rows(&body, SEEN).remove(0);
        assert!(row.tick_schedule.is_empty() && row.tick_size.is_none());
    }

    /// `AAPL 261202C307.5` shaped as the live host's 2026-12-02 18:01Z answer, its figures made up.
    fn option_quote() -> Value {
        json!({"Ask":"2.6","AskSize":"20","Bid":"2.4","BidSize":"10","Close":"2.5",
            "DailyOpenInterest":"100","High":"2.6","High52Week":"0","Last":"2.5","LastSize":"1",
            "LastTradingDate":"2026-12-01T23:59:59Z","LastVenue":"CBOE","Low":"2.4","Low52Week":"0",
            "MarketFlags":{"IsBats":false,"IsDelayed":false,"IsHalted":false,"IsHardToBorrow":false},
            "NetChange":"0.1","NetChangePct":"4.1667","Open":"2.4","PreviousClose":"2.4",
            "PreviousVolume":"200","Restrictions":[],"Symbol":"AAPL 261202C307.5","TickSizeTier":"0",
            "TradeTime":"2026-12-02T17:47:34Z","VWAP":"0","Volume":"10"})
    }

    /// Every class's quote, as the one `Quote` schema states it, its live and
    /// snapshot decoders the same.
    #[test]
    fn each_classs_quotes_fill_what_facts_declares() {
        use InstrumentClass::{Crypto, Equity, Future, FutureOption, Index, Option};
        let now = 1_800_000_000;
        let mut aapl = aapl_quote();
        aapl["MarketFlags"]["IsHalted"] = false.into();
        aapl["NetChange"] = "0.5".into();
        // A future's and a future option's quote answered on SIM (README); none is recorded whole.
        for (class, quote) in [
            (Equity, aapl.clone()),
            (Future, aapl.clone()),
            (FutureOption, aapl),
            (Index, spx_quote()),
            (Option, option_quote()),
        ] {
            holds(
                class,
                DataProduct::Quotes,
                &[quote_ticks("X", class, &quote, now)],
            );
        }
        // BTCUSD shaped as SIM's 2026-09-24 answer: an empty book.
        let btc = json!({"Last": "50000.5", "Bid": "0", "Ask": "0",
            "PreviousClose": "50000", "NetChange": "0.5"});
        holds(
            Crypto,
            DataProduct::Quotes,
            &[quote_ticks("BTCUSD", Crypto, &btc, now)],
        );
    }

    /// SPY's tick bar shaped as the live host's 2026-09-28 answer, and the book of
    /// `a_levels_aggregate_is_one_row`; tick bars and aggregates are symbol-generic.
    #[test]
    fn prints_and_levels_fill_what_facts_declares() {
        use InstrumentClass::{Equity, Future, Option};
        let bar = json!({"Close": 500.5, "Status": 67108877, "TimeStamp": "/Date(1790625599000)/", "TotalVolume": 200});
        for class in [Equity, Future] {
            let print = tickbar_print(&bar, ("SPY", class), 7).expect("a print");
            holds(class, DataProduct::Trades, &[print]);
        }
        let level = json!({"EarliestTime": "2022-06-28T12:00:00Z", "LatestTime": "2022-06-28T12:34:58Z", "Side": "Bid", "Price": "100.5", "TotalSize": "150", "BiggestSize": "150", "SmallestSize": "1", "NumParticipants": 3, "TotalOrderCount": 7});
        let book = depth_rows(
            &json!({"Bids": [level.clone()], "Asks": [level]}),
            "AAPL",
            SEEN,
        );
        for class in [Equity, Future, Option] {
            holds(class, DataProduct::Depth, &book);
        }
    }

    /// History's rows: the Weekly expiry, its strike and the `AAPL 261202C307.5`
    /// quote; live's: a `GetOptionChain` frame (a one-leg spread; the leg frame
    /// carries no `StandardDeviation`).
    /// A future option's chain is its v2 search rows (README, 2026-09-24).
    #[test]
    fn chains_fill_what_facts_declares() {
        use InstrumentClass::{FutureOption, Option};
        let expirations = json!({"Expirations": [{"Date": "2026-12-02T00:00:00Z", "Type": "Weekly", "Root": "AAPL"}]});
        let strikes = json!({"SpreadType": "Single", "Strikes": [["307.5"]]});
        let mut rows = contracts_of(
            &[("AAPL".into(), expirations)],
            &[("AAPL".into(), jiff::civil::date(2026, 12, 2))],
            &mut std::iter::once(&strikes),
            "AAPL",
        )
        .expect("a listing");
        let symbols = leg_symbols(&rows, &mut Vec::new());
        let body = json!({"Quotes": [option_quote()]});
        quote_batch(&body, &mut rows, &symbols, taji_plugin::clock::now()).expect("a quote");
        let mut frame = json!({"Delta": "0.05", "Theta": "-0.005", "Gamma": "-0.0005",
            "Rho": "0.0005", "Vega": "-0.0005", "ImpliedVolatility": "0.25",
            "TheoreticalValue": "0.25", "StandardDeviation": "0.025", "DailyOpenInterest": 2000,
            "Ask": "0.7", "Bid": "-0.1", "Last": "-0.4", "Volume": 100,
            "Legs": [{"Symbol": "MSFT 211217P332.5", "Ratio": 1, "StrikePrice": "332.5",
                "Expiration": "2021-12-17T00:00:00Z", "OptionType": "Put", "AssetType": "StockOption"}]});
        for (key, value) in [
            ("ProbabilityITM", "0.05"),
            ("ProbabilityOTM", "0.95"),
            ("ProbabilityBE", "0.05"),
            ("ProbabilityITM_IV", "0.1"),
            ("ProbabilityOTM_IV", "0.9"),
            ("ProbabilityBE_IV", "0.1"),
        ] {
            frame[key] = value.into();
        }
        rows.push(chain_row(&frame, 7).expect("a chain row"));
        holds(Option, DataProduct::Chains, &rows);

        let search = json!([{"Name": "NQZ26 C30750", "Category": "FutureOption", "Root": "NQ",
            "StrikePrice": 30750, "OptionType": "Call", "ExpirationDate": "/Date(1796000000000)/",
            "PointValue": 20}]);
        let listed = future_options(&search, "NQ");
        assert_eq!(listed.len(), 1);
        holds(FutureOption, DataProduct::Chains, &listed);
    }

    /// A class's symbol details: rows shaped as the documented `GetSymbolDetails`
    /// example (`MSFT`, `@C`), their figures made up, and the dated future of `symbols.rs`; for an index, a pair
    /// and a future option, what the README and ARCHITECTURE record of
    /// `$SPX.X`, `BTCUSD` and `ESZ26 C7600` (an index and a pair add the
    /// schema's `Description`, `Exchange` and `Currency`).
    fn symbol_details(class: InstrumentClass) -> Vec<Value> {
        let decimal = |increment: &str, point: &str| {
            json!({"Format": "Decimal", "Decimals": "2", "IncrementStyle": "Simple",
                "Increment": increment, "PointValue": point})
        };
        let quantity = json!({"Format": "Decimal", "Decimals": "0", "IncrementStyle": "Simple",
            "Increment": "1", "MinimumTradeQuantity": "1"});
        let corn = json!({"AssetType": "FUTURE", "Country": "United States", "Currency": "USD",
            "Description": "Corn Continuous Contract [Mar27]", "Exchange": "CBOT",
            "FutureType": "Electronic", "Symbol": "@C", "Root": "C", "Underlying": "CH27",
            "PriceFormat": {"Format": "Fraction", "Fraction": "4", "IncrementStyle": "Simple",
                "Increment": "0.5", "PointValue": "10"},
            "QuantityFormat": quantity.clone()});
        match class {
            InstrumentClass::Equity => vec![
                json!({"AssetType": "STOCK", "Country": "United States", "Currency": "USD",
                    "Description": "Microsoft Corp", "Exchange": "NASDAQ", "Symbol": "MSFT",
                    "Root": "MSFT", "PriceFormat": decimal("0.01", "1"), "QuantityFormat": quantity}),
                // `AssetType` lists `MUTUALFUND`; a fund states its kind, a stock none.
                json!({"AssetType": "MUTUALFUND", "Symbol": "VFIAX", "Root": "VFIAX"}),
            ],
            InstrumentClass::Future => vec![
                corn,
                json!({"Symbol": "NQU26", "Root": "NQ", "AssetType": "FUTURE",
                    "ExpirationDate": "2026-09-18T00:00:00Z", "PriceFormat": decimal("0.25", "20")}),
            ],
            InstrumentClass::Option => vec![spxw_put()],
            InstrumentClass::Index => vec![
                json!({"AssetType": "INDEX", "Country": "United States", "Currency": "USD",
                    "Description": "S&P 500 Index", "Exchange": "CBOE", "Symbol": "$SPX.X",
                    "Root": "$SPX.X", "PriceFormat": decimal("0.01", "1")}),
            ],
            InstrumentClass::Crypto => vec![
                json!({"AssetType": "FOREX", "Currency": "USD", "Exchange": "GDAX", "Symbol": "BTCUSD",
                    "Root": "BTCUSD", "PriceFormat": {"Format": "Decimal", "Decimals": "2",
                        "IncrementStyle": "Simple", "Increment": "0.01"}}),
            ],
            InstrumentClass::FutureOption => vec![
                json!({"AssetType": "FUTUREOPTION", "Symbol": "ESZ26 C7600", "Root": "ESZ26",
                    "Underlying": "ESZ26", "PriceFormat": {"IncrementStyle": "Simple",
                        "Increment": "0.25", "PointValue": "50"}}),
            ],
            InstrumentClass::Forex => Vec::new(),
        }
    }

    /// The quote a class's `statistics` and 52-week `details` read: `$SPX.X`'s,
    /// a future's with the open interest an option's recorded quote states.
    fn statistics_quote(class: InstrumentClass) -> Option<Value> {
        let mut quote = spx_quote();
        match class {
            InstrumentClass::Index => {}
            InstrumentClass::Equity => quote["Symbol"] = "AAPL".into(),
            InstrumentClass::Future => {
                quote["Symbol"] = "MNQZ26".into();
                quote["DailyOpenInterest"] = "51".into();
            }
            _ => return None,
        }
        Some(quote)
    }

    #[test]
    fn symbols_and_statistics_fill_what_facts_declares() {
        use InstrumentClass::{Crypto, Equity, Future, FutureOption, Index, Option};
        for class in [Equity, Index, Future, Option, Crypto, FutureOption] {
            let batch = json!({"Symbols": symbol_details(class)});
            holds(
                class,
                DataProduct::Instrument,
                &instrument_rows(&batch, SEEN),
            );
            let mut details = details_rows(&batch, SEEN);
            if let Some(quote) = statistics_quote(class) {
                let quote = json!({"Symbols": [quote]});
                details.extend(details_rows(&quote, SEEN));
                holds(
                    class,
                    DataProduct::Statistics,
                    &statistics_rows(&quote, SEEN),
                );
            }
            holds(class, DataProduct::Details, &details);
        }
    }

    /// The v2 search's rows as `inputs` hands them to `search_rows`.
    fn searched(body: &Value) -> Vec<reference::search::Row> {
        super::inputs(DataProduct::Search, body)
            .iter()
            .flat_map(|frame| search_rows(frame, SEEN))
            .collect()
    }

    /// A stored `search` answer of `class` and `words`, read back to rows as
    /// the hub reads it.
    fn searched_as(
        class: InstrumentClass,
        words: &[(&str, &str)],
        answer: &Value,
    ) -> Vec<reference::search::Row> {
        let ask = taji_plugin::vendor::Unit {
            product: DataProduct::Search,
            class,
            asked: None,
            from: None,
            to: None,
            limit: None,
            words: words
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            refresh: false,
        };
        let pages = [bytes::Bytes::from(answer.to_string())];
        let body = super::parse(super::SEARCH_FORMAT, &pages, &ask, SEEN).unwrap();
        searched(&body)
    }

    #[test]
    fn each_search_answers_its_own_class() {
        let list = json!([{"Name": "AAA", "Exchange": "NASDAQ", "Description": "Aaa Corp"},
            {"Name": "BBB", "Exchange": "NYSE", "Description": "Bbb Corp"}]);
        let members = searched_as(InstrumentClass::Equity, &[("members", "QQQ")], &list);
        assert_eq!(members.len(), 2);
        assert!(members.iter().all(|r| r.class.as_deref() == Some("equity")));
        let lists = json!([{"ID": "NDX", "Name": "Nasdaq 100", "Category": "Index"}]);
        let found = searched_as(InstrumentClass::Equity, &[("lists", "all")], &lists);
        assert_eq!(found[0].class.as_deref(), Some("equity"));
        let pairs = json!({"SymbolNames": ["BTCUSD"]});
        let found = searched_as(InstrumentClass::Crypto, &[("search", "btc")], &pairs);
        assert_eq!(found[0].class.as_deref(), Some("crypto"));
        assert_eq!(found[0].symbol, "BTC/USD");
    }

    #[test]
    fn searches_fill_what_facts_declares() {
        use InstrumentClass::{Crypto, Equity, Future, FutureOption, Index};
        let stock = json!([{"Name": "AAPL", "Category": "Stock", "Description": "Apple Inc",
            "Exchange": "NASDAQ"}]);
        holds(
            Equity,
            DataProduct::Search,
            &searched(&suggested(stock).unwrap()),
        );
        let index = json!([{"Name": "$SPX.X", "Category": "Index", "Description": "S&P 500 Index",
            "Exchange": "CBOE"}]);
        holds(
            Index,
            DataProduct::Search,
            &searched(&index_found(index).unwrap()),
        );
        // A future option's recorded row (README, 2026-09-24).
        let options = json!([{"Name": "NQZ26 C30750", "Category": "FutureOption", "Root": "NQ",
            "StrikePrice": 30750, "OptionType": "Call", "ExpirationDate": "/Date(1796000000000)/",
            "PointValue": 20}]);
        holds(
            FutureOption,
            DataProduct::Search,
            &searched(&suggested(options).unwrap()),
        );
        let futures = rows(&json!({"Symbols": symbol_details(Future)}), SEEN).unwrap();
        holds(
            Future,
            DataProduct::Search,
            &searched(&json!({ "rows": futures, "class": "future" })),
        );
        let mut pairs = pairs_found(&json!({"SymbolNames": ["BTCUSD"]}), "");
        pairs["class"] = "crypto".into();
        holds(Crypto, DataProduct::Search, &searched(&pairs));
    }

    const QUOTES: &str = "/v3/marketdata/stream/options/quotes";
    const SPREAD: &str = "spread:buy:1:MSFT211217P00332500,sell:1:MSFT211217P00330000";

    /// A hub over TradeStation alone, seated at a server answering
    /// `stream/options/quotes` with `answer`, and its sign-in's budgets.
    async fn seated(
        answer: wiremock::ResponseTemplate,
    ) -> (
        Arc<taji_trading::hub::Hub>,
        wiremock::MockServer,
        Arc<crate::ratelimit::RateLimits>,
    ) {
        use wiremock::matchers::{method, path};

        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(method("GET"))
            .and(path(QUOTES))
            .respond_with(answer)
            .mount(&server)
            .await;
        let limits = Arc::new(crate::ratelimit::RateLimits::new());
        let mut sources = taji_trading::hub::Vendors::builtin().seat().0;
        sources.retain(|source| source.facts().id != super::FACTS.id);
        sources.push(Arc::new(super::TradeStation::on(
            &server.uri(),
            limits.clone(),
        )));
        let hub = taji_trading::hub::Hub::sourced(
            vec![(
                crate::provider(),
                taji_trading::hub::fake::FakeStream::new()
                    as Arc<dyn taji_plugin::vendor::brokerage::traits::LiveStream>,
            )],
            sources,
            tokio::runtime::Handle::current(),
            taji_trading::hub::store::Store::temp(),
        );
        (hub, server, limits)
    }

    fn quotes_of(hub: &Arc<taji_trading::hub::Hub>, item: &str) -> taji_trading::hub::Feed {
        let ask = taji_plugin::vendor::brokerage::StreamAsk {
            product: taji_plugin::vendor::brokerage::DataProduct::Quotes,
            symbols: vec![item.parse().expect("an item")],
            timeframe: None,
            since_utc: None,
            session: Some(taji_plugin::vendor::brokerage::EquitySession::H24),
            words: std::collections::BTreeMap::new(),
        };
        hub.stream(&ask, &taji_trading::hub::quote_policy())
            .expect("served")
    }

    /// `feed`'s updates through the first `done` takes; a hang ends at 60 s.
    async fn until(
        feed: &mut taji_trading::hub::Feed,
        done: impl Fn(&taji_plugin::vendor::brokerage::Update) -> bool,
    ) -> Vec<taji_plugin::vendor::brokerage::Update> {
        let mut seen = Vec::new();
        loop {
            let update = tokio::time::timeout(std::time::Duration::from_secs(60), feed.recv())
                .await
                .expect("in time")
                .expect("the stream open");
            let last = done(&update);
            seen.push(update);
            if last {
                return seen;
            }
        }
    }

    /// A stream that opens and heartbeats, then fails, has proved nothing:
    /// it waits to reconnect, said, rather than redialling at once.
    #[tokio::test]
    async fn a_stream_failing_after_a_heartbeat_waits_to_reconnect() {
        use taji_plugin::vendor::brokerage::Update;

        let body = [
            json!({"Heartbeat": 1, "Timestamp": "2026-11-30T15:00:00Z"}),
            json!({"Error": "InternalServerError", "Message": "Failed to retrieve quote(s)."}),
        ]
        .map(|frame| format!("{frame}\n"))
        .concat();
        let (hub, server, _) =
            seated(wiremock::ResponseTemplate::new(200).set_body_string(body)).await;
        let mut feed = quotes_of(&hub, SPREAD);
        let seen = until(&mut feed, |u| matches!(u, Update::Shut { .. })).await;
        assert!(
            matches!(seen.last(), Some(Update::Shut { reason, .. }) if reason.starts_with("reconnecting: ")),
            "{seen:?}"
        );
        let opens = server.received_requests().await.expect("recorded").len();
        assert_eq!(opens, 1, "the first end waits; it does not redial at once");
    }

    /// A spread stream waiting to reconnect (a 429) is shut, said, until its
    /// next row.
    #[tokio::test]
    async fn a_spread_stream_waiting_to_reconnect_is_shut() {
        use taji_plugin::vendor::brokerage::Update;

        let (hub, _server, _) = seated(wiremock::ResponseTemplate::new(429)).await;
        let mut feed = quotes_of(&hub, SPREAD);
        let seen = until(&mut feed, |u| matches!(u, Update::Shut { .. })).await;
        assert!(
            matches!(&seen[..], [Update::Shut { reason, .. }] if reason.starts_with("reconnecting: ")),
            "{seen:?}"
        );
    }
}
