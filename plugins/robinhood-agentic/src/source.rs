//! Robinhood Agentic's reads: daily bars through the hub's cache-first
//! history, the earnings calendar (`get/earnings`), and
//! the `get/<product>` asks below, each one or a few MCP tool calls decoded
//! into `rows` by `taji_robinhood_reads::market`. Every row shape is the tool's
//! `outputSchema`, but what the Legend window's bodies state (`window::snapshot`):
//! an equity's news, an earnings quarter's call and a pair's forex fundamentals; and
//! (`window::bodies`) an equity's instrument row, borrow fee and short-sale restriction,
//! and the chart's front future's exchange, roll and sessions.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::mcp::calls::{
    AnalystRatings, Bounds, EarningsCalendar, EquityFundamentals, One, Search as SearchCall,
};
use crate::mcp::poll::{RhPoller, Windows};
use crate::mcp::{self, DataCall, McpError, McpSession};
use crate::window::bodies::Front;
use crate::window::charts::CHARTS;
use crate::window::stream::WindowStream;
use crate::window::{Shared, snapshot, tap};
use bytes::Bytes;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::EquitySession;
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::brokerage::data_request::{
    Access, CostClass, Depth, Interval, ProviderCap,
};
use taji_plugin::vendor::brokerage::read::meta;
use taji_plugin::vendor::brokerage::reference::{self, FundamentalKind};
use taji_plugin::vendor::brokerage::traits::{LiveStream, Raw};
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, HistoricalData, InstrumentClass, Subject,
};
use taji_robinhood_reads::chain::{chain_answer, chains_raw};
use taji_robinhood_reads::{
    DETAILS_FROM, earnings, earnings_json, earnings_reach, market, point_row, reference_rows, spell,
};
use tokio::sync::broadcast;

use taji_plugin::Cx;
use taji_plugin::vendor::types::{Adjustment, OHLCV, px};
use taji_plugin::vendor::{
    self as plugin, Day, Env, Pair, Plan, Pulled, Seated, Source, Span, TickAsk, TickEvent, TickTx,
    Unit, VendorError, Words, read, ticks,
};

mod bars;
mod chain;
pub(crate) mod live;
mod live_chain;

/// Every product `read` answers, each off the tool's `inputSchema` and decoded
/// against its frame.
/// Index and option bars are the hub's history on a `$` or OCC symbol
/// (`RhAgenticBars`). Live equity and option 1m bars, equity, crypto, option
/// and index quotes, and the equity book are polled
/// (`crate::mcp::poll`), an equity's quotes off the Legend window's rows while it serves them; an index's live 1m bar
/// is folded off its polled quotes; a live option chain is one expiry's contracts in the option quote poll
/// (`live_chain`). A point quote is the hub's quote (`Hub::quote_on`, [`quote`]); a point book here is the
/// `get/depth` ask.
pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
    (
        InstrumentClass::Equity,
        DataProduct::Earnings,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        Span::History,
    ),
    // `get_sec_filing_index` is read for its first page alone, its `next` cursor never followed.
    (InstrumentClass::Equity, DataProduct::Filings, Span::History),
    // `get_sec_filing` for an accession a filings read listed: its table of contents, and a `section`'s text.
    (
        InstrumentClass::Equity,
        DataProduct::FilingSections,
        Span::History,
    ),
    // `get_politician_trades` pages 25 rows with no cursor: only the first page is read.
    (
        InstrumentClass::Equity,
        DataProduct::PoliticalTrades,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::Live),
    // The Legend window's, with its option on: a future's instrument is the front contract its chart shows; prints are
    // the rows of Taji's watchlists, an option's its chain widget's; news is its asset insights widget's feed.
    (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
    (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
    (InstrumentClass::Equity, DataProduct::News, Span::History),
    (InstrumentClass::Index, DataProduct::Trades, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
    (InstrumentClass::Option, DataProduct::Trades, Span::Live),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Future, DataProduct::Trades, Span::Live),
    (InstrumentClass::Future, DataProduct::Depth, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Depth, Span::Live),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::History),
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        Span::History,
    ),
    (InstrumentClass::Index, DataProduct::Search, Span::History),
    (InstrumentClass::Crypto, DataProduct::Search, Span::History),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::Live),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::Live),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Equity, DataProduct::Depth, Span::Now),
    (InstrumentClass::Equity, DataProduct::Depth, Span::Live),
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
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
    (InstrumentClass::Crypto, DataProduct::Details, Span::History),
    // The Legend window's symbol-load bodies (`window::bodies`), for a symbol the page loaded: an equity's short-sale
    // restriction and borrow fee, the chart's front future's sessions.
    (InstrumentClass::Equity, DataProduct::Status, Span::History),
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        Span::History,
    ),
    (InstrumentClass::Future, DataProduct::Details, Span::History),
    (
        InstrumentClass::Crypto,
        DataProduct::Statistics,
        Span::History,
    ),
    // The chain widget's underlying, an equity alone: Legend's chain search takes no index.
    (InstrumentClass::Equity, DataProduct::Statistics, Span::Live),
    // The `Summary` rows of chart 1's main future and of the chain's contracts.
    (InstrumentClass::Future, DataProduct::Statistics, Span::Live),
    (InstrumentClass::Option, DataProduct::Statistics, Span::Live),
];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`taji_plugin::vendor::assert_fills`]). Each field
/// is one a tool's `outputSchema` states (`mcp::market`'s module doc) or a Legend window body does
/// (`window::snapshot`, `window::bodies`). Its bars fill
/// none (no vwap or count), the window's candles do; a scan fills the figures `screener` names that its columns, which are the
/// user's own, include under the default display names.
const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    (
        InstrumentClass::Crypto,
        DataProduct::Bars,
        &["vwap", "trade_count"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Bars,
        &["vwap", "trade_count"],
    ),
    // `volume` is the Legend window's, while it serves the symbol.
    (
        InstrumentClass::Equity,
        DataProduct::Quotes,
        &["bid", "ask", "last", "volume", "prev_close"],
    ),
    // A side of zero is no side; `open_price` is the pair's `statistics`, and `mark_price` is dropped: the mid is
    // the kernel's, off the bid and ask.
    (
        InstrumentClass::Crypto,
        DataProduct::Quotes,
        &["bid", "ask"],
    ),
    // `get_crypto_quotes` states no high, low or volume.
    (InstrumentClass::Crypto, DataProduct::Statistics, &["open"]),
    // A day's implied volatility off the Legend window's daily chart, the borrow fee off its shorting body; live, the
    // chain widget's underlying's figures (`window::stream::live_statistics`).
    (
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &[
            "iv",
            "hv",
            "iv_high_52w",
            "iv_low_52w",
            "hv_high_52w",
            "hv_low_52w",
            "iv_percentile",
            "fee_rate",
            "call_volume",
            "put_volume",
            "put_call_volume",
            "vwap",
            "call_at_bid",
            "call_at_mid",
            "call_at_ask",
            "put_at_bid",
            "put_at_mid",
            "put_at_ask",
            "option_at_bid",
            "option_at_mid",
            "option_at_ask",
            "expiry_iv",
            "open",
            "high",
            "low",
        ],
    ),
    // A contract's live `Summary` (`window::stream::live_statistics`).
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        &["open", "high", "low", "open_interest"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Statistics,
        &["open", "high", "low", "open_interest"],
    ),
    (
        InstrumentClass::Option,
        DataProduct::Quotes,
        &["bid", "ask", "bid_size", "ask_size", "prev_close"],
    ),
    // An index value is a print: it states no book.
    (InstrumentClass::Index, DataProduct::Quotes, &["last"]),
    // `last` is a print the Legend window pushes for a contract in view.
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &[
            "tradable",
            "multiplier",
            "ticks",
            "settlement",
            "bid",
            "ask",
            "last",
            "volume",
            "open_interest",
            "bid_size",
            "ask_size",
            "breakeven",
            "p_be_iv",
            "p_be_short_iv",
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
        DataProduct::Depth,
        &["side", "price", "size"],
    ),
    // `call_utc`, `call_url` and `report_time` are a quarter's in the earnings body Legend loaded for the symbol.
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
            "verified",
            "call_utc",
            "call_url",
            "report_time",
        ],
    ),
    // The asset insights widget's feed.
    (
        InstrumentClass::Equity,
        DataProduct::News,
        &[
            "summary",
            "url",
            "author",
            "source",
            "image_url",
            "category",
            "kind",
            "popularity",
            "reactions",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Filings,
        &["filed", "title"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::FilingSections,
        &["level", "text"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::PoliticalTrades,
        &[
            "party",
            "chamber",
            "kind",
            "asset",
            "amount_min",
            "amount_max",
            "date",
            "filed",
            "source",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        &["name", "last", "change", "change_pct", "volume"],
    ),
    // Only `income` rows state a period's end and fiscal year; `analyst` and `float` are one snapshot each.
    (
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        &["period_end_date", "fiscal_year", "fiscal_quarter", "value"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Search,
        &["provider", "name", "class"],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Search,
        &["provider", "name", "class"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Search,
        &["provider", "name", "class"],
    ),
    // The listing Legend's search loads under its `Futures` class: `exchange` is the MIC of the window's dxLink
    // spelling where the page subscribes it, `expiry_date` a day the listing states.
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
    // `marginable` and `listed_date` are the instruments body Legend loaded with the symbol.
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &[
            "class",
            "tradable",
            "shortable",
            "fractionable",
            "halted",
            "marginable",
            "listed_date",
        ],
    ),
    // `exchange` is the MIC of the window's dxLink spelling of the contract.
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &["class", "kind", "exchange"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Status,
        &["is_short_restricted"],
    ),
    // Legend's sessions body of the front contract, in UTC.
    (
        InstrumentClass::Future,
        DataProduct::Details,
        &["session_hours", "session_time_zone"],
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
            "halted",
        ],
    ),
    // `get_equity_tradability`, `get_equity_fundamentals` and `get_earnings_results`
    // read as one row; the tradability row names no company, so `name` and `country` stay null.
    (
        InstrumentClass::Equity,
        DataProduct::Details,
        &[
            "tradable",
            "shortable",
            "fractionable",
            "sector",
            "industry",
            "description",
            "ceo",
            "headquarters",
            "employees",
            "founded_year",
            "market_cap",
            "pe",
            "pb",
            "shares_outstanding",
            "float",
            "high_52w",
            "low_52w",
            "high_52w_date",
            "low_52w_date",
            "avg_volume_2w",
            "avg_volume_30d",
            "dividend_yield",
            "dividend_per_share",
            "ex_dividend_date",
            "next_earnings",
        ],
    ),
    // All but `tradable` are the pair's forex fundamentals body Legend loaded.
    (
        InstrumentClass::Crypto,
        DataProduct::Details,
        &[
            "tradable",
            "market_cap",
            "high_52w",
            "low_52w",
            "description",
        ],
    ),
];

/// The products it reads without `symbols`.
const MARKET_WIDE: &[DataProduct] = &[DataProduct::Earnings];

/// The `fundamentals` kinds this source serves: `analyst` off the ratings
/// tool, `float` off the equity fundamentals tool, `income` off the financials
/// tool.
const KINDS: &[FundamentalKind] = &[
    FundamentalKind::Analyst,
    FundamentalKind::Float,
    FundamentalKind::Income,
];

/// The words this source honours that not every provider does.
const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Fundamentals, Span::History, "kind"),
    (DataProduct::Statistics, Span::History, "kind"),
    (DataProduct::Screener, Span::History, "scan"),
    (DataProduct::Screener, Span::History, "list"),
    (DataProduct::Chains, Span::Live, "expiry"),
    (DataProduct::Chains, Span::Live, "right"),
    (DataProduct::Chains, Span::Live, "strike_min"),
    (DataProduct::Chains, Span::Live, "strike_max"),
];

/// How stale an ask's `to` may be for the book, which the venue answers now
/// only.
const BOOK_LAG_SECS: i64 = 60;

/// Robinhood agentic's bars row.
static CAP: ProviderCap = ProviderCap {
    // `get_equity_historicals`, `get_index_historicals` on a `$` index and
    // `get_option_historicals` on an OCC contract; the last two unmeasured. A future's and a pair's are the window's
    // deep 1m series.
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Index,
        InstrumentClass::Option,
        InstrumentClass::Future,
        InstrumentClass::Crypto,
    ],
    // `minute` measured on an option contract and an equity; an index takes it
    // per `get_index_historicals`' schema, unmeasured.
    intervals: &Interval::FROM_MINUTE,
    first: &[],
    // The window's chart is written to every hub interval; its live hold rides 1m alone.
    narrowed: &[
        (InstrumentClass::Crypto, &Interval::ALL),
        (InstrumentClass::Future, &Interval::ALL),
    ],
    // Probed 2026-10-26: equity and index
    // day bars from 2000-01-03; equity minute bars real for about 41 days,
    // older ones `interpolated` flat fakes. Index and option minute and
    // option day are unmeasured.
    depth: &[
        (
            InstrumentClass::Equity,
            Interval::OneMinute,
            Depth::Rolling(41),
        ),
        (
            InstrumentClass::Equity,
            Interval::Daily,
            Depth::Since(946_857_600),
        ),
        (
            InstrumentClass::Index,
            Interval::Daily,
            Depth::Since(946_857_600),
        ),
        // 8,000 rows a symbol (`WindowStream`'s store), about 5.5 days of a future's session.
        (
            InstrumentClass::Future,
            Interval::OneMinute,
            Depth::Rolling(5),
        ),
        (
            InstrumentClass::Crypto,
            Interval::OneMinute,
            Depth::Rolling(5),
        ),
    ],
    // The wire bakes `"split"` into every call — the basis is not a
    // per-call knob — and dividends are not adjusted.
    adjustments: &[Adjustment::SplitSpinoff],
    // Its option minute bars carry no volume, so it answers them last.
    volumeless: &[InstrumentClass::Option],
    cost: CostClass::Free,
    // 16 calls a second, the highest measured clean (AAPL `get_equity_quotes`:
    // 240 sent / 240 ok; 24/s `RATE_LIMITED` at the 241st call), as `McpSession`'s
    // `rh-agentic-data` budget.
    rate_per_min: 960,
    // 5m and 30m for the classes its adapter serves at 1m, its bars taken as
    // given where a probe disagreed with the 1m fold, a future's and a pair's
    // the window's chart set to it; equity 1h on extended and 24h.
    // The window's 1h and 4h starts are unmeasured, so they fold.
    native: &[
        (
            InstrumentClass::Future,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
        (
            InstrumentClass::Crypto,
            &EquitySession::ALL,
            &[Interval::FiveMinute, Interval::HalfHour],
        ),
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
    ],
    clip_s: &[],
    basisless: false,
    forms_day: true,
};

/// The Legend window, and the products only it serves.
const WINDOW: plugin::SourceOption = plugin::SourceOption {
    key: "window",
    label: "Robinhood Legend",
    caption: "Faster quotes, futures, depth, a live option chain and news from Robinhood Legend. You sign in once.\nAdds a Taji layout (1 of your 8) and two \"Taji\" watchlists to your account, which stay if you remove Taji.",
    products: &[
        (InstrumentClass::Future, DataProduct::Bars),
        (InstrumentClass::Future, DataProduct::Instrument),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Status),
        (InstrumentClass::Equity, DataProduct::Statistics),
        (InstrumentClass::Crypto, DataProduct::Bars),
        (InstrumentClass::Equity, DataProduct::Trades),
        (InstrumentClass::Equity, DataProduct::News),
        (InstrumentClass::Index, DataProduct::Trades),
        (InstrumentClass::Crypto, DataProduct::Trades),
        (InstrumentClass::Option, DataProduct::Trades),
        (InstrumentClass::Future, DataProduct::Quotes),
        (InstrumentClass::Future, DataProduct::Trades),
        (InstrumentClass::Future, DataProduct::Depth),
        (InstrumentClass::Crypto, DataProduct::Depth),
        (InstrumentClass::Future, DataProduct::Statistics),
        (InstrumentClass::Option, DataProduct::Statistics),
    ],
};

/// Trades holds a class: the rows Taji's two watchlists draw, a third each class's.
const WINDOW_TRADES: usize = 20;

/// A future's quote or trades holds, 25 including the first chart's main: the rows Taji's futures list draws with no scroll.
const FUTURE_ROWS: usize = crate::window::list_rows::CAP;

/// The contracts the chain widget shows with all strikes.
const CHAIN_CONTRACTS: usize = 70;

/// The window's products, `Realtime` while it is ready, else `Refused`, which routing passes over unasked. Each class
/// names all it governs, since a seat replaces a class's grant whole; the class's other products keep its default.
fn plan(window_ready: bool) -> Plan {
    let access = if window_ready {
        Access::Realtime
    } else {
        Access::Refused
    };
    let mut plan = Plan::new();
    for &(class, product) in WINDOW.products {
        let grant = plan
            .entry(class)
            .or_insert_with(|| Some(plugin::ClassGrant::default()));
        grant
            .get_or_insert_default()
            .products
            .insert(product, access);
    }
    plan
}

/// What Robinhood agentic declares.
pub static FACTS: plugin::Facts = plugin::Facts {
    id: "robinhood-agentic",
    seat: plugin::Seat::Venue,
    reads: READS,
    fills: FILLS,
    words: WORDS,
    market_wide: MARKET_WIDE,
    kinds: KINDS,
    named_lists: mcp::popular_lists::NAMED_LISTS,
    details_from: DETAILS_FROM,
    own_details: &[InstrumentClass::Crypto, InstrumentClass::Future],
    // The window's prints outside the regular session are its `TradeETH` rows, overnight too.
    sessions: &[
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Extended,
            &[DataProduct::Bars, DataProduct::Trades],
        ),
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::H24,
            &[DataProduct::Bars, DataProduct::Trades],
        ),
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Pre,
            &[DataProduct::Bars, DataProduct::Trades],
        ),
        (
            InstrumentClass::Equity,
            taji_plugin::vendor::brokerage::EquitySession::Post,
            &[DataProduct::Bars, DataProduct::Trades],
        ),
    ],
    inputs,
    formats: &FORMATS,
    // Its reads go to the one host its orders do.
    permits: 20,
    capacity: &[
        (DataProduct::Bars, crate::mcp::MAX_SYMBOLS_PER_CALL),
        (DataProduct::Quotes, crate::mcp::MAX_QUOTE_HOLDS),
        // ⌊66 rows ÷ 3⌋ on Taji's layout.
        (DataProduct::Trades, WINDOW_TRADES),
        (DataProduct::Depth, crate::mcp::MAX_SYMBOLS_PER_BOOK),
    ],
    // The window's charts: each one main and comparisons (`Chart`'s caps), chart 1's main for books; a future's ticks
    // the rows of Taji's futures list; the poller's own limits for the rest.
    class_capacity: &[
        (InstrumentClass::Future, DataProduct::Bars, 5 * CHARTS),
        (InstrumentClass::Crypto, DataProduct::Bars, 4 * CHARTS),
        (InstrumentClass::Future, DataProduct::Quotes, FUTURE_ROWS),
        (InstrumentClass::Future, DataProduct::Trades, FUTURE_ROWS),
        (InstrumentClass::Future, DataProduct::Depth, 1),
        (InstrumentClass::Crypto, DataProduct::Depth, 1),
        (
            InstrumentClass::Option,
            DataProduct::Trades,
            CHAIN_CONTRACTS,
        ),
        (
            InstrumentClass::Option,
            DataProduct::Statistics,
            CHAIN_CONTRACTS,
        ),
        // The chart's one main at D for an `iv` history, and the chain widget's one underlying live: one row, as a
        // class cap holds no span.
        (InstrumentClass::Equity, DataProduct::Statistics, 1),
        // Chart 1's main.
        (InstrumentClass::Future, DataProduct::Statistics, 1),
        (InstrumentClass::Option, DataProduct::Quotes, 20),
        (InstrumentClass::Index, DataProduct::Quotes, 10),
        (InstrumentClass::Index, DataProduct::Bars, 10),
        (InstrumentClass::Option, DataProduct::Bars, 10),
    ],
    options: &[WINDOW],
    overnight_live: true,
    now_only: &[
        (InstrumentClass::Crypto, DataProduct::Statistics),
        (InstrumentClass::Equity, DataProduct::Status),
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Index, DataProduct::Search),
        (InstrumentClass::Crypto, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::Instrument),
        (InstrumentClass::Crypto, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::Fundamentals),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Future, DataProduct::Depth),
        (InstrumentClass::Crypto, DataProduct::Depth),
        (InstrumentClass::Equity, DataProduct::Depth),
        // The window's feed is its latest stories.
        (InstrumentClass::Equity, DataProduct::News),
        (InstrumentClass::Equity, DataProduct::CorporateActions),
        (InstrumentClass::Index, DataProduct::CorporateActions),
        (InstrumentClass::Future, DataProduct::CorporateActions),
        (InstrumentClass::Option, DataProduct::CorporateActions),
        (InstrumentClass::Crypto, DataProduct::CorporateActions),
        (InstrumentClass::FutureOption, DataProduct::CorporateActions),
        (InstrumentClass::Forex, DataProduct::CorporateActions),
        (InstrumentClass::Equity, DataProduct::Ipos),
        (InstrumentClass::Index, DataProduct::Ipos),
        (InstrumentClass::Future, DataProduct::Ipos),
        (InstrumentClass::Option, DataProduct::Ipos),
        (InstrumentClass::Crypto, DataProduct::Ipos),
        (InstrumentClass::FutureOption, DataProduct::Ipos),
        (InstrumentClass::Forex, DataProduct::Ipos),
    ],
    // Its book, off a poll.
    polled: &[DataProduct::Depth],
    parse,
    rows: typed_rows,
    bars: Some((crate::mcp::history::BARS_FORMAT, bars)),
    bars_cap: Some(&CAP),
    stamps_book: true,
    // A twice-a-second poll.
    live_lag_s: Some(1),
    offer: Some(&crate::offer::OFFER),
    // `get_equity_price_book` is "a real-time Level 2 order book showing bid/ask price levels and
    // resting size on each side, for up to 4 stocks": no level count, no venue
    // (robinhood.com/us/en/support/articles/trading-with-your-agent/, fetched 2026-12-01).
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
                levels: None,
                venues: None,
            },
        ),
        (
            InstrumentClass::Crypto,
            plugin::BookScope {
                levels: None,
                venues: None,
            },
        ),
    ],
    refuses,
    ..plugin::Facts::NONE
};

