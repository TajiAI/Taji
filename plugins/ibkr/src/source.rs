//! IBKR's reads through the user's Gateway (`crate::IbkrData`): equity,
//! option, future, crypto and index bars through the hub's cache-first
//! history; the point
//! quote, quote and print history, search, the instrument, the option chain,
//! a future's open interest, an equity's generic ticks (statistics, the next
//! dividend, halt status) and stat series, news and the scanner here, in the
//! keys `plugins/alpaca/src/source.rs` renders, a quote's exchange letters as
//! names; and the live quotes, prints, book, option and future option chain,
//! halt status and auction imbalance (`open_ticks`). Each class as the Gateway's
//! market data answered the probe (`crate::probe`, AAPL, BTC, SPX and ES's
//! front, seated as grants; an option's is unknown and routable); live 1m bars are
//! `crate::IbkrLive`, one of the hub's stream clients.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::contract::{Magnifier, as_quoted, expiry_text, multiplier_text};
use crate::data::{ChainAsk, Names};
use crate::ibapi::contracts::tick_types::TickType;
use crate::ibapi::contracts::{
    Contract, ContractDescription, ContractDetails, MarketRule, SecurityType,
};
use crate::ibapi::market_data::historical::{BarSize, TickBidAsk, TickLast, WhatToShow};
use crate::ibapi::market_data::realtime::{MarketDepths, TickTypes};
use crate::ibapi::news::{ArticleType, NewsArticleBody, NewsHeadline};
use crate::ibapi::scanner::ScannerData;
use crate::ibapi::subscriptions::SubscriptionItem;
use crate::probe::REFUSED;
use crate::raw;
use crate::{Dial, Frames, Gateway, IbkrBars, IbkrData, IbkrLive};
use crate::{Generic, Greeks, IbkrError, Snapshot, Tws, data};
use bytes::Bytes;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::chain::{ChainRow, Expiry, bare_underlying, roots_of};
use taji_plugin::vendor::brokerage::data_request::{Access, CostClass, Interval, ProviderCap};
use taji_plugin::vendor::brokerage::details::Kind;
use taji_plugin::vendor::brokerage::facts;
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::reference;
use taji_plugin::vendor::brokerage::traits::{LiveStream, Raw};
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, HistoricalData, InstrumentClass, OptionRight, QuoteTick, Subject,
    TradeTick,
};
use taji_plugin::vendor::chain::{ChainWindow, chain_body, listing_body};
use taji_plugin::vendor::read::{self, stated_item};
use taji_plugin::vendor::ticks::{self, now_ns};
use taji_plugin::vendor::{
    ClassGrant, Day, Env, Facts, Hotlist, KeyVerdict, Pair, Plan, Pulled, Rows, Seat, Seated,
    Source, Span, TickAsk, TickEvent, TickTx, Unit, VendorError, Words,
};

use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, bar_start, px};

pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::History),
    (InstrumentClass::Equity, DataProduct::Trades, Span::History),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
    (InstrumentClass::Equity, DataProduct::Depth, Span::Live),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::News, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        Span::History,
    ),
    (InstrumentClass::Index, DataProduct::Screener, Span::History),
    (InstrumentClass::Equity, DataProduct::Status, Span::Now),
    (InstrumentClass::Equity, DataProduct::Status, Span::Live),
    (InstrumentClass::Equity, DataProduct::Imbalance, Span::Live),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::Live),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Quotes, Span::History),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Option, DataProduct::Trades, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::Live),
    (InstrumentClass::Option, DataProduct::Search, Span::History),
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Future, DataProduct::Quotes, Span::History),
    (InstrumentClass::Future, DataProduct::Trades, Span::History),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Future, DataProduct::Trades, Span::Live),
    (InstrumentClass::Future, DataProduct::Depth, Span::Live),
    (
        InstrumentClass::FutureOption,
        DataProduct::Chains,
        Span::History,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Bars,
        Span::History,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        Span::Now,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        Span::History,
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Quotes,
        Span::Live,
    ),
    (InstrumentClass::FutureOption, DataProduct::Bars, Span::Live),
    (
        InstrumentClass::FutureOption,
        DataProduct::Chains,
        Span::Live,
    ),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::History),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::History),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::History),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Depth, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Search, Span::History),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Forex, DataProduct::Bars, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::Live),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Index, DataProduct::Search, Span::History),
    (
        InstrumentClass::Index,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
    (InstrumentClass::Option, DataProduct::Details, Span::History),
    (InstrumentClass::Future, DataProduct::Details, Span::History),
    (
        InstrumentClass::FutureOption,
        DataProduct::Details,
        Span::History,
    ),
    (InstrumentClass::Crypto, DataProduct::Details, Span::History),
    (InstrumentClass::Index, DataProduct::Details, Span::History),
];

/// IB states a bar's WAP for TRADES alone (`IBApi.Bar`): none is declared of a pair's AGGTRADES,
/// a currency pair's MIDPOINT or an index's (volume 0, README).
const BAR: &[&str] = &["vwap"];
const BOOK: &[&str] = &["bid", "ask", "bid_size", "ask_size", "delayed", "last"];
const PRINT: &[&str] = &["size", "conditions", "last_eligible"];
const DEPTH: &[&str] = &["side", "price", "size"];

/// The optional columns its decoders fill, per class and product; the tests hold each to its
/// decoder ([`taji_plugin::vendor::assert_fills`]).
pub(crate) const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (InstrumentClass::Equity, DataProduct::Bars, BAR),
    (InstrumentClass::Option, DataProduct::Bars, BAR),
    (InstrumentClass::Future, DataProduct::Bars, BAR),
    (InstrumentClass::FutureOption, DataProduct::Bars, BAR),
    // IB's halt code (tick 49) is read of a stock alone.
    (
        InstrumentClass::Equity,
        DataProduct::Quotes,
        &[
            "bid", "ask", "bid_size", "ask_size", "delayed", "halted", "last",
        ],
    ),
    (InstrumentClass::Option, DataProduct::Quotes, BOOK),
    (InstrumentClass::Future, DataProduct::Quotes, BOOK),
    (InstrumentClass::FutureOption, DataProduct::Quotes, BOOK),
    (InstrumentClass::Crypto, DataProduct::Quotes, BOOK),
    // An index quotes its last alone.
    (
        InstrumentClass::Index,
        DataProduct::Quotes,
        &["delayed", "last"],
    ),
    (InstrumentClass::Equity, DataProduct::Trades, PRINT),
    // Real-time tick-by-tick takes no option: history alone, whose prints state no last-eligibility.
    (
        InstrumentClass::Option,
        DataProduct::Trades,
        &["size", "conditions"],
    ),
    (InstrumentClass::Future, DataProduct::Trades, PRINT),
    (InstrumentClass::Crypto, DataProduct::Trades, PRINT),
    // IB's model computation (tick 13) carries no rho and no open interest; a future option's
    // computation is unmeasured.
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "multiplier",
            "bid",
            "ask",
            "last",
            "volume",
            "iv",
            "delta",
            "gamma",
            "theta",
            "vega",
        ],
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Chains,
        &["multiplier", "bid", "ask", "last", "volume"],
    ),
    (InstrumentClass::Equity, DataProduct::Depth, DEPTH),
    (InstrumentClass::Future, DataProduct::Depth, DEPTH),
    (InstrumentClass::Crypto, DataProduct::Depth, DEPTH),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &[
            "high_52w",
            "low_52w",
            "hv",
            "iv",
            "fee_rate",
            "call_oi",
            "put_oi",
            "call_volume",
            "put_volume",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        &["open_interest"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Status,
        &["action", "is_trading"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Imbalance,
        &["indicative_price", "paired_qty", "imbalance_qty"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        &["ex_date", "amount"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::News,
        &["body", "source"],
    ),
    (InstrumentClass::Equity, DataProduct::Screener, &["list"]),
    (InstrumentClass::Index, DataProduct::Screener, &["list"]),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "quantity_step",
            "min_quantity",
            "shortable",
            "easy_to_borrow",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "currency",
            "tick_size",
            "multiplier",
            "expiry_date",
            "underlying",
            "strike",
            "right",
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
            "expiry_date",
        ],
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "multiplier",
            "expiry_date",
            "underlying",
            "strike",
            "right",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tick_size",
            "quantity_step",
            "min_quantity",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Instrument,
        &["class", "kind", "exchange", "currency", "tick_size"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "currency",
            "sector",
            "industry",
            "session_hours",
            "session_liquid_hours",
            "session_time_zone",
            "shortable",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "currency",
            "expiry_date",
            "underlying",
            "strike",
            "right",
            "session_hours",
            "session_liquid_hours",
            "session_time_zone",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "currency",
            "exchange",
            "expiry_date",
            "session_hours",
            "session_liquid_hours",
            "session_time_zone",
        ],
    ),
    (
        InstrumentClass::FutureOption,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "currency",
            "exchange",
            "expiry_date",
            "underlying",
            "strike",
            "right",
            "session_hours",
            "session_liquid_hours",
            "session_time_zone",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "currency",
            "exchange",
            "session_hours",
            "session_liquid_hours",
            "session_time_zone",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "currency",
            "exchange",
            "session_hours",
            "session_liquid_hours",
            "session_time_zone",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Search,
        &["provider", "name", "class", "exchange"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "exchange"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Search,
        &[
            "provider",
            "name",
            "class",
            "kind",
            "exchange",
            "expiry_date",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Search,
        &["provider", "class", "kind", "exchange"],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Search,
        &["provider", "class", "kind"],
    ),
];

/// The reads its `details_rows` maps.
pub(crate) const DETAILS_FROM: &[DataProduct] = &[DataProduct::Instrument];

/// The words this source honours that not every provider does: the live
/// chain's filter, the statistics series and the scan with its filter.
pub(crate) const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Statistics, Span::History, "kind"),
    (DataProduct::Statistics, Span::History, "period"),
    (DataProduct::Screener, Span::History, "scan"),
    (DataProduct::Screener, Span::History, "filter"),
    (DataProduct::Screener, Span::History, "list"),
    (DataProduct::Screener, Span::History, "market"),
    (DataProduct::Chains, Span::Live, "expiry"),
    (DataProduct::Chains, Span::Live, "right"),
    (DataProduct::Chains, Span::Live, "strike_min"),
    (DataProduct::Chains, Span::Live, "strike_max"),
];

/// `statistics`' series: IB's generic ticks now (`stats`), its daily
/// historical and implied volatility and fee rate, and the volume histogram.
const KINDS: [&str; 5] = ["stats", "hv", "iv", "fee_rate", "histogram"];

/// Where IBKR is asked a hotlist it ranks: last, its scan rows carry no
/// price or change.
const HOTLIST_RANK: u8 = 3;

/// The hotlists IBKR ranks: IB's scan code over STK.US.MAJOR, US listings
/// alone, named by IB's scanner parameters (`scan=params`; TWS's Market
/// Scanner Types): HOT_BY_VOLUME "Hot Contracts by Volume" (today's volume over
/// its 30-day average), TOP_PERC_GAIN/LOSE "Top % Gainers/Losers" (last over
/// the previous close), HIGH/LOW_OPEN_GAP "Top Close-to-Open % Gainers/Losers".
/// IB's TOP_PRICE_RANGE is the range in price, not percent; it has no absolute
/// gap scan.
pub(crate) const HOTLISTS: &[Hotlist] = &[
    Hotlist {
        list: "volume_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "HOT_BY_VOLUME")],
    },
    Hotlist {
        list: "percent_change_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "TOP_PERC_GAIN")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "TOP_PERC_LOSE")],
    },
    Hotlist {
        list: "percent_gap_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "HIGH_OPEN_GAP")],
    },
    Hotlist {
        list: "percent_gap_losers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "LOW_OPEN_GAP")],
    },
];

/// `screener`'s `scan` words: IB's own scan codes for the first three, and
/// `params` IB's scanner parameters XML.
const SCANS: [&str; 4] = ["gainers", "losers", "most_active", "params"];

/// The rows one scan asks: IB's most.
const SCAN_ROWS: i32 = 50;

/// The generic ticks a `stats` read asks, every one a `stats` field reads
/// (105 answers tick 87): STK's alone, since only `equity` reads `stats`, and
/// IB refuses a whole request (321) naming one its secType does not list.
const STATS: &[&str] = &[
    "165", "233", "236", "411", "100", "101", "105", "106", "232", "375", "293", "294", "295",
];

/// Contracts one live chain streams at most: IB's default is 100 market data
/// lines, shared with every other stream this process holds.
pub const CHAIN_LINES: usize = 40;

/// The gap between two stream opens of one live chain, under IB's 50
/// messages a second.
const OPEN_GAP: std::time::Duration = std::time::Duration::from_millis(25);

/// IBKR's bars row.
static CAP: ProviderCap = ProviderCap {
    // `reqHistoricalData` TRADES through the user's Gateway
    // (`plugins/ibkr/README.md`); option, future, future option, index,
    // crypto (AGGTRADES) and forex (MIDPOINT) bars built, unmeasured; those
    // classes' bars are raw, served on the split ask.
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Option,
        InstrumentClass::Future,
        InstrumentClass::FutureOption,
        InstrumentClass::Crypto,
        InstrumentClass::Forex,
        InstrumentClass::Index,
    ],
    intervals: &Interval::ALL,
    first: &[],
    narrowed: &[],
    // Unmeasured until the keyed walk reads `reqHeadTimestamp`; IB states no
    // 30 s or smaller bar older than six months (`plugins/ibkr/ARCHITECTURE.md`).
    depth: &[],
    // TRADES bars adjust splits, not dividends; daily ADJUSTED_LAST adds
    // dividends, its spinoff basis unstated.
    adjustments: &[Adjustment::Split, Adjustment::SplitDividendSpinoff],
    volumeless: &[],
    cost: CostClass::Free,
    // 60 small-bar requests per 10 minutes (`crate::history`).
    rate_per_min: 6,
    // 5m and 30m for option, index, future and equity's regular and extended
    // (its 24h unmeasured); 1h on equity extended and futures.
    native: &[
        (
            InstrumentClass::Equity,
            &[EquitySession::Regular, EquitySession::Extended],
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Equity,
            &[EquitySession::Extended],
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
    ],
    clip_s: &[],
    basisless: false,
    forms_day: true,
};

/// What it serves of an equity past the regular session.
const BARS_AND_TRADES: &[DataProduct] = &[DataProduct::Bars, DataProduct::Trades];

/// What IBKR declares.
pub static FACTS: Facts = Facts {
    id: "ibkr",
    seat: Seat::Venue,
    reads: READS,
    fills: FILLS,
    words: WORDS,
    hotlists: HOTLISTS,
    details_from: DETAILS_FROM,
    sessions: &[
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Extended,
            BARS_AND_TRADES,
        ),
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::H24,
            BARS_AND_TRADES,
        ),
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Pre,
            BARS_AND_TRADES,
        ),
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Post,
            BARS_AND_TRADES,
        ),
    ],
    // A capped answer; its `kind` series share one key.
    unranged: &[DataProduct::News, DataProduct::Statistics],
    inputs,
    formats: &FORMATS,
    // Simultaneous open historical data requests.
    permits: 50,
    grants_first: true,
    gated: &InstrumentClass::ALL,
    now_only: &[
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Option, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Crypto, DataProduct::Search),
        (InstrumentClass::Index, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Option, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::FutureOption, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::Index, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Instrument),
        (InstrumentClass::Option, DataProduct::Instrument),
        (InstrumentClass::Future, DataProduct::Instrument),
        (InstrumentClass::FutureOption, DataProduct::Instrument),
        (InstrumentClass::Crypto, DataProduct::Instrument),
        (InstrumentClass::Index, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::CorporateActions),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Index, DataProduct::Screener),
        (InstrumentClass::Equity, DataProduct::Status),
        (InstrumentClass::Equity, DataProduct::Fundamentals),
        (InstrumentClass::Index, DataProduct::Fundamentals),
        (InstrumentClass::Future, DataProduct::Fundamentals),
        (InstrumentClass::Option, DataProduct::Fundamentals),
        (InstrumentClass::Crypto, DataProduct::Fundamentals),
        (InstrumentClass::FutureOption, DataProduct::Fundamentals),
        (InstrumentClass::Forex, DataProduct::Fundamentals),
        (InstrumentClass::Equity, DataProduct::Ipos),
        (InstrumentClass::Index, DataProduct::Ipos),
        (InstrumentClass::Future, DataProduct::Ipos),
        (InstrumentClass::Option, DataProduct::Ipos),
        (InstrumentClass::Crypto, DataProduct::Ipos),
        (InstrumentClass::FutureOption, DataProduct::Ipos),
        (InstrumentClass::Forex, DataProduct::Ipos),
    ],
    // The dial learns the plan before the first tick.
    unknown_streams: &DataProduct::ALL,
    parse,
    rows,
    bars: Some((crate::BARS_FORMAT, bars)),
    refuses: |product, ask| refuses(product, ask.words.contains_key("expiry")),
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    // `BOOK_ROWS` a side, what `reqMktDepth`'s `numRows` asks, its docs stating no maximum. The venues
    // follow the subscription: SMART depth aggregates "all available exchanges", a listing's own
    // exchange asks its one book, and `reqMktDepthExchanges` lists what the user's subscriptions
    // reach (interactivebrokers.github.io/tws-api/market_depth.html, fetched 2026-12-01).
    book: &[
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::BookScope {
                levels: Some(10),
                venues: None,
            },
        ),
        (
            InstrumentClass::Future,
            taji_plugin::vendor::BookScope {
                levels: Some(10),
                venues: None,
            },
        ),
        (
            InstrumentClass::Crypto,
            taji_plugin::vendor::BookScope {
                levels: Some(10),
                venues: None,
            },
        ),
    ],
    ..Facts::NONE
};

/// What its mapper reads of a `product` body: a `status` body's rows, each
/// with the body's symbol, else the body.
fn inputs(product: DataProduct, body: &Value) -> Vec<Value> {
    if product != DataProduct::Status {
        return vec![body.clone()];
    }
    (body["rows"].as_array().into_iter().flatten())
        .map(|row| {
            let mut row = row.clone();
            row["symbol"] = body["symbol"].clone();
            row
        })
        .collect()
}

/// `raw`'s typed rows of `product`.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Instrument => Rows::Instrument(instrument_rows(raw, seen)),
        DataProduct::Search => Rows::Search(search_rows(raw, seen)),
        DataProduct::Details => Rows::Details(details_rows(raw, seen)),
        DataProduct::News => Rows::News(news_rows(raw, seen)),
        DataProduct::CorporateActions => Rows::CorporateActions(corporate_actions_rows(raw, seen)),
        DataProduct::Screener => Rows::Screener(screener_rows(raw, seen)),
        DataProduct::Statistics => Rows::Statistics(statistics_rows(raw, seen)),
        DataProduct::Status => Rows::Status(status_rows(raw, seen)),
        _ => Rows::None,
    }
}

/// `item`'s bars in `pages`.
fn bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    crate::parse_bars(format, pages, item, pulled.timeframe, pulled.span).map_err(|e| e.to_string())
}

/// The hub dials the Gateway one id above the arm's: the two build clients
/// independently, and a Gateway takes 32.
const HUB_CLIENT: i32 = 1;

/// How long a failed Gateway dial answers for itself.
const REDIAL: Duration = Duration::from_secs(30);

/// When each Gateway (host, port) last failed to answer and why.
pub type Down = Arc<Mutex<HashMap<(String, u16), (std::time::Instant, String)>>>;

/// IBKR as a [`Source`]: the Gateway it is seated on and the stream it holds
/// there, when each Gateway last failed (it is not dialled again until
/// [`REDIAL`] has passed; another is untouched; the stream's dials share it),
/// and where a test reads.
#[derive(Default)]
pub struct Ibkr {
    down: Down,
    seat: Mutex<Option<(Gateway, Arc<IbkrLive>)>>,
    /// The Gateway a test seats, which every read goes to; `None` dials the record's.
    #[cfg(any(test, feature = "fake"))]
    tws: Option<Arc<dyn Tws>>,
}

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Ibkr {
    /// An IBKR whose every read goes to `tws`, which no record or socket
    /// stands behind. Tests only.
    #[cfg(any(test, feature = "fake"))]
    pub fn over(tws: Arc<dyn Tws>) -> Self {
        Self {
            tws: Some(tws),
            ..Self::default()
        }
    }

    /// The Gateway reads go through.
    fn gateway(&self, cx: &Cx) -> Result<Gateway, VendorError> {
        #[cfg(any(test, feature = "fake"))]
        if self.tws.is_some() {
            return Ok(Gateway {
                host: "127.0.0.1".into(),
                port: 4002,
                client_id: 1,
            });
        }
        gateway(cx)
    }

    /// One call on `gateway`'s hub session through the gate, refused while
    /// its latch holds: a Gateway found gone sets it.
    pub async fn call<T, F: Future<Output = Result<T, IbkrError>>>(
        &self,
        cx: &Cx,
        gateway: Gateway,
        call: impl FnOnce(IbkrData) -> F,
    ) -> Result<T, VendorError> {
        if let Some(why) = self.latched(&gateway) {
            return Err(VendorError::Config(why));
        }
        #[cfg(any(test, feature = "fake"))]
        let data = match self.tws.clone() {
            Some(tws) => IbkrData::over(gateway.clone(), tws),
            None => IbkrData::new(gateway.clone(), HUB_CLIENT),
        };
        #[cfg(not(any(test, feature = "fake")))]
        let data = IbkrData::new(gateway.clone(), HUB_CLIENT);
        match cx.call(async { Ok(call(data).await) }).await? {
            Err(IbkrError::Unreachable(why)) => {
                let why = format!("gateway: {why}");
                self.fell(&gateway, why.clone());
                Err(VendorError::Config(why))
            }
            other => other.map_err(refusal),
        }
    }

    /// `gateway`'s last failure, while it is fresh.
    pub fn latched(&self, gateway: &Gateway) -> Option<String> {
        latched(&self.down, gateway)
    }

    pub fn fell(&self, gateway: &Gateway, why: String) {
        fell(&self.down, gateway, why);
    }

    /// The hub's session dial on the Gateway, refused while the latch holds.
    fn dial(&self, cx: &Cx) -> Result<Dial, VendorError> {
        let gateway = self.gateway(cx)?;
        if let Some(why) = self.latched(&gateway) {
            return Err(VendorError::Config(why));
        }
        Ok(dial(gateway, self.down.clone(), cx.clone()))
    }
}

#[async_trait::async_trait]
impl Source for Ibkr {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        crate::rate_limits()
    }

    /// The stream it holds on the Gateway the vault's record names, `kept`
    /// while that Gateway is the one it was seated on, else a new one; no
    /// record, nothing.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let mut seat = lock(&self.seat);
        let Ok(gateway) = gateway(cx) else {
            *seat = None;
            return None;
        };
        let kept = seat.as_ref().is_some_and(|(held, _)| *held == gateway);
        if !kept {
            let dial = dial(gateway.clone(), self.down.clone(), cx.clone());
            let live = Arc::new(IbkrLive::new(bars_gated(dial.clone(), cx.clone())));
            #[cfg(any(test, feature = "fake"))]
            let register_warm = self.tws.is_none();
            #[cfg(not(any(test, feature = "fake")))]
            let register_warm = true;
            if register_warm {
                cx.keep_warm(&live, crate::tws::WARM_EVERY, move |_| {
                    let dial = dial.clone();
                    async move { warm(&dial).await }
                });
            }
            *seat = Some((gateway, live));
        }
        let live = seat
            .as_ref()
            .map(|(_, live)| live.clone() as Arc<dyn LiveStream>);
        Some(Seated {
            history: None,
            live,
            kept,
        })
    }

    /// The seated Gateway's probe; nothing where it did not accept.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        #[cfg(any(test, feature = "fake"))]
        if let Some(tws) = &self.tws {
            return Some(grants_of(&crate::probe(tws.as_ref()).await));
        }
        let gateway = lock(&self.seat).as_ref().map(|(g, _)| g.clone())?;
        match check(&gateway).await {
            (KeyVerdict::Accepted, plan) => Some(plan),
            _ => None,
        }
    }

    /// The Gateway's bars client, dialled on the first ask (a dial may wait
    /// out the connect timeout); a failed dial answers again for [`REDIAL`].
    fn history(&self, cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        let gateway = self.gateway(cx)?;
        if let Some(why) = self.latched(&gateway) {
            return Err(VendorError::Config(why));
        }
        #[cfg(any(test, feature = "fake"))]
        if let Some(tws) = &self.tws {
            return Ok(Arc::new(IbkrBars::new(tws.clone(), Arc::default())));
        }
        let runtime = tokio::runtime::Handle::current();
        // The dial is async and this may run on a runtime worker, where
        // `block_on` panics; a scoped thread is in no runtime.
        let session = std::thread::scope(|s| {
            s.spawn(|| runtime.block_on(gateway.session(HUB_CLIENT)))
                .join()
        })
        .map_err(|_| VendorError::Config("ibkr: the dial panicked".into()))
        .and_then(|dialled| dialled.map_err(|e| VendorError::Config(format!("gateway: {e}"))));
        match session {
            Ok(session) => Ok(Arc::new(IbkrBars::new(session.clone(), session.pacer()))),
            Err(e) => {
                self.fell(&gateway, e.to_string());
                Err(e)
            }
        }
    }

    async fn quote(
        &self,
        cx: &Cx,
        item: &Subject,
        _words: &Words,
        _now: i64,
    ) -> Result<Pair, VendorError> {
        quote(self, cx, item).await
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
        forming_day(self, cx, item, open).await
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
}

/// The Gateway the hub reads data through: the paper login's, else the live
/// one's.
pub fn gateway(cx: &Cx) -> Result<Gateway, VendorError> {
    gateway_of(cx, Env::Paper).or_else(|_| gateway_of(cx, Env::Live))
}

/// The Gateway `env`'s login reveals: its `key` is `host:port`, its `secret`
/// the client id.
fn gateway_of(cx: &Cx, env: Env) -> Result<Gateway, VendorError> {
    let login = cx
        .login(Some(env))
        .ok_or(VendorError::NoStoredCredentials)?;
    let value = |field| {
        login
            .reveal(field)
            .map_err(|e| VendorError::Config(e.to_string()))
    };
    Gateway::parse(&value("key")?, &value("secret")?).ok_or_else(|| {
        VendorError::Config("the ibkr record is not host:port and a client id".into())
    })
}

/// The Gateway's probe on the hub's own connection: `Accepted` with each
/// class's grant where the Gateway answered, `Refused` where another client
/// holds the hub's id, `Unreachable` where nothing answered.
pub(crate) async fn check(gateway: &Gateway) -> (KeyVerdict, Plan) {
    let probed = match gateway.session(HUB_CLIENT).await {
        Ok(session) => Ok(crate::probe(session.as_ref()).await),
        Err(e) => Err(e),
    };
    verdict(probed)
}

pub fn verdict(
    probed: Result<BTreeMap<InstrumentClass, Option<Access>>, IbkrError>,
) -> (KeyVerdict, Plan) {
    match probed {
        Ok(classes) => (KeyVerdict::Accepted, grants_of(&classes)),
        Err(IbkrError::Unreachable(_)) => (KeyVerdict::Unreachable, BTreeMap::new()),
        Err(e) => (KeyVerdict::Refused(e.to_string()), BTreeMap::new()),
    }
}

/// A Gateway call's failure in the hub's words.
fn refusal(e: IbkrError) -> VendorError {
    match e {
        IbkrError::Unreachable(why) => VendorError::Config(format!("gateway: {why}")),
        IbkrError::RateLimited { retry_after_ms, .. } => {
            VendorError::RateLimited { retry_after_ms }
        }
        IbkrError::Budget(held) => VendorError::RateLimited {
            retry_after_ms: held.retry_after_ms(),
        },
        e => VendorError::Vendor(format!("ibkr: {e}")),
    }
}

