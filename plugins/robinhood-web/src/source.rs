//! Robinhood's web login as a data source, never a venue: live quotes, prints,
//! 1m bars and a book (an equity's TotalView, a pair's, a future's Globex)
//! off its one seated [`RhWebStream`], and bar history off the same socket's
//! `Candle` snapshots (`Hub::bars_client`). The credential is the
//! `robinhood-web` record, a `{key: refresh token, secret: device token}`
//! pair the host admits as its login ([`Source::captured`]); a rotated refresh
//! token is sealed into that login, and kept by the host, before it is used.
//! With `TAJI_ROBINHOOD_WINDOW=1` it serves through Robinhood's window instead,
//! on no record: live 1m bars of an equity, a crypto pair or a future's front
//! continuous alone (`WINDOW_FACTS`), down while the window is not ready.
//!
//! A live option chain is one expiry's contracts, listed as a chain read lists
//! them ([`WebChain`]), each a row its own `Quote`, `Trade`, `Greeks` and
//! `Summary` update, as the web app's chain does ([`live_chain`]). Its IV and
//! greeks are dxFeed's, in the units Robinhood's REST chain states.
//!
//! An equity's or an index's `statistics` are the md socket's: its `optstat`
//! figures now, and each session's IV off its daily candle ([`statistics_raw`],
//! [`statistics_rows`]); the kernel ranks the IV.
//!
//! A front continuous future charts and prints its root's series, Robinhood's
//! own unadjusted stitch, as the web app does; its quotes and book are its
//! contract's, which web does not stream for it ([`refuses`]). Its
//! `instrument` states that contract, the one the root's product row names
//! `activeFuturesContractId`, through its last trade day, and
//! `search?contracts=<root>` lists the root's contracts ([`raw_read`]).
//!
//! A live `statistics` stream is the md socket's `Summary` for any class it
//! streams, plus an underlying's `Underlying` and `Series`, mapped by
//! [`live_statistics_rows`].
//!
//! The reference reads agentic answers (chains, fundamentals, earnings,
//! search, instrument, details, a point quote) are REST `GET`s of the bodies
//! agentic's tools carry under `data`, so agentic's decoders and mappers read
//! them, and a chain composes as agentic's ([`chain`]). Each kept page is
//! `{path, body}`, the body verbatim. The web app asks by instrument id, so an
//! equity's id is read once per process ([`equity_id`]). News is the `dora`
//! feed ([`news_pages`]). Every path is the web app's but these, which the web app
//! does not send: `instruments/?symbol=` (the first lookup of an equity),
//! search on `instruments/?query=`, the bare `indexes/` listing, [`option_contract`]'s
//! keys (the web app holds a contract's id), `currency_pairs/` paged by `next`,
//! and the arsenal's bare `products` and `contracts?productIds=` (the web app asks
//! both by id).
//!
//! A quote reads as agentic's does (`taji_robinhood_reads::point_row`): the book
//! with a zero side no side, an index's value its print, and an equity's or an
//! option's last print beside its book, regular or extended, whichever came
//! last. An equity's print states its size in shares, but of a conflated last-sale
//! feed (15-52% of the tape's volume, measured 2026-12-11), so it is a sample
//! ([`FACTS`]' `sampled`); the vendor's quote sizes are not served until a walk
//! measures their unit, and no other class's print size is read.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive as _;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::{ChainRow, bare_underlying};
use taji_plugin::vendor::brokerage::data_request::{
    CostClass, Depth, Interval, ProviderCap, future_root,
};
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::facts::Facts;
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::reference::{self, FundamentalKind, Stat, depth};
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, EquitySession, Instrument, InstrumentClass, QuoteTick, Subject,
};
use taji_plugin::vendor::ticks::{self as stream, chain_relay, now_ns};
use taji_plugin::vendor::types::{Adjustment, px};
use taji_plugin::vendor::{
    self as plugin, KeyVerdict, Pair, Plan, Seated, Source, Span, TickAsk, TickEvent, TickTx, Unit,
    VendorError, Words,
};
use taji_robinhood_reads::{self as reads, chain, earnings, market};
use tokio::sync::{broadcast, watch};

#[cfg(not(any(test, feature = "test-endpoint")))]
use crate::client::HOSTS;
use crate::client::{FUTURES_CONTRACTS, FUTURES_PRODUCTS, WebClient};
use crate::dxlink::{Flags, Kind, keyed};
use crate::window::Shared;
use crate::{Feed, RhWebStream, Tick, provider};

const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
    (InstrumentClass::Option, DataProduct::Bars, Span::Live),
    (InstrumentClass::Index, DataProduct::Bars, Span::Live),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
    (InstrumentClass::Option, DataProduct::Trades, Span::Live),
    (InstrumentClass::Index, DataProduct::Trades, Span::Live),
    (InstrumentClass::Equity, DataProduct::Depth, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::History),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Depth, Span::Live),
    (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Future, DataProduct::Trades, Span::Live),
    (InstrumentClass::Future, DataProduct::Depth, Span::Live),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Earnings,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::News, Span::History),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (InstrumentClass::Index, DataProduct::Search, Span::History),
    (InstrumentClass::Crypto, DataProduct::Search, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
    (InstrumentClass::Crypto, DataProduct::Details, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Now),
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
    (InstrumentClass::Equity, DataProduct::Statistics, Span::Live),
    (InstrumentClass::Index, DataProduct::Statistics, Span::Live),
    (InstrumentClass::Option, DataProduct::Statistics, Span::Live),
    (InstrumentClass::Future, DataProduct::Statistics, Span::Live),
];

const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Fundamentals, Span::History, "kind"),
    (DataProduct::Chains, Span::Live, "expiry"),
    (DataProduct::Chains, Span::Live, "right"),
    (DataProduct::Chains, Span::Live, "strike_min"),
    (DataProduct::Chains, Span::Live, "strike_max"),
];

/// The `fundamentals` kinds served: `float` off `marketdata/fundamentals/<id>/`;
/// no ratings path is allowlisted.
const KINDS: &[FundamentalKind] = &[FundamentalKind::Float];

/// The reads `details` maps, agentic's mapper over the same bodies.
const DETAILS_FROM: &[DataProduct] = reads::DETAILS_FROM;

/// The most pages a cursor walk follows.
const MAX_PAGES: usize = 10;

/// The most option contracts one `marketdata/options/?ids=` asks.
const QUOTES_PER_CALL: usize = 20;

/// Robinhood web's bars row.
static CAP: ProviderCap = ProviderCap {
    // `Candle` snapshots on the md socket (`crate::RhWebStream`), as the web app
    // charts; a front continuous future reads as its root's series. Every
    // class answers every interval here (probed 2026-11-07).
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Option,
        InstrumentClass::Index,
        InstrumentClass::Future,
        InstrumentClass::Crypto,
    ],
    intervals: &[
        Interval::OneMinute,
        Interval::FiveMinute,
        Interval::HalfHour,
        Interval::Hour,
        Interval::FourHour,
        Interval::Daily,
    ],
    first: &[],
    narrowed: &[],
    // Measured 2026-11-07 (`plugins/robinhood-web/README.md`): 1m and 5m are cut
    // at 8,000 rows, a sparse series reaching its time cap first; the time
    // caps are 1m 43 days (equity, index, option; a future's and a coin's
    // 1m reach 8,000 rows first, their cap unseen, so no row), 5m and 30m
    // 89, 1h and 4h 285. The count cut needs no
    // row: the hub covers a cut answer from its first row. Daily has none.
    depth: &[
        (
            InstrumentClass::Equity,
            Interval::OneMinute,
            Depth::Rolling(43),
        ),
        (
            InstrumentClass::Equity,
            Interval::FiveMinute,
            Depth::Rolling(89),
        ),
        (
            InstrumentClass::Equity,
            Interval::HalfHour,
            Depth::Rolling(89),
        ),
        (InstrumentClass::Equity, Interval::Hour, Depth::Rolling(285)),
        (
            InstrumentClass::Equity,
            Interval::FourHour,
            Depth::Rolling(285),
        ),
        (
            InstrumentClass::Index,
            Interval::OneMinute,
            Depth::Rolling(43),
        ),
        (
            InstrumentClass::Index,
            Interval::FiveMinute,
            Depth::Rolling(89),
        ),
        (
            InstrumentClass::Index,
            Interval::HalfHour,
            Depth::Rolling(89),
        ),
        (InstrumentClass::Index, Interval::Hour, Depth::Rolling(285)),
        (
            InstrumentClass::Index,
            Interval::FourHour,
            Depth::Rolling(285),
        ),
        (
            InstrumentClass::Option,
            Interval::OneMinute,
            Depth::Rolling(43),
        ),
        (
            InstrumentClass::Option,
            Interval::FiveMinute,
            Depth::Rolling(89),
        ),
        (
            InstrumentClass::Option,
            Interval::HalfHour,
            Depth::Rolling(89),
        ),
        (InstrumentClass::Option, Interval::Hour, Depth::Rolling(285)),
        (
            InstrumentClass::Option,
            Interval::FourHour,
            Depth::Rolling(285),
        ),
        (
            InstrumentClass::Future,
            Interval::FiveMinute,
            Depth::Rolling(89),
        ),
        (
            InstrumentClass::Future,
            Interval::HalfHour,
            Depth::Rolling(89),
        ),
        (InstrumentClass::Future, Interval::Hour, Depth::Rolling(285)),
        (
            InstrumentClass::Future,
            Interval::FourHour,
            Depth::Rolling(285),
        ),
        (
            InstrumentClass::Crypto,
            Interval::FiveMinute,
            Depth::Rolling(89),
        ),
        (
            InstrumentClass::Crypto,
            Interval::HalfHour,
            Depth::Rolling(89),
        ),
        (InstrumentClass::Crypto, Interval::Hour, Depth::Rolling(285)),
        (
            InstrumentClass::Crypto,
            Interval::FourHour,
            Depth::Rolling(285),
        ),
    ],
    // NVDA's 2024-06-07 daily close is split-adjusted, after the 10:1
    // split (measured 2026-11-06); an index has no splits. Taken as split-spinoff,
    // Robinhood's own candles as agentic's are.
    adjustments: &[Adjustment::SplitSpinoff],
    volumeless: &[],
    cost: CostClass::Free,
    // Unmeasured: one socket, no published budget.
    rate_per_min: 0,
    // 5m and 30m for the classes its adapter serves at 1m, its bars taken as
    // given where a probe disagreed with the 1m fold; equity 1h on extended
    // and 24h, futures' 1h, crypto's every tier (`plugins/robinhood-web/README.md`).
    native: &[
        (
            InstrumentClass::Equity,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Equity,
            &[EquitySession::Extended, EquitySession::H24],
            &[Interval::Hour],
        ),
        (
            InstrumentClass::Option,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Index,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Future,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour, Interval::Hour],
        ),
        (
            InstrumentClass::Crypto,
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
    basisless: false,
    forms_day: false,
};

const BAR: &[&str] = &["vwap", "trade_count"];
const BOOK: &[&str] = &["bid", "ask", "last"];
const DEPTH: &[&str] = &["side", "price", "size"];
const SEARCH: &[&str] = &["name", "class", "provider"];

/// An equity's or an index's statistics: `OPTSTAT`'s words (an equity's
/// `optstat` states them as an index's does), and its live `Summary`'s day
/// figures and `Series`' `expiry_iv`.
const UNDERLYING_FILLS: &[&str] = &[
    "iv",
    "hv",
    "iv_percentile",
    "iv_high_52w",
    "iv_low_52w",
    "call_volume",
    "put_volume",
    "put_call_volume",
    "open",
    "high",
    "low",
    "close",
    "expiry_iv",
];

