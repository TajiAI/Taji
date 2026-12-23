//! Massive's reads: bars through the hub's cache-first history, and what
//! `READS` names past bars, one [`MassiveClient`] call each off the seated
//! client, each class unless the key's plan refused it (`hub::grants`, off one
//! stocks GET and the sockets, `answers`). The plan's own
//! refusal of one read (a timeframe or product it lacks, Benzinga earnings
//! without the add-on) is `NoSource`, so the ask falls through. Live bars and ticks ride the hub's one
//! [`MassiveStream`]: a `realtime` class streams to every subscriber, a
//! `delayed` one serves [`open_ticks`] alone.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::live::{Channel, MassiveStream};
use crate::{ChainFilter, FlowPages, MassiveClient};
use bytes::Bytes;
use chrono::{Datelike, NaiveDate};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::brokerage::data_request::{
    Access, CostClass, Depth, Interval, ProviderCap,
};
use taji_plugin::vendor::brokerage::details::Kind;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::facts::Style;
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::read::OptionPrint;
use taji_plugin::vendor::brokerage::reference::{self, FundamentalKind, knowable};
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, InstrumentClass, OptionRight, QuoteTick, Subject, TradeTick,
};
use tokio::sync::broadcast;

use taji_plugin::Cx;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, bar_start, px};
use taji_plugin::vendor::{
    ClassGrant, Day, Facts, Hotlist, KeyVerdict, Pair, Plan, Pulled, Rows, Seated, Source, Span,
    TickAsk, TickEvent, TickTx, Unit, VendorError, Words, read, ticks,
};

#[cfg(test)]
mod chains_tests;
#[cfg(test)]
mod raw_tests;

pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::History),
    (InstrumentClass::Forex, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Trades, Span::History),
    (InstrumentClass::Option, DataProduct::Trades, Span::History),
    (
        InstrumentClass::Option,
        DataProduct::OptionFlow,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Trades, Span::History),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::History),
    (InstrumentClass::Option, DataProduct::Quotes, Span::History),
    (InstrumentClass::Future, DataProduct::Quotes, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Forex, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (InstrumentClass::Option, DataProduct::Search, Span::History),
    (InstrumentClass::Index, DataProduct::Search, Span::History),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (InstrumentClass::Crypto, DataProduct::Search, Span::History),
    (
        InstrumentClass::Equity,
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
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Status, Span::Now),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        Span::History,
    ),
    (
        InstrumentClass::Option,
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
        DataProduct::Fundamentals,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Earnings,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        Span::History,
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Screener,
        Span::History,
    ),
    (InstrumentClass::Index, DataProduct::Screener, Span::History),
    (
        InstrumentClass::Future,
        DataProduct::Screener,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
    (InstrumentClass::Option, DataProduct::Bars, Span::Live),
    (InstrumentClass::Index, DataProduct::Bars, Span::Live),
    (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
    (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
    (InstrumentClass::Option, DataProduct::Trades, Span::Live),
    (InstrumentClass::Future, DataProduct::Trades, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Equity, DataProduct::Status, Span::Live),
    (InstrumentClass::Equity, DataProduct::Imbalance, Span::Live),
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
    (InstrumentClass::Option, DataProduct::Details, Span::History),
    (InstrumentClass::Index, DataProduct::Details, Span::History),
    (InstrumentClass::Future, DataProduct::Details, Span::History),
    (InstrumentClass::Crypto, DataProduct::Details, Span::History),
];

const BAR: &[&str] = &["vwap", "trade_count"];
const BOOK: &[&str] = &["bid", "ask", "bid_size", "ask_size", "delayed"];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`taji_plugin::vendor::assert_fills`]). An index's
/// aggregates carry no `v`, `vw` or `n`, so its bars fill none; a print's
/// `exchange` is a numeric id Taji does not map, so no class fills it.
pub(crate) const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (InstrumentClass::Equity, DataProduct::Bars, BAR),
    (InstrumentClass::Option, DataProduct::Bars, BAR),
    (InstrumentClass::Future, DataProduct::Bars, &["trade_count"]),
    (InstrumentClass::Crypto, DataProduct::Bars, BAR),
    (InstrumentClass::Forex, DataProduct::Bars, BAR),
    (
        InstrumentClass::Equity,
        DataProduct::Trades,
        &[
            "size",
            "conditions",
            "delayed",
            "last_eligible",
            "off_exchange",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Trades,
        &["size", "conditions", "delayed"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Trades,
        &["size", "delayed"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Trades,
        &["size", "conditions", "delayed"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::OptionFlow,
        &[
            "size",
            "bid", // plan: a quote is Options Advanced; on Developer every `bid` and `ask` is null
            "ask",
            "multiplier",
            "conditions",
        ],
    ),
    // `/v2/last/nbbo` is Stocks Advanced; the history and socket book are the same columns.
    (InstrumentClass::Equity, DataProduct::Quotes, BOOK),
    (
        InstrumentClass::Option,
        DataProduct::Quotes,
        &[
            "bid", // plan: `last_quote` is on a plan with quotes (Options Advanced)
            "ask",
            "bid_size",
            "ask_size",
            "delayed",
            "last", // plan: `last_trade` is on a plan with trades (Options Developer and up)
            "prev_close",
            "change",
            "change_pct",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Quotes,
        &["last", "delayed", "prev_close", "change", "change_pct"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Quotes,
        &["bid", "ask", "bid_size", "ask_size", "delayed", "last"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Quotes,
        &[
            "bid",
            "ask",
            "bid_size",
            "ask_size",
            "delayed",
            "last",
            "prev_close",
            "change",
            "change_pct",
        ],
    ),
    (
        InstrumentClass::Forex,
        DataProduct::Quotes,
        &[
            "bid",
            "ask",
            "bid_size",
            "ask_size",
            "delayed",
            "last",
            "prev_close",
            "change",
            "change_pct",
        ],
    ),
    // Off `/v3/snapshot/options/{underlying}` (Options Starter and up, 15 min late below Advanced);
    // `rho` is not among the snapshot's greeks.
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "multiplier",
            "style",
            "bid", // plan: `last_quote` is on a plan with quotes (Options Advanced)
            "ask",
            "last", // plan: `last_trade` is on a plan with trades (Options Developer and up)
            "volume",
            "open_interest",
            "iv",
            "delta",
            "gamma",
            "theta",
            "vega",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "exchange", "active"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Search,
        &[
            "provider",
            "class",
            "kind",
            "exchange",
            "underlying",
            "expiry_date",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "active"],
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
            "active",
            "underlying",
            "expiry_date",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "active"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "currency",
            "tradable",
            "listed_date",
            "delisted_date",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "multiplier",
            "expiry_date",
            "underlying",
            "strike",
            "right",
            "style",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Instrument,
        &["class", "kind", "tradable"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &[
            "class",
            "kind",
            "exchange",
            "tick_size",
            "min_quantity",
            "tradable",
            "listed_date",
            "expiry_date",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        &["class", "kind", "tradable"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "currency",
            "country",
            "industry",
            "description",
            "headquarters",
            "employees",
            "homepage",
            "cik",
            "figi",
            "logo_url",
            "list_date",
            "tradable",
            "market_cap",
            "shares_outstanding",
        ],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Details,
        &[
            "kind",
            "exchange",
            "expiry_date",
            "underlying",
            "strike",
            "right",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Details,
        &["name", "kind", "tradable"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Details,
        &["name", "kind", "exchange", "expiry_date", "tradable"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Details,
        &["name", "kind", "tradable"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Status,
        &["action", "is_trading"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Status,
        &["action", "is_trading"],
    ),
    // Off `/options/v1/open-interest/underlying`: daily, from 2022-09-01.
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &[
            "call_oi", // plan: Options Advanced; Basic is refused (403 `NOT_AUTHORIZED`)
            "put_oi",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        &["settlement"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Statistics,
        &["open_interest"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        &[
            "announce_date",
            "ex_date",
            "record_date",
            "pay_date",
            "effective_date",
            "amount",
            "currency",
            "ratio_from",
            "ratio_to",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::News,
        &["summary", "url", "author", "source", "image_url"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        &["period_end_date", "fiscal_year", "fiscal_quarter", "value"],
    ),
    // Benzinga earnings are an add-on; its estimates are on the add-on's rows as published.
    (
        InstrumentClass::Equity,
        DataProduct::Earnings,
        &[
            "report_date",
            "timing",
            "fiscal_year",
            "fiscal_period",
            "eps_estimate",
            "eps_actual",
            "eps_surprise",
            "eps_surprise_pct",
            "revenue_estimate",
            "revenue_actual",
            "revenue_surprise",
            "revenue_surprise_pct",
            "verified",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        &["last", "change", "change_pct", "volume", "list"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Screener,
        &["last", "change", "change_pct", "volume"],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Screener,
        &["name", "last", "change", "change_pct"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Screener,
        &["last", "change", "volume"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Imbalance,
        &["indicative_price", "paired_qty", "imbalance_qty", "auction"],
    ),
];

/// The products it reads without `symbols`.
pub(crate) const MARKET_WIDE: &[DataProduct] = &[DataProduct::News];

/// The products read with no class.
pub(crate) const UNCLASSED: &[(DataProduct, Span)] = &[(DataProduct::Ipos, Span::History)];

/// The reads its `details_rows` maps.
pub(crate) const DETAILS_FROM: &[DataProduct] = &[DataProduct::Instrument];

/// A ticker's `type` as Taji's kind: an equity's where the vendor says it,
/// else its class's.
fn kind_of(class: InstrumentClass, vendor_type: &Value) -> Option<Kind> {
    match vendor_type.as_str() {
        Some("CS") => Some(Kind::Stock),
        Some("ETF") => Some(Kind::Etf),
        Some("FUND") => Some(Kind::Fund),
        _ => Kind::of_class(class),
    }
}

/// The `fundamentals` kinds this source serves: each [`crate::KINDS`] word.
pub(crate) const KINDS: &[FundamentalKind] = &[
    FundamentalKind::Income,
    FundamentalKind::Balance,
    FundamentalKind::CashFlow,
    FundamentalKind::Ratios,
    FundamentalKind::ShortInterest,
    FundamentalKind::ShortVolume,
    FundamentalKind::Float,
];

/// The words this source honours that not every provider does.
pub(crate) const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Fundamentals, Span::History, "kind"),
    (DataProduct::Screener, Span::History, "scan"),
    (DataProduct::Screener, Span::History, "list"),
    (DataProduct::Screener, Span::History, "market"),
];

/// Where Massive is asked a hotlist it ranks: after Alpaca, its rows carry
/// price and change.
const HOTLIST_RANK: u8 = 1;

/// The hotlists Massive ranks:
/// `/v2/snapshot/locale/us/markets/stocks/{gainers,losers}`, by percent change
/// over every US listing (api.massive.com/openapi).
pub(crate) const HOTLISTS: &[Hotlist] = &[
    Hotlist {
        list: "percent_change_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "gainers")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "losers")],
    },
];

/// Massive's bars row.
static CAP: ProviderCap = ProviderCap {
    // `/v2/aggs` and `/futures/v1/aggs`, each class unless the key's plan
    // refuses it (`hub::grants`).
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Option,
        InstrumentClass::Index,
        InstrumentClass::Future,
        InstrumentClass::Crypto,
        InstrumentClass::Forex,
    ],
    intervals: &Interval::ALL,
    first: &[],
    narrowed: &[],
    // Stock flat files reach back to 2003-09-10 (`plugins/massive/ARCHITECTURE.md`),
    // index aggregates to 2023-02-14 (`plugins/massive/README.md` § Data).
    depth: &[
        (
            InstrumentClass::Index,
            Interval::OneMinute,
            Depth::Since(1_676_332_800),
        ),
        (
            InstrumentClass::Equity,
            Interval::OneMinute,
            Depth::Since(1_063_152_000),
        ),
        (
            InstrumentClass::Equity,
            Interval::Daily,
            Depth::Since(1_063_152_000),
        ),
    ],
    // `adjusted=false|true`.
    adjustments: &[Adjustment::Raw, Adjustment::Split],
    volumeless: &[],
    cost: CostClass::Free,
    // The measured Basic cap; a subscribed class is unlimited, and the
    // client paces only after a 429. It ranks Massive after the unmetered
    // providers.
    rate_per_min: 5,
    // 5m and 30m in every class but its index; equity 1h and 4h on extended,
    // crypto's every tier, futures' and forex's 1h (`plugins/massive/README.md`).
    native: &[
        (
            InstrumentClass::Equity,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Equity,
            &[EquitySession::Extended],
            &[Interval::Hour, Interval::FourHour],
        ),
        (
            InstrumentClass::Option,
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
        (
            InstrumentClass::Forex,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour, Interval::Hour],
        ),
    ],
    clip_s: &[],
    basisless: false,
    forms_day: true,
};

/// What Massive declares.
pub static FACTS: Facts = Facts {
    id: "massive",
    seat: taji_plugin::vendor::Seat::Key { anew: false },
    reads: READS,
    fills: FILLS,
    words: WORDS,
    unclassed: UNCLASSED,
    market_wide: MARKET_WIDE,
    kinds: KINDS,
    hotlists: HOTLISTS,
    details_from: DETAILS_FROM,
    // An option's minutes from 07:30 ET (README, 2026-12-01).
    sessions: &[
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Extended,
            &[DataProduct::Bars, DataProduct::Trades],
        ),
        (
            InstrumentClass::Option,
            taji_plugin::vendor::brokerage::EquitySession::Extended,
            &[DataProduct::Bars],
        ),
    ],
    formats: &FORMATS,
    permits: 2 * taji_plugin::vendor::SOCKETS,
    grants_first: true,
    gated: &InstrumentClass::ALL,
    now_only: &[
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Option, DataProduct::Search),
        (InstrumentClass::Index, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Crypto, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Option, DataProduct::Details),
        (InstrumentClass::Index, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Crypto, DataProduct::Screener),
        (InstrumentClass::Index, DataProduct::Screener),
        (InstrumentClass::Future, DataProduct::Screener),
        (InstrumentClass::Future, DataProduct::Status),
        (InstrumentClass::Equity, DataProduct::Status),
        (InstrumentClass::Equity, DataProduct::Ipos),
        (InstrumentClass::Index, DataProduct::Ipos),
        (InstrumentClass::Future, DataProduct::Ipos),
        (InstrumentClass::Option, DataProduct::Ipos),
        (InstrumentClass::Crypto, DataProduct::Ipos),
        (InstrumentClass::FutureOption, DataProduct::Ipos),
        (InstrumentClass::Forex, DataProduct::Ipos),
    ],
    parse,
    rows,
    bars: Some((crate::BARS_FORMAT, bars)),
    bars_cap: Some(&CAP),
    stamps_book: true,
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// `raw`'s typed rows of `product`.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    use reference_rows as map;
    match product {
        DataProduct::Instrument => Rows::Instrument(map::instrument_rows(raw, seen)),
        DataProduct::Search => Rows::Search(map::search_rows(raw, seen)),
        DataProduct::Details => Rows::Details(map::details_rows(raw, seen)),
        DataProduct::Fundamentals => Rows::Fundamentals(map::fundamentals_rows(raw, seen)),
        DataProduct::News => Rows::News(map::news_rows(raw, seen)),
        DataProduct::Ipos => Rows::Ipos(map::ipos_rows(raw, seen)),
        DataProduct::CorporateActions => {
            Rows::CorporateActions(map::corporate_actions_rows(raw, seen))
        }
        DataProduct::Earnings => Rows::Earnings(map::earnings_rows(raw, seen)),
        DataProduct::Screener => Rows::Screener(map::screener_rows(raw, seen)),
        DataProduct::Statistics => Rows::Statistics(map::statistics_rows(raw, seen)),
        DataProduct::Status => Rows::Status(map::status_rows(raw, seen)),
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
    crate::parse_bars(format, pages, item, pulled.timeframe).map_err(|e| e.to_string())
}

/// Massive as a [`Source`]: its one seat, what a link's check probed
/// through, and where a test dials.
#[derive(Default)]
pub struct Massive {
    seat: Mutex<Seat>,
    /// The client and stream an accepted check probed through, held for the
    /// next seat on its key: it takes the stream (a second socket on a cluster
    /// kills one), and the client keeps the login's budgets alive into the
    /// seat's, the check's GET and every Basic class it learned with them.
    checked: Mutex<Option<(Arc<MassiveClient>, Arc<MassiveStream>)>>,
    /// Where a client dials in a test; `None` is the vendor.
    url: Option<String>,
    /// Where the stream dials in a test (real-time, delayed); `None` is the
    /// vendor's ([`hosts`]).
    ws: Option<(String, String)>,
    /// How long a test's socket may take per handshake frame; `None` is
    /// [`crate::live::HANDSHAKE`].
    handshake: Option<std::time::Duration>,
}

/// The one client bars, products and the REST probe share, and the one
/// stream every socket and the socket probe go through.
#[derive(Default)]
struct Seat {
    client: Option<Arc<MassiveClient>>,
    stream: Option<Arc<MassiveStream>>,
}

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Massive {
    /// A Massive whose client dials `url` and whose stream dials `ws`, else a
    /// closed local port, never the vendor. Tests only.
    #[must_use]
    pub fn at(url: String, ws: Option<(String, String)>) -> Self {
        let closed = || {
            (
                "ws://127.0.0.1:9".to_string(),
                "ws://127.0.0.1:9".to_string(),
            )
        };
        Self {
            url: Some(url),
            ws: Some(ws.unwrap_or_else(closed)),
            ..Self::default()
        }
    }

    /// Its sockets given up after `wait` per handshake frame. Tests only.
    #[must_use]
    pub fn handshake(self, wait: std::time::Duration) -> Self {
        Self {
            handshake: Some(wait),
            ..self
        }
    }

    /// Where its client dials.
    fn base(&self) -> &str {
        self.url.as_deref().unwrap_or(crate::BASE_URL)
    }

    /// Where its stream dials (real-time, delayed).
    fn sockets(&self) -> (String, String) {
        self.ws.clone().unwrap_or_else(hosts)
    }

    fn client(&self, login: Login) -> MassiveClient {
        MassiveClient::new(login, self.base())
    }

    fn live(&self, login: Login) -> MassiveStream {
        MassiveStream::with_waits(
            login,
            self.sockets(),
            crate::live::READ_DEADLINE,
            self.handshake.unwrap_or(crate::live::HANDSHAKE),
        )
    }

    /// Seat `client` alone, no stream. Tests only.
    #[cfg(test)]
    pub(crate) fn seat_client(&self, client: MassiveClient) {
        lock(&self.seat).client = Some(Arc::new(client));
    }

    /// The seated client.
    fn seated(&self) -> Result<Arc<MassiveClient>, VendorError> {
        lock(&self.seat)
            .client
            .clone()
            .ok_or(VendorError::NoStoredCredentials)
    }

    /// The seated stream.
    pub fn stream(&self) -> Option<Arc<MassiveStream>> {
        lock(&self.seat).stream.clone()
    }
}

#[taji_plugin::async_trait]
impl Source for Massive {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// Its one client over the login the hub admitted (bars, products and
    /// the probe share the login's budgets) and its one stream: the held one
    /// while the login is the same, else the one an accepted check probed
    /// through when it is this login's, else a new one, the old one ended so
    /// its consumers lapse; `kept` where the held one stays. With no login a
    /// read answers `not_linked`.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let login = cx.login(None);
        let checked = lock(&self.checked).take();
        let mut seat = lock(&self.seat);
        let (stream, kept) = match (&login, seat.stream.take()) {
            (Some(login), Some(held)) if held.same_login(login.id()) => (Some(held), true),
            (login, held) => {
                if let Some(held) = held {
                    held.end("the massive key changed");
                }
                let stream = login.as_ref().map(|login| {
                    (checked.as_ref())
                        .map(|(_, stream)| stream.clone())
                        .filter(|checked| checked.same_login(login.id()))
                        .unwrap_or_else(|| Arc::new(self.live(login.clone())))
                });
                (stream, false)
            }
        };
        let client = login.map(|login| Arc::new(self.client(login)));
        if let Some(client) = client.as_ref().filter(|c| c.warms()) {
            cx.keep_warm(client, crate::WARM_EVERY, |c| async move {
                c.warm().await;
            });
        }
        seat.client.clone_from(&client);
        seat.stream.clone_from(&stream);
        let (client, stream) = client.zip(stream)?;
        Some(Seated {
            history: Some(client),
            live: Some(stream),
            kept,
        })
    }

    /// Through the seated client and stream; nothing while none is seated or
    /// where no class answered.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        let (client, stream) = {
            let seat = lock(&self.seat);
            (seat.client.clone(), seat.stream.clone())
        };
        let (client, stream) = client.zip(stream)?;
        let plan = verdict(answers(&client, &stream).await).1;
        plan.values().any(Option::is_some).then_some(plan)
    }

    fn error(&self, _item: &Subject, e: BrokerageError) -> VendorError {
        error(e)
    }

    /// [`verdict`] on [`answers`]. The stream is the seated one when it is
    /// this login's, else a new one.
    async fn check(&self, login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        let client = Arc::new(self.client(login.clone()));
        let stream = (self.stream())
            .filter(|held| held.same_login(login.id()))
            .unwrap_or_else(|| Arc::new(self.live(login.clone())));
        let (verdict, plan) = verdict(answers(&client, &stream).await);
        if verdict == KeyVerdict::Accepted {
            *lock(&self.checked) = Some((client, stream));
        }
        Some((verdict, Some(plan)))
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

    fn stream_spend(&self) -> Option<(String, Spend)> {
        self.stream().map(|stream| (stream.label(), stream.spend()))
    }

    fn rate_limits(&self) -> Vec<(String, Vec<Spend>)> {
        crate::rate_limits()
    }

    /// The hosts of the three URLs it dials.
    fn hosts(&self) -> Vec<String> {
        let (realtime, delayed) = self.sockets();
        [self.base(), &realtime, &delayed]
            .into_iter()
            .filter_map(|url| Some(reqwest::Url::parse(url).ok()?.host_str()?.to_owned()))
            .collect()
    }
}

/// The vendor's real-time and delayed socket hosts; in a test a closed local
/// port, never the vendor.
fn hosts() -> (String, String) {
    if cfg!(test) {
        let closed = "ws://127.0.0.1:9".to_string();
        return (closed.clone(), closed);
    }
    (
        crate::live::REALTIME_WS.into(),
        crate::live::DELAYED_WS.into(),
    )
}

/// One class's probe: the REST answer (past stocks, its socket's reading),
/// the sockets', and the vendor's words for a non-200.
pub(crate) type Answer = (Option<Access>, Option<Access>, Option<String>);

/// What a key's plan grants, off one REST GET and the sockets, which spend no
/// GET budget: a Basic key's 5 a minute per class would be gone in one link
/// if every class were asked (`plugins/massive/README.md`). Stocks history is
/// every plan's floor, so a stocks GET alone checks the key; only a key it
/// served has its sockets asked, each cluster's answer standing for its
/// class's REST too: a socket that takes the key is a paid class, one that
/// refuses it Basic, whose REST budget is held to Basic's at once and whose
/// history is two years in every class but the index (unmeasured: its first
/// read learns). A class no socket answers (forex) is learned by its first read.
async fn answers(
    client: &MassiveClient,
    stream: &Arc<MassiveStream>,
) -> BTreeMap<InstrumentClass, Answer> {
    let (rest, words) = client.probe_class(InstrumentClass::Equity).await;
    let mut answers = BTreeMap::from([(InstrumentClass::Equity, (rest, None, words))]);
    if rest != Some(Access::History) {
        return answers;
    }
    let mut sockets = tokio::task::JoinSet::new();
    for class in crate::CLASSES {
        if let Some(cluster) = crate::live::Cluster::of(class) {
            let stream = stream.clone();
            sockets.spawn(async move { (class, stream.probe(cluster).await) });
        }
    }
    while let Some(Ok((class, socket))) = sockets.join_next().await {
        if socket == Some(Access::History) {
            client.basic(class);
        }
        if class == InstrumentClass::Equity {
            if let Some(answer) = answers.get_mut(&class) {
                answer.1 = socket;
            }
            continue;
        }
        let rest = match socket {
            Some(Access::History) if class == InstrumentClass::Index => None,
            Some(_) => Some(Access::History),
            None => None,
        };
        answers.insert(class, (rest, socket, None));
    }
    answers
}

/// What one class's probe grants; `None` where it learned nothing (REST or
/// the sockets never answered), so the class keeps its prior. Both sockets
/// refusing the key is Basic: history for two years (index unmeasured). The
/// delayed socket takes no bars (`live.rs`).
fn grant(
    class: InstrumentClass,
    rest: Option<Access>,
    socket: Option<Access>,
) -> Option<ClassGrant> {
    let access = match rest? {
        Access::History => socket?,
        _ => Access::Refused,
    };
    Some(ClassGrant {
        access: Some(access),
        depth: (access == Access::History && class != InstrumentClass::Index)
            .then_some(Depth::Rolling(730)),
        products: match access {
            Access::Delayed { .. } => BTreeMap::from([(DataProduct::Bars, Access::History)]),
            _ => BTreeMap::new(),
        },
    })
}

/// The key's verdict off the REST answers alone, and each class's grant.
pub fn verdict(answers: BTreeMap<InstrumentClass, Answer>) -> (KeyVerdict, Plan) {
    let verdict = if answers
        .values()
        .any(|(rest, _, _)| *rest == Some(Access::History))
    {
        KeyVerdict::Accepted
    } else {
        answers
            .values()
            .find_map(|(_, _, words)| words.clone())
            .map_or(KeyVerdict::Unreachable, KeyVerdict::Refused)
    };
    let classes = answers
        .into_iter()
        .map(|(class, (rest, socket, _))| (class, grant(class, rest, socket)))
        .collect();
    (verdict, classes)
}

/// One live product for one symbol off the seated stream: index `quotes` are
/// its value channel, equity `status` LULD and `imbalance` NOI. A quote is a
/// [`quote_row`] pair, a print a trade at its `t`; an LULD or NOI element its
/// [`element_event`].
fn open_ticks(
    massive: &Massive,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let channel = match (ask.class, ask.product) {
        (InstrumentClass::Index, DataProduct::Quotes) => Channel::Value,
        (_, DataProduct::Quotes) => Channel::Quote,
        (_, DataProduct::Trades) => Channel::Trade,
        (InstrumentClass::Equity, DataProduct::Status) => Channel::Luld,
        (InstrumentClass::Equity, DataProduct::Imbalance) => Channel::Noi,
        (_, product) => return Err(VendorError::NoSource(product.wire().to_string())),
    };
    let stream = massive.stream().ok_or(VendorError::NoStoredCredentials)?;
    let (item, class, symbol) = (ask.asked.clone(), ask.class, ask.asked.key());
    let delayed = delayed(cx, class);
    Ok(cx.spawn(async move {
        let end = match stream.subscribe_ticks(channel, &item) {
            Err(e) => Some(TickEvent::Lapsed(e.to_string())),
            Ok(ticks) => {
                relay_ticks(ticks, &tx, &symbol, class, channel, delayed)
                    .await
                    .0
            }
        };
        if let Some(end) = end {
            let _ = tx.send(end);
        }
    }))
}

async fn relay_ticks(
    mut ticks: broadcast::Receiver<Value>,
    tx: &TickTx,
    symbol: &str,
    class: InstrumentClass,
    channel: Channel,
    delayed: bool,
) -> (Option<TickEvent>, u64) {
    let mut lagged = 0u64;
    loop {
        match ticks.recv().await {
            Ok(element) if element["ev"] == "status" => {
                return (
                    Some(ended(element["message"].as_str().unwrap_or_default())),
                    lagged,
                );
            }
            Ok(element) => {
                let now = ticks::now_ns();
                let of = (symbol, class);
                let events: Vec<TickEvent> = match channel {
                    Channel::Value | Channel::Quote => {
                        ticks::events(quote_row(of, &element, delayed, now)).collect()
                    }
                    Channel::Trade => print(of, &element, delayed, now)
                        .map(TickEvent::Trade)
                        .into_iter()
                        .collect(),
                    _ => element_event(channel, &element, now).into_iter().collect(),
                };
                for event in events {
                    if tx.send(event).is_err() {
                        return (None, lagged);
                    }
                }
            }
            Err(broadcast::error::RecvError::Lagged(n)) => {
                lagged = lagged.saturating_add(n);
                log::warn!("massive tick relay lagged by {n} frames for {symbol}");
            }
            Err(broadcast::error::RecvError::Closed) => {
                return (
                    Some(TickEvent::Lapsed("the Massive socket closed".to_string())),
                    lagged,
                );
            }
        }
    }
}

/// How a tick task ends on the client's status `message`: `auth_failed` is
/// what the client closes the cluster with once both its hosts refuse the
/// key, a plan refusal; anything else lapses.
fn ended(message: &str) -> TickEvent {
    if message.starts_with("auth_failed") {
        TickEvent::PlanRefused(format!("massive: {message}"))
    } else {
        TickEvent::Lapsed(message.to_string())
    }
}

/// A socket print (`T`, `XT`) of `(symbol, class)` at its `t` (ms), taken at
/// `now`; an equity's `last_eligible` off its `c`.
pub fn print(
    (symbol, class): (&str, InstrumentClass),
    element: &Value,
    delayed: bool,
    now: i64,
) -> Option<TradeTick> {
    let at = element["t"].as_i64().map(|ms| ms * 1_000_000);
    let of = (symbol, class, crate::provider());
    let print = ticks::print(element, of, ("p", "s", "c"), (at, now));
    print.map(|print| TradeTick {
        delayed: Some(delayed),
        last_eligible: (class == InstrumentClass::Equity)
            .then(|| equity_last_eligible(&print.conditions)),
        off_exchange: off_exchange(class, &element["x"], &element["trfi"]),
        ..print
    })
}

/// Whether a stock print was reported to a FINRA facility: it carries a TRF id
/// or its exchange is 4 (ADF) or 62 (ORF), the `type: TRF` rows of
/// `/v3/reference/exchanges`. Any other class's exchange ids are not that
/// table's, so they state nothing.
fn off_exchange(class: InstrumentClass, exchange: &Value, trf: &Value) -> Option<bool> {
    (class == InstrumentClass::Equity)
        .then(|| !trf.is_null() || matches!(exchange.as_i64(), Some(4 | 62)))
}

/// Whether a stock print with Massive's condition `codes` sets the
/// consolidated last: none of them is a "No" in the Update Last column of
/// `massive.com/glossary/us/stocks/conditions-indicators` (fetched 2026-12-01).
/// A "No" footnoted first-trade-of-the-day is a No: a stop reads a live last.
fn equity_last_eligible(codes: &[String]) -> bool {
    const NOT_LAST: [&str; 16] = [
        "2", "5", "7", "10", "12", "13", "15", "16", "20", "21", "22", "29", "33", "37", "52", "53",
    ];
    !codes.iter().any(|c| NOT_LAST.contains(&c.as_str()))
}

/// One socket quote element as `(symbol, class)`'s pair taken at `now`: an
/// index `V`'s value as its trade, a `Q` or `XQ` its book, each at the
/// element's `t` (ms).
fn quote_row(
    (symbol, class): (&str, InstrumentClass),
    element: &Value,
    delayed: bool,
    now: i64,
) -> Pair {
    let times = (element["t"].as_i64().map(|ms| ms * 1_000_000), now);
    let num = |key: &str| px::from_json(&element[key]);
    let of = (symbol, class, crate::provider());
    let quote = ticks::quote_tick(
        of,
        [num("bp"), num("ap"), num("bs"), num("as")],
        times,
        Some(delayed),
    )
    .filter(|q| q.bid_price.is_some() || q.ask_price.is_some());
    let trade =
        num("val").and_then(|price| ticks::trade_tick(of, (price, None), times, Some(delayed)));
    (quote, trade)
}

/// An LULD element as its status frame, an NOI its imbalance frame, each
/// through its mapper, received at `now` (ns): the mapper takes the second,
/// rounded up so a row is never initiated before Taji held it.
fn element_event(channel: Channel, element: &Value, now: i64) -> Option<TickEvent> {
    let seen = now.div_euclid(1_000_000_000) + i64::from(now.rem_euclid(1_000_000_000) > 0);
    match channel {
        Channel::Luld => ticks::batched(
            "massive LULD",
            reference::status::to_batch(&reference_rows::status_rows(element, seen)),
        ),
        Channel::Noi => ticks::batched(
            "massive NOI",
            reference::imbalance::to_batch(&reference_rows::imbalance_rows(element, seen)),
        ),
        _ => None,
    }
}

/// A Massive answer in the hub's words: a plan refusal of a product is
/// `PlanRefused`; one of a data timeframe (a depth, not the product's), a span
/// or a read the client refuses before any GET, and a ticker the vendor holds
/// nothing for are `NoSource`, which the next provider may answer; any other
/// refusal is the vendor's.
pub(crate) fn error(e: BrokerageError) -> VendorError {
    if let Some(words) = crate::plan(&e) {
        return if words.contains("timeframe") {
            VendorError::NoSource(format!("massive: {words}"))
        } else {
            VendorError::PlanRefused(format!("massive: {words}"))
        };
    }
    match e {
        BrokerageError::Unsupported(words) | BrokerageError::NotFound(words) => {
            VendorError::NoSource(words)
        }
        e => taji_plugin::vendor::vendor_error(e),
    }
}

/// `item`'s snapshot ([`MassiveClient::quote`]) as its pair.
async fn quote(massive: &Massive, cx: &Cx, item: &Subject, now: i64) -> Result<Pair, VendorError> {
    let Some(class) = item.class() else {
        return Err(VendorError::NoSource(format!("massive quotes no {item}")));
    };
    let body = cx
        .call(async { massive.seated()?.quote(item).await.map_err(error) })
        .await?;
    Ok(snapshot_row(
        &item.key(),
        class,
        &body,
        delayed(cx, class),
        now,
    ))
}

/// The equity `item`'s forming day off its single-ticker snapshot, for the
/// session opening at `open`; a plan that refuses it is an `Err`.
async fn forming_day(
    massive: &Massive,
    cx: &Cx,
    item: &Subject,
    open: i64,
) -> Result<Option<Day>, VendorError> {
    let snapshot = cx
        .call(async { massive.seated()?.day_snapshot(item).await.map_err(error) })
        .await?;
    Ok(day_of(&snapshot, open))
}

/// The snapshot's `day` where `as_of` (the last trade's second, else
/// `updated`'s ns) is at or after `open` on its ET date, as sent: yesterday's
/// figures, the cleared state and a pre-market print (updates start at 4:00 AM
/// ET, its `day` not stated) all fall before it.
fn day_of(snapshot: &Value, open: i64) -> Option<Day> {
    let second = |t: &Value| t.as_i64().map(|ns| ns.div_euclid(1_000_000_000));
    let as_of = second(&snapshot["lastTrade"]["t"]).or_else(|| second(&snapshot["updated"]))?;
    let date = |at| {
        let at = jiff::Timestamp::from_second(at).ok()?;
        Some(at.in_tz("America/New_York").ok()?.date())
    };
    if as_of < open || date(as_of)? != date(open)? {
        return None;
    }
    let figure = |key| px::from_json(&snapshot["day"][key]);
    Some(Day {
        bar: OHLCV {
            time: bar_start(open, Timeframe::Daily),
            open: figure("o")?,
            high: figure("h")?,
            low: figure("l")?,
            close: figure("c")?,
            volume: figure("v")?,
            ..OHLCV::default()
        },
        provider: crate::provider(),
        as_of,
    })
}

/// Whether the key's plan serves `class` late.
fn delayed(cx: &Cx, class: InstrumentClass) -> bool {
    matches!(cx.access(class, None), Some(Access::Delayed { .. }))
}

/// One `/v3/trades` or `/futures/v1/trades` row as its tick at the class's
/// stamp (ns), `price`, `size` and `conditions` (`api.massive.com/openapi`,
/// fetched 2026-10-15; a future's print has none) and a stock's `off_exchange`;
/// `None` without a stamp or a price.
fn print_at(of: ticks::Of<'_>, print: &Value) -> Option<TradeTick> {
    let ts = print[crate::stamp_key(of.1, true)].as_i64()?;
    ticks::print(print, of, ("price", "size", "conditions"), (Some(ts), ts)).map(|tick| TradeTick {
        off_exchange: off_exchange(of.1, &print["exchange"], &print["trf_id"]),
        ..tick
    })
}

/// One `/v3/quotes` or `/futures/v1/quotes` row as its tick at the class's
/// stamp (ns), off `bid_price`, `ask_price`, `bid_size`, `ask_size` (the same
/// schema); `None` without a stamp or any side.
fn quote_at(of: ticks::Of<'_>, quote: &Value) -> Option<QuoteTick> {
    let ts = quote[crate::stamp_key(of.1, false)].as_i64()?;
    let sides = ["bid_price", "ask_price", "bid_size", "ask_size"];
    let book = sides.map(|key| px::from_json(&quote[key]));
    ticks::quote_tick(of, book, (Some(ts), ts), None)
}

/// `pages` as `symbol`'s prints ascending, and whether the answer is clamped.
/// Each is [`print_at`]'s tick with the quote [`quote_at`] reads from the last of its
/// contract's quotes at or before its stamp (none before the first, none at all
/// without `quotes`) and the contract's `shares_per_contract`. When any list is
/// clamped the answer is cut at the earliest last second among them, so no
/// contract is read past where another stopped.
fn flow_prints(symbol: &str, pages: FlowPages) -> (Vec<Option<OptionPrint>>, bool) {
    let of = (symbol, InstrumentClass::Option, crate::provider());
    let stamp = |row: &Value| row[crate::stamp_key(InstrumentClass::Option, true)].as_i64();
    let lists = pages
        .trades
        .iter()
        .map(|(_, rows, clamped)| (rows, *clamped));
    let lists =
        lists.chain((pages.quotes.iter().flatten()).map(|(_, (rows, clamped))| (rows, *clamped)));
    let clamped = lists.clone().any(|(_, clamped)| clamped);
    let cut = lists
        .filter(|(_, clamped)| *clamped)
        .filter_map(|(rows, _)| rows.last().and_then(stamp))
        .map(|ns| ns.div_euclid(1_000_000_000))
        .min();
    let multipliers: BTreeMap<&str, Option<rust_decimal::Decimal>> = pages
        .contracts
        .iter()
        .filter_map(|c| {
            Some((
                c["ticker"].as_str()?,
                px::from_json(&c["shares_per_contract"]),
            ))
        })
        .collect();
    let mut out = Vec::new();
    for (ticker, prints, _) in &pages.trades {
        let quotes: Vec<QuoteTick> = (pages.quotes.iter().flatten())
            .filter(|(t, _)| *t == ticker)
            .flat_map(|(_, (rows, _))| rows)
            .filter_map(|q| quote_at(of, q))
            .collect();
        let contract = ticker.trim_start_matches("O:");
        let multiplier = multipliers.get(ticker.as_str()).copied().flatten();
        for print in prints {
            let at = stamp(print);
            if cut.is_some_and(|cut| at.is_some_and(|ns| ns.div_euclid(1_000_000_000) >= cut)) {
                continue;
            }
            let tick = print_at(of, print).map(|tick| {
                let standing = quotes
                    .partition_point(|q| q.ts_init <= tick.ts_init)
                    .checked_sub(1)
                    .map(|i| &quotes[i]);
                OptionPrint {
                    symbol: symbol.to_string(),
                    contract: contract.to_string(),
                    price: tick.price,
                    size: tick.size,
                    bid: standing.and_then(|q| q.bid_price),
                    ask: standing.and_then(|q| q.ask_price),
                    multiplier,
                    exchange: None,
                    conditions: print
                        .get("conditions")
                        .is_some_and(|c| !c.is_null())
                        .then_some(tick.conditions),
                    ts_event: tick.ts_event.unwrap_or(tick.ts_init),
                    ts_init: tick.ts_init,
                    delayed: None,
                }
            });
            out.push((at.unwrap_or(i64::MAX), tick));
        }
    }
    out.sort_by_key(|(at, _)| *at);
    (out.into_iter().map(|(_, tick)| tick).collect(), clamped)
}

/// A point quote body (`MassiveClient::quote`) as `symbol`'s pair taken at
/// `now`, in the keys `api.massive.com/openapi` names (fetched 2026-12-02):
/// an equity's `/v2/last/nbbo` `p` bid, `P` ask, `s` and `S` their sizes at
/// `t` (ns), no print; an option's `last_quote` bid and ask at its
/// `last_updated` (ns) and its `last_trade.price`, undated; a future's or a
/// pair's `last_quote` book with sizes and `last_trade` price and size, each
/// at its `last_updated` (ns); an index's `value` at its `last_updated`. The day is
/// `previous_close`, `change` and `change_percent` of a contract's `day` and of an
/// index's, a coin's or a pair's `session`; a future's `session` states a settlement
/// and no close, so its is left.
fn snapshot_row(
    symbol: &str,
    class: InstrumentClass,
    body: &Value,
    delayed: bool,
    now: i64,
) -> Pair {
    let num = px::from_json;
    let of = (symbol, class, crate::provider());
    let q = &body["last_quote"];
    let (quote, trade) = match class {
        InstrumentClass::Option => {
            let book = [num(&q["bid"]), num(&q["ask"]), None, None];
            let times = (q["last_updated"].as_i64(), now);
            let trade = num(&body["last_trade"]["price"])
                .and_then(|price| ticks::trade_tick(of, (price, None), (None, now), Some(delayed)));
            (ticks::quote_tick(of, book, times, Some(delayed)), trade)
        }
        InstrumentClass::Equity => {
            let book = [
                num(&body["p"]),
                num(&body["P"]),
                num(&body["s"]),
                num(&body["S"]),
            ];
            let times = (body["t"].as_i64(), now);
            (ticks::quote_tick(of, book, times, Some(delayed)), None)
        }
        InstrumentClass::Future | InstrumentClass::Crypto | InstrumentClass::Forex => {
            let book = [
                num(&q["bid"]),
                num(&q["ask"]),
                num(&q["bid_size"]),
                num(&q["ask_size"]),
            ];
            let quote =
                ticks::quote_tick(of, book, (q["last_updated"].as_i64(), now), Some(delayed));
            let t = &body["last_trade"];
            let trade = num(&t["price"]).and_then(|price| {
                let times = (t["last_updated"].as_i64(), now);
                ticks::trade_tick(of, (price, num(&t["size"])), times, Some(delayed))
            });
            (quote, trade)
        }
        InstrumentClass::Index => {
            let times = (body["last_updated"].as_i64(), now);
            let trade = num(&body["value"])
                .and_then(|price| ticks::trade_tick(of, (price, None), times, Some(delayed)));
            (None, trade)
        }
        InstrumentClass::FutureOption => (None, None),
    };
    let session = match class {
        InstrumentClass::Option => &body["day"],
        InstrumentClass::Index | InstrumentClass::Crypto | InstrumentClass::Forex => {
            &body["session"]
        }
        InstrumentClass::Equity | InstrumentClass::Future | InstrumentClass::FutureOption => {
            &Value::Null
        }
    };
    let day = ["previous_close", "change", "change_percent"].map(|key| num(&session[key]));
    (
        QuoteTick::with_day(quote, of, day, now, Some(delayed)),
        trade,
    )
}

/// Each leg's contract snapshot onto its row, one contract a call
/// (`GET /v3/snapshot/options/{underlying}/{contract}`); a contract the vendor
/// holds nothing for stays a listing.
async fn quote_legs(massive: &Massive, cx: &Cx, rows: &mut [ChainRow]) -> Result<(), VendorError> {
    let client = massive.seated()?;
    for row in rows {
        let item =
            Subject::of_row(InstrumentClass::Option, &row.contract).map_err(VendorError::Vendor)?;
        match cx
            .call(async { client.quote(&item).await.map_err(error) })
            .await
        {
            Ok(snapshot) => {
                if let Err(why) = quoted(row, &snapshot) {
                    log::warn!("massive: {} stays a listing ({why})", row.contract);
                }
            }
            Err(VendorError::NoSource(_) | VendorError::PlanRefused(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// One product off the seated client: a point product's body, else a range
/// product's `rows` over the whole ask. `get/bars` is the hub's history,
/// never here.
async fn read(massive: &Massive, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    let item =
        || (ask.asked.clone()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()));
    let range = || match (ask.from, ask.to) {
        (Some(from), Some(to)) => Ok((from, to)),
        _ => Err(VendorError::Vendor("from and to are required".into())),
    };
    let client = massive.seated()?;
    let rows = match ask.product {
        DataProduct::Trades => {
            let (item, (from, to)) = (item()?, range()?);
            let symbol = item.key();
            let (prints, clamped) = cx
                .call(async { client.trades(&item, from, to).await.map_err(error) })
                .await?;
            let of = (symbol.as_str(), ask.class, crate::provider());
            let rows = ticks::span_rows(of, ask.product, prints.iter().map(|p| print_at(of, p)));
            return Ok(json!({ "rows": rows, "clamped": clamped }));
        }
        DataProduct::OptionFlow => {
            let (item, (from, to)) = (item()?, range()?);
            let symbol = item.key();
            let underlying = symbol.replace('$', "");
            let pages = cx
                .call(async {
                    client
                        .option_flow(&underlying, from, to)
                        .await
                        .map_err(error)
                })
                .await?;
            let (prints, clamped) = flow_prints(&symbol, pages);
            let of = (symbol.as_str(), ask.class, crate::provider());
            let rows = ticks::span_rows(of, ask.product, prints);
            return Ok(json!({ "rows": rows, "clamped": clamped }));
        }
        DataProduct::Quotes => {
            let item = item()?;
            let symbol = item.key();
            let (quotes, clamped) = match (ask.from, ask.to, ask.limit) {
                (None, Some(to), Some(n)) => (
                    cx.call(async { client.quote_tail(&item, to, n).await.map_err(error) })
                        .await?,
                    false,
                ),
                _ => {
                    let (from, to) = range()?;
                    cx.call(async { client.quotes(&item, from, to).await.map_err(error) })
                        .await?
                }
            };
            let of = (symbol.as_str(), ask.class, crate::provider());
            let rows = ticks::span_rows(of, ask.product, quotes.iter().map(|q| quote_at(of, q)));
            return Ok(json!({ "rows": rows, "clamped": clamped }));
        }
        // A `ratios` ask is the vendor's ratios and the three statements, the
        // kernel's ratios off them: joined, each row of its own `kind`, so no
        // raw answer.
        DataProduct::Fundamentals => {
            let item = item()?;
            let mut rows = Vec::new();
            for kind in [
                FundamentalKind::Income,
                FundamentalKind::Balance,
                FundamentalKind::CashFlow,
                FundamentalKind::Ratios,
            ] {
                rows.extend(
                    cx.call(async { client.fundamentals(&item, kind.word()).await.map_err(error) })
                        .await?,
                );
            }
            rows
        }
        _ => return Err(VendorError::NoSource(ask.product.wire().to_string())),
    };
    Ok(json!({ "rows": rows }))
}

/// [`Raw::format`]s [`parse`] reads: every REST product [`raw_read`] keeps.
const FORMATS: [&str; 11] = [
    crate::SEARCH_FORMAT,
    crate::INSTRUMENT_FORMAT,
    crate::STATUS_FORMAT,
    crate::STATISTICS_FORMAT,
    crate::CORPORATE_ACTIONS_FORMAT,
    crate::NEWS_FORMAT,
    crate::FUNDAMENTALS_FORMAT,
    crate::EARNINGS_FORMAT,
    crate::SCREENER_FORMAT,
    crate::IPOS_FORMAT,
    crate::CHAINS_FORMAT,
];

/// [`read`]'s products answered raw where the store keeps them
/// (the hub's `products::kept`), [`parse`] their other half. None are trades and quotes
/// (read through) and a `ratios` fundamentals ask (four kinds joined, each row
/// of its own: a body's pages do not say where one ends).
async fn raw_read(massive: &Massive, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    let kept = matches!(
        ask.product,
        DataProduct::Search
            | DataProduct::Instrument
            | DataProduct::Status
            | DataProduct::Statistics
            | DataProduct::CorporateActions
            | DataProduct::News
            | DataProduct::Earnings
            | DataProduct::Screener
            | DataProduct::Ipos
            | DataProduct::Chains
    ) || (ask.product == DataProduct::Fundamentals
        && !matches!(read::kind(ask), Ok(FundamentalKind::Ratios)));
    kept.then_some(())?;
    Some(raw(massive, cx, ask).await)
}

async fn raw(massive: &Massive, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let item =
        || (ask.asked.clone()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()));
    let range = || match (ask.from, ask.to) {
        (Some(from), Some(to)) => Ok((from, to)),
        _ => Err(VendorError::Vendor("from and to are required".into())),
    };
    let client = massive.seated()?;
    match ask.product {
        DataProduct::Search => {
            let search = ask.words.get("search").map_or("", String::as_str);
            let limit = ask.limit.unwrap_or(25);
            cx.call(async {
                client
                    .search_raw(ask.class, search, limit)
                    .await
                    .map_err(error)
            })
            .await
        }
        DataProduct::Instrument => {
            let item = item()?;
            let symbol = item.key();
            cx.call(async {
                client.instrument_raw(&item).await.map_err(|e| {
                    if crate::unlisted(&e) {
                        VendorError::NotListed {
                            provider: crate::provider(),
                            symbol: symbol.clone(),
                        }
                    } else {
                        error(e)
                    }
                })
            })
            .await
        }
        DataProduct::Status => {
            let item = item()?;
            cx.call(async { client.status_raw(&item).await.map_err(error) })
                .await
        }
        DataProduct::Statistics if ask.from.is_none() => {
            let item = item()?;
            cx.call(async { client.statistics_raw(&item).await.map_err(error) })
                .await
        }
        DataProduct::Statistics if ask.class == InstrumentClass::Equity => {
            let (item, (from, to)) = (item()?, range()?);
            cx.call(async {
                client
                    .open_interest_raw(&item, from, to)
                    .await
                    .map_err(error)
            })
            .await
        }
        DataProduct::Statistics => {
            let (item, (from, to)) = (item()?, range()?);
            cx.call(async { client.settlements_raw(&item, from, to).await.map_err(error) })
                .await
        }
        DataProduct::CorporateActions => {
            let (item, (from, to)) = (item()?, range()?);
            cx.call(async {
                client
                    .corporate_actions_raw(&item, from, to)
                    .await
                    .map_err(error)
            })
            .await
        }
        // No symbol is the market's feed.
        DataProduct::News => {
            let (from, to) = range()?;
            cx.call(async {
                client
                    .news_raw(ask.asked.as_ref(), from, to)
                    .await
                    .map_err(error)
            })
            .await
        }
        DataProduct::Fundamentals => {
            let (item, kind) = (item()?, read::kind(ask)?);
            cx.call(async {
                client
                    .fundamentals_raw(&item, kind.word())
                    .await
                    .map_err(error)
            })
            .await
        }
        DataProduct::Earnings => {
            let item = item()?;
            cx.call(async { client.earnings_raw(&item).await.map_err(error) })
                .await
        }
        DataProduct::Ipos => {
            let (from, to) = range()?;
            cx.call(async { client.ipos_raw(from, to).await.map_err(error) })
                .await
        }
        DataProduct::Screener => {
            let movers = matches!(ask.class, InstrumentClass::Equity | InstrumentClass::Crypto);
            let scan = read::one_of(
                ask,
                "scan",
                if movers { "gainers" } else { "all" },
                &reference::SCANS,
            )?;
            if !movers && scan != "all" {
                return Err(VendorError::Ask(format!(
                    "scan {scan}: massive's {} screener is all",
                    ask.class.wire()
                )));
            }
            // Whole: the hub cuts a held point to `limit` as it serves it.
            cx.call(async { client.screener_raw(ask.class, scan).await.map_err(error) })
                .await
        }
        DataProduct::Chains => chains_raw(massive, cx, ask).await,
        _ => Err(VendorError::NoSource(ask.product.wire().to_string())),
    }
}

/// A chain ask's snapshot pages (spot and rows share the endpoint), then what no
/// answer states, the instant the last call answered.
async fn chains_raw(massive: &Massive, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let asked =
        (ask.asked.clone()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()))?;
    let window = read::chain_window(ask, taji_plugin::clock::now().as_second())?;
    let filter = ChainFilter {
        expiry_from: Some(window.from.to_string()),
        expiry_to: (window.to != jiff::civil::Date::MAX).then(|| window.to.to_string()),
        right: window.right.map(|r| {
            match r {
                OptionRight::Call => "call",
                OptionRight::Put => "put",
            }
            .to_string()
        }),
        ..ChainFilter::default()
    };
    let client = massive.seated()?;
    let mut raw = cx
        .call(async {
            client
                .option_chain_raw(&asked, &filter)
                .await
                .map_err(error)
        })
        .await?;
    let answered_us = taji_plugin::clock::now().as_microsecond();
    let told = json!({"chain_read": {"answered_us": answered_us}});
    raw.pages.push(Bytes::from(told.to_string()));
    Ok(raw)
}

/// The [`HOTLISTS`] id `ask`'s scan is, `None` for `all` and for a crypto pair
/// (the lists rank US stocks).
fn hotlist_of(ask: &Unit) -> Option<&'static str> {
    let scan = ask.words.get("scan").map_or("gainers", String::as_str);
    HOTLISTS
        .iter()
        .find(|h| ask.class == InstrumentClass::Equity && h.words.contains(&("scan", scan)))
        .map(|h| h.list)
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live
/// read's and a replay's one parse, one arm per product.
///
/// # Errors
/// A format this does not read, or a body that is not its answer.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let words = |e: BrokerageError| e.to_string();
    let item = || {
        ask.asked
            .clone()
            .ok_or_else(|| "a symbol is required".to_string())
    };
    let span = || {
        ask.from
            .zip(ask.to)
            .ok_or_else(|| "from and to are required".to_string())
    };
    let rows = match format {
        crate::SEARCH_FORMAT => crate::search_rows(pages).map_err(words)?,
        crate::INSTRUMENT_FORMAT => {
            vec![crate::instrument_row(pages, &item()?, at_utc).map_err(words)?]
        }
        crate::STATUS_FORMAT => {
            let rows = crate::status_rows(pages).map_err(words)?;
            return Ok(json!({ "symbol": item()?.key(), "rows": rows }));
        }
        crate::STATISTICS_FORMAT => {
            let item = item()?;
            let rows = if ask.from.is_none() {
                vec![crate::statistics_row(pages, &item).map_err(words)?]
            } else {
                let (from, to) = span()?;
                if ask.class == InstrumentClass::Equity {
                    crate::open_interest_rows(pages, from, to).map_err(words)?
                } else {
                    crate::settlement_rows(pages, from, to).map_err(words)?
                }
            };
            return Ok(json!({ "symbol": item.key(), "rows": rows }));
        }
        crate::CORPORATE_ACTIONS_FORMAT => {
            let (from, to) = span()?;
            crate::action_rows(pages, from, to).map_err(words)?
        }
        crate::NEWS_FORMAT => crate::news_rows(pages).map_err(words)?,
        crate::FUNDAMENTALS_FORMAT => {
            let kind = read::kind(ask).map_err(|e| e.to_string())?;
            crate::fundamental_rows(pages, kind.word()).map_err(words)?
        }
        crate::EARNINGS_FORMAT => crate::earning_rows(pages).map_err(words)?,
        crate::SCREENER_FORMAT => {
            let mut rows = crate::screener_rows(pages, ask.class).map_err(words)?;
            let list = hotlist_of(ask);
            for row in &mut rows {
                row["list"] = list.into();
            }
            rows
        }
        crate::IPOS_FORMAT => {
            let (from, to) = span()?;
            crate::ipo_rows(pages, from, to).map_err(words)?
        }
        crate::CHAINS_FORMAT => return chain_answer(pages, ask, at_utc),
        _ => return Err(format!("no parser for {format}")),
    };
    Ok(json!({ "rows": rows }))
}

/// The chain [`chains_raw`]'s `pages` answer, windowed at `at_utc` and stamped
/// when its last call answered, so nothing reads it knowable before it was. The
/// spot is the underlying's price any snapshot row states.
fn chain_answer(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let (underlying, _) = read::underlying(ask).map_err(|e| e.to_string())?;
    let window = read::chain_window(ask, at_utc).map_err(|e| e.to_string())?;
    let (snapshots, told) = crate::chain_snapshots(pages).map_err(|e| e.to_string())?;
    let answered_us = told["answered_us"]
        .as_i64()
        .ok_or("no answered_us in the answer")?;
    let spot = snapshots
        .iter()
        .find_map(|s| px::from_json(&s["underlying_asset"]["price"]));
    let rows = snapshots
        .iter()
        .filter_map(|s| chain_row(&underlying, s))
        .collect();
    let mut body = taji_plugin::vendor::chain::chain_body(
        &underlying,
        crate::provider(),
        spot,
        rows,
        &window,
        Vec::new(),
    );
    body["ts"] = json!(jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?);
    Ok(body)
}

/// One `/v3/snapshot/options` row: the contract under `details`, its quote
/// stamped `last_updated` (nanoseconds).
fn chain_row(underlying: &str, s: &Value) -> Option<ChainRow> {
    let ticker = s["details"]["ticker"].as_str()?;
    let mut row = ChainRow::listing(underlying, ticker.strip_prefix("O:").unwrap_or(ticker))?;
    quoted(&mut row, s).ok()?;
    Some(row)
}

/// A contract snapshot's figures onto its row: the book stamped its own
/// `last_updated`.
///
/// # Errors
/// A fractional count ([`read::count`]), the row untouched.
fn quoted(row: &mut ChainRow, s: &Value) -> Result<(), String> {
    let (volume, open_interest) = (
        read::count(&s["day"]["volume"])?,
        read::count(&s["open_interest"])?,
    );
    let details = &s["details"];
    row.facts.multiplier = px::from_json(&details["shares_per_contract"]);
    row.facts.style = match details["exercise_style"].as_str() {
        Some("american") => Some(Style::American),
        Some("european") => Some(Style::European),
        _ => None,
    };
    let quote = &s["last_quote"];
    row.ts = quote["last_updated"]
        .as_i64()
        .and_then(|ns| jiff::Timestamp::from_nanosecond(i128::from(ns)).ok());
    row.bid = px::from_json(&quote["bid"]);
    row.ask = px::from_json(&quote["ask"]);
    row.last = px::from_json(&s["last_trade"]["price"]);
    row.volume = volume;
    row.open_interest = open_interest;
    row.iv = px::from_json(&s["implied_volatility"]);
    let greeks = &s["greeks"];
    row.delta = px::from_json(&greeks["delta"]);
    row.gamma = px::from_json(&greeks["gamma"]);
    row.theta = px::from_json(&greeks["theta"]);
    row.vega = px::from_json(&greeks["vega"]);
    Ok(())
}

/// Reference rows (design § 3): each mapper reads the body [`read`] answers
/// for its product, `first_seen` the UTC second Taji fetched it.
mod reference_rows {
    use super::{
        Datelike, InstrumentClass, NaiveDate, Value, json, kind_of, knowable, px, read, reference,
        ticks,
    };

    /// The rows a body answers.
    fn body_rows(raw: &Value) -> &[Value] {
        raw["rows"].as_array().map_or(&[], Vec::as_slice)
    }

    /// A `YYYY-MM-DD`, or a date-time's head.
    fn ymd(v: &Value) -> Option<NaiveDate> {
        NaiveDate::parse_from_str(v.as_str()?.get(..10)?, "%Y-%m-%d").ok()
    }

    /// `class`'s kind as its row word.
    fn kind_word(class: InstrumentClass, vendor_type: &Value) -> Option<String> {
        let kind = serde_json::to_value(kind_of(class, vendor_type)?).ok()?;
        kind.as_str().map(str::to_string)
    }

    /// Each `instrument` body row: a ticker overview, an option contract or a
    /// futures contract under `raw`, knowable at the end of a contract's `date`
    /// (an option's `as_of`), or when fetched if that is sooner.
    pub(crate) fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
        body_rows(raw)
            .iter()
            .filter_map(|row| {
                let symbol = read::text(&row["symbol"])?;
                let class = InstrumentClass::of_symbol(&symbol);
                let v = &row["raw"];
                let text = |key: &str| read::text(&v[key]);
                Some(reference::instrument::Row {
                    knowable_utc: knowable(
                        None,
                        ymd(&v["date"]).or_else(|| ymd(&v["as_of"])),
                        first_seen,
                    )
                    .min(first_seen),
                    class: Some(class.wire().into()),
                    kind: kind_word(class, &v["type"]),
                    exchange: text("primary_exchange").or_else(|| text("trading_venue")),
                    currency: text("currency_name").map(|c| c.to_ascii_uppercase()),
                    tick_size: px::from_json(&v["trade_tick_size"]),
                    multiplier: px::from_json(&v["shares_per_contract"]),
                    min_quantity: px::from_json(&v["min_order_quantity"]),
                    tradable: v["active"].as_bool(),
                    listed_date: ymd(&v["list_date"]).or_else(|| ymd(&v["first_trade_date"])),
                    delisted_date: ymd(&v["delisted_utc"]),
                    expiry_date: ymd(&v["expiration_date"]).or_else(|| ymd(&v["last_trade_date"])),
                    underlying: text("underlying_ticker"),
                    strike: px::from_json(&v["strike_price"]),
                    right: text("contract_type"),
                    style: text("exercise_style"),
                    symbol,
                    ..Default::default()
                })
            })
            .collect()
    }

    /// A vendor ticker as Taji spells it: an option's `O:` dropped, an index's
    /// `I:` a `$`, a pair `BASE/QUOTE` (a forex `C:` pair's ISO codes three
    /// letters each). A contract's is [`future_symbol`]'s.
    fn taji_symbol(ticker: &Value) -> Option<String> {
        let t = read::text(ticker)?;
        Some(if let Some(occ) = t.strip_prefix("O:") {
            occ.to_string()
        } else if let Some(index) = t.strip_prefix("I:") {
            format!("${index}")
        } else if t.starts_with("X:") {
            crate::vendor_pair(&t)?
        } else if let Some(pair) = t.strip_prefix("C:") {
            let (base, quote) = (pair.get(..3)?, pair.get(3..)?);
            (quote.len() == 3).then(|| format!("{base}/{quote}"))?
        } else {
            t
        })
    }

    /// A contract ticker (`ESZ6`) as Taji's `ESZ26`: the year nearest `on`'s
    /// that ends in its digit (an expiry can fall in the year after its month);
    /// one already two-digit (`ESZ24`) as it is. A spread is none.
    pub(super) fn future_symbol(ticker: &Value, on: Option<NaiveDate>) -> Option<String> {
        let t = read::text(ticker)?;
        if !t.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let month =
            |head: &str| head.len() >= 2 && head.ends_with(|c: char| "FGHJKMNQUVXZ".contains(c));
        let digit = i32::try_from(t.chars().last()?.to_digit(10)?).ok()?;
        let head = &t[..t.len() - 1];
        if head.ends_with(|c: char| c.is_ascii_digit()) && month(&head[..head.len() - 1]) {
            return Some(t);
        }
        if !month(head) {
            return None;
        }
        let from = on?.year();
        let year = from + (digit - from + 5).rem_euclid(10) - 5;
        Some(format!("{head}{:02}", year % 100))
    }

    /// Each `search` body row, knowable when fetched: a ticker, an option
    /// contract or a futures contract. A futures product names no contract and
    /// a combo no one contract: both are dropped.
    pub(crate) fn search_rows(raw: &Value, first_seen: i64) -> Vec<reference::search::Row> {
        body_rows(raw)
            .iter()
            .filter(|row| row["type"] != "combo")
            .filter_map(|row| {
                let text = |key: &str| read::text(&row[key]);
                let symbol = match row.get("product_code") {
                    Some(_) => future_symbol(&row["ticker"], ymd(&row["last_trade_date"]))?,
                    None => taji_symbol(&row["ticker"])?,
                };
                let class = InstrumentClass::of_symbol(&symbol);
                Some(reference::search::Row {
                    knowable_utc: first_seen,
                    provider: Some(crate::provider().wire().into()),
                    name: text("name"),
                    class: Some(class.wire().into()),
                    kind: kind_word(class, &row["type"]),
                    exchange: text("primary_exchange").or_else(|| text("trading_venue")),
                    active: row["active"].as_bool(),
                    underlying: text("underlying_ticker").or_else(|| text("product_code")),
                    expiry_date: ymd(&row["expiration_date"])
                        .or_else(|| ymd(&row["last_trade_date"])),
                    symbol,
                    ..Default::default()
                })
            })
            .collect()
    }

    /// Each `instrument` body row as its `details` row, knowable when fetched:
    /// the ticker overview's profile and figures, a contract's terms.
    pub(crate) fn details_rows(raw: &Value, first_seen: i64) -> Vec<reference::details::Row> {
        body_rows(raw)
            .iter()
            .filter_map(|row| {
                let symbol = read::text(&row["symbol"])?;
                let class = InstrumentClass::of_symbol(&symbol);
                let v = &row["raw"];
                let text = |key: &str| read::text(&v[key]);
                Some(reference::details::Row {
                    knowable_utc: first_seen,
                    name: text("name"),
                    kind: kind_word(class, &v["type"]),
                    exchange: text("primary_exchange")
                        .or_else(|| text("trading_venue"))
                        .map(|mic| {
                            read::exchange_name(&mic)
                                .map_or_else(|| mic.to_ascii_uppercase(), str::to_string)
                        }),
                    currency: text("currency_name").map(|c| c.to_ascii_uppercase()),
                    country: (v["locale"] == "us").then(|| "US".into()),
                    industry: text("sic_description"),
                    description: text("description"),
                    headquarters: read::place(&v["address"]["city"], &v["address"]["state"]),
                    employees: v["total_employees"].as_i64(),
                    homepage: text("homepage_url"),
                    figi: text("composite_figi"),
                    cik: text("cik"),
                    logo_url: read::text(&v["branding"]["logo_url"]),
                    list_date: ymd(&v["list_date"]),
                    expiry_date: ymd(&v["expiration_date"]).or_else(|| ymd(&v["last_trade_date"])),
                    underlying: text("underlying_ticker"),
                    strike: px::from_json(&v["strike_price"]),
                    right: text("contract_type"),
                    tradable: v["active"].as_bool(),
                    market_cap: px::from_json(&v["market_cap"]),
                    shares_outstanding: px::from_json(&v["weighted_shares_outstanding"]),
                    symbol,
                    ..Default::default()
                })
            })
            .collect()
    }

    /// Each `fundamentals` body row as one row per [`reference::Line`] it
    /// states, of the `kind` the client stamps on it. A statement is a
    /// discrete quarter, a year or the trailing twelve months, knowable at the
    /// end of its `filing_date`; a ratio is as of its `date`, knowable when
    /// fetched, its returns stated as fractions. Massive signs a cost positive (a tax benefit
    /// negative) and a capex either way; the row carries both negative, the
    /// one convention of every source ([`reference::Line::signed`]).
    pub(crate) fn fundamentals_rows(
        raw: &Value,
        first_seen: i64,
    ) -> Vec<reference::fundamentals::Row> {
        use reference::{FundamentalKind as K, Line, Period};
        type Mapped<'a> = (K, Period, Option<NaiveDate>, i64, &'a [(&'a str, Line)]);
        let mut out = Vec::new();
        for row in body_rows(raw) {
            let Some(symbol) =
                read::text(&row["ticker"]).or_else(|| read::text(&row["tickers"][0]))
            else {
                continue;
            };
            let statement = |kind, lines| -> Option<Mapped> {
                let period = match row["timeframe"].as_str() {
                    Some("quarterly") => Period::Quarterly,
                    Some("annual") => Period::Annual,
                    Some("trailing_twelve_months") => Period::Ttm,
                    _ => return None,
                };
                let at = knowable(None, ymd(&row["filing_date"]), first_seen);
                Some((kind, period, ymd(&row["period_end"]), at, lines))
            };
            let mapped: Option<Mapped> = match row["kind"].as_str() {
                Some("income") => statement(K::Income, &INCOME),
                Some("balance") => statement(K::Balance, &BALANCE),
                Some("cash_flow") => statement(K::CashFlow, &CASH_FLOW),
                Some("ratios") => Some((
                    K::Ratios,
                    Period::Snapshot,
                    ymd(&row["date"]),
                    first_seen,
                    &RATIOS,
                )),
                Some("short_interest") => {
                    let settled = &row["settlement_date"];
                    Some((
                        K::ShortInterest,
                        Period::Snapshot,
                        ymd(settled),
                        // FINRA publishes about seven business days after
                        // settlement; two weeks bounds them and their holidays.
                        knowable(
                            None,
                            ymd(settled).and_then(|d| d.checked_add_days(chrono::Days::new(14))),
                            first_seen,
                        ),
                        &[
                            ("short_interest", Line::ShortInterest),
                            ("days_to_cover", Line::DaysToCover),
                        ],
                    ))
                }
                Some("float") => Some((
                    K::Float,
                    Period::Snapshot,
                    ymd(&row["effective_date"]),
                    first_seen,
                    &[("free_float", Line::Float)],
                )),
                Some("short_volume") => Some((
                    K::ShortVolume,
                    Period::Day,
                    ymd(&row["date"]),
                    knowable(None, ymd(&row["date"]), first_seen),
                    &[("short_volume", Line::ShortVolume)],
                )),
                _ => None,
            };
            let Some((kind, period, end, knowable_utc, lines)) = mapped else {
                continue;
            };
            for (key, line) in lines {
                let Some(value) = px::from_json(&row[*key]) else {
                    continue;
                };
                let value = match (kind, line.unit()) {
                    (K::Ratios, reference::Unit::Percent) => {
                        value * rust_decimal::Decimal::ONE_HUNDRED
                    }
                    _ => line.signed(value),
                };
                out.push(reference::fundamentals::Row {
                    symbol: symbol.clone(),
                    knowable_utc,
                    kind: Some(kind),
                    period: Some(period),
                    period_end_date: end,
                    fiscal_year: row["fiscal_year"].as_i64(),
                    fiscal_quarter: row["fiscal_quarter"].as_i64(),
                    line: Some(*line),
                    value: Some(value),
                    unit: Some(line.unit()),
                    growth_pct: None,
                    ..Default::default()
                });
            }
        }
        out
    }

    /// The ratios defined as Taji's lines are, trailing twelve months where
    /// they read earnings, sales or cash flow. `cash`, `quick`, the `ev_to_*`
    /// and `price_to_cash_flow` have no line; `earnings_per_share`, over the
    /// shares of the day, and `dividend_yield` are no `ratios` line.
    pub(crate) const RATIOS: [(&str, reference::Line); 10] = {
        use reference::Line as L;
        [
            ("price_to_earnings", L::Pe),
            ("price_to_sales", L::Ps),
            ("price_to_free_cash_flow", L::Pfcf),
            ("price_to_book", L::Pb),
            ("market_cap", L::MarketCap),
            ("enterprise_value", L::EnterpriseValue),
            ("return_on_equity", L::ReturnOnEquity),
            ("return_on_assets", L::ReturnOnAssets),
            ("current", L::CurrentRatio),
            ("debt_to_equity", L::DebtToEquity),
        ]
    };

    /// A statement's keys: each is its line's own word.
    pub(crate) const INCOME: [(&str, reference::Line); 14] = line_keys([
        reference::Line::Revenue,
        reference::Line::CostOfRevenue,
        reference::Line::GrossProfit,
        reference::Line::TotalOperatingExpenses,
        reference::Line::OperatingIncome,
        reference::Line::TotalOtherIncomeExpense,
        reference::Line::IncomeBeforeIncomeTaxes,
        reference::Line::EquityInAffiliates,
        reference::Line::IncomeTaxes,
        reference::Line::NoncontrollingInterest,
        reference::Line::DiscontinuedOperations,
        reference::Line::NetIncome,
        reference::Line::NetIncomeCommon,
        reference::Line::PreferredDividends,
    ]);

    /// Massive's key for each line, the line's word where Massive shares it; a
    /// key whose meaning is not a line's (`receivables`, `other_assets`,
    /// `accrued_and_other_current_liabilities`, `other_equity`) maps none.
    pub(crate) const BALANCE: [(&str, reference::Line); 25] = {
        use reference::Line as L;
        [
            ("cash_and_equivalents", L::CashAndEquivalents),
            ("total_current_assets", L::TotalCurrentAssets),
            ("total_assets", L::TotalAssets),
            ("total_current_liabilities", L::TotalCurrentLiabilities),
            ("debt_current", L::DebtCurrent),
            (
                "long_term_debt_and_capital_lease_obligations",
                L::LongTermDebt,
            ),
            ("total_liabilities", L::TotalLiabilities),
            ("total_equity", L::TotalEquity),
            ("total_liabilities_and_equity", L::TotalLiabilitiesAndEquity),
            ("short_term_investments", L::ShortTermInvestments),
            ("inventories", L::Inventories),
            ("other_current_assets", L::OtherCurrentAssets),
            ("property_plant_equipment_net", L::PropertyPlantEquipmentNet),
            ("goodwill", L::Goodwill),
            ("intangible_assets_net", L::IntangibleAssetsNet),
            ("accounts_payable", L::AccountsPayable),
            ("deferred_revenue_current", L::DeferredRevenueCurrent),
            ("total_equity_attributable_to_parent", L::ShareholdersEquity),
            ("retained_earnings_deficit", L::RetainedEarnings),
            ("common_stock", L::CommonStock),
            ("additional_paid_in_capital", L::AdditionalPaidInCapital),
            ("treasury_stock", L::TreasuryStock),
            (
                "accumulated_other_comprehensive_income",
                L::AccumulatedOtherComprehensiveIncome,
            ),
            ("preferred_stock", L::PreferredStock),
            ("noncontrolling_interest", L::MinorityInterest),
        ]
    };

    pub(crate) const CASH_FLOW: [(&str, reference::Line); 8] = {
        use reference::Line as L;
        [
            ("net_cash_from_operating_activities", L::OperatingCashFlow),
            ("net_cash_from_investing_activities", L::InvestingCashFlow),
            ("net_cash_from_financing_activities", L::FinancingCashFlow),
            ("purchase_of_property_plant_and_equipment", L::Capex),
            ("net_income", L::CashFlowNetIncome),
            (
                "depreciation_depletion_and_amortization",
                L::DepreciationAndAmortization,
            ),
            ("sale_of_property_plant_and_equipment", L::SaleOfFixedAssets),
            ("dividends", L::DividendsPaid),
        ]
    };

    const fn line_keys<const N: usize>(
        lines: [reference::Line; N],
    ) -> [(&'static str, reference::Line); N] {
        let mut out = [("", reference::Line::Revenue); N];
        let mut i = 0;
        while i < N {
            out[i] = (lines[i].word(), lines[i]);
            i += 1;
        }
        out
    }

    /// Each `news` body row, knowable when published (Massive states no update
    /// instant).
    pub(crate) fn news_rows(raw: &Value, _first_seen: i64) -> Vec<reference::news::Row> {
        body_rows(raw)
            .iter()
            .filter_map(|row| {
                let text = |key: &str| read::text(&row[key]);
                let published = row["published_utc"]
                    .as_str()?
                    .parse::<jiff::Timestamp>()
                    .ok()?;
                // Rounded up: a floored second would be knowable before it was.
                let published_utc =
                    published.as_second() + i64::from(published.subsec_nanosecond() > 0);
                Some(reference::news::Row {
                    id: text("id")?,
                    symbols: row["tickers"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(read::text)
                        .collect(),
                    knowable_utc: published_utc,
                    published_utc,
                    updated_utc: None,
                    headline: text("title")?,
                    summary: text("description"),
                    body: None,
                    url: text("article_url"),
                    author: text("author"),
                    source: read::text(&row["publisher"]["name"]),
                    image_url: text("image_url"),
                    provider: None,
                    category: None,
                    kind: None,
                    popularity: None,
                    reactions: None,
                })
            })
            .collect()
    }

    /// Each `ipos` body row, known when fetched: `ipo_status` `pending` and
    /// `direct_listing_process` are `expected`, `new` and `history` `priced`,
    /// `postponed` and `withdrawn` themselves, `rumor` (or another) a null
    /// status.
    pub(crate) fn ipos_rows(raw: &Value, first_seen: i64) -> Vec<reference::ipos::Row> {
        body_rows(raw)
            .iter()
            .filter_map(|row| {
                let status = match row["ipo_status"].as_str() {
                    Some("pending" | "direct_listing_process") => Some("expected"),
                    Some("new" | "history") => Some("priced"),
                    Some("postponed") => Some("postponed"),
                    Some("withdrawn") => Some("withdrawn"),
                    _ => None,
                };
                Some(reference::ipos::Row {
                    symbol: read::text(&row["ticker"])?,
                    item: String::new(),
                    knowable_utc: first_seen,
                    company: read::text(&row["issuer_name"]),
                    exchange: read::text(&row["primary_exchange"]),
                    status: status.map(str::to_string),
                    filed_date: None,
                    amended_date: None,
                    listing_date: ymd(&row["listing_date"]),
                    price_low: px::from_json(&row["lowest_offer_price"]),
                    price_high: px::from_json(&row["highest_offer_price"]),
                    offer_price: px::from_json(&row["final_issue_price"]),
                    shares: px::from_json(&row["max_shares_offered"]),
                    currency: read::text(&row["currency_code"]),
                    provider: None,
                })
            })
            .collect()
    }

    /// Each `corporate_actions` body row of `kind` `dividend` or `split`: a
    /// dividend knowable at the end of its `declaration_date`, else (and a split)
    /// at the end of its ex or execution date or when fetched, whichever is
    /// first. A ticker change carries no id nor the asked symbol: it is
    /// dropped.
    pub(crate) fn corporate_actions_rows(
        raw: &Value,
        first_seen: i64,
    ) -> Vec<reference::corporate_actions::Row> {
        use reference::Caev;
        let at_or_seen = |day: Option<NaiveDate>| knowable(None, day, first_seen).min(first_seen);
        body_rows(raw)
            .iter()
            .filter_map(|row| {
                let (caev, knowable_utc) =
                    match (row["kind"].as_str()?, row["adjustment_type"].as_str()) {
                        ("dividend", _) => (
                            Caev::Dvca,
                            match ymd(&row["declaration_date"]) {
                                Some(declared) => knowable(None, Some(declared), first_seen),
                                None => at_or_seen(ymd(&row["ex_dividend_date"])),
                            },
                        ),
                        ("split", Some(word)) => (
                            match word {
                                "forward_split" => Caev::Splf,
                                "reverse_split" => Caev::Splr,
                                "stock_dividend" => Caev::Dvse,
                                _ => return None,
                            },
                            at_or_seen(ymd(&row["execution_date"])),
                        ),
                        _ => return None,
                    };
                Some(reference::corporate_actions::Row {
                    id: read::text(&row["id"])?,
                    symbol: read::text(&row["ticker"])?,
                    item: String::new(),
                    knowable_utc,
                    caev: Some(caev),
                    announce_date: ymd(&row["declaration_date"]),
                    ex_date: ymd(&row["ex_dividend_date"]),
                    record_date: ymd(&row["record_date"]),
                    pay_date: ymd(&row["pay_date"]),
                    effective_date: ymd(&row["execution_date"]),
                    amount: px::from_json(&row["cash_amount"]),
                    currency: read::text(&row["currency"]),
                    ratio_from: px::from_json(&row["split_from"]),
                    ratio_to: px::from_json(&row["split_to"]),
                    new_symbol: None,
                    provider: None,
                    name: None,
                    primary: None,
                })
            })
            .collect()
    }

    /// Each Benzinga `earnings` body row, known at its `date` and `time` in New
    /// York (`00:00:00` states none: the date's end), or when fetched if
    /// sooner. `timing` is `bmo` before 09:30, `amc` from 16:00. Its surprise
    /// percents are fractions; the one on an estimate of zero, which it states
    /// as 1 or -1, is left out.
    pub(crate) fn earnings_rows(raw: &Value, first_seen: i64) -> Vec<reference::earnings::Row> {
        use chrono::NaiveTime;
        let pct = |v: &Value| px::from_json(v).map(|v| v * rust_decimal::Decimal::ONE_HUNDRED);
        let hm = |h, m| NaiveTime::from_hms_opt(h, m, 0).expect("a time");
        body_rows(raw)
            .iter()
            .filter_map(|row| {
                let report_date = ymd(&row["date"])?;
                let time = row["time"]
                    .as_str()
                    .and_then(|t| NaiveTime::parse_from_str(t, "%H:%M:%S").ok())
                    .filter(|t| *t != NaiveTime::MIN);
                let timing = time.and_then(|t| {
                    if t < hm(9, 30) {
                        Some("bmo")
                    } else if t >= hm(16, 0) {
                        Some("amc")
                    } else {
                        None
                    }
                });
                let stated = time.and_then(|t| reference::new_york(report_date, t));
                let eps_estimate = px::from_json(&row["estimated_eps"]);
                let revenue_estimate = px::from_json(&row["estimated_revenue"]);
                Some(reference::earnings::Row {
                    symbol: read::text(&row["ticker"])?,
                    knowable_utc: knowable(stated, Some(report_date), first_seen).min(first_seen),
                    report_date: Some(report_date),
                    timing: timing.map(str::to_string),
                    fiscal_year: row["fiscal_year"].as_i64(),
                    fiscal_period: read::text(&row["fiscal_period"]),
                    eps_estimate,
                    eps_actual: px::from_json(&row["actual_eps"]),
                    eps_surprise: px::from_json(&row["eps_surprise"]),
                    eps_surprise_pct: pct(&row["eps_surprise_percent"])
                        .filter(|_| eps_estimate.is_none_or(|e| !e.is_zero())),
                    revenue_estimate,
                    revenue_actual: px::from_json(&row["actual_revenue"]),
                    revenue_surprise: px::from_json(&row["revenue_surprise"]),
                    revenue_surprise_pct: pct(&row["revenue_surprise_percent"])
                        .filter(|_| revenue_estimate.is_none_or(|e| !e.is_zero())),
                    verified: row["date_status"].as_str().map(|s| s == "confirmed"),
                    ..Default::default()
                })
            })
            .collect()
    }

    /// Each `screener` body row in its answer's order, knowable when fetched: a
    /// stock's or pair's snapshot (`todaysChange`, `todaysChangePerc`, the day's
    /// volume), an index's (`session`, no volume) or a contract's (`session`,
    /// no `change_pct`; its year off `settlement_date`, ns or a date). A row the
    /// vendor refused (`error`) or without a symbol is dropped, unranked. A row's
    /// `list` is the hotlist [`parse`] stamps on it.
    pub(crate) fn screener_rows(raw: &Value, first_seen: i64) -> Vec<reference::screener::Row> {
        body_rows(raw)
            .iter()
            .filter(|row| row.get("error").is_none())
            .filter_map(|row| {
                let symbol = if row.get("product_code").is_some() {
                    let settles = row["details"]["settlement_date"]
                        .as_i64()
                        .and_then(|ns| {
                            chrono::DateTime::from_timestamp(ns.div_euclid(1_000_000_000), 0)
                        })
                        .map(|at| at.date_naive())
                        .or_else(|| ymd(&row["details"]["settlement_date"]));
                    future_symbol(&row["ticker"], settles)?
                } else {
                    taji_symbol(&row["ticker"])?
                };
                Some((row, symbol))
            })
            .zip(1..)
            .map(|((row, symbol), rank)| {
                let session = &row["session"];
                let future = row.get("product_code").is_some();
                let (last, change, change_pct, volume) = if row.get("todaysChange").is_some() {
                    (
                        px::from_json(&row["lastTrade"]["p"]),
                        px::from_json(&row["todaysChange"]),
                        px::from_json(&row["todaysChangePerc"]),
                        px::from_json(&row["day"]["v"]),
                    )
                } else {
                    (
                        px::from_json(&row["value"])
                            .or_else(|| px::from_json(&row["last_trade"]["price"])),
                        px::from_json(&session["change"]),
                        // A contract's unit is unmeasured: null, the figure kept in `session`.
                        px::from_json(&session["change_percent"]).filter(|_| !future),
                        px::from_json(&session["volume"]),
                    )
                };
                reference::screener::Row {
                    rank,
                    symbol,
                    item: String::new(),
                    knowable_utc: first_seen,
                    name: read::text(&row["name"]),
                    last,
                    change,
                    change_pct,
                    volume,
                    list: read::text(&row["list"]),
                    trade_count: None,
                }
            })
            .collect()
    }

    /// Each `statistics` body row of the asked `symbol`: a contract snapshot's open interest or a
    /// future's previous settlement (its `settlement_price` may still be
    /// running), both at the fetch; a
    /// dated session's `settlement_price` at the end of its `session_end_date` in
    /// New York, which is also its `ts_init` (a history span has no receive
    /// instant, and the date-only rule bounds when it was knowable); a session
    /// not over at the fetch is dropped. An underlying's session is a `call_oi`
    /// and a `put_oi` row at the UTC midnight of its `date` (the session the
    /// figure is for), knowable at the day's end in New York.
    pub(crate) fn statistics_rows(raw: &Value, first_seen: i64) -> Vec<reference::statistics::Row> {
        use reference::Stat;
        const NS: i64 = 1_000_000_000;
        let chain = |row: &&Value| row.get("open_interest_calls").is_some();
        let sessions = body_rows(raw).iter().filter(chain).flat_map(|row| {
            let date = ymd(&row["date"]);
            let at = date
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|t| t.and_utc().timestamp());
            let known = knowable(None, date, first_seen);
            [
                (Stat::CallOi, &row["open_interest_calls"]),
                (Stat::PutOi, &row["open_interest_puts"]),
            ]
            .into_iter()
            .filter_map(move |(stat, figure)| {
                Some(reference::statistics::Row {
                    symbol: read::text(&raw["symbol"])?,
                    ts_event: at?.checked_mul(NS)?,
                    ts_init: known.checked_mul(NS)?,
                    ts_ref: None,
                    stat: Some(stat),
                    price: Some(px::from_json(figure)?),
                    quantity: None,
                    update_action: None,
                    computed: Vec::new(),
                    provider: None,
                    delayed: None,
                    delay_s: None,
                })
            })
        });
        body_rows(raw)
            .iter()
            .filter(|row| !chain(row))
            .filter_map(|row| {
                let session_end = ymd(&row["session_end_date"]);
                let symbol = read::text(&raw["symbol"])?;
                let (stat, price, quantity, ts_event, ts_init) = if session_end.is_some() {
                    // A session ending on or after the fetch's New York day is still open.
                    let end = knowable(None, session_end, 0);
                    if end > first_seen {
                        return None;
                    }
                    let at = end.checked_mul(NS)?;
                    let price = px::from_json(&row["settlement_price"])?;
                    (Stat::Settlement, Some(price), None, at, at)
                } else {
                    // A snapshot states no instant for either figure: OCC
                    // posts open interest daily, the settle is yesterday's.
                    let seen = first_seen.checked_mul(NS)?;
                    match px::from_json(&row["open_interest"]) {
                        Some(oi) => (Stat::OpenInterest, None, Some(oi), seen, seen),
                        None => {
                            let price = px::from_json(&row["session"]["previous_settlement"])?;
                            (Stat::Settlement, Some(price), None, seen, seen)
                        }
                    }
                };
                Some(reference::statistics::Row {
                    symbol,
                    ts_event,
                    ts_init,
                    ts_ref: None,
                    stat: Some(stat),
                    price,
                    quantity,
                    update_action: None,
                    computed: Vec::new(),
                    provider: None,
                    delayed: None,
                    delay_s: None,
                })
            })
            .chain(sessions)
            .collect()
    }

    /// A tick's `ts_init`: when fetched, never before `ts_event` (`first_seen`
    /// is floored to the second).
    fn received(first_seen: i64, ts_event: i64) -> Option<i64> {
        Some(first_seen.checked_mul(1_000_000_000)?.max(ts_event))
    }

    /// A live product's rows: a body's, else the one socket element `raw` is.
    fn elements(raw: &Value) -> &[Value] {
        raw["rows"]
            .as_array()
            .map_or(std::slice::from_ref(raw), Vec::as_slice)
    }

    /// Each NOI element (`t` ns), taken when fetched: its book clearing price
    /// the indicative price, its auction type `a` the auction (`O`, `M` open,
    /// `H` halt, `C`, `P`, `R` close). NOI states no side.
    pub(crate) fn imbalance_rows(raw: &Value, first_seen: i64) -> Vec<reference::imbalance::Row> {
        elements(raw)
            .iter()
            .filter_map(|e| {
                let ts_event = e["t"].as_i64()?;
                Some(reference::imbalance::Row {
                    symbol: read::text(&e["T"])?,
                    ts_event,
                    ts_init: received(first_seen, ts_event)?,
                    ref_price: None,
                    indicative_price: px::from_json(&e["b"]),
                    auction_price: None,
                    paired_qty: px::from_json(&e["p"]),
                    imbalance_qty: px::from_json(&e["o"]),
                    side: None,
                    auction: e["a"].as_str().map(|a| {
                        match a {
                            "O" | "M" => "open",
                            "H" => "halt",
                            "C" | "P" | "R" => "close",
                            _ => "other",
                        }
                        .to_string()
                    }),
                })
            })
            .collect()
    }

    /// Each `status` row, taken when fetched: a futures product's market status
    /// (`/futures/v1/market-status`, a body of the asked contract) at its
    /// `timestamp`, its `market_event` the action, trading while `open`; or an
    /// LULD element at its `t` (ns if `>= 1e17`, else ms — the vendor's docs
    /// state ms while its sample carries 19-digit ns), indicator 17 a halt and
    /// 18 a resumption (the vendor names no other).
    pub(crate) fn status_rows(raw: &Value, first_seen: i64) -> Vec<reference::status::Row> {
        elements(raw)
            .iter()
            .filter_map(|e| {
                let row = if e["ev"] == "LULD" {
                    let indicators = e["i"].as_array().map_or(&[][..], Vec::as_slice);
                    let (action, is_trading) = if indicators.contains(&json!(17)) {
                        (Some("halt".to_string()), Some(false))
                    } else if indicators.contains(&json!(18)) {
                        (Some("resume".to_string()), Some(true))
                    } else {
                        (None, None)
                    };
                    let t = e["t"].as_i64()?;
                    let ts_event = if t >= 100_000_000_000_000_000 {
                        t
                    } else {
                        t.checked_mul(1_000_000)?
                    };
                    reference::status::Row {
                        symbol: read::text(&e["T"])?,
                        ts_event,
                        action,
                        is_trading,
                        ..Default::default()
                    }
                } else {
                    let event = read::text(&e["market_event"])?;
                    reference::status::Row {
                        symbol: read::text(&raw["symbol"])?,
                        ts_event: ticks::rfc3339_ns(&e["timestamp"])?,
                        is_trading: Some(event == "open"),
                        action: Some(event),
                        ..Default::default()
                    }
                };
                Some(reference::status::Row {
                    ts_init: received(first_seen, row.ts_event)?,
                    ..row
                })
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::reference_rows::*;
    use super::*;
    use taji_plugin::vendor::brokerage::read::Filled;

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    pub(crate) fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        taji_plugin::vendor::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    /// The rows of `rows` whose symbol is a `class`'s.
    fn of_class<R: Clone>(
        class: InstrumentClass,
        rows: &[R],
        symbol: impl Fn(&R) -> &str,
    ) -> Vec<R> {
        let is = |r: &&R| InstrumentClass::of_symbol(symbol(r)) == class;
        rows.iter().filter(is).cloned().collect()
    }

    /// A Basic key's link asks REST once, and the burst after it, a chart's
    /// bar reads on the seated client, stays inside the 5 a minute left: the
    /// vendor never answers a 429.
    #[tokio::test]
    async fn a_basic_keys_link_spends_one_get_and_the_burst_after_it_stays_in_budget() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use taji_plugin::vendor::brokerage::HistoricalData as _;
        use taji_plugin::vendor::brokerage::egress::harness::fixed;
        use wiremock::matchers::path_regex;
        use wiremock::{Mock, MockServer, Request, ResponseTemplate};

        let server = MockServer::start().await;
        let gets = AtomicUsize::new(0);
        Mock::given(path_regex("^/v2/aggs/ticker/AAPL/"))
            .respond_with(move |_: &Request| {
                if gets.fetch_add(1, Ordering::SeqCst) < 5 {
                    ResponseTemplate::new(200).set_body_json(json!({"status": "OK", "results": []}))
                } else {
                    ResponseTemplate::new(429)
                }
            })
            .mount(&server)
            .await;
        let refusing = crate::live::tests::Fake::new("auth_failed").await;
        let massive = Massive::at(
            server.uri(),
            Some((refusing.host.clone(), refusing.host.clone())),
        );
        let (_, login) = fixed("massive", &["key"], &[("key", "ms-FAKE-BASIC")]);
        let (verdict, plan) = massive.check(&login).await.expect("massive checks a key");
        assert_eq!(verdict, KeyVerdict::Accepted);
        let sent = || async { server.received_requests().await.unwrap_or_default().len() };
        assert_eq!(sent().await, 1, "one GET checks the key");
        let plan = plan.expect("the check's plan");
        let basic = Some(ClassGrant {
            access: Some(Access::History),
            depth: Some(Depth::Rolling(730)),
            products: BTreeMap::new(),
        });
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
        ] {
            assert_eq!(plan[&class], basic, "{class:?}");
        }
        assert_eq!(plan[&InstrumentClass::Index], None, "its first read learns");
        assert!(!plan.contains_key(&InstrumentClass::Forex));

        let seated = massive.client(login);
        let aapl: Subject = "equity:AAPL".parse().expect("an item");
        let open = 1_704_205_800;
        let burst = (0..8).map(|_| seated.get_bars(&aapl, Timeframe::OneMinute, open, open + 60));
        let served = futures_util::future::join_all(burst)
            .await
            .into_iter()
            .filter(Result::is_ok)
            .count();
        assert_eq!(served, 4, "the check spent one of the five");
        assert_eq!(
            sent().await,
            5,
            "nothing past the budget reached the vendor"
        );
    }

    #[test]
    fn an_auth_failed_close_is_a_plan_refusal() {
        let end = ended("auth_failed: authentication failed");
        assert!(
            matches!(&end, TickEvent::PlanRefused(w) if w == "massive: auth_failed: authentication failed"),
            "{end:?}"
        );
    }

    #[test]
    fn a_lost_socket_still_lapses() {
        let end = ended("connection reset");
        assert!(
            matches!(&end, TickEvent::Lapsed(w) if w == "connection reset"),
            "{end:?}"
        );
    }

    /// A `/v3/snapshot/options` row (`api.massive.com/openapi`'s keys) as its
    /// chain row, and back off its batch.
    #[test]
    fn a_snapshot_row_round_trips_its_chain_batch() {
        let s = json!({"details": {"ticker": "O:AAPL261218C00200000", "shares_per_contract": 100,
            "exercise_style": "american"},
            "last_quote": {"bid": 3.1, "ask": 3.35, "last_updated": 1_790_000_000_000_000_000_i64},
            "last_trade": {"price": 3.2}, "day": {"volume": 1200}, "open_interest": 5400,
            "implied_volatility": 0.2513, "greeks": {"delta": 0.45, "gamma": 0.02,
            "theta": -0.05, "vega": 0.3}});
        let row = chain_row("AAPL", &s).expect("an OCC ticker");
        assert_eq!(row.open_interest, Some(5400));
        holds(
            InstrumentClass::Option,
            DataProduct::Chains,
            std::slice::from_ref(&row),
        );
        taji_trading::hub::fake::round_trips(&[row]);
    }

    /// A fractional open interest is the row's parse error, never truncated.
    #[test]
    fn a_fractional_open_interest_refuses_its_row() {
        let s = json!({"details": {"ticker": "O:AAPL261218C00200000"}, "open_interest": 5400.5});
        assert_eq!(chain_row("AAPL", &s), None);
    }

    /// A span's quote or print sized in a fraction of a share is rounded
    /// (60.5 to 60, half to even); a coin's keeps its fraction.
    #[test]
    fn a_fractional_span_size_is_rounded_but_a_coins() {
        use rust_decimal::Decimal;
        let of = |class| ("X", class, crate::provider());
        let quote = json!({"bid_price":100.5,"bid_size":60.5,"ask_price":100.6,"ask_size":1,"sip_timestamp":1517562000065700400i64,"participant_timestamp":1517562000065700400i64});
        let print = json!({"price":100.5,"size":10.5,"sip_timestamp":1517562000016036600i64,"participant_timestamp":1517562000016036600i64});
        let bid = |class| quote_at(of(class), &quote).and_then(|q| q.bid_size);
        let size = |class| print_at(of(class), &print).and_then(|t| t.size);
        assert_eq!(bid(InstrumentClass::Equity), Some(Decimal::from(60)));
        assert_eq!(size(InstrumentClass::Equity), Some(Decimal::from(10)));
        assert_eq!(bid(InstrumentClass::Crypto), Some(Decimal::new(605, 1)));
        assert_eq!(size(InstrumentClass::Crypto), Some(Decimal::new(105, 1)));
    }

    /// Rows shaped as the trades and quotes paths' answers
    /// (`api.massive.com/openapi`), their figures made up, each with the
    /// `ts_utc` the client stamps: each a tick at its class's stamp, figures
    /// exact, the condition codes as text, the rest the tick's own.
    #[test]
    fn span_rows_are_ticks() {
        use rust_decimal::Decimal;
        let of = |class| ("X", class, crate::provider());
        let stock = json!({"conditions":[12,41],"decimal_size":"100.0","exchange":11,"id":"1","participant_timestamp":1517562000015577000i64,"price":100.5,"sequence_number":1001,"sip_timestamp":1517562000016036600i64,"size":100,"tape":3,"ts_utc":1517562000});
        let trade = print_at(of(InstrumentClass::Equity), &stock).expect("a print");
        assert_eq!(
            (trade.price, trade.size, trade.conditions.as_slice()),
            (
                Decimal::new(1005, 1),
                Some(Decimal::ONE_HUNDRED),
                &["12".to_string(), "41".to_string()][..]
            )
        );
        assert_eq!(
            (trade.ts_event, trade.ts_init),
            (Some(1_517_562_000_016_036_600), 1_517_562_000_016_036_600)
        );
        let pair = json!({"conditions":[1],"exchange":1,"id":"1001","participant_timestamp":1625097600103000000i64,"price":50000,"received_timestamp":1625097600125000000i64,"size":1.5});
        let trade = print_at(of(InstrumentClass::Crypto), &pair).expect("a print");
        assert_eq!(trade.ts_event, Some(1_625_097_600_103_000_000));
        let future = json!({"price":5000,"report_sequence":1001,"sequence_number":1002,"session_end_date":"2024-12-17","size":3,"ticker":"ESZ4","timestamp":1734472799000509200i64});
        let trade = print_at(of(InstrumentClass::Future), &future).expect("a print");
        assert_eq!(
            (trade.ts_event, trade.conditions.len()),
            (Some(1_734_472_799_000_509_200), 0)
        );

        let nbbo = json!({"ask_exchange":0,"ask_price":0,"ask_size":0,"bid_exchange":11,"bid_price":100.5,"bid_size":20,"conditions":[1],"participant_timestamp":1517562000065321200i64,"sequence_number":1003,"sip_timestamp":1517562000065700400i64,"tape":3,"ts_utc":1517562000});
        let quote = quote_at(of(InstrumentClass::Equity), &nbbo).expect("a quote");
        assert_eq!(
            (
                quote.bid_price,
                quote.ask_price,
                quote.bid_size,
                quote.ask_size
            ),
            (
                Some(Decimal::new(1005, 1)),
                Some(Decimal::ZERO),
                Some(Decimal::new(20, 0)),
                Some(Decimal::ZERO)
            )
        );
        assert_eq!(quote.ts_event, Some(1_517_562_000_065_700_400));
        let book = json!({"ask_size":0,"ask_timestamp":1734472800076125400i64,"bid_price":2000,"bid_size":1,"bid_timestamp":1734472800076125400i64,"channel":360,"report_sequence":1004,"sequence_number":1005,"session_end_date":"2024-12-17","ticker":"GCJ5","timestamp":1734472800076125400i64});
        let quote = quote_at(of(InstrumentClass::Future), &book).expect("a quote");
        assert_eq!(
            (quote.bid_price, quote.ask_price, quote.ts_event),
            (
                Some(Decimal::new(2000, 0)),
                None,
                Some(1_734_472_800_076_125_400)
            )
        );
        assert_eq!(quote_at(of(InstrumentClass::Equity), &json!({})), None);
    }

    /// A contract snapshot in the keys the chain's rows read (no recorded
    /// body: the key's plan answers 403): the book at `last_updated`, the last
    /// undated; an index's value at its own.
    #[test]
    fn an_option_snapshot_is_a_pair() {
        let d = |text: &str| text.parse::<rust_decimal::Decimal>().expect("a decimal");
        let body = json!({"symbol": "SPY251219C00650000", "ts_utc": 1,
            "last_quote": {"bid": 2.0, "ask": 2.1, "last_updated": 1_704_205_800_123_456_789_i64},
            "last_trade": {"price": 2.05}, "open_interest": 1234, "greeks": {"delta": 0.5}});
        let (book, trade) = snapshot_row(
            "SPY251219C00650000",
            InstrumentClass::Option,
            &body,
            true,
            9,
        );
        let book = book.expect("a book");
        assert_eq!(
            (book.bid_price, book.ask_price, book.ts_event),
            (
                Some(d("2")),
                Some(d("2.1")),
                Some(1_704_205_800_123_456_789)
            )
        );
        let trade = trade.expect("a last");
        assert_eq!((trade.price, trade.ts_event), (d("2.05"), None));
        assert_eq!((book.delayed, trade.delayed), (Some(true), Some(true)));
        let index = json!({"value": 5000.0, "last_updated": 1_704_205_800_000_000_000_i64});
        let (book, trade) = snapshot_row("$SPX", InstrumentClass::Index, &index, false, 9);
        assert_eq!(book, None);
        assert_eq!(
            trade.map(|t| (t.price, t.ts_event)),
            Some((d("5000"), Some(1_704_205_800_000_000_000)))
        );
    }

    /// The day a snapshot states: a contract's off `day`, whose `previous_close` stands
    /// alone before its first trade, an index's, a coin's and a pair's off `session`; a
    /// future's session `change` is off a settlement, so none.
    #[test]
    fn a_snapshots_day_is_on_its_previous_close() {
        let d = |text: &str| Some(text.parse::<rust_decimal::Decimal>().expect("a decimal"));
        let day = |class, body: &Value| {
            let day = snapshot_row("X", class, body, false, 9).0?.day?;
            Some((day.prev_close, day.change, day.change_pct))
        };
        let moved = json!({"previous_close": 200.0, "change": -5.0, "change_percent": -2.5});
        let stated = Some((d("200"), d("-5"), d("-2.5")));
        assert_eq!(day(InstrumentClass::Option, &json!({"day": moved})), stated);
        let untraded = json!({"day": {"volume": 0, "previous_close": 200.0}});
        assert_eq!(
            day(InstrumentClass::Option, &untraded),
            Some((d("200"), None, None))
        );
        let session = json!({"session": moved});
        for class in [
            InstrumentClass::Index,
            InstrumentClass::Crypto,
            InstrumentClass::Forex,
        ] {
            assert_eq!(day(class, &session), stated, "{class:?}");
        }
        let settled = json!({"session": {"previous_settlement": 200.0, "change": -5.0}});
        assert_eq!(day(InstrumentClass::Future, &settled), None);
    }

    /// Every class Massive sells a now quote of is declared at `Now`, which
    /// the hub's point quoters (`hub::quoters`) keep, and `quote` answers it
    /// off its snapshot: an equity's NBBO (`p` the bid), a future's, a pair's
    /// and a contract's book and last, an index's value as its last.
    #[tokio::test(flavor = "multi_thread")]
    async fn every_class_is_quoted_now_off_its_snapshot() {
        use taji_plugin::vendor::brokerage::egress::harness::fixed;
        use taji_trading::hub::{Hub, fake};
        use wiremock::matchers::{path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        const AT: i64 = 1_704_205_800_000_000_000;
        let server = MockServer::start().await;
        let book =
            json!({"bid": 3.0, "ask": 3.25, "bid_size": 4, "ask_size": 5, "last_updated": AT});
        let last = json!({"price": 3.5, "size": 2, "last_updated": AT});
        let listed = json!({"status": "OK", "results": [{"last_quote": book, "last_trade": last}]});
        let answers = [
            (
                "/v2/last/nbbo/AAPL",
                None,
                json!({"status": "OK", "results": {"t": AT, "p": 3.0, "P": 3.25, "s": 4, "S": 5}}),
            ),
            (
                "/v3/snapshot/options/SPY/O:SPY251219C00650000",
                None,
                json!({"status": "OK", "results": {"last_quote": book, "last_trade": {"price": 3.5}}}),
            ),
            (
                "/futures/v1/snapshot",
                Some(("ticker", "MNQZ6")),
                listed.clone(),
            ),
            (
                "/v3/snapshot",
                Some(("ticker.any_of", "X:BTCUSD")),
                listed.clone(),
            ),
            ("/v3/snapshot", Some(("ticker.any_of", "C:EURUSD")), listed),
            (
                "/v3/snapshot/indices",
                Some(("ticker.any_of", "I:SPX")),
                json!({"status": "OK", "results": [{"value": 3.5, "last_updated": AT}]}),
            ),
        ];
        for (at, word, body) in answers {
            let mock = Mock::given(path(at));
            let mock = match word {
                Some((key, value)) => mock.and(query_param(key, value)),
                None => mock,
            };
            mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }
        let massive = Arc::new(Massive::default());
        let (_, login) = fixed("massive", &["key"], &[("key", "ms-FAKE")]);
        massive.seat_client(MassiveClient::new(login, &server.uri()));
        let (_dir, store) = fake::store();
        let hub = Hub::sourced(
            Vec::new(),
            vec![massive.clone()],
            tokio::runtime::Handle::current(),
            store,
        );
        let cx = fake::cx(&hub, crate::provider());
        let d = |text: &str| text.parse::<rust_decimal::Decimal>().expect("a decimal");
        let full = Some((d("3"), d("3.25"), Some(d("4")), Some(d("5")), Some(AT)));
        let bare = Some((d("3"), d("3.25"), None, None, Some(AT)));
        let printed = Some((d("3.5"), Some(d("2")), Some(AT)));
        for (class, symbol, quote, trade) in [
            (InstrumentClass::Equity, "AAPL", full, None),
            (
                InstrumentClass::Option,
                "SPY251219C00650000",
                bare,
                Some((d("3.5"), None, None)),
            ),
            (InstrumentClass::Future, "MNQZ26", full, printed),
            (InstrumentClass::Crypto, "BTC/USD", full, printed),
            (InstrumentClass::Forex, "EUR/USD", full, printed),
            (
                InstrumentClass::Index,
                "$SPX",
                None,
                Some((d("3.5"), None, Some(AT))),
            ),
        ] {
            assert!(
                READS.contains(&(class, DataProduct::Quotes, Span::Now)),
                "{class:?} declared now"
            );
            let item = Subject::of_row(class, symbol).expect("an item");
            let (book, print) = Source::quote(&*massive, &cx, &item, &Words::new(), 9)
                .await
                .unwrap_or_else(|e| panic!("{class:?}: {e:?}"));
            let book = book.and_then(|q| {
                Some((
                    q.bid_price?,
                    q.ask_price?,
                    q.bid_size,
                    q.ask_size,
                    q.ts_event,
                ))
            });
            let print = print.map(|t| (t.price, t.size, t.ts_event));
            assert_eq!((book, print), (quote, trade), "{class:?}");
        }
    }

    /// A stock `Q` is the book and an index `V` the value as its trade, each
    /// at its `t` (ms); a `T` a print, its `c` its conditions.
    #[test]
    fn socket_quotes_and_prints_are_typed() {
        let q = json!({"ev": "Q", "sym": "AAPL", "bx": 4, "bp": 213.49, "bs": 3, "ax": 7, "ap": 213.51, "as": 2, "c": 0, "t": 1_790_087_405_301_i64, "z": 3});
        let (book, trade) = quote_row(("AAPL", InstrumentClass::Equity), &q, true, 9);
        let book = book.expect("a book");
        assert_eq!(
            [book.bid_price, book.ask_price, book.bid_size, book.ask_size],
            [
                Some(rust_decimal::Decimal::new(21349, 2)),
                Some(rust_decimal::Decimal::new(21351, 2)),
                Some(3.into()),
                Some(2.into())
            ]
        );
        assert_eq!(
            (book.ts_event, book.ts_init),
            (Some(1_790_087_405_301_000_000), 9)
        );
        assert_eq!((trade, book.delayed), (None, Some(true)));

        let v = json!({"ev": "V", "T": "I:SPX", "val": 5000.1, "t": 1_790_087_405_999_i64});
        let (book, trade) = quote_row(("$SPX", InstrumentClass::Index), &v, false, 9);
        assert_eq!(book, None);
        let trade = trade.expect("a value");
        assert_eq!(
            (trade.price, trade.size, trade.ts_event),
            (
                rust_decimal::Decimal::new(50001, 1),
                None,
                Some(1_790_087_405_999_000_000)
            )
        );

        let t = json!({"ev": "T", "sym": "AAPL", "x": 4, "p": 213.5, "s": 100, "c": [12], "t": 1_790_087_405_301_i64});
        let print = print(("AAPL", InstrumentClass::Equity), &t, false, 9).expect("a print");
        assert_eq!(
            (print.price, print.size, print.ts_event, print.ts_init),
            (
                rust_decimal::Decimal::new(2135, 1),
                Some(100.into()),
                Some(1_790_087_405_301_000_000),
                9
            )
        );
        assert_eq!(
            (print.conditions, print.exchange, print.last_eligible),
            (vec!["12".to_string()], None, Some(false))
        );
        assert_eq!(print.off_exchange, Some(true));
    }

    /// A stock print is off-exchange where its `trf_id` (socket `trfi`) is set
    /// or its exchange is 4 (FINRA ADF) or 62 (ORF); any other exchange's is
    /// not. No other class states it, and none states an aggressor.
    #[test]
    fn a_stock_print_states_whether_it_was_reported_off_exchange() {
        let of = ("AAPL", InstrumentClass::Equity);
        let base = json!({"ev": "T", "sym": "AAPL", "p": 213.5, "s": 100, "t": 1_i64});
        let socket = |key: &str, v: Value| {
            let mut t = base.clone();
            t[key] = v;
            print(of, &t, false, 9).expect("a print")
        };
        assert_eq!(socket("x", json!(4)).off_exchange, Some(true));
        assert_eq!(socket("x", json!(62)).off_exchange, Some(true));
        assert_eq!(socket("trfi", json!(202)).off_exchange, Some(true));
        let exchange = socket("x", json!(11));
        assert_eq!(
            (exchange.off_exchange, exchange.aggressor),
            (Some(false), None)
        );

        let row = json!({"price": 100.5, "size": 100, "exchange": 11, "sip_timestamp": 1_i64});
        let rest = |key: &str, v: Value| {
            let mut p = row.clone();
            p[key] = v;
            print_at(("AAPL", InstrumentClass::Equity, crate::provider()), &p).expect("a print")
        };
        assert_eq!(rest("exchange", json!(11)).off_exchange, Some(false));
        assert_eq!(rest("exchange", json!(4)).off_exchange, Some(true));
        assert_eq!(rest("exchange", json!(62)).off_exchange, Some(true));
        let trf = rest("trf_id", json!(3));
        assert_eq!((trf.off_exchange, trf.aggressor), (Some(true), None));

        let coin =
            json!({"price": 50000, "size": 1, "exchange": 4, "participant_timestamp": 1_i64});
        let coin = print_at(("X", InstrumentClass::Crypto, crate::provider()), &coin);
        assert_eq!(coin.expect("a print").off_exchange, None);
    }

    /// An odd lot (37) or out-of-sequence (33) stock print never sets the
    /// last; a regular sale or a sweep (14, 41) does; a crypto print's codes
    /// are not the stock table's.
    #[test]
    fn a_socket_print_is_last_eligible_by_its_conditions() {
        let eligible = |class, c: Value| {
            let t = json!({"ev": "T", "sym": "AAPL", "p": 213.5, "s": 5, "c": c, "t": 1_i64});
            print(("AAPL", class), &t, false, 9)
                .expect("a print")
                .last_eligible
        };
        let equity = InstrumentClass::Equity;
        assert_eq!(eligible(equity, json!([37])), Some(false));
        assert_eq!(eligible(equity, json!([14, 33])), Some(false));
        assert_eq!(eligible(equity, json!([14, 41])), Some(true));
        assert_eq!(eligible(equity, Value::Null), Some(true));
        assert_eq!(eligible(InstrumentClass::Crypto, json!([37])), None);
    }

    /// Every span's prints and quotes of a class off frames shaped as the
    /// documented ones, their figures made up: history's (`/v3/trades`,
    /// `/v3/quotes`, `/futures/v1/{trades,quotes}`), a point quote's snapshot and
    /// the socket's (`T`, `Q`, `XT`, `XQ`, `V`).
    #[test]
    fn each_spans_ticks_fill_what_facts_declares() {
        let of = |class| ("X", class, crate::provider());
        let (equity, option, future, crypto, forex, index) = (
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
            InstrumentClass::Forex,
            InstrumentClass::Index,
        );
        let prints = |class, rows: &[Value]| -> Vec<TradeTick> {
            rows.iter().filter_map(|p| print_at(of(class), p)).collect()
        };
        let book = |class, rows: &[Value]| -> Vec<Pair> {
            rows.iter()
                .map(|q| (quote_at(of(class), q), None))
                .collect()
        };

        let rest = prints(
            equity,
            &[
                json!({"conditions": [12, 41], "exchange": 11, "price": 100.5, "size": 100, "sip_timestamp": 1_517_562_000_016_036_600_i64}),
            ],
        );
        let live = json!({"ev": "T", "sym": "AAPL", "x": 4, "p": 213.5, "s": 100, "c": [12], "t": 1_790_087_405_301_i64});
        let live = print(("AAPL", equity), &live, true, 9).expect("a print");
        holds(equity, DataProduct::Trades, &[rest, vec![live]].concat());

        let rest = prints(
            option,
            &[
                json!({"exchange": 46, "price": 5.5, "sequence_number": 1, "sip_timestamp": 1_401_715_883_806_000_000_i64, "size": 1}),
                json!({"conditions": [209], "exchange": 67, "price": 5.6, "sequence_number": 2, "sip_timestamp": 1_401_716_547_786_000_000_i64, "size": 1}),
            ],
        );
        let live = json!({"ev": "T", "sym": "O:AMC210827C00037000", "x": 65, "p": 1.5, "s": 1, "c": [233], "t": 1_629_820_676_333_i64, "q": 1006});
        let live = print(("AMC210827C00037000", option), &live, false, 9).expect("a print");
        holds(option, DataProduct::Trades, &[rest, vec![live]].concat());

        let rest = prints(
            future,
            &[
                json!({"price": 5000, "report_sequence": 1001, "sequence_number": 1002, "session_end_date": "2024-12-17", "size": 3, "ticker": "ESZ4", "timestamp": 1_734_472_799_000_509_200_i64}),
            ],
        );
        let live = json!({"ev": "T", "sym": "ESZ4", "z": 3, "p": 500_000, "s": 100, "t": 1_734_103_628_363_i64, "q": 1007});
        let live = print(("ESZ24", future), &live, false, 9).expect("a print");
        holds(future, DataProduct::Trades, &[rest, vec![live]].concat());

        let rest = prints(
            crypto,
            &[
                json!({"conditions": [1], "exchange": 1, "id": "1001", "participant_timestamp": 1_625_097_600_103_000_000_i64, "price": 50000, "received_timestamp": 1_625_097_600_125_000_000_i64, "size": 1.5}),
            ],
        );
        let live = json!({"ev": "XT", "pair": "BTC-USD", "p": 50_000.5, "t": 1_610_462_007_425_i64, "s": 0.5, "c": [2], "i": 1001, "x": 3, "r": 1_610_462_007_576_i64});
        let live = print(("BTC/USD", crypto), &live, false, 9).expect("a print");
        holds(crypto, DataProduct::Trades, &[rest, vec![live]].concat());

        let at = 1_704_205_800_000_000_000_i64;
        let socket = |class, symbol, frame: Value| quote_row((symbol, class), &frame, false, 9);
        let nbbo = json!({"ask_exchange": 0, "ask_price": 100.6, "ask_size": 1, "bid_exchange": 11, "bid_price": 100.5, "bid_size": 20, "conditions": [1], "participant_timestamp": 1_517_562_000_065_321_200_i64, "sequence_number": 1003, "sip_timestamp": 1_517_562_000_065_700_400_i64, "tape": 3});
        let mut quotes = book(equity, &[nbbo]);
        let now = json!({"t": at, "p": 3.0, "P": 3.25, "s": 4, "S": 5});
        quotes.push(snapshot_row("AAPL", equity, &now, false, 9));
        let q = json!({"ev": "Q", "sym": "AAPL", "bx": 4, "bp": 213.49, "bs": 3, "ax": 7, "ap": 213.51, "as": 2, "c": 0, "t": 1_790_087_405_301_i64, "z": 3});
        quotes.push(socket(equity, "AAPL", q));
        holds(equity, DataProduct::Quotes, &quotes);

        let history = json!({"ask_exchange": 323, "ask_price": 100.5, "ask_size": 10, "bid_exchange": 316, "bid_price": 100, "bid_size": 1, "sequence_number": 1008, "sip_timestamp": 1_645_119_125_346_243_600_i64});
        let mut quotes = book(option, &[history]);
        let day = json!({"previous_close": 0.04, "change": 0.01, "change_percent": 25.0});
        let now = json!({"last_quote": {"ask": 100.5, "ask_size": 10, "bid": 100, "bid_size": 20, "last_updated": at, "midpoint": 100.25, "timeframe": "REAL-TIME"},
            "last_trade": {"conditions": [209], "exchange": 316, "price": 0.05, "sip_timestamp": at, "size": 2, "timeframe": "REAL-TIME"},
            "day": day});
        quotes.push(snapshot_row("AAPL211022C00150000", option, &now, false, 9));
        let q = json!({"ev": "Q", "sym": "O:SPY241220P00720000", "bx": 302, "ax": 302, "bp": 5.5, "ap": 5.6, "bs": 10, "as": 20, "t": 1_644_506_128_351_i64, "q": 1009});
        quotes.push(socket(option, "SPY241220P00720000", q));
        holds(option, DataProduct::Quotes, &quotes);

        let value = json!({"value": 5000.0, "last_updated": at, "session": day});
        let mut quotes = vec![snapshot_row("$SPX", index, &value, false, 9)];
        let v = json!({"ev": "V", "T": "I:SPX", "val": 5000.1, "t": 1_790_087_405_999_i64});
        quotes.push(socket(index, "$SPX", v));
        holds(index, DataProduct::Quotes, &quotes);

        let history = json!({"ask_price": 2000.5, "ask_size": 1, "ask_timestamp": 1_734_472_770_000_588_000_i64, "bid_price": 2000, "bid_size": 1, "bid_timestamp": 1_734_472_736_352_455_200_i64, "channel": 360, "report_sequence": 1010, "sequence_number": 1011, "session_end_date": "2024-12-17", "ticker": "GCJ5", "timestamp": 1_734_472_770_000_588_000_i64});
        let mut quotes = book(future, &[history]);
        let pair = json!({"last_quote": {"ask": 3.25, "ask_size": 5, "bid": 3.0, "bid_size": 4, "last_updated": at},
            "last_trade": {"price": 3.5, "size": 2, "last_updated": at}, "session": day});
        quotes.push(snapshot_row("MNQZ26", future, &pair, false, 9));
        let q = json!({"ev": "Q", "sym": "ESZ4", "bp": 100.5, "bs": 100, "bt": 1_734_103_628_360_i64, "ap": 100.55, "as": 20, "at": 1_734_103_628_350_i64, "t": 1_536_036_818_784_i64});
        quotes.push(socket(future, "ESZ24", q));
        holds(future, DataProduct::Quotes, &quotes);

        let mut quotes = vec![snapshot_row("BTC/USD", crypto, &pair, false, 9)];
        let q = json!({"ev": "XQ", "pair": "BTC-USD", "bp": 50_000, "bs": 0.5, "ap": 50_001, "as": 1.5, "t": 1_610_462_411_115_i64, "x": 1, "r": 1_610_462_411_128_i64});
        quotes.push(socket(crypto, "BTC/USD", q));
        holds(crypto, DataProduct::Quotes, &quotes);
        holds(
            forex,
            DataProduct::Quotes,
            &[snapshot_row("EUR/USD", forex, &pair, false, 9)],
        );
    }

    // The reference mappers' fixtures are shaped as `api.massive.com/openapi`'s
    // responses, their figures made up, as `read` wraps them.

    /// A fetch instant after every fixture date.
    const SEEN: i64 = 1_790_000_000;

    fn d(text: &str) -> rust_decimal::Decimal {
        text.parse().expect("a decimal")
    }

    fn on(y: i32, m: u32, day: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(y, m, day)
    }

    /// `GET /v3/reference/tickers/AAPL`'s `results`.
    fn aapl_overview() -> Value {
        json!({"active": true, "address": {"address1": "<ADDRESS>", "city": "Example City",
            "postal_code": "00000", "state": "CA"},
            "branding": {"icon_url": "https://api.massive.com/v1/reference/company-branding/example/images/icon.png",
                "logo_url": "https://api.massive.com/v1/reference/company-branding/example/images/logo.svg"},
            "cik": "0000000001", "composite_figi": "BBG000000001", "currency_name": "usd",
            "description": "An example company that makes example products.",
            "homepage_url": "https://www.example.com", "list_date": "2000-01-03", "locale": "us",
            "market": "stocks", "market_cap": 1_000_000_000_000_i64, "name": "Apple Inc.",
            "phone_number": "555-0101", "primary_exchange": "XNAS", "round_lot": 100,
            "share_class_figi": "BBG000000002", "share_class_shares_outstanding": 1_000_000_000_i64,
            "sic_code": "3571", "sic_description": "ELECTRONIC COMPUTERS", "ticker": "AAPL",
            "ticker_root": "AAPL", "total_employees": 1_000, "type": "CS",
            "weighted_shares_outstanding": 1_000_000_000_i64})
    }

    /// `/v3/reference/options/contracts/{t}`'s `results`.
    fn aapl_call() -> Value {
        json!({"additional_underlyings": [{"amount": 100, "type": "equity", "underlying": "XYZ"},
            {"amount": 50.5, "type": "currency", "underlying": "USD"}], "cfi": "OCASPS",
            "contract_type": "call", "exercise_style": "american", "expiration_date": "2021-11-19",
            "primary_exchange": "BATO", "shares_per_contract": 100, "strike_price": 85,
            "ticker": "O:AAPL211119C00085000", "underlying_ticker": "AAPL"})
    }

    /// `/futures/v1/contracts`' first `results` row.
    fn corn_contract() -> Value {
        json!({"active": true, "date": "2026-01-14", "days_to_maturity": 181,
            "first_trade_date": "2026-01-05", "group_code": "CN", "last_trade_date": "2026-07-14",
            "max_order_quantity": 1000, "min_order_quantity": 1, "name": "00CN5 Future",
            "product_code": "00C", "settlement_date": "2026-07-14", "settlement_tick_size": 0.005,
            "spread_tick_size": 0.005, "ticker": "00CN5", "trade_tick_size": 0.005,
            "trading_venue": "XCBT", "type": "single"})
    }

    /// The option contract, futures contract and ticker overview fixtures:
    /// each its instrument row.
    #[test]
    fn instrument_rows_map_each_listing() {
        let body = json!({"rows": [
            {"symbol": "AAPL", "raw": aapl_overview()},
            {"symbol": "AAPL211119C00085000", "raw": aapl_call()},
            {"symbol": "00CN25", "raw": corn_contract()},
            {"raw": {"ticker": "NOSYMBOL"}},
        ]});
        let rows = instrument_rows(&body, SEEN);
        assert_eq!(rows.len(), 3, "a row without its symbol is dropped");
        let stock = &rows[0];
        assert_eq!(
            (
                stock.symbol.as_str(),
                stock.knowable_utc,
                stock.class.as_deref(),
                stock.kind.as_deref()
            ),
            ("AAPL", SEEN, Some("equity"), Some("stock"))
        );
        assert_eq!(
            (
                stock.exchange.as_deref(),
                stock.currency.as_deref(),
                stock.tradable
            ),
            (Some("XNAS"), Some("USD"), Some(true))
        );
        assert_eq!(
            (stock.listed_date, stock.tick_size, stock.multiplier),
            (on(2000, 1, 3), None, None)
        );

        let call = &rows[1];
        assert_eq!(
            (
                call.class.as_deref(),
                call.kind.as_deref(),
                call.exchange.as_deref(),
                call.expiry_date
            ),
            (
                Some("option"),
                Some("option"),
                Some("BATO"),
                on(2021, 11, 19)
            )
        );
        assert_eq!(
            (
                call.underlying.as_deref(),
                call.strike,
                call.right.as_deref(),
                call.style.as_deref(),
                call.multiplier
            ),
            (
                Some("AAPL"),
                Some(d("85")),
                Some("call"),
                Some("american"),
                Some(d("100"))
            )
        );
        assert_eq!(call.knowable_utc, SEEN);

        let corn = &rows[2];
        // The end of 2026-01-14 in New York (EST).
        assert_eq!(corn.knowable_utc, 1_768_453_200);
        assert_eq!(
            (
                corn.class.as_deref(),
                corn.exchange.as_deref(),
                corn.tick_size,
                corn.min_quantity
            ),
            (Some("future"), Some("XCBT"), Some(d("0.005")), Some(d("1")))
        );
        assert_eq!(
            (corn.listed_date, corn.expiry_date, corn.tradable),
            (on(2026, 1, 5), on(2026, 7, 14), Some(true))
        );
        assert_eq!(corn.tick_schedule, vec![]);
        assert!(reference::instrument::to_batch(&rows).is_ok());

        // A delisted ticker states `delisted_utc` (the tickers schema, fetched 2026-12-04).
        let gone = json!({"rows": [{"symbol": "GONEQ", "raw": {"active": false,
            "delisted_utc": "2015-03-12T00:00:00Z", "list_date": "2001-06-04",
            "primary_exchange": "XNYS", "currency_name": "usd", "type": "CS"}}]});
        let mut stocks = of_class(InstrumentClass::Equity, &rows, |r| &r.symbol);
        stocks.extend(instrument_rows(&gone, SEEN));
        holds(InstrumentClass::Equity, DataProduct::Instrument, &stocks);
        for class in [InstrumentClass::Option, InstrumentClass::Future] {
            let held = of_class(class, &rows, |r| &r.symbol);
            holds(class, DataProduct::Instrument, &held);
        }

        // Fetched during its own `date`, a contract is knowable when seen; an
        // option read `as_of` its expiry at that date's end.
        let midday = 1_768_410_000;
        let rows = instrument_rows(&json!({"rows": [body["rows"][2].clone()]}), midday);
        assert_eq!(rows[0].knowable_utc, midday);
        let mut as_of = body["rows"][1].clone();
        as_of["raw"]["as_of"] = json!("2021-11-19");
        let rows = instrument_rows(&json!({"rows": [as_of]}), SEEN);
        assert_eq!(rows[0].knowable_utc, 1_637_384_400);
    }

    /// `/v3/reference/tickers`', `/v3/reference/options/contracts`' and
    /// `/futures/v1/contracts`' shapes, a pair and an index in the tickers
    /// schema's keys, and a futures product: each a listing in Taji's symbol
    /// but the product, which names no contract.
    #[test]
    fn search_rows_are_listings_in_tajis_symbols() {
        let body = json!({"rows": [
            {"active": true, "cik": "0000000002", "composite_figi": "BBG000000003",
                "currency_name": "usd", "last_updated_utc": "2021-04-25T00:00:00Z", "locale": "us",
                "market": "stocks", "name": "Agilent Technologies Inc.", "primary_exchange": "XNYS",
                "share_class_figi": "BBG000000004", "ticker": "A", "type": "CS"},
            {"cfi": "OCASPS", "contract_type": "call", "exercise_style": "american",
                "expiration_date": "2021-11-19", "primary_exchange": "BATO", "shares_per_contract": 100,
                "strike_price": 85, "ticker": "O:AAPL211119C00085000", "underlying_ticker": "AAPL"},
            {"active": true, "date": "2026-01-14", "last_trade_date": "2026-07-14",
                "name": "00CN5 Future", "product_code": "00C", "ticker": "00CN5",
                "trading_venue": "XCBT", "type": "single"},
            {"active": true, "market": "crypto", "name": "Bitcoin - United States dollar",
                "base_currency_symbol": "BTC", "currency_symbol": "USD", "ticker": "X:BTCUSD"},
            {"active": true, "market": "indices", "name": "S&P 500", "ticker": "I:SPX"},
            {"active": true, "market": "fx", "name": "Euro - United States Dollar",
                "base_currency_symbol": "EUR", "currency_symbol": "USD", "ticker": "C:EURUSD"},
            {"name": "1% Fuel Oil Barges FOB Rdam (Platts)", "product_code": "EBE",
                "trading_venue": "XNYM", "type": "single"},
            {"active": true, "last_trade_date": "2026-03-20", "product_code": "ES",
                "ticker": "ESH6", "type": "combo"},
        ]});
        let rows = search_rows(&body, SEEN);
        let symbols: Vec<&str> = rows.iter().map(|r| r.symbol.as_str()).collect();
        assert_eq!(
            symbols,
            [
                "A",
                "AAPL211119C00085000",
                "00CN25",
                "BTC/USD",
                "$SPX",
                "EUR/USD"
            ]
        );
        assert_eq!(rows[5].class.as_deref(), Some("forex"));
        assert!(rows.iter().all(|r| r.knowable_utc == SEEN));
        assert!(
            rows.iter()
                .all(|r| r.provider.as_deref() == Some("massive"))
        );
        let a = &rows[0];
        assert_eq!(
            (
                a.name.as_deref(),
                a.class.as_deref(),
                a.kind.as_deref(),
                a.exchange.as_deref(),
                a.active
            ),
            (
                Some("Agilent Technologies Inc."),
                Some("equity"),
                Some("stock"),
                Some("XNYS"),
                Some(true)
            )
        );
        let call = &rows[1];
        assert_eq!(
            (
                call.class.as_deref(),
                call.kind.as_deref(),
                call.underlying.as_deref(),
                call.expiry_date
            ),
            (
                Some("option"),
                Some("option"),
                Some("AAPL"),
                on(2021, 11, 19)
            )
        );
        let corn = &rows[2];
        assert_eq!(
            (
                corn.class.as_deref(),
                corn.exchange.as_deref(),
                corn.underlying.as_deref(),
                corn.expiry_date
            ),
            (Some("future"), Some("XCBT"), Some("00C"), on(2026, 7, 14))
        );
        assert_eq!(
            (rows[3].class.as_deref(), rows[4].class.as_deref()),
            (Some("crypto"), Some("index"))
        );
        assert!(reference::search::to_batch(&rows).is_ok());
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Index,
            InstrumentClass::Future,
            InstrumentClass::Crypto,
        ] {
            let held = of_class(class, &rows, |r| &r.symbol);
            holds(class, DataProduct::Search, &held);
        }

        // The pair's and the index's listing as the overview's body: the keys the
        // tickers schema names for them, no recorded overview of either class.
        let listing = |at: usize, symbol: &str| json!({"symbol": symbol, "raw": body["rows"][at]});
        let overview = json!({"rows": [listing(3, "BTC/USD"), listing(4, "$SPX")]});
        for (class, product) in [
            (InstrumentClass::Crypto, DataProduct::Instrument),
            (InstrumentClass::Index, DataProduct::Instrument),
        ] {
            let held = of_class(class, &instrument_rows(&overview, SEEN), |r| &r.symbol);
            holds(class, product, &held);
        }
        for class in [InstrumentClass::Crypto, InstrumentClass::Index] {
            let held = of_class(class, &details_rows(&overview, SEEN), |r| &r.symbol);
            holds(class, DataProduct::Details, &held);
        }
    }

    /// A contract's one-digit year is the nearest to its date that ends in
    /// it: a December SOFR contract ends the next March, a January crude
    /// contract the December before, and a decade turns.
    #[test]
    fn a_contracts_year_is_read_off_its_date() {
        assert_eq!(
            future_symbol(&json!("SR3Z5"), on(2026, 3, 17)).as_deref(),
            Some("SR3Z25")
        );
        assert_eq!(
            future_symbol(&json!("CLF6"), on(2025, 12, 19)).as_deref(),
            Some("CLF26")
        );
        assert_eq!(
            future_symbol(&json!("ESZ6"), on(2026, 3, 1)).as_deref(),
            Some("ESZ26")
        );
        assert_eq!(
            future_symbol(&json!("ESH0"), on(2029, 12, 20)).as_deref(),
            Some("ESH30")
        );
        assert_eq!(future_symbol(&json!("ESZ6"), None), None);
        assert_eq!(
            future_symbol(&json!("ESZ24"), None).as_deref(),
            Some("ESZ24")
        );
        assert_eq!(future_symbol(&json!("ESZ5-ESH6"), on(2026, 3, 1)), None);
        assert_eq!(future_symbol(&json!("SPY"), on(2026, 3, 1)), None);
    }

    /// A ticker overview as its details row, knowable when
    /// fetched; the shares and market cap exact.
    #[test]
    fn details_rows_map_the_ticker_overview() {
        let body = json!({"rows": [{"symbol": "AAPL", "raw": aapl_overview()}, {"raw": {}},
            {"symbol": "AAPL211119C00085000", "raw": aapl_call()},
            {"symbol": "00CN25", "raw": corn_contract()}]});
        let rows = details_rows(&body, SEEN);
        assert_eq!(rows.len(), 3);
        let call = &rows[1];
        assert_eq!(
            (
                call.kind.as_deref(),
                call.exchange.as_deref(),
                call.expiry_date,
                call.underlying.as_deref(),
                call.strike,
                call.right.as_deref()
            ),
            (
                Some("option"),
                Some("BATO"),
                on(2021, 11, 19),
                Some("AAPL"),
                Some(d("85")),
                Some("call")
            )
        );
        let corn = &rows[2];
        assert_eq!(
            (
                corn.name.as_deref(),
                corn.kind.as_deref(),
                corn.exchange.as_deref(),
                corn.expiry_date,
                corn.tradable,
                corn.knowable_utc
            ),
            (
                Some("00CN5 Future"),
                Some("future"),
                Some("CBOT"),
                on(2026, 7, 14),
                Some(true),
                SEEN
            )
        );
        let r = &rows[0];
        assert_eq!((r.symbol.as_str(), r.knowable_utc), ("AAPL", SEEN));
        assert_eq!(
            (
                r.name.as_deref(),
                r.kind.as_deref(),
                r.exchange.as_deref(),
                r.currency.as_deref(),
                r.country.as_deref()
            ),
            (
                Some("Apple Inc."),
                Some("stock"),
                Some("NASDAQ"),
                Some("USD"),
                Some("US")
            )
        );
        assert_eq!(
            (
                r.industry.as_deref(),
                r.headquarters.as_deref(),
                r.employees,
                r.homepage.as_deref()
            ),
            (
                Some("ELECTRONIC COMPUTERS"),
                Some("Example City, CA"),
                Some(1_000),
                Some("https://www.example.com")
            )
        );
        assert_eq!(
            (r.figi.as_deref(), r.cik.as_deref(), r.list_date, r.tradable),
            (
                Some("BBG000000001"),
                Some("0000000001"),
                on(2000, 1, 3),
                Some(true)
            )
        );
        assert!(
            r.description
                .as_deref()
                .unwrap()
                .starts_with("An example company")
        );
        assert!(r.logo_url.as_deref().unwrap().ends_with("logo.svg"));
        assert_eq!(
            (r.market_cap, r.shares_outstanding),
            (Some(d("1000000000000")), Some(d("1000000000")))
        );
        assert_eq!((r.pe, r.high_52w, r.ceo.as_deref()), (None, None, None));
        assert!(reference::details::to_batch(&rows).is_ok());
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Option,
            InstrumentClass::Future,
        ] {
            let held = of_class(class, &rows, |r| &r.symbol);
            holds(class, DataProduct::Details, &held);
        }
    }

    /// A row's unit is its line's one unit.
    fn units_are_the_lines(rows: &[reference::fundamentals::Row]) {
        for r in rows {
            assert_eq!(r.unit, r.line.map(reference::Line::unit), "{r:?}");
        }
    }

    /// The one sign convention: a tax expense and a benefit both flip, and the
    /// lines that are not costs (`revenue`) stay as stated.
    #[test]
    fn costs_are_negative_and_a_tax_benefit_positive() {
        use reference::Line;
        let line = |taxes: i64, line| {
            let rows = fundamentals_rows(
                &json!({"rows": [{"kind": "income", "tickers": ["A"], "timeframe": "annual",
                    "period_end": "2025-12-31", "filing_date": "2026-02-01", "revenue": 100,
                    "income_taxes": taxes}]}),
                SEEN,
            );
            units_are_the_lines(&rows);
            rows.iter()
                .find(|r| r.line == Some(line))
                .and_then(|r| r.value)
        };
        assert_eq!(line(12, Line::IncomeTaxes), Some(d("-12")));
        assert_eq!(line(-3, Line::IncomeTaxes), Some(d("3")));
        assert_eq!(line(12, Line::Revenue), Some(d("100")));
    }

    /// `/stocks/financials/v1/income-statements`' shape: one row per line, a
    /// cost negative (Massive states it positive), a tax benefit positive,
    /// knowable at the end of its `filing_date` (EDT); `/stocks/v1/short-volume`'s
    /// at the end of its `date`; `/stocks/vX/float`'s when fetched.
    #[test]
    fn fundamentals_rows_map_statements_short_volume_and_float() {
        use reference::{FundamentalKind, Line, Period, Unit};
        let income = json!({"basic_earnings_per_share": 1.5, "basic_shares_outstanding": 15_000_000_000_i64,
            "cik": "0000000001", "consolidated_net_income_loss": 25_000_000_000_i64,
            "cost_of_revenue": 60_000_000_000_i64, "diluted_earnings_per_share": 1.5,
            "diluted_shares_outstanding": 15_000_000_000_i64, "ebitda": 32_000_000_000_i64,
            "filing_date": "2025-08-01", "fiscal_quarter": 3, "fiscal_year": 2025,
            "gross_profit": 40_000_000_000_i64, "income_before_income_taxes": 30_000_000_000_i64,
            "income_taxes": 5_000_000_000_i64,
            "net_income_loss_attributable_common_shareholders": 25_000_000_000_i64,
            "operating_income": 30_000_000_000_i64, "other_income_expense": -100_000_000,
            "other_operating_expenses": 0, "period_end": "2025-06-28",
            "research_development": 9_000_000_000_i64, "revenue": 100_000_000_000_i64,
            "selling_general_administrative": 7_000_000_000_i64, "tickers": ["AAPL"],
            "timeframe": "quarterly", "total_operating_expenses": 10_000_000_000_i64,
            "total_other_income_expense": -100_000_000, "ts_utc": 1, "kind": "income"});
        let balance = json!({"cash_and_equivalents": 40_000_000_000_i64, "filing_date": "2025-08-01",
            "fiscal_quarter": 3, "fiscal_year": 2025, "period_end": "2025-06-28", "tickers": ["AAPL"],
            "timeframe": "quarterly", "total_assets": 300_000_000_000_i64, "revenue": 1,
            "kind": "balance"});
        let short_volume = json!({"adf_short_volume": 0, "date": "2025-03-25", "exempt_volume": 1,
            "nyse_short_volume": 1000, "short_volume": 2000, "short_volume_ratio": 20,
            "ticker": "A", "total_volume": 10_000, "kind": "short_volume"});
        let float = json!({"effective_date": "2025-11-01", "free_float": 15_000_000_000_i64,
            "free_float_percent": 98.5, "ticker": "AAPL", "kind": "float"});
        let rows = fundamentals_rows(
            &json!({"rows": [income, balance, short_volume, float, {"revenue": 1, "kind": "income"}]}),
            SEEN,
        );
        let income: Vec<_> = rows
            .iter()
            .filter(|r| r.kind == Some(FundamentalKind::Income))
            .collect();
        units_are_the_lines(&rows);
        let lines: Vec<_> = income.iter().map(|r| (r.line, r.value, r.unit)).collect();
        let usd = |line, value| (Some(line), Some(d(value)), Some(Unit::USD));
        assert_eq!(
            lines,
            [
                usd(Line::Revenue, "100000000000"),
                usd(Line::CostOfRevenue, "-60000000000"),
                usd(Line::GrossProfit, "40000000000"),
                usd(Line::TotalOperatingExpenses, "-10000000000"),
                usd(Line::OperatingIncome, "30000000000"),
                usd(Line::TotalOtherIncomeExpense, "-100000000"),
                usd(Line::IncomeBeforeIncomeTaxes, "30000000000"),
                usd(Line::IncomeTaxes, "-5000000000"),
                usd(Line::NetIncome, "25000000000"),
                usd(Line::NetIncomeCommon, "25000000000"),
            ]
        );
        let revenue = income[0];
        assert_eq!(
            (
                revenue.symbol.as_str(),
                revenue.line,
                revenue.value,
                revenue.unit
            ),
            (
                "AAPL",
                Some(Line::Revenue),
                Some(d("100000000000")),
                Some(Unit::USD)
            )
        );
        assert_eq!(
            (
                revenue.period,
                revenue.period_end_date,
                revenue.fiscal_year,
                revenue.fiscal_quarter
            ),
            (
                Some(Period::Quarterly),
                on(2025, 6, 28),
                Some(2025),
                Some(3)
            )
        );
        assert!(income.iter().all(|r| r.knowable_utc == 1_754_107_200));

        let sv = rows
            .iter()
            .find(|r| r.kind == Some(FundamentalKind::ShortVolume))
            .unwrap();
        assert_eq!(
            (
                sv.symbol.as_str(),
                sv.knowable_utc,
                sv.period,
                sv.period_end_date
            ),
            ("A", 1_742_961_600, Some(Period::Day), on(2025, 3, 25))
        );
        assert_eq!(
            (sv.line, sv.value, sv.unit),
            (Some(Line::ShortVolume), Some(d("2000")), Some(Unit::Shares))
        );
        let fl = rows
            .iter()
            .find(|r| r.kind == Some(FundamentalKind::Float))
            .unwrap();
        assert_eq!(
            (
                fl.knowable_utc,
                fl.period,
                fl.period_end_date,
                fl.line,
                fl.value
            ),
            (
                SEEN,
                Some(Period::Snapshot),
                on(2025, 11, 1),
                Some(Line::Float),
                Some(d("15000000000"))
            )
        );
        assert_eq!(
            rows.len(),
            14,
            "the balance sheet adds its two lines, the symbol-less row none"
        );
        assert!(reference::fundamentals::to_batch(&rows).is_ok());
        holds(InstrumentClass::Equity, DataProduct::Fundamentals, &rows);
    }

    /// A balance sheet and a cash flow map their lines, knowable at the end of
    /// their `filing_date`; capex is negative whichever way the vendor signs
    /// it; a `trailing_twelve_months` row is a `ttm` one, its cost negative too;
    /// another timeframe maps none.
    #[test]
    fn balance_and_cash_flow_map_their_lines_and_the_vendor_ttm_is_kept() {
        use reference::{FundamentalKind, Line, Period};
        let at = |kind, timeframe| {
            json!({"kind": kind, "tickers": ["AAPL"], "timeframe": timeframe,
                "fiscal_year": 2025, "fiscal_quarter": 3, "period_end": "2025-06-28",
                "filing_date": "2025-08-01"})
        };
        let with = |mut row: Value, lines: Value| {
            for (k, v) in lines.as_object().unwrap() {
                row[k] = v.clone();
            }
            row
        };
        let balance = with(
            at("balance", "quarterly"),
            json!({"cash_and_equivalents": 36, "total_current_assets": 100, "total_assets": 331,
                "total_current_liabilities": 80, "debt_current": 5,
                "long_term_debt_and_capital_lease_obligations": 90, "total_liabilities": 264,
                "total_equity": 67, "total_liabilities_and_equity": 331, "inventories": 7,
                "treasury_stock": 12, "receivables": 4}),
        );
        let flow = |capex: i64| {
            with(
                at("cash_flow", "annual"),
                json!({"net_cash_from_operating_activities": 120,
                    "net_cash_from_investing_activities": -20,
                    "net_cash_from_financing_activities": -90,
                    "purchase_of_property_plant_and_equipment": capex}),
            )
        };
        let rows = fundamentals_rows(
            &json!({"rows": [balance, flow(9), flow(-9),
                with(at("income", "trailing_twelve_months"),
                    json!({"revenue": 400, "cost_of_revenue": 160})),
                at("balance", "weekly")]}),
            SEEN,
        );
        units_are_the_lines(&rows);
        let got = |kind| -> Vec<_> {
            rows.iter()
                .filter(|r| r.kind == Some(kind))
                .map(|r| (r.line.unwrap(), r.value.unwrap()))
                .collect()
        };
        assert_eq!(
            got(FundamentalKind::Balance),
            [
                (Line::CashAndEquivalents, d("36")),
                (Line::TotalCurrentAssets, d("100")),
                (Line::TotalAssets, d("331")),
                (Line::TotalCurrentLiabilities, d("80")),
                (Line::DebtCurrent, d("5")),
                (Line::LongTermDebt, d("90")),
                (Line::TotalLiabilities, d("264")),
                (Line::TotalEquity, d("67")),
                (Line::TotalLiabilitiesAndEquity, d("331")),
                (Line::Inventories, d("7")),
                (Line::TreasuryStock, d("-12")),
            ]
        );
        let flows = got(FundamentalKind::CashFlow);
        assert_eq!(flows.len(), 8);
        assert_eq!(
            [flows[3], flows[7]],
            [(Line::Capex, d("-9")), (Line::Capex, d("-9"))]
        );
        assert_eq!(flows[0], (Line::OperatingCashFlow, d("120")));
        assert_eq!(flows[1], (Line::InvestingCashFlow, d("-20")));
        assert_eq!(
            got(FundamentalKind::Income),
            [(Line::Revenue, d("400")), (Line::CostOfRevenue, d("-160"))]
        );
        assert_eq!(rows.len(), 11 + 8 + 2, "no weekly row");
        assert!(rows.iter().all(|r| {
            (r.period == Some(Period::Ttm)) == (r.kind == Some(FundamentalKind::Income))
        }));
        assert!(rows.iter().all(|r| r.knowable_utc == 1_754_107_200));
        assert!(reference::fundamentals::to_batch(&rows).is_ok());
    }

    /// `/stocks/financials/v1/ratios`' shape: each ratio Taji has a line for,
    /// a return stated as a fraction in percent, as of its `date` and knowable
    /// when fetched; the others map none.
    #[test]
    fn ratios_map_the_lines_defined_alike() {
        use reference::{FundamentalKind, Line, Period};
        let body = json!({"rows": [{"average_volume": 1_000_000, "cash": 0.2, "cik": "0000000001",
            "current": 0.9, "date": "2025-03-14", "debt_to_equity": 1.25, "dividend_yield": 0.01,
            "earnings_per_share": 5.0, "enterprise_value": 2_100_000, "ev_to_ebitda": 20.5,
            "ev_to_sales": 8.0, "free_cash_flow": 90_000, "market_cap": 2_000_000, "price": 100.0,
            "price_to_book": 40.5, "price_to_cash_flow": 21.0, "price_to_earnings": 20.0,
            "price_to_free_cash_flow": 22.5, "price_to_sales": 7.75, "quick": 0.8,
            "return_on_assets": 0.255, "return_on_equity": 1.375, "ticker": "A",
            "kind": "ratios"}]});
        let rows = fundamentals_rows(&body, SEEN);
        units_are_the_lines(&rows);
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.line.unwrap(), r.value.unwrap()))
            .collect();
        assert_eq!(
            got,
            [
                (Line::Pe, d("20")),
                (Line::Ps, d("7.75")),
                (Line::Pfcf, d("22.5")),
                (Line::Pb, d("40.5")),
                (Line::MarketCap, d("2000000")),
                (Line::EnterpriseValue, d("2100000")),
                (Line::ReturnOnEquity, d("137.5")),
                (Line::ReturnOnAssets, d("25.5")),
                (Line::CurrentRatio, d("0.9")),
                (Line::DebtToEquity, d("1.25")),
            ]
        );
        assert!(rows.iter().all(|r| {
            (r.kind, r.period, r.period_end_date, r.knowable_utc)
                == (
                    Some(FundamentalKind::Ratios),
                    Some(Period::Snapshot),
                    on(2025, 3, 14),
                    SEEN,
                )
        }));
        assert!(reference::fundamentals::to_batch(&rows).is_ok());
    }

    /// `/stocks/v1/short-interest`'s shape, settled 2025-03-14, is
    /// knowable at the end of 2025-03-28 in New York (EDT), never at its
    /// settlement: FINRA publishes about seven business days later.
    #[test]
    fn short_interest_is_knowable_two_weeks_after_settlement() {
        use reference::{FundamentalKind, Line, Period, Unit};
        let body = json!({"rows": [{"avg_daily_volume": 2_000_000, "days_to_cover": 1.5,
            "settlement_date": "2025-03-14", "short_interest": 4_000_000, "ticker": "A",
            "kind": "short_interest"}]});
        let rows = fundamentals_rows(&body, SEEN);
        assert_eq!(rows.len(), 2);
        units_are_the_lines(&rows);
        let r = &rows[0];
        assert_eq!(r.knowable_utc, 1_743_220_800);
        assert_eq!(
            (
                r.symbol.as_str(),
                r.kind,
                r.period,
                r.period_end_date,
                r.line,
                r.value,
                r.unit
            ),
            (
                "A",
                Some(FundamentalKind::ShortInterest),
                Some(Period::Snapshot),
                on(2025, 3, 14),
                Some(Line::ShortInterest),
                Some(d("4000000")),
                Some(Unit::Shares)
            )
        );
        let days = &rows[1];
        assert_eq!(
            (days.line, days.value, days.unit, days.kind, days.period),
            (
                Some(Line::DaysToCover),
                Some(d("1.5")),
                Some(Unit::Ratio),
                r.kind,
                r.period
            )
        );
        assert_eq!(
            (days.period_end_date, days.knowable_utc),
            (r.period_end_date, r.knowable_utc)
        );
    }

    /// `/v2/reference/news`' shape: knowable when published.
    #[test]
    fn news_rows_map_the_story() {
        let story = json!({"amp_url": "https://m.example.com/news/example-headline?ampMode=1",
            "article_url": "https://example.com/news/example-headline-1",
            "author": "Example Author",
            "description": "An example description of the story.",
            "id": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "image_url": "https://example.com/news/image.jpg",
            "insights": [{"sentiment": "positive", "sentiment_reasoning": "An example reason.", "ticker": "UBS"}],
            "keywords": ["Example", "keywords"],
            "published_utc": "2024-06-24T18:33:53Z",
            "publisher": {"favicon_url": "https://example.com/favicon.ico",
                "homepage_url": "https://example.com/",
                "logo_url": "https://example.com/logo.png", "name": "Example Wire"},
            "tickers": ["UBS"], "title": "Example headline",
            "ts_utc": 1_719_254_033});
        let rows = news_rows(
            &json!({"rows": [story, {"title": "no id", "published_utc": "2024-06-24T18:33:53Z"}]}),
            SEEN,
        );
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (
                r.id.as_str(),
                r.symbols.as_slice(),
                r.knowable_utc,
                r.published_utc,
                r.updated_utc
            ),
            (
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                &["UBS".to_string()][..],
                1_719_254_033,
                1_719_254_033,
                None
            )
        );
        assert_eq!(r.headline, "Example headline");
        assert!(
            r.summary
                .as_deref()
                .unwrap()
                .starts_with("An example description")
        );
        assert_eq!(
            (r.author.as_deref(), r.source.as_deref(), r.body.as_deref()),
            (Some("Example Author"), Some("Example Wire"), None)
        );
        assert!(r.url.as_deref().unwrap().ends_with("example-headline-1"));
        assert!(r.image_url.as_deref().unwrap().ends_with("image.jpg"));
        assert!(reference::news::to_batch(&rows).is_ok());
        holds(InstrumentClass::Equity, DataProduct::News, &rows);

        // A fraction of a second is knowable at the next whole one.
        let fraction = json!({"rows": [{"id": "f", "title": "t",
            "published_utc": "2024-06-24T18:33:53.2Z"}]});
        let rows = news_rows(&fraction, SEEN);
        assert_eq!(
            (rows[0].published_utc, rows[0].knowable_utc),
            (1_719_254_034, 1_719_254_034)
        );
    }

    /// `/stocks/v1/dividends`' and `/stocks/v1/splits`' shapes, as the
    /// client kinds them: a dividend knowable at the end of its declaration
    /// (EDT), a split at the end of its execution date (EST) when fetched
    /// later. An undeclared dividend first seen before its ex-date is
    /// knowable when seen. A ticker change maps nothing.
    #[test]
    fn corporate_actions_rows_map_dividends_and_splits() {
        use reference::Caev;
        let dividend = json!({"cash_amount": 0.25, "currency": "USD", "declaration_date": "2025-07-31",
            "distribution_type": "recurring", "ex_dividend_date": "2025-08-11", "frequency": 4,
            "historical_adjustment_factor": 0.99,
            "id": "E0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "pay_date": "2025-08-14", "record_date": "2025-08-11", "split_adjusted_cash_amount": 0.25,
            "ticker": "AAPL", "kind": "dividend", "ts_utc": 1});
        let split = json!({"adjustment_type": "forward_split", "execution_date": "2005-02-28",
            "historical_adjustment_factor": 0.5,
            "id": "E1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "split_from": 1, "split_to": 2, "ticker": "AAPL", "kind": "split"});
        let change = json!({"date": "2022-06-09", "ticker_change": {"ticker": "META"},
            "type": "ticker_change", "kind": "ticker_change"});
        let rows =
            corporate_actions_rows(&json!({"rows": [dividend.clone(), split, change]}), SEEN);
        assert_eq!(rows.len(), 2);
        let div = &rows[0];
        assert_eq!(
            (
                div.id.as_str(),
                div.symbol.as_str(),
                div.knowable_utc,
                div.caev
            ),
            (
                "E0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "AAPL",
                1_754_020_800,
                Some(Caev::Dvca)
            )
        );
        assert_eq!(
            (
                div.announce_date,
                div.ex_date,
                div.record_date,
                div.pay_date,
                div.effective_date
            ),
            (
                on(2025, 7, 31),
                on(2025, 8, 11),
                on(2025, 8, 11),
                on(2025, 8, 14),
                None
            )
        );
        assert_eq!(
            (div.amount, div.currency.as_deref(), div.ratio_from),
            (Some(d("0.25")), Some("USD"), None)
        );
        let split = &rows[1];
        assert_eq!(
            (
                split.caev,
                split.knowable_utc,
                split.effective_date,
                split.ex_date
            ),
            (Some(Caev::Splf), 1_109_653_200, on(2005, 2, 28), None)
        );
        assert_eq!(
            (split.ratio_from, split.ratio_to, split.amount),
            (Some(d("1")), Some(d("2")), None)
        );
        assert!(reference::corporate_actions::to_batch(&rows).is_ok());
        holds(
            InstrumentClass::Equity,
            DataProduct::CorporateActions,
            &rows,
        );

        let mut undeclared = dividend;
        undeclared["declaration_date"] = Value::Null;
        let early = 1_754_000_000;
        let rows = corporate_actions_rows(&json!({"rows": [undeclared]}), early);
        assert_eq!(rows[0].knowable_utc, early);
    }

    /// `/vX/reference/ipos`' fields: each status word in Taji's, `rumor` null
    /// with the word kept; each known when fetched.
    #[test]
    fn ipos_rows_map_each_status() {
        let ipo = |ticker: &str, status: &str| {
            json!({"ticker": ticker, "issuer_name": "Example Issuer", "primary_exchange": "XNAS",
                "listing_date": "2024-06-07", "ipo_status": status, "lowest_offer_price": 10,
                "highest_offer_price": 12, "final_issue_price": 11, "max_shares_offered": 5_000_000,
                "currency_code": "USD", "announced_date": "2024-05-20", "ts_utc": 1})
        };
        let statuses = [
            "pending",
            "direct_listing_process",
            "new",
            "history",
            "postponed",
            "withdrawn",
            "rumor",
        ];
        let body = json!({"rows": statuses.iter().map(|s| ipo("RAPP", s)).collect::<Vec<_>>()});
        let rows = ipos_rows(&body, SEEN);
        let got: Vec<_> = rows.iter().map(|r| r.status.as_deref()).collect();
        assert_eq!(
            got,
            [
                Some("expected"),
                Some("expected"),
                Some("priced"),
                Some("priced"),
                Some("postponed"),
                Some("withdrawn"),
                None
            ]
        );
        let row = &rows[0];
        assert_eq!(
            (
                row.knowable_utc,
                row.listing_date,
                row.offer_price,
                row.shares
            ),
            (SEEN, on(2024, 6, 7), Some(d("11")), Some(d("5000000")))
        );
        assert!(reference::ipos::to_batch(&rows).is_ok());
    }

    /// `/benzinga/v1/earnings`' shape, with the two estimates and the surprises
    /// its schema names: a 07:00 report is before the open, a surprise percent
    /// a fraction, and the 1 stated on an estimate of zero none.
    #[test]
    fn earnings_rows_map_a_benzinga_report() {
        let report = json!({"actual_eps": -0.25, "actual_revenue": 20_000_000, "benzinga_id": "000000000000000000000001",
            "company_name": "Example Co", "currency": "USD", "date": "2029-09-24",
            "date_status": "confirmed", "eps_method": "GAAP", "estimated_eps": -0.3,
            "estimated_revenue": 19_000_000, "fiscal_period": "H1", "fiscal_year": 2024,
            "importance": 1, "last_updated": "2025-01-07T10:19:50Z", "previous_eps": -0.5,
            "previous_revenue": 18_000_000, "revenue_method": "GAAP", "ticker": "GFAI",
            "eps_surprise": 0.05, "eps_surprise_percent": 0.1667,
            "revenue_surprise": 1_000_000, "revenue_surprise_percent": 0.0526,
            "time": "07:00:00"});
        let mut even = report.clone();
        even["estimated_eps"] = json!(0);
        even["eps_surprise_percent"] = json!(-1);
        even["estimated_revenue"] = json!(0);
        even["revenue_surprise_percent"] = json!(1);
        let rows = earnings_rows(&json!({"rows": [report, even]}), SEEN);
        let [row, even] = &rows[..] else {
            panic!("{rows:?}")
        };
        assert_eq!(
            [
                row.eps_surprise,
                row.eps_surprise_pct,
                row.revenue_surprise,
                row.revenue_surprise_pct
            ],
            [
                Some(d("0.05")),
                Some(d("16.67")),
                Some(d("1000000")),
                Some(d("5.26"))
            ]
        );
        assert_eq!(
            [
                even.eps_surprise,
                even.eps_surprise_pct,
                even.revenue_surprise,
                even.revenue_surprise_pct
            ],
            [Some(d("0.05")), None, Some(d("1000000")), None]
        );
        assert_eq!(
            (row.symbol.as_str(), row.timing.as_deref(), row.eps_actual),
            ("GFAI", Some("bmo"), Some(d("-0.25")))
        );
        holds(InstrumentClass::Equity, DataProduct::Earnings, &rows);
    }

    /// An equity's `gainers` or `losers` scan names its hotlist on every row, as
    /// the default scan does; `all` and a pair name none.
    #[test]
    fn a_scan_names_its_hotlist() {
        let pages = [Bytes::from(
            json!({"tickers": [{"ticker": "PDS", "todaysChange": 1.5, "updated": 1_605_195_848_258_266_000_i64}]})
                .to_string(),
        )];
        let listed = |class, scan: Option<&str>| {
            let ask = Unit {
                product: DataProduct::Screener,
                class,
                asked: None,
                from: None,
                to: None,
                limit: None,
                words: scan
                    .map(|s| ("scan".to_string(), s.to_string()))
                    .into_iter()
                    .collect(),
                refresh: false,
            };
            let body = parse(crate::SCREENER_FORMAT, &pages, &ask, SEEN).unwrap();
            let rows = screener_rows(&body, SEEN);
            rows[0].list.clone()
        };
        let equity = InstrumentClass::Equity;
        assert_eq!(
            listed(equity, Some("gainers")).as_deref(),
            Some("percent_change_gainers")
        );
        assert_eq!(
            listed(equity, Some("losers")).as_deref(),
            Some("percent_change_losers")
        );
        assert_eq!(
            listed(equity, None).as_deref(),
            Some("percent_change_gainers")
        );
        assert_eq!(listed(equity, Some("all")), None);
        assert_eq!(listed(InstrumentClass::Crypto, Some("gainers")), None);
    }

    /// The stocks gainers', indices' and futures snapshots' shapes, and a
    /// pair in the stocks schema: each ranked in its answer's order, knowable
    /// when fetched; an index's refused tickers dropped; a contract's
    /// fractional change a percent.
    #[test]
    fn screener_rows_map_each_snapshot() {
        let movers = json!({"rows": [
            {"list": "percent_change_gainers", // as `parse` stamps it
                "day": {"c": 15.0, "dv": "1000.0", "h": 15.5, "l": 14.5, "o": 14.75, "v": 1000, "vw": 15.0},
                "lastQuote": {"P": 15.5, "S": 10, "p": 14.5, "s": 20, "t": 1_605_195_929_997_325_600_i64},
                "lastTrade": {"c": [63], "ds": "10.0", "i": "1001", "p": 15.0, "s": 10,
                    "t": 1_605_195_848_258_266_000_i64, "x": 4},
                "min": {"av": 1000, "c": 15.0, "dav": "1000.0", "dv": "100.0", "h": 15.5,
                    "l": 14.5, "n": 5, "o": 14.75, "t": 1_684_428_600_000_i64, "v": 100, "vw": 15.0},
                "prevDay": {"c": 10.0, "h": 11.0, "l": 9.5, "o": 10.5, "v": 1000, "vw": 10.0},
                "ticker": "PDS", "todaysChange": 5.0, "todaysChangePerc": 50.0,
                "updated": 1_605_195_848_258_266_000_i64, "ts_utc": 1_605_195_848},
            {"day": {"v": 1}, "todaysChange": 0.1},
            {"day": {"v": 12}, "lastTrade": {"p": 60_000.5}, "ticker": "X:BTCUSD", "todaysChange": -1.5,
                "todaysChangePerc": -0.0025},
        ]});
        let rows = screener_rows(&movers, SEEN);
        for class in [InstrumentClass::Equity, InstrumentClass::Crypto] {
            let held = of_class(class, &rows, |r| &r.symbol);
            holds(class, DataProduct::Screener, &held);
        }
        let pds = &rows[0];
        assert_eq!(
            (
                pds.rank,
                pds.symbol.as_str(),
                pds.knowable_utc,
                pds.name.as_deref()
            ),
            (1, "PDS", SEEN, None)
        );
        assert_eq!(
            (pds.last, pds.change, pds.change_pct, pds.volume),
            (Some(d("15")), Some(d("5")), Some(d("50")), Some(d("1000")))
        );
        assert_eq!(
            (rows[1].rank, rows[1].symbol.as_str(), rows[1].change_pct),
            (2, "BTC/USD", Some(d("-0.0025")))
        );

        let indices = json!({"rows": [
            {"last_updated": 1_679_597_116_344_223_500_i64, "market_status": "closed",
                "name": "Dow Jones Industrial Average", "session": {"change": -50,
                "change_percent": -1.25, "close": 4000.5, "high": 4010.5, "low": 3990.5,
                "open": 4005.5, "previous_close": 4050.5}, "ticker": "I:DJI",
                "timeframe": "REAL-TIME", "type": "indices", "value": 4000.5},
            {"error": "NOT_FOUND", "message": "Ticker not found.", "ticker": "APx"},
            {"error": "NOT_ENTITLED", "message": "Not entitled to this ticker.", "ticker": "APy"},
        ]});
        let rows = screener_rows(&indices, SEEN);
        holds(InstrumentClass::Index, DataProduct::Screener, &rows);
        assert_eq!(rows.len(), 1);
        let dji = &rows[0];
        assert_eq!(
            (dji.rank, dji.symbol.as_str(), dji.name.as_deref()),
            (1, "$DJI", Some("Dow Jones Industrial Average"))
        );
        assert_eq!(
            (dji.last, dji.change, dji.change_pct, dji.volume),
            (Some(d("4000.5")), Some(d("-50")), Some(d("-1.25")), None)
        );

        let futures = json!({"rows": [{"details": {"settlement_date": 1_753_851_600_000_000_000_i64},
            "last_minute": {"close": 240, "volume": 5},
            "last_quote": {"ask": 240.5, "bid": 239.5,
                "last_updated": 1_746_046_798_024_234_200_i64},
            "last_trade": {"last_updated": 1_746_045_242_858_242_600_i64, "price": 240, "size": 5},
            "product_code": "CB", "session": {"change": 20.5, "change_percent": 0.1,
                "close": 240, "high": 241, "low": 240,
                "open": 240, "previous_settlement": 219.5,
                "settlement_price": 240.5, "volume": 50}, "ticker": "CBN5"}]});
        let rows = screener_rows(&futures, SEEN);
        holds(InstrumentClass::Future, DataProduct::Screener, &rows);
        let cb = &rows[0];
        assert_eq!((cb.rank, cb.symbol.as_str()), (1, "CBN25"));
        let mut dated = futures["rows"][0].clone();
        dated["details"]["settlement_date"] = json!("2025-07-30");
        let rows_dated = screener_rows(&json!({"rows": [dated]}), SEEN);
        assert_eq!(rows_dated[0].symbol, "CBN25");
        assert_eq!(
            (cb.last, cb.change, cb.change_pct, cb.volume),
            (Some(d("240")), Some(d("20.5")), None, Some(d("50")))
        );
        assert!(reference::screener::to_batch(&rows).is_ok());
    }

    /// `/options/v1/open-interest/underlying`'s shape, its figures made up: each
    /// side's open interest at its session's UTC midnight, knowable after that
    /// day's close in New York. The vendor states no ratio, so none is a row.
    #[test]
    fn statistics_rows_map_an_underlyings_open_interest() {
        use reference::Stat;
        let ns = 1_000_000_000;
        let (session, known) = (1_769_126_400, 1_769_126_400 + 29 * 3_600);
        let body = json!({"symbol": "SPY", "rows": [{"date": "2026-01-23", "open_interest": 20_987_654,
            "open_interest_calls": 8_765_432, "open_interest_puts": 12_222_222,
            "underlying_ticker": "SPY", "ts_utc": session}]});
        let rows = statistics_rows(&body, SEEN);
        holds(InstrumentClass::Equity, DataProduct::Statistics, &rows);
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.symbol.as_str(),
                    r.stat,
                    r.price,
                    r.quantity,
                    r.ts_event,
                    r.ts_init,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    "SPY",
                    Some(Stat::CallOi),
                    Some(d("8765432")),
                    None,
                    session * ns,
                    known * ns
                ),
                (
                    "SPY",
                    Some(Stat::PutOi),
                    Some(d("12222222")),
                    None,
                    session * ns,
                    known * ns
                ),
            ]
        );
    }

    /// The option contract snapshot's shape (its open interest, with or
    /// without a quote), the futures snapshot's (its previous session's
    /// settlement; `settlement_price` may still be running), each at the fetch;
    /// and `/futures/v1/aggs`' `1session` shape (each settlement at the end
    /// of its session's date in New York, EST).
    #[test]
    fn statistics_rows_map_snapshots_and_settlements() {
        use reference::Stat;
        let seen_ns = SEEN * 1_000_000_000;
        let option = json!({"symbol": "AAPL230616C00150000", "rows": [{"break_even_price": 152.5,
            "day": {"close": 2.5, "volume": 37}, "details": {"contract_type": "call",
                "expiration_date": "2023-06-16", "shares_per_contract": 100, "strike_price": 150,
                "ticker": "O:AAPL230616C00150000"},
            "implied_volatility": 0.25,
            "last_quote": {"ask": 2.5, "bid": 2.4, "last_updated": 1_636_573_458_756_383_500_i64},
            "open_interest": 1000, "symbol": "AAPL230616C00150000", "ts_utc": 1_636_573_458}]});
        let mut unquoted = option["rows"][0].clone();
        unquoted["last_quote"] = Value::Null;
        let rows = statistics_rows(
            &json!({"symbol": "AAPL230616C00150000", "rows": [option["rows"][0], unquoted]}),
            SEEN,
        );
        assert_eq!(rows.len(), 2);
        holds(InstrumentClass::Option, DataProduct::Statistics, &rows);
        assert_eq!(
            (rows[1].ts_event, rows[1].quantity),
            (seen_ns, Some(d("1000")))
        );
        let oi = &rows[0];
        assert_eq!(
            (
                oi.symbol.as_str(),
                oi.ts_event,
                oi.ts_init,
                oi.stat,
                oi.quantity,
                oi.price
            ),
            (
                "AAPL230616C00150000",
                seen_ns,
                seen_ns,
                Some(Stat::OpenInterest),
                Some(d("1000")),
                None
            )
        );

        let future = json!({"symbol": "CBN25", "rows": [{"details": {"settlement_date": 1_753_851_600_000_000_000_i64},
            "last_quote": {"ask": 240.5, "bid": 239.5,
                "last_updated": 1_746_046_798_024_234_200_i64},
            "product_code": "CB", "session": {"previous_settlement": 219.5,
                "settlement_price": 240.5, "volume": 50}, "ticker": "CBN5"}]});
        let rows = statistics_rows(&future, SEEN);
        holds(InstrumentClass::Future, DataProduct::Statistics, &rows);
        assert_eq!(
            (
                rows[0].symbol.as_str(),
                rows[0].ts_event,
                rows[0].ts_init,
                rows[0].stat,
                rows[0].price
            ),
            (
                "CBN25",
                seen_ns,
                seen_ns,
                Some(Stat::Settlement),
                Some(d("219.5"))
            )
        );

        let sessions = json!({"symbol": "GCJ25", "rows": [
            {"close": 2000.5, "dollar_volume": 100_000_000, "high": 2010.5, "low": 1990.5, "open": 2000,
                "session_end_date": "2025-02-04", "settlement_price": 2000.5, "ticker": "GCJ5",
                "transactions": 1000, "volume": 1000, "window_start": 1_738_540_800_000_000_000_i64},
            {"close": 2005.5, "dollar_volume": 120_000_000.5, "high": 2020, "low": 1995.5, "open": 2001,
                "session_end_date": "2025-02-05", "settlement_price": 2005.5, "ticker": "GCJ5",
                "transactions": 2000, "volume": 2000, "window_start": 1_738_627_200_000_000_000_i64},
        ]});
        let rows = statistics_rows(&sessions, SEEN);
        let settled: Vec<_> = rows
            .iter()
            .map(|r| (r.symbol.as_str(), r.ts_event, r.ts_init, r.stat, r.price))
            .collect();
        assert_eq!(
            settled,
            [
                (
                    "GCJ25",
                    1_738_731_600_000_000_000,
                    1_738_731_600_000_000_000,
                    Some(Stat::Settlement),
                    Some(d("2000.5"))
                ),
                (
                    "GCJ25",
                    1_738_818_000_000_000_000,
                    1_738_818_000_000_000_000,
                    Some(Stat::Settlement),
                    Some(d("2005.5"))
                ),
            ]
        );
        assert!(reference::statistics::to_batch(&rows).is_ok());
    }

    /// A NOI element shaped as massive.com/docs/websocket/stocks/imbalances,
    /// alone and in a body.
    #[test]
    fn imbalance_rows_map_a_noi() {
        let noi = json!({"ev": "NOI", "T": "NTEST.Q", "t": 1_601_318_039_223_013_600_i64, "at": 930,
            "a": "M", "i": 44, "x": 10, "o": 500, "p": 400, "b": 25});
        let rows = imbalance_rows(&noi, SEEN);
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (r.symbol.as_str(), r.ts_event, r.ts_init),
            ("NTEST.Q", 1_601_318_039_223_013_600, SEEN * 1_000_000_000)
        );
        assert_eq!(
            (
                r.indicative_price,
                r.paired_qty,
                r.imbalance_qty,
                r.ref_price,
                r.auction_price
            ),
            (Some(d("25")), Some(d("400")), Some(d("500")), None, None)
        );
        assert_eq!(
            (r.side.as_deref(), r.auction.as_deref()),
            (None, Some("open"))
        );
        assert_eq!(imbalance_rows(&json!({"rows": [noi]}), SEEN), rows);
        assert!(reference::imbalance::to_batch(&rows).is_ok());
        holds(InstrumentClass::Equity, DataProduct::Imbalance, &rows);
    }

    /// `/futures/v1/market-status`' shape as the asked contract's status,
    /// and LULD elements (massive.com/docs/websocket/stocks/luld) in both the
    /// table's ms and 19-digit ns:
    /// a halt, a band update, and a ns-stamped band update.
    #[test]
    fn status_rows_map_market_status_and_luld() {
        let seen_ns = SEEN * 1_000_000_000;
        let body = json!({"symbol": "ERLZ25", "rows": [{"market_event": "open",
            "name": "ERCOT North 345 kV Hub Day-Ahead 5 MW Off-Peak Futures", "product_code": "ERL",
            "session_end_date": "2025-12-05", "timestamp": "2025-12-04T23:00:00+00:00",
            "trading_venue": "XNYM", "ts_utc": 1_764_889_200}]});
        let rows = status_rows(&body, SEEN);
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (
                r.symbol.as_str(),
                r.ts_event,
                r.ts_init,
                r.action.as_deref(),
                r.is_trading
            ),
            (
                "ERLZ25",
                1_764_889_200_000_000_000,
                seen_ns,
                Some("open"),
                Some(true)
            )
        );
        assert_eq!(
            (r.reason.as_deref(), r.is_quoting, r.is_short_restricted),
            (None, None, None)
        );

        let luld = |i: Value, t: i64| json!({"ev": "LULD", "T": "MSFT", "h": 500.0, "l": 450.0, "i": i, "z": 3, "t": t, "q": 1001});
        let halt = status_rows(&luld(json!([17]), 1_764_086_430_905), SEEN);
        assert_eq!(
            (
                halt[0].symbol.as_str(),
                halt[0].ts_event,
                halt[0].ts_init,
                halt[0].action.as_deref(),
                halt[0].is_trading
            ),
            (
                "MSFT",
                1_764_086_430_905_000_000,
                seen_ns,
                Some("halt"),
                Some(false)
            )
        );
        let band = status_rows(&luld(json!([16]), 1_764_086_430_905), SEEN);
        assert_eq!(
            (band[0].action.as_deref(), band[0].is_trading),
            (None, None)
        );
        let ns_band = status_rows(&luld(json!([16]), 1_764_086_430_905_642_800), SEEN);
        assert_eq!(ns_band.len(), 1);
        assert_eq!(
            (
                ns_band[0].symbol.as_str(),
                ns_band[0].ts_event,
                ns_band[0].ts_init,
                ns_band[0].action.as_deref(),
                ns_band[0].is_trading
            ),
            ("MSFT", 1_764_086_430_905_642_800, seen_ns, None, None)
        );
        assert!(reference::status::to_batch(&halt).is_ok());
        holds(InstrumentClass::Future, DataProduct::Status, &rows);
        let luld = [halt, band, ns_band].concat();
        holds(InstrumentClass::Equity, DataProduct::Status, &luld);
    }

    /// The LULD and NOI samples above as stream frames: each its product's
    /// schema, initiated at the receive second rounded up.
    #[test]
    fn luld_and_noi_elements_are_frames() {
        use arrow::array::AsArray;
        let now = SEEN * 1_000_000_000 + 1;
        let luld = json!({"ev": "LULD", "T": "MSFT", "h": 500.0, "l": 450.0, "i": [17], "z": 3,
            "t": 1_764_086_430_905_i64, "q": 1001});
        let noi = json!({"ev": "NOI", "T": "NTEST.Q", "t": 1_601_318_039_223_013_600_i64, "at": 930,
            "a": "M", "i": 44, "x": 10, "o": 500, "p": 400, "b": 25});
        for (channel, element, schema) in [
            (Channel::Luld, luld, reference::status::schema()),
            (Channel::Noi, noi, reference::imbalance::schema()),
        ] {
            let Some(TickEvent::Batch(batch)) = element_event(channel, &element, now) else {
                panic!("a frame of {element}");
            };
            assert_eq!(batch.schema(), schema);
            let init = batch.column_by_name("ts_init").unwrap();
            assert_eq!(
                init.as_primitive::<arrow::datatypes::Int64Type>().value(0),
                (SEEN + 1) * 1_000_000_000
            );
        }
        assert_eq!(
            element_event(Channel::Luld, &json!({"ev": "LULD"}), now),
            None
        );
    }

    /// A tick inside the second Taji fetched it is received no earlier than
    /// it happened: `first_seen` is floored to the second.
    #[test]
    fn a_tick_is_never_received_before_it_happens() {
        let inside = SEEN * 1_000_000_000 + 500_000_000;
        let noi = json!({"ev": "NOI", "T": "NTEST.Q", "t": inside, "a": "M", "o": 500, "p": 400, "b": 25});
        let r = &imbalance_rows(&noi, SEEN)[0];
        assert_eq!((r.ts_event, r.ts_init), (inside, inside));
        let luld = json!({"ev": "LULD", "T": "MSFT", "i": [17], "t": SEEN * 1_000 + 500});
        let r = &status_rows(&luld, SEEN)[0];
        assert_eq!((r.ts_event, r.ts_init), (inside, inside));
        let market = json!({"symbol": "ERLZ25", "rows": [{"market_event": "pause",
            "timestamp": "2026-09-21T14:13:20.5+00:00"}]});
        let r = &status_rows(&market, SEEN)[0];
        assert_eq!((r.ts_event, r.ts_init), (inside, inside));
    }

    /// A session's contract is the asked symbol, never guessed off a trading
    /// day: SR3 lists 40 quarters, so `SR3Z1` trades in 2026 as `SR3Z31`.
    #[test]
    fn a_settlements_contract_is_the_asked_symbol() {
        let row =
            json!({"session_end_date": "2026-05-01", "settlement_price": 96.1, "ticker": "SR3Z1"});
        let asked = statistics_rows(&json!({"symbol": "SR3Z31", "rows": [row]}), SEEN);
        assert_eq!(asked[0].symbol, "SR3Z31");
        assert_eq!(statistics_rows(&json!({"rows": [row]}), SEEN), vec![]);
    }

    /// A session still open at the fetch has no settlement yet: a `1session`
    /// row dated the fetch's New York day is dropped, the day before kept.
    #[test]
    fn todays_session_is_not_settled() {
        let day =
            |date| json!({"session_end_date": date, "settlement_price": 96.1, "ticker": "SR3Z6"});
        let rows = statistics_rows(
            &json!({"symbol": "SR3Z26", "rows": [day("2026-09-20"), day("2026-09-21")]}),
            SEEN, // 2026-09-21 10:13 New York
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].ts_event,
            knowable(None, NaiveDate::from_ymd_opt(2026, 9, 20), 0) * 1_000_000_000
        );
    }

    #[tokio::test]
    async fn tick_relay_logs_lag_and_continues() {
        let (in_tx, in_rx) = broadcast::channel(1);
        let (out_tx, mut out_rx) = taji_plugin::vendor::tick_channel(4);
        let _ = in_tx
            .send(json!({"ev": "T", "sym": "AAPL", "p": 1.0, "s": 1, "t": 1_700_000_000_000_i64}));
        let _ = in_tx
            .send(json!({"ev": "T", "sym": "AAPL", "p": 2.0, "s": 1, "t": 1_700_000_001_000_i64}));
        drop(in_tx);
        let (end, lagged) = relay_ticks(
            in_rx,
            &out_tx,
            "AAPL",
            InstrumentClass::Equity,
            Channel::Trade,
            false,
        )
        .await;
        assert_eq!(lagged, 1);
        assert!(
            matches!(out_rx.try_recv(), Ok(TickEvent::Trade(_))),
            "relay must keep forwarding prints after lag"
        );
        assert!(
            matches!(end, Some(TickEvent::Lapsed(ref why)) if why.contains("closed")),
            "relay must not lapse on lag, got {end:?}"
        );
    }

    const SEC: i64 = 1_000_000_000;
    const CALL: &str = "O:SPY261218C00600000";
    const PUT: &str = "O:SPY261218P00600000";

    type Listed<'a> = Vec<(&'a str, Vec<Value>, bool)>;

    fn flow(contracts: Value, trades: Listed<'_>, quotes: Option<Listed<'_>>) -> FlowPages {
        let named = |(t, rows, clamped): (&str, Vec<Value>, bool)| (t.to_string(), rows, clamped);
        FlowPages {
            contracts: contracts.as_array().cloned().unwrap_or_default(),
            trades: trades.into_iter().map(named).collect(),
            quotes: quotes.map(|quotes| {
                quotes
                    .into_iter()
                    .map(named)
                    .map(|(t, rows, clamped)| (t, (rows, clamped)))
                    .collect()
            }),
        }
    }

    fn flow_print(ns: i64) -> Value {
        json!({"price": 1.5, "size": 2, "conditions": [209, 12], "sip_timestamp": ns})
    }

    fn flow_quote(ns: i64, bid: i64, ask: i64) -> Value {
        json!({"bid_price": bid, "ask_price": ask, "bid_size": 1, "ask_size": 1, "sip_timestamp": ns})
    }

    /// A print takes the last quote at or before its stamp, an equal one
    /// included; before any quote it has none.
    #[test]
    fn a_flow_print_stands_at_the_last_quote_at_or_before_it() {
        use rust_decimal::Decimal;
        let d = |n: i64| Some(Decimal::from(n));
        let pages = flow(
            json!([{"ticker": CALL}]),
            vec![(
                CALL,
                vec![flow_print(5), flow_print(10), flow_print(15)],
                false,
            )],
            Some(vec![(
                CALL,
                vec![flow_quote(10, 1, 2), flow_quote(12, 3, 4)],
                false,
            )]),
        );
        let (prints, clamped) = flow_prints("SPY", pages);
        let book: Vec<_> = prints
            .iter()
            .map(|p| p.as_ref().map(|p| (p.bid, p.ask)))
            .collect();
        assert_eq!(
            book,
            [Some((None, None)), Some((d(1), d(2))), Some((d(3), d(4)))]
        );
        assert!(!clamped);
    }

    /// A plan without option quotes states no bid or ask on any print.
    #[test]
    fn a_quoteless_flow_states_no_bid_or_ask() {
        let pages = flow(
            json!([{"ticker": CALL}]),
            vec![(CALL, vec![flow_print(10)], false)],
            None,
        );
        let (prints, _) = flow_prints("SPY", pages);
        let p = prints[0].as_ref().expect("a print");
        assert_eq!((p.bid, p.ask), (None, None));
    }

    /// The multiplier is the contract's `shares_per_contract`, else none; `O:` is
    /// stripped; conditions are the ids as strings.
    #[test]
    fn a_flow_print_carries_its_contracts_multiplier_name_and_conditions() {
        use rust_decimal::Decimal;
        let pages = flow(
            json!([{"ticker": CALL, "shares_per_contract": 100}, {"ticker": PUT}]),
            vec![
                (CALL, vec![flow_print(10)], false),
                (PUT, vec![flow_print(20)], false),
            ],
            Some(vec![(CALL, vec![flow_quote(5, 1, 2)], false)]),
        );
        let (prints, _) = flow_prints("SPY", pages);
        let [call, put] = &prints[..] else {
            panic!("two prints")
        };
        let (call, put) = (call.as_ref().expect("call"), put.as_ref().expect("put"));
        assert_eq!(
            (call.symbol.as_str(), call.contract.as_str()),
            ("SPY", "SPY261218C00600000")
        );
        assert_eq!(call.multiplier, Some(Decimal::from(100)));
        assert_eq!(put.multiplier, None);
        assert_eq!(
            call.conditions,
            Some(vec!["209".to_string(), "12".to_string()])
        );
        assert_eq!((call.ts_event, call.ts_init), (10, 10));
        let held: Vec<_> = prints.into_iter().flatten().collect();
        holds(InstrumentClass::Option, DataProduct::OptionFlow, &held);
    }

    /// Two contracts clamped at different seconds: the answer stops before the
    /// earlier last second, whichever contract each print is of, in time order.
    #[test]
    fn a_clamped_flow_is_cut_at_the_earliest_last_second() {
        let pages = flow(
            json!([{"ticker": CALL}, {"ticker": PUT}]),
            vec![
                (CALL, vec![flow_print(SEC), flow_print(5 * SEC)], true),
                (
                    PUT,
                    vec![
                        flow_print(2 * SEC),
                        flow_print(3 * SEC + 7),
                        flow_print(9 * SEC),
                    ],
                    true,
                ),
            ],
            Some(vec![]),
        );
        let (prints, clamped) = flow_prints("SPY", pages);
        let seconds: Vec<_> = prints.iter().flatten().map(|p| p.ts_init / SEC).collect();
        assert_eq!(seconds, [1, 2, 3]);
        assert!(clamped);
    }
}