/// `gateway`'s last failure in `down`, while it is fresh.
pub fn latched(down: &Down, gateway: &Gateway) -> Option<String> {
    lock(down)
        .get(&(gateway.host.clone(), gateway.port))
        .filter(|(at, _)| at.elapsed() < REDIAL)
        .map(|(_, why)| format!("{why} (redialled after {} s)", REDIAL.as_secs()))
}

fn fell(down: &Down, gateway: &Gateway, why: String) {
    lock(down).insert(
        (gateway.host.clone(), gateway.port),
        (std::time::Instant::now(), why),
    );
}

async fn warm(dial: &Dial) {
    let err = match dial(InstrumentClass::Equity).await {
        Ok(tws) => tws.server_time().await.err(),
        Err(e) => Some(e),
    };
    if let Some(e) = err {
        log::debug!("ibkr: warm: {e}");
    }
}

/// The hub's session on `gateway`, dialled when a stream first asks, behind
/// the same latch as every other Gateway read. A dial that answers learns the
/// plan where the probe could not, or where the Gateway fell since.
pub fn dial(gateway: Gateway, down: Down, cx: Cx) -> Dial {
    Arc::new(move |_| {
        let (gateway, down, cx) = (gateway.clone(), down.clone(), cx.clone());
        Box::pin(async move {
            if let Some(why) = latched(&down, &gateway) {
                return Err(IbkrError::Unreachable(why));
            }
            match gateway.session(HUB_CLIENT).await {
                Ok(session) => {
                    let relatched = lock(&down)
                        .remove(&(gateway.host.clone(), gateway.port))
                        .is_some();
                    learn(session.as_ref(), relatched, &cx).await;
                    Ok(session as Arc<dyn Tws>)
                }
                Err(IbkrError::Unreachable(why)) => {
                    fell(&down, &gateway, format!("gateway: {why}"));
                    Err(IbkrError::Unreachable(why))
                }
                Err(e) => Err(e),
            }
        })
    })
}

/// `dial`, refused once it has learned a plan for the class that does not
/// stream bars.
pub fn bars_gated(dial: Dial, cx: Cx) -> Dial {
    Arc::new(move |class| {
        let (dial, cx) = (dial.clone(), cx.clone());
        Box::pin(async move {
            let tws = dial(class).await?;
            match cx.why_not(class, DataProduct::Bars, Span::Live) {
                None => Ok(tws),
                Some(why) => Err(IbkrError::Unsupported(why)),
            }
        })
    })
}

/// What the Gateway's probe grants, as the hub stores it: a real-time class
/// streams everything; a delayed one streams `reqMktData`'s products late
/// (delayed data covers nothing else), so its bars, prints, book and imbalance
/// are history only; a refused one still answers contract reads (search, the
/// instrument), which IB serves with no data permission. A class the probe
/// could not read stays unknown.
pub fn grants_of(
    probed: &BTreeMap<InstrumentClass, Option<Access>>,
) -> BTreeMap<InstrumentClass, Option<ClassGrant>> {
    probed
        .iter()
        .map(|(class, access)| {
            let products = match access {
                Some(Access::Delayed { .. }) => BTreeMap::from(
                    [
                        DataProduct::Bars,
                        DataProduct::Trades,
                        DataProduct::Depth,
                        DataProduct::Imbalance,
                    ]
                    .map(|product| (product, Access::History)),
                ),
                Some(Access::Refused) => BTreeMap::from(
                    [DataProduct::Search, DataProduct::Instrument]
                        .map(|product| (product, Access::Realtime)),
                ),
                _ => BTreeMap::new(),
            };
            let grant = access.map(|access| ClassGrant {
                access: Some(access),
                products,
                ..ClassGrant::default()
            });
            (*class, grant)
        })
        .collect()
}

/// Why a live chain does not stream: it is one expiry.
fn refuses(product: DataProduct, expiry: bool) -> Option<String> {
    (product == DataProduct::Chains && !expiry).then(|| "a live chain takes expiry".into())
}

/// The plan off `tws` where no probe has learned it (the Gateway was not up at
/// boot) or the Gateway is back after a latch; else nothing is asked.
pub async fn learn(tws: &dyn Tws, relatched: bool, cx: &Cx) {
    if relatched {
        data::forget_names();
    }
    if relatched || cx.access(InstrumentClass::Equity, None).is_none() {
        let classes = crate::probe(tws).await;
        log::info!("hub: ibkr gateway dialled, serves {classes:?}");
        cx.seat_grants(grants_of(&classes));
    }
}

/// The plan's refusal of `class`, which the hub learns.
fn no_market_data(class: InstrumentClass) -> VendorError {
    VendorError::PlanRefused(format!(
        "ibkr: the Gateway's market data does not serve {}",
        class.wire()
    ))
}

/// The point quote as its pair, taken at the snapshot's last tick, so no
/// price it dates is newer than the quote.
async fn quote(ibkr: &Ibkr, cx: &Cx, item: &Subject) -> Result<Pair, VendorError> {
    let Some(class) = item.class() else {
        return Err(VendorError::NoSource(format!("ibkr names no {item}")));
    };
    let symbol = &item.key();
    let (snap, names) = ibkr
        .call(cx, ibkr.gateway(cx)?, move |data| async move {
            data.quote(item).await
        })
        .await?;
    let point = point(symbol, &snap, class, names.as_ref())?;
    let at = i64::try_from(snap.at.unix_timestamp_nanos()).unwrap_or(i64::MAX);
    Ok(quote_row(symbol, class, &point, at))
}

/// The equity `item`'s forming day off its snapshot ([`quote`]'s read), for
/// the session opening at `open`.
async fn forming_day(
    ibkr: &Ibkr,
    cx: &Cx,
    item: &Subject,
    open: i64,
) -> Result<Option<Day>, VendorError> {
    let (snap, _) = ibkr
        .call(cx, ibkr.gateway(cx)?, move |data| async move {
            data.quote(item).await
        })
        .await?;
    Ok(day_of(&snap, open))
}

/// The snapshot's open, high, low, last and volume where they are the day of
/// the session opening at `open`: IB's open tick before the open is the day
/// before's, so a snapshot received, or a last trade stamped, before `open` is
/// none, and a delayed one (no open tick) too. `as_of` the last trade's
/// second, else the receipt's.
fn day_of(snap: &Snapshot, open: i64) -> Option<Day> {
    let received = snap.at.unix_timestamp();
    let as_of = snap.last_at.unwrap_or(received);
    if received < open || as_of < open {
        return None;
    }
    let figure = |v: Option<f64>| v.and_then(px::from_f64);
    Some(Day {
        bar: OHLCV {
            time: bar_start(open, Timeframe::Daily),
            open: figure(snap.open)?,
            high: figure(snap.high)?,
            low: figure(snap.low)?,
            close: figure(snap.last)?,
            // IB's equity volume tick counts round lots of 100 shares.
            volume: figure(snap.volume)? * Decimal::from(100),
            ..OHLCV::default()
        },
        provider: crate::provider(),
        as_of,
    })
}

/// One Gateway snapshot per leg, the contract spelled by `contract_of` as the
/// order path spells it; a snapshot that answered nothing leaves no `ts`.
async fn quote_legs(ibkr: &Ibkr, cx: &Cx, rows: &mut [ChainRow]) -> Result<(), VendorError> {
    let gateway = ibkr.gateway(cx)?;
    for row in rows {
        let contract = row.contract.clone();
        let contract = &contract;
        let item =
            &Subject::of_row(InstrumentClass::Option, contract).map_err(VendorError::Vendor)?;
        let (snap, _) = ibkr
            .call(cx, gateway.clone(), move |data| async move {
                data.quote(item).await
            })
            .await?;
        let listed = ChainRow::listing(&row.underlying, contract);
        if let Some(quoted) = listed.and_then(|listed| contract_row(listed, &snap, None, None)) {
            *row = quoted;
        }
    }
    Ok(())
}

/// `ask`'s item.
fn asked_item(ask: &Unit) -> Result<Subject, VendorError> {
    (ask.asked.clone()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()))
}

/// `ask`'s span.
fn asked_range(ask: &Unit) -> Result<(i64, i64), VendorError> {
    match (ask.from, ask.to) {
        (Some(from), Some(to)) => Ok((from, to)),
        _ => Err(VendorError::Vendor("from and to are required".into())),
    }
}

/// One product off the Gateway that [`raw_read`] keeps no answer of: the point
/// quote's body, else a range product's `rows` over the whole ask.
async fn read(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    let class = ask.class;
    if !READS.iter().any(|(c, ..)| *c == class) {
        return Err(VendorError::NoSource(ask.product.wire().to_string()));
    }
    let item = || asked_item(ask);
    let range = || asked_range(ask);
    let gateway = ibkr.gateway(cx)?;
    match ask.product {
        DataProduct::Quotes => {
            let item = item()?;
            let (item, symbol) = (&item, &item.key());
            let (ticks, clamped) = match (ask.from, ask.to, ask.limit) {
                (None, Some(to), Some(limit)) => {
                    ibkr.call(cx, gateway, move |data| async move {
                        history(data.quote_tail(item, to, limit).await)
                    })
                    .await??
                }
                _ => {
                    let (from, to) = range()?;
                    ibkr.call(cx, gateway, move |data| async move {
                        history(data.quotes_between(item, from, to).await)
                    })
                    .await??
                }
            };
            let of = (symbol.as_str(), class, crate::provider());
            let rows = ticks::span_rows(of, ask.product, ticks.iter().map(|t| quote_at(of, t)));
            Ok(json!({ "rows": rows, "clamped": clamped }))
        }
        DataProduct::Trades => {
            let (item, (from, to)) = (item()?, range()?);
            let session = read::session(ask);
            let (item, symbol) = (&item, &item.key());
            let (ticks, clamped) = ibkr
                .call(cx, gateway, move |data| async move {
                    history(data.trades_between(item, from, to, session).await)
                })
                .await??;
            let of = (symbol.as_str(), class, crate::provider());
            let rows = ticks::span_rows(of, ask.product, ticks.iter().map(|t| print_at(of, t)));
            Ok(json!({ "rows": rows, "clamped": clamped }))
        }
        _ => Err(VendorError::NoSource(ask.product.wire().to_string())),
    }
}

/// [`read`]'s products answered raw where the store keeps them
/// (`products::kept`): one arm per product, [`parse`] its other half. The ticks
/// (`Kept::Through`) are none.
async fn raw_read(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    let class = ask.class;
    if ask.product == DataProduct::Screener {
        return Some(screener_raw(ibkr, cx, ask).await);
    }
    if !READS.iter().any(|(c, ..)| *c == class) {
        return None;
    }
    Some(match ask.product {
        DataProduct::Chains => chains_raw(ibkr, cx, ask).await,
        DataProduct::Search => search_raw(ibkr, cx, ask).await,
        DataProduct::Instrument => instrument_raw(ibkr, cx, ask).await,
        DataProduct::Statistics
            if matches!(class, InstrumentClass::Future | InstrumentClass::Equity) =>
        {
            statistics_raw(ibkr, cx, ask).await
        }
        DataProduct::CorporateActions if class == InstrumentClass::Equity => {
            actions_raw(ibkr, cx, ask).await
        }
        DataProduct::Status if class == InstrumentClass::Equity => status_raw(ibkr, cx, ask).await,
        DataProduct::News if class == InstrumentClass::Equity => news_raw(ibkr, cx, ask).await,
        _ => return None,
    })
}

/// An option chain's Gateway calls ([`chain_read`]), or a dated future's classes.
/// The budget and an unlisted expiry are the ask's to narrow.
async fn chains_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let gateway = ibkr.gateway(cx)?;
    let read = if ask.class == InstrumentClass::FutureOption {
        let future = asked_item(ask)?;
        let future = &future;
        ibkr.call(cx, gateway, move |data| async move {
            match raw::fop_chain_raw(data.tws().await?.as_ref(), future).await {
                Err(IbkrError::Invalid(why)) => Ok(Err(why)),
                other => other.map(Ok),
            }
        })
        .await?
    } else {
        let (underlying, _) = read::underlying(ask)?;
        let underlying = underlying.as_str();
        let window = read::chain_window(ask, taji_plugin::clock::now().as_second())?;
        let window = &window;
        ibkr.call(cx, gateway, move |data| async move {
            match chain_read(data.tws().await?.as_ref(), underlying, window).await {
                Err(IbkrError::Invalid(why)) => Ok(Err(why)),
                other => other.map(Ok),
            }
        })
        .await?
    };
    read.map_err(|why| VendorError::Ask(format!("ibkr: {why}")))
}

async fn search_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let gateway = ibkr.gateway(cx)?;
    let search = ask.words.get("search").map_or("", |s| s.trim());
    if search.is_empty() {
        return Ok(raw::nothing(raw::SEARCH_FORMAT));
    }
    if ask.class == InstrumentClass::Future {
        return ibkr
            .call(cx, gateway, move |data| async move {
                data.future_search_raw(search).await
            })
            .await;
    }
    ibkr.call(cx, gateway, move |data| async move {
        data.search_raw(search).await
    })
    .await
}

async fn instrument_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let gateway = ibkr.gateway(cx)?;
    let item = asked_item(ask)?;
    let (item, earliest) = (&item, ask.class == InstrumentClass::Future);
    ibkr.call(cx, gateway, move |data| async move {
        data.instrument_raw(item, earliest).await
    })
    .await
}

async fn actions_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let gateway = ibkr.gateway(cx)?;
    let item = asked_item(ask)?;
    let item = &item;
    ibkr.call(cx, gateway, move |data| async move {
        unrefused(
            data.ticks_raw(
                raw::CORPORATE_ACTIONS_FORMAT,
                item,
                &["456"],
                &[TickType::IbDividends],
            )
            .await,
        )
    })
    .await?
    .ok_or_else(|| no_market_data(ask.class))
}

async fn status_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let gateway = ibkr.gateway(cx)?;
    let item = asked_item(ask)?;
    let done: &'static [TickType] = match cx.access(ask.class, None) {
        Some(Access::Realtime) => &[TickType::Halted],
        Some(Access::Delayed { .. }) => &[TickType::DelayedHalted],
        _ => &[],
    };
    let item = &item;
    ibkr.call(cx, gateway, move |data| async move {
        unrefused(data.ticks_raw(raw::STATUS_FORMAT, item, &[], done).await)
    })
    .await?
    .ok_or_else(|| no_market_data(ask.class))
}

async fn news_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let gateway = ibkr.gateway(cx)?;
    let (item, (from, to)) = (asked_item(ask)?, asked_range(ask)?);
    if to <= from || to - from > NEWS_SPAN {
        return Err(VendorError::Ask(
            "ibkr news: from before to, 3 years at most".into(),
        ));
    }
    let limit = ask.limit.unwrap_or(10).min(50);
    let item = &item;
    ibkr.call(cx, gateway, move |data| async move {
        data.news_raw(item, from, to, limit).await
    })
    .await
}

/// `ask`'s scan over `class`: `scan` a [`SCANS`] word or IB's own code
/// (`HOT_BY_VOLUME`), `filter` IB's generic filter tags as `k=v;k=v`, sent
/// verbatim; IB's [`SCAN_ROWS`] are held whole and the hub cuts them to the
/// ask's `limit`; `params` answers IB's XML as one row.
async fn screener_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let code = scan_code(ask.words.get("scan").map_or("most_active", String::as_str))?;
    let filter = scan_filter(ask.words.get("filter").map_or("", String::as_str))?;
    let class = ask.class;
    ibkr.call(cx, ibkr.gateway(cx)?, move |data| async move {
        scan(&data, class, code, &filter).await
    })
    .await?
}

/// The scan's answer, or `params`' XML (`code` `None`). A scan IB refuses, or a
/// class it is not scanned for, is `NoSource` in IB's words; the Gateway's other
/// failures are the outer error.
async fn scan(
    data: &crate::IbkrData,
    class: InstrumentClass,
    code: Option<&str>,
    filter: &[(String, String)],
) -> Result<Result<Raw, VendorError>, IbkrError> {
    let Some(code) = code else {
        return data.scan_params_raw().await.map(Ok);
    };
    match data.scan_raw(class, code, filter, SCAN_ROWS).await {
        Err(IbkrError::Notice { code, message }) => Ok(Err(VendorError::NoSource(format!(
            "ibkr screener: {code}: {message}"
        )))),
        Err(IbkrError::Unsupported(why)) => Ok(Err(VendorError::NoSource(why))),
        other => other.map(Ok),
    }
}

/// `scan`'s IB code, `None` for `params`.
fn scan_code(scan: &str) -> Result<Option<&str>, VendorError> {
    Ok(Some(match scan {
        "gainers" => "TOP_PERC_GAIN",
        "losers" => "TOP_PERC_LOSE",
        "most_active" => "MOST_ACTIVE",
        "params" => return Ok(None),
        code if is_scan_code(code) => code,
        _ => {
            return Err(VendorError::Ask(format!(
                "scan {scan}: one of {} or IB's own scan code",
                SCANS.join(" ")
            )));
        }
    }))
}

/// IB's own scan code: upper case, digits and underscores.
fn is_scan_code(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && word.len() > 1
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// `k=v;k=v` as IB's tag pairs, in order; a pair without `=` is the ask's.
fn scan_filter(filter: &str) -> Result<Vec<(String, String)>, VendorError> {
    filter
        .split(';')
        .filter(|pair| !pair.trim().is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((tag, value)) if !tag.trim().is_empty() => {
                Ok((tag.trim().to_string(), value.trim().to_string()))
            }
            _ => Err(VendorError::Ask(format!(
                "filter {pair}: pairs are tag=value joined by ;"
            ))),
        })
        .collect()
}

fn scan_row(row: &ScannerData, class: InstrumentClass, list: Option<&str>, now: i64) -> Value {
    let contract = &row.contract;
    let exchange = if contract.primary_exchange.is_empty() {
        &contract.exchange
    } else {
        &contract.primary_exchange
    };
    json!({
        "ts_utc": now,
        "rank": row.rank,
        "symbol": contract.symbol,
        "conid": contract.contract_id,
        "exchange": exchange,
        "class": class.wire(),
        "security_type": contract.security_type,
        "list": list,
    })
}

/// The [`HOTLISTS`] id `ask`'s scan is, `None` for IB's other codes and for a
/// class the lists do not cover (US stocks alone).
fn hotlist_of(ask: &Unit) -> Option<&'static str> {
    let code = scan_code(ask.words.get("scan").map_or("most_active", String::as_str)).ok()??;
    let stocks = ask.class == InstrumentClass::Equity;
    HOTLISTS
        .iter()
        .find(|h| stocks && h.words.contains(&("scan", code)))
        .map(|h| h.list)
}

/// The widest news span asked.
const NEWS_SPAN: i64 = 3 * 366 * 86_400;

/// A headline in Alpaca's news keys; `content` is a text body alone, a binary
/// one (a pdf, base64) or one past the budget `null`.
fn news_row(symbol: &str, article: &NewsHeadline, body: Option<&NewsArticleBody>) -> Value {
    let ts = article.time.map(time::OffsetDateTime::unix_timestamp);
    json!({
        "ts_utc": ts,
        "id": format!("{}:{}", article.provider_code, article.article_id),
        "headline": article.headline,
        "summary": null,
        "content": body
            .filter(|b| b.article_type == ArticleType::Text)
            .map(|b| &b.article_text),
        "author": null,
        "source": article.provider_code,
        "url": null,
        "symbols": [symbol],
        "created_at": ts
            .and_then(|ts| jiff::Timestamp::from_second(ts).ok())
            .map(|t| t.to_string()),
        "updated_at": null,
        "article_type": body.map(|b| match b.article_type {
            ArticleType::Text => "text",
            ArticleType::Binary => "binary",
            ArticleType::Unknown(_) => "unknown",
        }),
        "raw": {"extra_data": article.extra_data.as_deref().unwrap_or_default()},
    })
}

/// A tick read IB refused for want of data (`probe::REFUSED`): `None`, which
/// the caller answers as the class's plan refusal.
fn unrefused<T>(read: Result<T, IbkrError>) -> Result<Option<T>, IbkrError> {
    match read {
        Err(IbkrError::Notice { code, .. }) if REFUSED.contains(&code) => Ok(None),
        other => other.map(Some),
    }
}

/// A history read IB refused for want of permission: 162 in its permission
/// words is the plan's refusal; 162 is also IB's pacing and empty-query code.
fn history<T>(read: Result<T, IbkrError>) -> Result<Result<T, VendorError>, IbkrError> {
    match read {
        Err(IbkrError::Notice { code: 162, message })
            if message
                .to_lowercase()
                .contains("no market data permissions") =>
        {
            Ok(Err(VendorError::PlanRefused(format!(
                "ibkr: 162: {message}"
            ))))
        }
        other => other.map(Ok),
    }
}

/// An equity's `statistics` by `kind`: `stats` the generic ticks now, `hv`,
/// `iv` and `fee_rate` IB's daily series over `[from, to)`, `histogram` the
/// volume by price over `period`; a future's open interest, none over a range.
async fn statistics_raw(ibkr: &Ibkr, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let gateway = ibkr.gateway(cx)?;
    if ask.class == InstrumentClass::Future {
        if ask.from.is_some() {
            return Ok(raw::nothing(raw::STATISTICS_FORMAT));
        }
        let item = asked_item(ask)?;
        let item = &item;
        return ibkr
            .call(cx, gateway, move |data| async move {
                data.open_interest_raw(item).await
            })
            .await;
    }
    let (class, item) = (ask.class, asked_item(ask)?);
    let item = &item;
    let kind = read::one_of(ask, "kind", "stats", &KINDS)?;
    match kind {
        "stats" | "histogram" if ask.from.is_some() => {
            Err(VendorError::Ask(format!("`{kind}` takes no range")))
        }
        "stats" => ibkr
            .call(cx, gateway, move |data| async move {
                unrefused(data.stats_raw(item, STATS).await)
            })
            .await?
            .ok_or_else(|| no_market_data(class)),
        "histogram" => {
            let period = match read::one_of(ask, "period", "week", &["day", "week", "month"])? {
                "day" => BarSize::Day,
                "month" => BarSize::Month,
                _ => BarSize::Week,
            };
            ibkr.call(cx, gateway, move |data| async move {
                data.histogram_raw(item, period).await
            })
            .await
        }
        _ => {
            let (Some(from), Some(to)) = (ask.from, ask.to) else {
                return Err(VendorError::Ask(format!("`{kind}` takes from and to")));
            };
            let what = match kind {
                "hv" => WhatToShow::HistoricalVolatility,
                "iv" => WhatToShow::OptionImpliedVolatility,
                _ => WhatToShow::FeeRate,
            };
            ibkr.call(cx, gateway, move |data| async move {
                data.series_raw(item, what, from, to).await
            })
            .await
        }
    }
}

/// The formats [`parse`] reads.
const FORMATS: [&str; 8] = [
    raw::SEARCH_FORMAT,
    raw::INSTRUMENT_FORMAT,
    raw::STATISTICS_FORMAT,
    raw::CORPORATE_ACTIONS_FORMAT,
    raw::STATUS_FORMAT,
    raw::NEWS_FORMAT,
    raw::SCREENER_FORMAT,
    raw::CHAINS_FORMAT,
];

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live read's
/// and a replay's one parse, one arm per product. A read that asked the Gateway
/// nothing has no page and answers no rows.
///
/// # Errors
/// A format this does not read, or a body that is not its answer.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    use raw::{ScreenFrame, SearchFrame, StatisticsFrame};
    fn frame<T: serde::de::DeserializeOwned>(pages: &[Bytes]) -> Result<T, String> {
        raw::frame(pages).map_err(|e| e.to_string())
    }
    let symbol = || {
        (ask.asked.as_ref())
            .map(Subject::key)
            .ok_or_else(|| "a symbol is required".to_string())
    };
    if pages.iter().all(Bytes::is_empty)
        && matches!(format, raw::SEARCH_FORMAT | raw::STATISTICS_FORMAT)
    {
        return Ok(json!({ "rows": [] }));
    }
    Ok(match format {
        raw::CHAINS_FORMAT => return chain_answer(pages, ask, at_utc),
        raw::SEARCH_FORMAT => {
            let limit = ask.limit.unwrap_or(25);
            let rows = match frame(pages)? {
                SearchFrame::Found(found) => {
                    let found: Vec<ContractDescription> =
                        found.into_iter().map(Into::into).collect();
                    found_rows(&found, limit, ask.class)
                }
                SearchFrame::Futures(listed) => {
                    let search = ask.words.get("search").map_or("", String::as_str);
                    let today = jiff::Timestamp::from_second(at_utc)
                        .map_err(|e| e.to_string())?
                        .to_zoned_datetime(jiff::tz::TimeZone::system())
                        .date();
                    let listed = data::listed_futures(listed, &data::future_ask(search).0, today)
                        .map_err(|e| e.to_string())?;
                    future_rows(&listed, limit)
                }
            };
            json!({ "rows": rows })
        }
        raw::INSTRUMENT_FORMAT => {
            let frame: raw::InstrumentFrame = frame(pages)?;
            let rule: Option<MarketRule> = frame.rule.map(Into::into);
            let mut row = instrument(
                &symbol()?,
                &frame.details,
                rule.as_ref(),
                &frame.ticks,
                at_utc,
            );
            // Where IB's history of a contract starts, `null` where it did not say.
            if ask.class == InstrumentClass::Future {
                row["earliest_utc"] = frame.earliest_utc.into();
            }
            json!({ "rows": [row] })
        }
        raw::STATISTICS_FORMAT => {
            let symbol = symbol()?;
            let kind = ask.words.get("kind").map_or("stats", String::as_str);
            let rows: Vec<Value> = match frame(pages)? {
                StatisticsFrame::Ticks(ticks) => vec![stats_row(&symbol, &ticks, at_utc)],
                StatisticsFrame::Histogram(entries) => entries
                    .iter()
                    .map(|entry| {
                        json!({"ts_utc": at_utc, "kind": kind, "price": entry.price, "size": entry.size})
                    })
                    .collect(),
                StatisticsFrame::Series(bars) => bars
                    .iter()
                    .map(|bar| {
                        json!({"ts_utc": bar.ts_utc, "symbol": symbol, "kind": kind, "open": bar.open,
                               "high": bar.high, "low": bar.low, "close": bar.close})
                    })
                    .collect(),
                StatisticsFrame::OpenInterest(oi) => open_interest(&symbol, oi, at_utc),
            };
            json!({ "rows": rows })
        }
        raw::CORPORATE_ACTIONS_FORMAT => {
            let symbol = symbol()?;
            let ticks: Generic = frame(pages)?;
            let text = ticks.text(59).map(str::to_string);
            let rows: Vec<Value> = text
                .as_deref()
                .and_then(|text| dividend(&symbol, text))
                .filter(|row| ask.to.is_none_or(|to| row["ts_utc"].as_i64() <= Some(to)))
                .into_iter()
                .collect();
            json!({ "rows": rows, "raw": text })
        }
        raw::STATUS_FORMAT => {
            let ticks: Generic = frame(pages)?;
            json!({ "rows": [status_row(&ticks, at_utc)] })
        }
        raw::NEWS_FORMAT => {
            let symbol = symbol()?;
            let news: raw::NewsFrame = frame(pages)?;
            let mut rows = Vec::new();
            for headline in &news.headlines {
                let (article, body) = headline.article().map_err(|e| e.to_string())?;
                rows.push(news_row(&symbol, &article, body.as_ref()));
            }
            rows.sort_by_key(|row| row["ts_utc"].as_i64());
            let providers: Vec<Value> = news
                .providers
                .iter()
                .map(|p| json!({"code": p.code, "name": p.name}))
                .collect();
            json!({ "rows": rows, "providers": providers })
        }
        raw::SCREENER_FORMAT => match frame(pages)? {
            ScreenFrame::Params(xml) => json!({ "rows": [{"ts_utc": at_utc, "xml": xml}] }),
            ScreenFrame::Rows(found) => {
                let list = hotlist_of(ask);
                let rows: Vec<Value> = (found.iter())
                    .map(|row| scan_row(row, ask.class, list, at_utc))
                    .collect();
                json!({ "rows": rows })
            }
        },
        _ => return Err(format!("no parser for {format}")),
    })
}