/// What [`typed_rows`] reads of a `product` body: a `statistics` or `status` body's own rows, named as Taji names
/// the symbol (the venue answers a pair `BTCUSD`), else the tool frames it carries.
fn inputs(product: DataProduct, body: &Value) -> Vec<Value> {
    match product {
        DataProduct::Statistics | DataProduct::Status => vec![body.clone()],
        _ => reference_rows::frames(product, body),
    }
}

/// A `statistics` body's rows ([`read`]'s), each `{symbol, stat, price, ts_utc}`.
fn statistics_rows(raw: &Value, seen: i64) -> Vec<reference::statistics::Row> {
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(|row| {
            Some(reference::statistics::Row {
                symbol: row["symbol"].as_str()?.to_string(),
                ts_event: row["ts_utc"].as_i64()?.saturating_mul(1_000_000_000),
                ts_init: seen.saturating_mul(1_000_000_000),
                stat: Some(reference::Stat::of_word(row["stat"].as_str()?)?),
                price: px::from_json(&row["price"]),
                ..Default::default()
            })
        })
        .collect()
}

/// A `status` body's rows ([`equity_status`]'s), each `{symbol, ts_utc, is_short_restricted}`.
fn status_rows(raw: &Value, seen: i64) -> Vec<reference::status::Row> {
    (raw["rows"].as_array().into_iter().flatten())
        .filter_map(|row| {
            Some(reference::status::Row {
                symbol: row["symbol"].as_str()?.to_string(),
                ts_event: row["ts_utc"].as_i64()?.saturating_mul(1_000_000_000),
                ts_init: seen.saturating_mul(1_000_000_000),
                is_short_restricted: row["is_short_restricted"].as_bool(),
                ..Default::default()
            })
        })
        .collect()
}

/// `raw`'s typed rows of `product`.
fn typed_rows(product: DataProduct, raw: &Value, seen: i64) -> plugin::Rows {
    use reference_rows::{
        depth_rows, earnings_rows, fundamentals_rows, instrument_rows, screener_rows, search_rows,
    };
    match product {
        DataProduct::Instrument => {
            let mut rows = instrument_rows(raw, seen);
            legend_instrument(&mut rows, raw);
            rows.extend(front_rows(raw, seen));
            plugin::Rows::Instrument(rows)
        }
        DataProduct::Search => {
            let mut rows = search_rows(raw, seen, crate::provider());
            rows.extend(future_search_rows(raw, seen));
            plugin::Rows::Search(rows)
        }
        DataProduct::Fundamentals => plugin::Rows::Fundamentals(fundamentals_rows(raw, seen)),
        DataProduct::Earnings => plugin::Rows::Earnings(earnings_rows(raw, seen)),
        DataProduct::Screener => {
            let mut rows = screener_rows(raw, seen);
            rows.extend(mcp::popular_lists::rows(raw, seen));
            plugin::Rows::Screener(rows)
        }
        DataProduct::Filings => plugin::Rows::Filings(mcp::filings::index_rows(raw, seen)),
        DataProduct::FilingSections => {
            plugin::Rows::FilingSections(mcp::filings::sections_rows(raw, seen))
        }
        DataProduct::PoliticalTrades => {
            plugin::Rows::PoliticalTrades(mcp::political_trades::rows(raw, seen))
        }
        DataProduct::Depth => plugin::Rows::Depth(depth_rows(raw, seen)),
        DataProduct::Statistics => plugin::Rows::Statistics(statistics_rows(raw, seen)),
        DataProduct::Status => plugin::Rows::Status(status_rows(raw, seen)),
        DataProduct::News => plugin::Rows::News(snapshot::news_rows(raw)),
        _ => plugin::Rows::None,
    }
}

/// `item`'s bars in `pages` at the timeframe `pulled` asked.
fn bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    crate::mcp::history::parse_bars(format, pages, item, pulled.timeframe)
        .map_err(|e| e.to_string())
}

/// Robinhood agentic as a [`Source`]: the poll the hub holds as its seat,
/// beside the session it polls on, its login's one, which the arm shares: a
/// second over the single-use refresh token would spend it and end the arm's
/// orders.
#[derive(Default)]
pub struct RobinhoodAgentic {
    /// The seat's poll, which the hub holds, and the session it polls on,
    /// which the poll holds: a relink or an unlink that drops the poll ends
    /// reads, and the login leaves the table with its last session.
    seated: Mutex<Option<(Weak<RhPoller>, Weak<McpSession>)>>,
    /// The session a test seats, which every read goes through.
    #[cfg(any(test, feature = "test-endpoint"))]
    held: Option<Arc<McpSession>>,
    /// The poll a test seats, which every tick open and `shut` take.
    #[cfg(any(test, feature = "test-endpoint"))]
    polled: Option<Arc<RhPoller>>,
    /// The Legend window, which its option `window` runs; none under tests that seat no plugin.
    pub(crate) window: Option<Arc<Shared>>,
    /// The accessions a filings read listed, which a sections read looks up.
    filings: mcp::filings::Known,
}

impl RobinhoodAgentic {
    /// A Robinhood agentic whose option `window` runs `window`.
    pub(crate) fn with_window(window: Arc<Shared>) -> Self {
        Self {
            window: Some(window),
            ..Self::default()
        }
    }

    /// A Robinhood agentic whose every read goes through `session`. Tests only.
    #[cfg(any(test, feature = "test-endpoint"))]
    pub fn on(session: McpSession) -> Self {
        Self {
            held: Some(Arc::new(session)),
            ..Self::default()
        }
    }

    /// A Robinhood agentic whose every tick open and `shut` take `poll`.
    /// Tests only.
    #[cfg(any(test, feature = "test-endpoint"))]
    pub fn polling(poll: Arc<RhPoller>) -> Self {
        Self {
            polled: Some(poll),
            ..Self::default()
        }
    }

    /// The seated session, after the vault reads the grant, asked anew at
    /// each read: a vault locked in place refuses reads as it does not the
    /// poll. A read builds none.
    ///
    /// # Errors
    /// [`VendorError::NoStoredCredentials`] where the record does not read or
    /// no poll is seated.
    pub fn session(&self, cx: &Cx) -> Result<Arc<McpSession>, VendorError> {
        #[cfg(any(test, feature = "test-endpoint"))]
        if let Some(held) = &self.held {
            return Ok(held.clone());
        }
        cx.stored()?;
        self.seated_session()
            .ok_or(VendorError::NoStoredCredentials)
    }

    /// The session the seated poll holds, while the poll lives.
    fn seated_session(&self) -> Option<Arc<McpSession>> {
        (lock(&self.seated).as_ref())
            .filter(|(poll, _)| poll.strong_count() > 0)
            .and_then(|(_, session)| session.upgrade())
    }

    /// The seated poll, with no credential check.
    ///
    /// # Errors
    /// [`VendorError::NoStoredCredentials`] while none is seated.
    fn poll(&self) -> Result<Arc<RhPoller>, VendorError> {
        #[cfg(any(test, feature = "test-endpoint"))]
        if let Some(poll) = &self.polled {
            return Ok(poll.clone());
        }
        (lock(&self.seated).as_ref())
            .and_then(|(poll, _)| poll.upgrade())
            .ok_or(VendorError::NoStoredCredentials)
    }
}

#[taji_plugin::async_trait]
impl Source for RobinhoodAgentic {
    fn facts(&self) -> &'static plugin::Facts {
        &FACTS
    }

    /// Its three tool frames read at once.
    fn details_rows(
        &self,
        answered: &[(DataProduct, Value)],
        seen: i64,
    ) -> Option<Vec<reference::details::Row>> {
        Some(reference_rows::details_of(answered, seen))
    }

    /// A pair's ([`pair_details`]) and the chart's front future's ([`future_details`]); every other class's details
    /// are mapped off its reads.
    async fn details(
        &self,
        cx: &Cx,
        item: &Subject,
        now: i64,
    ) -> Result<Vec<reference::details::Row>, String> {
        match item.class() {
            Some(InstrumentClass::Future) => future_details(self, item, now),
            _ => pair_details(self, cx, item, now).await,
        }
    }

    /// The agentic and token hosts; under test, the closed loopback alone,
    /// so no test's session can reach the vendor.
    fn hosts(&self) -> Vec<String> {
        #[cfg(any(test, feature = "test-endpoint"))]
        let hosts = ["127.0.0.1"];
        #[cfg(not(any(test, feature = "test-endpoint")))]
        let hosts = crate::mcp::HOSTS;
        hosts.iter().map(|&host| host.to_owned()).collect()
    }

    /// The poll on the login's one session, built anew at each seat, the
    /// host behind it kept warm while it lives: its one host serves the
    /// orders too. No grant, nothing. The window's plan is seated first, its products refused until it is ready.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        cx.seat_grants(plan(self.window.as_ref().is_some_and(|w| w.ready())));
        let mut seated = lock(&self.seated);
        let Some(login) = cx.login(Some(Env::Live)) else {
            log::warn!("hub: robinhood-agentic streams nothing (no grant)");
            *seated = None;
            return None;
        };
        let session = McpSession::of(login);
        let poll = poller(session.clone());
        let warm = Arc::downgrade(&session);
        cx.keep_warm(&poll, crate::mcp::session::WARM_EVERY, move |_| {
            let session = warm.upgrade();
            async move {
                if let Some(session) = session {
                    session.warm().await;
                }
            }
        });
        *seated = Some((Arc::downgrade(&poll), Arc::downgrade(&session)));
        if let Some(window) = &self.window {
            window.mcp(&session);
        }
        let live: Arc<dyn LiveStream> = match &self.window {
            Some(shared) => {
                let window = Arc::new(WindowStream::window(shared.end()));
                window.rotates(&poll);
                shared.seat(&window);
                Arc::new(live::Live { poll, window })
            }
            None => poll,
        };
        Some(Seated {
            history: None,
            live: Some(live),
            kept: false,
        })
    }

    /// While the window is on and down: its sidecar may start again, and its task runs the page again, or a new
    /// Chrome.
    fn reopens(&self) -> bool {
        (self.window.as_ref()).is_some_and(|window| window.running() && window.down().is_some())
    }

    fn reopen(&self) {
        if let Some(window) = self.window.as_ref().filter(|_| self.reopens()) {
            window.reopen();
        }
    }

    /// The window runs while its option is on; its Chrome closes when it stops. Each change of ready seats its plan.
    fn option(&self, cx: &Cx, key: &str, on: bool) {
        let (Some(window), "window") = (&self.window, key) else {
            return;
        };
        if on {
            let (moved, seat) = (cx.clone(), cx.clone());
            window.start(
                |task| cx.spawn(task),
                move || moved.moved(),
                move |ready| seat.seat_grants(plan(ready)),
            );
        } else {
            window.stop();
        }
    }

    fn option_state(&self, key: &str) -> Option<plugin::OptionState> {
        let window = self.window.as_ref().filter(|_| key == "window")?;
        (window.down().map(plugin::OptionState::Down))
            .or_else(|| window.note().map(plugin::OptionState::Note))
    }

    fn option_signed_in(&self, key: &str) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| key == "window" && window.signed_in())
    }

    async fn option_sign_out(&self, key: &str) -> Result<(), VendorError> {
        let (Some(window), "window") = (&self.window, key) else {
            return Err(VendorError::NoSource(
                "robinhood-agentic does not sign out".into(),
            ));
        };
        window.sign_out().await.map_err(VendorError::Vendor)
    }

    /// The seated session's budgets, under its login's label: none while
    /// unseated. The hub's stream slots are added by the caller.
    fn rate_limits(&self) -> Vec<(String, Vec<taji_plugin::vendor::brokerage::queue::Spend>)> {
        #[cfg(any(test, feature = "test-endpoint"))]
        let held = self.held.clone();
        #[cfg(not(any(test, feature = "test-endpoint")))]
        let held = None;
        let Some(session) = held.or_else(|| self.seated_session()) else {
            return Vec::new();
        };
        let login = session.login();
        (crate::mcp::session::spend(login.id()))
            .map(|limits| vec![(login.label().to_owned(), limits)])
            .unwrap_or_default()
    }

    /// No plan: a grant's reads are learned from its refusals.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    /// The bars client on the login's one session, the one the seat polls
    /// on, a future's or a pair's bars at each hub interval the Legend window's.
    fn history(&self, cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        cx.stored()?;
        let login = cx
            .login(Some(Env::Live))
            .ok_or(VendorError::NoStoredCredentials)?;
        Ok(Arc::new(bars::WindowBars {
            mcp: crate::mcp::history::RhAgenticBars::new(McpSession::of(login)),
            window: self.window.clone(),
        }))
    }

    /// A future's or a pair's bars refused as unsupported are bars Robinhood does not serve: the window's refusal
    /// or MCP's, which reads none; the hub's walk passes them over.
    fn error(&self, item: &Subject, e: BrokerageError) -> VendorError {
        match e {
            BrokerageError::Unsupported(why)
                if matches!(
                    item.class(),
                    Some(InstrumentClass::Future | InstrumentClass::Crypto)
                ) =>
            {
                VendorError::NoSource(why)
            }
            e => plugin::vendor_error(e),
        }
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

    fn shut(&self, _cx: &Cx, ask: &TickAsk) -> Option<String> {
        shut(self, ask)
    }
}

/// The poll on `session`, as its bars client takes it, spawning its task
/// inside the hub's runtime, which the seat runs in.
fn poller(session: Arc<McpSession>) -> Arc<RhPoller> {
    let held = session.clone();
    let bars: crate::mcp::poll::BarsFetch = Arc::new(move |symbols, bounds, start, end| {
        let session = held.clone();
        Box::pin(async move {
            crate::mcp::venue_reads::live_minutes(&session, &symbols, bounds, start, end).await
        })
    });
    let held = session.clone();
    let quotes: crate::mcp::poll::QuotesFetch = Arc::new(move |symbols| {
        let session = held.clone();
        Box::pin(async move { crate::mcp::venue_reads::quotes(&session, &symbols).await })
    });
    let held = session.clone();
    let quote_rows: crate::mcp::poll::QuotesFetch = Arc::new(move |symbols| {
        let session = held.clone();
        Box::pin(async move { crate::mcp::venue_reads::quote_rows(&session, &symbols).await })
    });
    let held = session.clone();
    let crypto_rows: crate::mcp::poll::QuotesFetch = Arc::new(move |pairs| {
        let session = held.clone();
        Box::pin(async move { crate::mcp::venue_reads::crypto_quote_rows(&session, &pairs).await })
    });
    let held = session.clone();
    let index_rows: crate::mcp::poll::QuotesFetch = Arc::new(move |ids| {
        let session = held.clone();
        Box::pin(async move { crate::mcp::venue_reads::index_quote_rows(&session, &ids).await })
    });
    let held = session.clone();
    let books: crate::mcp::poll::BooksFetch = Arc::new(move |symbols| {
        let session = held.clone();
        Box::pin(async move { crate::mcp::venue_reads::books(&session, &symbols).await })
    });
    let held = session.clone();
    let option_bars: crate::mcp::poll::OptionBarsFetch = Arc::new(move |ids, start, end| {
        let session = held.clone();
        Box::pin(async move {
            crate::mcp::venue_reads::option_minutes(&session, &ids, start, end).await
        })
    });
    let held = session.clone();
    let option_rows: crate::mcp::poll::QuotesFetch = Arc::new(move |ids| {
        let session = held.clone();
        Box::pin(async move { crate::mcp::venue_reads::option_quote_rows(&session, &ids).await })
    });
    let held = session.clone();
    let resolve_index: crate::mcp::poll::IdResolve = Arc::new(move |symbol| {
        let session = held.clone();
        Box::pin(async move { crate::mcp::venue_reads::index_id(&session, &symbol).await })
    });
    let resolve_option: crate::mcp::poll::IdResolve = Arc::new(move |symbol| {
        let session = session.clone();
        Box::pin(async move { crate::mcp::venue_reads::option_id(&session, &symbol).await })
    });
    crate::mcp::poll::RhPoller::new(
        bars,
        quotes,
        quote_rows,
        crypto_rows,
        index_rows,
        option_bars,
        option_rows,
        books,
        resolve_index,
        resolve_option,
        Arc::new(|| crate::mcp::poll::live_bounds(taji_plugin::clock::now())),
        Arc::new(|| read::in_h24(taji_plugin::clock::now())),
        Arc::new(|| in_option_session(taji_plugin::clock::now())),
    )
}

/// Index and ETF options trade 15 minutes past the equities close.
fn in_option_session(ts: jiff::Timestamp) -> bool {
    read::session_bounds(ts.as_second())
        .is_some_and(|(open, close)| (open..=close + 15 * 60).contains(&ts.as_second()))
}

/// One product off the linked grant, as `{rows}`, that [`raw_read`] keeps no
/// answer of: the book (read through), a symbol's earnings over a span, whose
/// `reach_utc` a replay does not carry, and a pair's statistics as they stand
/// ([`crypto_statistics`]), and an equity's news off the Legend window ([`news`]). What it has no tool for — any
/// `quotes`, a point quote being [`quote`]'s — passes to the next provider.
pub async fn read(rh: &RobinhoodAgentic, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    use DataProduct::{Depth, Earnings, Statistics};
    use InstrumentClass::{Crypto, Equity};

    let now = taji_plugin::clock::now().as_second();
    let symbol = &ask.asked.as_ref().and_then(spell).unwrap_or_default();
    match (ask.product, ask.class) {
        (DataProduct::Instrument, InstrumentClass::Future) => return front_contract(rh, ask, now),
        (DataProduct::Search, InstrumentClass::Future) => return futures_search(rh, ask).await,
        (DataProduct::News, Equity) => return news(rh, ask).await,
        (DataProduct::Status, Equity) => return equity_status(rh, ask, now),
        (Statistics, Equity) => return equity_statistics(rh, ask, now).await,
        (Depth | Earnings, Equity) | (Statistics, Crypto) => {}
        _ => return Err(VendorError::NoSource(ask.product.wire().to_string())),
    }
    if ask.product == Depth && ask.to.is_some_and(|to| to < now - BOOK_LAG_SECS) {
        return Err(VendorError::Vendor(
            "robinhood-agentic answers the current book only".into(),
        ));
    }
    let session = rh.session(cx)?;
    let session = &*session;
    let rows = cx.call(async {
        let rows = match (ask.product, ask.class) {
            (Depth, Equity) => mcp::market::price_book(session, symbol)
                .await
                .map(|(rows, frame)| (rows, vec![frame])),
            (Earnings, Equity) => {
                let call = DataCall::EarningsResults(One::earnings_results(symbol));
                framed(session, Ok(call), |f| {
                    earnings::decode_earnings(f).map(|answer| earnings_json(&answer))
                })
                .await
            }
            (Statistics, Crypto) => {
                let key = ask.asked.as_ref().map(Subject::key).unwrap_or_default();
                let call = mcp::calls::CryptoQuotes::new(std::slice::from_ref(symbol))
                    .map(DataCall::CryptoQuotes);
                framed(session, call, |f| {
                    market::decode_crypto_quotes(f, symbol)
                        .map(|rows| crypto_statistics(&rows, &key))
                })
                .await
            }
            _ => Err(McpError::Vendor(format!(
                "{} is no robinhood-agentic read",
                ask.product.wire()
            ))),
        };
        rows.map_err(mcp_vendor_error)
    });
    let (mut rows, frames) = rows.await?;
    if ask.product == Earnings
        && let Some((_, body)) = loaded_earnings(rh, ask)
    {
        merge_calls(&mut rows, &json_of(&body));
    }
    let reach = if ask.product == Earnings {
        earnings_reach(&rows, ask.from)?
    } else {
        None
    };
    if let Some(limit) = ask.limit {
        rows.truncate(limit);
    }
    let mut body = json!({ "rows": rows });
    if let Some(reach) = reach {
        body["reach_utc"] = reach.into();
    }
    body["vendor"] = frames.into();
    Ok(body)
}

/// Why an equity's `fee_rate` ask with an end is refused.
const FEE_NOW: &str = "Robinhood states an equity's borrow fee as it stands now";

/// An equity's statistics off Legend, `kind` `iv` or `fee_rate` or both: its daily implied volatility over the span,
/// and the borrow fee as the loaded body states it now, refused on a read with a `to`; either alone when the other is
/// refused.
async fn equity_statistics(
    rh: &RobinhoodAgentic,
    ask: &Unit,
    now: i64,
) -> Result<Value, VendorError> {
    let (wants_iv, wants_fee) = match ask.words.get("kind").map(String::as_str) {
        None => (true, true),
        Some("iv") => (true, false),
        Some("fee_rate") => (false, true),
        Some(other) => {
            return Err(VendorError::NoSource(format!(
                "Robinhood states an equity's iv and fee_rate, not {other}"
            )));
        }
    };
    let mut answers = Vec::new();
    if wants_iv {
        answers.push(implied_volatility(rh, ask, now).await);
    }
    if wants_fee {
        answers.push(match ask.to {
            // Wire reads omit `to` by setting `open_end(now)` (`>= now`); only a past `to` asks for history.
            Some(to) if to < now => Err(VendorError::NoSource(FEE_NOW.into())),
            _ => fee_rate(rh, ask, now),
        });
    }
    let (rows, refused): (Vec<_>, Vec<_>) = answers.into_iter().partition(Result::is_ok);
    match refused.into_iter().next() {
        Some(Err(why)) if rows.is_empty() => Err(why),
        _ => {
            let rows: Vec<Value> = (rows.into_iter().flatten())
                .flat_map(|v| v["rows"].as_array().cloned().unwrap_or_default())
                .collect();
            Ok(json!({ "rows": rows, "vendor": [] }))
        }
    }
}