/// A contract's or a future's statistics: its live `Summary`'s day figures.
const DAY_FILLS: &[&str] = &["open", "high", "low", "close"];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`plugin::assert_fills`]). A candle's `vwap` and
/// `count` are `NaN` and 0 on an index's; an equity's print fills its size, in
/// shares; no other print and no quote reads one, their unit unmeasured, an
/// option's quote taking `marketdata/options/`'s ([`Sizes`]). A future's book has no recorded
/// `Order` row.
const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (InstrumentClass::Equity, DataProduct::Bars, BAR),
    (InstrumentClass::Option, DataProduct::Bars, BAR),
    (InstrumentClass::Index, DataProduct::Bars, &[]),
    (InstrumentClass::Crypto, DataProduct::Bars, BAR),
    (InstrumentClass::Future, DataProduct::Bars, BAR),
    (InstrumentClass::Equity, DataProduct::Quotes, BOOK),
    // Its point and live quotes state `marketdata/options/`'s sizes.
    (
        InstrumentClass::Option,
        DataProduct::Quotes,
        &["bid", "ask", "bid_size", "ask_size", "last"],
    ),
    (InstrumentClass::Index, DataProduct::Quotes, &["last"]),
    (InstrumentClass::Crypto, DataProduct::Quotes, BOOK),
    (InstrumentClass::Future, DataProduct::Quotes, BOOK),
    (InstrumentClass::Equity, DataProduct::Trades, &["size"]),
    (InstrumentClass::Option, DataProduct::Trades, &[]),
    (InstrumentClass::Index, DataProduct::Trades, &[]),
    (InstrumentClass::Crypto, DataProduct::Trades, &[]),
    (InstrumentClass::Future, DataProduct::Trades, &[]),
    (InstrumentClass::Equity, DataProduct::Depth, DEPTH),
    (InstrumentClass::Crypto, DataProduct::Depth, DEPTH),
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "tradable",
            "multiplier",
            "ticks",
            "spread_ticks",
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
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        UNDERLYING_FILLS,
    ),
    (
        InstrumentClass::Index,
        DataProduct::Statistics,
        UNDERLYING_FILLS,
    ),
    (InstrumentClass::Option, DataProduct::Statistics, DAY_FILLS),
    (InstrumentClass::Future, DataProduct::Statistics, DAY_FILLS),
    (InstrumentClass::Equity, DataProduct::Fundamentals, &[]),
    (
        InstrumentClass::Equity,
        DataProduct::Earnings,
        &[
            "eps_actual",
            "eps_estimate",
            "fiscal_period",
            "fiscal_year",
            "report_date",
            "timing",
            "verified",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::News,
        &["source", "summary", "url"],
    ),
    (InstrumentClass::Equity, DataProduct::Search, SEARCH),
    // `indexes/` rows state no `name`.
    (
        InstrumentClass::Index,
        DataProduct::Search,
        &["class", "provider"],
    ),
    (InstrumentClass::Crypto, DataProduct::Search, SEARCH),
    (
        InstrumentClass::Future,
        DataProduct::Search,
        &["provider", "name", "kind", "exchange", "expiry_date"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &["class", "tradable", "shortable", "fractionable", "halted"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        &[
            "class",
            "currency",
            "tick_size",
            "quantity_step",
            "min_quantity",
            "tradable",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &["class", "kind", "exchange"],
    ),
    // Its ladders are the JSON row's `facts`, which no column holds.
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        &["class", "multiplier", "tradable"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Details,
        &[
            "name",
            "country",
            "tradable",
            "shortable",
            "fractionable",
            "sector",
            "ceo",
            "employees",
            "founded_year",
            "market_cap",
            "pe",
            "float",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Details,
        &["name", "tradable"],
    ),
];

/// What it serves of an equity past the regular session.
const BARS_AND_TRADES: &[DataProduct] = &[DataProduct::Bars, DataProduct::Trades];

pub static FACTS: plugin::Facts = plugin::Facts {
    id: "robinhood-web",
    seat: taji_plugin::vendor::Seat::Captured,
    reads: READS,
    fills: FILLS,
    words: WORDS,
    kinds: KINDS,
    details_from: DETAILS_FROM,
    sessions: &[
        (
            InstrumentClass::Equity,
            EquitySession::Extended,
            BARS_AND_TRADES,
        ),
        (InstrumentClass::Equity, EquitySession::H24, BARS_AND_TRADES),
        (InstrumentClass::Equity, EquitySession::Pre, BARS_AND_TRADES),
        (
            InstrumentClass::Equity,
            EquitySession::Post,
            BARS_AND_TRADES,
        ),
    ],
    lists: &[InstrumentClass::Future],
    finds_none: &[InstrumentClass::Future],
    // A capped answer; a now read's `optstat` beside its daily series.
    unranged: &[DataProduct::News, DataProduct::Statistics],
    inputs,
    formats: &FORMATS,
    permits: plugin::SOCKETS,
    overnight_live: true,
    sampled: &[(InstrumentClass::Equity, DataProduct::Trades)],
    now_only: &[
        DataProduct::Search,
        DataProduct::Details,
        DataProduct::Instrument,
        DataProduct::Fundamentals,
    ],
    parse,
    rows: typed_rows,
    refuses: |product, g| refuses(product, &g.symbols),
    bars_cap: Some(&CAP),
    // Its book is a dxFeed `Order` source per class (`book_source`), whose own docs name `NTV` "NASDAQ
    // Total View", `GLBX` "CME Globex" and `AGGREGATE` "Aggregate order book (futures depth and NASDAQ
    // Level II)" (docs.dxfeed.com/dxfeed/api/com/dxfeed/event/market/OrderSource.html, fetched
    // 2026-12-01). Each is the whole book, one row an order, with no level count; a Globex
    // book names a platform, not an exchange MIC, and the pair's aggregate no venue.
    book: &[
        (
            InstrumentClass::Equity,
            plugin::BookScope {
                levels: None,
                venues: Some(&["XNAS"]),
            },
        ),
        (
            InstrumentClass::Crypto,
            plugin::BookScope {
                levels: None,
                venues: None,
            },
        ),
        (
            InstrumentClass::Future,
            plugin::BookScope {
                levels: None,
                venues: None,
            },
        ),
    ],
    offer: Some(&crate::offer::OFFER),
    ..plugin::Facts::NONE
};

/// [`FACTS`] with the window on: keyless, since the sign-in lives in Chrome's profile, and live 1m equity bars
/// alone, one symbol at a time, so the hub sends a second symbol to the next provider before it asks.
static WINDOW_FACTS: plugin::Facts = plugin::Facts {
    seat: taji_plugin::vendor::Seat::Keyless,
    reads: &[
        (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
        (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
        (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    ],
    capacity: &[(DataProduct::Bars, 1)],
    ..FACTS
};

/// What its mapper reads of a `product` body: an `instrument`, `search`,
/// `news` or `statistics` body itself, else agentic's frames off the same
/// bodies.
fn inputs(product: DataProduct, body: &Value) -> Vec<Value> {
    use DataProduct::{Instrument, News, Search, Statistics};
    match product {
        Instrument | Search | News | Statistics => vec![body.clone()],
        _ => reads::reference_rows::frames(product, body),
    }
}

/// `raw`'s typed rows of `product`: web's own mappers, else agentic's over
/// the same bodies.
fn typed_rows(product: DataProduct, raw: &Value, seen: i64) -> plugin::Rows {
    use reads::reference_rows::{details_rows, earnings_rows, fundamentals_rows};
    match product {
        DataProduct::Instrument => plugin::Rows::Instrument(instrument_rows(raw, seen)),
        DataProduct::Search => plugin::Rows::Search(search_rows(raw, seen)),
        DataProduct::News => plugin::Rows::News(news_rows(raw, seen)),
        DataProduct::Fundamentals => plugin::Rows::Fundamentals(fundamentals_rows(raw, seen)),
        DataProduct::Earnings => plugin::Rows::Earnings(earnings_rows(raw, seen)),
        DataProduct::Details => plugin::Rows::Details(details_rows(raw, seen)),
        DataProduct::Statistics => plugin::Rows::Statistics(statistics_rows(raw, seen)),
        _ => plugin::Rows::None,
    }
}

/// Robinhood web's market data: one md socket, seated off the
/// `robinhood-web` record, its bars' and ticks', whose client answers every
/// REST read.
#[derive(Default)]
pub struct RobinhoodWeb {
    seated: Mutex<Option<Arc<RhWebStream>>>,
    /// The client a link's sign-in proved through, the next seat's on its
    /// login.
    proved: Mutex<Option<Arc<WebClient>>>,
    /// Robinhood's window, with `TAJI_ROBINHOOD_WINDOW=1`: the source seats its stream in place of a login's.
    window: Option<Arc<Shared>>,
    /// The client a test seats in place of the record's.
    #[cfg(any(test, feature = "test-endpoint"))]
    held: Option<Arc<WebClient>>,
    /// The fake vendor's REST base and md socket a test's clients go to.
    #[cfg(any(test, feature = "test-endpoint"))]
    at: Option<(String, String)>,
}

impl RobinhoodWeb {
    /// A web served through `window`, on no login.
    pub(crate) fn windowed(window: Arc<Shared>) -> Self {
        Self {
            window: Some(window),
            ..Self::default()
        }
    }

    /// A web whose seat is `client`, whatever the vault holds. Tests only.
    #[cfg(any(test, feature = "test-endpoint"))]
    pub fn on(client: WebClient) -> Self {
        Self {
            held: Some(Arc::new(client)),
            ..Self::default()
        }
    }

    /// A web whose clients go to the REST base `rest` and the md socket `md`.
    /// Tests only.
    #[cfg(any(test, feature = "test-endpoint"))]
    pub fn at(rest: &str, md: &str) -> Self {
        Self {
            at: Some((rest.to_string(), md.to_string())),
            ..Self::default()
        }
    }

    /// The REST base and md socket a test's clients go to: its fake vendor's,
    /// else a closed loopback port, never the vendor.
    #[cfg(any(test, feature = "test-endpoint"))]
    fn bases(&self) -> (String, String) {
        self.at.clone().unwrap_or_else(|| {
            let closed = "http://127.0.0.1:9";
            (closed.to_string(), "ws://127.0.0.1:9/".to_string())
        })
    }

    /// `client`, in a test on [`Self::bases`].
    fn aimed(&self, client: WebClient) -> WebClient {
        #[cfg(any(test, feature = "test-endpoint"))]
        let client = {
            let (rest, md) = self.bases();
            client.at(&rest, &md)
        };
        client
    }

    /// The client a seat streams on: a test's held one, else the one a link
    /// proved on the login `cx` holds, else a new one on it; none with no
    /// login.
    fn seat_client(&self, cx: &Cx) -> Option<Arc<WebClient>> {
        #[cfg(any(test, feature = "test-endpoint"))]
        if let Some(client) = &self.held {
            return Some(client.clone());
        }
        let proved = lock(&self.proved).take();
        let login = cx.login(None)?;
        if let Some(proved) = proved.filter(|client| client.login().id() == login.id()) {
            return Some(proved);
        }
        match WebClient::new(login) {
            Ok(client) => Some(Arc::new(self.aimed(client))),
            Err(_) => {
                let why = VendorError::ClientBuild;
                log::warn!("hub: robinhood-web streams nothing ({why})");
                None
            }
        }
    }

    /// The seated stream.
    ///
    /// # Errors
    /// [`VendorError::NoStoredCredentials`] while none is seated.
    fn stream(&self) -> Result<Arc<RhWebStream>, VendorError> {
        lock(&self.seated)
            .clone()
            .ok_or(VendorError::NoStoredCredentials)
    }

    /// The seated sign-in's client.
    ///
    /// # Errors
    /// As [`Self::stream`], and for a window stream, which has none.
    fn client(&self) -> Result<Arc<WebClient>, VendorError> {
        (self.stream()?.client().cloned()).ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for RobinhoodWeb {
    fn facts(&self) -> &'static plugin::Facts {
        if self.window.is_some() {
            &WINDOW_FACTS
        } else {
            &FACTS
        }
    }

    /// Its bodies read at once as agentic's three tool frames.
    fn details_rows(
        &self,
        answered: &[(DataProduct, Value)],
        seen: i64,
    ) -> Option<Vec<reference::details::Row>> {
        Some(reads::reference_rows::details_of(answered, seen))
    }

    /// One stream over the client a link proved, else over the login the
    /// host admitted; the one it replaces ends and every upstream on it
    /// lapses. No login, nothing. With the window, a window stream, whose window [`Source::switch`] starts; nothing
    /// lands in `seated`, so no budget or expiry is read.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        if let Some(window) = &self.window {
            let stream = Arc::new(RhWebStream::window(window.end()));
            window.seat(&stream);
            return Some(Seated {
                history: None,
                live: Some(stream),
                kept: true,
            });
        }
        let stream = (self.seat_client(cx)).map(|client| Arc::new(RhWebStream::new(client)));
        let held = std::mem::replace(&mut *lock(&self.seated), stream.clone());
        if let Some(held) = held {
            let why = "the robinhood-web sign-in changed";
            held.end(why);
            cx.lapse(why);
        }
        let stream = stream?;
        // `taji-trading` is compiled without `cfg!(test)` here, so a unit-test
        // seat would race `GET /instruments/?symbol=SPY` into `source::tests::rest`.
        #[cfg(not(test))]
        cx.keep_warm(&stream, crate::client::WARM_EVERY, |s| async move {
            if let Some(client) = s.client() {
                client.warm().await;
            }
        });
        Some(Seated {
            history: Some(stream.clone()),
            live: Some(stream),
            kept: false,
        })
    }

    /// The hosts its login reaches: the vendor's; in a test, its bases'. None with the window on: Chrome
    /// dials Robinhood, Taji does not.
    fn hosts(&self) -> Vec<String> {
        if self.window.is_some() {
            return Vec::new();
        }
        #[cfg(any(test, feature = "test-endpoint"))]
        {
            let (rest, md) = self.bases();
            let mut hosts: Vec<String> = [rest, md]
                .iter()
                .filter_map(|url| Some(reqwest::Url::parse(url).ok()?.host_str()?.to_owned()))
                .collect();
            hosts.dedup();
            hosts
        }
        #[cfg(not(any(test, feature = "test-endpoint")))]
        HOSTS.iter().map(|&host| host.to_owned()).collect()
    }

    /// The vendor's verdict on `login`, a sign-in captured off the user's own
    /// session: a streaming token minted within [`plugin::CHECK_TIMEOUT`]
    /// is the yes, and the client it proved through is kept for the next seat
    /// on that login.
    async fn check(&self, login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        let Ok(client) = WebClient::new(login.clone()) else {
            *lock(&self.proved) = None;
            return Some((KeyVerdict::Unreachable, None));
        };
        let client = self.aimed(client);
        let wait = plugin::CHECK_TIMEOUT;
        let (verdict, proved) = match tokio::time::timeout(wait, client.stream_token()).await {
            Ok(Ok(_)) => (KeyVerdict::Accepted, Some(Arc::new(client))),
            Ok(Err(BrokerageError::Network(_))) | Err(_) => (KeyVerdict::Unreachable, None),
            Ok(Err(e)) => (KeyVerdict::Refused(e.to_string()), None),
        };
        *lock(&self.proved) = proved;
        Some((verdict, None))
    }

    /// No plan: a sign-in reads what the web app reads.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    async fn quote(
        &self,
        cx: &Cx,
        item: &Subject,
        _words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        quote(self, cx, item, now).await
    }

    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        read(self, cx, ask).await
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

    /// The seated sign-in's budgets beside its socket's symbols.
    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        let Ok(stream) = self.stream() else {
            return Vec::new();
        };
        let Some(client) = stream.client() else {
            return Vec::new();
        };
        let mut limits = client.spend();
        limits.push(stream.spend());
        vec![(client.login().label().to_owned(), limits)]
    }

    fn expired(&self) -> bool {
        self.client().is_ok_and(|client| client.spent())
    }

    fn down(&self) -> Option<plugin::Downed> {
        self.window.as_ref().and_then(|window| window.down())
    }

    fn reopens(&self) -> bool {
        self.window.is_some()
    }

    /// The window's sidecar may start again, and its task runs the page again, or a new Chrome.
    fn reopen(&self) {
        if let Some(window) = &self.window {
            window.reopen();
        }
    }

    /// The window runs while the hub reads the provider; its Chrome closes when it stops.
    fn switch(&self, cx: &Cx, on: bool) {
        let Some(window) = &self.window else {
            return;
        };
        if on {
            let moved = cx.clone();
            window.start(|task| cx.spawn(task), move || moved.moved());
        } else {
            window.stop();
        }
    }
}

/// The feeds `ask` reads: an index's value is its `Trade`; an equity's, an
/// option's, a pair's or a future's quote is its book and its prints.
fn feeds(class: InstrumentClass, product: DataProduct) -> Option<&'static [Feed]> {
    use InstrumentClass::{Crypto, Equity, Future, Index, Option};
    match (class, product) {
        (Index, DataProduct::Quotes | DataProduct::Trades)
        | (Equity | Option | Crypto | Future, DataProduct::Trades) => Some(&[Feed::Trades]),
        (Equity | Option | Crypto | Future, DataProduct::Quotes) => {
            Some(&[Feed::Quotes, Feed::Trades])
        }
        (Equity | Crypto | Future, DataProduct::Depth) => Some(&[Feed::Depth]),
        _ => None,
    }
}

/// Why web streams no `product` of `symbols`, before any is ranked: a
/// continuous's quotes and book are its contract's, so the next provider
/// streams them.
fn refuses(product: DataProduct, symbols: &[Subject]) -> Option<String> {
    let continuous = symbols
        .iter()
        .any(|symbol| matches!(symbol, Subject::Continuous { .. }));
    (continuous && matches!(product, DataProduct::Quotes | DataProduct::Depth)).then(|| {
        format!(
            "streams a continuous's bars and trades, not its {}",
            product.wire()
        )
    })
}

/// A web refusal as the hub's: a root no product names is `NotListed`.
fn vendor(e: BrokerageError, symbol: &str) -> VendorError {
    match e {
        BrokerageError::NotFound(_) => VendorError::NotListed {
            provider: provider(),
            symbol: symbol.to_string(),
        },
        BrokerageError::RateLimited { retry_after_ms } => {
            VendorError::RateLimited { retry_after_ms }
        }
        BrokerageError::Unsupported(why) => VendorError::NoSource(why),
        BrokerageError::Refused { status: 403, .. } => {
            VendorError::NoSource(format!("robinhood-web is refused {symbol}'s read"))
        }
        BrokerageError::Auth(why) => VendorError::PlanRefused(why),
        e => VendorError::Vendor(e.to_string()),
    }
}

/// One live product for one symbol off the seated stream, each row its
/// [`row_pair`], for depth its [`Book`] whole, or for a chain each contract's
/// row ([`live_chain`]). A spent sign-in refuses the provider, as agentic's does.
fn open_ticks(
    web: &RobinhoodWeb,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    if (ask.class, ask.product) == (InstrumentClass::Option, DataProduct::Chains) {
        let (stream, client) = (web.stream()?, web.client()?);
        let (chain_cx, ask) = (cx.clone(), ask.clone());
        return Ok(cx.spawn(async move {
            let _ = tx.send(live_chain((&stream, &client), &chain_cx, &ask, &tx).await);
        }));
    }
    if ask.product == DataProduct::Statistics {
        let feeds = statistics_feeds(ask.class)
            .ok_or_else(|| VendorError::NoSource(ask.product.wire().to_string()))?;
        let (stream, ask) = (web.stream()?, ask.clone());
        return Ok(cx.spawn(async move {
            if let Some(end) = live_statistics(&stream, feeds, &ask, &tx).await {
                let _ = tx.send(end);
            }
        }));
    }
    let feeds = feeds(ask.class, ask.product)
        .ok_or_else(|| VendorError::NoSource(ask.product.wire().to_string()))?;
    let stream = web.stream()?;
    let (item, symbol, class) = (ask.asked.clone(), ask.symbol(), ask.class);
    let book = (ask.product == DataProduct::Depth).then(Book::default);
    // The md socket's `Quote` states no option's sizes (`NaN`); `marketdata/options/` states them.
    let sizes =
        ((class, ask.product) == (InstrumentClass::Option, DataProduct::Quotes)).then(|| {
            let (sizes_tx, sizes) = watch::channel(Sizes::default());
            cx.spawn(poll_sizes(stream.clone(), symbol.clone(), sizes_tx));
            sizes
        });
    Ok(cx.spawn(async move {
        let opened = async {
            let mut rxs = Vec::new();
            for feed in feeds {
                rxs.push(stream.subscribe_ticks(*feed, &item).await?);
            }
            Ok(rxs)
        };
        let end = match opened.await {
            Err(e) => unopened(e),
            Ok(rxs) => match relay((&symbol, class), book, rxs, sizes, &tx).await {
                Some(end) => end,
                None => return,
            },
        };
        let _ = tx.send(end);
    }))
}

/// A subscription the stream refused, as its upstream's end.
fn unopened(e: BrokerageError) -> TickEvent {
    match e {
        BrokerageError::Auth(_) => TickEvent::PlanRefused(e.to_string()),
        BrokerageError::NotFound(_) => TickEvent::Refused {
            status: 404,
            why: e.to_string(),
        },
        e => TickEvent::Lapsed(e.to_string()),
    }
}

/// How often an option's live quote reads its sizes off `marketdata/options/`.
const SIZES_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// An option's sides as `marketdata/options/` last stated them: each price with
/// its size in contracts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sizes {
    bid: Option<(Decimal, Decimal)>,
    ask: Option<(Decimal, Decimal)>,
}

impl Sizes {
    fn of(row: &Value) -> Self {
        let side =
            |price: &str, size: &str| px::from_json(&row[price]).zip(px::from_json(&row[size]));
        Self {
            bid: side("bid", "bid_size"),
            ask: side("ask", "ask_size"),
        }
    }

    /// Each side of `quote` sized where it stands at the price these were
    /// stated at, else unsized: a size is its own price's.
    fn onto(self, quote: &mut QuoteTick) {
        let at = |side: Option<(Decimal, Decimal)>, price: Option<Decimal>| {
            side.filter(|(at, _)| Some(*at) == price)
                .map(|(_, size)| size)
        };
        quote.bid_size = at(self.bid, quote.bid_price);
        quote.ask_size = at(self.ask, quote.ask_price);
    }
}

/// `symbol`'s [`Sizes`] read every [`SIZES_EVERY`] into `tx` until its relay
/// ends; a read that fails states none, so no size outlives its read.
async fn poll_sizes(stream: Arc<RhWebStream>, symbol: String, tx: watch::Sender<Sizes>) {
    let Some(client) = stream.client() else {
        return;
    };
    let mut every = tokio::time::interval(SIZES_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    while !tx.is_closed() {
        every.tick().await;
        let read = async {
            let id = option_id(client, &symbol).await?;
            let url = client.url(&format!(
                "marketdata/options/?ids={id}&include_all_sessions=true"
            ));
            let data = tool_data(
                &page(client, &url).await?,
                now_ns().div_euclid(1_000_000_000),
            );
            market::decode_option_quotes(&data).map_err(|e| BrokerageError::Provider(e.to_string()))
        };
        let sizes = match read.await {
            Ok(rows) => rows.first().map(Sizes::of).unwrap_or_default(),
            Err(e) => {
                log::debug!("robinhood-web: {symbol}'s sizes unread: {e}");
                Sizes::default()
            }
        };
        tx.send_if_modified(|held| std::mem::replace(held, sizes) != sizes);
    }
}

/// What a live chain subscribes per contract, as the web app's chain does.
const CHAIN_FEEDS: [Feed; 4] = [Feed::Quotes, Feed::Trades, Feed::Greeks, Feed::Summary];

/// `ask`'s live chain until it ends: its contracts ([`live_contracts`]), each
/// one [`ChainRow`] its [`CHAIN_FEEDS`]' rows update ([`fold`]), sent whole on
/// each update.
async fn live_chain(
    (stream, client): (&RhWebStream, &WebClient),
    cx: &Cx,
    ask: &TickAsk,
    tx: &TickTx,
) -> TickEvent {
    use broadcast::error::RecvError;
    let rows = match live_contracts(client, ask).await {
        Ok(rows) => rows,
        Err(end) => return *end,
    };
    let items: Vec<Subject> = (rows.iter())
        .map(|row| Subject::Instrument(row.instrument()))
        .collect();
    let asks: Vec<(Feed, &Subject)> = (items.iter())
        .flat_map(|item| CHAIN_FEEDS.map(|feed| (feed, item)))
        .collect();
    let rxs = match stream.subscribe_ticks_all(&asks).await {
        Ok(rxs) => rxs,
        Err(e) => return unopened(e),
    };
    let rxs = (rxs.into_iter()).enumerate().map(|(n, rx)| {
        let ticks = futures_util::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(tick) => return Some((tick, rx)),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                }
            }
        });
        (n / CHAIN_FEEDS.len(), Box::pin(ticks))
    });
    let end = chain_relay(cx, tx, rows, rxs, |row, tick, now| match tick {
        Tick::Rows(md) => {
            let mut given = false;
            for md in &md {
                given |= fold(row, md, now);
            }
            Ok(given.then(|| row.clone().with_mid()))
        }
        Tick::Ended(lost) if lost.spent() => {
            Err(Box::new(TickEvent::PlanRefused(lost.to_string())))
        }
        Tick::Ended(lost) => Err(Box::new(TickEvent::Lapsed(lost.to_string()))),
    });
    end.await
        .unwrap_or_else(|| TickEvent::Lapsed("the robinhood-web stream closed".to_string()))
}