/// A tick IB sent as a level, `None` for an unset negative.
fn level(ticks: &Generic, id: i32) -> Option<f64> {
    ticks.get(id).filter(|v| *v >= 0.0)
}

/// IB's halt code off tick 49 (90 delayed): -1 unknown, 0 trading, above 0
/// halted (1 general, 2 volatility).
fn halt_code(ticks: &Generic) -> Option<i64> {
    #[allow(clippy::cast_possible_truncation)] // IB's code is a small integer
    [49, 90]
        .into_iter()
        .find_map(|id| ticks.get(id).filter(|code| *code >= 0.0))
        .map(|code| code as i64)
}

/// `stats`: each generic tick in its field, `null` when it never came; `raw`
/// every string tick by id, so a malformed one is kept as sent.
fn stats_row(symbol: &str, ticks: &Generic, now: i64) -> Value {
    let v = |id| level(ticks, id);
    let raw: serde_json::Map<String, Value> = ticks
        .strings
        .iter()
        .map(|(id, text)| (id.to_string(), json!(text)))
        .collect();
    json!({
        "ts_utc": now,
        "symbol": symbol,
        "kind": "stats",
        "low_13w": v(15),
        "high_13w": v(16),
        "low_26w": v(17),
        "high_26w": v(18),
        "low_52w": v(19),
        "high_52w": v(20),
        "avg_volume": v(21),
        "rt_volume": ticks.text(48).or_else(|| ticks.text(77)).and_then(rt_volume),
        "historical_vol": v(58),
        "option_iv": v(24),
        "avg_opt_volume": v(87),
        "call_oi": v(27),
        "put_oi": v(28),
        "call_volume": v(29),
        "put_volume": v(30),
        "mark": v(37),
        "trade_count": v(54),
        "trade_rate": v(55),
        "volume_rate": v(56),
        "shortable": v(46),
        "shortable_shares": v(89),
        "halted": halt_code(ticks).map(|code| code > 0),
        "raw": (!raw.is_empty()).then_some(raw),
    })
}

/// RTVolume (48, 77 for trades alone): `price;size;ms;volume;vwap;single`,
/// price and size empty on a volume-only update; anything else is `None`.
fn rt_volume(text: &str) -> Option<Value> {
    let [price, size, ms, volume, vwap, single] = text.split(';').collect::<Vec<_>>()[..] else {
        return None;
    };
    let num = |s: &str| s.trim().parse::<f64>().ok();
    let optional = |s: &str| {
        if s.trim().is_empty() {
            Ok(None)
        } else {
            num(s).map(Some).ok_or(())
        }
    };
    Some(json!({
        "price": optional(price).ok()?,
        "size": optional(size).ok()?,
        "volume": num(volume)?,
        "vwap": optional(vwap).ok()?,
        "at_utc": ms.trim().parse::<i64>().ok()? / 1000,
        "single": match single.trim() {
            "true" => true,
            "false" => false,
            _ => return None,
        },
    }))
}

/// Tick 456, `past12,next12,nextDate,nextAmount` (`yyyymmdd`), as the next
/// dividend in Alpaca's keys; `None` for no next date or a malformed text.
fn dividend(symbol: &str, text: &str) -> Option<Value> {
    let [past, next, date, amount] = text.split(',').collect::<Vec<_>>()[..] else {
        return None;
    };
    let num = |s: &str| s.trim().parse::<f64>().ok();
    let date = date.trim();
    let ex_date = format!("{}-{}-{}", date.get(..4)?, date.get(4..6)?, date.get(6..8)?);
    Some(json!({
        "ts_utc": day_ny(&ex_date)?,
        "type": "cash_dividend",
        "symbol": symbol,
        "ex_date": ex_date,
        "rate": num(amount)?,
        "past_12m": num(past),
        "next_12m": num(next),
        "record_date": null,
        "payable_date": null,
    }))
}

/// Halt status off tick 49 (90 delayed), the raw code kept.
fn status_row(ticks: &Generic, now: i64) -> Value {
    let code = halt_code(ticks);
    json!({
        "ts_utc": now,
        "kind": "status",
        "status": code.map(|code| if code > 0 { "halted" } else { "trading" }),
        "status_code": code,
        "reason": null,
    })
}

/// Generic tick 225's auction values in Databento's names where the meaning
/// matches.
fn imbalance_row(ticks: &Generic, now: i64) -> Value {
    json!({
        "ts_utc": now,
        "ref_price": level(ticks, 35),
        "paired_qty": level(ticks, 34),
        "total_imbalance_qty": ticks.get(36),
        "regulatory_imbalance": ticks.get(61),
    })
}

/// The snapshot in the point row's keys, `latest_trade` `null` while IB has
/// no last (pre-open) and stamped by IB's last-trade tick (`null` without
/// one), `delayed` on the delayed ids, and an option's `greeks` and
/// `implied_volatility` where IB's model sent them, and the exchanges of the
/// quote and the trade by name off `names` (`null` before IB named the
/// alphabet), beside IB's letters and alphabet as sent. A snapshot that answered nothing is an error, never a row the
/// cache would keep.
fn point(
    symbol: &str,
    snap: &Snapshot,
    class: InstrumentClass,
    names: Option<&Names>,
) -> Result<Value, VendorError> {
    let verdict = crate::probe::verdict(snap);
    if verdict == Some(Access::Refused) {
        return Err(no_market_data(class));
    }
    if snap.ticks.is_empty() {
        return Err(VendorError::Vendor("ibkr: no quote in 5 s".into()));
    }
    let at = snap.at.unix_timestamp();
    let mut row = json!({
        "symbol": symbol,
        "latest_trade": snap.last.map(|price| json!({
            "price": price,
            "size": snap.last_size,
            "at_utc": snap.last_at,
            "exchange": names.zip(snap.last_exch.as_deref()).map(|(names, l)| name(names, l)),
        })),
        "latest_quote": (snap.bid.is_some() || snap.ask.is_some()).then(|| json!({
            "bid": snap.bid,
            "bid_size": snap.bid_size,
            "ask": snap.ask,
            "ask_size": snap.ask_size,
            "bid_exchanges": exchanges(names, snap.bid_exch.as_deref()),
            "ask_exchanges": exchanges(names, snap.ask_exch.as_deref()),
            "at_utc": at,
        })),
        "daily_bar": null,
        "prev_daily_bar": null,
        "volume": snap.volume,
        "delayed": matches!(verdict, Some(Access::Delayed { .. })),
        "halted": snap.halt.map(|code| code > 0.0),
        "at_utc": at,
    });
    if let Some(greeks) = snap.greeks.filter(Greeks::any) {
        row["greeks"] = greeks_row(&greeks);
        row["implied_volatility"] = greeks.iv.into();
    }
    Ok(row)
}

/// A letter's exchange, an unknown one kept as the letter.
fn name(names: &Names, letter: &str) -> String {
    names
        .get(letter)
        .cloned()
        .unwrap_or_else(|| letter.to_string())
}

/// Each of IB's letters (`PQZ`, one per exchange at the price) by name.
fn exchanges(names: Option<&Names>, letters: Option<&str>) -> Value {
    names.zip(letters).map_or(Value::Null, |(names, letters)| {
        letters
            .chars()
            .map(|c| name(names, &c.to_string()))
            .collect::<Vec<_>>()
            .into()
    })
}

fn greeks_row(g: &Greeks) -> Value {
    json!({"delta": g.delta, "gamma": g.gamma, "theta": g.theta, "vega": g.vega})
}

/// One contract's snapshot on its listing `row`: the quote stamped when IB
/// answered, the greeks it was given, the chain's stated `multiplier`.
fn contract_row(
    mut row: ChainRow,
    snap: &Snapshot,
    greeks: Option<Greeks>,
    multiplier: Option<rust_decimal::Decimal>,
) -> Option<ChainRow> {
    let figure = |v: Option<f64>| v.and_then(px::from_f64);
    row.facts.multiplier = multiplier.or(row.facts.multiplier);
    if !snap.ticks.is_empty() {
        row.ts = jiff::Timestamp::from_second(snap.at.unix_timestamp()).ok();
    }
    row.bid = figure(snap.bid.filter(|p| *p > 0.0));
    row.ask = figure(snap.ask.filter(|p| *p > 0.0));
    row.last = figure(snap.last);
    row.volume = read::whole_count(snap.volume.and_then(px::from_f64)).ok()?;
    if let Some(g) = greeks.or(snap.greeks) {
        row.iv = figure(g.iv);
        row.delta = figure(g.delta);
        row.gamma = figure(g.gamma);
        row.theta = figure(g.theta);
        row.vega = figure(g.vega);
    }
    Some(row)
}

/// `underlying`'s chain inside `window` off `tws`, each root's frame in turn
/// (`SPX` and `SPXW`, else the one the window names; undated, the listing
/// alone on `strikes=0`), then what no answer states: the roots IB does not
/// list, a `warnings` line while another is asked, and the instant the last
/// call answered.
async fn chain_read(
    tws: &dyn Tws,
    underlying: &str,
    window: &ChainWindow,
) -> Result<Raw, IbkrError> {
    let chain_ask = &ChainAsk {
        expiry_from: Some(window.from),
        expiry_to: (window.to != jiff::civil::Date::MAX).then_some(window.to),
        right: window.right,
        strikes: Some(window.strikes.unwrap_or(usize::MAX)),
        ..ChainAsk::default()
    };
    let roots = window
        .root
        .clone()
        .map_or_else(|| roots_of(underlying), |root| vec![root]);
    let unlisted = |e: &IbkrError| matches!(e, IbkrError::NotFound(_));
    let snapshots = window.strikes != Some(0);
    let (parts, warnings) = by_root(&roots, unlisted, |root| async move {
        raw::chain_root_raw(tws, &root, chain_ask, snapshots).await
    })
    .await?;
    let mut answer = Raw {
        format: raw::CHAINS_FORMAT,
        request: Vec::new(),
        pages: Vec::new(),
    };
    for part in parts {
        answer.request.extend(part.request);
        answer.pages.extend(part.pages);
    }
    let answered_us = taji_plugin::clock::now().as_microsecond();
    let told = json!({"chain_read": {"warnings": warnings, "answered_us": answered_us}});
    answer.pages.push(Bytes::from(told.to_string()));
    Ok(answer)
}

/// The chain [`chain_read`]'s `pages` answer, windowed at `at_utc` and stamped
/// when its last call answered, so nothing reads it knowable before it was; a
/// dated future's classes are its own body.
///
/// # Errors
/// A body without its `chain_read`, or a page that is no frame.
fn chain_answer(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    if ask.class == InstrumentClass::FutureOption {
        let frame: raw::FopFrame = raw::frame(pages).map_err(|e| e.to_string())?;
        let future = ask.asked.as_ref().ok_or("a symbol is required")?;
        return Ok(fop_chain_body(&data::FopChain {
            underlying: future.key(),
            conid: frame.future.contract_id,
            price_magnifier: frame.price_magnifier,
            rows: data::fop_rows(&frame.classes),
        }));
    }
    let words = |e: VendorError| e.to_string();
    let (underlying, _) = read::underlying(ask).map_err(words)?;
    let window = read::chain_window(ask, at_utc).map_err(words)?;
    let documents: Vec<Value> = pages
        .iter()
        .flat_map(|body| serde_json::Deserializer::from_slice(body).into_iter::<Value>())
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let Some((told, frames)) = documents.split_last() else {
        return Err("no chain_read in the answer".into());
    };
    let told = told
        .get("chain_read")
        .ok_or("no chain_read in the answer")?;
    let answered_us = told["answered_us"]
        .as_i64()
        .ok_or("no answered_us in the answer")?;
    let mut warnings: Vec<String> =
        serde_json::from_value(told["warnings"].clone()).map_err(|e| e.to_string())?;
    let chains: Vec<raw::ChainFrame> = frames
        .iter()
        .map(|frame| serde_json::from_value(frame.clone()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let mut body = if window.strikes == Some(0) {
        let listed = chains
            .iter()
            .flat_map(|chain| {
                let root = &chain.trading_class;
                chain
                    .expirations
                    .iter()
                    .filter_map(|d| d.parse().ok())
                    .map(|d| Expiry::listed(d, root.clone(), window.today))
            })
            .collect();
        listing_body(
            &underlying,
            crate::provider(),
            None,
            listed,
            &window,
            warnings,
        )
    } else {
        let unsnapshotted = Snapshot::default();
        let rows = chains
            .iter()
            .flat_map(|chain| {
                let multiplier = chain.multiplier.parse().ok();
                let (symbol, unsnapshotted) = (&underlying, &unsnapshotted);
                chain.contracts.iter().filter_map(move |c| {
                    let listed = ChainRow::listing(symbol, &crate::contract::occ_of(&c.contract)?)?;
                    let snap = c.snapshot.as_ref().unwrap_or(unsnapshotted);
                    let greeks = snap.greeks.filter(Greeks::any).or(c.computed);
                    contract_row(listed, snap, greeks, multiplier)
                })
            })
            .collect();
        let spot = chains
            .iter()
            .find_map(|chain| {
                let under = chain.last.as_ref()?;
                under.last.or_else(|| data::mid(under))
            })
            .and_then(px::from_f64);
        let mut refused: Vec<i32> = chains
            .iter()
            .flat_map(|chain| &chain.contracts)
            .filter_map(|c| c.snapshot.as_ref())
            .filter_map(|snap| snap.refused.filter(|_| snap.ticks.is_empty()))
            .collect();
        refused.sort_unstable();
        refused.dedup();
        warnings.extend(refusals(&refused));
        chain_body(
            &underlying,
            crate::provider(),
            spot,
            rows,
            &window,
            warnings,
        )
    };
    body["ts"] = json!(jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?);
    Ok(body)
}

/// `read` of each of `roots` in turn; a root's error `unlisted` admits is a
/// `warnings` line while more than one root is asked, else the refusal.
async fn by_root<T, F: Future<Output = Result<T, IbkrError>>>(
    roots: &[String],
    unlisted: impl Fn(&IbkrError) -> bool,
    read: impl Fn(String) -> F,
) -> Result<(Vec<T>, Vec<String>), IbkrError> {
    let (mut answered, mut warnings) = (Vec::new(), Vec::new());
    for root in roots {
        match read(root.clone()).await {
            Ok(one) => answered.push(one),
            Err(e) if roots.len() > 1 && unlisted(&e) => warnings.push(format!("ibkr {root}: {e}")),
            Err(e) => return Err(e),
        }
    }
    Ok((answered, warnings))
}

/// The codes IB refused contract snapshots with, one line, else none: a
/// refused contract is a listing.
fn refusals(codes: &[i32]) -> Vec<String> {
    if codes.is_empty() {
        return Vec::new();
    }
    let codes: Vec<String> = codes.iter().map(ToString::to_string).collect();
    vec![format!("ibkr refused snapshots with {}", codes.join(", "))]
}

/// A dated future's chain: each listed (trading class, exchange, expiry), its
/// multiplier per 1.0 of the quoted price and its strikes; no contract is
/// snapshotted.
fn fop_chain_body(chain: &data::FopChain) -> Value {
    let magnifier = chain.price_magnifier.map(Magnifier::new);
    let rows: Vec<Value> = chain
        .rows
        .iter()
        .map(|r| {
            json!({
                "trading_class": r.trading_class,
                "exchange": r.exchange,
                "expiry": r.expiry.to_string(),
                "multiplier": magnifier.and_then(|m| m.multiplier(&r.multiplier)),
                "strikes": r.strikes,
            })
        })
        .collect();
    json!({
        "underlying": chain.underlying,
        "conid": chain.conid,
        "count": rows.len(),
        "rows": rows,
    })
}

/// Rows a side of the book asks.
pub const BOOK_ROWS: i32 = 10;

/// IB takes one tick-by-tick request per instrument per 15 s.
const TICK_BY_TICK_GAP: std::time::Duration = std::time::Duration::from_secs(15);

/// When each symbol's tick-by-tick request last left.
static TICK_BY_TICK: Mutex<BTreeMap<String, tokio::time::Instant>> = Mutex::new(BTreeMap::new());

/// One live product off the hub's session, dialled in the task: the quotes
/// folded to one row per change, each print, the book per update; on an
/// option, its quotes or a chain's. The stream's end is `Lapsed` in IB's
/// words (a 1101 among them, [`unless_lost`]), `PlanRefused` for a no-data
/// code (`probe::REFUSED`), or `Refused` for a chain the ask cannot have
/// (counting it asks IB, so it is known only in the task).
pub fn open_ticks(
    ibkr: &Ibkr,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    if !live_served(ask.class, ask.product) {
        return Err(VendorError::NoSource(ask.product.wire().to_string()));
    }
    if matches!(ask.asked, Subject::Continuous { .. }) {
        return Err(VendorError::NoContinuous(crate::NO_CONTINUOUS.into()));
    }
    let dial = ibkr.dial(cx)?;
    let (ask, cx) = (ask.clone(), cx.clone());
    Ok(cx.clone().spawn(async move {
        let _ = tx.send(live(&dial, &ask, &cx, &tx).await);
    }))
}

/// Whether `class`'s `product` streams here at all (real-time tick-by-tick
/// and depth take no OPT).
fn live_served(class: InstrumentClass, product: DataProduct) -> bool {
    // Live bars ride `realtime_bars`, never `open_ticks`.
    product != DataProduct::Bars && READS.contains(&(class, product, Span::Live))
}

/// `ask`'s rows onto `tx` until its stream ends, and the event that ends it.
pub async fn live(dial: &Dial, ask: &TickAsk, cx: &Cx, tx: &TickTx) -> TickEvent {
    let tws = match dial(ask.class).await {
        Ok(tws) => tws,
        Err(e) => return ending(e),
    };
    // The dial may have just learned the plan.
    if let Some(why) = cx.why_not(ask.class, ask.product, Span::Live) {
        return TickEvent::PlanRefused(format!("ibkr {why}"));
    }
    let stream = async {
        match ask.product {
            DataProduct::Chains => chain_live(tws.as_ref(), ask, cx, tx).await,
            DataProduct::Status => status_live(&tws, &ask.asked, tx).await,
            _ => one_live(tws.as_ref(), ask, tx).await,
        }
    };
    unless_lost(tws.notice_stream().ok(), stream).await
}

/// One symbol's quotes, prints, book or imbalance onto `tx`, and the event
/// that ended them.
pub async fn one_live(tws: &dyn Tws, ask: &TickAsk, tx: &TickTx) -> TickEvent {
    let (product, class, symbol) = (ask.product, ask.class, &ask.asked.key());
    let contract = match crate::contract::listed_contract(tws, &ask.asked).await {
        Ok(contract) => contract,
        Err(e) => return ending(e),
    };
    let ended = match product {
        DataProduct::Quotes => match tws.market_data_stream(contract, &[]).await {
            Ok(frames) => quotes(tws, symbol, class, frames, tx).await,
            Err(e) => Some(ending(e)),
        },
        DataProduct::Imbalance => match tws.market_data_stream(contract, &["225"]).await {
            Ok(frames) => {
                let of = (symbol.as_str(), product);
                generic_rows(frames, tx, &[34, 35, 36, 61], imbalance_row, of).await
            }
            Err(e) => Some(ending(e)),
        },
        DataProduct::Trades => match paced(symbol) {
            Err(refused) => Some(TickEvent::Lapsed(refused.to_string())),
            Ok(()) => match tws.tick_by_tick_last(contract).await {
                Ok(frames) => prints((symbol, class), frames, tx).await,
                Err(e) => Some(ending(e)),
            },
        },
        _ => match tws.market_depth(contract, BOOK_ROWS).await {
            Ok(frames) => book(symbol, frames, tx).await,
            Err(e) => Some(ending(e)),
        },
    };
    ended.unwrap_or_else(gateway_ended)
}

/// Halt status off the default ticks' 49/90, and the event that ended it.
async fn status_live(tws: &std::sync::Arc<dyn Tws>, item: &Subject, tx: &TickTx) -> TickEvent {
    let symbol = &item.key();
    let ended = match crate::contract::listed_contract(tws.as_ref(), item).await {
        Ok(contract) => match tws.market_data_stream(contract, &[]).await {
            Ok(frames) => {
                let of = (symbol.as_str(), DataProduct::Status);
                generic_rows(frames, tx, &[49, 90], status_row, of).await
            }
            Err(e) => Some(ending(e)),
        },
        Err(e) => Some(ending(e)),
    };
    ended.unwrap_or_else(gateway_ended)
}

/// A tick-by-tick request on `symbol` may leave now, or is refused naming
/// when the last one's 15 s ends.
fn paced(symbol: &str) -> Result<(), BrokerageError> {
    let mut last = TICK_BY_TICK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = tokio::time::Instant::now();
    if let Some(sent) = last.get(symbol) {
        let frees = (*sent + TICK_BY_TICK_GAP).saturating_duration_since(now);
        if !frees.is_zero() {
            return Err(BrokerageError::RateLimited {
                retry_after_ms: u64::try_from(frees.as_millis()).unwrap_or(u64::MAX),
            });
        }
    }
    last.insert(symbol.to_string(), now);
    Ok(())
}

/// A no-data notice's end: the plan's refusal in IB's words.
fn said(n: &crate::ibapi::notices::Notice) -> TickEvent {
    TickEvent::PlanRefused(format!("{}: {}", n.code, n.message))
}

/// IB's error as a stream's end: a `REFUSED` code is the plan's refusal.
fn ending(e: IbkrError) -> TickEvent {
    match e {
        IbkrError::Notice { code, message } if REFUSED.contains(&code) => {
            TickEvent::PlanRefused(format!("{code}: {message}"))
        }
        e => TickEvent::Lapsed(e.to_string()),
    }
}

fn gateway_ended() -> TickEvent {
    TickEvent::Lapsed("the Gateway ended the stream".into())
}

/// `stream`'s end, unless `notices` first says IB lost the Gateway's market
/// data ([`crate::exec::data_lost`]): the stream, and its request, end then in
/// IB's words, for the hub's reopen to subscribe again.
async fn unless_lost(
    notices: Option<tokio::sync::mpsc::UnboundedReceiver<crate::ibapi::notices::Notice>>,
    stream: impl Future<Output = TickEvent>,
) -> TickEvent {
    let lost = async move {
        if let Some(mut notices) = notices {
            while let Some(n) = notices.recv().await {
                if crate::exec::data_lost(n.code) {
                    return TickEvent::Lapsed(format!("{}: {}", n.code, n.message));
                }
            }
        }
        std::future::pending().await
    };
    tokio::select! {
        ended = stream => ended,
        lost = lost => lost,
    }
}

/// One `row` per change of any of `ids`, stamped at receipt, built off every
/// tick held, as `of`'s [`live_frame`]; a delayed advisory is read past,
/// another no-data notice ends the stream.
async fn generic_rows(
    mut frames: Frames<TickTypes>,
    tx: &TickTx,
    ids: &[i32],
    row: fn(&Generic, i64) -> Value,
    (symbol, product): (&str, DataProduct),
) -> Option<TickEvent> {
    let mut held = Generic::default();
    loop {
        match frames.recv().await? {
            Err(e) => return Some(ending(e)),
            Ok(SubscriptionItem::Notice(n))
                if REFUSED.contains(&n.code) && !n.is_data_advisory() =>
            {
                return Some(said(&n));
            }
            Ok(SubscriptionItem::Notice(n)) => log::debug!("ibkr ticks: {n}"),
            Ok(SubscriptionItem::Gap(gap)) => log::debug!("ibkr ticks: {gap:?}"),
            Ok(SubscriptionItem::Data(tick)) => {
                let values =
                    |held: &Generic| ids.iter().map(|id| held.get(*id)).collect::<Vec<_>>();
                let before = values(&held);
                held.apply(tick);
                if values(&held) != before {
                    let now = taji_plugin::clock::now().as_second();
                    if let Some(event) = live_frame(product, symbol, row(&held, now), now) {
                        tx.send(event).ok()?;
                    }
                }
            }
        }
    }
}

/// The quote as a [`quote_row`] of the point row, one per change (a new
/// exchange letter is one), its exchanges named off `tws` once per alphabet
/// the stream names, a failed read held as no name for it. `None` when the
/// stream closed without a word, or no consumer is left.
async fn quotes(
    tws: &dyn Tws,
    symbol: &str,
    class: InstrumentClass,
    mut frames: Frames<TickTypes>,
    tx: &TickTx,
) -> Option<TickEvent> {
    let mut snap = Snapshot::default();
    let mut named: Option<(String, Names)> = None;
    let mut sent = None;
    loop {
        match fold(symbol, &mut snap, frames.recv().await?) {
            Err(why) => return Some(*why),
            Ok(true) => {
                if let Some(bbo) = &snap.bbo
                    && named.as_ref().is_none_or(|(held, _)| held != bbo)
                {
                    let names = data::names_of(tws, &snap).await.unwrap_or_default();
                    named = Some((bbo.clone(), names));
                }
                let names = named.as_ref().map(|(_, names)| names);
                if let Ok(row) = point(symbol, &snap, class, names) {
                    let pair = quote_row(symbol, class, &row, now_ns());
                    for event in ticks::events(ticks::fresh(pair, &mut sent)) {
                        tx.send(event).ok()?;
                    }
                }
            }
            Ok(false) => {}
        }
    }
}

/// One quote frame into `snap`: `Ok(true)` when it changed, `Err` the event
/// that ends the stream. A notice is read past: the delayed ticks follow a
/// delayed advisory.
fn fold(
    symbol: &str,
    snap: &mut Snapshot,
    frame: crate::Frame<TickTypes>,
) -> Result<bool, Box<TickEvent>> {
    match frame {
        Err(e) => Err(Box::new(ending(e))),
        Ok(SubscriptionItem::Notice(n)) => {
            if n.is_data_advisory() {
                snap.refused = Some(n.code);
            }
            log::debug!("ibkr {symbol} quotes: {n}");
            Ok(false)
        }
        Ok(SubscriptionItem::Gap(gap)) => {
            log::debug!("ibkr {symbol} quotes: {gap:?}");
            Ok(false)
        }
        Ok(SubscriptionItem::Data(tick)) => {
            let changed = snap.apply(tick);
            if changed {
                snap.at = time::OffsetDateTime::from(taji_plugin::clock::system_now());
            }
            Ok(changed)
        }
    }
}

/// A [`point`] row as `symbol`'s pair taken at `now`: the last trade at IB's
/// last-trade time; the book unstamped, since IB states no quote time (the
/// row's `at_utc` is when a tick arrived), `halted` off IB's halt code. The
/// row's exchanges, volume and model are not carried.
pub fn quote_row(symbol: &str, class: InstrumentClass, point: &Value, now: i64) -> Pair {
    let (last, book) = (&point["latest_trade"], &point["latest_quote"]);
    let num = px::from_json;
    let (of, delayed) = ((symbol, class, crate::provider()), point["delayed"] == true);
    let quote = book.is_object().then(|| {
        let sides = [
            num(&book["bid"]),
            num(&book["ask"]),
            num(&book["bid_size"]),
            num(&book["ask_size"]),
        ];
        ticks::quote_tick(of, sides, (None, now), Some(delayed)).map(|quote| QuoteTick {
            halted: point["halted"].as_bool(),
            ..quote
        })
    });
    let trade = num(&last["price"]).and_then(|price| {
        let times = (last["at_utc"].as_i64().map(|s| s * 1_000_000_000), now);
        ticks::trade_tick(of, (price, num(&last["size"])), times, Some(delayed))
    });
    (quote.flatten(), trade)
}

/// A live chain: `ask`'s contracts on every root of its underlying chosen
/// as the history read chooses them, one quote stream each held for the
/// stream's life, each change one `ChainRow` (a dated future's chain streams
/// its options, [`live_contracts`]). No contract inside the filter,
/// more than [`CHAIN_LINES`], or a root or expiry IB does not list (on every
/// root asked) is `Refused` before any stream opens; a refusal on any
/// contract ends the chain.
pub async fn chain_live(tws: &dyn Tws, ask: &TickAsk, cx: &Cx, tx: &TickTx) -> TickEvent {
    let refused = |status, why| TickEvent::Refused { status, why };
    let underlying = &bare_underlying(&ask.asked.key());
    let chain_ask = &ChainAsk {
        expiry: ask.expiry,
        right: ask.right,
        strike_min: ask.strike_min,
        strike_max: ask.strike_max,
        ..ChainAsk::default()
    };
    let (contracts, unread) = match live_contracts(tws, ask, underlying, chain_ask).await {
        Ok(read) => read,
        Err(e @ (IbkrError::NotFound(_) | IbkrError::Invalid(_))) => {
            return refused(404, format!("ibkr: {e}"));
        }
        Err(e) => return ending(e),
    };
    let lines = contracts.len();
    if lines == 0 {
        let expiry = ask.expiry.map(|d| d.to_string()).unwrap_or_default();
        let symbol = underlying;
        let mut why = format!("ibkr: no contract of {symbol} {expiry} inside the filter");
        for line in unread {
            why.push_str("; ");
            why.push_str(&line);
        }
        return refused(400, why);
    }
    if lines > CHAIN_LINES {
        return refused(
            400,
            format!(
                "ibkr: live chain of {lines} contracts over the {CHAIN_LINES}-line budget; \
                 narrow right, strike_min/strike_max"
            ),
        );
    }
    let (mut held, mut rxs) = (Vec::with_capacity(lines), Vec::with_capacity(lines));
    for (i, (row, contract)) in contracts.into_iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(OPEN_GAP).await;
        }
        match tws.market_data_stream(contract, &[]).await {
            Ok(mut frames) => {
                held.push((row, Snapshot::default()));
                rxs.push((
                    i,
                    futures_util::stream::poll_fn(move |task| frames.poll_recv(task)),
                ));
            }
            Err(e) => return ending(e),
        }
    }
    ticks::chain_relay(cx, tx, held, rxs, |(listed, snap), frame, _| {
        let changed = fold(&listed.contract, snap, frame)?;
        let model = snap.greeks.filter(Greeks::any);
        Ok(changed
            .then(|| contract_row(listed.clone(), snap, model, None))
            .flatten())
    })
    .await
    .unwrap_or_else(gateway_ended)
}