/// An equity's `iv` statistics by day off the Legend window's daily chart ([`bars::daily_iv`]), each row
/// `{symbol, stat, price, ts_utc}`: the days in the ask's range, or the newest alone for an ask that states no start.
/// Refused, naming why, where the window cannot answer.
pub(crate) async fn implied_volatility(
    rh: &RobinhoodAgentic,
    ask: &Unit,
    now: i64,
) -> Result<Value, VendorError> {
    let refused = |why: String| VendorError::NoSource(why);
    let window = (rh.window.as_ref()).ok_or_else(|| refused("Robinhood Legend is off".into()))?;
    let item = (ask.asked.as_ref())
        .ok_or_else(|| refused("Robinhood Legend reads one symbol's implied volatility".into()))?;
    let range = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(now));
    let mut days = (bars::daily_iv(window, item, range).await).map_err(|e| match e {
        BrokerageError::Unsupported(why) => refused(why),
        e => VendorError::Vendor(e.to_string()),
    })?;
    if ask.from.is_none() {
        days.drain(..days.len().saturating_sub(1));
    }
    let key = item.key();
    let rows: Vec<Value> = (days.iter())
        .map(|(day, iv)| {
            json!({"symbol": key, "stat": reference::Stat::Iv.word(), "price": iv.to_string(),
                "ts_utc": day})
        })
        .collect();
    Ok(json!({ "rows": rows, "vendor": [] }))
}

/// The equity's stories off the Legend window's asset insights widget, its feed body under `vendor` for
/// [`typed_rows`]: one loaded within 5 minutes, else one steer of that widget ([`Shared::snapshot_body`]). Refused,
/// naming why, where the window cannot answer.
async fn news(rh: &RobinhoodAgentic, ask: &Unit) -> Result<Value, VendorError> {
    let refused = |why: String| VendorError::NoSource(why);
    let window = (rh.window.as_ref()).ok_or_else(|| refused("Robinhood Legend is off".into()))?;
    let item = (ask.asked.as_ref())
        .ok_or_else(|| refused("Robinhood Legend reads one symbol's news".into()))?;
    let symbol = crate::window::stream::spell(item).map_err(|e| refused(e.to_string()))?;
    let body = (window
        .snapshot_body(InstrumentClass::Equity, &symbol, tap::FEED)
        .await)
        .map_err(refused)?;
    let mut feed: Value = serde_json::from_str(&body).map_err(|e| {
        VendorError::Vendor(format!(
            "Robinhood Legend's news of {symbol} is not JSON: {e}"
        ))
    })?;
    if let Some(limit) = ask.limit {
        snapshot::keep_newest(&mut feed, limit);
    }
    Ok(json!({ "rows": [], "vendor": [feed] }))
}

/// The instrument id and earnings body Legend loaded within 5 minutes for the equity `ask` names, where an asset
/// insights ask already keyed it: no steer for earnings alone.
fn loaded_earnings(rh: &RobinhoodAgentic, ask: &Unit) -> Option<(String, String)> {
    let window = rh.window.as_ref()?;
    let symbol = crate::window::stream::spell(ask.asked.as_ref()?).ok()?;
    let id = window.searched_id(&symbol)?;
    let body = window.loaded(tap::EARNINGS, &id)?;
    Some((id, body))
}

/// A tap body as JSON; one that is not decodes as null, filling nothing.
fn json_of(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|e| {
        log::warn!("robinhood: a Legend body is not JSON: {e}");
        Value::Null
    })
}

/// Each `rows` quarter ([`earnings_json`]'s) gains its call and report time off Legend's earnings `body` where it
/// states none: no tool value is replaced.
fn merge_calls(rows: &mut [Value], body: &Value) {
    let calls = snapshot::earnings_call(body);
    for row in rows {
        let Some(call) = (calls.iter()).find(|c| {
            Some(c.year) == row["year"].as_i64() && Some(c.quarter) == row["quarter"].as_i64()
        }) else {
            continue;
        };
        let stated = [
            ("call_utc", call.call_utc.map(Value::from)),
            ("call_url", call.call_url.clone().map(Value::from)),
            ("report_time", call.report_time.clone().map(Value::from)),
        ];
        for (key, value) in stated {
            if let Some(value) = value.filter(|_| row[key].is_null()) {
                row[key] = value;
            }
        }
    }
}

/// A pair's details row, known at `now`: `tradable` off its `get_currency_pairs` row, and while the Legend window runs,
/// what its forex fundamentals body states, answered by [`Shared::snapshot_body`].
async fn pair_details(
    rh: &RobinhoodAgentic,
    cx: &Cx,
    item: &Subject,
    now: i64,
) -> Result<Vec<reference::details::Row>, String> {
    let symbol = spell(item).ok_or_else(|| format!("{item} is no pair"))?;
    let session = rh.session(cx).map_err(|e| e.to_string())?;
    let pair = cx
        .call(async {
            (mcp::market::currency_pair(&session, &symbol).await).map_err(mcp_vendor_error)
        })
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Robinhood lists no {symbol}"))?;
    let forex = match rh.window.as_ref().filter(|window| window.running()) {
        Some(window) => Some(match crate::window::stream::spell(item) {
            Ok(spelled) => {
                (window.snapshot_body(InstrumentClass::Crypto, &spelled, tap::FOREX)).await
            }
            Err(e) => Err(e.to_string()),
        }),
        None => None,
    };
    Ok(pair_rows(&pair["raw"], now, forex))
}

/// A pair's details rows off its `get_currency_pairs` row, beside what `forex`, the window's answer for its forex
/// fundamentals body, states that the tools do not; none or a refusal (logged) leaves those columns null.
fn pair_rows(
    pair: &Value,
    now: i64,
    forex: Option<Result<String, String>>,
) -> Vec<reference::details::Row> {
    let mut rows = reference_rows::details_rows(&json!({"tradability": {"results": [pair]}}), now);
    let body = match forex {
        Some(Ok(body)) => json_of(&body),
        Some(Err(why)) => {
            log::info!("robinhood: a pair's details lack Legend's fundamentals: {why}");
            return rows;
        }
        None => return rows,
    };
    let stated = snapshot::crypto_details(&body);
    for row in &mut rows {
        row.market_cap = row.market_cap.or(stated.market_cap);
        row.high_52w = row.high_52w.or(stated.high_52w);
        row.low_52w = row.low_52w.or(stated.low_52w);
        row.description = row
            .description
            .take()
            .or_else(|| stated.description.clone());
    }
    rows
}

/// A pair's `statistics` rows off its decoded `get_crypto_quotes` rows, named `key`: its `open`, where stated. The
/// tool states no high, low or volume.
fn crypto_statistics(quotes: &[Value], key: &str) -> Vec<Value> {
    (quotes.iter())
        .filter(|quote| !quote["open"].is_null())
        .map(|quote| {
            json!({"symbol": key, "stat": reference::Stat::Open.word(), "price": quote["open"],
                "ts_utc": quote["ts_utc"]})
        })
        .collect()
}

/// The window and the one equity `ask` names, as the window spells it; passed over with the window off.
fn window_equity<'a>(
    rh: &'a RobinhoodAgentic,
    ask: &'a Unit,
) -> Result<(&'a Shared, &'a Subject, String), VendorError> {
    let refused = |why: String| VendorError::NoSource(why);
    let window = (rh.window.as_ref()).ok_or_else(|| refused("Robinhood Legend is off".into()))?;
    let item = (ask.asked.as_ref())
        .ok_or_else(|| refused("Robinhood Legend reads one symbol's bodies".into()))?;
    let symbol = crate::window::stream::spell(item).map_err(|e| refused(e.to_string()))?;
    Ok((window, item, symbol))
}

/// The seconds of an RFC 3339 instant.
fn seconds(value: &Value) -> Option<i64> {
    let at: jiff::Timestamp = value.as_str()?.parse().ok()?;
    Some(at.as_second())
}

/// An equity's `status` row off the short-sale restriction body Legend loaded with it ([`Shared::ssr`]): `ssr_on`,
/// where Robinhood marks its code valid. Passed over for a symbol the page has not loaded.
fn equity_status(rh: &RobinhoodAgentic, ask: &Unit, now: i64) -> Result<Value, VendorError> {
    let (window, item, symbol) = window_equity(rh, ask)?;
    let row = window.ssr(&symbol).map_err(VendorError::NoSource)?;
    let restricted = row["ssr_on"]
        .as_bool()
        .filter(|_| row["code_status_valid"] != false);
    Ok(json!({ "rows": [{
        "symbol": item.key(),
        "ts_utc": seconds(&row["updated_at"]).unwrap_or(now),
        "is_short_restricted": restricted,
    }] }))
}

/// An equity's `fee_rate` off the shorting body Legend loaded with it ([`Shared::shorting`]): its `fee` as stated.
/// Passed over for a symbol the page has not loaded.
fn fee_rate(rh: &RobinhoodAgentic, ask: &Unit, now: i64) -> Result<Value, VendorError> {
    let (window, item, symbol) = window_equity(rh, ask)?;
    let body = window.shorting(&symbol).map_err(VendorError::NoSource)?;
    Ok(json!({ "rows": [{
        "symbol": item.key(),
        "stat": reference::Stat::FeeRate.word(),
        "price": body["fee"],
        "ts_utc": seconds(&body["fee_timestamp"]).unwrap_or(now),
    }] }))
}

/// The continuous future `item` (or the dated front contract matching it) and the front contract the window's chart
/// shows for it ([`Shared::front`]), or why not.
fn front_of<'a>(
    rh: &RobinhoodAgentic,
    item: Option<&'a Subject>,
) -> Result<(&'a Subject, Front), String> {
    front_match(item, |root| rh.window.as_ref()?.front(root))
}

fn front_match(
    item: Option<&Subject>,
    lookup: impl FnOnce(&str) -> Option<Front>,
) -> Result<(&Subject, Front), String> {
    let refused = || {
        format!(
            "Robinhood's window states the front contract of the continuous future its chart holds alone, not {}",
            item.map_or_else(|| "this ask".to_string(), Subject::to_string)
        )
    };
    let item = item.ok_or_else(refused)?;
    let front = match item {
        Subject::Continuous { .. } => {
            let root = crate::window::stream::spell(item).map_err(|_| refused())?;
            lookup(&root).ok_or_else(refused)?
        }
        Subject::Instrument(taji_plugin::vendor::brokerage::Instrument::Future {
            root, ..
        }) => {
            let front = lookup(&format!("/{root}")).ok_or_else(refused)?;
            if front.contract != format!("/{}", item.key()) {
                return Err(refused());
            }
            front
        }
        _ => return Err(refused()),
    };
    Ok((item, front))
}

/// The details row of the continuous future the window's chart holds: its front contract's trading sessions off the
/// sessions body Legend loaded for it, in UTC. Any other future, or no such body, is refused.
fn future_details(
    rh: &RobinhoodAgentic,
    item: &Subject,
    now: i64,
) -> Result<Vec<reference::details::Row>, String> {
    let (item, front) = front_of(rh, Some(item))?;
    let sessions = front
        .sessions
        .ok_or_else(|| crate::window::bodies::not_loaded(&front.contract))?;
    Ok(vec![reference::details::Row {
        symbol: item.key(),
        item: item.to_string(),
        knowable_utc: reference::knowable(None, None, now),
        session_hours: Some(sessions),
        session_time_zone: Some("UTC".into()),
        ..Default::default()
    }])
}

/// Each equity row of `raw` ([`parse`]'s) gains what the Legend instruments row riding under its `legend` states:
/// `marginable` where its initial margin ratio is below 1, and `listed_date`.
fn legend_instrument(rows: &mut [reference::instrument::Row], raw: &Value) {
    for row in rows {
        let Some(legend) = (raw["results"].as_array().into_iter().flatten())
            .find(|r| r["symbol"] == row.symbol.as_str())
            .map(|r| &r["legend"])
            .filter(|legend| legend.is_object())
        else {
            continue;
        };
        row.marginable = px::from_json(&legend["margin_initial_ratio"])
            .map(|ratio| ratio < rust_decimal::Decimal::ONE);
        row.listed_date = legend["list_date"].as_str().and_then(|d| d.parse().ok());
    }
}

/// The `instrument` row of the continuous future the window's chart holds: it trades as the dated contract the chart's
/// symbol button shows, through its roll row's last date where Legend loaded one; its exchange the MIC of the page's
/// dxLink spelling. Any other future, or the window not ready, is refused.
fn front_contract(rh: &RobinhoodAgentic, ask: &Unit, now: i64) -> Result<Value, VendorError> {
    let (item, front) = front_of(rh, ask.asked.as_ref()).map_err(VendorError::NoSource)?;
    let shown = &front.contract;
    let contract = Subject::of_row(InstrumentClass::Future, shown.trim_start_matches('/'))
        .map_err(|why| VendorError::Vendor(format!("Robinhood Legend's {shown}: {why}")))?;
    Ok(json!({ "rows": [{
        "symbol": item.key(),
        "knowable_utc": now,
        "trades_as": contract.to_string(),
        "until": front.until,
        "raw": { "continuous": item.to_string(), "button": shown, "exchange": front.exchange },
    }] }))
}

/// The futures the Legend window's search lists for the ask's `search` word ([`Shared::futures_search`]), as the
/// `futures` of one `vendor` frame for [`typed_rows`]. Refused, naming why, where the window cannot answer.
async fn futures_search(rh: &RobinhoodAgentic, ask: &Unit) -> Result<Value, VendorError> {
    let window = (rh.window.as_ref())
        .ok_or_else(|| VendorError::NoSource("Robinhood Legend is off".into()))?;
    let word = ask.words.get("search").map_or("", String::as_str);
    let mut rows = window
        .futures_search(word)
        .await
        .map_err(VendorError::NoSource)?;
    if let Some(limit) = ask.limit {
        rows.truncate(limit);
    }
    Ok(json!({ "rows": [], "vendor": [{ "futures": rows }] }))
}

/// The `search` rows of a [`futures_search`] frame, each a `future` of the window's listing.
fn future_search_rows(raw: &Value, seen: i64) -> Vec<reference::search::Row> {
    (raw["futures"].as_array().into_iter().flatten())
        .filter_map(|r| {
            Some(reference::search::Row {
                symbol: r["symbol"].as_str()?.to_string(),
                knowable_utc: reference::knowable(None, None, seen),
                provider: Some(crate::provider().wire().into()),
                name: r["name"].as_str().map(str::to_string),
                class: Some(InstrumentClass::Future.wire().into()),
                kind: Some("future".into()),
                exchange: r["exchange"].as_str().map(str::to_string),
                expiry_date: r["expiry_date"].as_str().and_then(|day| day.parse().ok()),
                ..Default::default()
            })
        })
        .collect()
}

/// The window's `instrument` rows in `raw` ([`front_contract`]'s), each the continuous it names, a `future` on the
/// exchange it states; the hub states what each trades as off its native row.
fn front_rows(raw: &Value, seen: i64) -> Vec<reference::instrument::Row> {
    (raw["results"].as_array().into_iter().flatten())
        .filter_map(|r| Some((r["continuous"].as_str()?.parse::<Subject>().ok()?, r)))
        .map(|(item, r)| reference::instrument::Row {
            symbol: item.key(),
            item: item.to_string(),
            knowable_utc: reference::knowable(None, None, seen),
            class: Some(InstrumentClass::Future.wire().into()),
            kind: Some("future".into()),
            exchange: r["exchange"].as_str().map(str::to_string),
            ..Default::default()
        })
        .collect()
}

/// [`Raw::format`]s [`parse`] reads: every product [`raw_read`] keeps.
const FORMATS: [&str; 10] = [
    market::CHAINS_FORMAT,
    market::SCREENER_FORMAT,
    market::SEARCH_FORMAT,
    market::FUNDAMENTALS_FORMAT,
    market::EARNINGS_FORMAT,
    market::INSTRUMENT_FORMAT,
    mcp::filings::INDEX_FORMAT,
    mcp::filings::SECTIONS_FORMAT,
    mcp::political_trades::FORMAT,
    mcp::popular_lists::FORMAT,
];

/// The products [`read`] leaves, answered raw where the store keeps them
/// (the hub's `products::kept`), [`parse`] their other half. None are the book (read
/// through) and a symbol's earnings over a span: its `reach_utc` is the live
/// read's, which a replay would not carry.
pub async fn raw_read(
    rh: &RobinhoodAgentic,
    cx: &Cx,
    ask: &Unit,
) -> Option<Result<Raw, VendorError>> {
    use DataProduct::{
        Chains, Earnings, FilingSections, Filings, Fundamentals, Instrument, PoliticalTrades,
        Screener, Search,
    };
    use InstrumentClass::{Crypto, Equity, Index, Option as Opt};
    let kept = matches!(
        (ask.product, ask.class),
        (Chains, Opt)
            | (
                Filings | FilingSections | Fundamentals | PoliticalTrades | Screener,
                Equity
            )
            | (Instrument, Equity | Crypto)
            | (Search, Equity | Index | Crypto)
    ) || (ask.product == Earnings
        && ask.class == Equity
        && (ask.asked.is_none() || ask.from.is_none()));
    kept.then_some(())?;
    Some(raw(rh, cx, ask).await)
}

async fn raw(rh: &RobinhoodAgentic, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    use DataProduct::{
        Chains, Earnings, FilingSections, Filings, Fundamentals, Instrument, PoliticalTrades,
        Screener, Search,
    };
    use InstrumentClass::{Crypto, Equity, Index};

    if ask.product == Chains {
        let session = rh.session(cx)?;
        let calls = chain::AgenticChain(&session);
        return chains_raw(cx, ask, &calls).await;
    }
    let now = taji_plugin::clock::now().as_second();
    let word = |key: &str| ask.words.get(key).map(String::as_str);
    let symbol = &ask.asked.as_ref().and_then(spell).unwrap_or_default();
    // No kind is `details`' own input, never a client's ask.
    let kind = match ask.product {
        Fundamentals if ask.words.contains_key("kind") => Some(read::kind(ask)?),
        _ => None,
    };
    // Massive's movers, never a scan id of the user's.
    if let Some(scan) =
        word("scan").filter(|scan| taji_plugin::vendor::brokerage::reference::SCANS.contains(scan))
    {
        return Err(VendorError::NoSource(format!("scan {scan} is Massive's")));
    }
    let session = rh.session(cx)?;
    let session = &*session;
    let one = [symbol.to_uppercase()];
    let single = async |format, call: Result<DataCall, String>| {
        mcp::market::call_raw(session, format, call.map_err(McpError::Vendor)?).await
    };
    if (ask.product, ask.class) == (FilingSections, Equity) {
        let accession = word("accession").unwrap_or_default();
        return cx
            .call(sections(session, &rh.filings, accession, word("section")))
            .await;
    }
    cx.call(async {
        let raw = match (ask.product, ask.class) {
            (Fundamentals, Equity) => match kind {
                Some(FundamentalKind::Analyst) => {
                    let call = AnalystRatings::new(&one).map(DataCall::AnalystRatings);
                    single(market::FUNDAMENTALS_FORMAT, call).await
                }
                Some(FundamentalKind::Float) | None => {
                    let call = EquityFundamentals::new(&one).map(DataCall::EquityFundamentals);
                    single(market::FUNDAMENTALS_FORMAT, call).await
                }
                Some(FundamentalKind::Income) => mcp::market::financials_raw(session, symbol).await,
                Some(other) => Err(McpError::Vendor(format!(
                    "serves no {} fundamentals",
                    other.word()
                ))),
            },
            (Screener, Equity) => match mcp::popular_lists::slug_of(word("list")) {
                Some(slug) => mcp::popular_lists::raw(session, slug).await,
                None => mcp::market::scans_raw(session, word("scan")).await,
            },
            (Filings, Equity) => mcp::filings::index_raw(session, &rh.filings, symbol).await,
            (PoliticalTrades, Equity) => {
                let call =
                    politician_trades(symbol, word("politician")).map(DataCall::PoliticianTrades);
                single(mcp::political_trades::FORMAT, call).await
            }
            (Search, class) => {
                let mut call = SearchCall::new(word("search").unwrap_or_default());
                call.asset_type = match class {
                    Index => Some("market_index".into()),
                    Crypto => Some("currency_pair".into()),
                    _ => None,
                };
                single(market::SEARCH_FORMAT, Ok(DataCall::Search(call))).await
            }
            // Legend's instruments row, where loaded, rides as the last page for `parse` to merge.
            (Instrument, Equity) => {
                let mut raw = mcp::market::equity_tradability_raw(session, symbol).await;
                let legend = (rh.window.as_ref()).and_then(|w| w.equity_instrument(symbol).ok());
                if let (Ok(raw), Some(row)) = (&mut raw, legend) {
                    raw.request.push(json!({"method": "GET",
                        "url": format!("https://api.robinhood.com{}", tap::INSTRUMENTS),
                        "params": {"ids": row["id"]}}));
                    raw.pages
                        .push(Bytes::from(json!({ "results": [row] }).to_string()));
                }
                raw
            }
            (Instrument, Crypto) => mcp::market::currency_pair_raw(session, symbol).await,
            (Earnings, Equity) if ask.asked.is_none() => {
                let (from, to) = calendar_span(ask, now);
                calendar_raw(session, from, to).await
            }
            // Legend's earnings body, where loaded, rides as the last page for `parse` to merge.
            (Earnings, Equity) => {
                let call = DataCall::EarningsResults(One::earnings_results(symbol));
                let mut raw = single(market::EARNINGS_FORMAT, Ok(call)).await;
                if let (Ok(raw), Some((id, body))) = (&mut raw, loaded_earnings(rh, ask)) {
                    raw.pages.push(Bytes::from(body));
                    raw.request.push(json!({"method": "GET",
                        "url": format!("https://api.robinhood.com{}", tap::EARNINGS),
                        "params": {"instrument": id}}));
                }
                raw
            }
            _ => Err(McpError::Vendor(format!(
                "{} is no robinhood-agentic read",
                ask.product.wire()
            ))),
        };
        raw.map_err(mcp_vendor_error)
    })
    .await
}