/// `ask`'s contracts as listing rows off [`WebChain`]'s listing and contract
/// walk: of `ask.expiry`, else the nearest listed on or after today (New
/// York), inside its right and strikes.
///
/// # Errors
/// The upstream's end: the sign-in refused, the underlying or the expiry
/// unlisted, or no contract inside the narrowing.
async fn live_contracts(
    client: &WebClient,
    ask: &TickAsk,
) -> Result<Vec<ChainRow>, Box<TickEvent>> {
    use chain::ChainCalls as _;
    let underlying = bare_underlying(&ask.symbol());
    let calls = WebChain {
        client,
        index: ask.asked.class() == Some(InstrumentClass::Index),
    };
    let ended = |e: VendorError| {
        Box::new(match e {
            VendorError::PlanRefused(why) => TickEvent::PlanRefused(why),
            e @ VendorError::NotListed { .. } => TickEvent::Refused {
                status: 404,
                why: e.to_string(),
            },
            e => TickEvent::Lapsed(e.to_string()),
        })
    };
    let (listed, _) = calls.listing(&underlying).await.map_err(ended)?;
    let expiry = match ask.expiry {
        Some(expiry) => expiry.to_string(),
        None => {
            let today = plugin::read::today(taji_plugin::clock::now().as_second());
            (listed.iter())
                .filter_map(|row| row["expiration_date"].as_str())
                .filter(|date| *date >= today.as_str())
                .min()
                .map(str::to_string)
                .ok_or_else(|| {
                    Box::new(TickEvent::Refused {
                        status: 404,
                        why: format!("robinhood-web lists no {underlying} expiry from {today}"),
                    })
                })?
        }
    };
    let (contracts, _) = (calls.instruments(&underlying, &listed, &expiry).await).map_err(ended)?;
    let rows: Vec<ChainRow> = (market::join_listing(contracts, &listed).iter())
        .filter_map(|contract| chain::contract_row(&underlying, contract))
        .filter(|row| !ask.narrows(row))
        .collect();
    if rows.is_empty() {
        return Err(Box::new(TickEvent::Refused {
            status: 400,
            why: format!("robinhood-web: no contract of {underlying} {expiry} inside the filter"),
        }));
    }
    Ok(rows)
}