/// What a live chain streams: each contract beside its listing row, and the
/// roots IB did not list while another was asked. An option's are as the
/// history read chooses them, every root of its underlying; a dated future's
/// the options of its listed classes ([`data::future_option_contracts`]).
async fn live_contracts(
    tws: &dyn Tws,
    ask: &TickAsk,
    underlying: &str,
    chain_ask: &ChainAsk,
) -> Result<(Vec<(ChainRow, Contract)>, Vec<String>), IbkrError> {
    if ask.class == InstrumentClass::FutureOption {
        let (listed, magnifier) = data::future_option_contracts(tws, &ask.asked, chain_ask).await?;
        let rows = listed
            .into_iter()
            .filter_map(|c| {
                let strike = px::from_f64(c.strike)?;
                let class = c.contract.trading_class.clone();
                let mut row = ChainRow::new(c.occ, underlying, class, c.expiry, strike, c.right);
                row.facts.multiplier = magnifier.multiplier(&multiplier_text(&c.contract));
                Some((row, c.contract))
            })
            .collect();
        return Ok((rows, Vec::new()));
    }
    let unlisted = |e: &IbkrError| matches!(e, IbkrError::NotFound(_) | IbkrError::Invalid(_));
    let roots = roots_of(underlying);
    let (chains, unread) = by_root(&roots, unlisted, |root| async move {
        data::chain_contracts(tws, &root, chain_ask).await
    })
    .await?;
    let rows = chains
        .into_iter()
        .flat_map(|c| c.contracts)
        .filter_map(|c| Some((ChainRow::listing(underlying, &c.occ)?, c.contract)))
        .collect();
    Ok((rows, unread))
}

/// Each print of `(symbol, class)`; a no-subscription notice ends the stream.
async fn prints(
    (symbol, class): (&str, InstrumentClass),
    mut frames: Frames<TickLast>,
    tx: &TickTx,
) -> Option<TickEvent> {
    loop {
        match frames.recv().await? {
            Err(e) => return Some(ending(e)),
            Ok(SubscriptionItem::Notice(n)) if REFUSED.contains(&n.code) => return Some(said(&n)),
            Ok(SubscriptionItem::Notice(n)) => log::debug!("ibkr prints: {n}"),
            Ok(SubscriptionItem::Gap(gap)) => log::debug!("ibkr prints: {gap:?}"),
            Ok(SubscriptionItem::Data(trade)) => {
                if let Some(print) = print((symbol, class), &trade, now_ns()) {
                    tx.send(TickEvent::Trade(print)).ok()?;
                }
            }
        }
    }
}

/// One tick-by-tick `Last` print of `(symbol, class)` at IB's own time, taken at
/// `ts_init`. Sets the last unless IB flags `unreported` or sends a zero-price
/// halted/unhalted marker (`https://www.interactivebrokers.com/docs/tws-api/ref/tick-attrib-last`
/// and `https://www.interactivebrokers.com/docs/tws-api/doc/md/live-ticks`, fetched 2026-12-02).
fn print(
    (symbol, class): (&str, InstrumentClass),
    trade: &TickLast,
    ts_init: i64,
) -> Option<TradeTick> {
    let row = json!({
        "price": trade.price,
        "size": trade.size,
        "exchange": trade.exchange,
        "conditions": trade.special_conditions,
    });
    let print = ticks::print(
        &row,
        (symbol, class, crate::provider()),
        ("price", "size", "conditions"),
        (Some(trade.time.unix_timestamp() * 1_000_000_000), ts_init),
    )?;
    Some(TradeTick {
        last_eligible: Some(!trade.attributes.unreported && trade.price != 0.0),
        ..print
    })
}

/// `symbol`'s book, one frame per update; 317 clears it, a no-subscription
/// notice ends the stream.
async fn book(symbol: &str, mut frames: Frames<MarketDepths>, tx: &TickTx) -> Option<TickEvent> {
    let mut book = Book::default();
    loop {
        match frames.recv().await? {
            Err(e) => return Some(ending(e)),
            Ok(SubscriptionItem::Data(MarketDepths::Reset)) => book = Book::default(),
            Ok(SubscriptionItem::Notice(n)) if REFUSED.contains(&n.code) => return Some(said(&n)),
            Ok(SubscriptionItem::Notice(n)) => log::debug!("ibkr book: {n}"),
            Ok(SubscriptionItem::Gap(gap)) => log::debug!("ibkr book: {gap:?}"),
            Ok(SubscriptionItem::Data(update)) => {
                book.apply(&update);
                let now = taji_plugin::clock::now().as_second();
                if let Some(event) = live_frame(DataProduct::Depth, symbol, book.row(now), now) {
                    tx.send(event).ok()?;
                }
            }
        }
    }
}