/// The trades disclosed in `symbol`, `politician`'s by the last word of the name:
/// the tool matches part of one, and the kernel keeps the rest.
fn politician_trades(
    symbol: &str,
    politician: Option<&str>,
) -> Result<mcp::calls::PoliticianTrades, String> {
    let surname = politician.and_then(|name| name.split_whitespace().last());
    mcp::calls::PoliticianTrades::new(surname, Some(symbol))
}

/// An MCP refusal as the hub reads it: the throttle keeps its wait, a spent sign-in stays one, the rest is the vendor's words.
pub(super) fn mcp_vendor_error(e: McpError) -> VendorError {
    match e {
        McpError::Auth(d) => VendorError::SignIn(d),
        e => e
            .rate_limited()
            .map_or_else(|| VendorError::Vendor(e.to_string()), plugin::vendor_error),
    }
}

/// `accession`'s sections, passed over (`NoSource`) where this provider does not serve the filing.
async fn sections(
    session: &McpSession,
    known: &mcp::filings::Known,
    accession: &str,
    section: Option<&str>,
) -> Result<Raw, VendorError> {
    mcp::filings::sections_raw(session, known, accession, section)
        .await
        .map_err(|e| match e {
            mcp::filings::SectionsError::Unserved(said) => VendorError::NoSource(said),
            mcp::filings::SectionsError::Venue(e) => mcp_vendor_error(e),
        })
}