/// One md row of a contract folded into its chain `row` at `now` (UTC
/// seconds): a `Quote` its sides and their time, a `Trade` its last print and
/// the day's volume, `Greeks` its IV and greeks, a `Summary` its open
/// interest. A quote's `NaN` side is no side; any other `NaN` leaves its figure
/// as it was. Whether any was given.
fn fold(row: &mut ChainRow, md: &Value, now: i64) -> bool {
    let mut given = false;
    let mut set = |figure: &mut Option<Decimal>, key: &str| {
        if let Some(value) = px::from_json(&md[key]) {
            *figure = Some(value);
            given = true;
        }
    };
    match keyed(md).map(|(kind, _)| kind) {
        Some(Kind::Quote) => {
            // A quote is the whole book, so a side with no price is none now.
            row.bid = px::from_json(&md["bidPrice"]);
            row.ask = px::from_json(&md["askPrice"]);
            given = true;
            let at = ms_ns(&md["bidTime"]).max(ms_ns(&md["askTime"]));
            row.ts = match at {
                Some(ns) => jiff::Timestamp::from_nanosecond(i128::from(ns)).ok(),
                None => jiff::Timestamp::from_second(now).ok(),
            };
        }
        Some(Kind::Trade) => {
            set(&mut row.last, "price");
            if let Some(ns) = ms_ns(&md["time"]) {
                row.last_ts = jiff::Timestamp::from_nanosecond(i128::from(ns)).ok();
            }
            if let Ok(Some(volume)) = plugin::read::count(&md["dayVolume"]) {
                row.volume = Some(volume);
                given = true;
            }
        }
        Some(Kind::Greeks) => {
            set(&mut row.iv, "volatility");
            set(&mut row.delta, "delta");
            set(&mut row.gamma, "gamma");
            set(&mut row.theta, "theta");
            set(&mut row.vega, "vega");
            set(&mut row.rho, "rho");
        }
        Some(Kind::Summary) => {
            if let Ok(Some(open)) = plugin::read::count(&md["openInterest"]) {
                row.open_interest = Some(open);
                given = true;
            }
        }
        _ => {}
    }
    given
}

/// What a live `statistics` stream subscribes per class: an underlying's
/// `Summary`, `Underlying` and `Series`; a contract's `Summary` alone.
fn statistics_feeds(class: InstrumentClass) -> Option<&'static [Feed]> {
    use InstrumentClass::{Equity, Future, Index, Option};
    match class {
        Equity | Index => Some(&[Feed::Summary, Feed::Underlying, Feed::Series]),
        Option | Future => Some(&[Feed::Summary]),
        _ => None,
    }
}

/// `ask`'s live statistics over `feeds` until the stream ends: one frame per
/// md frame that carries a figure; `None` once the consumer is gone.
async fn live_statistics(
    stream: &RhWebStream,
    feeds: &[Feed],
    ask: &TickAsk,
    tx: &TickTx,
) -> Option<TickEvent> {
    use broadcast::error::RecvError;
    use futures_util::StreamExt as _;
    let asks: Vec<(Feed, &Subject)> = feeds.iter().map(|feed| (*feed, &ask.asked)).collect();
    let rxs = match stream.subscribe_ticks_all(&asks).await {
        Ok(rxs) => rxs,
        Err(e) => return Some(unopened(e)),
    };
    let mut ticks = futures_util::stream::select_all(rxs.into_iter().map(|rx| {
        Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(tick) => return Some((tick, rx)),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                }
            }
        }))
    }));
    let symbol = ask.symbol();
    while let Some(tick) = ticks.next().await {
        match tick {
            Tick::Rows(md) => {
                let now = now_ns();
                let rows: Vec<_> = (md.iter())
                    .flat_map(|row| live_statistics_rows(&symbol, row, now))
                    .collect();
                let batch = reference::statistics::to_batch(&rows);
                if let Some(frame) = stream::batched("robinhood-web statistics", batch)
                    && tx.send(frame).is_err()
                {
                    return None;
                }
            }
            Tick::Ended(lost) if lost.spent() => {
                return Some(TickEvent::PlanRefused(lost.to_string()));
            }
            Tick::Ended(lost) => return Some(TickEvent::Lapsed(lost.to_string())),
        }
    }
    Some(TickEvent::Lapsed(
        "the robinhood-web stream closed".to_string(),
    ))
}

/// One md row's statistics as `symbol`'s, seen at `now` (ns). `"NaN"` or an
/// absent figure is no row. A day figure's `ts_ref` is its session's UTC
/// midnight off dxFeed's `dayId`, never inferred; a `Summary`'s `close` is
/// stated only once its `dayClosePriceType` is `FINAL`, before which it is
/// the day's last price. A `Series`' `expiry_iv` has its expiration's.
pub(crate) fn live_statistics_rows(
    symbol: &str,
    md: &Value,
    now: i64,
) -> Vec<reference::statistics::Row> {
    // dxFeed's day id (days since the epoch) as that day's UTC midnight, ns.
    let day = |id: &Value| {
        let id = px::from_json(id)?.to_i64().filter(|id| *id > 0)?;
        id.checked_mul(86_400 * 1_000_000_000)
    };
    let mut out = Vec::new();
    let mut push = |stat, key: &str, ts_event, ts_ref| {
        if let Some(price) = px::from_json(&md[key]) {
            out.push(reference::statistics::Row {
                symbol: symbol.to_string(),
                ts_event,
                ts_init: now,
                ts_ref,
                stat: Some(stat),
                price: Some(price),
                ..Default::default()
            });
        }
    };
    match keyed(md).map(|(kind, _)| kind) {
        Some(Kind::Summary) => {
            if let Some(session) = day(&md["dayId"]) {
                let at = Some(session);
                push(Stat::Open, "dayOpenPrice", now, at);
                push(Stat::High, "dayHighPrice", now, at);
                push(Stat::Low, "dayLowPrice", now, at);
                if md["dayClosePriceType"] == "FINAL" {
                    push(Stat::Close, "dayClosePrice", now, at);
                }
            }
        }
        Some(Kind::Underlying) => {
            let at = ms_ns(&md["time"]).unwrap_or(now);
            push(Stat::Iv, "volatility", at, None);
            push(Stat::CallVolume, "callVolume", at, None);
            push(Stat::PutVolume, "putVolume", at, None);
        }
        Some(Kind::Series) => {
            if let Some(expiry) = day(&md["expiration"]) {
                push(Stat::ExpiryIv, "volatility", now, Some(expiry));
            }
        }
        _ => {}
    }
    out
}

/// `rxs`' rows as `symbol`'s events on `tx` until the feed ends: the end, or
/// `None` once no consumer listens. With `sizes`, each quote takes them
/// ([`Sizes::onto`]), and the last quote is sent again when they change. A kept `book` (its one feed) applies
/// every [`Tick::Rows`] already queued before it builds one frame, since a
/// frame costs the whole book; a lag ends it, since a lost row leaves it wrong until the
/// next snapshot, which only a fresh subscription is sent.
async fn relay(
    (symbol, class): (&str, InstrumentClass),
    mut book: Option<Book>,
    rxs: Vec<broadcast::Receiver<Tick>>,
    mut sizes: Option<watch::Receiver<Sizes>>,
    tx: &TickTx,
) -> Option<TickEvent> {
    use broadcast::error::{RecvError, TryRecvError};
    let mut quoted: Option<Value> = None;
    let sized = |row: &Value, sizes: &mut Option<watch::Receiver<Sizes>>| {
        let (mut quote, print) = row_pair((symbol, class), row, now_ns());
        if let (Some(quote), Some(sizes)) = (quote.as_mut(), sizes.as_mut()) {
            sizes.borrow_and_update().onto(quote);
        }
        stream::events((quote, print))
    };
    let mut rxs = rxs.into_iter();
    let mut first = rxs.next().expect("a feed per ask");
    let mut second = rxs.next();
    loop {
        let queued = match book.is_some().then(|| first.try_recv()) {
            Some(Ok(tick)) => Some(Ok(tick)),
            Some(Err(TryRecvError::Lagged(n))) => Some(Err(RecvError::Lagged(n))),
            Some(Err(TryRecvError::Closed)) => Some(Err(RecvError::Closed)),
            Some(Err(TryRecvError::Empty)) | None => None,
        };
        let tick = match queued {
            Some(tick) => tick,
            None => {
                let frame = book.as_mut().and_then(|book| book.frame(symbol, now_ns()));
                if frame.is_some_and(|frame| tx.send(frame).is_err()) {
                    return None;
                }
                tokio::select! {
                    tick = first.recv() => tick,
                    Some(tick) = async {
                        match second.as_mut() {
                            Some(rx) => Some(rx.recv().await),
                            None => None,
                        }
                    } => tick,
                    Some(()) = async {
                        match sizes.as_mut() {
                            Some(rx) => rx.changed().await.ok(),
                            None => None,
                        }
                    } => {
                        for event in quoted.iter().flat_map(|row| sized(row, &mut sizes)) {
                            if tx.send(event).is_err() {
                                return None;
                            }
                        }
                        continue;
                    }
                }
            }
        };
        match tick {
            Ok(Tick::Rows(rows)) => match book.as_mut() {
                Some(book) => {
                    for row in &rows {
                        if let Err(why) = book.apply(row) {
                            log::warn!("robinhood-web: {symbol}'s book refused {why}");
                        }
                    }
                }
                None => {
                    for row in &rows {
                        if keyed(row).is_some_and(|(kind, _)| kind == Kind::Quote) {
                            quoted = Some(row.clone());
                        }
                        for event in sized(row, &mut sizes) {
                            if tx.send(event).is_err() {
                                return None;
                            }
                        }
                    }
                }
            },
            Ok(Tick::Ended(lost)) if lost.spent() => {
                return Some(TickEvent::PlanRefused(lost.to_string()));
            }
            Ok(Tick::Ended(lost)) => return Some(TickEvent::Lapsed(lost.to_string())),
            Err(RecvError::Lagged(n)) if book.is_some() => {
                return Some(TickEvent::Lapsed(format!(
                    "robinhood-web: {symbol}'s book missed {n} rows"
                )));
            }
            Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => {
                return Some(TickEvent::Lapsed(
                    "the robinhood-web stream closed".to_string(),
                ));
            }
        }
    }
}

/// One TotalView order standing in the book.
#[derive(Debug)]
struct Level {
    side: &'static str,
    price: Decimal,
    size: Decimal,
    time_ns: Option<i64>,
}

/// One symbol's TotalView book, kept off its `Order` rows by `index`. A
/// snapshot is one transaction: pending from its first row to its last, as
/// dxFeed's are, so a half-sent book never goes out.
#[derive(Debug, Default)]
struct Book {
    levels: HashMap<String, Level>,
    pending: bool,
    snapshot: bool,
    /// A snapshot has begun: a book joined mid-stream holds only deltas, so
    /// it frames nothing before one.
    seeded: bool,
    /// A row applied since the last frame.
    changed: bool,
}

impl Book {
    /// One `Order` row applied: a snapshot's first clears the book, a
    /// removal, a `NaN` or a non-positive size takes the order out, and the
    /// rest upsert it.
    ///
    /// # Errors
    /// An upsert whose `side` is no word Taji maps, or with no `index` or
    /// price; the book is unchanged.
    fn apply(&mut self, row: &Value) -> Result<(), String> {
        let flags = Flags::of(row);
        if flags.begins() {
            self.levels.clear();
            self.snapshot = true;
            self.seeded = true;
        }
        if flags.closes() {
            self.snapshot = false;
        }
        self.pending = self.snapshot || flags.pending();
        let index = match &row["index"] {
            Value::String(index) => index.clone(),
            Value::Number(index) => index.to_string(),
            _ => return Err(format!("an order with no index: {row}")),
        };
        let size = px::from_json(&row["size"]).filter(|size| *size > Decimal::ZERO);
        let Some(size) = size.filter(|_| !flags.sentinel()) else {
            self.levels.remove(&index);
            self.changed = true;
            return Ok(());
        };
        let side = match row["side"].as_str() {
            Some("BUY") => "bid",
            Some("SELL") => "ask",
            side => return Err(format!("an order on side {side:?}")),
        };
        let price =
            px::from_json(&row["price"]).ok_or_else(|| format!("an order with no price: {row}"))?;
        self.levels.insert(
            index,
            Level {
                side,
                price,
                size,
                time_ns: ms_ns(&row["time"]),
            },
        );
        self.changed = true;
        Ok(())
    }