/// `row`, a live frame of `symbol` taken at `now` (UTC seconds), as
/// `product`'s frame through the mapper its get reads with.
fn live_frame(product: DataProduct, symbol: &str, mut row: Value, now: i64) -> Option<TickEvent> {
    row["symbol"] = symbol.into();
    match product {
        DataProduct::Status => ticks::batched(
            "ibkr status",
            reference::status::to_batch(&status_rows(&row, now)),
        ),
        DataProduct::Imbalance => ticks::batched(
            "ibkr imbalance",
            reference::imbalance::to_batch(&imbalance_rows(&row, now)),
        ),
        DataProduct::Depth => ticks::batched(
            "ibkr book",
            reference::depth::to_batch(&depth_rows(&row, now)),
        ),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Level {
    price: f64,
    size: f64,
    /// The exchange on smart depth, else the market maker; `None` on an L1
    /// depth row.
    mm: Option<String>,
}

/// IB's book, each side kept by row: an update inserts, replaces or deletes
/// the row at its position.
#[derive(Debug, Default)]
struct Book {
    bids: Vec<Level>,
    asks: Vec<Level>,
}

impl Book {
    fn apply(&mut self, update: &MarketDepths) {
        let (position, operation, side, level) = match update {
            MarketDepths::MarketDepth(d) => (
                d.position,
                d.operation,
                d.side,
                Level {
                    price: d.price,
                    size: d.size,
                    mm: None,
                },
            ),
            MarketDepths::MarketDepthL2(d) => (
                d.position,
                d.operation,
                d.side,
                Level {
                    price: d.price,
                    size: d.size,
                    mm: Some(d.market_maker.clone()),
                },
            ),
            MarketDepths::Reset => {
                *self = Self::default();
                return;
            }
            // A CFD's request moved to its underlying: no row of this book.
            MarketDepths::Reroute(_) => return,
        };
        let rows = if i32::from(side) == 1 {
            &mut self.bids
        } else {
            &mut self.asks
        };
        let at = usize::try_from(position).unwrap_or_default();
        match i32::from(operation) {
            0 => rows.insert(at.min(rows.len()), level),
            1 => match rows.get_mut(at) {
                Some(row) => *row = level,
                None => rows.push(level),
            },
            2 if at < rows.len() => {
                rows.remove(at);
            }
            _ => {}
        }
    }

    fn row(&self, ts_utc: i64) -> Value {
        let side = |rows: &[Level]| {
            rows.iter()
                .map(|l| json!({"price": l.price, "size": l.size, "mm": l.mm}))
                .collect::<Vec<_>>()
        };
        json!({"ts_utc": ts_utc, "bids": side(&self.bids), "asks": side(&self.asks)})
    }
}

/// IB stamps a historical tick by the second: its instant in ns, `None` past
/// `i64`.
fn stamp_ns(secs: i64) -> Option<i64> {
    secs.checked_mul(1_000_000_000)
}

/// A historical tick's size; ibapi reads an unset size as 0, so 0 is none.
fn stated_size(size: f64) -> Option<rust_decimal::Decimal> {
    (size != 0.0).then(|| px::from_json(&size.into())).flatten()
}

/// A historical bid/ask as its quote at its second.
fn quote_at(of: ticks::Of<'_>, tick: &TickBidAsk) -> Option<QuoteTick> {
    let ns = stamp_ns(tick.time.unix_timestamp())?;
    let dec = |v: f64| px::from_json(&v.into());
    ticks::quote_tick(
        of,
        [
            dec(tick.price_bid),
            dec(tick.price_ask),
            stated_size(tick.size_bid),
            stated_size(tick.size_ask),
        ],
        (Some(ns), ns),
        None,
    )
}

/// A historical print as its trade at its second; IB's exchange is a venue
/// name, not a MIC, so it is not served.
fn print_at(of: ticks::Of<'_>, tick: &TickLast) -> Option<TradeTick> {
    let ns = stamp_ns(tick.time.unix_timestamp())?;
    let size = stated_size(tick.size);
    let mut trade = ticks::trade_tick(
        of,
        (px::from_json(&tick.price.into())?, size),
        (Some(ns), ns),
        None,
    )?;
    trade.conditions = ticks::conditions(&tick.special_conditions.clone().into());
    Some(trade)
}

/// Open interest as one statistics row, none where IB sent none.
fn open_interest(symbol: &str, oi: Option<f64>, now: i64) -> Vec<Value> {
    // `stat_type` is a word here; Databento's rows carry dbn's number.
    oi.map(|quantity| {
        json!({
            "ts_utc": now,
            "symbol": symbol,
            "stat_type": "open_interest",
            "quantity": quantity,
        })
    })
    .into_iter()
    .collect()
}

/// A root's listed futures, nearest first, each spelled as Taji spells it.
fn future_rows(listed: &[ContractDetails], limit: usize) -> Vec<Value> {
    listed
        .iter()
        .take(limit)
        .map(|d| {
            let c = &d.contract;
            json!({
                "symbol": crate::contract::spell(c),
                "class": InstrumentClass::Future.wire(),
                "conid": c.contract_id,
                "expiry": data::future_expiry(d).map(|e| e.to_string()),
                "contract_month": expiry_text(d.contract_month.as_ref()),
                "exchange": c.exchange.as_str(),
                "multiplier": Magnifier::of(d).multiplier(&multiplier_text(c)),
                "trading_class": c.trading_class,
                "name": d.long_name,
            })
        })
        .collect()
}

/// The first `limit` USD contracts of `class`'s type IB matched, in IB's
/// order, in Taji's spelling: stocks, on `option` those IB lists options on,
/// pairs or indexes.
fn found_rows(found: &[ContractDescription], limit: usize, class: InstrumentClass) -> Vec<Value> {
    let kind = match class {
        InstrumentClass::Crypto => SecurityType::Crypto,
        InstrumentClass::Index => SecurityType::Index,
        _ => SecurityType::Stock,
    };
    let kind = Some(kind);
    found
        .iter()
        .filter(|d| d.contract.security_type == kind && d.contract.currency.as_str() == "USD")
        .filter(|d| {
            class != InstrumentClass::Option
                || d.derivative_security_types.contains(&SecurityType::Option)
        })
        .take(limit)
        .map(|d| {
            let exchange = if kind == Some(SecurityType::Crypto) {
                d.contract.exchange.as_str()
            } else {
                d.contract.primary_exchange.as_str()
            };
            json!({
                "symbol": crate::contract::taji_symbol(&d.contract),
                "name": d.contract.description,
                "exchange": exchange,
                "class": class.wire(),
                "conid": d.contract.contract_id,
                "derivative_security_types": d.derivative_security_types,
            })
        })
        .collect()
}

/// The listing in the instrument keys, its prices as quoted ([`Magnifier`]): its
/// `facts` the contract's `multiplier`, its market rule's ladder (else `minTick`
/// alone) and its size grid; shortability off tick 46 (IB: above 2.5 easy to
/// borrow, 1.5–2.5 shortable with a locate, below 1.5 not; S,
/// ibkrcampus.com/campus/ibkr-api-page/twsapi-doc/#available-tick-types).
fn instrument(
    symbol: &str,
    details: &ContractDetails,
    rule: Option<&MarketRule>,
    ticks: &Generic,
    now: i64,
) -> Value {
    let c = &as_quoted(details);
    let magnifier = Magnifier::of(details);
    let shortable = level(ticks, 46);
    let tick = |x: f64| magnifier.price(x).filter(|d| !d.is_zero());
    let size = |x: f64| px::from_f64(x).filter(|d| !d.is_zero());
    let ladder = rule
        .map(|rule| {
            facts::Ticks(
                rule.price_increments
                    .iter()
                    .filter_map(|band| {
                        Some(facts::Rung {
                            from: magnifier.price(band.low_edge)?,
                            increment: tick(band.increment)?,
                        })
                    })
                    .collect(),
            )
        })
        .filter(|ladder| ladder.0.first().is_some_and(|rung| rung.from.is_zero()));
    let stated = facts::Facts {
        multiplier: magnifier.multiplier(&multiplier_text(c)),
        ticks: ladder.or_else(|| tick(details.min_tick).map(facts::Ticks::one)),
        qty_step: details.size_increment.and_then(size),
        // An index trades nowhere.
        min_qty: details
            .min_size
            .filter(|_| c.security_type != Some(SecurityType::Index))
            .and_then(size),
        ..facts::Facts::default()
    };
    let mut row = json!({
        "ts_utc": now,
        "symbol": symbol,
        "facts": stated,
        "tick_size": tick(details.min_tick),
        "expiry": (c.security_type != Some(SecurityType::Stock))
            .then(|| data::future_expiry(details).map(|e| e.to_string()))
            .flatten(),
        "contract_month": expiry_text(details.contract_month.as_ref()),
        "trading_class": c.trading_class,
        "exchange": c.exchange.as_str(),
        "max_qty": null,
        "min_notional": null,
        "tradable": null,
        "halted": halt_code(ticks).map(|code| code > 0),
        "shortable": shortable.map(|v| v >= 1.5),
        "easy_to_borrow": shortable.map(|v| v > 2.5),
        "shortable_shares": level(ticks, 89),
        "fractionable": null,
        "conid": details.contract.contract_id,
        "valid_exchanges": details.valid_exchanges,
        "trading_hours": details.trading_hours,
        "liquid_hours": details.liquid_hours,
        "time_zone": details.time_zone_id,
        "raw": serde_json::to_value(details).unwrap_or(Value::Null),
    });
    // IB answers a CONTFUT with the contract it rolls to: its local symbol
    // and dates.
    if c.security_type == Some(SecurityType::ContinuousFuture) {
        let front = crate::contract::spell(&Contract {
            security_type: Some(SecurityType::Future),
            ..c.clone()
        });
        row["trades_as"] = Subject::of_row(InstrumentClass::Future, &front)
            .map_or(Value::Null, |item| item.to_string().into());
        row["until"] = row["expiry"].clone();
    }
    if matches!(
        c.security_type,
        Some(SecurityType::Option | SecurityType::FuturesOption)
    ) {
        let fields = [
            ("under_conid", json!(details.underlying_contract_id)),
            (
                "expiry",
                json!(crate::contract::expiry_of(c).map(|d| d.to_string())),
            ),
            ("strike", json!(c.strike.unwrap_or_default())),
            (
                "right",
                json!(c.right.map(crate::contract::right_of).map(|r| match r {
                    OptionRight::Call => "call",
                    OptionRight::Put => "put",
                })),
            ),
        ];
        for (key, value) in fields {
            row[key] = value;
        }
    }
    row
}

/// A dividend's ex-date as its New York midnight, as `alpaca::day_ny` stamps one.
fn day_ny(date: &str) -> Option<i64> {
    let date: jiff::civil::Date = date.parse().ok()?;
    let midnight = date.in_tz("America/New_York").ok()?;
    Some(midnight.timestamp().as_second())
}

// A row IB stamps no instant on is knowable when Taji first saw it; news is
// knowable at its headline's time, the next dividend never after its ex date.

/// The `rows` of a read's body.
fn rows_of(raw: &Value) -> impl Iterator<Item = &Value> {
    raw["rows"].as_array().into_iter().flatten()
}

fn symbol_of(row: &Value) -> Option<String> {
    read::text(&row["symbol"])
}

fn date_of(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.parse().ok()
}

/// An equity's kind IB's `stock_type` names, else its class's.
fn stock_kind(class: InstrumentClass, stock_type: Option<&str>) -> Option<Kind> {
    match stock_type {
        Some("COMMON") if class == InstrumentClass::Equity => Some(Kind::Stock),
        Some("ETF") if class == InstrumentClass::Equity => Some(Kind::Etf),
        _ => Kind::of_class(class),
    }
}

/// An instrument row's list of `key` spans joined by `;`.
fn joined(row: &Value, key: &str) -> Option<String> {
    let spans: Vec<&str> = row[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    (!spans.is_empty()).then(|| spans.join(";"))
}

/// The class an IB `security_type` names; `None` for one Taji has none for.
// ibapi 6 writes IB's code (`STK`); a row kept before it, the variant name.
fn security_class(security_type: &str) -> Option<InstrumentClass> {
    Some(match security_type {
        "STK" | "Stock" => InstrumentClass::Equity,
        "OPT" | "Option" => InstrumentClass::Option,
        "FUT" | "Future" => InstrumentClass::Future,
        "FOP" | "FuturesOption" => InstrumentClass::FutureOption,
        "IND" | "Index" => InstrumentClass::Index,
        "CRYPTO" | "Crypto" => InstrumentClass::Crypto,
        "CASH" | "ForexPair" => InstrumentClass::Forex,
        _ => return None,
    })
}

/// The class and kind words of an instrument row's `raw` contract.
fn class_kind(raw: &Value) -> (Option<InstrumentClass>, Option<String>) {
    let class = raw["contract"]["security_type"]
        .as_str()
        .and_then(security_class);
    let kind = class
        .and_then(|class| stock_kind(class, raw["stock_type"].as_str()))
        .and_then(|kind| serde_json::to_value(kind).ok())
        .and_then(|word| word.as_str().map(str::to_string));
    (class, kind)
}

/// A raw contract row's underlying symbol: ibapi 6 keys it
/// `underlying_symbol`, a row kept before it `under_symbol`.
fn underlying_of(raw: &Value) -> Option<String> {
    read::text(&raw["underlying_symbol"]).or_else(|| read::text(&raw["under_symbol"]))
}

/// The listing's venue: its primary exchange, else the exchange it was
/// asked on; SMART is IB's router, not a listing.
fn venue_of(row: &Value) -> Option<String> {
    read::text(&row["raw"]["contract"]["primary_exchange"])
        .or_else(|| read::text(&row["exchange"]))
        .filter(|venue| venue != "SMART")
}

fn ns_of(secs: i64) -> Option<i64> {
    stamp_ns(secs).filter(|ns| *ns > 0)
}

/// The body of an `instrument` read as rows. `tick_schedule` is empty where
/// one increment holds at every price; `tick_size` is IB's `minTick` as quoted.
pub(crate) fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
    rows_of(raw)
        .filter_map(|row| {
            let ladder: Vec<reference::TickRung> = row["facts"]["ticks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|rung| {
                    Some(reference::TickRung {
                        from: px::from_json(&rung["from"])?,
                        increment: px::from_json(&rung["increment"])?,
                    })
                })
                .collect();
            let tick_size = px::from_json(&row["tick_size"])
                .or_else(|| ladder.first().map(|rung| rung.increment));
            let (class, kind) = class_kind(&row["raw"]);
            Some(reference::instrument::Row {
                symbol: symbol_of(row)?,
                knowable_utc: reference::knowable(None, None, first_seen),
                class: class.map(|c| c.wire().to_string()),
                kind,
                exchange: venue_of(row),
                currency: read::text(&row["raw"]["contract"]["currency"]),
                tick_size,
                tick_schedule: if ladder.len() > 1 { ladder } else { Vec::new() },
                multiplier: px::from_json(&row["facts"]["multiplier"]),
                quantity_step: px::from_json(&row["facts"]["qty_step"]),
                min_quantity: px::from_json(&row["facts"]["min_qty"]),
                tradable: row["tradable"].as_bool(),
                shortable: row["shortable"].as_bool(),
                easy_to_borrow: row["easy_to_borrow"].as_bool(),
                fractionable: row["fractionable"].as_bool(),
                halted: row["halted"].as_bool(),
                expiry_date: date_of(&row["expiry"]),
                underlying: underlying_of(&row["raw"]),
                strike: px::from_json(&row["strike"]),
                right: read::text(&row["right"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The body of a `search` read (stocks, pairs, indexes, a future's
/// contracts) as rows.
pub(crate) fn search_rows(raw: &Value, first_seen: i64) -> Vec<reference::search::Row> {
    rows_of(raw)
        .filter_map(|row| {
            let class = read::text(&row["class"]);
            let kind = class
                .as_deref()
                .and_then(InstrumentClass::of_wire)
                .and_then(Kind::of_class)
                .and_then(|kind| serde_json::to_value(kind).ok())
                .and_then(|word| word.as_str().map(str::to_string));
            Some(reference::search::Row {
                symbol: symbol_of(row)?,
                knowable_utc: reference::knowable(None, None, first_seen),
                provider: Some(crate::provider().wire().to_string()),
                name: read::text(&row["name"]),
                class,
                kind,
                exchange: read::text(&row["exchange"]),
                expiry_date: date_of(&row["expiry"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The profile off the body of an `instrument` read: IB's `industry` is its
/// broad tier, so it is the sector, and `category` the industry. IB states no
/// key stats.
pub(crate) fn details_rows(raw: &Value, first_seen: i64) -> Vec<reference::details::Row> {
    rows_of(raw)
        .filter_map(|row| {
            let r = &row["raw"];
            let (_, kind) = class_kind(r);
            Some(reference::details::Row {
                symbol: symbol_of(row)?,
                knowable_utc: reference::knowable(None, None, first_seen),
                name: read::text(&r["long_name"]),
                kind,
                exchange: venue_of(row),
                currency: read::text(&r["contract"]["currency"]),
                sector: read::text(&r["industry"]),
                industry: read::text(&r["category"]),
                cusip: read::text(&r["cusip"]),
                session_hours: joined(row, "trading_hours"),
                session_liquid_hours: joined(row, "liquid_hours"),
                session_time_zone: read::text(&row["time_zone"]),
                expiry_date: date_of(&row["expiry"]),
                underlying: underlying_of(r),
                strike: px::from_json(&row["strike"]),
                right: read::text(&row["right"]),
                tradable: row["tradable"].as_bool(),
                shortable: row["shortable"].as_bool(),
                fractionable: row["fractionable"].as_bool(),
                ..Default::default()
            })
        })
        .collect()
}

/// The body of a `news` read as rows, each knowable at its headline's time
/// (IB states no update time).
pub(crate) fn news_rows(raw: &Value, _first_seen: i64) -> Vec<reference::news::Row> {
    rows_of(raw)
        .filter_map(|row| {
            let published = row["ts_utc"].as_i64().filter(|t| *t > 0)?;
            Some(reference::news::Row {
                id: read::text(&row["id"])?,
                symbols: row["symbols"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(read::text)
                    .collect(),
                knowable_utc: published,
                published_utc: published,
                headline: read::text(&row["headline"])?,
                summary: read::text(&row["summary"]),
                body: read::html_text(&row["content"]),
                url: read::text(&row["url"]),
                author: read::text(&row["author"]),
                source: read::text(&row["source"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The next dividend (tick 456) as a `DVCA` row. IB states no id, so it is
/// the symbol and ex date; the row is knowable when first seen, since the
/// dividend is announced before its ex date.
pub(crate) fn corporate_actions_rows(
    raw: &Value,
    first_seen: i64,
) -> Vec<reference::corporate_actions::Row> {
    rows_of(raw)
        .filter_map(|row| {
            let symbol = symbol_of(row)?;
            let ex_date = date_of(&row["ex_date"])?;
            (row["type"] == "cash_dividend").then_some(())?;
            let knowable_utc = reference::knowable(None, Some(ex_date), first_seen).min(first_seen);
            Some(reference::corporate_actions::Row {
                id: format!("ibkr:{symbol}:DVCA:{ex_date}"),
                symbol,
                knowable_utc,
                caev: Some(reference::Caev::Dvca),
                ex_date: Some(ex_date),
                amount: px::from_json(&row["rate"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The body of a `screener` scan as rows, each named off its contract's
/// `security_type`; IB's figures are none, only the hotlist. The `params` row
/// names no symbol and is dropped.
pub(crate) fn screener_rows(raw: &Value, first_seen: i64) -> Vec<reference::screener::Row> {
    rows_of(raw)
        .filter_map(|row| {
            let symbol = symbol_of(row)?;
            Some(reference::screener::Row {
                rank: row["rank"].as_i64()?,
                item: row["security_type"]
                    .as_str()
                    .map(|word| stated_item(security_class(word), word, &symbol))
                    .unwrap_or_default(),
                symbol,
                knowable_utc: reference::knowable(None, None, first_seen),
                list: read::text(&row["list"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The body of a `statistics` read: the `stats` row's 52-week extremes,
/// historical and implied volatility, the underlying's option open interest and
/// volume (ticks 27 to 30), a future's open interest, and the
/// `hv`/`iv`/`fee_rate` daily series (their close). A now row is initiated
/// at `first_seen`, a series bar at its own time. The histogram has no
/// statistic.
pub(crate) fn statistics_rows(raw: &Value, first_seen: i64) -> Vec<reference::statistics::Row> {
    use reference::Stat;
    let mut out = Vec::new();
    for row in rows_of(raw) {
        let (Some(symbol), Some(ts_utc)) = (symbol_of(row), row["ts_utc"].as_i64()) else {
            continue;
        };
        let Some(ts_event) = ns_of(ts_utc) else {
            continue;
        };
        let mut push = |stat: Stat, price: Option<Decimal>, quantity: Option<Decimal>, ts_init| {
            out.push(reference::statistics::Row {
                symbol: symbol.clone(),
                ts_event,
                ts_init,
                stat: Some(stat),
                price,
                quantity,
                ..Default::default()
            });
        };
        match (row["kind"].as_str(), row["stat_type"].as_str()) {
            (Some("stats"), _) => {
                let Some(init) = ns_of(first_seen) else {
                    continue;
                };
                let figure = |key: &str| px::from_json(&row[key]);
                for (stat, key) in [
                    (Stat::High52w, "high_52w"),
                    (Stat::Low52w, "low_52w"),
                    (Stat::Hv, "historical_vol"),
                    (Stat::Iv, "option_iv"),
                    (Stat::CallOi, "call_oi"),
                    (Stat::PutOi, "put_oi"),
                    (Stat::CallVolume, "call_volume"),
                    (Stat::PutVolume, "put_volume"),
                ] {
                    if let Some(price) = figure(key) {
                        push(stat, Some(price), None, init);
                    }
                }
            }
            (Some(kind @ ("hv" | "iv" | "fee_rate")), _) => {
                let stat = match kind {
                    "hv" => Stat::Hv,
                    "iv" => Stat::Iv,
                    _ => Stat::FeeRate,
                };
                // IB stamps a daily bar at UTC midnight of its date, a New York
                // evening before its session: known when that date has ended.
                let known = chrono::DateTime::from_timestamp(ts_utc, 0)
                    .map(|at| at.date_naive())
                    .map(|date| reference::knowable(None, Some(date), first_seen))
                    .and_then(ns_of);
                if let (Some(price), Some(init)) = (px::from_json(&row["close"]), known) {
                    push(stat, Some(price), None, init);
                }
            }
            (_, Some("open_interest")) => {
                if let (Some(quantity), Some(init)) =
                    (px::from_json(&row["quantity"]), ns_of(first_seen))
                {
                    push(Stat::OpenInterest, None, Some(quantity), init);
                }
            }
            _ => {}
        }
    }
    out
}

/// One live auction row (`imbalance_row`) with the `symbol` its stream
/// stamps. IB sends no side or auction, and `total_imbalance_qty` as signed
/// by IB (unmeasured), so those stay as sent or null.
pub(crate) fn imbalance_rows(raw: &Value, first_seen: i64) -> Vec<reference::imbalance::Row> {
    let (Some(symbol), Some(ts_event), Some(ts_init)) = (
        symbol_of(raw),
        raw["ts_utc"].as_i64().and_then(ns_of),
        ns_of(first_seen),
    ) else {
        return Vec::new();
    };
    vec![reference::imbalance::Row {
        symbol,
        ts_event,
        ts_init,
        indicative_price: px::from_json(&raw["ref_price"]),
        paired_qty: px::from_json(&raw["paired_qty"]),
        imbalance_qty: px::from_json(&raw["total_imbalance_qty"]),
        ..Default::default()
    }]
}

/// One live halt row (`status_row`) with the `symbol` its stream stamps; a
/// row without IB's code says nothing.
pub(crate) fn status_rows(raw: &Value, first_seen: i64) -> Vec<reference::status::Row> {
    let (Some(symbol), Some(ts_event), Some(ts_init), Some(code)) = (
        symbol_of(raw),
        raw["ts_utc"].as_i64().and_then(ns_of),
        ns_of(first_seen),
        raw["status_code"].as_i64(),
    ) else {
        return Vec::new();
    };
    vec![reference::status::Row {
        symbol,
        ts_event,
        ts_init,
        action: read::text(&raw["status"]),
        is_trading: Some(code == 0),
        ..Default::default()
    }]
}

/// One live book update (`Book::row`) with the `symbol` its stream stamps,
/// one row per price level, `bid` and `ask`, level 0 the top, the makers at a
/// price folded into its size. An empty book is no row. IB
/// states no order count.
pub(crate) fn depth_rows(raw: &Value, first_seen: i64) -> Vec<reference::depth::Row> {
    let (Some(symbol), Some(ts_event), Some(ts_init)) = (
        symbol_of(raw),
        raw["ts_utc"].as_i64().and_then(ns_of),
        ns_of(first_seen),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (side, key) in [("bid", "bids"), ("ask", "asks")] {
        // IB's rows are one per maker or exchange: fold them by price.
        let mut levels: Vec<(Decimal, Decimal)> = Vec::new();
        for entry in raw[key].as_array().into_iter().flatten() {
            let (Some(price), Some(size)) = (
                px::from_json(&entry["price"]),
                px::from_json(&entry["size"]),
            ) else {
                continue;
            };
            match levels.iter_mut().find(|l| l.0 == price) {
                Some(level) => level.1 += size,
                None => levels.push((price, size)),
            }
        }
        levels.retain(|l| !l.1.is_zero());
        levels.sort_by(|a, b| {
            if side == "bid" {
                b.0.cmp(&a.0)
            } else {
                a.0.cmp(&b.0)
            }
        });
        for (level, (price, size)) in levels.into_iter().enumerate() {
            let Ok(level) = i64::try_from(level) else {
                continue;
            };
            out.push(reference::depth::Row {
                symbol: symbol.clone(),
                ts_event,
                ts_init,
                side: Some(side.to_string()),
                level,
                price: Some(price),
                size: Some(size),
                ..Default::default()
            });
        }
    }
    out
}

/// What a test hub registers: IBKR over `tws` alone.
#[cfg(any(test, feature = "fake"))]
pub fn over(tws: Arc<dyn Tws>) -> Vec<Arc<dyn Source>> {
    vec![Arc::new(Ibkr::over(tws))]
}

/// Test values both this crate's tests and the hub's build IBKR's source
/// reads from.
#[cfg(any(test, feature = "fake"))]
pub mod fake {
    use super::{
        Contract, ContractDetails, Decimal, Generic, InstrumentClass, MarketDepths, Snapshot,
        Subject, TickEvent, TickType, TickTypes,
    };
    use taji_plugin::vendor::TickRx;

    /// 2026-09-29 13:30 UTC.
    pub const OPEN: i64 = 1_790_688_600;

    pub fn at(t: i64) -> time::OffsetDateTime {
        time::OffsetDateTime::from_unix_timestamp(t).unwrap()
    }

    pub fn price(
        tick_type: crate::ibapi::contracts::tick_types::TickType,
        price: f64,
    ) -> TickTypes {
        TickTypes::Price(crate::ibapi::market_data::realtime::TickPrice {
            tick_type,
            price,
            attributes: crate::ibapi::market_data::realtime::TickAttribute::default(),
        })
    }

    pub fn frames(rx: &mut TickRx) -> Vec<arrow::array::RecordBatch> {
        std::iter::from_fn(|| match rx.try_recv() {
            Ok(TickEvent::Batch(batch)) => Some(batch),
            _ => None,
        })
        .collect()
    }

    /// Row 0 of `frame`'s text `column`, `None` where null.
    pub fn text_at(frame: &arrow::array::RecordBatch, column: &str, i: usize) -> Option<String> {
        use arrow::array::{Array, AsArray};
        let column = frame
            .column_by_name(column)
            .expect(column)
            .as_string::<i32>();
        (!column.is_null(i)).then(|| column.value(i).to_string())
    }

    /// Row `i` of `frame`'s decimal `column`.
    pub fn dec_at(frame: &arrow::array::RecordBatch, column: &str, i: usize) -> Option<Decimal> {
        let column = frame.column_by_name(column).expect(column);
        taji_plugin::vendor::brokerage::read::dec_at(
            column.as_any().downcast_ref().expect("a decimal"),
            i,
        )
    }

    pub fn quote_rows(rx: &mut TickRx) -> Vec<taji_plugin::vendor::brokerage::QuoteTick> {
        std::iter::from_fn(|| match rx.try_recv() {
            Ok(TickEvent::Quote(row)) => Some(row),
            _ => None,
        })
        .collect()
    }

    pub fn depth(position: i32, operation: i32, side: i32, price: f64, size: f64) -> MarketDepths {
        MarketDepths::MarketDepthL2(crate::ibapi::market_data::realtime::MarketDepthL2 {
            position,
            market_maker: "NSDQ".into(),
            operation: operation.into(),
            side: side.into(),
            price,
            size,
            is_smart_depth: true,
        })
    }

    pub fn smart(letter: &str, exchange: &str) -> crate::ibapi::contracts::SmartComponent {
        crate::ibapi::contracts::SmartComponent {
            bit_number: 0,
            exchange: exchange.into(),
            exchange_letter: letter.into(),
        }
    }

    pub fn mnq(local: &str, expiry: &str, conid: i32) -> ContractDetails {
        let mut contract = crate::contract::contract_of(
            &Subject::of_row(InstrumentClass::Future, local).unwrap(),
            taji_plugin::vendor::brokerage::EquitySession::Regular,
        )
        .unwrap();
        contract.local_symbol = local.into();
        contract.exchange = "CME".into();
        contract.multiplier = Some(2.0);
        contract.trading_class = "MNQ".into();
        contract.contract_id = conid;
        ContractDetails {
            contract,
            contract_month: crate::contract::expiry_field(&expiry[..6]),
            real_expiration_date: crate::contract::expiry_field(expiry),
            long_name: "Micro E-Mini Nasdaq-100 Index".into(),
            ..ContractDetails::default()
        }
    }

    /// CBOT's March corn as IB's details state it: quotes in cents (a
    /// `priceMagnifier` of 100), its multiplier and tick in dollars.
    pub fn corn() -> ContractDetails {
        let mut details = mnq("ZCH27", "20270312", 100_006);
        details.contract.exchange = "CBOT".into();
        details.contract.currency = "USD".into();
        details.contract.multiplier = Some(5000.0);
        details.contract.trading_class = "ZC".into();
        details.price_magnifier = 100;
        details.min_tick = 0.0025;
        details
    }

    /// The 450-cent call on [`corn`], its details' strike in dollars.
    pub fn corn_call() -> ContractDetails {
        let mut details = corn();
        details.contract.contract_id = 100_007;
        details.contract.security_type = Some(crate::ibapi::contracts::SecurityType::FuturesOption);
        details.contract.local_symbol = "OZCH7 C450".into();
        details.contract.trading_class = "OZC".into();
        details.contract.last_trade_date_or_contract_month =
            crate::contract::expiry_field("20270219");
        details.contract.strike = Some(4.5);
        details.contract.right = Some(crate::ibapi::contracts::OptionRight::Call);
        details.min_tick = 0.00125;
        details
    }

    /// SPX's SMART classes SPX and SPXW, each listing one call on 2026-12-18
    /// at 5800 (conids 200 and 201), the index's last 5800.
    pub fn spx_calls() -> crate::fake::FakeTws {
        let fake = crate::fake::FakeTws::default();
        let mut index = ContractDetails::default();
        index.contract.contract_id = 100_002;
        fake.details(vec![index]);
        *fake.chains.lock().unwrap() = ["SPX", "SPXW"]
            .map(|class| crate::fake::ChainRow {
                trading_class: class.into(),
                multiplier: "100".into(),
                exchange: "SMART".into(),
                expirations: vec!["20261218".into()],
                strikes: vec![5800.0],
            })
            .to_vec();
        fake.snapshots.lock().unwrap().push((
            100_002,
            Snapshot {
                ticks: vec![4],
                last: Some(5800.0),
                ..Snapshot::default()
            },
        ));
        *fake.snapshot.lock().unwrap() = Some(Snapshot {
            ticks: vec![1, 2],
            bid: Some(10.0),
            ask: Some(11.0),
            ..Snapshot::default()
        });
        let details = ["SPX", "SPXW"]
            .iter()
            .zip(200..)
            .map(|(class, conid)| {
                let mut contract = Contract::option(
                    "SPX",
                    "20261218".parse().unwrap(),
                    5800.0,
                    crate::ibapi::contracts::OptionRight::Call,
                );
                contract.contract_id = conid;
                contract.trading_class = (*class).into();
                contract.local_symbol = format!("{class:<6}261218C05800000");
                ContractDetails {
                    contract,
                    ..ContractDetails::default()
                }
            })
            .collect();
        fake.option_details
            .lock()
            .unwrap()
            .push(("SPX 20261218 C".into(), details));
        fake
    }

    /// Generic ticks as a TWS stream sends them: numbers, and the string
    /// ticks' text in IB's format.
    pub fn generic(ticks: Vec<(TickType, f64)>, strings: Vec<(TickType, &str)>) -> Generic {
        use crate::ibapi::market_data::realtime::{TickGeneric, TickString};
        let mut out = Generic::default();
        for (tick_type, value) in ticks {
            out.apply(TickTypes::Generic(TickGeneric { tick_type, value }));
        }
        for (tick_type, value) in strings {
            out.apply(TickTypes::String(TickString {
                tick_type,
                value: value.into(),
            }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::ibapi::contracts::Contract;

    use super::fake::*;
    use super::*;

    /// An unreported print (an odd lot) and a zero-price halted marker never
    /// set the last; a reported print does.
    #[test]
    fn a_tick_by_tick_print_is_last_eligible_unless_unreported_or_a_halt() {
        let eligible = |price: f64, past_limit: bool, unreported: bool| {
            let trade = TickLast {
                time: time::OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap(),
                price,
                size: if price == 0.0 { 0.0 } else { 7.0 },
                attributes: crate::ibapi::market_data::historical::TickAttributeLast {
                    past_limit,
                    unreported,
                },
                exchange: "ARCA".into(),
                special_conditions: "   I".into(),
            };
            print(("AAPL", InstrumentClass::Equity), &trade, 9)
                .expect("a print")
                .last_eligible
        };
        assert_eq!(eligible(213.5, false, true), Some(false));
        assert_eq!(eligible(0.0, true, false), Some(false));
        assert_eq!(eligible(213.5, false, false), Some(true));
    }

    /// A FakeTws print that `Last` excludes (unreported or zero-price halt
    /// marker) is `Some(false)` and never judged by a `Judge::Tick` stop; a
    /// regular print is `Some(true)` and reaches the stop.
    // Paused, so the wait for the stream's subscribe takes no real time.
    #[tokio::test(start_paused = true)]
    async fn a_fake_tws_excluded_print_never_reaches_a_tick_stop() {
        use crate::fake::FakeTws;
        use taji_brokerage::Update;
        use taji_brokerage::supervisor::{Judge, price_of};

        let fake = std::sync::Arc::new(FakeTws::default());
        fake.details(vec![ContractDetails {
            contract: Contract::stock("IBSTOP").build(),
            ..ContractDetails::default()
        }]);
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(8);
        let ask = TickAsk {
            class: InstrumentClass::Equity,
            product: DataProduct::Trades,
            asked: "equity:IBSTOP".parse().unwrap(),
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: Default::default(),
            session: EquitySession::H24,
        };
        let live = tokio::spawn({
            let fake = fake.clone();
            async move { one_live(fake.as_ref(), &ask, &tx).await }
        });
        tokio::task::yield_now().await;
        while fake.streams.lock().unwrap().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let push = |price: f64, past_limit: bool, unreported: bool| {
            assert!(fake.push_trade(Ok(SubscriptionItem::Data(TickLast {
                time: time::OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap(),
                price,
                size: if price == 0.0 { 0.0 } else { 100.0 },
                attributes: crate::ibapi::market_data::historical::TickAttributeLast {
                    past_limit,
                    unreported,
                },
                exchange: "ARCA".into(),
                special_conditions: String::new(),
            }))));
        };
        push(210.0, false, true);
        push(0.0, true, false);
        push(213.5, false, false);
        let mut judged = Vec::new();
        for _ in 0..3 {
            let TickEvent::Trade(t) = rx.recv().await.expect("trade") else {
                panic!("expected trade event");
            };
            judged.push((t.last_eligible, price_of(Judge::Tick, &Update::Trade(t))));
        }
        live.abort();
        assert_eq!(
            judged,
            vec![
                (Some(false), None),
                (Some(false), None),
                (Some(true), Some((Decimal::new(2135, 1), 1_790_000_000))),
            ]
        );
    }

    #[test]
    fn depth_states_the_rows_it_asks_each_side_and_no_venue() {
        use taji_plugin::vendor::BookScope;
        let ten = BookScope {
            levels: u16::try_from(BOOK_ROWS).ok(),
            venues: None,
        };
        assert_eq!(
            FACTS.book,
            &[
                (InstrumentClass::Equity, ten),
                (InstrumentClass::Future, ten),
                (InstrumentClass::Crypto, ten),
            ]
        );
    }

    /// A live snapshot after the open is the day, volume in shares off IB's
    /// lots; before the open (the open tick still yesterday's), a trade
    /// stamped before it, a delayed snapshot (no open tick) or a missing
    /// figure is none.
    #[test]
    fn a_snapshot_is_the_forming_day_only_after_the_open_with_every_figure() {
        let live = Snapshot {
            ticks: vec![4, 6, 7, 8, 14],
            open: Some(210.25),
            high: Some(212.5),
            low: Some(209.75),
            last: Some(211.0),
            volume: Some(123_456.0),
            last_at: Some(OPEN + 600),
            at: at(OPEN + 601),
            ..Snapshot::default()
        };
        let day = day_of(&live, OPEN).expect("the day");
        let bar = day.bar;
        assert_eq!(
            (bar.time, bar.open, bar.high, bar.low, bar.close, bar.volume),
            (
                bar_start(OPEN, Timeframe::Daily),
                Decimal::new(21_025, 2),
                Decimal::new(2125, 1),
                Decimal::new(20_975, 2),
                Decimal::new(211, 0),
                Decimal::from(12_345_600)
            )
        );
        assert_eq!((day.provider, day.as_of), (crate::provider(), OPEN + 600));
        let received = Snapshot {
            last_at: None,
            ..live.clone()
        };
        assert_eq!(day_of(&received, OPEN).unwrap().as_of, OPEN + 601);

        let pre_open = Snapshot {
            last_at: Some(OPEN - 3000),
            at: at(OPEN - 2900),
            ..live.clone()
        };
        assert_eq!(day_of(&pre_open, OPEN), None);
        let no_trade_today = Snapshot {
            last_at: Some(OPEN - 90_000),
            ..live.clone()
        };
        assert_eq!(day_of(&no_trade_today, OPEN), None);
        let delayed = Snapshot {
            open: None,
            ticks: vec![68, 72, 73, 74],
            ..live.clone()
        };
        assert_eq!(day_of(&delayed, OPEN), None);
        for missing in [
            Snapshot {
                high: None,
                ..live.clone()
            },
            Snapshot {
                low: None,
                ..live.clone()
            },
            Snapshot {
                last: None,
                ..live.clone()
            },
            Snapshot {
                volume: None,
                ..live
            },
        ] {
            assert_eq!(day_of(&missing, OPEN), None);
        }
    }

    /// A delayed snapshot says so; a pre-open one has no trade, never a zero;
    /// a refused one is no source.
    #[test]
    fn the_point_row_carries_what_ib_sent_and_nothing_else() {
        let snap = Snapshot {
            ticks: vec![66, 67],
            bid: Some(10.0),
            ask: Some(10.5),
            bid_size: Some(100.0),
            volume: Some(5000.0),
            at: at(OPEN),
            ..Snapshot::default()
        };
        let row = point("AAPL", &snap, InstrumentClass::Equity, None).unwrap();
        assert_eq!(row["delayed"], true);
        assert_eq!(row["latest_trade"], Value::Null);
        assert_eq!(row["latest_quote"]["bid"], 10.0);
        assert_eq!(row["latest_quote"]["ask_size"], Value::Null);
        assert_eq!(row["at_utc"], OPEN);

        let live = Snapshot {
            ticks: vec![4],
            last: Some(11.0),
            last_size: Some(3.0),
            last_at: Some(OPEN - 90),
            at: at(OPEN),
            ..Snapshot::default()
        };
        let row = point("AAPL", &live, InstrumentClass::Equity, None).unwrap();
        assert_eq!(row["delayed"], false);
        assert_eq!(
            row["latest_trade"],
            json!({"price": 11.0, "size": 3.0, "at_utc": OPEN - 90, "exchange": null}),
            "the trade's own stamp, not the snapshot's arrival"
        );
        assert_eq!(row["latest_quote"], Value::Null);
        let unstamped = point(
            "AAPL",
            &Snapshot {
                last_at: None,
                ..live
            },
            InstrumentClass::Equity,
            None,
        )
        .unwrap();
        assert_eq!(unstamped["latest_trade"]["at_utc"], Value::Null);

        let silent =
            point("AAPL", &Snapshot::default(), InstrumentClass::Equity, None).unwrap_err();
        assert!(
            matches!(&silent, VendorError::Vendor(why) if why == "ibkr: no quote in 5 s"),
            "{silent:?}"
        );
    }

    /// IB's pacing and the message budget are a rate limit with their wait,
    /// which the wire answers 429, not the vendor's 502.
    #[test]
    fn pacing_and_the_budget_are_rate_limited() {
        let paced = refusal(IbkrError::RateLimited {
            message: "Max rate of messages per second has been exceeded".into(),
            retry_after_ms: 1000,
        });
        assert!(
            matches!(
                paced,
                VendorError::RateLimited {
                    retry_after_ms: 1000
                }
            ),
            "{paced:?}"
        );
        let held = refusal(IbkrError::Budget(
            taji_plugin::vendor::brokerage::queue::Held {
                budget: "ibkr-msgs".into(),
                until: tokio::time::Instant::now() + Duration::from_secs(5),
            },
        ));
        assert!(
            matches!(held, VendorError::RateLimited { retry_after_ms } if retry_after_ms > 4000),
            "{held:?}"
        );
    }

    /// A snapshot IB refused for want of data is the plan's refusal, which
    /// the hub learns.
    #[test]
    fn a_point_its_plan_refuses_is_a_plan_refusal() {
        let refused = Snapshot {
            refused: Some(354),
            ..Snapshot::default()
        };
        let answer = point("AAPL", &refused, InstrumentClass::Equity, None);
        assert!(
            matches!(
                &answer,
                Err(VendorError::PlanRefused(why))
                    if why == "ibkr: the Gateway's market data does not serve equity"
            ),
            "{answer:?}"
        );
    }

    /// 162 is IB's pacing and empty-query code too: only its permission words
    /// are the plan's refusal.
    #[test]
    fn only_a_permission_162_is_a_plan_refusal() {
        let notice = |code, message: &str| {
            history::<()>(Err(IbkrError::Notice {
                code,
                message: message.into(),
            }))
        };
        let refused = notice(
            162,
            "Historical Market Data Service error message:No market data permissions for PAXOS CRYPTO",
        );
        assert!(
            matches!(
                &refused,
                Ok(Err(VendorError::PlanRefused(why)))
                    if why == "ibkr: 162: Historical Market Data Service error message:No market data permissions for PAXOS CRYPTO"
            ),
            "{refused:?}"
        );
        for (code, message) in [
            (
                162,
                "Historical Market Data Service error message:HMDS query returned no data",
            ),
            (354, "No market data permissions"),
        ] {
            let other = notice(code, message);
            assert!(
                matches!(&other, Err(IbkrError::Notice { code: c, .. }) if *c == code),
                "{other:?}"
            );
        }
        assert!(matches!(history(Ok(1)), Ok(Ok(1))));
    }

    /// A historical print and bid/ask as ticks at their second in ns, figures
    /// exact, a size IB omits `None`, IB's venue name and attributes the
    /// tick's own.
    #[test]
    fn history_ticks_are_ticks() {
        use rust_decimal::Decimal;
        let of = ("AAPL", InstrumentClass::Equity, crate::provider());
        let print = TickLast {
            time: at(OPEN),
            attributes: crate::ibapi::market_data::historical::TickAttributeLast {
                past_limit: false,
                unreported: false,
            },
            price: 200.5,
            size: 100.0,
            exchange: "NASDAQ".into(),
            special_conditions: "I".into(),
        };
        let trade = print_at(of, &print).expect("a trade");
        assert_eq!(
            (trade.price, trade.size, trade.conditions.as_slice()),
            (
                Decimal::new(2005, 1),
                Some(Decimal::ONE_HUNDRED),
                &["I".to_string()][..]
            )
        );
        assert_eq!(
            (trade.ts_event, trade.ts_init, trade.exchange),
            (Some(OPEN * 1_000_000_000), OPEN * 1_000_000_000, None)
        );
        let quote = TickBidAsk {
            time: at(OPEN),
            attributes: crate::ibapi::market_data::historical::TickAttributeBidAsk {
                bid_past_low: false,
                ask_past_high: false,
            },
            price_bid: 200.0,
            price_ask: 200.1,
            size_bid: 3.0,
            size_ask: 0.0,
        };
        let book = quote_at(of, &quote).expect("a quote");
        assert_eq!(
            (book.bid_price, book.ask_price, book.bid_size, book.ask_size),
            (
                Some(Decimal::new(200, 0)),
                Some(Decimal::new(2001, 1)),
                Some(Decimal::new(3, 0)),
                None
            )
        );
        assert_eq!(book.ts_event, Some(OPEN * 1_000_000_000));
    }

    #[test]
    fn search_keeps_usd_stocks_up_to_the_limit() {
        let described = |symbol: &str, currency: &str| {
            let mut contract = Contract::stock(symbol).in_currency(currency).build();
            contract.description = format!("{symbol} INC");
            ContractDescription {
                contract,
                derivative_security_types: vec![SecurityType::Option],
            }
        };
        let found = [
            described("AAPL", "USD"),
            described("AAPL", "MXN"),
            described("APLE", "USD"),
        ];
        let rows = found_rows(&found, 25, InstrumentClass::Equity);
        let symbols: Vec<&str> = rows.iter().filter_map(|r| r["symbol"].as_str()).collect();
        assert_eq!(symbols, ["AAPL", "APLE"]);
        assert_eq!(rows[0]["name"], "AAPL INC");
        assert_eq!(found_rows(&found, 1, InstrumentClass::Equity).len(), 1);
    }

    /// Each class keeps its own USD type in Taji's spelling, a pair on its
    /// venue.
    #[test]
    fn search_filters_by_class_and_spells_a_pair_and_an_index() {
        let described = |contract: Contract| ContractDescription {
            contract,
            derivative_security_types: Vec::new(),
        };
        let found = [
            described(Contract::stock("SPY").build()),
            described(Contract::crypto("BTC").build()),
            described(Contract::crypto("BTC").in_currency("EUR").build()),
            described(crate::contract::index_contract("SPX")),
        ];
        let read = |class| {
            found_rows(&found, 25, class)
                .iter()
                .map(|r| (r["symbol"].clone(), r["exchange"].clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(read(InstrumentClass::Equity), [(json!("SPY"), json!(""))]);
        assert_eq!(
            read(InstrumentClass::Crypto),
            [(json!("BTC/USD"), json!("PAXOS"))]
        );
        assert_eq!(read(InstrumentClass::Index)[0].0, json!("$SPX"));
    }

    /// An index quotes its last and close alone: a trade, never a quote.
    #[test]
    fn an_index_point_row_has_a_trade_and_no_quote() {
        let snap = Snapshot {
            ticks: vec![4, 9],
            last: Some(6_500.0),
            at: at(OPEN),
            ..Snapshot::default()
        };
        let row = point("$SPX", &snap, InstrumentClass::Index, None).unwrap();
        assert_eq!(row["latest_trade"]["price"], 6_500.0);
        assert_eq!(row["latest_quote"], Value::Null);
    }

    /// A pair's and an index's reads ask their own contracts, a pair's ticks
    /// on extended hours; each serves what `READS` says, an index no prints
    /// or book.
    #[tokio::test(start_paused = true)]
    async fn a_pair_and_an_index_read_on_their_contracts() {
        use crate::fake::FakeTws;
        let fake = FakeTws::default();
        let mut btc = Contract::crypto("BTC").build();
        btc.contract_id = 100_003;
        fake.details(vec![ContractDetails {
            contract: btc,
            ..ContractDetails::default()
        }]);
        *fake.snapshot.lock().unwrap() = Some(Snapshot::default());
        data::quote(&fake, &"crypto:BTC/USD".parse().unwrap())
            .await
            .unwrap();
        let pacer = crate::history::Pacer::default();
        data::trades_between(
            &fake,
            &pacer,
            &"crypto:BTC/USD".parse().unwrap(),
            OPEN,
            OPEN + 60,
            taji_plugin::vendor::brokerage::EquitySession::Regular,
        )
        .await
        .unwrap();
        let asked = fake.details_asked.lock().unwrap().clone();
        assert!(
            asked
                .iter()
                .all(|c| (c.security_type.clone(), c.exchange.as_str())
                    == (Some(SecurityType::Crypto), "PAXOS"))
        );
        assert_eq!(
            *fake.tick_asked.lock().unwrap(),
            [(
                "PAXOS".to_string(),
                crate::ibapi::market_data::TradingHours::Extended
            )]
        );
        fake.details(vec![ContractDetails {
            contract: crate::contract::index_contract("SPX"),
            ..ContractDetails::default()
        }]);
        data::quote(&fake, &"index:SPX".parse().unwrap())
            .await
            .unwrap();
        let asked = fake.details_asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (
                asked.symbol.as_str(),
                asked.security_type,
                asked.exchange.as_str()
            ),
            ("SPX", Some(SecurityType::Index), "CBOE")
        );
        for product in [DataProduct::Quotes, DataProduct::Trades, DataProduct::Depth] {
            assert!(live_served(InstrumentClass::Crypto, product), "{product:?}");
        }
        assert!(live_served(InstrumentClass::Index, DataProduct::Quotes));
        assert!(!live_served(InstrumentClass::Index, DataProduct::Trades));
        assert!(!live_served(InstrumentClass::Index, DataProduct::Depth));
        assert!(!live_served(InstrumentClass::Crypto, DataProduct::Bars));
    }

    #[test]
    fn an_instrument_row_is_the_listing_and_its_ladder() {
        let mut details = ContractDetails {
            contract: Contract::stock("AAPL").build(),
            min_tick: 0.01,
            min_size: Some(1.0),
            size_increment: Some(1.0),
            time_zone_id: "US/Eastern".into(),
            valid_exchanges: vec!["SMART".into(), "NASDAQ".into()],
            ..ContractDetails::default()
        };
        details.contract.contract_id = 100_001;
        let rule = MarketRule {
            market_rule_id: 26,
            price_increments: vec![crate::ibapi::contracts::PriceIncrement {
                low_edge: 0.0,
                increment: 0.01,
            }],
        };
        let row = instrument("AAPL", &details, Some(&rule), &Generic::default(), OPEN);
        assert_eq!(row["conid"], 100_001);
        assert_eq!(
            row["facts"],
            json!({"ticks": [{"from": "0", "increment": "0.01"}], "qty_step": "1", "min_qty": "1"})
        );
        assert_eq!(row["shortable"], Value::Null);
        assert_eq!(row["raw"]["min_tick"], 0.01);
        // SPXW's rule: 0.05 under 3, 0.10 from 3; no rule is `minTick` alone.
        let spxw = MarketRule {
            market_rule_id: 110,
            price_increments: [(0.0, 0.05), (3.0, 0.1)]
                .into_iter()
                .map(
                    |(low_edge, increment)| crate::ibapi::contracts::PriceIncrement {
                        low_edge,
                        increment,
                    },
                )
                .collect(),
        };
        let row = instrument("AAPL", &details, Some(&spxw), &Generic::default(), OPEN);
        assert_eq!(
            row["facts"]["ticks"],
            json!([{"from": "0", "increment": "0.05"}, {"from": "3", "increment": "0.1"}])
        );
        let row = instrument("AAPL", &details, None, &Generic::default(), OPEN);
        assert_eq!(
            row["facts"]["ticks"],
            json!([{"from": "0", "increment": "0.01"}])
        );
    }

    /// A root's search rows spell each contract as Taji does, up to the
    /// limit; its instrument carries the multiplier and expiry, a stock's
    /// neither.
    #[test]
    fn a_future_searches_as_its_contracts_and_reads_its_multiplier() {
        use taji_trading::hub::fake::quarterly;
        let (front, next) = (quarterly(0), quarterly(1));
        let on = |q: taji_trading::hub::fake::Quarterly, conid| {
            mnq(
                &q.local("MNQ"),
                &q.expiry().to_string().replace('-', ""),
                conid,
            )
        };
        let listed = [on(front, 1), on(next, 2)];
        let (expiry, month) = (front.expiry().to_string(), front.ym());
        assert_eq!(
            future_rows(&listed, 1),
            [json!({
                "symbol": front.id("MNQ"), "class": "future", "conid": 1, "expiry": expiry,
                "contract_month": month, "exchange": "CME", "multiplier": "2",
                "trading_class": "MNQ", "name": "Micro E-Mini Nasdaq-100 Index",
            })]
        );
        let row = instrument(
            &front.id("MNQ"),
            &listed[0],
            None,
            &Generic::default(),
            OPEN,
        );
        assert_eq!(
            (
                &row["facts"]["multiplier"],
                &row["expiry"],
                &row["contract_month"],
                &row["trading_class"],
                &row["exchange"]
            ),
            (
                &json!("2"),
                &json!(expiry),
                &json!(month),
                &json!("MNQ"),
                &json!("CME")
            )
        );
        let stock = ContractDetails {
            contract: Contract::stock("AAPL").build(),
            ..ContractDetails::default()
        };
        let row = instrument("AAPL", &stock, None, &Generic::default(), OPEN);
        assert_eq!(
            (&row["facts"]["multiplier"], &row["expiry"]),
            (&Value::Null, &Value::Null)
        );
    }

    #[test]
    fn open_interest_is_one_statistics_row_or_none() {
        assert_eq!(
            open_interest("ESZ26", Some(2_150_000.0), OPEN),
            [
                json!({"ts_utc": OPEN, "symbol": "ESZ26", "stat_type": "open_interest",
                    "quantity": 2_150_000.0})
            ]
        );
        assert!(open_interest("ESZ26", None, OPEN).is_empty());
    }

    /// One quote per change; a repeated value is no quote; the delayed
    /// advisory is read past; the error ends it in IB's words. IB states no
    /// quote time, so the book's is `None`, never the arrival.
    #[tokio::test]
    async fn quotes_fold_to_one_row_per_change() {
        use crate::ibapi::contracts::tick_types::TickType;
        let (frames_tx, frames) = tokio::sync::mpsc::unbounded_channel();
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(16);
        let advisory = crate::ibapi::notices::Notice {
            request_id: None,
            code: 10167,
            message: "Displaying delayed market data.".into(),
            error_time: None,
            advanced_order_reject_json: None,
        };
        frames_tx
            .send(Ok(SubscriptionItem::Notice(advisory.clone())))
            .unwrap();
        for tick in [
            price(TickType::DelayedBid, 10.0),
            price(TickType::DelayedBid, 10.0),
            price(TickType::DelayedAsk, 10.5),
        ] {
            frames_tx.send(Ok(SubscriptionItem::Data(tick))).unwrap();
        }
        frames_tx
            .send(Err(IbkrError::Notice {
                code: 354,
                message: "not subscribed".into(),
            }))
            .unwrap();
        let fake = crate::fake::FakeTws::default();
        let why = quotes(&fake, "AAPL", InstrumentClass::Equity, frames, &tx).await;
        assert_eq!(
            why,
            Some(TickEvent::PlanRefused("354: not subscribed".into()))
        );
        let rows = quote_rows(&mut rx);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(
            [
                rows[1].bid_price,
                rows[1].ask_price,
                rows[1].bid_size,
                rows[1].ask_size
            ],
            [
                Some(10.into()),
                Some(rust_decimal::Decimal::new(105, 1)),
                None,
                None
            ]
        );
        assert_eq!(rows[1].ts_event, None);
        assert_eq!(rows[1].delayed, Some(true));
        assert_eq!(rows[1].provider, crate::provider());
    }

    /// A frame that moves only the bid sends the quote alone: the last trade
    /// went with the frame that brought it.
    #[tokio::test]
    async fn a_bid_change_sends_no_trade_again() {
        use crate::ibapi::contracts::tick_types::TickType;
        let (frames_tx, frames) = tokio::sync::mpsc::unbounded_channel();
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(16);
        for tick in [
            price(TickType::Last, 100.0),
            price(TickType::Bid, 99.0),
            price(TickType::Bid, 99.5),
        ] {
            frames_tx.send(Ok(SubscriptionItem::Data(tick))).unwrap();
        }
        drop(frames_tx);
        let fake = crate::fake::FakeTws::default();
        quotes(&fake, "AAPL", InstrumentClass::Equity, frames, &tx).await;
        let events: Vec<TickEvent> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        let trades = events
            .iter()
            .filter(|e| matches!(e, TickEvent::Trade(_)))
            .count();
        assert_eq!(trades, 1, "{events:?}");
        assert!(
            events.iter().any(|e| matches!(e, TickEvent::Quote(_))),
            "{events:?}"
        );
    }

    /// A point row's last trade keeps IB's last-trade time; each exchange
    /// rides in the tick it names, the volume in the quote's.
    #[test]
    fn a_point_row_is_a_pair() {
        let point = json!({"symbol": "AAPL",
            "latest_trade": {"price": 213.5, "size": 5.0, "at_utc": 1_790_087_404, "exchange": "NASDAQ"},
            "latest_quote": {"bid": 213.49, "bid_size": 3.0, "ask": 213.51, "ask_size": 2.0,
                "bid_exchanges": ["ARCA"], "ask_exchanges": null, "at_utc": 1_790_087_405},
            "daily_bar": null, "prev_daily_bar": null, "volume": 1200.0, "delayed": false,
            "at_utc": 1_790_087_405});
        let (book, trade) = quote_row("AAPL", InstrumentClass::Equity, &point, 9);
        let (book, trade) = (book.expect("a book"), trade.expect("a trade"));
        assert_eq!(
            (trade.price, trade.size, trade.ts_event, trade.exchange),
            (
                rust_decimal::Decimal::new(2135, 1),
                Some(5.into()),
                Some(1_790_087_404_000_000_000),
                None
            )
        );
        assert_eq!((book.ts_event, book.ts_init), (None, 9));
    }

    fn letters(tick_type: TickType, value: &str) -> TickTypes {
        TickTypes::String(crate::ibapi::market_data::realtime::TickString {
            tick_type,
            value: value.into(),
        })
    }

    /// The exchange letters are names on a point once IB named the
    /// alphabet, an unknown letter kept as sent; `null` before.
    #[test]
    fn a_point_names_the_exchanges_off_the_alphabet() {
        let snap = Snapshot {
            ticks: vec![1, 2, 4],
            bid: Some(10.0),
            ask: Some(10.5),
            last: Some(10.2),
            bid_exch: Some("PQ".into()),
            ask_exch: Some("Z".into()),
            last_exch: Some("Q".into()),
            ..Snapshot::default()
        };
        let names = Names::from([
            ("P".to_string(), "ARCA".to_string()),
            ("Q".to_string(), "NASDAQ".to_string()),
        ]);
        let row = point("AAPL", &snap, InstrumentClass::Equity, Some(&names)).unwrap();
        assert_eq!(
            row["latest_quote"]["bid_exchanges"],
            json!(["ARCA", "NASDAQ"])
        );
        assert_eq!(row["latest_quote"]["ask_exchanges"], json!(["Z"]));
        assert_eq!(row["latest_trade"]["exchange"], "NASDAQ");
        let row = point("AAPL", &snap, InstrumentClass::Equity, None).unwrap();
        assert_eq!(row["latest_quote"]["bid_exchanges"], Value::Null);
        assert_eq!(row["latest_trade"]["exchange"], Value::Null);
    }

    /// A Gateway that refuses the components is asked once per alphabet for
    /// the stream.
    #[tokio::test]
    async fn a_refused_alphabet_is_asked_once_per_stream() {
        use crate::ibapi::market_data::realtime::TickRequestParameters;
        let (frames_tx, frames) = tokio::sync::mpsc::unbounded_channel();
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(16);
        let fake = crate::fake::FakeTws::default();
        *fake.smart_err.lock().unwrap() = Some(IbkrError::Api("silent".into()));
        frames_tx
            .send(Ok(SubscriptionItem::Data(TickTypes::RequestParameters(
                TickRequestParameters {
                    min_tick: 0.01,
                    bbo_exchange: "hub-test-refused".into(),
                    snapshot_permissions: 3,
                    ..TickRequestParameters::default()
                },
            ))))
            .unwrap();
        for bid in [10.0, 10.1, 10.2] {
            for tick in [price(TickType::Bid, bid), letters(TickType::BidExch, "Q")] {
                frames_tx.send(Ok(SubscriptionItem::Data(tick))).unwrap();
            }
        }
        drop(frames_tx);
        quotes(&fake, "AAPL", InstrumentClass::Equity, frames, &tx).await;
        let rows = quote_rows(&mut rx);
        assert_eq!(rows.len(), 4, "{rows:?}");
        assert_eq!(*fake.smart_asked.lock().unwrap(), ["hub-test-refused"]);
    }

    /// `params` is IB's scanner XML as one row; a scan is IB's rows ranked,
    /// both parsed off the frame a pull keeps.
    #[tokio::test]
    async fn params_is_one_xml_row_and_a_scan_its_rows() {
        let fake = Arc::new(crate::fake::FakeTws::default());
        let gateway = crate::Gateway {
            host: "127.0.0.1".into(),
            port: 4002,
            client_id: 1,
        };
        let data = crate::IbkrData::over(gateway, fake.clone());
        let ask = |class| Unit {
            product: DataProduct::Screener,
            class,
            asked: None,
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        *fake.params.lock().unwrap() = "<ScanParameterResponse/>".into();
        let kept = scan(&data, InstrumentClass::Equity, None, &[])
            .await
            .unwrap()
            .unwrap();
        let body = parse(
            kept.format,
            &kept.pages,
            &ask(InstrumentClass::Equity),
            OPEN,
        )
        .unwrap();
        assert_eq!(
            body,
            json!({"rows": [{"ts_utc": OPEN, "xml": "<ScanParameterResponse/>"}]})
        );
        let mut contract = Contract::stock("AAPL").build();
        contract.contract_id = 100_001;
        contract.primary_exchange = "NASDAQ".into();
        *fake.scans.lock().unwrap() = vec![ScannerData {
            rank: 0,
            contract,
            ..ScannerData::default()
        }];
        let kept = scan(&data, InstrumentClass::Index, Some("MOST_ACTIVE"), &[])
            .await
            .unwrap()
            .unwrap();
        let body = parse(kept.format, &kept.pages, &ask(InstrumentClass::Index), OPEN).unwrap();
        assert_eq!(
            body["rows"][0],
            json!({"ts_utc": OPEN, "rank": 0, "symbol": "AAPL", "conid": 100_001,
                   "exchange": "NASDAQ", "class": "index",
                   "security_type": "STK", "list": null})
        );
        assert!(matches!(
            scan(&data, InstrumentClass::Future, Some("MOST_ACTIVE"), &[])
                .await
                .unwrap(),
            Err(VendorError::NoSource(_))
        ));
    }

    /// `scan` maps Taji's words to IB's codes and passes IB's own; `filter`
    /// is IB's tags in order; anything else is the ask's to fix.
    #[test]
    fn scan_words_and_filters() {
        assert_eq!(scan_code("gainers").unwrap(), Some("TOP_PERC_GAIN"));
        assert_eq!(scan_code("losers").unwrap(), Some("TOP_PERC_LOSE"));
        assert_eq!(scan_code("most_active").unwrap(), Some("MOST_ACTIVE"));
        assert_eq!(scan_code("params").unwrap(), None);
        assert_eq!(scan_code("HOT_BY_VOLUME").unwrap(), Some("HOT_BY_VOLUME"));
        assert!(
            matches!(scan_code("hot"), Err(VendorError::Ask(why)) if why.contains("gainers losers most_active params"))
        );
        for class in [InstrumentClass::Equity, InstrumentClass::Index] {
            assert!(READS.contains(&(class, DataProduct::Screener, Span::History)));
        }
        assert!(is_scan_code("HOT_BY_VOLUME") && is_scan_code("TOP_PERC_GAIN"));
        assert!(!is_scan_code("hot_by_volume") && !is_scan_code("H") && !is_scan_code("1X"));
        assert_eq!(
            scan_filter("abovePrice=10;aboveVolume=100000;").unwrap(),
            [
                ("abovePrice".to_string(), "10".to_string()),
                ("aboveVolume".to_string(), "100000".to_string())
            ]
        );
        assert!(scan_filter("").unwrap().is_empty());
        assert!(matches!(
            scan_filter("abovePrice"),
            Err(VendorError::Ask(_))
        ));
        assert!(matches!(scan_filter("=10"), Err(VendorError::Ask(_))));
    }

    /// Insert shifts the rows below down, update replaces, delete shifts up.
    #[test]
    fn the_book_takes_inserts_updates_and_deletes_by_row() {
        let mut book = Book::default();
        book.apply(&depth(0, 0, 1, 10.0, 1.0));
        book.apply(&depth(0, 0, 1, 10.1, 2.0));
        book.apply(&depth(0, 0, 0, 10.2, 3.0));
        let prices = |rows: &[Level]| rows.iter().map(|l| l.price).collect::<Vec<_>>();
        assert_eq!(prices(&book.bids), [10.1, 10.0]);
        book.apply(&depth(1, 1, 1, 9.9, 5.0));
        assert_eq!(prices(&book.bids), [10.1, 9.9]);
        book.apply(&depth(0, 2, 1, 0.0, 0.0));
        assert_eq!(prices(&book.bids), [9.9]);
        book.apply(&depth(7, 2, 1, 0.0, 0.0));
        assert_eq!(book.bids.len(), 1, "a delete past the end is nothing");
        assert_eq!(
            book.row(OPEN),
            json!({"ts_utc": OPEN, "bids": [{"price": 9.9, "size": 5.0, "mm": "NSDQ"}],
                   "asks": [{"price": 10.2, "size": 3.0, "mm": "NSDQ"}]})
        );
    }

    /// 317 empties the book, the updates after it rebuild it, and a
    /// no-subscription notice ends the stream with IB's words.
    #[tokio::test]
    async fn a_317_clears_the_book_and_a_refusal_ends_it() {
        let (frames_tx, frames) = tokio::sync::mpsc::unbounded_channel();
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(16);
        let notice = |code: i32, message: &str| crate::ibapi::notices::Notice {
            request_id: None,
            code,
            message: message.into(),
            error_time: None,
            advanced_order_reject_json: None,
        };
        frames_tx
            .send(Ok(SubscriptionItem::Data(depth(0, 0, 1, 10.0, 1.0))))
            .unwrap();
        frames_tx
            .send(Ok(SubscriptionItem::Data(MarketDepths::Reset)))
            .unwrap();
        frames_tx
            .send(Ok(SubscriptionItem::Data(depth(0, 0, 0, 11.0, 1.0))))
            .unwrap();
        frames_tx
            .send(Ok(SubscriptionItem::Notice(notice(10167, "no L2"))))
            .unwrap();
        assert_eq!(
            book("AAPL", frames, &tx).await,
            Some(TickEvent::PlanRefused("10167: no L2".into()))
        );
        let rows = super::tests::frames(&mut rx);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].num_rows(), 1, "the bids cleared by 317");
        assert_eq!(
            (
                text_at(&rows[1], "symbol", 0).as_deref(),
                text_at(&rows[1], "side", 0).as_deref(),
                dec_at(&rows[1], "price", 0)
            ),
            (Some("AAPL"), Some("ask"), Some(Decimal::from(11)))
        );
    }

    /// A 1101 ends a live stream in IB's words and drops its request: IB
    /// lost its market data and resumes no subscription unasked, so the hub's
    /// reopen subscribes again. A farm notice or a 1102 ends nothing.
    #[tokio::test]
    async fn a_1101_ends_a_live_stream() {
        let fake = crate::fake::FakeTws::default();
        let notices = fake.notice_stream().ok();
        let (frames_tx, frames) = tokio::sync::mpsc::unbounded_channel();
        let (tx, _rx) = taji_plugin::vendor::tick_channel(16);
        for code in [2104, 1102, 1101] {
            fake.push_notice(code);
        }
        let stream = async {
            let ended = quotes(&fake, "AAPL", InstrumentClass::Equity, frames, &tx).await;
            ended.unwrap_or_else(gateway_ended)
        };
        let ended = tokio::time::timeout(Duration::from_secs(60), unless_lost(notices, stream));
        assert_eq!(
            ended.await.expect("the stream ends"),
            TickEvent::Lapsed("1101: ".into())
        );
        assert!(frames_tx.is_closed(), "the request is dropped");
    }

    fn greeks(delta: f64) -> Greeks {
        Greeks {
            iv: Some(0.25),
            delta: Some(delta),
            gamma: Some(0.01),
            vega: Some(0.2),
            theta: Some(-0.05),
            option_price: Some(6.1),
            underlying_price: Some(200.0),
        }
    }

    fn quoted(bid: f64, ask: f64, greeks: Option<Greeks>) -> Snapshot {
        Snapshot {
            ticks: vec![66, 67],
            bid: Some(bid),
            ask: Some(ask),
            greeks,
            at: at(OPEN),
            ..Snapshot::default()
        }
    }

    /// An option's point row carries IB's model greeks and implied
    /// volatility; an equity's has neither key.
    #[test]
    fn an_option_point_carries_the_model_greeks() {
        let row = point(
            "AAPL261218C00200000",
            &quoted(3.0, 3.5, Some(greeks(0.5))),
            InstrumentClass::Option,
            None,
        )
        .unwrap();
        assert_eq!(
            row["greeks"],
            json!({"delta": 0.5, "gamma": 0.01, "theta": -0.05, "vega": 0.2})
        );
        assert_eq!(row["implied_volatility"], 0.25);
        assert_eq!(row["delayed"], true);
        let equity = point(
            "AAPL",
            &quoted(3.0, 3.5, None),
            InstrumentClass::Equity,
            None,
        )
        .unwrap();
        assert!(equity.get("greeks").is_none() && equity.get("implied_volatility").is_none());
    }

    /// IB's halt code rides the point row to the quote: 0 no halt, above 0 a
    /// halt, never sent none; an unset -1 tick is none.
    #[test]
    fn a_quotes_halted_is_ibs_halt_code() {
        use crate::ibapi::market_data::realtime::TickGeneric;
        let halted = |codes: &[f64]| {
            let mut snap = quoted(3.0, 3.5, None);
            for code in codes {
                snap.apply(TickTypes::Generic(TickGeneric {
                    tick_type: TickType::Halted,
                    value: *code,
                }));
            }
            let row = point("AAPL", &snap, InstrumentClass::Equity, None).unwrap();
            quote_row("AAPL", InstrumentClass::Equity, &row, 9)
                .0
                .expect("a book")
                .halted
        };
        assert_eq!(halted(&[]), None);
        assert_eq!(halted(&[-1.0]), None);
        assert_eq!(halted(&[0.0]), Some(false));
        assert_eq!(halted(&[0.0, 2.0]), Some(true));
    }

    /// A contract's row: quoted with the greeks it was given and the chain's
    /// multiplier; a dead strike a listing.
    #[test]
    fn a_contract_row_is_quoted_or_a_listing() {
        let quotedrow = contract_row(
            ChainRow::listing("AAPL", "AAPL261218C00200000").unwrap(),
            &quoted(3.0, 3.5, None),
            Some(greeks(0.45)),
            Some(rust_decimal::Decimal::from(100)),
        )
        .unwrap()
        .with_mid();
        assert_eq!(
            quotedrow.facts.multiplier,
            Some(rust_decimal::Decimal::from(100))
        );
        assert_eq!(quotedrow.mid, Some(rust_decimal::Decimal::new(325, 2)));
        assert_eq!(quotedrow.delta, px::from_f64(0.45));
        assert!(quotedrow.ts.is_some());
        let dead = contract_row(
            ChainRow::listing("AAPL", "AAPL261218C00210000").unwrap(),
            &Snapshot::default(),
            None,
            None,
        )
        .unwrap();
        assert_eq!((dead.ts, dead.bid, dead.ask), (None, None, None));
        taji_trading::hub::fake::round_trips(&[quotedrow, dead]);
        assert_eq!(refusals(&[354]), ["ibkr refused snapshots with 354"]);
    }

    /// On class option, search keeps the stocks IB lists options on.
    #[test]
    fn option_search_keeps_the_underlyings_ib_lists_options_on() {
        let described = |symbol: &str, derivatives: &[&str]| ContractDescription {
            contract: Contract::stock(symbol).build(),
            derivative_security_types: derivatives.iter().map(|d| d.parse().unwrap()).collect(),
        };
        let found = [
            described("AAPL", &["OPT", "WAR"]),
            described("AAPLX", &["WAR"]),
        ];
        let rows = found_rows(&found, 25, InstrumentClass::Option);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (&rows[0]["symbol"], &rows[0]["class"]),
            (&json!("AAPL"), &json!("option"))
        );
        assert_eq!(found_rows(&found, 25, InstrumentClass::Equity).len(), 2);
    }

    /// An option's instrument row adds its contract's terms.
    #[test]
    fn an_option_instrument_adds_its_contract() {
        let mut details = ContractDetails {
            contract: Contract::option(
                "AAPL",
                "20261218".parse().unwrap(),
                200.0,
                crate::ibapi::contracts::OptionRight::Call,
            ),
            underlying_contract_id: 100_001,
            min_tick: 0.01,
            ..ContractDetails::default()
        };
        details.contract.multiplier = Some(100.0);
        details.contract.trading_class = "AAPL".into();
        let row = instrument(
            "AAPL261218C00200000",
            &details,
            None,
            &Generic::default(),
            OPEN,
        );
        assert_eq!(
            [
                &row["facts"]["multiplier"],
                &row["under_conid"],
                &row["expiry"],
                &row["strike"],
                &row["right"],
                &row["trading_class"]
            ],
            [
                &json!("100"),
                &json!(100_001),
                &json!("2026-12-18"),
                &json!(200.0),
                &json!("call"),
                &json!("AAPL")
            ]
        );
        let stock = instrument(
            "AAPL",
            &ContractDetails::default(),
            None,
            &Generic::default(),
            OPEN,
        );
        assert!(stock["facts"].get("multiplier").is_none());
    }

    #[test]
    fn a_future_option_instrument_adds_its_contract() {
        let details = ContractDetails {
            contract: Contract {
                symbol: "NQ".into(),
                security_type: Some(SecurityType::FuturesOption),
                last_trade_date_or_contract_month: Some("20261218".parse().unwrap()),
                strike: Some(30750.0),
                right: Some(crate::ibapi::contracts::OptionRight::Call),
                multiplier: Some(20.0),
                trading_class: "NQ".into(),
                ..Contract::default()
            },
            underlying_contract_id: 100_004,
            ..ContractDetails::default()
        };
        let row = instrument("NQZ26 C30750", &details, None, &Generic::default(), OPEN);
        assert_eq!(
            [
                &row["facts"]["multiplier"],
                &row["under_conid"],
                &row["strike"],
                &row["right"]
            ],
            [
                &json!("20"),
                &json!(100_004),
                &json!(30750.0),
                &json!("call")
            ]
        );
    }

    /// Corn's details are in dollars and its quote in cents: its multiplier, tick
    /// and rule's bands serve in cents, a contract quoted in dollars as IB states it.
    #[test]
    fn a_cent_quoted_futures_facts_are_in_cents() {
        let read = |details: &ContractDetails, rule: Option<&MarketRule>| {
            let row = instrument("X", details, rule, &Generic::default(), OPEN);
            instrument_rows(&json!({ "rows": [row] }), OPEN).remove(0)
        };
        let figure = |text: &str| Some(text.parse::<Decimal>().unwrap());
        let rule = |bands: &[(f64, f64)]| MarketRule {
            market_rule_id: 151,
            price_increments: (bands.iter())
                .map(
                    |&(low_edge, increment)| crate::ibapi::contracts::PriceIncrement {
                        low_edge,
                        increment,
                    },
                )
                .collect(),
        };
        let mut es = mnq("ESH27", "20270319", 100_008);
        es.contract.multiplier = Some(50.0);
        es.price_magnifier = 1;
        es.min_tick = 0.25;
        for (details, multiplier, tick) in [(corn(), "50", "0.25"), (es, "50", "0.25")] {
            for rule in [None, Some(rule(&[(0.0, details.min_tick)]))] {
                let row = read(&details, rule.as_ref());
                assert_eq!(
                    (row.multiplier, row.tick_size),
                    (figure(multiplier), figure(tick)),
                    "{}",
                    details.contract.local_symbol
                );
            }
        }
        let banded = read(&corn(), Some(&rule(&[(0.0, 0.0025), (10.0, 0.005)])));
        let rungs: Vec<_> = (banded.tick_schedule.iter())
            .map(|rung| (rung.from.to_string(), rung.increment.to_string()))
            .collect();
        assert_eq!(
            rungs,
            [("0", "0.25"), ("1000", "0.5")].map(|(a, b)| (a.to_string(), b.to_string()))
        );
        assert_eq!(future_rows(&[corn()], 1)[0]["multiplier"], json!("50"));
    }

    /// A corn option's strike is the 450 its chain lists, live and kept, never its
    /// details' 4.5, and its chain's multiplier the future's 50.
    #[tokio::test]
    async fn a_corn_option_reads_as_its_chain_lists_it() {
        let fake = crate::fake::FakeTws::default();
        fake.details(vec![corn()]);
        *fake.chains.lock().unwrap() = vec![crate::fake::ChainRow {
            trading_class: "OZC".into(),
            multiplier: "5000".into(),
            exchange: "CBOT".into(),
            expirations: vec!["20270219".into()],
            strikes: vec![450.0],
        }];
        let future: Subject = "future:ZCH27".parse().unwrap();
        let ask = TickAsk {
            class: InstrumentClass::FutureOption,
            product: DataProduct::Chains,
            asked: future.clone(),
            from: None,
            expiry: Some(jiff::civil::date(2027, 2, 19)),
            right: Some(OptionRight::Call),
            strike_min: None,
            strike_max: None,
            words: Default::default(),
            session: EquitySession::Regular,
        };
        let filter = ChainAsk {
            expiry: ask.expiry,
            right: ask.right,
            strike_min: Some(Decimal::from(400)),
            ..ChainAsk::default()
        };
        let (live, _) = live_contracts(&fake, &ask, "ZCH27", &filter).await.unwrap();
        let [(row, _)] = live.as_slice() else {
            panic!("{live:?}")
        };
        assert_eq!(row.contract, "ZCH27 C450 OZC");
        assert_eq!(row.strike, Decimal::from(450));
        assert_eq!(row.facts.multiplier, Some(Decimal::from(50)));

        let item = Subject::of_row(InstrumentClass::FutureOption, &row.contract).unwrap();
        let asked = crate::contract::contract_of(&item, EquitySession::Regular).unwrap();
        *fake.option_details.lock().unwrap() =
            vec![(crate::fake::option_key(&asked), vec![corn_call()])];
        let (details, rule, ticks) = data::instrument(&fake, &item).await.unwrap();
        let read = instrument(&row.contract, &details, rule.as_ref(), &ticks, OPEN);
        let read = instrument_rows(&json!({ "rows": [read] }), OPEN).remove(0);
        assert_eq!(read.strike, Some(row.strike));
        assert_eq!(read.multiplier, row.facts.multiplier);
        assert_eq!(read.tick_size, Some("0.125".parse().unwrap()));

        let unit = Unit {
            product: DataProduct::Chains,
            class: InstrumentClass::FutureOption,
            asked: Some(future.clone()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let kept = raw::fop_chain_raw(&fake, &future).await.unwrap();
        let history = parse(raw::CHAINS_FORMAT, &kept.pages, &unit, OPEN).unwrap();
        assert_eq!(history["rows"][0]["multiplier"], json!("50"));
        assert_eq!(history["rows"][0]["strikes"], json!([450.0]));
        // A frame kept before it held the magnifier does not say which unit.
        let mut before: Value = serde_json::from_slice(&kept.pages[0]).unwrap();
        before.as_object_mut().unwrap().remove("price_magnifier");
        let before = Bytes::from(before.to_string());
        let history = parse(raw::CHAINS_FORMAT, &[before], &unit, OPEN).unwrap();
        assert_eq!(history["rows"][0]["multiplier"], Value::Null);
    }

    /// A continuous future trades as the contract IB answers its CONTFUT
    /// with, through that contract's expiry; a dated one states nothing.
    #[test]
    fn a_continuous_future_trades_as_the_contract_ib_answers() {
        let front = crate::quarterly::quarterly(1);
        let details = ContractDetails {
            contract: Contract {
                symbol: "GC".into(),
                security_type: Some(SecurityType::ContinuousFuture),
                local_symbol: front.local("GC"),
                last_trade_date_or_contract_month: crate::contract::expiry_field(&front.expiry8()),
                multiplier: Some(100.0),
                ..Contract::default()
            },
            ..ContractDetails::default()
        };
        let row = instrument("@GC", &details, None, &Generic::default(), OPEN);
        assert_eq!(
            (&row["trades_as"], &row["until"]),
            (
                &json!(format!("future:{}", front.id("GC"))),
                &json!(front.expiry().to_string())
            ),
            "{row}"
        );
        let dated = ContractDetails {
            contract: Contract {
                security_type: Some(SecurityType::Future),
                ..details.contract.clone()
            },
            ..details
        };
        let row = instrument(&front.id("GC"), &dated, None, &Generic::default(), OPEN);
        assert!(row.get("trades_as").is_none(), "{row}");
    }

    #[test]
    fn a_future_options_chain_is_one_row_per_class_and_expiry() {
        let chain = crate::data::FopChain {
            underlying: "NQZ26".into(),
            conid: 100_004,
            price_magnifier: Some(1),
            rows: vec![crate::data::FopRow {
                trading_class: "NQ".into(),
                exchange: "CME".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                multiplier: "20".into(),
                strikes: vec![30500.0, 30750.0],
            }],
        };
        assert_eq!(
            fop_chain_body(&chain),
            json!({
                "underlying": "NQZ26",
                "conid": 100_004,
                "count": 1,
                "rows": [{
                    "trading_class": "NQ",
                    "exchange": "CME",
                    "expiry": "2026-12-18",
                    "multiplier": "20",
                    "strikes": [30500.0, 30750.0],
                }],
            })
        );
    }

    #[test]
    fn a_future_option_reads_its_chain_details_bars_and_quotes() {
        use DataProduct::{Bars, Chains, Instrument, Quotes};
        for (product, span) in [
            (Chains, Span::History),
            (Chains, Span::Live),
            (Bars, Span::Live),
            (Instrument, Span::History),
            (Bars, Span::History),
            (Quotes, Span::Now),
            (Quotes, Span::History),
            (Quotes, Span::Live),
        ] {
            assert!(
                READS.contains(&(InstrumentClass::FutureOption, product, span)),
                "{product:?} {span:?}"
            );
        }
        assert!(live_served(InstrumentClass::FutureOption, Quotes));
        assert!(live_served(InstrumentClass::FutureOption, Chains));
        assert!(!live_served(InstrumentClass::FutureOption, Bars));
        assert!(!live_served(
            InstrumentClass::FutureOption,
            DataProduct::Depth
        ));
    }

    /// A live chain is one expiry.
    #[test]
    fn a_live_chain_takes_one_expiry() {
        assert_eq!(
            refuses(DataProduct::Chains, false).as_deref(),
            Some("a live chain takes expiry")
        );
        assert_eq!(refuses(DataProduct::Chains, true), None);
        assert_eq!(refuses(DataProduct::Quotes, false), None);
    }

    /// An index's chain reads every root it lists under; a `root` word reads
    /// that one alone.
    #[tokio::test]
    async fn an_index_chain_holds_every_root_and_a_root_word_one() {
        let fake = spx_calls();
        let spx = "SPX";
        let contracts = |root: Option<&str>| {
            let mut words = BTreeMap::from([
                ("expiry".to_string(), "2026-12-18".to_string()),
                ("right".to_string(), "call".to_string()),
                ("strikes".to_string(), "all".to_string()),
            ]);
            words.extend(root.map(|r| ("root".to_string(), r.to_string())));
            let window =
                taji_plugin::vendor::chain::chain_window(&words, None, 1_793_000_000).unwrap();
            let ask = Unit {
                product: DataProduct::Chains,
                class: InstrumentClass::Option,
                asked: Some("index:SPX".parse().unwrap()),
                from: None,
                to: None,
                limit: None,
                words,
                refresh: false,
            };
            let fake = &fake;
            async move {
                let answer = chain_read(fake, spx, &window).await.expect("read");
                let body =
                    parse(raw::CHAINS_FORMAT, &answer.pages, &ask, 1_793_000_000).expect("parse");
                body["rows"]
                    .as_array()
                    .expect("rows")
                    .iter()
                    .map(|r| r["contract"].as_str().unwrap_or_default().to_string())
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(
            contracts(None).await,
            ["SPX261218C05800000", "SPXW261218C05800000"]
        );
        assert_eq!(contracts(Some("SPXW")).await, ["SPXW261218C05800000"]);
    }

    /// Each tick in its field; one never sent is `null`, never 0; the string
    /// ticks are kept whole under `raw`.
    #[test]
    fn a_stats_row_is_each_tick_in_its_field() {
        let ticks = generic(
            vec![
                (TickType::Low13Week, 190.1),
                (TickType::High52Week, 260.1),
                (TickType::AvgVolume, 51_000_000.0),
                (TickType::RtHistoricalVol, 0.22),
                (TickType::OptionImpliedVol, -1.0),
                (TickType::Shortable, 3.0),
                (TickType::Halted, -1.0),
                (TickType::DelayedHalted, 0.0),
                (TickType::AvgOptVolume, 21_000.0),
            ],
            vec![(
                TickType::RtVolume,
                "255.10;100;1790688600123;5000000;254.9;false",
            )],
        );
        let row = stats_row("AAPL", &ticks, OPEN);
        assert_eq!(row["kind"], "stats");
        assert_eq!(row["low_13w"], 190.1);
        assert_eq!(row["high_52w"], 260.1);
        assert_eq!(row["avg_volume"], 51_000_000.0);
        assert_eq!(row["historical_vol"], 0.22);
        assert_eq!(row["option_iv"], Value::Null, "IB's -1 is unset");
        assert_eq!(row["low_52w"], Value::Null, "never sent");
        assert_eq!(row["shortable"], 3.0);
        assert_eq!(row["halted"], false, "49's unset -1 falls through to 90");
        assert_eq!(row["avg_opt_volume"], 21_000.0, "generic 105");
        assert_eq!(
            row["rt_volume"],
            json!({"price": 255.1, "size": 100.0, "volume": 5_000_000.0, "vwap": 254.9,
                   "at_utc": 1_790_688_600, "single": false})
        );
        assert_eq!(
            row["raw"]["48"],
            "255.10;100;1790688600123;5000000;254.9;false"
        );
        assert_eq!(
            stats_row("AAPL", &Generic::default(), OPEN)["raw"],
            Value::Null
        );
    }

    /// A `stats` read asks STK's generic ticks alone: IB refuses the whole
    /// request (321) on one it does not list for STK, as 104, 162 and 595.
    #[test]
    fn a_stats_read_asks_only_stks_legal_generic_ticks() {
        // IB's own list in its 321 answer, paper 2026-09-30.
        let legal = "100,101,105,106,165,221,220,225,232,233,236,258,47,292,293,294,295,\
                     318,375,411,456,59,460,499,577";
        let legal: Vec<&str> = legal.split(',').collect();
        for tick in STATS {
            assert!(legal.contains(tick), "generic tick {tick} is not STK's");
        }
        for illegal in ["104", "162", "595"] {
            assert!(!STATS.contains(&illegal), "{illegal} sent on STK");
        }
    }

    #[test]
    fn rt_volume_reads_ibs_six_fields_or_nothing() {
        let table = [
            (
                "100.30;1;1790688600456;1000;100.41234567;true",
                json!({"price": 100.30, "size": 1.0, "volume": 1000.0, "vwap": 100.412_345_67,
                       "at_utc": 1_790_688_600, "single": true}),
            ),
            (
                ";;1790688600456;1000;100.41;false",
                json!({"price": null, "size": null, "volume": 1000.0, "vwap": 100.41,
                       "at_utc": 1_790_688_600, "single": false}),
            ),
            ("100.30;1;1790688600456;1000", Value::Null),
            ("x;1;1790688600456;1000;100.41;true", Value::Null),
            ("100.30;1;1790688600456;1000;100.41;maybe", Value::Null),
        ];
        for (text, want) in table {
            assert_eq!(rt_volume(text).unwrap_or(Value::Null), want, "{text}");
        }
    }

    /// Tick 456 is the next dividend in Alpaca's keys, stamped at its ex-date's
    /// New York midnight (2026-11-09, EST); no next date, or a text that does
    /// not parse, is no row.
    #[test]
    fn tick_456_is_the_next_dividend() {
        assert_eq!(
            dividend("AAPL", "1.00,1.10,20261109,0.25").unwrap(),
            json!({"ts_utc": 1_794_182_400 + 5 * 3600, "type": "cash_dividend", "symbol": "AAPL",
                   "ex_date": "2026-11-09", "rate": 0.25, "past_12m": 1.0, "next_12m": 1.1,
                   "record_date": null, "payable_date": null})
        );
        for text in [
            "0,0,,",
            "1.00,1.10,2026,0.25",
            "1.00;1.10;20261109;0.25",
            "",
        ] {
            assert_eq!(dividend("AAPL", text), None, "{text}");
        }
    }

    #[test]
    fn a_status_row_reads_ibs_halt_code() {
        for (tick, value, status, code) in [
            (TickType::Halted, -1.0, Value::Null, Value::Null),
            (TickType::Halted, 0.0, json!("trading"), json!(0)),
            (TickType::DelayedHalted, 1.0, json!("halted"), json!(1)),
            (TickType::Halted, 2.0, json!("halted"), json!(2)),
        ] {
            let row = status_row(&generic(vec![(tick, value)], Vec::new()), OPEN);
            assert_eq!(
                (&row["status"], &row["status_code"]),
                (&status, &code),
                "{value}"
            );
            assert_eq!(row["kind"], "status");
            assert_eq!(row["reason"], Value::Null);
        }
        let silent = status_row(&Generic::default(), OPEN);
        assert_eq!(silent["status"], Value::Null);
    }

    /// Tick 46 above 2.5 is easy to borrow, 1.5–2.5 shortable with a locate,
    /// below 1.5 not shortable; none sent is unknown.
    #[test]
    fn an_instruments_shortability_is_tick_46() {
        let stock = ContractDetails {
            contract: Contract::stock("AAPL").build(),
            ..ContractDetails::default()
        };
        for (value, shortable, easy) in [
            (Some(3.0), json!(true), json!(true)),
            (Some(2.0), json!(true), json!(false)),
            (Some(1.5), json!(true), json!(false)),
            (Some(1.0), json!(false), json!(false)),
            (None, Value::Null, Value::Null),
        ] {
            let mut ticks: Vec<(TickType, f64)> = Vec::new();
            if let Some(value) = value {
                ticks.push((TickType::Shortable, value));
                ticks.push((TickType::ShortableShares, 9e6));
            }
            let row = instrument("AAPL", &stock, None, &generic(ticks, Vec::new()), OPEN);
            assert_eq!(
                (&row["shortable"], &row["easy_to_borrow"]),
                (&shortable, &easy),
                "{value:?}"
            );
            assert_eq!(
                row["shortable_shares"],
                if value.is_some() {
                    json!(9e6)
                } else {
                    Value::Null
                }
            );
        }
    }

    /// Live status is the default ticks' 49/90: a row per halt-code change.
    #[tokio::test]
    async fn status_streams_the_halt_code_on_the_default_ticks() {
        let (frames_tx, frames) = tokio::sync::mpsc::unbounded_channel();
        let (tx, mut rx) = taji_plugin::vendor::tick_channel(16);
        let halted = |value| {
            Ok(SubscriptionItem::Data(TickTypes::Generic(
                crate::ibapi::market_data::realtime::TickGeneric {
                    tick_type: TickType::DelayedHalted,
                    value,
                },
            )))
        };
        for frame in [halted(0.0), halted(0.0), halted(2.0)] {
            frames_tx.send(frame).unwrap();
        }
        drop(frames_tx);
        let of = ("AAPL", DataProduct::Status);
        assert_eq!(
            generic_rows(frames, &tx, &[49, 90], status_row, of).await,
            None
        );
        let rows = super::tests::frames(&mut rx);
        let said: Vec<_> = rows.iter().map(|r| text_at(r, "action", 0)).collect();
        assert_eq!(said, [Some("trading".into()), Some("halted".into())]);
    }

    /// A headline in Alpaca's keys: a text body is the `content`, a binary
    /// one or one past the budget is `null`.
    #[test]
    fn a_headline_is_alpacas_news_keys() {
        let article = NewsHeadline {
            time: Some(time::OffsetDateTime::from_unix_timestamp(OPEN).unwrap()),
            provider_code: "BRFG".into(),
            article_id: "BRFG$0a3e".into(),
            headline: "AAPL beats".into(),
            extra_data: Some("A:900001:L:en:K:n/a:C:0.99".into()),
        };
        let body = |kind, text: &str| NewsArticleBody {
            article_type: kind,
            article_text: text.into(),
        };
        let text = body(ArticleType::Text, "<p>AAPL</p>");
        let binary = body(ArticleType::Binary, "JVBERi0");
        for (body, content, kind) in [
            (Some(&text), json!("<p>AAPL</p>"), json!("text")),
            (Some(&binary), Value::Null, json!("binary")),
            (None, Value::Null, Value::Null),
        ] {
            let row = news_row("AAPL", &article, body);
            assert_eq!(
                (&row["content"], &row["article_type"]),
                (&content, &kind),
                "{kind}"
            );
            assert_eq!(row["ts_utc"], OPEN);
            assert_eq!(row["id"], "BRFG:BRFG$0a3e");
            assert_eq!(row["source"], "BRFG");
            assert_eq!(row["symbols"], json!(["AAPL"]));
            assert_eq!(row["created_at"], "2026-09-29T13:30:00Z");
            assert_eq!(row["raw"]["extra_data"], "A:900001:L:en:K:n/a:C:0.99");
            assert_eq!(row["summary"], Value::Null);
        }
    }

    /// 2026-09-29 13:30 UTC plus the seconds a read took.
    const SEEN: i64 = OPEN + 7;

    fn body(rows: Vec<Value>) -> Value {
        json!({ "rows": rows })
    }

    fn dec(text: &str) -> Option<Decimal> {
        Some(text.parse().unwrap())
    }

    fn aapl_details() -> ContractDetails {
        let mut details = ContractDetails {
            contract: Contract::stock("AAPL").build(),
            min_tick: 0.01,
            min_size: Some(1.0),
            size_increment: Some(1.0),
            long_name: "APPLE INC".into(),
            industry: "Technology".into(),
            category: "Computers".into(),
            stock_type: "COMMON".into(),
            cusip: "037833100".into(),
            time_zone_id: "US/Eastern".into(),
            trading_hours: vec!["20260929:0400-20260929:2000".into()],
            liquid_hours: vec!["20260929:0930-20260929:1600".into()],
            valid_exchanges: vec!["SMART".into(), "NASDAQ".into()],
            ..ContractDetails::default()
        };
        details.contract.exchange = "SMART".into();
        details.contract.primary_exchange = "NASDAQ".into();
        details.contract.currency = "USD".into();
        details.contract.contract_id = 100_001;
        details
    }

    fn spxw() -> MarketRule {
        MarketRule {
            market_rule_id: 110,
            price_increments: [(0.0, 0.05), (3.0, 0.1)]
                .into_iter()
                .map(
                    |(low_edge, increment)| crate::ibapi::contracts::PriceIncrement {
                        low_edge,
                        increment,
                    },
                )
                .collect(),
        }
    }

    #[test]
    fn instrument_rows_are_the_listing_its_ladder_and_its_flags() {
        let ticks = generic(
            vec![(TickType::Shortable, 3.0), (TickType::ShortableShares, 9e6)],
            Vec::new(),
        );
        let row = instrument("AAPL", &aapl_details(), Some(&spxw()), &ticks, OPEN);
        let rows = instrument_rows(&body(vec![row]), SEEN);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.symbol, "AAPL");
        assert_eq!(row.knowable_utc, SEEN, "IB states no instant");
        assert_eq!(row.class.as_deref(), Some("equity"));
        assert_eq!(row.kind.as_deref(), Some("stock"));
        assert_eq!(row.exchange.as_deref(), Some("NASDAQ"), "SMART is a router");
        assert_eq!(row.currency.as_deref(), Some("USD"));
        assert_eq!(row.tick_size, dec("0.01"), "IB's minTick");
        assert_eq!(
            row.tick_schedule,
            [
                reference::TickRung {
                    from: dec("0").unwrap(),
                    increment: dec("0.05").unwrap()
                },
                reference::TickRung {
                    from: dec("3").unwrap(),
                    increment: dec("0.1").unwrap()
                }
            ]
        );
        assert_eq!(row.multiplier, None);
        assert_eq!(row.quantity_step, dec("1"));
        assert_eq!(row.min_quantity, dec("1"));
        assert_eq!(
            (row.shortable, row.easy_to_borrow),
            (Some(true), Some(true))
        );
        assert_eq!(row.halted, None);
        assert_eq!(row.tradable, None);
        assert_eq!(row.expiry_date, None);
        reference::instrument::to_batch(&rows).unwrap();

        // One increment at every price is no schedule.
        let flat = instrument("AAPL", &aapl_details(), None, &Generic::default(), OPEN);
        let flat = &instrument_rows(&body(vec![flat]), SEEN)[0];
        assert_eq!(flat.tick_size, dec("0.01"));
        assert!(flat.tick_schedule.is_empty());
    }

    #[test]
    fn an_option_and_a_future_instrument_state_their_contract() {
        let mut option = ContractDetails {
            contract: Contract::option(
                "AAPL",
                "20261218".parse().unwrap(),
                200.5,
                crate::ibapi::contracts::OptionRight::Put,
            ),
            underlying_symbol: "AAPL".into(),
            min_tick: 0.01,
            ..ContractDetails::default()
        };
        option.contract.multiplier = Some(100.0);
        let row = instrument(
            "AAPL261218P00200500",
            &option,
            None,
            &Generic::default(),
            OPEN,
        );
        let option = &instrument_rows(&body(vec![row]), SEEN)[0];
        assert_eq!(option.class.as_deref(), Some("option"));
        assert_eq!(option.kind.as_deref(), Some("option"));
        assert_eq!(option.multiplier, dec("100"));
        assert_eq!(option.strike, dec("200.5"));
        assert_eq!(option.right.as_deref(), Some("put"));
        assert_eq!(option.underlying.as_deref(), Some("AAPL"));
        assert_eq!(
            option.expiry_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap())
        );

        let row = instrument(
            "MNQZ26",
            &mnq("MNQZ6", "20261218", 100_005),
            None,
            &Generic::default(),
            OPEN,
        );
        let future = &instrument_rows(&body(vec![row]), SEEN)[0];
        assert_eq!(future.class.as_deref(), Some("future"));
        assert_eq!(future.exchange.as_deref(), Some("CME"));
        assert_eq!(future.multiplier, dec("2"));
        assert_eq!(
            future.expiry_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap())
        );

        assert!(instrument_rows(&body(vec![json!({"facts": {}})]), SEEN).is_empty());
        assert!(instrument_rows(&json!({}), SEEN).is_empty());
    }

    #[test]
    fn search_rows_carry_the_serving_provider_and_a_futures_expiry() {
        let described = |symbol: &str| {
            let mut contract = Contract::stock(symbol).build();
            contract.description = format!("{symbol} INC");
            contract.primary_exchange = "NASDAQ".into();
            ContractDescription {
                contract,
                derivative_security_types: vec![SecurityType::Option],
            }
        };
        let found = found_rows(&[described("AAPL")], 25, InstrumentClass::Equity);
        let rows = search_rows(&body(found), SEEN);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].symbol, "AAPL");
        assert_eq!(rows[0].knowable_utc, SEEN);
        assert_eq!(rows[0].provider.as_deref(), Some("ibkr"));
        assert_eq!(rows[0].name.as_deref(), Some("AAPL INC"));
        assert_eq!(rows[0].class.as_deref(), Some("equity"));
        assert_eq!(rows[0].exchange.as_deref(), Some("NASDAQ"));
        assert_eq!(rows[0].active, None);
        assert_eq!(rows[0].kind, None, "an equity is a stock, an ETF or a fund");
        reference::search::to_batch(&rows).unwrap();

        let futures = future_rows(&[mnq("MNQZ6", "20261218", 100_005)], 5);
        let rows = search_rows(&body(futures), SEEN);
        assert_eq!(rows[0].class.as_deref(), Some("future"));
        assert_eq!(rows[0].kind.as_deref(), Some("future"));
        assert_eq!(
            rows[0].expiry_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap())
        );
        assert!(search_rows(&body(vec![json!({"name": "x"})]), SEEN).is_empty());
    }

    #[test]
    fn details_rows_are_the_contracts_profile() {
        let ticks = generic(vec![(TickType::Shortable, 3.0)], Vec::new());
        let row = instrument("AAPL", &aapl_details(), None, &ticks, OPEN);
        let rows = details_rows(&body(vec![row]), SEEN);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.symbol, "AAPL");
        assert_eq!(row.knowable_utc, SEEN);
        assert_eq!(row.name.as_deref(), Some("APPLE INC"));
        assert_eq!(row.kind.as_deref(), Some("stock"));
        assert_eq!(row.exchange.as_deref(), Some("NASDAQ"));
        assert_eq!(row.currency.as_deref(), Some("USD"));
        assert_eq!(row.sector.as_deref(), Some("Technology"));
        assert_eq!(row.industry.as_deref(), Some("Computers"));
        assert_eq!(row.cusip.as_deref(), Some("037833100"));
        assert_eq!(
            row.session_hours.as_deref(),
            Some("20260929:0400-20260929:2000")
        );
        assert_eq!(
            row.session_liquid_hours.as_deref(),
            Some("20260929:0930-20260929:1600")
        );
        assert_eq!(row.session_time_zone.as_deref(), Some("US/Eastern"));
        assert_eq!((row.market_cap, row.pe, row.high_52w), (None, None, None));
        assert_eq!(
            (row.shortable, row.tradable, row.fractionable),
            (Some(true), None, None)
        );
        assert_eq!((row.expiry_date, row.underlying.clone()), (None, None));
        assert_eq!((row.strike, row.right.clone()), (None, None));
        reference::details::to_batch(&rows).unwrap();

        let mut option = ContractDetails {
            contract: Contract::option(
                "AAPL",
                "20261218".parse().unwrap(),
                200.5,
                crate::ibapi::contracts::OptionRight::Put,
            ),
            underlying_symbol: "AAPL".into(),
            ..ContractDetails::default()
        };
        option.contract.multiplier = Some(100.0);
        let row = instrument(
            "AAPL261218P00200500",
            &option,
            None,
            &Generic::default(),
            OPEN,
        );
        let row = &details_rows(&body(vec![row]), SEEN)[0];
        assert_eq!(row.kind.as_deref(), Some("option"));
        assert_eq!(
            row.expiry_date,
            Some(NaiveDate::from_ymd_opt(2026, 12, 18).unwrap())
        );
        assert_eq!(row.underlying.as_deref(), Some("AAPL"));
        assert_eq!(row.strike, dec("200.5"));
        assert_eq!(row.right.as_deref(), Some("put"));

        let mut etf = aapl_details();
        etf.stock_type = "ETF".into();
        let row = instrument("SPY", &etf, None, &Generic::default(), OPEN);
        assert_eq!(
            details_rows(&body(vec![row]), SEEN)[0].kind.as_deref(),
            Some("etf")
        );
    }

    #[test]
    fn news_rows_are_knowable_at_their_headline() {
        let article = NewsHeadline {
            time: Some(time::OffsetDateTime::from_unix_timestamp(OPEN).unwrap()),
            provider_code: "BRFG".into(),
            article_id: "BRFG$0a3e".into(),
            headline: "AAPL beats".into(),
            extra_data: Some("A:900001".into()),
        };
        let text = NewsArticleBody {
            article_type: ArticleType::Text,
            article_text: "<p>AT&amp;T</p><p>b</p><script>x</script>".into(),
        };
        let row = news_row("AAPL", &article, Some(&text));
        let rows = news_rows(&body(vec![row]), SEEN);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, "BRFG:BRFG$0a3e");
        assert_eq!(row.symbols, ["AAPL"]);
        assert_eq!(row.published_utc, OPEN);
        assert_eq!(
            row.knowable_utc, OPEN,
            "the headline's time, not the read's"
        );
        assert_eq!(row.updated_utc, None);
        assert_eq!(row.headline, "AAPL beats");
        assert_eq!(row.body.as_deref(), Some("AT&T\n\nb"), "HTML as paragraphs");
        assert_eq!(row.source.as_deref(), Some("BRFG"));
        assert_eq!((row.summary.as_deref(), row.url.as_deref()), (None, None));
        reference::news::to_batch(&rows).unwrap();

        let no_time = json!({"id": "BRFG:x", "headline": "h", "ts_utc": 0});
        assert!(news_rows(&body(vec![no_time]), SEEN).is_empty());
    }

    #[test]
    fn the_next_dividend_is_a_dvca_row_known_when_seen() {
        let row = dividend("AAPL", "1.00,1.10,20261109,0.25").unwrap();
        let rows = corporate_actions_rows(&body(vec![row.clone()]), SEEN);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, "ibkr:AAPL:DVCA:2026-11-09");
        assert_eq!(row.symbol, "AAPL");
        assert_eq!(row.caev, Some(reference::Caev::Dvca));
        assert_eq!(
            row.ex_date,
            Some(NaiveDate::from_ymd_opt(2026, 11, 9).unwrap())
        );
        assert_eq!(row.amount, dec("0.25"));
        assert_eq!(
            (row.record_date, row.pay_date, row.currency.clone()),
            (None, None, None)
        );
        assert_eq!(row.knowable_utc, SEEN, "announced before its ex date");
        reference::corporate_actions::to_batch(&rows).unwrap();

        // Read after the ex date, the end of that day bounds it.
        let late = 1_794_182_400 + 10 * 86_400;
        let rows = corporate_actions_rows(
            &body(vec![dividend("AAPL", "1.00,1.10,20261109,0.25").unwrap()]),
            late,
        );
        assert_eq!(
            rows[0].knowable_utc,
            1_794_182_400 + 86_400 + 5 * 3600,
            "midnight after, New York"
        );
        assert!(
            corporate_actions_rows(
                &body(vec![json!({"symbol": "AAPL", "type": "split"})]),
                SEEN
            )
            .is_empty()
        );
    }

    #[test]
    fn screener_rows_are_ranks_and_lists_only() {
        let mut contract = Contract::stock("AAPL").build();
        contract.contract_id = 100_001;
        contract.primary_exchange = "NASDAQ".into();
        let scanned = ScannerData {
            rank: 3,
            contract,
            ..ScannerData::default()
        };
        let rows = vec![
            scan_row(
                &scanned,
                InstrumentClass::Equity,
                Some("percent_change_gainers"),
                OPEN,
            ),
            json!({"ts_utc": OPEN, "xml": "<params/>"}),
        ];
        let rows = screener_rows(&body(rows), SEEN);
        assert_eq!(rows.len(), 1, "the params row names no symbol");
        let row = &rows[0];
        assert_eq!((row.rank, row.symbol.as_str()), (3, "AAPL"));
        assert_eq!(row.knowable_utc, SEEN);
        assert_eq!(row.name, None);
        assert_eq!(row.list.as_deref(), Some("percent_change_gainers"));
        assert_eq!(
            (
                row.last,
                row.change,
                row.change_pct,
                row.volume,
                row.trade_count
            ),
            (None, None, None, None, None)
        );
        reference::screener::to_batch(&rows).unwrap();
    }

    #[test]
    fn statistics_rows_are_stats_series_and_open_interest() {
        use reference::Stat;
        let ticks = generic(
            vec![
                (TickType::High52Week, 260.1),
                (TickType::Low52Week, 169.2),
                (TickType::RtHistoricalVol, 0.22),
                (TickType::OptionImpliedVol, -1.0),
                (TickType::AvgVolume, 51_000_000.0),
                (TickType::OptionCallOpenInterest, 1_200_000.0),
                (TickType::OptionPutOpenInterest, 1_500_000.0),
                (TickType::OptionCallVolume, 0.0),
                (TickType::OptionPutVolume, -1.0),
            ],
            Vec::new(),
        );
        let rows = statistics_rows(&body(vec![stats_row("AAPL", &ticks, OPEN)]), SEEN);
        let got: Vec<_> = rows.iter().map(|r| (r.stat, r.price)).collect();
        assert_eq!(
            got,
            [
                (Some(Stat::High52w), dec("260.1")),
                (Some(Stat::Low52w), dec("169.2")),
                (Some(Stat::Hv), dec("0.22")),
                (Some(Stat::CallOi), dec("1200000")),
                (Some(Stat::PutOi), dec("1500000")),
                (Some(Stat::CallVolume), dec("0")),
            ],
            "IB's -1 IV and put volume are unset; the stock's own volume has no stat"
        );
        assert!(rows.iter().all(|r| r.symbol == "AAPL"
            && r.ts_event == OPEN * 1_000_000_000
            && r.ts_init == SEEN * 1_000_000_000
            && r.quantity.is_none()));
        reference::statistics::to_batch(&rows).unwrap();

        // 2026-09-28 00:00 UTC, how IB stamps a daily hv or iv bar.
        const SEP_28: i64 = 1_790_553_600;
        let bar = |kind: &str, close: f64| {
            json!({"ts_utc": SEP_28, "symbol": "AAPL", "kind": kind, "open": 0.1,
                   "high": 0.3, "low": 0.1, "close": close})
        };
        let series = body(vec![bar("hv", 0.25), bar("iv", 0.31), bar("fee_rate", 0.5)]);
        let rows = statistics_rows(&series, SEEN);
        assert_eq!(
            rows.iter().map(|r| (r.stat, r.price)).collect::<Vec<_>>(),
            [
                (Some(Stat::Hv), dec("0.25")),
                (Some(Stat::Iv), dec("0.31")),
                (Some(Stat::FeeRate), dec("0.5"))
            ]
        );
        // IB stamps the 09-28 bar at UTC midnight, a New York evening early:
        // it is known when that New York date has ended.
        let known = (SEP_28 + 86_400 + 4 * 3600) * 1_000_000_000;
        assert!(rows.iter().all(|r| r.symbol == "AAPL"
            && r.ts_event == SEP_28 * 1_000_000_000
            && r.ts_init == known));

        let oi = statistics_rows(&body(open_interest("ESZ26", Some(2_150_000.0), OPEN)), SEEN);
        assert_eq!(oi.len(), 1);
        assert_eq!(oi[0].stat, Some(Stat::OpenInterest));
        assert_eq!((oi[0].quantity, oi[0].price), (dec("2150000"), None));
        assert_eq!(oi[0].symbol, "ESZ26");
        assert_eq!(oi[0].ts_event, OPEN * 1_000_000_000);
        assert_eq!(oi[0].ts_init, SEEN * 1_000_000_000);

        let histogram = json!({"ts_utc": OPEN, "symbol": "AAPL", "kind": "histogram", "price": 1.0, "size": 2.0});
        assert!(statistics_rows(&body(vec![histogram]), SEEN).is_empty());
    }

    #[test]
    fn an_imbalance_row_is_the_auction_ticks() {
        let ticks = generic(
            vec![
                (TickType::AuctionVolume, 120_000.0),
                (TickType::AuctionPrice, 254.9),
                (TickType::AuctionImbalance, 30_000.0),
                (TickType::RegulatoryImbalance, 1.0),
            ],
            Vec::new(),
        );
        let mut live = imbalance_row(&ticks, OPEN);
        assert!(imbalance_rows(&live, SEEN).is_empty(), "no symbol stamped");
        live["symbol"] = json!("AAPL");
        let rows = imbalance_rows(&live, SEEN);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.symbol, "AAPL");
        assert_eq!(row.ts_event, OPEN * 1_000_000_000);
        assert_eq!(row.ts_init, SEEN * 1_000_000_000);
        assert_eq!(
            row.indicative_price,
            dec("254.9"),
            "tick 35 is the indicative price"
        );
        assert_eq!(row.ref_price, None);
        assert_eq!(row.paired_qty, dec("120000"));
        assert_eq!(row.imbalance_qty, dec("30000"));
        assert_eq!((row.side.as_deref(), row.auction.as_deref()), (None, None));
        reference::imbalance::to_batch(&rows).unwrap();
    }

    #[test]
    fn a_status_row_is_ibs_halt_code() {
        let halted = generic(vec![(TickType::Halted, 2.0)], Vec::new());
        let mut live = status_row(&halted, OPEN);
        live["symbol"] = json!("AAPL");
        let rows = status_rows(&live, SEEN);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.symbol, "AAPL");
        assert_eq!(row.ts_event, OPEN * 1_000_000_000);
        assert_eq!(row.ts_init, SEEN * 1_000_000_000);
        assert_eq!(row.action.as_deref(), Some("halted"));
        assert_eq!((row.is_trading, row.is_quoting), (Some(false), None));
        assert_eq!(row.reason, None);
        reference::status::to_batch(&rows).unwrap();

        let trading = generic(vec![(TickType::Halted, 0.0)], Vec::new());
        let mut live = status_row(&trading, OPEN);
        live["symbol"] = json!("AAPL");
        assert_eq!(status_rows(&live, SEEN)[0].is_trading, Some(true));

        let mut unknown = status_row(&Generic::default(), OPEN);
        unknown["symbol"] = json!("AAPL");
        assert!(
            status_rows(&unknown, SEEN).is_empty(),
            "no code says nothing"
        );
    }

    #[test]
    fn a_book_update_is_one_row_per_level() {
        let mut book = Book::default();
        book.apply(&depth(0, 0, 1, 10.0, 1.0));
        book.apply(&depth(1, 0, 1, 9.9, 5.0));
        book.apply(&depth(0, 0, 0, 10.2, 3.0));
        let mut live = book.row(OPEN);
        assert!(depth_rows(&live, SEEN).is_empty(), "no symbol stamped");
        live["symbol"] = json!("AAPL");
        let rows = depth_rows(&live, SEEN);
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.side.as_deref().unwrap(), r.level, r.price, r.size))
            .collect();
        assert_eq!(
            got,
            [
                ("bid", 0, dec("10"), dec("1")),
                ("bid", 1, dec("9.9"), dec("5")),
                ("ask", 0, dec("10.2"), dec("3")),
            ]
        );
        assert!(rows.iter().all(|r| r.symbol == "AAPL"
            && r.ts_event == OPEN * 1_000_000_000
            && r.ts_init == SEEN * 1_000_000_000
            && r.count.is_none()));
        reference::depth::to_batch(&rows).unwrap();
    }

    /// IB's L2 rows are one per maker or exchange, so two can sit at one
    /// price: a level is a price, its size the sum.
    #[test]
    fn makers_at_one_price_are_one_level() {
        let live = json!({"ts_utc": OPEN, "symbol": "AAPL",
            "bids": [{"price": 10.0, "size": 1.0, "mm": "NSDQ"},
                     {"price": 10.0, "size": 4.0, "mm": "ARCA"},
                     {"price": 9.95, "size": 0.0, "mm": "EDGX"},
                     {"price": 9.9, "size": 5.0, "mm": ""}],
            "asks": [{"price": 10.1, "size": 0.0, "mm": "EDGX"},
                     {"price": 10.2, "size": 3.0, "mm": "NSDQ"}]});
        let rows = depth_rows(&live, SEEN);
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.side.as_deref().unwrap(), r.level, r.price, r.size))
            .collect();
        assert_eq!(
            got,
            [
                ("bid", 0, dec("10"), dec("5")),
                ("bid", 1, dec("9.9"), dec("5")),
                ("ask", 0, dec("10.2"), dec("3")),
            ]
        );
        assert_eq!(rows.len(), 3, "a size-0 level takes no rank");
        assert!(rows.iter().all(|r| r.count.is_none()));
    }

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    fn holds<R: taji_plugin::vendor::brokerage::read::Filled>(
        class: InstrumentClass,
        product: DataProduct,
        rows: &[R],
    ) {
        taji_plugin::vendor::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    #[test]
    fn each_class_fills_what_facts_declares() {
        use InstrumentClass::{Crypto, Equity, Forex, Future, FutureOption, Index, Option as Opt};
        let subject = |text: &str| -> Subject { text.parse().expect("an item") };

        // History bars: IB's WAP rides TRADES alone (`IBApi.Bar`), so MIDPOINT and AGGTRADES
        // bars and an index's state none here.
        let bars_of = |item: &str, wap: Value| {
            let page = json!({"session": "regular", "bars": [
                {"time": OPEN, "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5,
                 "volume": 10.0, "wap": wap, "count": 3}]});
            crate::parse_bars(
                crate::BARS_FORMAT,
                &[Bytes::from(page.to_string())],
                &subject(item),
                Timeframe::OneMinute,
                (OPEN, OPEN + 60),
            )
            .unwrap()
        };
        for (class, item, wap) in [
            (Equity, "equity:AAPL", json!(1.2)),
            (Opt, "option:AAPL261218C00200000", json!(1.2)),
            (Future, "future:MNQZ26", json!(1.2)),
            (FutureOption, "future_option:NQZ26 C30750", json!(1.2)),
            (Crypto, "crypto:BTC/USD", Value::Null),
            (Forex, "forex:EUR/USD", json!(-1.0)),
            (Index, "index:$SPX", Value::Null),
        ] {
            holds(class, DataProduct::Bars, &bars_of(item, wap));
        }

        // Quotes now and live: one point row, a pair.
        let snap = |halt: Option<f64>| Snapshot {
            ticks: vec![1, 2, 4],
            bid: Some(10.0),
            ask: Some(10.5),
            last: Some(10.2),
            bid_size: Some(100.0),
            ask_size: Some(200.0),
            last_size: Some(3.0),
            volume: Some(5000.0),
            last_at: Some(OPEN - 1),
            halt,
            at: at(OPEN),
            ..Snapshot::default()
        };
        // An index quotes its last alone (paper, 2026-09-30: README).
        let index = Snapshot {
            ticks: vec![4],
            last: Some(6_500.0),
            at: at(OPEN),
            ..Snapshot::default()
        };
        let pair = |class, symbol: &str, halt| {
            let snap = if class == Index {
                index.clone()
            } else {
                snap(halt)
            };
            let row = point(symbol, &snap, class, None).unwrap();
            quote_row(symbol, class, &row, OPEN)
        };
        let bid_ask = TickBidAsk {
            time: at(OPEN),
            attributes: crate::ibapi::market_data::historical::TickAttributeBidAsk {
                bid_past_low: false,
                ask_past_high: false,
            },
            price_bid: 200.0,
            price_ask: 200.1,
            size_bid: 3.0,
            size_ask: 4.0,
        };
        let past = |class, symbol: &str| {
            (
                quote_at((symbol, class, crate::provider()), &bid_ask),
                None::<TradeTick>,
            )
        };
        for (class, symbol, halt) in [
            (Equity, "AAPL", Some(0.0)),
            (Opt, "AAPL261218C00200000", None),
            (Future, "MNQZ26", None),
            (FutureOption, "NQZ26 C30750", None),
            (Crypto, "BTC/USD", None),
            (Index, "$SPX", None),
        ] {
            let mut rows = vec![pair(class, symbol, halt)];
            if class != Index {
                rows.push(past(class, symbol));
            }
            holds(class, DataProduct::Quotes, &rows);
        }

        // Prints: history's and the stream's.
        let last = TickLast {
            time: at(OPEN),
            attributes: crate::ibapi::market_data::historical::TickAttributeLast {
                past_limit: false,
                unreported: false,
            },
            price: 200.5,
            size: 100.0,
            exchange: "NASDAQ".into(),
            special_conditions: "I".into(),
        };
        let live = TickLast {
            time: at(OPEN),
            price: 213.5,
            size: 7.0,
            attributes: crate::ibapi::market_data::historical::TickAttributeLast {
                past_limit: false,
                unreported: false,
            },
            exchange: "ARCA".into(),
            special_conditions: "   I".into(),
        };
        for (class, symbol) in [
            (Equity, "AAPL"),
            (Opt, "AAPL261218C00200000"),
            (Future, "MNQZ26"),
            (Crypto, "BTC/USD"),
        ] {
            let mut rows = vec![print_at((symbol, class, crate::provider()), &last).unwrap()];
            if class != Opt {
                rows.push(print((symbol, class), &live, OPEN).unwrap());
            }
            holds(class, DataProduct::Trades, &rows);
        }

        // Chains: a quoted contract with the model's figures, and a future option's without.
        let model = Some(Greeks {
            iv: Some(0.25),
            delta: Some(0.5),
            gamma: Some(0.01),
            vega: Some(0.2),
            theta: Some(-0.05),
            option_price: Some(6.1),
            underlying_price: Some(200.0),
        });
        let quoted = |model| Snapshot {
            greeks: model,
            ..snap(None)
        };
        let listed = ChainRow::listing("AAPL", "AAPL261218C00200000").unwrap();
        let hundred = Some(Decimal::from(100));
        let row = contract_row(listed, &quoted(model), model, hundred).unwrap();
        holds(Opt, DataProduct::Chains, &[row]);
        let mut future_option = ChainRow::new(
            "NQZ26 C30750".into(),
            "NQZ26",
            "NQ".into(),
            jiff::civil::date(2026, 12, 18),
            Decimal::from(30750),
            OptionRight::Call,
        );
        future_option.facts.multiplier = Some(Decimal::from(20));
        let row = contract_row(future_option, &quoted(None), None, None).unwrap();
        holds(FutureOption, DataProduct::Chains, &[row]);

        // Depth.
        let mut book = Book::default();
        book.apply(&depth(0, 0, 1, 10.0, 1.0));
        book.apply(&depth(0, 0, 0, 10.2, 3.0));
        let mut frame = book.row(OPEN);
        frame["symbol"] = json!("AAPL");
        let rows = depth_rows(&frame, SEEN);
        for class in [Equity, Future, Crypto] {
            holds(class, DataProduct::Depth, &rows);
        }

        // Statistics: an equity's ticks and series, a future's open interest.
        let ticks = generic(
            vec![
                (TickType::High52Week, 260.1),
                (TickType::Low52Week, 169.2),
                (TickType::RtHistoricalVol, 0.22),
                (TickType::OptionImpliedVol, 0.3),
                (TickType::OptionCallOpenInterest, 1_200_000.0),
                (TickType::OptionPutOpenInterest, 1_500_000.0),
                (TickType::OptionCallVolume, 310_000.0),
                (TickType::OptionPutVolume, 280_000.0),
            ],
            Vec::new(),
        );
        let fee_rate = json!({"ts_utc": OPEN, "symbol": "AAPL", "kind": "fee_rate", "close": 0.5});
        let stats = statistics_rows(&body(vec![stats_row("AAPL", &ticks, OPEN), fee_rate]), SEEN);
        holds(Equity, DataProduct::Statistics, &stats);
        let oi = statistics_rows(&body(open_interest("ESZ26", Some(2_150_000.0), OPEN)), SEEN);
        holds(Future, DataProduct::Statistics, &oi);

        // The product reads that state a halt, an auction, a dividend, a headline, a scan.
        let mut halted = status_row(&generic(vec![(TickType::Halted, 2.0)], Vec::new()), OPEN);
        halted["symbol"] = json!("AAPL");
        holds(Equity, DataProduct::Status, &status_rows(&halted, SEEN));
        let auction = generic(
            vec![
                (TickType::AuctionVolume, 120_000.0),
                (TickType::AuctionPrice, 254.9),
                (TickType::AuctionImbalance, 30_000.0),
            ],
            Vec::new(),
        );
        let mut live = imbalance_row(&auction, OPEN);
        live["symbol"] = json!("AAPL");
        holds(Equity, DataProduct::Imbalance, &imbalance_rows(&live, SEEN));
        let dividend = dividend("AAPL", "1.00,1.10,20261109,0.25").unwrap();
        holds(
            Equity,
            DataProduct::CorporateActions,
            &corporate_actions_rows(&body(vec![dividend]), SEEN),
        );
        let article = NewsHeadline {
            time: Some(at(OPEN)),
            provider_code: "BRFG".into(),
            article_id: "BRFG$0a3e".into(),
            headline: "AAPL beats".into(),
            extra_data: Some("A:900001".into()),
        };
        let text = NewsArticleBody {
            article_type: ArticleType::Text,
            article_text: "<p>AAPL</p>".into(),
        };
        let story = news_row("AAPL", &article, Some(&text));
        holds(
            Equity,
            DataProduct::News,
            &news_rows(&body(vec![story]), SEEN),
        );
        let scanned = |contract: Contract| ScannerData {
            rank: 3,
            contract,
            ..ScannerData::default()
        };
        for (class, contract) in [
            (Equity, Contract::stock("AAPL").build()),
            (Index, crate::contract::index_contract("SPX")),
        ] {
            let row = scan_row(
                &scanned(contract),
                class,
                Some("percent_change_gainers"),
                OPEN,
            );
            holds(
                class,
                DataProduct::Screener,
                &screener_rows(&body(vec![row]), SEEN),
            );
        }

        // The listing reads: a contract's search hit, instrument and profile. IB's docs state a
        // `cusip` for bonds alone and no `description` of a match but a stock's.
        let named = |mut details: ContractDetails| {
            details.long_name = format!("{} product", details.contract.symbol);
            details.time_zone_id = "US/Eastern".into();
            details.trading_hours = vec!["20260929:0400-20260929:2000".into()];
            details.liquid_hours = vec!["20260929:0930-20260929:1600".into()];
            details
        };
        let mut option = named(ContractDetails {
            contract: Contract::option(
                "AAPL",
                "20261218".parse().unwrap(),
                200.5,
                crate::ibapi::contracts::OptionRight::Put,
            ),
            underlying_symbol: "AAPL".into(),
            min_tick: 0.01,
            ..ContractDetails::default()
        });
        option.contract.multiplier = Some(100.0);
        let mut future_option = option.clone();
        future_option.contract.security_type = Some(SecurityType::FuturesOption);
        future_option.contract.symbol = "NQ".into();
        future_option.contract.exchange = "CME".into();
        let mut btc = named(ContractDetails {
            contract: Contract::crypto("BTC").build(),
            min_tick: 0.25,
            min_size: Some(0.000_000_01),
            size_increment: Some(0.000_000_01),
            ..ContractDetails::default()
        });
        btc.contract.exchange = "PAXOS".into();
        let spx = named(ContractDetails {
            contract: crate::contract::index_contract("SPX"),
            min_tick: 0.01,
            ..ContractDetails::default()
        });
        let stock = ContractDetails {
            cusip: String::new(),
            ..aapl_details()
        };
        let listings = [
            (Equity, "AAPL", stock),
            (Opt, "AAPL261218P00200500", option),
            (Future, "MNQZ26", named(mnq("MNQZ6", "20261218", 100_005))),
            (FutureOption, "NQZ26 P30750", future_option),
            (Crypto, "BTC/USD", btc),
            (Index, "$SPX", spx),
        ];
        let ticks = generic(
            vec![(TickType::Shortable, 3.0), (TickType::ShortableShares, 9e6)],
            Vec::new(),
        );
        for (class, symbol, details) in &listings {
            let state = if *class == Equity {
                &ticks
            } else {
                &Generic::default()
            };
            let row = instrument(symbol, details, Some(&spxw()), state, OPEN);
            let rows = body(vec![row]);
            holds(
                *class,
                DataProduct::Instrument,
                &instrument_rows(&rows, SEEN),
            );
            holds(*class, DataProduct::Details, &details_rows(&rows, SEEN));
        }
        let described = |contract: Contract, description: &str| {
            let mut contract = contract;
            contract.description = description.into();
            ContractDescription {
                contract,
                derivative_security_types: vec![SecurityType::Option],
            }
        };
        let mut stock = Contract::stock("AAPL").build();
        stock.primary_exchange = "NASDAQ".into();
        let mut coin = Contract::crypto("BTC").build();
        coin.exchange = "PAXOS".into();
        for (class, found) in [
            (Equity, described(stock.clone(), "AAPL INC")),
            (Opt, described(stock, "AAPL INC")),
            (Crypto, described(coin, "")),
            (Index, described(crate::contract::index_contract("SPX"), "")),
        ] {
            let rows = found_rows(&[found], 25, class);
            holds(class, DataProduct::Search, &search_rows(&body(rows), SEEN));
        }
        let rows = future_rows(&[named(mnq("MNQZ6", "20261218", 100_005))], 5);
        holds(Future, DataProduct::Search, &search_rows(&body(rows), SEEN));
    }

    #[tokio::test]
    async fn warm_asks_only_server_time() {
        let fake = Arc::new(crate::fake::FakeTws::default());
        let tws: Arc<dyn Tws> = fake.clone();
        let dial: Dial = Arc::new(move |_| {
            let tws = tws.clone();
            Box::pin(async move { Ok(tws) })
        });
        warm(&dial).await;
        assert_eq!(*fake.time_asked.lock().unwrap(), 1);
        assert!(fake.details_asked.lock().unwrap().is_empty());
        assert!(fake.chains_asked.lock().unwrap().is_empty());
        assert!(fake.computed_asked.lock().unwrap().is_empty());
        assert!(fake.snapshot_asked.lock().unwrap().is_empty());
        assert!(fake.histogram_asked.lock().unwrap().is_empty());
        assert!(fake.tick_asked.lock().unwrap().is_empty());
        assert!(fake.schedule_asked.lock().unwrap().is_empty());
        assert!(fake.singles_asked.lock().unwrap().is_empty());
        assert!(fake.news_asked.lock().unwrap().is_empty());
        assert!(fake.wsh_asked.lock().unwrap().is_empty());
        assert!(fake.smart_asked.lock().unwrap().is_empty());
        assert!(fake.streams.lock().unwrap().is_empty());
    }
}