/// The body [`raw_read`]'s `pages` answer `ask`, pulled at `at_utc`: a live
/// read's and a replay's one parse. The tool's frames ride under `vendor` where
/// a mapper reads them (`reference::inputs`).
///
/// # Errors
/// A format this does not read, or a frame that is not the tool's answer.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let words = |e: McpError| e.to_string();
    if format == market::CHAINS_FORMAT {
        let provider = crate::provider();
        return chain_answer::<chain::AgenticChain<'static>>(pages, ask, at_utc, provider);
    }
    let mut frames = market::frames(pages).map_err(words)?;
    let first = |frames: &[Value]| frames.first().cloned().ok_or("no answer".to_string());
    let symbol = ask.asked.as_ref().and_then(spell).unwrap_or_default();
    let mut rows = match format {
        market::FUNDAMENTALS_FORMAT => {
            let frame = first(&frames)?;
            match ask.words.contains_key("kind") {
                false => market::decode_fundamentals(&frame, at_utc),
                true => match read::kind(ask).map_err(|e| e.to_string())? {
                    FundamentalKind::Analyst => market::decode_ratings(&frame, at_utc),
                    FundamentalKind::Float => market::decode_fundamentals(&frame, at_utc),
                    FundamentalKind::Income => frames
                        .iter()
                        .map(|frame| market::decode_financials(frame, at_utc))
                        .collect::<Result<Vec<_>, _>>()
                        .map(|rows| rows.concat()),
                    other => Err(McpError::Vendor(format!(
                        "serves no {} fundamentals",
                        other.word()
                    ))),
                },
            }
            .map_err(words)?
        }
        market::SCREENER_FORMAT => {
            frames.retain(|frame| market::check_run_scan(frame).is_ok());
            Vec::new()
        }
        mcp::filings::INDEX_FORMAT => {
            frames
                .iter()
                .try_for_each(mcp::filings::check_index)
                .map_err(words)?;
            Vec::new()
        }
        mcp::filings::SECTIONS_FORMAT => {
            let accession = ask.words.get("accession").map_or("", String::as_str);
            let frame = mcp::filings::sections_frame(&frames, accession).map_err(words)?;
            frames = vec![frame];
            Vec::new()
        }
        mcp::political_trades::FORMAT => {
            frames
                .iter()
                .try_for_each(mcp::political_trades::check)
                .map_err(words)?;
            Vec::new()
        }
        mcp::popular_lists::FORMAT => {
            mcp::popular_lists::check(frames.last().ok_or("no answer")?).map_err(words)?;
            Vec::new()
        }
        market::SEARCH_FORMAT => market::decode_search(&first(&frames)?, at_utc).map_err(words)?,
        market::EARNINGS_FORMAT if ask.asked.is_none() => {
            let (from, to) = calendar_span(ask, at_utc);
            let rows = calendar_rows(&frames, from, to).map_err(words)?;
            frames.clear();
            rows
        }
        market::EARNINGS_FORMAT => {
            let mut rows = earnings::decode_earnings(&first(&frames)?)
                .map(|answer| earnings_json(&answer))
                .map_err(words)?;
            if frames.len() > 1
                && let Some(body) = frames.pop()
            {
                merge_calls(&mut rows, &body);
            }
            rows
        }
        market::INSTRUMENT_FORMAT => {
            let rows = if ask.class == InstrumentClass::Crypto {
                let mut found = Vec::new();
                for frame in &frames {
                    let (row, _) =
                        market::decode_currency_pairs(frame, &symbol, at_utc).map_err(words)?;
                    if let Some(row) = row {
                        found.push(row);
                        break;
                    }
                }
                found
            } else {
                let mut rows =
                    market::decode_equity_tradability(&first(&frames)?, at_utc).map_err(words)?;
                if let Some(legend) = frames.get(1) {
                    for row in &mut rows {
                        let symbol = row["symbol"].as_str().unwrap_or_default();
                        if let Some(stated) = crate::window::bodies::instrument_row(legend, symbol)
                        {
                            row["raw"]["legend"] = stated.clone();
                        }
                    }
                }
                rows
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

/// The equity `item`'s forming day off `get_equity_fundamentals` with
/// `bounds: extended` (its `historicals` serve no today bar), for the session
/// opening at `open`.
async fn forming_day(
    rh: &RobinhoodAgentic,
    cx: &Cx,
    item: &Subject,
    open: i64,
) -> Result<Option<Day>, VendorError> {
    let symbol = spell(item)
        .ok_or_else(|| VendorError::Vendor(format!("{item} is not a symbol")))?
        .to_uppercase();
    let call = EquityFundamentals::new(&[symbol])
        .and_then(|call| call.with_bounds(Bounds::Extended))
        .map_err(VendorError::Vendor)?;
    let session = rh.session(cx)?;
    let frame = cx
        .call(async {
            (session.read(DataCall::EquityFundamentals(call)).await).map_err(mcp_vendor_error)
        })
        .await?;
    Ok(day_of(&frame, open, cx.wall()))
}

/// The fundamentals frame's first row where its `market_date` is the ET date
/// of `open`, as the day: its open, high, low and volume as given, `close` its
/// open (it carries no last price; the fold's newest minute closes the bar),
/// `as_of` the read's second `now` (it carries no trade time).
fn day_of(frame: &Value, open: i64, now: i64) -> Option<Day> {
    let row = &frame["result"]["structuredContent"]["data"]["results"][0];
    let date: jiff::civil::Date = row["market_date"].as_str()?.parse().ok()?;
    let open = jiff::Timestamp::from_second(open).ok()?;
    if open.in_tz("America/New_York").ok()?.date() != date {
        return None;
    }
    let figure = |key| px::from_json(&row[key]);
    let opened = figure("open")?;
    Some(Day {
        bar: OHLCV {
            time: date
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .ok()?
                .timestamp()
                .as_second(),
            open: opened,
            high: figure("high")?,
            low: figure("low")?,
            close: opened,
            volume: figure("volume")?,
            ..OHLCV::default()
        },
        provider: crate::provider(),
        as_of: now,
    })
}

/// `call`'s tool frame decoded into rows, the frame kept: the typed rows
/// ([`reference_rows`]) read its decimal text, which the decoded rows lose.
async fn framed(
    session: &McpSession,
    call: Result<DataCall, String>,
    decode: impl FnOnce(&Value) -> Result<Vec<Value>, McpError>,
) -> Result<(Vec<Value>, Vec<Value>), McpError> {
    let frame = session.read(call.map_err(McpError::Vendor)?).await?;
    decode(&frame).map(|rows| (rows, vec![frame]))
}

/// A stock's, an index's (`$SPX`), an option contract's or a crypto pair's
/// point quote as its pair, off the venue's first row.
async fn quote(
    rh: &RobinhoodAgentic,
    cx: &Cx,
    item: &Subject,
    now: i64,
) -> Result<Pair, VendorError> {
    let (Some(symbol), Some(class)) = (spell(item), item.class()) else {
        return Err(VendorError::NoSource(format!(
            "robinhood quotes no {item} here"
        )));
    };
    let symbol = &symbol;
    let session = rh.session(cx)?;
    let row = cx
        .call(async {
            mcp::market::point_quote(&session, class, symbol)
                .await
                .ok_or_else(|| VendorError::NoSource(format!("robinhood quotes no {symbol} here")))?
                .map_err(mcp_vendor_error)
        })
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| VendorError::NoSource(format!("robinhood-agentic quotes no {symbol}")))?;
    Ok(point_row((symbol, class, crate::provider()), &row, now))
}

/// Each leg's `get_option_quotes` row onto it, one contract a call.
async fn quote_legs(
    rh: &RobinhoodAgentic,
    cx: &Cx,
    rows: &mut [ChainRow],
) -> Result<(), VendorError> {
    let session = rh.session(cx)?;
    for row in rows {
        let quoted = cx
            .call(async {
                mcp::market::option_quote(&session, &row.contract)
                    .await
                    .map_err(mcp_vendor_error)
            })
            .await?;
        let Some(q) = quoted.first() else {
            continue;
        };
        row.bid = px::from_json(&q["bid"]);
        row.ask = px::from_json(&q["ask"]);
        row.ts = q["ts_utc"]
            .as_i64()
            .and_then(|t| jiff::Timestamp::from_second(t).ok());
    }
    Ok(())
}

/// Why the poll publishes no `class` `product` under `windows`: an equity's
/// quotes and book outside the 24/5 day, an index's or option's quotes outside
/// the regular session; a coin's at every hour, and a future's never, the window's alone.
fn shut_in(class: InstrumentClass, product: DataProduct, windows: Windows) -> Option<String> {
    let (open, hours) = match class {
        InstrumentClass::Crypto | InstrumentClass::Future => return None,
        InstrumentClass::Equity => (windows.h24, "Sun 20:00 to Fri 20:00 ET"),
        _ => (windows.regular, "09:30 to 16:15 ET on trading days"),
    };
    let what = if product == DataProduct::Depth {
        "books"
    } else {
        "quotes"
    };
    (!open).then(|| format!("robinhood-agentic: {} {what} publish {hours}", class.wire()))
}

/// Why the poll publishes no `ask` now ([`shut_in`]).
fn shut(rh: &RobinhoodAgentic, ask: &TickAsk) -> Option<String> {
    let windows = *rh.poll().ok()?.windows().borrow();
    shut_in(ask.class, ask.product, windows)
}

/// The chain widget's target a live chain holds while it lives: its underlying on its expiry.
fn chain_target(window: Option<&Shared>, ask: &TickAsk) -> Option<crate::window::ChainHold> {
    let e = ask.expiry?;
    let expiry = chrono::NaiveDate::from_ymd_opt(
        e.year().into(),
        e.month().try_into().ok()?,
        e.day().try_into().ok()?,
    )?;
    Some(window?.hold_chain(&ask.asked, expiry))
}

/// The seated window stream, while the window option has run.
fn window_stream(rh: &RobinhoodAgentic) -> Option<Arc<WindowStream>> {
    rh.window.as_ref()?.stream()
}

/// The Legend window's hold of `ask`: an equity's, an index's, a pair's, an option's or a dated future's prints, each
/// once and in order, a dated future's quotes, a future's or a pair's book, an equity's live statistics, which hold the
/// chain widget on it while they live, a future's or an option's, an option's lapsed and refused unless its contract
/// comes into the chain's view within 10 s ([`Shared::viewed`]); the window's lapse ends the hold, which the plan
/// passes to others while it is not ready.
fn open_window(
    rh: &RobinhoodAgentic,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let window = window_stream(rh).ok_or_else(|| {
        VendorError::NoSource(format!(
            "Robinhood serves {} with Robinhood Legend on",
            ask.product.wire()
        ))
    })?;
    if matches!(ask.asked, Subject::Continuous { .. })
        && matches!(ask.product, DataProduct::Quotes | DataProduct::Trades)
    {
        // `NoContinuous` has the hub ask Robinhood alone for the contract, which it knows for chart 1's future only.
        front_of(rh, Some(&ask.asked)).map_err(VendorError::NoSource)?;
        return Err(VendorError::NoContinuous(format!(
            "Robinhood Legend streams a dated contract, not {}",
            ask.asked
        )));
    }
    let (mut rx, first) = match ask.product {
        DataProduct::Depth => window.hold_depth(&ask.asked).map(|rx| (rx, None)),
        DataProduct::Statistics => window.hold_statistics(&ask.asked),
        product => window.hold_ticks(&ask.asked, product).map(|rx| (rx, None)),
    }
    .map_err(|e| VendorError::NoSource(e.to_string()))?;
    let chain = (rh.window.as_deref())
        .filter(|_| ask.product == DataProduct::Statistics)
        .map(|shared| shared.hold_statistics(&ask.asked));
    let unviewed = (rh.window.clone())
        .filter(|_| (ask.class, ask.product) == (InstrumentClass::Option, DataProduct::Statistics));
    let item = ask.asked.clone();
    Ok(cx.spawn(async move {
        let _chain = chain;
        if let Some(shared) = unviewed
            && let Err(why) = shared.viewed(&window, &item).await
        {
            let _ = tx.send(TickEvent::Lapsed(why));
            return;
        }
        if let Some(first) = first {
            let _ = tx.send(first);
        }
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if tx.send(event).is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
        let why = (window.ended(&item))
            .unwrap_or_else(|| "Robinhood Legend stopped streaming this symbol".into());
        let _ = tx.send(TickEvent::Lapsed(why));
    }))
}

/// The UTC second of a tick's `ts_event` (ns).
fn second(ns: i64) -> i64 {
    ns.div_euclid(1_000_000_000)
}

/// `event`'s batch stating the window's `NTV` book as Nasdaq TotalView's (unconfirmed), its levels unstated.
fn ntv_scoped(event: TickEvent) -> TickEvent {
    let TickEvent::Batch(batch) = event else {
        return event;
    };
    let mut metadata = batch.schema().metadata().clone();
    metadata.insert(
        meta::SCOPE.to_string(),
        json!({"levels": null, "venues": ["XNAS"]}).to_string(),
    );
    let schema = Arc::new(batch.schema().as_ref().clone().with_metadata(metadata));
    TickEvent::Batch((batch.with_schema(schema)).expect("the batch's own fields"))
}

/// Equity, crypto, option and index quotes off the hub's one poll, each a
/// [`point_row`] pair sent when a vendor time moved, and an equity's book, each
/// a `depth_rows`-shaped frame when its `updated_at` moved; `Shut` at each
/// edge out of its window ([`shut_in`]); a refused login at subscribe is
/// `PlanRefused`, any other refusal or the poll's end the one `Lapsed`. An
/// equity's, an index's or a pair's quotes are the Legend window's rows while
/// it serves the symbol ([`WindowStream::serve`]), an option's while its
/// contract is in view, and the poll's otherwise, one hold across each switch,
/// an option's poll quote stamped in or before its last pushed one's second
/// dropped; an equity's book is the window's while it serves it
/// ([`WindowStream::serve_books`]), each frame stating its venue, and the poll's
/// otherwise, the same way. Trades, a future's quotes, a future's or a
/// pair's book and live statistics are the window's ([`open_window`]); a live chain is
/// [`live_chain::chain_live`]'s.
pub(crate) fn open_ticks(
    rh: &RobinhoodAgentic,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<tokio::task::AbortHandle, VendorError> {
    let product = match (ask.class, ask.product) {
        (
            InstrumentClass::Equity
            | InstrumentClass::Index
            | InstrumentClass::Crypto
            | InstrumentClass::Future
            | InstrumentClass::Option,
            DataProduct::Trades,
        )
        | (InstrumentClass::Future, DataProduct::Quotes)
        | (
            InstrumentClass::Equity | InstrumentClass::Future | InstrumentClass::Option,
            DataProduct::Statistics,
        )
        | (InstrumentClass::Future | InstrumentClass::Crypto, DataProduct::Depth) => {
            return open_window(rh, cx, ask, tx);
        }
        (InstrumentClass::Option, DataProduct::Chains) => {
            let (session, poller, window) = (rh.session(cx)?, rh.poll()?, window_stream(rh));
            let target = chain_target(rh.window.as_deref(), ask);
            let (ask, cx) = (ask.clone(), cx.clone());
            return Ok(cx.clone().spawn(async move {
                let _target = target;
                let held = (&poller, window.as_deref());
                let _ = tx.send(live_chain::chain_live(&session, held, &cx, &ask, &tx).await);
            }));
        }
        (
            InstrumentClass::Equity
            | InstrumentClass::Crypto
            | InstrumentClass::Option
            | InstrumentClass::Index,
            DataProduct::Quotes,
        )
        | (InstrumentClass::Equity, DataProduct::Depth) => ask.product,
        _ => return Err(VendorError::NoSource(ask.product.wire().to_string())),
    };
    let spelled = spell(&ask.asked)
        .ok_or_else(|| VendorError::NoSource(format!("robinhood quotes no {}", ask.asked)))?;
    let (poller, symbol, class) = (rh.poll()?, ask.asked.key(), ask.class);
    let depth = product == DataProduct::Depth;
    let windowed = window_stream(rh).and_then(|w| {
        let pushed = if depth {
            w.hold_depth(&ask.asked)
        } else {
            w.hold_ticks(&ask.asked, product)
        };
        Some((pushed.ok()?, w))
    });
    let item = ask.asked.clone();
    Ok(cx.spawn(async move {
        let (mut pushed, window) = windowed.unzip();
        // An option's newest pushed quote's vendor second.
        let mut pushed_s: Option<i64> = None;
        let served = |window: &Option<Arc<WindowStream>>| {
            (window.as_ref()).is_some_and(|w| {
                if depth {
                    w.serves_book(&item)
                } else {
                    w.serves(&item)
                }
            })
        };
        let held = match (product, class) {
            (DataProduct::Depth, _) => poller.subscribe_depth(&spelled).await,
            (_, InstrumentClass::Crypto) => poller.subscribe_crypto_quotes(&spelled).await,
            (_, InstrumentClass::Option) => poller.subscribe_option_quotes(&spelled).await,
            (_, InstrumentClass::Index) => poller.subscribe_index_quotes(&spelled).await,
            _ => poller.subscribe_quotes(&spelled).await,
        };
        let why = match held {
            // A refused login refuses this provider: learned and re-routed, not lapsed.
            Err(e @ taji_plugin::vendor::brokerage::BrokerageError::Auth(_)) => {
                let _ = tx.send(TickEvent::PlanRefused(e.to_string()));
                return;
            }
            Err(e) => e.to_string(),
            Ok(mut rows) => {
                // Shut at the subscribe is each hold's own to ask ([`shut`]).
                let mut windows = poller.windows();
                let mut was = shut_in(class, product, *windows.borrow_and_update());
                loop {
                    let row = tokio::select! {
                        row = rows.recv() => row,
                        event = async {
                            match pushed.as_mut() {
                                Some(rx) => rx.recv().await,
                                None => std::future::pending().await,
                            }
                        } => {
                            match event {
                                // A book frame while the window does not serve it is one the poll's replace.
                                Ok(_) if depth && !served(&window) => {}
                                Ok(event) => {
                                    if class == InstrumentClass::Option
                                        && let TickEvent::Quote(q) = &event
                                    {
                                        pushed_s = q.ts_event.map(second).max(pushed_s);
                                    }
                                    let event = if depth { ntv_scoped(event) } else { event };
                                    if tx.send(event).is_err() {
                                        return;
                                    }
                                }
                                // The window's stream was replaced: the poll alone, its rotation asking every symbol.
                                Err(broadcast::error::RecvError::Closed) => pushed = None,
                                Err(broadcast::error::RecvError::Lagged(_)) => {}
                            }
                            continue;
                        }
                        Ok(()) = windows.changed() => {
                            let now = shut_in(class, product, *windows.borrow_and_update());
                            if let (None, Some(why)) = (&was, &now)
                                && tx.send(TickEvent::Shut(why.clone())).is_err()
                            {
                                return;
                            }
                            was = now;
                            continue;
                        }
                    };
                    match row {
                        Ok(mut book) if depth && !served(&window) => {
                            book["symbol"] = symbol.as_str().into();
                            let now = taji_plugin::clock::now().as_second();
                            let rows = reference_rows::book_rows(&book, now);
                            if let Some(event) = ticks::batched(
                                "robinhood-agentic book",
                                reference::depth::to_batch(&rows),
                            ) && tx.send(event).is_err()
                            {
                                return;
                            }
                        }
                        // The window serves it: a quote the poll no longer asks is late, a book the window's replaces.
                        Ok(_) if served(&window) => {}
                        Ok(row) => {
                            let of = (symbol.as_str(), class, crate::provider());
                            let pair = point_row(of, &row, ticks::now_ns());
                            if let (Some(pushed), Some(quote)) = (pushed_s, &pair.0)
                                && quote.ts_event.is_some_and(|ns| second(ns) <= pushed)
                            {
                                continue;
                            }
                            for event in ticks::events(pair) {
                                if tx.send(event).is_err() {
                                    return;
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => {
                            break "the robinhood-agentic poll ended".to_string();
                        }
                    }
                }
            }
        };
        let _ = tx.send(TickEvent::Lapsed(why));
    }))
}

/// Why a live ask does not stream here: bars stream at 1m alone, a live chain is one expiry, and the
/// window refuses what its [`crate::window::refusals::REFUSALS`] holds a cause for.
fn refuses(product: DataProduct, ask: &taji_plugin::vendor::brokerage::Get) -> Option<String> {
    use taji_plugin::vendor::types::Timeframe;
    if product == DataProduct::Bars
        && let Some(tf) = ask.timeframe.filter(|&tf| tf != Timeframe::OneMinute)
    {
        return Some(format!("streams 1m bars alone, not {tf}"));
    }
    if product == DataProduct::Chains && !ask.words.contains_key("expiry") {
        return Some(live_chain::NO_EXPIRY.into());
    }
    crate::window::refusals::refuses(product, ask)
}

/// The span a `get/earnings` ask without `symbols` reads, `now` standing for an
/// end it names none of.
fn calendar_span(ask: &Unit, now: i64) -> (i64, i64) {
    (ask.from.unwrap_or(now), ask.to.unwrap_or(now))
}

/// The start dates of the 31-day windows, stepped 30 days off `from`'s New York
/// date, that cover `[from, to)`.
fn window_starts(from: i64, to: i64) -> Result<Vec<String>, McpError> {
    use jiff::ToSpan;
    let shape = |e: jiff::Error| McpError::Vendor(format!("earnings span: {e}"));
    let new_york = |at: i64| {
        jiff::Timestamp::from_second(at)
            .and_then(|at| at.in_tz("America/New_York"))
            .map(|at| at.date())
            .map_err(shape)
    };
    let mut start = new_york(from)?;
    let last = new_york(to - 1)?;
    let mut starts = Vec::new();
    while start <= last {
        starts.push(start.to_string());
        start = start.checked_add(30.days()).map_err(shape)?;
    }
    Ok(starts)
}

/// `get/earnings` without `symbols`: the market's calendar over `[from, to)`,
/// one `get_earnings_calendar` call per window ([`window_starts`]), each frame
/// kept for [`calendar_rows`].
async fn calendar_raw(session: &McpSession, from: i64, to: i64) -> Result<Raw, McpError> {
    let mut raw = market::raw_of(market::EARNINGS_FORMAT);
    for start in window_starts(from, to)? {
        let call = DataCall::EarningsCalendar(
            EarningsCalendar::new(Some(&start), Some(31), None, None).map_err(McpError::Vendor)?,
        );
        mcp::market::keep(session, &mut raw, call).await?;
    }
    Ok(raw)
}

/// The calendar's windows' `frames` as rows, each once and inside `[from, to)`. A
/// span with no reports is empty, not a refusal.
fn calendar_rows(frames: &[Value], from: i64, to: i64) -> Result<Vec<Value>, McpError> {
    let mut rows = Vec::<Value>::new();
    let mut seen = std::collections::HashSet::new();
    for frame in frames {
        let answer = earnings::decode_earnings(frame)?;
        for row in earnings_json(&answer) {
            let at = row["ts_utc"].as_i64().unwrap_or(i64::MIN);
            let key = (
                row["symbol"].as_str().map(str::to_string),
                row["year"].as_i64(),
                row["quarter"].as_i64(),
            );
            if (from..to).contains(&at) && seen.insert(key) {
                rows.push(row);
            }
        }
    }
    rows.sort_by_key(|row| row["ts_utc"].as_i64());
    Ok(rows)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod tests {
    use rust_decimal::Decimal;
    use taji_plugin::vendor::brokerage::read::Filled;
    use taji_robinhood_reads::chain::contract_row;
    use taji_robinhood_reads::quote_row;

    use super::reference_rows::*;
    use super::*;

    /// A future's live rows are the window's, which streams while the future trades: the poll's windows, shut on a
    /// Sunday evening, never shut them (seen live 2026-12-21 02:20Z: "future quotes publish 09:30 to 16:00 ET").
    #[test]
    fn the_polls_windows_never_shut_a_future() {
        let closed = Windows {
            h24: false,
            regular: false,
        };
        for product in [
            DataProduct::Quotes,
            DataProduct::Trades,
            DataProduct::Depth,
            DataProduct::Statistics,
        ] {
            assert_eq!(
                shut_in(InstrumentClass::Future, product, closed),
                None,
                "{product:?}"
            );
        }
        assert!(shut_in(InstrumentClass::Option, DataProduct::Quotes, closed).is_some());
    }

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    pub(crate) fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        plugin::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    /// `rows`, read by a path that leaves the `but` columns (no Legend body, or a list rather than a scan), fill
    /// what [`FACTS`] declares but those.
    pub(crate) fn holds_but<R: Filled>(
        class: InstrumentClass,
        product: DataProduct,
        rows: &[R],
        but: &[&str],
    ) {
        let declared: std::collections::BTreeSet<&str> = (FILLS.iter())
            .filter(|(c, p, _)| (*c, *p) == (class, product))
            .flat_map(|(.., columns)| columns.iter().copied())
            .filter(|column| !but.contains(column))
            .collect();
        let filled = rows.iter().flat_map(R::filled).collect();
        assert_eq!(declared, filled);
    }

    const CALLS: &[&str] = &["call_utc", "call_url", "report_time"];
    /// A scan's columns, which a popular list's rows leave.
    pub(crate) const SCAN: &[&str] = &["name", "last", "change", "change_pct", "volume"];
    const PAIR: &[&str] = &["market_cap", "high_52w", "low_52w", "description"];
    /// An equity's `instrument` columns off Legend's instruments body.
    const LEGEND_INSTRUMENT: &[&str] = &["marginable", "listed_date"];

    /// An equity's `get_equity_tradability` frame, then the instruments body Legend loaded with it riding as the last
    /// page, read as one `instrument` answer: the Legend row fills `marginable` (initial margin below 1) and
    /// `listed_date`; without it they stay null.
    #[test]
    fn instrument_bodies_fill_marginable_and_listed_date() {
        let frame = json!({"result": {"structuredContent": {"data": {"results": [
            {"symbol": "AAPL", "tradeable": true, "state": "active", "short_selling_tradability": "tradable",
                "fractional_tradability": "tradable"},
            {"symbol": "GME", "tradeable": true, "state": "active", "short_selling_tradability": "tradable",
                "fractional_tradability": "tradable"},
        ]}}}});
        let legend = json!({"next": null, "previous": null, "results": [
            {"id": "a", "symbol": "AAPL", "margin_initial_ratio": "0.5000", "list_date": "1990-01-02"},
            {"id": "g", "symbol": "GME", "margin_initial_ratio": "1.0000", "list_date": "2002-02-13"},
        ]});
        let ask = Unit {
            product: DataProduct::Instrument,
            class: InstrumentClass::Equity,
            asked: Some("equity:AAPL".parse().unwrap()),
            from: None,
            to: None,
            limit: None,
            words: std::collections::BTreeMap::new(),
            refresh: false,
        };
        let typed = |pages: &[Bytes]| {
            let body = parse(market::INSTRUMENT_FORMAT, pages, &ask, SEEN).unwrap();
            let raw = &(FACTS.inputs)(DataProduct::Instrument, &body)[0];
            match typed_rows(DataProduct::Instrument, raw, SEEN) {
                plugin::Rows::Instrument(rows) => rows,
                _ => Vec::new(),
            }
        };
        let page = |v: &Value| Bytes::from(v.to_string());
        let rows = typed(&[page(&frame), page(&legend)]);
        assert_eq!(
            rows.iter()
                .map(|r| (
                    r.symbol.as_str(),
                    r.marginable,
                    r.listed_date.map(|d| d.to_string())
                ))
                .collect::<Vec<_>>(),
            [
                ("AAPL", Some(true), Some("1990-01-02".to_string())),
                ("GME", Some(false), Some("2002-02-13".to_string()))
            ]
        );
        holds(InstrumentClass::Equity, DataProduct::Instrument, &rows);
        let rows = typed(&[page(&frame)]);
        holds_but(
            InstrumentClass::Equity,
            DataProduct::Instrument,
            &rows,
            LEGEND_INSTRUMENT,
        );
    }

    #[test]
    fn bars_intervals() {
        for class in [InstrumentClass::Crypto, InstrumentClass::Future] {
            assert_eq!(CAP.intervals_of(class), &Interval::ALL, "{class:?}");
        }
        assert_eq!(
            CAP.intervals_of(InstrumentClass::Equity),
            &Interval::FROM_MINUTE
        );
    }

    #[test]
    fn the_depth_of_every_class_states_no_scope() {
        use taji_plugin::vendor::BookScope;
        let none = BookScope {
            levels: None,
            venues: None,
        };
        assert_eq!(
            FACTS.book,
            &[
                (InstrumentClass::Equity, none),
                (InstrumentClass::Future, none),
                (InstrumentClass::Crypto, none),
            ]
        );
    }

    /// A chain contract joined to its quote as its row, and back off its
    /// batch.
    #[test]
    fn a_contract_row_round_trips_its_chain_batch() {
        let c = json!({"chain_symbol": "SPY", "expiration_date": "2026-12-18", "type": "put",
            "strike": "500.0000", "multiplier": "100.0000", "tradability": "tradable",
            "bid": "4.10", "ask": "4.25", "ts_utc": 1_790_000_000, "volume": 30,
            "open_interest": 900, "implied_volatility": "0.1820", "delta": "-0.3100"});
        let row = contract_row("SPY", &c).expect("a contract");
        assert_eq!(row.contract, "SPY261218P00500000");
        taji_trading::hub::fake::round_trips(&[row]);
    }

    /// A polled equity quote is the trade at its venue time and the book at
    /// the later of its bid and ask times; a crypto pair's has no trade.
    #[test]
    fn a_polled_quote_is_a_pair() {
        let equity = market::equity_quote_row(&json!({
            "symbol": "ZZA",
            "last_trade_price": "100",
            "venue_last_trade_time": "2026-09-15T14:00:00Z",
            "bid_price": "99.9",
            "venue_bid_time": "2026-09-15T14:00:01Z",
            "ask_price": "100.1",
            "venue_ask_time": "2026-09-15T14:00:00Z",
            "previous_close": "98.5",
            "previous_close_date": "2026-09-14",
            "state": "active",
        }))
        .expect("a row");
        let agentic = crate::provider();
        let pair = quote_row(("ZZA", InstrumentClass::Equity, agentic), &equity, 7);
        let (book, trade) = (pair.0.expect("a book"), pair.1.expect("a trade"));
        assert_eq!(
            (book.ts_init, book.provider, book.delayed, trade.delayed),
            (7, crate::provider(), None, None)
        );
        assert_eq!(
            (trade.price, trade.size, trade.ts_event),
            (100.into(), None, Some(1_789_480_800_000_000_000))
        );
        assert_eq!(
            [book.bid_price, book.ask_price, book.bid_size, book.ask_size],
            [
                Some(rust_decimal::Decimal::new(999, 1)),
                Some(rust_decimal::Decimal::new(1001, 1)),
                None,
                None
            ]
        );
        assert_eq!(book.ts_event, Some(1_789_480_801_000_000_000));
        let day = book.day.expect("its day");
        assert_eq!(
            (day.prev_close, day.change, day.change_pct),
            (Some(rust_decimal::Decimal::new(985, 1)), None, None)
        );

        let pair = market::crypto_quote_row(&json!({
            "symbol": "BTCUSD", "id": "x",
            "bid_price": "100000", "bid_time": "2026-09-15T14:00:01Z",
            "ask_price": "100100", "ask_time": "2026-09-15T14:00:00Z",
            "mark_price": "100050", "open_price": "84000",
            "updated_at": "2026-09-15T14:00:01Z",
        }))
        .expect("a row");
        let coin = quote_row(("BTC-USD", InstrumentClass::Crypto, agentic), &pair, 7);
        holds(
            InstrumentClass::Crypto,
            DataProduct::Quotes,
            std::slice::from_ref(&coin),
        );
        let (book, trade) = coin;
        assert_eq!(trade, None);
        let book = book.expect("a book");
        assert_eq!(book.ts_event, Some(1_789_480_801_000_000_000));
    }

    /// An option's previous close is its official one before the quote's own,
    /// and none where Robinhood interpolated it.
    #[test]
    fn an_options_previous_close_is_a_settled_one() {
        let of = (
            "SPY261218P00500000",
            InstrumentClass::Option,
            crate::provider(),
        );
        let prev_close = |close: Value| {
            let frame = json!({"results": [{"quote": {
                "instrument_id": "i-1", "updated_at": "2026-11-19T18:36:22Z",
                "bid_price": "4.10", "ask_price": "4.25", "previous_close_price": "4.00"},
                "close": close}]});
            let rows = market::decode_option_quotes(&frame).expect("a row");
            let quote = point_row(of, &rows[0], 7).0.expect("a book");
            quote.day.and_then(|day| day.prev_close)
        };
        let cents = |cents| Some(rust_decimal::Decimal::new(cents, 2));
        assert_eq!(prev_close(Value::Null), cents(400));
        assert_eq!(
            prev_close(json!({"price": "4.05", "date": "2026-11-18", "interpolated": false})),
            cents(405)
        );
        assert_eq!(
            prev_close(json!({"price": "4.05", "date": "2026-11-18", "interpolated": true})),
            None
        );
    }

    /// A pair's `statistics` is its `open_price`, named as Taji names the pair, stamped `updated_at`; a pair the tool
    /// states no open for has no row.
    #[test]
    fn a_pairs_statistics_is_its_open_off_get_crypto_quotes() {
        let frame = json!({"result": {"structuredContent": {"data": {"results": [{
            "symbol": "BTCUSD", "id": "x", "bid_price": "100000", "bid_time": "2026-09-15T14:00:01Z",
            "ask_price": "100100", "ask_time": "2026-09-15T14:00:00Z", "mark_price": "100050",
            "open_price": "84000", "updated_at": "2026-09-15T14:00:01Z"}]}}}});
        let quotes = market::decode_crypto_quotes(&frame, "BTC-USD").expect("a row");
        let body = json!({"rows": crypto_statistics(&quotes, "BTC/USD"), "vendor": [frame]});
        let raws = inputs(DataProduct::Statistics, &body);
        let plugin::Rows::Statistics(rows) = typed_rows(DataProduct::Statistics, &raws[0], SEEN)
        else {
            panic!("statistics rows");
        };
        assert_eq!(
            rows.iter()
                .map(|r| (r.symbol.as_str(), r.stat, r.price, r.ts_event))
                .collect::<Vec<_>>(),
            [(
                "BTC/USD",
                Some(reference::Stat::Open),
                Some(84000.into()),
                1_789_480_801_000_000_000
            )]
        );
        assert_eq!(rows[0].ts_init, SEEN * 1_000_000_000);
        holds(InstrumentClass::Crypto, DataProduct::Statistics, &rows);

        let mut unopened = quotes;
        unopened[0]["open"] = Value::Null;
        assert!(crypto_statistics(&unopened, "BTC/USD").is_empty());
    }

    /// A SPY row shaped as the vendor's at 2026-10-29 22:17Z, its figures made up: the
    /// regular last 100.00 at the 19:59:59Z close, `extended` the (price, time)
    /// of its extended last, if any.
    fn spy_trade(extended: Option<(&str, &str)>) -> taji_plugin::vendor::brokerage::TradeTick {
        let (price, at) =
            extended.map_or((Value::Null, Value::Null), |(p, a)| (p.into(), a.into()));
        let row = market::equity_quote_row(&json!({
            "symbol": "SPY",
            "last_trade_price": "100.00",
            "venue_last_trade_time": "2026-10-29T19:59:59Z",
            "last_non_reg_trade_price": price,
            "venue_last_non_reg_trade_time": at,
            "bid_price": "100.40",
            "venue_bid_time": "2026-10-29T22:17:29Z",
            "ask_price": "100.60",
            "venue_ask_time": "2026-10-29T22:17:29Z",
            "state": "active",
        }))
        .expect("a row");
        quote_row(("SPY", InstrumentClass::Equity, crate::provider()), &row, 7)
            .1
            .expect("a trade")
    }

    /// A newer extended last is the trade tick (Robinhood's rule).
    #[test]
    fn a_newer_extended_last_is_the_trade() {
        let trade = spy_trade(Some(("100.60", "2026-10-29T22:16:49Z")));
        assert_eq!(
            (trade.price, trade.ts_event),
            (
                rust_decimal::Decimal::new(10060, 2),
                Some(1_793_312_209_000_000_000)
            )
        );
    }

    /// An absent, older or equal-time extended last leaves the regular one.
    #[test]
    fn no_newer_extended_last_leaves_the_regular_trade() {
        for extended in [
            None,
            Some(("99.00", "2026-10-29T19:00:00Z")),
            Some(("99.00", "2026-10-29T19:59:59Z")),
        ] {
            let trade = spy_trade(extended);
            assert_eq!(
                (trade.price, trade.ts_event),
                (
                    rust_decimal::Decimal::new(10000, 2),
                    Some(1_793_303_999_000_000_000)
                )
            );
        }
    }

    /// A quote hold on Robinhood with its window seated: the poll's rows until the window serves the symbol, then
    /// the window's rows and no poll call for it, then the poll's again, with no lapse.
    #[tokio::test(start_paused = true)]
    async fn a_served_quote_is_the_windows_unpolled_and_returns_to_the_poll() {
        use crate::mcp::poll::tests::{quote_calls, quote_of, quoting};
        use taji_plugin::vendor::brokerage::QuoteTick;

        let launch = Arc::new(crate::window::stream::tests::Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::window::stream::tests::shared(&launch, dir.path());
        let (poll, fake) = quoting(
            |_| Ok(Vec::new()),
            |n| {
                vec![quote_of(
                    "AAPL",
                    &format!("2026-09-15T14:{:02}:{:02}Z", n / 60, n % 60),
                )]
            },
            true,
        );
        let window = Arc::new(WindowStream::window(shared.end()));
        window.rotates(&poll);
        shared.seat(&window);
        let rh = RobinhoodAgentic {
            polled: Some(poll),
            window: Some(shared),
            ..RobinhoodAgentic::default()
        };
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let aapl: Subject = "equity:AAPL".parse().unwrap();
        let ask = TickAsk {
            class: InstrumentClass::Equity,
            product: DataProduct::Quotes,
            asked: aapl.clone(),
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: std::collections::BTreeMap::new(),
            session: EquitySession::Regular,
        };
        let (tx, mut rx) = plugin::tick_channel(256);
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        let mut quotes = async |secs| {
            tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
            let mut bids = Vec::new();
            while let Ok(event) = rx.try_recv() {
                match event {
                    TickEvent::Quote(QuoteTick { bid_price, .. }) => bids.push(bid_price),
                    TickEvent::Trade(_) => {}
                    other => panic!("no lapse or shut: {other:?}"),
                }
            }
            bids
        };
        let poll_bid = Some(Decimal::new(999, 1));
        let window_bid = Some(Decimal::new(1901, 1));
        let polled = quotes(2).await;
        assert!(
            !polled.is_empty() && polled.iter().all(|b| *b == poll_bid),
            "{polled:?}"
        );

        let row = |bid: f64| json!({"askPrice": bid + 0.1, "askTime": 1_800_000_000_000_i64, "bidPrice": bid, "bidTime": 1_800_000_000_000_i64, "eventSymbol": "AAPL", "eventType": "Quote"});
        window.serve(["AAPL".to_string()].into());
        let asked = quote_calls(&fake).len();
        window.deliver_ticks(vec![row(190.1)]);
        assert_eq!(quotes(3).await, [window_bid], "the window's alone");
        assert!(
            quote_calls(&fake)[asked..]
                .iter()
                .all(|call| !call.contains(&"AAPL".to_string())),
            "the poll asks no served symbol"
        );

        window.serve(Default::default());
        window.deliver_ticks(vec![row(190.2)]);
        let back = quotes(2).await;
        assert!(
            !back.is_empty() && back.iter().all(|b| *b == poll_bid),
            "{back:?}"
        );
    }

    /// A trades hold is the window's prints; with no window it is no source, and the window's lapse ends it.
    #[tokio::test]
    async fn a_trades_hold_is_the_windows_prints_and_lapses_with_it() {
        let ask = TickAsk {
            class: InstrumentClass::Index,
            product: DataProduct::Trades,
            asked: "index:$SPX".parse().unwrap(),
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: std::collections::BTreeMap::new(),
            session: EquitySession::Regular,
        };
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let (tx, _rx) = plugin::tick_channel(16);
        assert!(matches!(
            open_ticks(&RobinhoodAgentic::default(), &cx, &ask, tx),
            Err(VendorError::NoSource(_))
        ));

        let launch = Arc::new(crate::window::stream::tests::Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::window::stream::tests::shared(&launch, dir.path());
        let window = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&window);
        let rh = RobinhoodAgentic::with_window(shared);
        let (tx, mut rx) = plugin::tick_channel(16);
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        window.deliver_ticks(vec![json!({"dayVolume": "NaN", "price": 6800.5, "time": 1_800_000_000_000_i64, "eventSymbol": "SPX", "eventType": "Trade"})]);
        let wait = std::time::Duration::from_secs(5);
        match tokio::time::timeout(wait, rx.recv())
            .await
            .unwrap()
            .unwrap()
        {
            TickEvent::Trade(t) => assert_eq!(
                (t.symbol.as_str(), t.price, t.class),
                ("$SPX", Decimal::new(68005, 1), InstrumentClass::Index)
            ),
            other => panic!("{other:?}"),
        }
        window.lapse();
        assert!(matches!(
            tokio::time::timeout(wait, rx.recv())
                .await
                .unwrap()
                .unwrap(),
            TickEvent::Lapsed(_)
        ));
    }

    pub(crate) fn tick_ask(class: InstrumentClass, product: DataProduct, item: &str) -> TickAsk {
        TickAsk {
            class,
            product,
            asked: item.parse().unwrap(),
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: std::collections::BTreeMap::new(),
            session: EquitySession::Regular,
        }
    }

    /// A window seated on its own stream, with no Chrome.
    fn seated_window() -> (Arc<Shared>, Arc<WindowStream>, tempfile::TempDir) {
        let launch = Arc::new(crate::window::stream::tests::Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::window::stream::tests::shared(&launch, dir.path());
        let window = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&window);
        (shared, window, dir)
    }

    /// A continuous future whose contract the window does not know passes to the next provider.
    #[tokio::test]
    async fn a_continuous_no_chart_shows_is_no_source() {
        let (shared, _window, _dir) = seated_window();
        let rh = RobinhoodAgentic::with_window(shared);
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        for product in [DataProduct::Quotes, DataProduct::Trades] {
            let ask = tick_ask(InstrumentClass::Future, product, "continuous:@MES");
            let (tx, _rx) = plugin::tick_channel(16);
            let held = open_ticks(&rh, &cx, &ask, tx);
            assert!(
                matches!(held, Err(VendorError::NoSource(_))),
                "{product:?}: {held:?}"
            );
        }
    }

    #[test]
    fn an_mcp_refusal_keeps_its_throttle_and_its_sign_in() {
        assert!(matches!(
            mcp_vendor_error(McpError::RateLimited("slow".into())),
            VendorError::RateLimited {
                retry_after_ms: 5_000
            }
        ));
        assert!(matches!(
            mcp_vendor_error(McpError::Auth("expired".into())),
            VendorError::SignIn(d) if d == "expired"
        ));
        assert!(matches!(
            mcp_vendor_error(McpError::Vendor("no".into())),
            VendorError::Vendor(d) if d == "vendor: no"
        ));
    }

    #[test]
    fn option_polls_run_until_a_quarter_past_the_close() {
        let at = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
        // 2026-12-21 is a Monday, EST (UTC-5): 16:00 ET is 21:00Z.
        assert!(in_option_session(at("2026-12-21T20:59:00Z")));
        assert!(in_option_session(at("2026-12-21T21:05:00Z")));
        assert!(in_option_session(at("2026-12-21T21:15:00Z")));
        assert!(!in_option_session(at("2026-12-21T21:16:00Z")));
        assert!(!in_option_session(at("2026-12-20T17:00:00Z")), "a Sunday");
        // 2026-11-27, the day after Thanksgiving, closes at 13:00 ET (18:00Z).
        assert!(in_option_session(at("2026-11-27T18:15:00Z")));
        assert!(!in_option_session(at("2026-11-27T18:16:00Z")));
    }

    /// `symbol`'s `NTV` book, as the page's `Order` rows: one bid at `bid`, one ask, the snapshot whole.
    fn ntv(symbol: &str, bid: f64) -> Vec<Value> {
        let order = |index: i64, flags: u64, side: &str, price: f64| json!({"eventType": "Order", "eventSymbol": symbol, "eventFlags": flags, "index": index, "orderSide": side, "price": price, "size": 5.0, "source": "NTV", "time": 1_800_000_000_000_i64 + index, "sequence": 0});
        vec![
            order(1, 0x04, "BUY", bid),
            order(2, 0x08, "SELL", bid + 0.5),
        ]
    }

    /// An equity's book hold on Robinhood with its window seated: the window's frames, scoped to one venue, while
    /// the page subscribes its `Order` rows, the poll asking no book of it, the poll's unscoped otherwise, and the
    /// window's again, with no lapse.
    #[tokio::test(start_paused = true)]
    async fn an_equity_book_is_the_windows_while_subscribed_and_the_polls_otherwise() {
        use crate::mcp::poll::tests::book_calls;
        let (poll, fake) = crate::mcp::poll::tests::poller(|_| Ok(Vec::new()), true);
        let (shared, window, _dir) = seated_window();
        window.rotates(&poll);
        let rh = RobinhoodAgentic {
            polled: Some(poll),
            window: Some(shared),
            ..RobinhoodAgentic::default()
        };
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let ask = tick_ask(InstrumentClass::Equity, DataProduct::Depth, "equity:AAPL");
        let (tx, mut rx) = plugin::tick_channel(256);
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        let mut scopes = async |secs| {
            tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
            let mut scopes = Vec::new();
            while let Ok(event) = rx.try_recv() {
                match event {
                    TickEvent::Batch(batch) => {
                        scopes.push(batch.schema().metadata().get(meta::SCOPE).cloned());
                    }
                    other => panic!("no lapse or shut: {other:?}"),
                }
            }
            scopes
        };
        let xnas = Some(json!({"levels": null, "venues": ["XNAS"]}).to_string());

        window.serve_books(["AAPL".to_string()].into());
        window.deliver_book(&ntv("AAPL", 100.0));
        assert_eq!(
            scopes(3).await,
            std::slice::from_ref(&xnas),
            "the window's alone"
        );
        assert_eq!(book_calls(&fake).len(), 1, "the subscribe's check alone");

        window.serve_books(Default::default());
        window.deliver_book(&ntv("AAPL", 101.0));
        let polled = scopes(3).await;
        assert!(
            !polled.is_empty() && polled.iter().all(Option::is_none),
            "the poll's alone: {polled:?}"
        );

        window.serve_books(["AAPL".to_string()].into());
        let asked = book_calls(&fake).len();
        window.deliver_book(&ntv("AAPL", 102.0));
        assert_eq!(scopes(3).await, [xnas], "the window's again");
        assert_eq!(book_calls(&fake).len(), asked, "no book asked of the poll");
    }

    /// A hub ask for an option's trades routes to the window while it is ready, 70 contracts a class, and is the
    /// window's hold of the contract's prints as dxLink spells it.
    #[tokio::test]
    async fn an_option_trades_ask_reaches_the_windows_hold() {
        let (option, trades) = (InstrumentClass::Option, DataProduct::Trades);
        assert!(READS.contains(&(option, trades, Span::Live)));
        let granted = |ready| plan(ready)[&option].as_ref().unwrap().products[&trades];
        assert_eq!(
            (granted(true), granted(false)),
            (Access::Realtime, Access::Refused)
        );
        assert!(FACTS.class_capacity.contains(&(option, trades, 70)));

        let (shared, window, _dir) = seated_window();
        let rh = RobinhoodAgentic::with_window(shared);
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let ask = tick_ask(option, trades, "option:SPY261224C00500000");
        let (tx, mut rx) = plugin::tick_channel(16);
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        window.deliver_ticks(vec![
            json!({"eventType": "Trade", "eventSymbol": ".SPY261224C500",
            "price": 4.1, "time": 1_800_000_000_000_i64}),
        ]);
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let TickEvent::Trade(print) = event else {
            panic!("{event:?}");
        };
        assert_eq!(
            (print.symbol.as_str(), print.class, print.size),
            ("SPY261224C00500000", option, None)
        );
    }

    /// A hub ask for an equity's live statistics routes to the window while it is ready, one underlying at a time, is
    /// the window's hold of the underlying's rows, and holds the chain widget on it while it lives; an index's is not
    /// read, as Legend's chain takes equities alone.
    #[tokio::test]
    async fn an_equity_statistics_ask_reaches_the_windows_hold_and_holds_the_chain() {
        let (equity, statistics) = (InstrumentClass::Equity, DataProduct::Statistics);
        assert!(READS.contains(&(equity, statistics, Span::Live)));
        assert!(!READS.contains(&(InstrumentClass::Index, statistics, Span::Live)));
        let granted = |ready| plan(ready)[&equity].as_ref().unwrap().products[&statistics];
        assert_eq!(
            (granted(true), granted(false)),
            (Access::Realtime, Access::Refused)
        );
        assert!(FACTS.class_capacity.contains(&(equity, statistics, 1)));

        let (shared, window, _dir) = seated_window();
        let rh = RobinhoodAgentic::with_window(shared.clone());
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let ask = tick_ask(equity, statistics, "equity:SPY");
        let (tx, mut rx) = plugin::tick_channel(16);
        let held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        assert_eq!(shared.statistics_wanted(), ["SPY"]);
        window.deliver_ticks(vec![
            json!({"volatility": 0.22, "time": 1_800_000_000_000_i64, "eventSymbol": "SPY", "eventType": "Underlying"}),
        ]);
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let TickEvent::Batch(batch) = event else {
            panic!("{event:?}");
        };
        assert_eq!(batch.num_rows(), 1);
        held.abort();
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(
            shared.statistics_wanted().is_empty(),
            "the hold's end lets the chain go"
        );
    }

    /// A future's and an option's live statistics are the window's `Summary` rows: granted while it is ready, chart 1's
    /// one main and the chain's contracts, live alone (so no `now_only` row), and a hub ask opens the window's hold
    /// with no chain want.
    #[tokio::test]
    async fn a_futures_and_an_options_summary_reach_the_windows_hold() {
        let statistics = DataProduct::Statistics;
        for (class, capacity) in [(InstrumentClass::Future, 1), (InstrumentClass::Option, 70)] {
            assert!(
                READS.contains(&(class, statistics, Span::Live)),
                "{class:?}"
            );
            assert!(
                !READS.contains(&(class, statistics, Span::History)),
                "{class:?}"
            );
            assert!(!FACTS.now_only.contains(&(class, statistics)), "{class:?}");
            let granted = |ready| plan(ready)[&class].as_ref().unwrap().products[&statistics];
            assert_eq!(
                (granted(true), granted(false)),
                (Access::Realtime, Access::Refused)
            );
            assert!(
                FACTS
                    .class_capacity
                    .contains(&(class, statistics, capacity))
            );
        }

        let (shared, window, _dir) = seated_window();
        let rh = RobinhoodAgentic::with_window(shared.clone());
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let ask = tick_ask(InstrumentClass::Future, statistics, "future:MESH27");
        let (tx, mut rx) = plugin::tick_channel(16);
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        assert!(shared.statistics_wanted().is_empty(), "no chain want");
        window.deliver_ticks(vec![
            json!({"dayOpenPrice": 5.0, "openInterest": 3400.0, "eventSymbol": "/MESH27", "eventType": "Summary"}),
        ]);
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let TickEvent::Batch(batch) = event else {
            panic!("{event:?}");
        };
        assert_eq!(batch.num_rows(), 2);
    }

    /// An equity statistics ask names `kind` `iv` or `fee_rate`, or none for both; another kind is refused.
    #[tokio::test]
    async fn an_equity_statistics_kind_is_iv_or_fee_rate() {
        assert!(WORDS.contains(&(DataProduct::Statistics, Span::History, "kind")));
        let ask = Unit {
            product: DataProduct::Statistics,
            class: InstrumentClass::Equity,
            asked: Some(Subject::of_row(InstrumentClass::Equity, "AAPL").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: [("kind".to_string(), "hv".to_string())].into(),
            refresh: false,
        };
        let refused = equity_statistics(&RobinhoodAgentic::default(), &ask, 0).await;
        assert!(
            matches!(&refused, Err(VendorError::NoSource(why)) if why.contains("iv and fee_rate, not hv")),
            "{refused:?}"
        );
    }

    /// A `fee_rate` ask with a past end is refused, not answered with no rows the hub would store as covered; an
    /// open-ended wire ask (`to >= now`, as `open_end(now)` sets when `to` is omitted) reaches `fee_rate`.
    #[tokio::test]
    async fn a_fee_rate_ask_with_an_end_is_refused() {
        let now = 1_800_003_600;
        let past = Unit {
            product: DataProduct::Statistics,
            class: InstrumentClass::Equity,
            asked: Some(Subject::of_row(InstrumentClass::Equity, "AAPL").unwrap()),
            from: None,
            to: Some(now - 3600),
            limit: None,
            words: [("kind".to_string(), "fee_rate".to_string())].into(),
            refresh: false,
        };
        let refused = equity_statistics(&RobinhoodAgentic::default(), &past, now).await;
        assert!(
            matches!(&refused, Err(VendorError::NoSource(why)) if why == FEE_NOW),
            "{refused:?}"
        );
        let open = Unit {
            to: Some(now + 1),
            ..past
        };
        let reached = equity_statistics(&RobinhoodAgentic::default(), &open, now).await;
        assert!(
            matches!(&reached, Err(VendorError::NoSource(why)) if why != FEE_NOW),
            "open-ended ask must reach fee_rate (window off), not FEE_NOW: {reached:?}"
        );
    }

    /// `front_match` accepts both the continuous front (`continuous:@MES`) and its dated front contract
    /// (`future:MESH27`, which `get/details` requires since `details` takes no `continuous:`), while refusing back
    /// months (`future:MESM27`).
    #[test]
    fn front_match_accepts_dated_front_contract_and_refuses_back_months() {
        let mes = || Front {
            contract: "/MESH27".into(),
            exchange: Some("XCME".into()),
            until: None,
            sessions: Some("23:00-22:00".into()),
        };
        let lookup = |root: &str| (root == "/MES").then(mes);
        let cont: Subject = "continuous:@MES".parse().unwrap();
        let front: Subject = "future:MESH27".parse().unwrap();
        let back: Subject = "future:MESM27".parse().unwrap();
        assert_eq!(
            front_match(Some(&cont), lookup).unwrap().1.contract,
            "/MESH27"
        );
        assert_eq!(
            front_match(Some(&front), lookup).unwrap().1.contract,
            "/MESH27"
        );
        assert!(front_match(Some(&back), lookup).is_err());
    }

    /// A live chain holds the chain widget's target, its underlying on its expiry, while it lives.
    #[test]
    fn a_live_chain_holds_the_chain_widgets_target_while_it_lives() {
        let (shared, _window, _dir) = seated_window();
        let mut ask = tick_ask(InstrumentClass::Option, DataProduct::Chains, "equity:SPY");
        assert!(
            chain_target(Some(&shared), &ask).is_none(),
            "no expiry, no target"
        );
        ask.expiry = Some(jiff::civil::date(2026, 12, 24));
        let held = chain_target(Some(&shared), &ask).expect("held");
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        assert_eq!(shared.chains_wanted(), [("SPY".to_string(), day)]);
        drop(held);
        assert!(shared.chains_wanted().is_empty());
    }

    /// An option quote hold on Robinhood with its window seated: the window's rows while the contract is in view, the
    /// poll's once its rows stop for 30 s, a poll row stamped in or before the last push's second dropped, and no lapse.
    #[tokio::test(start_paused = true)]
    async fn an_option_quote_is_the_windows_in_view_and_the_polls_out_of_it() {
        use std::time::Duration;

        use crate::mcp::poll::tests::{OPTION, OPTION_ID, answer_options, option_quote_calls};

        const T: i64 = 1_800_000_000;
        let (poll, fake) = crate::mcp::poll::tests::poller(|_| Ok(Vec::new()), true);
        let (shared, window, _dir) = seated_window();
        window.rotates(&poll);
        let rh = RobinhoodAgentic {
            polled: Some(poll),
            window: Some(shared),
            ..RobinhoodAgentic::default()
        };
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let ask = tick_ask(
            InstrumentClass::Option,
            DataProduct::Quotes,
            &format!("option:{OPTION}"),
        );
        let (tx, mut rx) = plugin::tick_channel(256);
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        let polled = |at: i64, bid: f64| json!({"instrument_id": OPTION_ID, "symbol": "ZZA", "bid": bid, "ask": 1.5, "ts_utc": at});
        let mut bids = async |secs| {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            let mut bids = Vec::new();
            while let Ok(event) = rx.try_recv() {
                match event {
                    TickEvent::Quote(q) => bids.push(q.bid_price.unwrap().to_string()),
                    other => panic!("no lapse or shut: {other:?}"),
                }
            }
            bids
        };

        answer_options(&fake, vec![polled(T, 1.2)]);
        assert_eq!(bids(2).await, ["1.2"], "the poll's");
        window.deliver_ticks(vec![
            json!({"eventType": "Quote", "eventSymbol": ".ZZA260116C12.5",
            "bidPrice": 1.3, "askPrice": 1.5, "bidTime": (T + 10) * 1_000}),
        ]);
        let asked = option_quote_calls(&fake).len();
        answer_options(&fake, vec![polled(T + 5, 1.25)]);
        assert_eq!(bids(2).await, ["1.3"], "the window's in view");
        assert_eq!(option_quote_calls(&fake).len(), asked, "none asked in view");

        tokio::time::sleep(Duration::from_secs(31)).await;
        window.sweep();
        assert_eq!(bids(2).await, Vec::<String>::new(), "older than the push");
        answer_options(&fake, vec![polled(T + 10, 1.35)]);
        assert_eq!(bids(2).await, Vec::<String>::new(), "the push's second");
        answer_options(&fake, vec![polled(T + 20, 1.4)]);
        assert_eq!(bids(2).await, ["1.4"], "the poll's again");
    }

    /// An option's statistics hold waits up to 10 s for its contract to come into the chain's view: one that does not
    /// lapses, refused first, so the re-ask passes Robinhood over until it comes into view; one in view is served.
    #[tokio::test(start_paused = true)]
    async fn an_option_statistics_hold_out_of_the_chains_view_is_refused_after_10_s() {
        use std::time::Duration;

        use crate::mcp::poll::tests::OPTION;

        let launch = Arc::new(crate::window::stream::tests::Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let (shared, refusals) = crate::window::stream::tests::shared_refusing(&launch, dir.path());
        let target = crate::window::refusals::ChainTarget {
            underlying: "ZZA".into(),
            expiry: chrono::NaiveDate::from_ymd_opt(2026, 1, 16),
        };
        refusals.chain(Some(target), true, Default::default());
        let window = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&window);
        let rh = RobinhoodAgentic::with_window(shared);
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        let ask = tick_ask(
            InstrumentClass::Option,
            DataProduct::Statistics,
            &format!("option:{OPTION}"),
        );
        let (tx, mut rx) = plugin::tick_channel(16);
        let asked = tokio::time::Instant::now();
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        let end = tokio::time::timeout(Duration::from_secs(11), rx.recv())
            .await
            .expect("never an open hold that sends nothing")
            .unwrap();
        let unviewed = crate::window::refusals::UNVIEWED;
        assert!(
            matches!(&end, TickEvent::Lapsed(why) if why == unviewed),
            "{end:?}"
        );
        assert!(asked.elapsed() >= Duration::from_secs(10));
        let contract = ".ZZA260116C12.5";
        let why = || refusals.why(DataProduct::Statistics, contract);
        assert_eq!(why().as_deref(), Some(unviewed), "the re-ask passes over");

        window.deliver_ticks(vec![
            json!({"eventType": "Quote", "eventSymbol": contract, "bidPrice": 1.3, "askPrice": 1.5}),
        ]);
        refusals.viewed(&window.in_view());
        assert_eq!(why(), None, "in view");
        let (tx, mut rx) = plugin::tick_channel(16);
        let _held = open_ticks(&rh, &cx, &ask, tx).expect("opened");
        tokio::time::sleep(Duration::from_millis(200)).await;
        window.deliver_ticks(vec![json!({"dayOpenPrice": 1.2, "dayHighPrice": 1.6, "dayLowPrice": 1.1, "openInterest": 340.0, "eventSymbol": contract, "eventType": "Summary"})]);
        let served = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(served, TickEvent::Batch(_)), "{served:?}");
    }

    fn deep_row(symbol: &str, ms: i64, flags: u64, close: f64) -> Value {
        json!({"close": close, "eventFlags": flags, "eventSymbol": format!("{symbol}{{=m,a=m}}"), "eventType": "Candle", "eventTime": 0, "high": close, "low": close, "open": close, "time": ms, "volume": 100.0, "sequence": 0})
    }

    fn mes() -> Subject {
        "continuous:@MES".parse().unwrap()
    }

    /// A history ask for `/MES`, which the chart does not carry, steers the chart, is answered from the deep store
    /// once its snapshot ends, and the live hold that follows within 60 s finds it carried with no second steer.
    #[tokio::test(start_paused = true)]
    async fn a_history_ask_steers_and_the_live_hold_after_finds_it_carried() {
        use std::time::Duration;

        use taji_plugin::vendor::types::Timeframe;
        use tokio::time::sleep;

        use crate::window::chart::{Chart, Steer};

        let (shared, window, _dir) = seated_window();
        crate::window::stream::tests::signed_in(&shared, true);
        let rh = RobinhoodAgentic::with_window(shared);
        let (bars, _host) = bars_client(&rh);
        let mut chart = Chart::default();
        let mut steers = Vec::new();

        let (answer, ()) = tokio::join!(
            bars.get_bars_session(
                &mes(),
                Timeframe::OneMinute,
                0,
                600,
                Adjustment::SplitSpinoff,
                EquitySession::H24,
            ),
            async {
                sleep(Duration::from_secs(1)).await;
                steers.extend(chart.want(&window.chart_holds(), 1_000));
                window.load(&[
                    deep_row("/MES", 60_000, 0x04, 5.0),
                    deep_row("/MES", 120_000, 0x08, 6.0),
                ]);
            }
        );
        assert_eq!(answer.expect("answered").len(), 2, "the deep store's");
        assert_eq!(steers, [Steer::Main("/MES".into())], "the ask steers");

        sleep(Duration::from_secs(30)).await;
        let item = mes();
        let mut live = (window
            .subscribe_bars(&item, Timeframe::OneMinute, None)
            .await)
            .unwrap();
        steers.extend(chart.want(&window.chart_holds(), 31_000));
        sleep(Duration::from_secs(60)).await;
        steers.extend(chart.want(&window.chart_holds(), 91_000));
        assert_eq!(steers, [Steer::Main("/MES".into())], "no second steer");
        assert_eq!(chart.main(), Some("/MES"));
        window.deliver(vec![deep_row("/MES", 180_000, 0, 7.0)]);
        assert!(live.try_recv().is_ok(), "the live hold streams");

        drop(live);
        assert!(
            window.chart_holds().bars.is_empty(),
            "the need lapses 60 s after its answer"
        );
    }

    /// A history ask the chart does not load in time is refused with the chart's cause and its need lapses; one
    /// past the class's capacity is refused at once.
    #[tokio::test(start_paused = true)]
    async fn a_history_ask_unanswered_in_time_is_refused_with_the_charts_cause() {
        use std::time::Duration;

        use taji_plugin::vendor::types::Timeframe;
        use tokio::time::Instant;

        use crate::window::chart::{Chart, ChartHolds};

        let launch = Arc::new(crate::window::stream::tests::Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let (shared, refusals) = crate::window::stream::tests::shared_refusing(&launch, dir.path());
        let window = Arc::new(WindowStream::window(shared.end()));
        shared.seat(&window);
        crate::window::stream::tests::signed_in(&shared, true);
        let rh = RobinhoodAgentic::with_window(shared);
        let (bars, _host) = bars_client(&rh);
        let refusal = async || {
            let e = (bars
                .get_bars_session(
                    &mes(),
                    Timeframe::OneMinute,
                    0,
                    600,
                    Adjustment::SplitSpinoff,
                    EquitySession::H24,
                )
                .await)
                .expect_err("refused");
            Source::error(&rh, &mes(), e)
        };

        let mut chart = Chart::default();
        let mut holds = ChartHolds::default();
        holds.future_quotes.insert("/MNQ".into());
        chart.want(&holds, 0);
        for i in 1..=9 {
            holds.bars.insert(format!("/C{i}"));
            chart.want(&holds, 1_000);
        }
        refusals.chart(chart.refused());
        let cause = "Robinhood Legend's chart is showing /MNQ for another pane";

        let asked = Instant::now();
        let refused = refusal().await;
        assert!(
            matches!(&refused, VendorError::NoSource(why) if why == cause),
            "{refused:?}"
        );
        assert_eq!(asked.elapsed(), crate::window::stream::HISTORY_WAIT);
        assert!(window.chart_holds().bars.is_empty(), "its need lapses");

        let mnq = "continuous:@MNQ".parse().unwrap();
        let _live = (window
            .subscribe_bars(&mnq, Timeframe::OneMinute, None)
            .await)
            .unwrap();
        let until = Instant::now() + Duration::from_secs(3_600);
        let capacity = 5 * CHARTS;
        let others: Vec<String> = (1..capacity).map(|i| format!("/F{i}")).collect();
        for other in &others {
            assert!(
                window.need(other, Interval::OneMinute, until, capacity),
                "{other} fits under {capacity}"
            );
        }
        let asked = Instant::now();
        let refused = refusal().await;
        assert!(
            matches!(&refused, VendorError::NoSource(why) if why == cause),
            "{refused:?}"
        );
        assert_eq!(asked.elapsed(), Duration::ZERO, "past capacity, at once");
        let held: std::collections::BTreeSet<String> =
            std::iter::once("/MNQ".to_string()).chain(others).collect();
        assert_eq!(window.chart_holds().bars, held);
    }

    /// A host whose Robinhood login is linked and stored, the door the hub builds a source's history client through.
    struct Linked(Arc<taji_plugin::vendor::Gate>);

    impl taji_plugin::vendor::Host for Linked {
        fn gate(&self, _: &str) -> Result<Arc<taji_plugin::vendor::Gate>, VendorError> {
            Ok(self.0.clone())
        }
        fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
            None
        }
        fn seat_grants(&self, _: &str, _: Plan) {}
        fn forget_grants(&self, _: &str) {}
        fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
            None
        }
        fn lapse(&self, _: &str, _: &str) {}
        fn keep_warm(&self, _: &str, _: std::time::Duration, _: taji_plugin::vendor::Warm) {}
        fn login(
            &self,
            _: &str,
            _: Option<Env>,
        ) -> Option<taji_plugin::vendor::brokerage::egress::Login> {
            Some(crate::mcp::session::tests::login())
        }
        fn stored(&self, _: &str) -> Result<(), VendorError> {
            Ok(())
        }
    }

    /// `rh`'s bars client as the hub builds it (`Hub::bars_client`), on a linked login.
    pub(crate) fn bars_client(
        rh: &RobinhoodAgentic,
    ) -> (Arc<dyn HistoricalData>, Arc<dyn plugin::Host>) {
        let host: Arc<dyn plugin::Host> = Arc::new(Linked(Arc::new(plugin::Gate::new(8))));
        let cx = Cx::hub(
            Arc::downgrade(&host),
            tokio::runtime::Handle::current(),
            FACTS.id,
        );
        (Source::history(rh, &cx).expect("a bars client"), host)
    }

    /// The hub's bars history of a pair or a future the window's chart carries is the window's deep series in its
    /// range, read as `Hub::many_on` reads the client `Source::history` hands it (`Hub::bars_client`): no raw answer,
    /// then `get_bars_session`; one it carries no whole series of is refused once its wait ends, at another interval
    /// too; an equity's is MCP's.
    #[tokio::test(start_paused = true)]
    async fn the_hubs_bars_history_of_a_carried_future_is_the_windows() {
        use taji_plugin::vendor::types::Timeframe::{FiveMinute, OneMinute};

        let (shared, window, _dir) = seated_window();
        crate::window::stream::tests::signed_in(&shared, true);
        let rh = RobinhoodAgentic::with_window(shared);
        let (bars, _host) = bars_client(&rh);
        let (pair, mes): (Subject, Subject) = ("crypto:BTC/USD".parse().unwrap(), mes());
        let (adjustment, h24) = (Adjustment::SplitSpinoff, EquitySession::H24);
        let raw =
            |item, timeframe| bars.get_bars_session_raw(item, timeframe, 0, 600, adjustment, h24);
        let session =
            |item, from, to| bars.get_bars_session(item, OneMinute, from, to, adjustment, h24);
        let times = |got: Result<Vec<OHLCV>, BrokerageError>| -> Vec<i64> {
            got.expect("the window's").iter().map(|b| b.time).collect()
        };

        assert!(
            raw(&pair, OneMinute).is_none(),
            "no tool's frame: the hub asks get_bars_session"
        );
        assert!(
            raw(&mes, OneMinute).is_none(),
            "no tool's frame: the hub asks get_bars_session"
        );
        let none = session(&pair, 0, 600).await.unwrap_err();
        assert!(
            matches!(Source::error(&rh, &pair, none), VendorError::NoSource(_)),
            "none carried"
        );
        window.load(&[deep_row("BTC/USD:CXBITS", 60_000, 0x04, 1.0)]);
        assert!(session(&pair, 0, 600).await.is_err(), "half a snapshot");
        window.load(&[
            deep_row("BTC/USD:CXBITS", 120_000, 0, 2.0),
            deep_row("BTC/USD:CXBITS", 180_000, 0x08, 3.0),
        ]);
        window.load(&[
            deep_row("/MES", 60_000, 0x04, 5.0),
            deep_row("/MES", 120_000, 0x08, 6.0),
        ]);

        assert_eq!(times(session(&pair, 100, 180).await), [120]);
        assert_eq!(times(session(&mes, 0, 600).await), [60, 120]);
        assert!(raw(&pair, FiveMinute).is_none(), "another interval too");
        let five = (bars
            .get_bars_session(&pair, FiveMinute, 0, 600, adjustment, h24)
            .await)
            .expect_err("none carried at 5m");
        assert!(
            matches!(Source::error(&rh, &pair, five), VendorError::NoSource(_)),
            "another interval is the window's too, none carried"
        );
        let aapl: Subject = "equity:AAPL".parse().unwrap();
        assert!(raw(&aapl, OneMinute).is_some(), "an equity's is MCP's");
    }

    /// A pair's statistics are its quote's open as it stands; an equity's `iv` is the window's history (a day each).
    #[test]
    fn a_pairs_statistics_are_now_only_and_an_equitys_are_not() {
        use InstrumentClass::{Crypto, Equity};
        let now_only = |class| FACTS.now_only.contains(&(class, DataProduct::Statistics));
        assert!(now_only(Crypto));
        assert!(!now_only(Equity));
    }

    /// The hub's batch read (`Hub::many_on`'s `get_bars_many_raw`) of a pair beside an equity leaves the pair out, so
    /// the hub reads it alone, through the window; so it does at 1s, an interval the tool has no word for.
    #[tokio::test]
    async fn a_batch_leaves_a_pair_out_for_the_hub_to_read_alone() {
        use crate::mcp::session::tests::{mount_grant, mount_handshake, session_at};

        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        let data = json!({"data": {"results": [{"symbol": "AAPL", "interval": "minute", "bounds": "regular",
            "bars": [{"begins_at": "2026-09-25T14:00:00Z", "open_price": "10.00", "high_price": "10.50",
            "low_price": "9.90", "close_price": "10.25", "volume": 300, "session": "reg",
            "interpolated": false}]}]}});
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/mcp/trading"))
            .and(wiremock::matchers::body_partial_json(
                json!({"method": "tools/call"}),
            ))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({
                "jsonrpc": "2.0", "id": 1, "result": {"structuredContent": data}})))
            .mount(&server)
            .await;
        let (shared, _window, _dir) = seated_window();
        let bars = bars::WindowBars {
            mcp: crate::mcp::history::RhAgenticBars::new(Arc::new(session_at(&server))),
            window: Some(shared),
        };
        let items: [Subject; 2] = [
            "crypto:BTC/USD".parse().unwrap(),
            "equity:AAPL".parse().unwrap(),
        ];
        let (from, to) = (1_790_344_800, 1_790_348_400);
        let one = taji_plugin::vendor::types::Timeframe::OneMinute;
        let many = (bars.get_bars_many_raw(&items, one, from, to, Adjustment::SplitSpinoff))
            .expect("a batch wire")
            .await
            .expect("answered");
        let answered: Vec<usize> = many.iter().map(|(i, _)| *i).collect();
        assert_eq!(answered, [1], "the equity alone; the pair is read alone");
        let second = taji_plugin::vendor::types::Timeframe::OneSecond;
        let many =
            (bars.get_bars_many_raw(&items[..1], second, from, to, Adjustment::SplitSpinoff))
                .expect("a batch wire")
                .await;
        assert!(
            matches!(&many, Ok(many) if many.is_empty()),
            "{:?}",
            many.err()
        );
    }

    /// A page is 25 rows, so the member asked for goes out with the symbol: kept
    /// after the fact, a page of others would read as none.
    #[test]
    fn a_politician_is_asked_for_by_last_name_beside_the_symbol() {
        let arguments = |politician: Option<&str>| {
            let call = politician_trades("NVDA", politician).expect("a call");
            DataCall::PoliticianTrades(call).arguments()
        };
        assert_eq!(arguments(None), json!({"equity_symbol": "NVDA"}));
        assert_eq!(
            arguments(Some("nancy pelosi")),
            json!({"equity_symbol": "NVDA", "politician_name": "pelosi"})
        );
    }

    /// A down window's refusal of an uncarried future's bars history is at once, needs nothing, and reaches the hub as
    /// no source, which its walk passes over to the next ranked provider, worded with the window's down sentence; a
    /// whole series it still holds is answered.
    #[tokio::test(start_paused = true)]
    async fn a_down_windows_bars_refusal_is_passed_over() {
        use taji_plugin::vendor::types::Timeframe::OneMinute;
        use tokio::time::Instant;

        let (shared, window, _dir) = seated_window();
        crate::window::stream::tests::signed_in(&shared, false);
        let rh = RobinhoodAgentic::with_window(shared);
        let (bars, _host) = bars_client(&rh);
        let (adjustment, h24) = (Adjustment::SplitSpinoff, EquitySession::H24);
        let session = || bars.get_bars_session(&mes(), OneMinute, 0, 600, adjustment, h24);

        assert!(
            (bars.get_bars_session_raw(&mes(), OneMinute, 0, 600, adjustment, h24)).is_none(),
            "no tool's frame: the hub asks get_bars_session"
        );
        let asked = Instant::now();
        let refused = session().await.expect_err("down");
        assert_eq!(asked.elapsed(), std::time::Duration::ZERO, "at once");
        let refused = Source::error(&rh, &mes(), refused);
        assert!(
            matches!(&refused, VendorError::NoSource(why) if why == "Sign in to Robinhood in Taji's Chrome window"),
            "{refused:?}"
        );
        assert!(window.chart_holds().bars.is_empty(), "no need");

        window.load(&[
            deep_row("/MES", 60_000, 0x04, 5.0),
            deep_row("/MES", 120_000, 0x08, 6.0),
        ]);
        assert!(session().await.is_ok(), "carried");
    }

    /// A future's quotes, trades and book and a pair's book are the window's holds; with no window, no source.
    #[tokio::test]
    async fn a_futures_ticks_and_a_pairs_book_are_the_windows() {
        use InstrumentClass::{Crypto, Future};
        let asks = [
            tick_ask(Future, DataProduct::Quotes, "future:MESH27"),
            tick_ask(Future, DataProduct::Trades, "future:MESH27"),
            tick_ask(Future, DataProduct::Depth, "continuous:@MES"),
            tick_ask(Crypto, DataProduct::Depth, "crypto:BTC/USD"),
        ];
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        for ask in &asks {
            let (tx, _rx) = plugin::tick_channel(16);
            assert!(
                matches!(
                    open_ticks(&RobinhoodAgentic::default(), &cx, ask, tx),
                    Err(VendorError::NoSource(_))
                ),
                "{}",
                ask.asked
            );
        }

        let (shared, window, _dir) = seated_window();
        let rh = RobinhoodAgentic::with_window(shared);
        let mut held = Vec::new();
        for ask in &asks {
            let (tx, rx) = plugin::tick_channel(16);
            held.push((open_ticks(&rh, &cx, ask, tx).expect("opened"), rx));
        }
        window.deliver_ticks(vec![
            json!({"askPrice": 6800.5, "askTime": 1_800_000_000_000_i64, "bidPrice": 6800.25, "bidTime": 1_800_000_000_000_i64, "eventSymbol": "/MESH27", "eventType": "Quote"}),
            json!({"dayVolume": "NaN", "price": 6800.5, "time": 1_800_000_000_000_i64, "eventSymbol": "/MESH27", "eventType": "Trade"}),
        ]);
        let book = |symbol: &str, source: &str| {
            (ntv(symbol, 100.0).into_iter())
                .map(|mut row| {
                    row["source"] = source.into();
                    row
                })
                .collect::<Vec<_>>()
        };
        window
            .deliver_book(&[book("/MESH27", "GLBX"), book("BTC/USD:CXBITS", "AGGREGATE")].concat());
        let wait = std::time::Duration::from_secs(5);
        let mut got = Vec::new();
        for (_, rx) in &mut held {
            got.push(
                match tokio::time::timeout(wait, rx.recv())
                    .await
                    .unwrap()
                    .unwrap()
                {
                    TickEvent::Quote(q) => format!("quote {}", q.symbol),
                    TickEvent::Trade(t) => format!("trade {}", t.symbol),
                    TickEvent::Batch(b) => format!("book {}", b.num_rows()),
                    other => panic!("{other:?}"),
                },
            );
        }
        assert_eq!(got, ["quote MESH27", "trade MESH27", "book 2", "book 2"]);

        window.lapse();
        for (_, rx) in &mut held {
            // A future's quotes carry its last print too.
            loop {
                match tokio::time::timeout(wait, rx.recv()).await.unwrap() {
                    Ok(TickEvent::Lapsed(_)) => break,
                    Ok(TickEvent::Trade(_)) => {}
                    other => panic!("{other:?}"),
                }
            }
        }
    }

    /// An equity quote off the window's rows, beside the poll's, fills what [`FACTS`] declares; a print fills no
    /// optional trades column. Neither states sizes, though the page's row does, so a symbol moving between them
    /// never flips one to null.
    #[test]
    fn the_windows_quotes_and_prints_fill_what_facts_declares() {
        let window = WindowStream::window(crate::window::stream::tests::end());
        let aapl: Subject = "equity:AAPL".parse().unwrap();
        let mut quotes = window.hold_ticks(&aapl, DataProduct::Quotes).unwrap();
        let mut tape = window.hold_ticks(&aapl, DataProduct::Trades).unwrap();
        window.serve(["AAPL".to_string()].into());
        window.deliver_ticks(vec![
            json!({"askPrice": 190.2, "askSize": 300.0, "askTime": 1_800_000_000_000_i64, "bidPrice": 190.1, "bidSize": 200.0, "bidTime": 1_800_000_000_000_i64, "eventSymbol": "AAPL", "eventType": "Quote"}),
            json!({"dayVolume": 1000.0, "price": 190.15, "time": 1_800_000_000_100_i64, "eventSymbol": "AAPL", "eventType": "Trade"}),
        ]);
        let mut pair: plugin::Pair = (None, None);
        while let Ok(event) = quotes.try_recv() {
            match event {
                TickEvent::Quote(q) => pair.0 = Some(q),
                TickEvent::Trade(t) => pair.1 = Some(t),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(pair.0.as_ref().and_then(|q| q.volume), Some(1000.into()));
        let polled = market::equity_quote_row(&json!({
            "symbol": "AAPL", "last_trade_price": "190", "venue_last_trade_time": "2026-09-15T14:00:00Z",
            "bid_price": "189.9", "venue_bid_time": "2026-09-15T14:00:01Z",
            "ask_price": "190.1", "venue_ask_time": "2026-09-15T14:00:00Z",
            "previous_close": "188",
        }))
        .expect("a row");
        let polled = quote_row(
            ("AAPL", InstrumentClass::Equity, crate::provider()),
            &polled,
            7,
        );
        for (book, _) in [&polled, &pair] {
            let book = book.as_ref().expect("a book");
            assert_eq!((book.bid_size, book.ask_size), (None, None));
        }
        holds(
            InstrumentClass::Equity,
            DataProduct::Quotes,
            &[polled, pair],
        );
        let TickEvent::Trade(print) = tape.try_recv().unwrap() else {
            panic!("a print");
        };
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Index,
            InstrumentClass::Crypto,
        ] {
            holds(class, DataProduct::Trades, std::slice::from_ref(&print));
        }
    }

    const SEEN: i64 = 1_790_000_000;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn dropped_rows_leave_no_gap_in_rank_or_level() {
        let scan = wrap(json!({"result": {"results": [
            {"ticker": "A"}, {"instrument_id": "x"}, {"ticker": "B"}]}}));
        let rows = screener_rows(&scan, SEEN);
        assert_eq!(rows.iter().map(|r| r.rank).collect::<Vec<_>>(), [1, 2]);
        assert!(rows.iter().all(|r| r.last.is_none() && r.volume.is_none()));
        let scan = wrap(json!({"result": {"results": [{
            "ticker": "A", "instrument_id": "i-1", "instrument_type": "EQUITY",
            "columns": {"Symbol": "A", "Name": "A Corp", "Last": "10.50", "Net change": "-0.25",
                "% Change": "-0.0233", "Volume": "1.0186e+08"}}]}}));
        let rows = screener_rows(&scan, SEEN);
        holds(InstrumentClass::Equity, DataProduct::Screener, &rows);
        assert_eq!(
            (rows[0].name.as_deref(), rows[0].last, rows[0].change),
            (Some("A Corp"), Some(d("10.50")), Some(d("-0.25")))
        );
        assert_eq!(
            (rows[0].change_pct, rows[0].volume),
            (Some(d("-2.33")), Some(d("101860000")))
        );
        let book = wrap(
            json!({"books": [{"symbol": "A", "updated_at": "2026-01-02T15:00:00Z",
            "bids": [{"price": "2", "quantity": 1}, {"quantity": 1}, {"price": "1", "quantity": 1}]}]}),
        );
        let rows = depth_rows(&book, SEEN);
        assert_eq!(rows.iter().map(|r| r.level).collect::<Vec<_>>(), [0, 1]);
        holds(InstrumentClass::Equity, DataProduct::Depth, &rows);
    }

    #[test]
    fn a_row_without_its_key_is_dropped() {
        let raw = wrap(json!({"results": [{"tradeable": true}, {"symbol": ""}],
            "books": [{"symbol": "A", "bids": [{"price": "1", "quantity": 1}]}]}));
        assert!(instrument_rows(&raw, SEEN).is_empty());
        assert!(depth_rows(&raw, SEEN).is_empty());
    }

    fn wrap(data: Value) -> Value {
        json!({"result": {"structuredContent": {"data": data}}})
    }

    #[test]
    fn a_float_quantity_is_not_a_decimal() {
        let book = |quantity: Value| {
            wrap(
                json!({"books": [{"symbol": "A", "updated_at": "2026-01-02T15:00:00Z",
                "bids": [{"price": "1", "quantity": quantity}]}]}),
            )
        };
        assert_eq!(depth_rows(&book(json!(300)), SEEN)[0].size, Some(d("300")));
        assert_eq!(depth_rows(&book(json!(0.1)), SEEN)[0].size, None);
    }

    #[test]
    fn only_the_structured_content_is_read() {
        let data = json!({"results": [{"symbol": "A", "tradeable": true}]});
        assert!(instrument_rows(&json!({"data": data}), SEEN).is_empty());
        assert_eq!(instrument_rows(&wrap(data), SEEN).len(), 1);
    }

    /// `get_financials` AAPL as the tool's `structuredContent` is shaped, its
    /// figures made up: `period` annual and quarterly, two periods each.
    fn financials() -> [Value; 2] {
        let both: Value = serde_json::from_str(include_str!("../tests/fixtures/financials.json"))
            .expect("the fixture frames");
        ["annual", "quarterly"]
            .map(|period| json!({"result": {"structuredContent": both[period].clone()}}))
    }

    /// Each fiscal period is its revenue, gross profit and net income, as
    /// given (most recent first); `net_margin` is the kernel's, never a line.
    #[test]
    fn a_financials_frame_is_three_income_lines_per_period() {
        use taji_plugin::vendor::brokerage::reference::{Line, Period};
        let [annual, quarterly] = financials();
        let line = |rows: &[reference::fundamentals::Row], i: usize| {
            let r = &rows[i];
            (r.line, r.value, r.period_end_date.map(|d| d.to_string()))
        };

        let rows = fundamentals_rows(&annual, SEEN);
        assert_eq!(rows.len(), 6, "{rows:?}");
        assert!(rows.iter().all(|r| {
            r.symbol == "AAPL"
                && r.kind == Some(FundamentalKind::Income)
                && r.period == Some(Period::Annual)
                && r.fiscal_quarter.is_none()
                && r.knowable_utc == SEEN
        }));
        assert_eq!(
            (rows[0].fiscal_year, rows[3].fiscal_year),
            (Some(2026), Some(2025))
        );
        assert_eq!(
            line(&rows, 0),
            (
                Some(Line::Revenue),
                Some(d("400000000000")),
                Some("2026-09-26".into())
            )
        );
        assert_eq!(rows[1].line, Some(Line::GrossProfit));
        assert_eq!(rows[2].line, Some(Line::NetIncome));
        assert_eq!(rows[2].value, Some(d("100000000000")));
        assert_eq!(line(&rows, 3).0, Some(Line::Revenue));
        assert_eq!(rows[3].value, Some(d("300000000000")));

        let rows = fundamentals_rows(&quarterly, SEEN);
        assert_eq!(rows.len(), 6, "{rows:?}");
        assert!(rows.iter().all(|r| r.period == Some(Period::Quarterly)));
        assert_eq!(
            (rows[0].fiscal_quarter, rows[3].fiscal_quarter),
            (Some(4), Some(3))
        );
        assert!(rows.iter().all(|r| r.line != Some(Line::NetMargin)));
    }

    /// Income reads both frames of one symbol: the decoded rows of each, and
    /// both kept for the typed rows.
    #[test]
    fn an_income_read_parses_the_annual_and_quarterly_frames() {
        let pages: Vec<Bytes> = financials()
            .iter()
            .map(|frame| Bytes::from(serde_json::to_vec(frame).unwrap()))
            .collect();
        let ask = Unit {
            product: DataProduct::Fundamentals,
            class: InstrumentClass::Equity,
            asked: Some(Subject::of_row(InstrumentClass::Equity, "AAPL").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: [("kind".to_string(), "income".to_string())].into(),
            refresh: false,
        };
        let body = parse(market::FUNDAMENTALS_FORMAT, &pages, &ask, SEEN).unwrap();
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 4, "{body}");
        assert_eq!(
            (rows[0]["period"].clone(), rows[0]["fiscal_quarter"].clone()),
            (json!("annual"), Value::Null)
        );
        assert_eq!(
            (rows[2]["period"].clone(), rows[2]["fiscal_quarter"].clone()),
            (json!("quarterly"), json!(4))
        );
        assert_eq!(body["vendor"].as_array().map(Vec::len), Some(2));
    }

    /// A sections ask for an accession no filings read listed is passed over to the next provider, not refused.
    #[tokio::test]
    async fn a_sections_ask_for_an_unlisted_accession_is_not_this_providers() {
        let server = wiremock::MockServer::start().await;
        let session = crate::mcp::session::tests::session_at(&server);
        let known = mcp::filings::Known::default();
        let got = sections(&session, &known, "0009000001-26-000001", None).await;
        let Err(VendorError::NoSource(said)) = got else {
            panic!("expected NoSource, got {:?}", got.map(|_| ()));
        };
        assert!(said.contains("0009000001-26-000001"), "{said}");
    }

    /// A popular list's two frames parse to a body that keeps both, which the
    /// typed rows read as the list's ranked equities.
    #[test]
    fn popular_lists_parse_keeps_both_frames_and_ranks_the_items() {
        let wrap = |data: Value| json!({"result": {"structuredContent": {"data": data}}});
        let pages: Vec<Bytes> = [
            wrap(json!({"lists": [{"id": "id-1", "display_name": "Synthetic Movers"}]})),
            wrap(json!({"items": [
                {"object_type": "instrument", "symbol": "SYNA"},
                {"object_type": "instrument", "symbol": "SYNB"}]})),
        ]
        .iter()
        .map(|frame| Bytes::from(serde_json::to_vec(frame).unwrap()))
        .collect();
        let ask = Unit {
            product: DataProduct::Screener,
            class: InstrumentClass::Equity,
            asked: None,
            from: None,
            to: None,
            limit: None,
            words: [(
                "list".to_string(),
                "robinhood-agentic:synthetic-movers".to_string(),
            )]
            .into(),
            refresh: false,
        };
        let body = parse(mcp::popular_lists::FORMAT, &pages, &ask, SEEN).unwrap();
        assert_eq!(body["vendor"].as_array().map(Vec::len), Some(2));
        let plugin::Rows::Screener(rows) =
            typed_rows(DataProduct::Screener, &body["vendor"][1], SEEN)
        else {
            panic!("screener rows")
        };
        assert_eq!(
            rows.iter().map(|r| r.symbol.as_str()).collect::<Vec<_>>(),
            ["SYNA", "SYNB"]
        );
        assert_eq!(
            mcp::popular_lists::slug_of(ask.words.get("list").map(String::as_str)),
            Some("synthetic-movers")
        );
    }

    /// The rest of what it reads, through the decoders each read runs, off frames
    /// written to the tools' `outputSchema` keys (not captured) beside the
    /// measured income ones.
    #[test]
    fn what_it_reads_fills_what_facts_declares() {
        use taji_plugin::vendor::brokerage::reference::{FundamentalKind, Line};
        use taji_robinhood_reads::earnings::decode_earnings;
        use taji_robinhood_reads::market::{
            decode_currency_pairs, decode_equity_tradability, decode_index_quotes,
            decode_option_chains, decode_option_instruments, decode_option_quotes, join_chain,
            join_listing,
        };
        let (equity, crypto, option, index) = (
            InstrumentClass::Equity,
            InstrumentClass::Crypto,
            InstrumentClass::Option,
            InstrumentClass::Index,
        );

        let quotes = decode_option_quotes(&json!({"results": [{"quote": {
            "instrument_id": "i-1", "updated_at": "2026-11-19T18:36:22Z",
            "bid_price": "4.10", "bid_size": 12, "ask_price": "4.25", "ask_size": 7,
            "mark_price": "4.175", "break_even_price": "495.825",
            "chance_of_profit_long": "0.38", "chance_of_profit_short": "0.62",
            "implied_volatility": "0.1820", "delta": "-0.3100",
            "gamma": "0.0100", "theta": "-0.0500", "vega": "0.2000", "rho": "-0.0400",
            "previous_close_price": "4.00", "open_interest": 900, "volume": 30}}]}))
        .unwrap();
        let of = |symbol, class| (symbol, class, crate::provider());
        let pair = point_row(of("SPY261218P00500000", option), &quotes[0], 7);
        holds(option, DataProduct::Quotes, &[pair]);
        let spx = decode_index_quotes(&json!({"quotes": [{"instrument_id": "i-2", "symbol": "SPX",
            "value": "6800.50", "state": "active", "venue_timestamp": "2026-10-26T14:00:00Z"}]}))
        .unwrap();
        holds(
            index,
            DataProduct::Quotes,
            &[point_row(of("$SPX", index), &spx[0], 7)],
        );

        let (contracts, _) = decode_option_instruments(&json!({"instruments": [{
            "id": "i-1", "chain_id": "c-1", "chain_symbol": "SPY", "expiration_date": "2026-12-18",
            "strike_price": "500.0000", "type": "put", "state": "active",
            "tradability": "tradable", "trade_value_multiplier": "100.0000",
            "min_ticks": {"above_tick": "0.10", "below_tick": "0.05", "cutoff_price": "3.00"}}]}))
        .unwrap();
        let listed = decode_option_chains(&json!({"chains": [{"id": "c-1", "symbol": "SPY",
            "expiration_dates": ["2026-12-18"], "trade_value_multiplier": "100.0000",
            "settle_on_open": false,
            "min_ticks": {"above_tick": "0.10", "below_tick": "0.05", "cutoff_price": "3.00"}}]}))
        .unwrap();
        let chain = join_chain(join_listing(contracts, &listed), &quotes, SEEN);
        let row = contract_row("SPY", &chain[0]).expect("a contract");
        // A contract in the window's view: its print.
        let mut line = live_chain::Line::new(chain[0].clone());
        let print = crate::window::dxlink::Print {
            price: "4.20".parse().unwrap(),
            at_ms: Some(SEEN * 1_000),
            day_volume: None,
        };
        let pushed = live_chain::Update::Pushed(crate::window::stream::Pushed::Print(print));
        let pushed = live_chain::fold("SPY", &mut line, pushed, SEEN).expect("a pushed row");
        holds(option, DataProduct::Chains, &[row, pushed]);

        let frame = json!({"results": [{"symbol": "AAPL", "year": 2026, "quarter": 4,
            "eps": {"estimate": "1.78", "actual": "1.85"},
            "report": {"date": "2026-10-30", "timing": "pm", "verified": true}}]});
        let answer = decode_earnings(&frame).unwrap();
        let rows = earnings_rows(&json!({"rows": earnings_json(&answer)}), SEEN);
        holds_but(equity, DataProduct::Earnings, &rows, CALLS);

        let [annual, quarterly] = financials();
        let analyst = json!({"results": [{"symbol": "AAPL", "ratings": {
            "mean_price_target": "300.50", "high_price_target": "350.00",
            "low_price_target": "250.00", "num_buy_ratings": 30, "num_hold_ratings": 8,
            "num_sell_ratings": 2, "updated_at": "2026-11-01T00:00:00Z"}}]});
        let float = json!({"results": [{"symbol": "AAPL", "float": "1000000000.000000"}]});
        let rows: Vec<_> = [&annual, &quarterly, &analyst, &float]
            .into_iter()
            .flat_map(|frame| fundamentals_rows(frame, SEEN))
            .collect();
        let kinds: Vec<_> = rows.iter().filter_map(|r| r.kind).collect();
        assert!(
            kinds.contains(&FundamentalKind::Analyst) && kinds.contains(&FundamentalKind::Float)
        );
        let analysts: Vec<_> = rows
            .iter()
            .filter(|r| r.kind == Some(FundamentalKind::Analyst))
            .map(|r| (r.line, r.value))
            .collect();
        assert_eq!(
            analysts,
            [
                (Some(Line::TargetPrice), Some(d("300.50"))),
                (Some(Line::TargetHigh), Some(d("350.00"))),
                (Some(Line::TargetLow), Some(d("250.00"))),
                (Some(Line::AnalystBuy), Some(d("30"))),
                (Some(Line::AnalystHold), Some(d("8"))),
                (Some(Line::AnalystSell), Some(d("2"))),
            ]
        );
        holds(equity, DataProduct::Fundamentals, &rows);

        let found = search_rows(
            &json!({"results": [{"symbol": "AAPL", "name": "Apple Inc."}],
                "currency_pairs": [{"symbol": "BTC-USD", "name": "Bitcoin"}],
                "market_indexes": [{"symbol": "SPX", "name": "S&P 500"}]}),
            SEEN,
            crate::provider(),
        );
        for (class, word) in [(equity, "equity"), (crypto, "crypto"), (index, "index")] {
            let of_class: Vec<_> = found
                .iter()
                .filter(|r| r.class.as_deref() == Some(word))
                .cloned()
                .collect();
            assert_eq!(of_class.len(), 1, "{word}");
            holds(class, DataProduct::Search, &of_class);
        }

        let tradability = json!({"results": [{"symbol": "AAPL", "tradeable": true,
            "state": "active", "short_selling_tradability": "tradable",
            "fractional_tradability": "tradable"}]});
        let rows = decode_equity_tradability(&tradability, SEEN).unwrap();
        let body = json!({"rows": rows});
        let rows = instrument_rows(&frames(DataProduct::Instrument, &body)[0], SEEN);
        holds_but(equity, DataProduct::Instrument, &rows, LEGEND_INSTRUMENT);
        let pairs = json!({"results": [{"symbol": "XDC-USD", "asset_currency": {"code": "XDC"},
            "quote_currency": {"code": "USD"}, "tradability": "tradable", "halted": false,
            "halted_regions": [], "min_order_size": "1", "min_order_quantity_increment": "0.1",
            "min_order_price_increment": "0.000001"}]});
        let (row, _) = decode_currency_pairs(&pairs, "XDC-USD", SEEN).unwrap();
        let body = json!({"rows": [row.expect("a pair")]});
        let rows = instrument_rows(&frames(DataProduct::Instrument, &body)[0], SEEN);
        holds(crypto, DataProduct::Instrument, &rows);

        let fundamentals = json!({"results": [{"symbol": "AAPL", "sector": "Electronic Technology",
            "industry": "Telecommunications Equipment", "description": "Designs devices.",
            "ceo": "Example CEO", "headquarters_city": "Cupertino", "headquarters_state": "CA",
            "num_employees": 1_000, "year_founded": 1990, "market_cap": "100000000000.000000",
            "pe_ratio": "25.000000", "pb_ratio": "10.000000", "shares_outstanding": "1000000000.000000",
            "float": "900000000.000000", "high_52_weeks": "120.00", "high_52_weeks_date": "2026-10-30",
            "low_52_weeks": "80.00", "low_52_weeks_date": "2026-04-08",
            "average_volume_2_weeks": "50000000.000000", "average_volume_30_days": "60000000.000000",
            "dividend_yield": "0.400000", "dividend_per_share": "1.040000",
            "ex_dividend_date": "2026-11-10"}]});
        let rows = details_rows(
            &json!({"tradability": tradability, "fundamentals": fundamentals, "earnings": frame}),
            SEEN,
        );
        holds(equity, DataProduct::Details, &rows);
        let rows = details_rows(&json!({"tradability": pairs}), SEEN);
        holds_but(crypto, DataProduct::Details, &rows, PAIR);
    }

    fn equity(symbol: &str) -> Subject {
        Subject::of_row(InstrumentClass::Equity, symbol).unwrap()
    }

    fn feed() -> Value {
        json!({"next": null, "results": [{"category": "news", "contents": [{
            "id": "s1", "content_type": "article", "data": {
                "source": "Wire", "title": "Headline", "published_at": "2026-12-01T14:30:00Z",
                "url": "https://example.test/a", "preview_text": "Preview", "authors": "A. Writer",
                "media": {"url": "https://example.test/a.png"}, "popularity": 4,
                "feedback": {"positive_count": 2}, "related_instruments": [{"symbol": "AAA"}]}}]}]})
    }

    /// An equity's news is the window's alone, refused while it is not ready; its feed body, carried under
    /// `vendor`, maps to rows filling what [`FACTS`] declares.
    #[test]
    fn an_equitys_news_is_the_windows_feed() {
        let news = |ready| {
            plan(ready)[&InstrumentClass::Equity]
                .as_ref()
                .and_then(|grant| grant.products.get(&DataProduct::News).copied())
        };
        assert_eq!(news(true), Some(Access::Realtime));
        assert_eq!(news(false), Some(Access::Refused));
        let body = json!({ "rows": [], "vendor": [feed()] });
        let rows: Vec<reference::news::Row> = inputs(DataProduct::News, &body)
            .iter()
            .flat_map(|raw| plugin::Row::of(typed_rows(DataProduct::News, raw, SEEN)))
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].symbols, ["AAA"]);
        holds(InstrumentClass::Equity, DataProduct::News, &rows);
    }

    #[tokio::test]
    async fn news_with_no_window_is_refused_naming_it() {
        let ask = Unit {
            product: DataProduct::News,
            class: InstrumentClass::Equity,
            asked: Some(equity("AAA")),
            from: None,
            to: None,
            limit: None,
            words: Default::default(),
            refresh: false,
        };
        match news(&RobinhoodAgentic::default(), &ask).await {
            Err(VendorError::NoSource(why)) => assert!(why.contains("Robinhood Legend"), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    fn earnings_frame() -> Value {
        json!({"results": [
            {"symbol": "AAA", "year": 2026, "quarter": 3, "eps": {"estimate": "1.10", "actual": "1.20"},
             "report": {"date": "2026-10-29", "timing": "pm", "verified": true}},
            {"symbol": "AAA", "year": 2026, "quarter": 2, "eps": {"estimate": "1.00", "actual": "1.05"},
             "report": {"date": "2026-07-30", "timing": "am", "verified": true}},
        ]})
    }

    /// Legend's earnings body: its eps, date and timing disagree with the tool's.
    fn legend_earnings() -> Value {
        json!({"results": [
            {"symbol": "AAA", "year": 2026, "quarter": 3, "eps": {"estimate": "9.99", "actual": "9.99"},
             "report": {"date": "2026-10-30", "time": "16:30:00", "timing": "am", "verified": false},
             "call": {"datetime": "2026-10-29T21:00:00Z", "broadcast_url": "https://example.test/live"}},
            {"symbol": "AAA", "year": 2026, "quarter": 2,
             "report": {"date": "2026-07-30", "time": "08:00:00", "timing": "am", "verified": true},
             "call": {"datetime": "2026-07-30T13:00:00Z", "broadcast_url": "https://example.test/q2"}},
        ]})
    }

    /// Legend's body adds each quarter's call and report time; no tool value is replaced, nor a call already stated.
    #[test]
    fn legends_earnings_body_adds_the_call_and_never_replaces_a_tool_value() {
        use taji_robinhood_reads::earnings::decode_earnings;
        let tool = earnings_json(&decode_earnings(&earnings_frame()).unwrap());
        let mut merged = tool.clone();
        merged[0]["call_url"] = "https://example.test/stated".into();
        merge_calls(&mut merged, &legend_earnings());
        for (was, now) in tool.iter().zip(&merged) {
            for (key, value) in was.as_object().unwrap() {
                assert_eq!(&now[key], value, "{key}");
            }
        }
        let q3 = merged.iter().find(|r| r["quarter"] == 3).unwrap();
        assert_eq!(q3["call_utc"], 1_793_307_600);
        assert_eq!(q3["call_url"], "https://example.test/live");
        assert_eq!(q3["report_time"], "16:30:00");
        let q2 = &merged[0];
        assert_eq!(q2["call_url"], "https://example.test/stated");
        assert_eq!(q2["report_time"], "08:00:00");
        let rows = earnings_rows(&json!({ "rows": merged }), SEEN);
        holds(InstrumentClass::Equity, DataProduct::Earnings, &rows);
    }

    /// A kept earnings answer merges Legend's body off its last page, and replays so; without it the calls are null.
    #[test]
    fn a_kept_earnings_answer_merges_legends_body_off_its_last_page() {
        let page = |v: &Value| Bytes::from(serde_json::to_vec(v).unwrap());
        let ask = Unit {
            product: DataProduct::Earnings,
            class: InstrumentClass::Equity,
            asked: Some(equity("AAA")),
            from: None,
            to: None,
            limit: None,
            words: Default::default(),
            refresh: false,
        };
        let pages = [page(&earnings_frame()), page(&legend_earnings())];
        let body = parse(market::EARNINGS_FORMAT, &pages, &ask, SEEN).unwrap();
        assert_eq!(body["vendor"], json!([earnings_frame()]));
        holds(
            InstrumentClass::Equity,
            DataProduct::Earnings,
            &earnings_rows(&body, SEEN),
        );
        let body = parse(market::EARNINGS_FORMAT, &pages[..1], &ask, SEEN).unwrap();
        let rows = earnings_rows(&body, SEEN);
        assert_eq!(rows.len(), 2);
        holds_but(InstrumentClass::Equity, DataProduct::Earnings, &rows, CALLS);
    }

    /// A pair's details row is `tradable` off its pair row; Legend's forex fundamentals body, where the window
    /// answered one, fills the rest, and a window off or refusing leaves them null.
    #[test]
    fn a_pairs_details_gain_legends_forex_fundamentals() {
        let pair = json!({"id": "p-1", "symbol": "XDC-USD", "tradability": "tradable",
            "halted": false, "halted_regions": []});
        let forex = json!({"currency_pair_id": "p-1", "symbol": "XDC-USD", "market_cap": 1_000_000,
            "high_52_weeks": "0.25", "low_52_weeks": "0.05", "description": "A synthetic coin."})
        .to_string();
        for forex in [
            None,
            Some(Err("Robinhood's window is not ready".to_string())),
        ] {
            let rows = pair_rows(&pair, SEEN, forex);
            holds_but(InstrumentClass::Crypto, DataProduct::Details, &rows, PAIR);
        }
        let rows = pair_rows(&pair, SEEN, Some(Ok(forex)));
        assert_eq!(rows[0].high_52w, Some(d("0.25")));
        assert_eq!(rows[0].description.as_deref(), Some("A synthetic coin."));
        assert_eq!(rows[0].knowable_utc, SEEN);
        holds(InstrumentClass::Crypto, DataProduct::Details, &rows);
    }
}