    /// The book as `symbol`'s depth rows taken at `now`: bids best (highest)
    /// first, then asks best (lowest) first, each side's levels from 0, one
    /// row per order. Each stands at the newest order's time.
    fn rows(&self, symbol: &str, now: i64) -> Vec<depth::Row> {
        let ts_event = self
            .levels
            .values()
            .filter_map(|level| level.time_ns)
            .max()
            .unwrap_or(now);
        let mut rows = Vec::new();
        for (side, highest_first) in [("bid", true), ("ask", false)] {
            let mut orders: Vec<(&String, &Level)> = self
                .levels
                .iter()
                .filter(|(_, level)| level.side == side)
                .collect();
            orders.sort_by(|(i, a), (j, b)| {
                let by_price = a.price.cmp(&b.price);
                let by_price = if highest_first {
                    by_price.reverse()
                } else {
                    by_price
                };
                by_price.then(i.cmp(j))
            });
            rows.extend(
                orders
                    .into_iter()
                    .zip(0_i64..)
                    .map(|((_, order), level)| depth::Row {
                        symbol: symbol.to_string(),
                        ts_event,
                        ts_init: now,
                        side: Some(side.into()),
                        level,
                        price: Some(order.price),
                        size: Some(order.size),
                        ..Default::default()
                    }),
            );
        }
        rows
    }

    /// The book as one depth frame when a snapshot has seeded it, a row
    /// changed it and no transaction is open.
    fn frame(&mut self, symbol: &str, now: i64) -> Option<TickEvent> {
        if !self.seeded || self.pending || !self.changed {
            return None;
        }
        self.changed = false;
        stream::batched(
            "robinhood-web book",
            depth::to_batch(&self.rows(symbol, now)),
        )
    }
}

/// A vendor instant in epoch ms as ns; `0` is none.
fn ms_ns(at: &Value) -> Option<i64> {
    at.as_i64()
        .filter(|ms| *ms > 0)
        .map(|ms| ms.saturating_mul(1_000_000))
}

/// One md row as `(symbol, class)`'s pair taken at `now`: a `Quote` its book
/// at the later of its side times, a zero or `NaN` side no side; a `Trade` or
/// `TradeETH` its print at its `time`.
pub fn row_pair((symbol, class): (&str, InstrumentClass), row: &Value, now: i64) -> Pair {
    let of = (symbol, class, provider());
    match keyed(row) {
        Some((Kind::Quote, _)) => {
            let side = |key: &str| px::from_json(&row[key]).filter(|p| !p.is_zero());
            let at = ms_ns(&row["bidTime"]).max(ms_ns(&row["askTime"]));
            let book = [side("bidPrice"), side("askPrice"), None, None];
            (stream::quote_tick(of, book, (at, now), None), None)
        }
        // An equity's size is in shares; no other class's unit is measured.
        Some((Kind::Trade | Kind::TradeEth, _)) => {
            let at = ms_ns(&row["time"]);
            let size = if class == InstrumentClass::Equity {
                "size"
            } else {
                ""
            };
            (None, stream::print(row, of, ("price", size, ""), (at, now)))
        }
        _ => (None, None),
    }
}

/// [`Raw::format`] of an `instrument` answer: a future's root's arsenal
/// products row and its contracts, two pages, else the REST pages.
pub(crate) const INSTRUMENT_FORMAT: &str = "robinhood-web.instrument.v3";
/// [`Raw::format`] of a `search` answer, as [`INSTRUMENT_FORMAT`]: a future's
/// `search?contracts=<root>`, else the REST pages.
pub(crate) const SEARCH_FORMAT: &str = "robinhood-web.search.v2";
pub(crate) const FUNDAMENTALS_FORMAT: &str = "robinhood-web.fundamentals.v1";
pub(crate) const EARNINGS_FORMAT: &str = "robinhood-web.earnings.v1";
pub(crate) const CHAINS_FORMAT: &str = "robinhood-web.chains.v1";
pub(crate) const NEWS_FORMAT: &str = "robinhood-web.news.v1";
/// [`Raw::format`] of a `statistics` answer: one page, `{optstat, candles}`
/// ([`statistics_raw`]).
pub(crate) const STATISTICS_FORMAT: &str = "robinhood-web.statistics.v1";

/// [`Raw::format`]s [`parse`] reads: every product [`raw_read`] keeps.
const FORMATS: [&str; 7] = [
    INSTRUMENT_FORMAT,
    SEARCH_FORMAT,
    FUNDAMENTALS_FORMAT,
    EARNINGS_FORMAT,
    CHAINS_FORMAT,
    NEWS_FORMAT,
    STATISTICS_FORMAT,
];

/// [`parse`]'s products answered raw: a future's `instrument` and listing,
/// each its root's arsenal contracts, and the REST reads the store keeps. None
/// is a symbol's earnings over a span: its `reach_utc` is [`read`]'s.
async fn raw_read(web: &RobinhoodWeb, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    use DataProduct::{Chains, Earnings, Fundamentals, Instrument, News, Search, Statistics};
    use InstrumentClass::{Crypto, Equity, Future, Index, Option as Opt};
    let format = match (ask.product, ask.class) {
        (Statistics, Equity | Index) => return Some(statistics_raw(web, ask).await),
        (Instrument, Future) => return Some(contracts_raw(web, cx, ask, INSTRUMENT_FORMAT).await),
        (Search, Future) => return Some(contracts_raw(web, cx, ask, SEARCH_FORMAT).await),
        (Chains, Opt) => CHAINS_FORMAT,
        (Fundamentals, Equity) => FUNDAMENTALS_FORMAT,
        (Earnings, Equity) if ask.from.is_none() && ask.asked.is_some() => EARNINGS_FORMAT,
        (Instrument, Equity | Crypto | Opt) => INSTRUMENT_FORMAT,
        (News, Equity) if ask.asked.is_some() => NEWS_FORMAT,
        (Search, Equity | Index | Crypto) => SEARCH_FORMAT,
        _ => return None,
    };
    Some(rest_raw(web, cx, ask, format).await)
}

/// How far back a now `statistics` read asks the daily series: a year.
const STATISTICS_REACH: i64 = 365 * 86_400;

/// `ask`'s option statistics off the md socket, one page `{optstat, candles}`
/// and one request per entry subscribed: the `optstat` row on a now read (no
/// `from`), and the daily candles over the read's span, a now read's from
/// [`STATISTICS_REACH`] back.
async fn statistics_raw(web: &RobinhoodWeb, ask: &Unit) -> Result<Raw, VendorError> {
    let item =
        (ask.asked.as_ref()).ok_or_else(|| VendorError::Ask("a symbol is required".into()))?;
    let now = taji_plugin::clock::now().as_second();
    // `get/statistics` always sends `from`: the `optstat` figures answer a
    // span reaching now. A past read with no `from` (the kernel's own) names
    // its instant in the `to` word alone (`products::past_at`).
    let past = (ask
        .to
        .or_else(|| ask.words.get("to").and_then(|to| to.parse().ok())))
    .filter(|to| *to < now - 60);
    let span = (
        ask.from.unwrap_or(past.unwrap_or(now) - STATISTICS_REACH),
        ask.to.or(past).unwrap_or(i64::MAX),
    );
    let stats = (web.stream()?.option_stats(item, span, past.is_none()).await)
        .map_err(|e| vendor(e, &item.key()))?;
    let mut raw = market::raw_of(STATISTICS_FORMAT);
    raw.request = (stats.asked.iter())
        .map(|entry| json!({"op": "FEED_SUBSCRIPTION", "add": entry.json()}))
        .collect();
    let page = json!({"optstat": stats.optstat, "candles": stats.daily});
    raw.pages.push(Bytes::from(page.to_string()));
    Ok(raw)
}

/// A `statistics` page as rows, each `{symbol, ts_utc}` and either the
/// `optstat` attachment, stamped `at_utc`, or a daily candle's `iv` at its
/// `time`.
fn statistics_parse(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let symbol = (ask.asked.as_ref().map(Subject::key)).ok_or("a symbol is required")?;
    let mut rows = Vec::new();
    for page in market::frames(pages).map_err(|e| e.to_string())? {
        if let Some(attachment) = page["optstat"].get("attachment") {
            rows.push(json!({"symbol": symbol, "ts_utc": at_utc, "optstat": attachment}));
        }
        for candle in page["candles"].as_array().into_iter().flatten() {
            if let Some(ms) = candle["time"].as_i64() {
                let ts_utc = ms.div_euclid(1000);
                rows.push(
                    json!({"symbol": symbol, "ts_utc": ts_utc, "iv": candle["impVolatility"]}),
                );
            }
        }
    }
    Ok(json!({ "rows": rows }))
}

/// The `optstat` attachment's keys the `statistics` words read; the rest
/// (the 52-week HV range, `vwap`, the order-flow fractions and the per-delta
/// arrays) are none of its words.
const OPTSTAT: [(Stat, &str); 8] = [
    (Stat::Iv, "iv"),
    (Stat::Hv, "hv"),
    (Stat::IvPercentile, "ivPercentile"),
    (Stat::IvHigh52w, "52wIVHigh"),
    (Stat::IvLow52w, "52wIVLow"),
    (Stat::CallVolume, "callVolume"),
    (Stat::PutVolume, "putVolume"),
    (Stat::PutCallVolume, "putCallRatio"),
];

/// The body of a `statistics` read: each `optstat` figure stamped and
/// initiated when first seen, as IBKR's `stats` row; each session's daily
/// `iv` stamped at its date's UTC midnight (the candle's own `time`) and
/// initiated once that date has ended. `"NaN"` is no row.
pub(crate) fn statistics_rows(raw: &Value, first_seen: i64) -> Vec<reference::statistics::Row> {
    let ns = |secs: i64| secs.checked_mul(1_000_000_000).filter(|ns| *ns > 0);
    let mut out = Vec::new();
    for row in raw["rows"].as_array().into_iter().flatten() {
        let (Some(symbol), Some(ts_utc)) = (row["symbol"].as_str(), row["ts_utc"].as_i64()) else {
            continue;
        };
        let mut push = |stat, price, ts_event, ts_init| {
            out.push(reference::statistics::Row {
                symbol: symbol.to_string(),
                ts_event,
                ts_init,
                stat: Some(stat),
                price: Some(price),
                ..Default::default()
            });
        };
        if let Some(stats) = row.get("optstat") {
            let (Some(at), Some(init)) = (ns(ts_utc), ns(first_seen)) else {
                continue;
            };
            for (stat, key) in OPTSTAT {
                if let Some(price) = px::from_json(&stats[key]) {
                    push(stat, price, at, init);
                }
            }
        } else if let Some(price) = px::from_json(&row["iv"]) {
            let day = ts_utc - ts_utc.rem_euclid(86_400);
            let date = chrono::DateTime::from_timestamp(day, 0).map(|at| at.date_naive());
            let known = date.map(|date| reference::knowable(None, Some(date), first_seen));
            if let (Some(at), Some(init)) = (ns(day), known.and_then(ns)) {
                push(Stat::Iv, price, at, init);
            }
        }
    }
    out
}

/// A symbol's earnings over a span, as `{rows, reach_utc, vendor}`: agentic's
/// `read` over web's page. Every other ask passes to the next provider.
async fn read(web: &RobinhoodWeb, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    if (ask.product, ask.class) != (DataProduct::Earnings, InstrumentClass::Equity)
        || ask.asked.is_none()
    {
        return Err(VendorError::NoSource(format!(
            "robinhood-web reads no {} {}",
            ask.class.wire(),
            ask.product.wire()
        )));
    }
    let raw = rest_raw(web, cx, ask, EARNINGS_FORMAT).await?;
    let now = taji_plugin::clock::now().as_second();
    let mut body = parse(EARNINGS_FORMAT, &raw.pages, ask, now).map_err(VendorError::Vendor)?;
    let rows = body["rows"].as_array().cloned().unwrap_or_default();
    if let Some(reach) = reads::earnings_reach(&rows, ask.from)? {
        body["reach_utc"] = reach.into();
    }
    Ok(body)
}

/// `url`'s path, no leading `/`, and its query: what a kept page answered.
fn page_path(url: &str) -> String {
    reqwest::Url::parse(url).map_or_else(
        |_| String::new(),
        |url| {
            let path = url.path().trim_start_matches('/');
            url.query()
                .map_or_else(|| path.to_string(), |query| format!("{path}?{query}"))
        },
    )
}

/// One `GET` of `url` as its page, `{path, body}`.
async fn page(client: &WebClient, url: &str) -> Result<Value, BrokerageError> {
    Ok(json!({"path": page_path(url), "body": client.get(url).await?}))
}

/// One `GET` of `url` into `raw`: the page, and the call as a pull logs it.
async fn keep(client: &WebClient, raw: &mut Raw, url: &str) -> Result<Value, BrokerageError> {
    let mut page = page(client, url).await?;
    raw.request.push(json!({"op": "GET", "path": page["path"]}));
    raw.pages.push(Bytes::from(page.to_string()));
    Ok(page["body"].take())
}

/// A page as the data agentic's tool answering it carries, so agentic's
/// decoder reads it; `at` (UTC seconds) stands for a quote time the page
/// states none of.
fn tool_data(page: &Value, at: i64) -> Value {
    let (path, body) = (page["path"].as_str().unwrap_or_default(), &page["body"]);
    let stamped = |mut row: Value, key: &str, or: Option<&Value>| {
        if row[key].is_null() {
            row[key] = or
                .filter(|v| !v.is_null())
                .cloned()
                .or_else(|| {
                    jiff::Timestamp::from_second(at)
                        .ok()
                        .map(|t| t.to_string().into())
                })
                .unwrap_or_default();
        }
        row
    };
    if path.starts_with("options/chains/") {
        json!({"chains": body["results"]})
    } else if path.starts_with("options/instruments/") {
        json!({"instruments": body["results"], "next": body["next"]})
    } else if path.starts_with("marketdata/options/") {
        let quotes: Vec<Value> = (body["results"].as_array().into_iter().flatten())
            .filter(|row| row.is_object())
            .cloned()
            .map(
                |row| json!({"quote": stamped(row, "updated_at", None), "close": {"symbol": null}}),
            )
            .collect();
        json!({"results": quotes})
    } else if path.starts_with("marketdata/indexes/values/") {
        // `{status, data: [{status, data: {value, venue_timestamp, ..}}]}`.
        let quotes: Vec<Value> = (body["data"].as_array().into_iter().flatten())
            .filter(|row| row["data"].is_object())
            .map(|row| {
                let row = row["data"].clone();
                let updated = row.get("updated_at").cloned();
                stamped(row, "venue_timestamp", updated.as_ref())
            })
            .collect();
        json!({"quotes": quotes})
    } else if path.starts_with("marketdata/fundamentals/") {
        // One object, not `results`.
        json!({"results": [body]})
    } else if path.starts_with("instruments/?query=") {
        // Web's search rows name their id `id`; the tool's, `instrument_id`.
        let mut body = body.clone();
        let results = body.get_mut("results").and_then(Value::as_array_mut);
        for row in results.into_iter().flatten() {
            if let Some(row) = row.as_object_mut() {
                let id = row.get("id").cloned().unwrap_or_default();
                row.insert("instrument_id".into(), id);
            }
        }
        body
    } else {
        body.clone()
    }
}

/// `ask`'s REST pages in `format` off the seated client.
async fn rest_raw(
    web: &RobinhoodWeb,
    cx: &Cx,
    ask: &Unit,
    format: &'static str,
) -> Result<Raw, VendorError> {
    use DataProduct::{Earnings, Fundamentals, Instrument, News, Search};
    use InstrumentClass::{Crypto, Equity, Index, Option as Opt};
    let client = web.client()?;
    let client = &*client;
    if format == CHAINS_FORMAT {
        let (_, class) = plugin::read::underlying(ask)?;
        let calls = WebChain {
            client,
            index: class == Index,
        };
        return chain::chains_raw(cx, ask, &calls).await;
    }
    if ask.product == Fundamentals
        && ask.words.contains_key("kind")
        && plugin::read::kind(ask)? != FundamentalKind::Float
    {
        return Err(VendorError::NoSource(
            "robinhood-web serves float fundamentals only".into(),
        ));
    }
    let symbol = ask
        .asked
        .as_ref()
        .and_then(reads::spell)
        .unwrap_or_default();
    let upper = symbol.to_uppercase();
    let api = |path: String| client.url(&path);
    cx.call(async {
        let mut raw = market::raw_of(format);
        let kept = match (ask.product, ask.class) {
            (Fundamentals, _) => {
                async {
                    let id = equity_id(client, &upper).await?;
                    let path = format!("marketdata/fundamentals/{id}/?include_inactive=true");
                    keep(client, &mut raw, &api(path)).await
                }
                .await
            }
            (Earnings, _) => {
                async {
                    let id = equity_id(client, &upper).await?;
                    let path = format!("marketdata/earnings/?instrument=%2Finstruments%2F{id}%2F");
                    keep(client, &mut raw, &api(path)).await
                }
                .await
            }
            (News, _) => {
                async {
                    let id = equity_id(client, &upper).await?;
                    news_pages(client, &mut raw, ask, &id).await
                }
                .await
            }
            (Instrument, Equity) => {
                let url = instruments_url(client, &upper);
                let body = keep(client, &mut raw, &url).await;
                if let Ok(body) = &body {
                    hold_equity(client, body, &upper).ok();
                }
                body
            }
            (Instrument, Opt) => {
                async {
                    let contract = option_contract(client, &symbol, &mut raw).await?;
                    let chain = contract["chain_id"].as_str().unwrap_or_default();
                    let path = format!("options/chains/?ids={chain}");
                    keep(client, &mut raw, &api(path)).await
                }
                .await
            }
            (Search, Equity) => {
                let text = ask.words.get("search").map_or("", String::as_str);
                let mut url = reqwest::Url::parse(&client.url("instruments/"))
                    .map_err(|e| VendorError::Vendor(e.to_string()))?;
                url.query_pairs_mut().append_pair("query", text);
                keep(client, &mut raw, url.as_str()).await
            }
            (Search, Index) => keep(client, &mut raw, &client.url("indexes/")).await,
            (Instrument | Search, Crypto) => {
                let found = ask.product == Instrument;
                pairs_raw(client, &mut raw, found.then_some(symbol.as_str())).await
            }
            _ => Err(BrokerageError::Unsupported(format!(
                "robinhood-web reads no {} {}",
                ask.class.wire(),
                ask.product.wire()
            ))),
        };
        kept.map_err(|e| vendor(e, &symbol))?;
        Ok(raw)
    })
    .await
}

/// `currency_pairs/` kept page by page until one lists `symbol` (every page
/// for none) or the listing ends.
async fn pairs_raw(
    client: &WebClient,
    raw: &mut Raw,
    symbol: Option<&str>,
) -> Result<Value, BrokerageError> {
    let mut url = client.nummus_url("currency_pairs/");
    let mut body = Value::Null;
    for _ in 0..MAX_PAGES {
        body = keep(client, raw, &url).await?;
        let found = symbol.is_some_and(|symbol| pair_of(&body, symbol).is_some());
        match body["next"].as_str() {
            Some(next) if !found && !next.is_empty() => url = next.to_string(),
            _ => break,
        }
    }
    Ok(body)
}

/// The `currency_pairs/` row whose symbol is `symbol` less its hyphen or slash.
fn pair_of<'a>(body: &'a Value, symbol: &str) -> Option<&'a Value> {
    let bare = |word: &str| word.replace(['-', '/'], "").to_uppercase();
    (body["results"].as_array().into_iter().flatten()).find(|pair| {
        pair["symbol"]
            .as_str()
            .is_some_and(|s| bare(s) == bare(symbol))
    })
}

/// `symbol`'s pair id, held for the process once a listing names it.
async fn pair_id(client: &WebClient, symbol: &str) -> Result<String, BrokerageError> {
    let key = format!("crypto:{}", symbol.replace(['-', '/'], "").to_uppercase());
    if let Some(id) = client.held_id(&key) {
        return Ok(id);
    }
    let mut raw = market::raw_of(INSTRUMENT_FORMAT);
    let body = pairs_raw(client, &mut raw, Some(symbol)).await?;
    let id = pair_of(&body, symbol)
        .and_then(|pair| pair["id"].as_str())
        .ok_or_else(|| BrokerageError::NotFound(format!("robinhood-web lists no pair {symbol}")))?;
    client.hold_id(&key, id);
    Ok(id.to_string())
}

/// The `indexes/` row of `word` (`SPX`).
async fn index_row(client: &WebClient, word: &str) -> Result<Value, BrokerageError> {
    let body = client.get(&client.url("indexes/")).await?;
    (body["results"].as_array().into_iter().flatten())
        .find(|row| row["symbol"] == word)
        .cloned()
        .ok_or_else(|| BrokerageError::NotFound(format!("robinhood-web lists no index {word}")))
}

/// `word`'s index id, held for the process once read.
async fn index_id(client: &WebClient, word: &str) -> Result<String, BrokerageError> {
    let key = format!("index:{word}");
    if let Some(id) = client.held_id(&key) {
        return Ok(id);
    }
    let row = index_row(client, word).await?;
    let id = row["id"].as_str().ok_or_else(|| {
        BrokerageError::Provider(format!("robinhood-web: index {word} names no id"))
    })?;
    client.hold_id(&key, id);
    Ok(id.to_string())
}

/// `upper`'s equity instrument id, held for the process once read off
/// `instruments/?symbol=`, which the web app never sends: it holds its ids.
async fn equity_id(client: &WebClient, upper: &str) -> Result<String, BrokerageError> {
    if let Some(id) = client.held_id(&format!("equity:{upper}")) {
        return Ok(id);
    }
    let body = client
        .get(&client.url(&format!("instruments/?symbol={upper}")))
        .await?;
    hold_equity(client, &body, upper)
}

/// `upper`'s row in an `instruments/` answer.
fn equity_row<'a>(body: &'a Value, upper: &str) -> Option<&'a Value> {
    (body["results"].as_array().into_iter().flatten()).find(|row| row["symbol"] == upper)
}

/// The id of `upper`'s row in an `instruments/` answer, held from then on.
fn hold_equity(client: &WebClient, body: &Value, upper: &str) -> Result<String, BrokerageError> {
    let id = equity_row(body, upper)
        .and_then(|row| row["id"].as_str())
        .ok_or_else(|| BrokerageError::NotFound(format!("robinhood-web lists no {upper}")))?;
    client.hold_id(&format!("equity:{upper}"), id);
    Ok(id.to_string())
}

/// `upper`'s `instruments/` read: by id once the id is held, else by symbol.
fn instruments_url(client: &WebClient, upper: &str) -> String {
    match client.held_id(&format!("equity:{upper}")) {
        Some(id) => client.url(&format!(
            "instruments/?active_instruments_only=false&ids={id}"
        )),
        None => client.url(&format!("instruments/?symbol={upper}")),
    }
}

/// The web app's equity snapshot of instrument `id`.
fn equity_quotes_url(client: &WebClient, id: &str) -> String {
    client.url(&format!(
        "marketdata/quotes/?bounds=24_5&ids={id}&include_inactive=true"
    ))
}

/// `feed/instrument/<id>/` page by page, each kept, until `next` ends, the
/// stories inside `ask`'s span reach its `limit`, a page holds one before its
/// start, or [`MAX_PAGES`].
async fn news_pages(
    client: &WebClient,
    raw: &mut Raw,
    ask: &Unit,
    id: &str,
) -> Result<Value, BrokerageError> {
    let mut url = client.dora_url(&format!("feed/instrument/{id}/?size=10"));
    let (mut inside, mut body) = (0, Value::Null);
    for _ in 0..MAX_PAGES {
        body = keep(client, raw, &url).await?;
        let times: Vec<i64> = stories(&body)
            .filter_map(|story| published(&story["data"]["published_at"]))
            .collect();
        inside += (times.iter())
            .filter(|at| {
                ask.from.is_none_or(|from| **at >= from) && ask.to.is_none_or(|to| **at < to)
            })
            .count();
        let before = ask
            .from
            .zip(times.iter().min())
            .is_some_and(|(from, oldest)| *oldest < from);
        let full = ask.limit.is_some_and(|limit| inside >= limit);
        match body["next"].as_str() {
            Some(next) if !next.is_empty() && !before && !full => url = next.to_string(),
            _ => break,
        }
    }
    Ok(body)
}

/// A feed page's stories.
fn stories(body: &Value) -> impl Iterator<Item = &Value> {
    (body["results"].as_array().into_iter().flatten())
        .flat_map(|result| result["contents"].as_array().into_iter().flatten())
}

/// A vendor RFC 3339 instant as UTC seconds, a fraction rounded up: a floored
/// second would be knowable before it was.
fn published(at: &Value) -> Option<i64> {
    let at: jiff::Timestamp = at.as_str()?.parse().ok()?;
    Some(at.as_second() + i64::from(at.subsec_nanosecond() > 0))
}

/// One story as a body row, `None` without an id, a title or a time. Its
/// symbols are the `related_instruments` that state one, never read off a
/// URL.
fn story_row(story: &Value) -> Option<Value> {
    let text = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    };
    let data = story["data"].as_object()?;
    let at = published(&data["published_at"])?;
    let symbols: Vec<&str> = (data["related_instruments"].as_array().into_iter().flatten())
        .filter_map(|instrument| instrument["symbol"].as_str())
        .collect();
    Some(json!({
        "ts_utc": at,
        "id": text(&story["id"])?,
        "headline": text(&data["title"])?,
        "summary": data["preview_text"],
        "url": data["url"],
        "publisher": data["source"],
        "symbols": symbols,
    }))
}

/// Each web `news` body row, knowable when published (the feed states no
/// update instant).
fn news_rows(raw: &Value, _first_seen: i64) -> Vec<reference::news::Row> {
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(|row| {
            let text = |key: &str| row[key].as_str().map(str::to_string);
            let published_utc = row["ts_utc"].as_i64()?;
            Some(reference::news::Row {
                id: text("id")?,
                symbols: (row["symbols"].as_array().into_iter().flatten())
                    .filter_map(|symbol| symbol.as_str().map(str::to_string))
                    .collect(),
                knowable_utc: published_utc,
                published_utc,
                updated_utc: None,
                headline: text("headline")?,
                summary: text("summary"),
                body: None,
                url: text("url"),
                author: None,
                source: text("publisher"),
                image_url: None,
                provider: None,
            })
        })
        .collect()
}

/// The active contract an OCC symbol names, its instrument id, held for the
/// process once read.
async fn option_id(client: &WebClient, symbol: &str) -> Result<String, BrokerageError> {
    let key = format!("option:{symbol}");
    if let Some(id) = client.held_id(&key) {
        return Ok(id);
    }
    let contract = option_contract(client, symbol, &mut market::raw_of(INSTRUMENT_FORMAT)).await?;
    let id = (contract["id"].as_str()).ok_or_else(|| {
        BrokerageError::NotFound(format!("robinhood-web names no id of {symbol}"))
    })?;
    client.hold_id(&key, id);
    Ok(id.to_string())
}

/// The active contract row an OCC symbol names, off `options/instruments/`
/// paged by `next`, each page kept in `raw`.
async fn option_contract(
    client: &WebClient,
    symbol: &str,
    raw: &mut Raw,
) -> Result<Value, BrokerageError> {
    let occ = market::Occ::parse(symbol)
        .ok_or_else(|| BrokerageError::NotFound(format!("{symbol} is no OCC symbol")))?;
    let mut url = client.url(&format!(
        "options/instruments/?chain_symbol={}&expiration_dates={}&strike_price={:.4}&type={}&state=active",
        occ.root, occ.expiry, occ.strike, occ.kind
    ));
    for _ in 0..MAX_PAGES {
        let body = keep(client, raw, &url).await?;
        let found = (body["results"].as_array().into_iter().flatten()).find(|row| {
            row["type"] == occ.kind
                && row["expiration_date"] == occ.expiry.as_str()
                && (row["strike_price"].as_str()).and_then(|s| s.parse::<f64>().ok())
                    == Some(occ.strike)
        });
        if let Some(found) = found {
            return Ok(found.clone());
        }
        match body["next"].as_str() {
            Some(next) if !next.is_empty() => url = next.to_string(),
            _ => break,
        }
    }
    Err(BrokerageError::NotFound(format!(
        "robinhood-web lists no contract {symbol}"
    )))
}

/// A stock's, an index's (`$SPX`), an option contract's or a pair's point
/// quote as its pair, off the venue's row, read as agentic's.
async fn quote(web: &RobinhoodWeb, cx: &Cx, item: &Subject, now: i64) -> Result<Pair, VendorError> {
    let (Some(symbol), Some(class)) = (reads::spell(item), item.class()) else {
        return Err(VendorError::NoSource(format!(
            "robinhood-web quotes no {item} here"
        )));
    };
    let client = web.client()?;
    let client = &*client;
    let at = now.div_euclid(1_000_000_000);
    let shape = |e: reads::frame::McpError| BrokerageError::Provider(e.to_string());
    let rows = cx
        .call(async {
            let rows = async {
                match class {
                    InstrumentClass::Equity => {
                        let id = equity_id(client, &symbol.to_uppercase()).await?;
                        let body = client.get(&equity_quotes_url(client, &id)).await?;
                        let row = &body["results"][0];
                        market::equity_quote_row(row)
                            .map(|row| vec![row])
                            .map_err(shape)
                    }
                    InstrumentClass::Index => {
                        let id = index_id(client, &market::index_word(&symbol)).await?;
                        let url = client.url(&format!("marketdata/indexes/values/v1/?ids={id}"));
                        let data = tool_data(&page(client, &url).await?, at);
                        market::decode_index_quotes(&data).map_err(shape)
                    }
                    InstrumentClass::Option => {
                        let id = option_id(client, &symbol).await?;
                        let url = client.url(&format!(
                            "marketdata/options/?ids={id}&include_all_sessions=true"
                        ));
                        let data = tool_data(&page(client, &url).await?, at);
                        market::decode_option_quotes(&data).map_err(shape)
                    }
                    InstrumentClass::Crypto => {
                        let id = pair_id(client, &symbol).await?;
                        let url = client.url(&format!(
                            "marketdata/forex/quotes/?ids={id}&routing_group=fee"
                        ));
                        let data = tool_data(&page(client, &url).await?, at);
                        market::decode_crypto_quotes(&data, &symbol).map_err(shape)
                    }
                    _ => Err(BrokerageError::Unsupported(format!(
                        "robinhood-web quotes no {item} here"
                    ))),
                }
            };
            rows.await.map_err(|e| vendor(e, &symbol))
        })
        .await?;
    let row = rows
        .into_iter()
        .next()
        .ok_or_else(|| VendorError::NoSource(format!("robinhood-web quotes no {symbol}")))?;
    Ok(reads::point_row(
        (&item.key(), class, provider()),
        &row,
        now,
    ))
}

/// Web's chain calls: REST `GET`s, each page kept.
struct WebChain<'a> {
    client: &'a WebClient,
    index: bool,
}

impl WebChain<'_> {
    /// `pages` held as [`chain::ChainCalls::held`] reads them, at now.
    fn reads(raw: &Raw, underlying: &str) -> bool {
        market::frames(&raw.pages).is_ok_and(|frames| {
            let now = taji_plugin::clock::now().as_second();
            <Self as chain::ChainCalls>::held(&frames, underlying, now).is_ok()
        })
    }

    /// One contract walk: `chain`'s contracts on `expiry`, calls and puts, every page.
    async fn walk(&self, chain: &str, expiry: &str) -> Result<(Vec<Value>, Raw), BrokerageError> {
        let mut raw = market::raw_of(CHAINS_FORMAT);
        let mut rows = Vec::new();
        let mut url = self.client.url(&format!(
            "options/instruments/?chain_id={chain}&expiration_dates={expiry}&page_size=2000&state=active"
        ));
        for _ in 0..MAX_PAGES {
            let mut page = json!({"path": page_path(&url)});
            page["body"] = keep(self.client, &mut raw, &url).await?;
            let (found, next) = market::decode_option_instruments(&tool_data(&page, 0))
                .map_err(|e| BrokerageError::Provider(e.to_string()))?;
            rows.extend(found);
            match next {
                Some(next) => url = next,
                None => break,
            }
        }
        Ok((rows, raw))
    }
}

impl chain::ChainCalls for WebChain<'_> {
    async fn spot(&self, underlying: &str, index: bool) -> Result<Option<Raw>, VendorError> {
        let mut raw = market::raw_of(CHAINS_FORMAT);
        let url = if index {
            match index_id(self.client, &market::index_word(underlying)).await {
                Ok(id) => self
                    .client
                    .url(&format!("marketdata/indexes/values/v1/?ids={id}")),
                Err(_) => return Ok(None),
            }
        } else {
            match equity_id(self.client, &underlying.to_uppercase()).await {
                Ok(id) => equity_quotes_url(self.client, &id),
                Err(_) => return Ok(None),
            }
        };
        let kept = keep(self.client, &mut raw, &url).await;
        Ok((kept.is_ok() && Self::reads(&raw, underlying)).then_some(raw))
    }

    async fn listing(&self, underlying: &str) -> Result<(Vec<Value>, Raw), VendorError> {
        let client = self.client;
        let word = market::index_word(underlying);
        let mut raw = market::raw_of(CHAINS_FORMAT);
        let listed = async {
            let ids: Vec<String> = if self.index {
                let body = keep(client, &mut raw, &client.url("indexes/")).await?;
                (body["results"].as_array().into_iter().flatten())
                    .find(|row| row["symbol"] == word.as_str())
                    .and_then(|row| row["tradable_chain_ids"].as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            } else {
                let upper = word.to_uppercase();
                let body = keep(client, &mut raw, &instruments_url(client, &upper)).await?;
                hold_equity(client, &body, &upper)?;
                (equity_row(&body, &upper))
                    .and_then(|row| row["tradable_chain_id"].as_str())
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .into_iter()
                    .collect()
            };
            if ids.is_empty() {
                return Err(BrokerageError::NotFound(format!(
                    "robinhood-web lists no chain on {word}"
                )));
            }
            let url = client.url(&format!("options/chains/?ids={}", ids.join(",")));
            let mut page = json!({"path": page_path(&url)});
            page["body"] = keep(client, &mut raw, &url).await?;
            market::decode_option_chains(&tool_data(&page, 0))
                .map_err(|e| BrokerageError::Provider(e.to_string()))
        };
        let rows = listed.await.map_err(|e| vendor(e, &word))?;
        Ok((rows, raw))
    }

    async fn instruments(
        &self,
        underlying: &str,
        listed: &[Value],
        expiry: &str,
    ) -> Result<(Vec<Value>, Raw), VendorError> {
        let mut chains: Vec<String> = listed
            .iter()
            .filter(|row| row["expiration_date"] == expiry)
            .filter_map(|row| row["chain_id"].as_str().map(str::to_string))
            .collect();
        chains.dedup();
        let walks = chains.iter().map(|chain| self.walk(chain, expiry));
        let walked = futures_util::future::try_join_all(walks)
            .await
            .map_err(|e| vendor(e, underlying))?;
        let mut raw = market::raw_of(CHAINS_FORMAT);
        let mut rows = Vec::new();
        for (found, part) in walked {
            rows.extend(found);
            chain::joined(&mut raw, part);
        }
        Ok((rows, raw))
    }

    /// A chunk the venue refuses, or answers in a shape the decoder does not
    /// read, is left out: those contracts answer unquoted.
    async fn quotes(&self, contracts: &[Value]) -> Result<Raw, VendorError> {
        let ids: Vec<&str> = contracts
            .iter()
            .filter_map(|row| row["instrument_id"].as_str())
            .collect();
        let calls = ids.chunks(QUOTES_PER_CALL).map(|chunk| async move {
            let mut raw = market::raw_of(CHAINS_FORMAT);
            let url = self.client.url(&format!(
                "marketdata/options/?ids={}&include_all_sessions=true",
                chunk.join(",")
            ));
            match keep(self.client, &mut raw, &url).await {
                Ok(_) if Self::reads(&raw, "") => Ok(Some(raw)),
                Ok(_) | Err(BrokerageError::Refused { .. }) => {
                    log::warn!("robinhood-web: an option quote chunk answered unread");
                    Ok(None)
                }
                Err(e) => Err(e),
            }
        });
        let mut raw = market::raw_of(CHAINS_FORMAT);
        for part in futures_util::future::try_join_all(calls)
            .await
            .map_err(|e| vendor(e, "an option chain"))?
            .into_iter()
            .flatten()
        {
            chain::joined(&mut raw, part);
        }
        Ok(raw)
    }

    fn held(
        frames: &[Value],
        underlying: &str,
        answered: i64,
    ) -> Result<market::ChainFrames, String> {
        let words = |e: reads::frame::McpError| e.to_string();
        let mut out = market::ChainFrames::default();
        for page in frames {
            let path = page["path"].as_str().unwrap_or_default();
            let data = tool_data(page, answered);
            if path.starts_with("options/chains/") {
                out.listed
                    .extend(market::decode_option_chains(&data).map_err(words)?);
            } else if path.starts_with("options/instruments/") {
                out.contracts
                    .extend(market::decode_option_instruments(&data).map_err(words)?.0);
            } else if path.starts_with("marketdata/options/") {
                out.quotes
                    .extend(market::decode_option_quotes(&data).map_err(words)?);
            } else if path.starts_with("marketdata/indexes/values/") {
                out.spot = market::decode_index_quotes(&data)
                    .map_err(words)?
                    .into_iter()
                    .next();
            } else if path.starts_with("marketdata/quotes/") {
                let word = underlying.to_uppercase();
                let row = (data["results"].as_array().into_iter().flatten())
                    .find(|row| row["symbol"] == word.as_str())
                    .ok_or_else(|| format!("robinhood-web quoted no {word}"))?;
                out.spot = Some(market::equity_quote_row(row).map_err(words)?);
            } else if !(path.starts_with("indexes/") || path.starts_with("instruments/")) {
                return Err(format!("robinhood-web: {path} is no chain read"));
            }
        }
        Ok(out)
    }
}

/// The root `ask` reads: a listing's `contracts`, else the item's; a later
/// rank (`MNQ2!`) is refused, since only the front trades.
fn root(ask: &Unit) -> Result<String, VendorError> {
    if ask.product == DataProduct::Search {
        return ask
            .words
            .get("contracts")
            .map(|root| root.trim().to_ascii_uppercase())
            .ok_or_else(|| VendorError::NoSource("robinhood-web finds no future by text".into()));
    }
    match &ask.asked {
        Some(Subject::Instrument(Instrument::Future { root, .. })) => Ok(root.clone()),
        Some(item @ Subject::Continuous { spelling }) => {
            plugin::read::front_only(item).map_err(VendorError::Ask)?;
            future_root(spelling)
                .map(str::to_string)
                .ok_or_else(|| VendorError::Ask(format!("{item} names no root")))
        }
        _ => Err(VendorError::NoSource(
            "robinhood-web states a dated or a front continuous future".into(),
        )),
    }
}

async fn contracts_raw(
    web: &RobinhoodWeb,
    cx: &Cx,
    ask: &Unit,
    format: &'static str,
) -> Result<Raw, VendorError> {
    let root = root(ask)?;
    let client = web.client()?;
    let (product, row, contracts) = cx
        .call(async {
            let (product, row) = client
                .futures_products(&root)
                .await
                .map_err(|e| vendor(e, &root))?;
            let contracts = client
                .futures_contracts(&product)
                .await
                .map_err(|e| vendor(e, &root))?;
            Ok((product, row, contracts))
        })
        .await?;
    Ok(Raw {
        format,
        request: vec![
            json!({"op": "GET", "path": FUTURES_PRODUCTS}),
            json!({"op": FUTURES_CONTRACTS, "productIds": product.id}),
        ],
        pages: vec![
            Bytes::from(row.to_string()),
            Bytes::from(contracts.to_string()),
        ],
    })
}

/// A listed contract: its item, its last trade day and the vendor's row.
struct Listed<'a> {
    contract: Instrument,
    expiry: String,
    row: &'a Value,
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`. A
/// future's are its root's arsenal products row, then the root's contracts listed and
/// not expired by `at_utc`'s New York date, by expiry: an `instrument` is one
/// row, shaped as Databento's mapping (`taji_databento::source::resolved_rows`),
/// a dated contract itself, a front continuous the contract its root's
/// product row names `activeFuturesContractId`, the one its root's series is
/// in; a listing leads with the root's `@` row then each contract, as
/// Schwab's. The rest are [`rest_parse`]'s.
///
/// # Errors
/// A format this does not read, a body that is not the vendor's, or a front
/// continuous whose product names no listed active contract: the earliest
/// unexpired may be one its series has rolled off.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    if !FORMATS.contains(&format) {
        return Err(format!("no parser for {format}"));
    }
    if format == STATISTICS_FORMAT {
        return statistics_parse(pages, ask, at_utc);
    }
    if ask.class != InstrumentClass::Future {
        return rest_parse(format, pages, ask, at_utc);
    }
    let [product, body] = pages else {
        return Err("no products row and contracts pages".into());
    };
    let page = |page: &Bytes| serde_json::from_slice::<Value>(page).map_err(|e| e.to_string());
    let (product, body) = (page(product)?, page(body)?);
    let today = plugin::read::today(at_utc);
    let mut listed: Vec<Listed> = body["results"]
        .as_array()
        .ok_or("no results")?
        .iter()
        .filter_map(|row| {
            let display = row["displaySymbol"].as_str()?.trim_start_matches('/');
            let Ok(Subject::Instrument(contract)) =
                Subject::of_row(InstrumentClass::Future, display)
            else {
                return None;
            };
            let expiry = row["expiration"].as_str()?.to_string();
            Some(Listed {
                contract,
                expiry,
                row,
            })
        })
        .filter(|listed| listed.expiry >= today)
        .collect();
    listed.sort_by(|a, b| (&a.expiry, a.contract.id()).cmp(&(&b.expiry, b.contract.id())));
    if format == SEARCH_FORMAT {
        let root = ask.words.get("contracts").map_or("", |r| r.trim());
        return Ok(json!({ "rows": listing(&root.to_ascii_uppercase(), &listed, at_utc) }));
    }
    let item = ask.asked.as_ref().ok_or("no item")?;
    let stated = match item {
        Subject::Instrument(asked) => listed.iter().find(|l| &l.contract == asked),
        Subject::Continuous { spelling } => {
            let root = future_root(spelling).ok_or("no root")?;
            let active = (product["activeFuturesContractId"].as_str()).filter(|id| !id.is_empty());
            let found = active.and_then(|id| listed.iter().find(|l| l.row["id"] == id));
            let none = || format!("robinhood-web names no active contract of /{root}");
            Some(found.ok_or_else(none)?)
        }
        _ => None,
    };
    let rows: Vec<Value> = stated
        .map(|listed| {
            json!({
                "trades_as": Subject::Instrument(listed.contract.clone()).to_string(),
                "until": listed.expiry,
                "ts_utc": at_utc,
                "symbol": item.key(),
                "resolves_to": listed.row["symbol"],
            })
        })
        .into_iter()
        .collect();
    Ok(json!({ "rows": rows }))
}

/// REST pages as agentic's `parse` answers its frames, `{rows, vendor}`, each
/// page first [`tool_data`]: an index's or a pair's search is the listing's
/// rows whose symbol or name holds the text, case-blind.
fn rest_parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    use InstrumentClass::{Crypto, Index};
    if format == CHAINS_FORMAT {
        let provider = provider();
        return chain::chain_answer::<WebChain<'static>>(pages, ask, at_utc, provider);
    }
    if (format, ask.class) == (INSTRUMENT_FORMAT, InstrumentClass::Option) {
        return option_instrument(pages, ask, at_utc);
    }
    let words = |e: reads::frame::McpError| e.to_string();
    let mut frames: Vec<Value> = (market::frames(pages).map_err(words)?.iter())
        .map(|page| tool_data(page, at_utc))
        .collect();
    let first = |frames: &[Value]| frames.first().cloned().ok_or("no answer".to_string());
    let symbol = ask
        .asked
        .as_ref()
        .and_then(reads::spell)
        .unwrap_or_default();
    let mut rows = match format {
        FUNDAMENTALS_FORMAT => {
            // Web's row names no symbol; the ask's is.
            let results = (frames.first_mut()).and_then(|frame| frame["results"].as_array_mut());
            for row in results.into_iter().flatten() {
                if let Some(row) = row.as_object_mut() {
                    row.insert("symbol".into(), symbol.to_uppercase().into());
                }
            }
            market::decode_fundamentals(&first(&frames)?, at_utc).map_err(words)?
        }
        NEWS_FORMAT => {
            let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
            let rows = (frames.iter())
                .flat_map(stories)
                .filter_map(story_row)
                .filter(|row| (from..to).contains(&row["ts_utc"].as_i64().unwrap_or(i64::MIN)))
                .collect();
            frames.clear();
            rows
        }
        EARNINGS_FORMAT => earnings::decode_earnings(&first(&frames)?)
            .map(|answer| reads::earnings_json(&answer))
            .map_err(words)?,
        SEARCH_FORMAT => {
            if let Some(list) = match ask.class {
                Index => Some("market_indexes"),
                Crypto => Some("currency_pairs"),
                _ => None,
            } {
                let text = ask
                    .words
                    .get("search")
                    .map_or_else(String::new, |t| t.to_lowercase());
                let holds = |row: &Value, key: &str| {
                    row[key]
                        .as_str()
                        .is_some_and(|v| v.to_lowercase().contains(&text))
                };
                for frame in &mut frames {
                    let found: Vec<Value> = (frame["results"].as_array().into_iter().flatten())
                        .filter(|row| holds(row, "symbol") || holds(row, "name"))
                        .cloned()
                        .collect();
                    *frame = json!({ list: found });
                }
            }
            let mut rows = Vec::new();
            for frame in &frames {
                rows.extend(market::decode_search(frame, at_utc).map_err(words)?);
            }
            rows
        }
        INSTRUMENT_FORMAT => {
            let rows = if ask.class == Crypto {
                let mut found = Vec::new();
                for frame in &frames {
                    if let (Some(row), _) =
                        market::decode_currency_pairs(frame, &symbol, at_utc).map_err(words)?
                    {
                        found.push(row);
                        break;
                    }
                }
                found
            } else {
                market::decode_equity_tradability(&first(&frames)?, at_utc).map_err(words)?
            };
            frames.clear();
            rows
        }
        _ => return Err(format!("no parser for {format}")),
    };
    if let Some(limit) = ask.limit {
        rows.truncate(limit);
    }
    let mut body = json!({ "rows": rows });
    if !frames.is_empty() {
        body["vendor"] = frames.into();
    }
    Ok(body)
}

/// An option's `instrument` body: its contract's row, with the facts its
/// chain row states ([`chain::contract_row`]) off its contract's and its
/// chain's pages.
fn option_instrument(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let symbol = (ask.asked.as_ref())
        .and_then(reads::spell)
        .ok_or("no item")?;
    let frames = market::frames(pages).map_err(|e| e.to_string())?;
    let held = <WebChain<'static> as chain::ChainCalls>::held(&frames, "", at_utc)?;
    let rows: Vec<Value> = (market::join_listing(held.contracts, &held.listed).iter())
        .filter_map(|c| chain::contract_row(c["chain_symbol"].as_str()?, c))
        .filter(|row| row.contract == symbol)
        .map(|row| {
            json!({"ts_utc": at_utc, "symbol": row.contract, "class": "option",
                "facts": row.facts, "tradable": row.tradable})
        })
        .collect();
    Ok(json!({ "rows": rows }))
}

/// [`parse`]'s `instrument` body as rows, one per stated item: agentic's
/// mapper over each row's vendor `raw`, an option's off its row, else a
/// future's, whose `trades_as` and `until` [`reference`] fills off its native
/// row.
fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
    if raw["rows"][0].get("raw").is_some() {
        let results: Vec<Value> = (raw["rows"].as_array().into_iter().flatten())
            .map(|row| row["raw"].clone())
            .collect();
        let results = json!({ "results": results });
        return reads::reference_rows::instrument_rows(&results, first_seen);
    }
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(|row| {
            let symbol = row["symbol"].as_str()?.to_string();
            if row["class"] == InstrumentClass::Option.wire() {
                return Some(reference::instrument::Row {
                    symbol,
                    knowable_utc: first_seen,
                    class: Some(InstrumentClass::Option.wire().into()),
                    multiplier: px::from_json(&row["facts"]["multiplier"]),
                    tradable: row["tradable"].as_bool(),
                    ..Default::default()
                });
            }
            Some(reference::instrument::Row {
                symbol,
                knowable_utc: first_seen,
                class: Some(InstrumentClass::Future.wire().into()),
                kind: Some("future".into()),
                exchange: (row["resolves_to"].as_str())
                    .and_then(|symbol| symbol.rsplit_once(':'))
                    .map(|(_, exchange)| exchange.to_string()),
                ..Default::default()
            })
        })
        .collect()
}

/// [`parse`]'s search body as rows: agentic's mapper over each `vendor`
/// frame, else a future's listing, the root's continuous then each contract.
fn search_rows(raw: &Value, first_seen: i64) -> Vec<reference::search::Row> {
    if let Some(frames) = raw["vendor"].as_array() {
        return (frames.iter())
            .flat_map(|frame| {
                let provider = provider();
                reads::reference_rows::search_rows(frame, first_seen, provider)
            })
            .collect();
    }
    let text = |row: &Value, key: &str| row[key].as_str().map(str::to_string);
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(|row| {
            Some(reference::search::Row {
                symbol: text(row, "symbol")?,
                knowable_utc: first_seen,
                provider: Some(provider().wire().into()),
                name: text(row, "name"),
                kind: Some("future".into()),
                exchange: text(row, "exchange"),
                expiry_date: text(row, "expiry").and_then(|day| day.parse().ok()),
                ..Default::default()
            })
        })
        .collect()
}

/// A root's listing: its front continuous (`@MNQ`), undated and never
/// orderable, then each contract with the vendor's name and multiplier.
fn listing(root: &str, listed: &[Listed], at_utc: i64) -> Vec<Value> {
    let exchange = |row: &Value| {
        row["symbol"]
            .as_str()
            .and_then(|symbol| symbol.rsplit_once(':'))
            .map(|(_, exchange)| exchange.to_string())
    };
    let continuous = json!({
        "ts_utc": at_utc, "symbol": format!("@{root}"),
        "exchange": listed.first().and_then(|l| exchange(l.row)),
        "name": null, "tradable": false, "expiry": null, "facts": {},
    });
    let contracts = listed.iter().map(|l| {
        let facts = Facts {
            multiplier: l.row["multiplier"].as_str().and_then(|m| m.parse().ok()),
            ..Facts::default()
        };
        json!({
            "ts_utc": at_utc, "symbol": l.contract.id(), "exchange": exchange(l.row),
            "name": l.row["description"], "tradable": null, "expiry": l.expiry, "facts": facts,
        })
    });
    std::iter::once(continuous).chain(contracts).collect()
}

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A client over a synthetic pair, granted loopback alone, at the REST base
/// `rest` and the md socket `md`.
#[cfg(test)]
pub(crate) fn test_client(rest: &str, md: &str) -> WebClient {
    use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};
    let pair = [(DEVICE_TOKEN, "device-1"), (REFRESH_TOKEN, "refresh-1")];
    let identity = [DEVICE_TOKEN, REFRESH_TOKEN];
    let (_, login) = taji_brokerage::egress::harness::fixed(FACTS.id, &identity, &pair);
    WebClient::new(login).expect("a client").at(rest, md)
}

/// A hub over `store` on `runtime` whose web, also handed back, is seated on
/// `client` through the hub's own seat, beside the built-in sources.
#[cfg(test)]
pub(crate) fn web_hub(
    client: WebClient,
    runtime: tokio::runtime::Handle,
    store: taji_trading::hub::store::Store,
) -> (Arc<taji_trading::hub::Hub>, Arc<RobinhoodWeb>) {
    let web = Arc::new(RobinhoodWeb::on(client));
    let mut sources = taji_trading::hub::Vendors::builtin().seat().0;
    sources.push(web.clone());
    let hub = taji_trading::hub::Hub::sourced(Vec::new(), sources, runtime, store);
    taji_trading::hub::fake::reseat(&hub, provider());
    (hub, web)
}

#[cfg(test)]
mod tests;
