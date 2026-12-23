//! Yahoo through yfinance ([`crate::Client`]), keyless, each read one call
//! spelled by [`spell`]: bars on Yahoo's one basis, split
//! ([`YahooBars`]); corporate actions, earnings, chains, search, quotes (an
//! option's off its chain), news, fundamentals (statements, `float`,
//! `short_interest`, `analyst`), analysts' `estimates` and `ratings`,
//! `instrument`, the predefined equity screens
//! ([`READS`], [`HOTLISTS`]) and a future's or option's open interest; the market's
//! earnings, splits and IPOs off its calendars ([`MARKET_WIDE`],
//! [`UNCLASSED`]) and the economic calendar ([`releases`]); an equity's,
//! index's, future's or coin's `details` row, read now on each ask and never
//! stored; and live prints off the streamer ([`open_ticks`])
//! (`plugins/yahoo/README.md`). Every stored product keeps Python's JSON, a
//! document per `yahoo.py` call ([`raw_read`], [`parse`]); a chain's last
//! document is the hub's own, the instant the last call answered. Keyless,
//! it is seated wherever the kernel has Python ([`Yahoo`]).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use chrono::NaiveDate;
use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::calendar::{SessionCalendar, session_at};
use taji_plugin::vendor::brokerage::chain::{ChainRow, Expiry};
use taji_plugin::vendor::brokerage::data_request::{Access, CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::reference::details::Row;
use taji_plugin::vendor::brokerage::reference::{
    self, EstimateLine, FundamentalKind, Line, Period, RatingAction, knowable,
};
use taji_plugin::vendor::brokerage::traits::{Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    self, BrokerageError, DataProduct, EquitySession, HistoricalData, InstrumentClass, QuoteTick,
    ReadError, Subject, TradeTick, unserved_session,
};
use taji_plugin::vendor::releases;
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, bar_start};
use taji_plugin::vendor::{
    Day, Facts, Hotlist, Pair, Plan, Pulled, Rows, SOCKETS, Seated, Source, Span, Stated, TickAsk,
    TickEvent, TickTx, Unit, VendorError, Words, WorkerAsk, chain, read, ticks, vendor_error,
};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

use crate::provider;
use crate::{Actions, Info, Interval, Page};

pub(crate) const READS: &[(InstrumentClass, DataProduct, Span)] = &[
    (InstrumentClass::Equity, DataProduct::Bars, Span::History),
    (InstrumentClass::Index, DataProduct::Bars, Span::History),
    (InstrumentClass::Future, DataProduct::Bars, Span::History),
    (InstrumentClass::Crypto, DataProduct::Bars, Span::History),
    (InstrumentClass::Forex, DataProduct::Bars, Span::History),
    (InstrumentClass::Option, DataProduct::Bars, Span::History),
    (InstrumentClass::Equity, DataProduct::Details, Span::History),
    (InstrumentClass::Index, DataProduct::Details, Span::History),
    (InstrumentClass::Future, DataProduct::Details, Span::History),
    (InstrumentClass::Crypto, DataProduct::Details, Span::History),
    (
        InstrumentClass::Equity,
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
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Earnings,
        Span::History,
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Estimates,
        Span::History,
    ),
    (InstrumentClass::Equity, DataProduct::Ratings, Span::History),
    (InstrumentClass::Option, DataProduct::Chains, Span::History),
    (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Equity, DataProduct::News, Span::History),
    (InstrumentClass::Equity, DataProduct::Search, Span::History),
    (InstrumentClass::Index, DataProduct::Search, Span::History),
    (InstrumentClass::Future, DataProduct::Search, Span::History),
    (InstrumentClass::Crypto, DataProduct::Search, Span::History),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Now),
    (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Future, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Quotes, Span::Live),
    (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
    (InstrumentClass::Index, DataProduct::Trades, Span::Live),
    (InstrumentClass::Future, DataProduct::Trades, Span::Live),
    (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
    (
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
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
];

/// The optional columns its decoders fill, per class and product; the tests
/// hold each to its decoder ([`taji_plugin::vendor::assert_fills`]). A pair
/// of class and product no test decodes a row of is not declared: the future's
/// quotes, the index's `trades`, `instrument` and `statistics`,
/// and a future's or coin's `search`.
pub(crate) const FILLS: &[(InstrumentClass, DataProduct, &[&str])] = &[
    // A candle states no vwap or count.
    (InstrumentClass::Equity, DataProduct::Bars, &[]),
    (InstrumentClass::Index, DataProduct::Bars, &[]),
    (InstrumentClass::Future, DataProduct::Bars, &[]),
    (InstrumentClass::Crypto, DataProduct::Bars, &[]),
    (InstrumentClass::Forex, DataProduct::Bars, &[]),
    (InstrumentClass::Option, DataProduct::Bars, &[]),
    // Yahoo's `exchangeDataDelayedBy` is `delayed`; its sizes state no unit and are dropped, and a
    // coin states no book.
    (
        InstrumentClass::Equity,
        DataProduct::Quotes,
        &[
            "bid",
            "ask",
            "delayed",
            "last",
            "prev_close",
            "change",
            "change_pct",
        ],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Quotes,
        &["delayed", "last", "prev_close", "change", "change_pct"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Quotes,
        &["delayed", "last"],
    ),
    // An option's quote is its `option_chain` row, delayed as the chain's feed is.
    (
        InstrumentClass::Option,
        DataProduct::Quotes,
        &["bid", "ask", "delayed", "last"],
    ),
    // The streamer states the last print and its size, but a coin's is its day volume;
    // `delayed` is derived off the frame's lag.
    (
        InstrumentClass::Equity,
        DataProduct::Trades,
        &["size", "delayed"],
    ),
    (InstrumentClass::Future, DataProduct::Trades, &["delayed"]),
    (InstrumentClass::Crypto, DataProduct::Trades, &["delayed"]),
    // Yahoo states no greeks; the kernel computes them.
    (
        InstrumentClass::Option,
        DataProduct::Chains,
        &["bid", "ask", "last", "volume", "open_interest", "iv"],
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
            "sector",
            "industry",
            "description",
            "ceo",
            "headquarters",
            "employees",
            "homepage",
            "price_decimals",
            "session_time_zone",
            "market_cap",
            "pe",
            "float",
            "high_52w",
            "dividend_yield",
            "dividend_per_share",
            "ex_dividend_date",
            "next_earnings",
        ],
    ),
    // An index's exchange `SNP` and a coin's `CCC` are none.
    (
        InstrumentClass::Index,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "currency",
            "price_decimals",
            "session_time_zone",
            "high_52w",
            "low_52w",
            "avg_volume_10d",
            "avg_volume_3m",
        ],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "exchange",
            "price_decimals",
            "session_time_zone",
            "high_52w",
            "low_52w",
            "avg_volume_10d",
        ],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Details,
        &[
            "name",
            "kind",
            "homepage",
            "price_decimals",
            "session_time_zone",
            "market_cap",
            "high_52w",
            "low_52w",
            "avg_volume_10d",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Instrument,
        &["class", "kind", "exchange", "currency", "listed_date"],
    ),
    // An expiry is a dated future's alone; a continuous one's `trades_as` and `until` ride the
    // native body, not the row.
    (
        InstrumentClass::Future,
        DataProduct::Instrument,
        &["class", "kind", "exchange", "currency", "expiry_date"],
    ),
    (
        InstrumentClass::Crypto,
        DataProduct::Instrument,
        &["class", "kind"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Screener,
        &["name", "last", "change", "change_pct", "volume", "list"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        &[
            "ex_date",
            "effective_date",
            "amount",
            "currency",
            "ratio_from",
            "ratio_to",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Earnings,
        &[
            "report_date",
            "timing",
            "eps_estimate",
            "eps_actual",
            "eps_surprise_pct",
            "revenue_estimate",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Estimates,
        &["low", "mean", "high", "analysts", "unit"],
    ),
    // Yahoo states no analyst's name, price at the action or link.
    (
        InstrumentClass::Equity,
        DataProduct::Ratings,
        &[
            "date",
            "action",
            "grade_from",
            "grade_to",
            "target_from",
            "target_to",
        ],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::News,
        &["url", "source"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "exchange"],
    ),
    (
        InstrumentClass::Index,
        DataProduct::Search,
        &["provider", "name", "class", "kind", "exchange"],
    ),
    (
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        &["period_end_date", "fiscal_year", "fiscal_quarter", "value"],
    ),
    (
        InstrumentClass::Future,
        DataProduct::Statistics,
        &["open_interest"],
    ),
];

pub(crate) const WORDS: &[(DataProduct, Span, &str)] = &[
    (DataProduct::Fundamentals, Span::History, "kind"),
    (DataProduct::Screener, Span::History, "scan"),
    (DataProduct::Screener, Span::History, "list"),
    (DataProduct::Screener, Span::History, "market"),
    (DataProduct::Estimates, Span::History, "period"),
];

/// The products it reads without `symbols`, off Yahoo's market calendars
/// ([`calendar`]): corporate actions are its splits alone.
pub(crate) const MARKET_WIDE: &[DataProduct] =
    &[DataProduct::Earnings, DataProduct::CorporateActions];

/// The products read with no class: its IPO calendar's, and the economic
/// calendar's rows ([`releases`]).
pub(crate) const UNCLASSED: &[(DataProduct, Span)] = &[
    (DataProduct::Ipos, Span::History),
    (DataProduct::Economic, Span::History),
];

/// The `fundamentals` kinds this source serves: the statements, with no
/// share count to value them by, and the snapshots `float`, `short_interest`
/// and `analyst`.
pub(crate) const KINDS: &[FundamentalKind] = &[
    FundamentalKind::Income,
    FundamentalKind::Balance,
    FundamentalKind::CashFlow,
    FundamentalKind::Float,
    FundamentalKind::ShortInterest,
    FundamentalKind::Analyst,
];

/// Each statement line as Yahoo keys it (`yfinance/const.py`
/// `fundamentals_keys`), on the concept EDGAR reads for it: consolidated net
/// income and equity include the noncontrolling interest, long-term debt is
/// the noncurrent part. Yahoo states no total of liabilities and equity, and
/// its `MinorityInterests` states no sign, so neither line is served. A key
/// is mapped only where its value is the filer's face line on every probed
/// 10-K that has it (`plugins/yahoo/README.md` § Fundamentals); a subtotal of its
/// own (`Receivables`, `NetPPE` with leases) is not. Other income is
/// [`other_income`], not Yahoo's `OtherIncomeExpense`.
const LINES: &[(FundamentalKind, Line, &str)] = &[
    (FundamentalKind::Income, Line::Revenue, "TotalRevenue"),
    (
        FundamentalKind::Income,
        Line::CostOfRevenue,
        "CostOfRevenue",
    ),
    (FundamentalKind::Income, Line::GrossProfit, "GrossProfit"),
    (
        FundamentalKind::Income,
        Line::TotalOperatingExpenses,
        "OperatingExpense",
    ),
    (
        FundamentalKind::Income,
        Line::OperatingIncome,
        "OperatingIncome",
    ),
    (
        FundamentalKind::Income,
        Line::IncomeBeforeIncomeTaxes,
        "PretaxIncome",
    ),
    (
        FundamentalKind::Income,
        Line::EquityInAffiliates,
        "EarningsFromEquityInterest",
    ),
    (FundamentalKind::Income, Line::IncomeTaxes, "TaxProvision"),
    (
        FundamentalKind::Income,
        Line::DiscontinuedOperations,
        "NetIncomeDiscontinuousOperations",
    ),
    (
        FundamentalKind::Income,
        Line::NetIncome,
        "NetIncomeIncludingNoncontrollingInterests",
    ),
    (
        FundamentalKind::Income,
        Line::NetIncomeCommon,
        "NetIncomeCommonStockholders",
    ),
    (
        FundamentalKind::Income,
        Line::PreferredDividends,
        "PreferredStockDividends",
    ),
    (
        FundamentalKind::Balance,
        Line::CashAndEquivalents,
        "CashAndCashEquivalents",
    ),
    (
        FundamentalKind::Balance,
        Line::TotalCurrentAssets,
        "CurrentAssets",
    ),
    (FundamentalKind::Balance, Line::TotalAssets, "TotalAssets"),
    (
        FundamentalKind::Balance,
        Line::TotalCurrentLiabilities,
        "CurrentLiabilities",
    ),
    (FundamentalKind::Balance, Line::DebtCurrent, "CurrentDebt"),
    (
        FundamentalKind::Balance,
        Line::LongTermDebt,
        "LongTermDebtAndCapitalLeaseObligation",
    ),
    (
        FundamentalKind::Balance,
        Line::TotalLiabilities,
        "TotalLiabilitiesNetMinorityInterest",
    ),
    (
        FundamentalKind::Balance,
        Line::TotalEquity,
        "TotalEquityGrossMinorityInterest",
    ),
    (
        FundamentalKind::CashFlow,
        Line::OperatingCashFlow,
        "OperatingCashFlow",
    ),
    (
        FundamentalKind::CashFlow,
        Line::InvestingCashFlow,
        "InvestingCashFlow",
    ),
    (
        FundamentalKind::CashFlow,
        Line::FinancingCashFlow,
        "FinancingCashFlow",
    ),
    (FundamentalKind::CashFlow, Line::Capex, "CapitalExpenditure"),
    (
        FundamentalKind::Balance,
        Line::AccountsReceivable,
        "AccountsReceivable",
    ),
    (
        FundamentalKind::Balance,
        Line::OtherReceivables,
        "OtherReceivables",
    ),
    (FundamentalKind::Balance, Line::Inventories, "Inventory"),
    (
        FundamentalKind::Balance,
        Line::OtherCurrentAssets,
        "OtherCurrentAssets",
    ),
    (
        FundamentalKind::Balance,
        Line::ShareholdersEquity,
        "StockholdersEquity",
    ),
    (
        FundamentalKind::Balance,
        Line::RetainedEarnings,
        "RetainedEarnings",
    ),
    (FundamentalKind::Balance, Line::CommonStock, "CommonStock"),
    (
        FundamentalKind::Balance,
        Line::AdditionalPaidInCapital,
        "AdditionalPaidInCapital",
    ),
    (
        FundamentalKind::Balance,
        Line::TreasuryStock,
        "TreasuryStock",
    ),
    (
        FundamentalKind::Balance,
        Line::AccumulatedOtherComprehensiveIncome,
        "GainsLossesNotAffectingRetainedEarnings",
    ),
    (
        FundamentalKind::Balance,
        Line::PreferredStock,
        "PreferredStock",
    ),
    (
        FundamentalKind::CashFlow,
        Line::CashFlowNetIncome,
        "NetIncomeFromContinuingOperations",
    ),
    (
        FundamentalKind::CashFlow,
        Line::DepreciationAndAmortization,
        "DepreciationAndAmortization",
    ),
    (
        FundamentalKind::CashFlow,
        Line::DeferredIncomeTaxes,
        "DeferredIncomeTax",
    ),
    (
        FundamentalKind::CashFlow,
        Line::ChangeInAccountsReceivable,
        "ChangesInAccountReceivables",
    ),
    (
        FundamentalKind::CashFlow,
        Line::ChangeInTaxesPayable,
        "ChangeInIncomeTaxPayable",
    ),
    (
        FundamentalKind::CashFlow,
        Line::ChangeInAccountsPayable,
        "ChangeInAccountPayable",
    ),
    (
        FundamentalKind::CashFlow,
        Line::ChangeInAccruedExpenses,
        "ChangeInAccruedExpense",
    ),
    (
        FundamentalKind::CashFlow,
        Line::ChangeInInventories,
        "ChangeInInventory",
    ),
    (
        FundamentalKind::CashFlow,
        Line::SaleOfFixedAssets,
        "SaleOfPPE",
    ),
    (
        FundamentalKind::CashFlow,
        Line::OtherInvestingActivities,
        "NetOtherInvestingChanges",
    ),
    (
        FundamentalKind::CashFlow,
        Line::SaleOfStock,
        "IssuanceOfCapitalStock",
    ),
    (
        FundamentalKind::CashFlow,
        Line::RepurchaseOfStock,
        "CommonStockPayments",
    ),
    (
        FundamentalKind::CashFlow,
        Line::IssuanceOfLongTermDebt,
        "LongTermDebtIssuance",
    ),
    (
        FundamentalKind::CashFlow,
        Line::DividendsPaid,
        "CashDividendsPaid",
    ),
    (
        FundamentalKind::CashFlow,
        Line::CommonDividendsPaid,
        "CommonStockDividendPaid",
    ),
];

/// Its own `details` read, through [`crate::Client::info`].
pub(crate) const DETAILS_FROM: &[DataProduct] = &[DataProduct::Details];

/// Yahoo's bars row.
static CAP: ProviderCap = ProviderCap {
    // `Ticker.history` (`plugins/yahoo/README.md`).
    classes: &[
        InstrumentClass::Equity,
        InstrumentClass::Index,
        InstrumentClass::Future,
        InstrumentClass::Crypto,
        InstrumentClass::Forex,
        InstrumentClass::Option,
    ],
    intervals: &brokerage::Interval::FROM_MINUTE,
    first: &[],
    // Yahoo's option charts run 1m, 2m and 1d (audit 2026-10-31): a native
    // 5m or 30m ask answers empty, and the store would hold it as an answer.
    narrowed: &[(
        InstrumentClass::Option,
        &[brokerage::Interval::OneMinute, brokerage::Interval::Daily],
    )],
    // 1m reaches 30 days back, daily to listing (an option's, measured
    // 2026-10-27: its first trade); past either, and an expired contract,
    // is Yahoo's empty answer, never a refusal.
    depth: &[],
    // `Close` is split-adjusted; `Adj Close` adds dividends by Yahoo's
    // own factor and is not read.
    adjustments: &[Adjustment::Split],
    volumeless: &[],
    cost: CostClass::Free,
    // Unpublished.
    rate_per_min: 0,
    // 5m and 30m for the classes its adapter serves at 1m, its bars taken as
    // given where a probe disagreed with the 1m fold; equity 1h in regular,
    // index, futures' and forex's 1h, crypto every tier. An equity's and an
    // index's 4h is short of each hour Yahoo leaves empty, so theirs folds
    // from 1h (`plugins/yahoo/README.md`).
    native: &[
        (
            InstrumentClass::Equity,
            &EquitySession::ALL,
            &[
                brokerage::Interval::FiveMinute,
                brokerage::Interval::HalfHour,
            ],
        ),
        (
            InstrumentClass::Equity,
            &[EquitySession::Regular],
            &[brokerage::Interval::Hour],
        ),
        (
            InstrumentClass::Index,
            &EquitySession::ALL,
            &[
                brokerage::Interval::FiveMinute,
                brokerage::Interval::HalfHour,
                brokerage::Interval::Hour,
            ],
        ),
        (
            InstrumentClass::Crypto,
            &EquitySession::ALL,
            &[
                brokerage::Interval::FiveMinute,
                brokerage::Interval::HalfHour,
                brokerage::Interval::Hour,
                brokerage::Interval::FourHour,
            ],
        ),
        (
            InstrumentClass::Forex,
            &EquitySession::ALL,
            &[
                brokerage::Interval::FiveMinute,
                brokerage::Interval::HalfHour,
                brokerage::Interval::Hour,
            ],
        ),
        (
            InstrumentClass::Future,
            &EquitySession::ALL,
            &[
                brokerage::Interval::FiveMinute,
                brokerage::Interval::HalfHour,
                brokerage::Interval::Hour,
            ],
        ),
        (
            InstrumentClass::Option,
            &EquitySession::ALL,
            &[
                brokerage::Interval::FiveMinute,
                brokerage::Interval::HalfHour,
            ],
        ),
    ],
    // A minute's bar is whole a minute after CME's delay (measured 601 s).
    clip_s: &[(InstrumentClass::Future, FUTURE_LATE_S + 60)],
    basisless: false,
    forms_day: true,
};

/// Its calendar's names of the kernel's headline events, each without its
/// `*`.
static HEADLINE: &[(&str, &[&str])] = &[
    ("nfp.payrolls", &["Non-Farm Payrolls"]),
    ("nfp.unemployment", &["Unemployment Rate"]),
    ("nfp.earnings", &["Average Earnings MM"]),
    ("cpi.mom", &["CPI MM, SA"]),
    ("cpi.yoy", &["CPI YY, NSA"]),
    ("cpi.core_mom", &["Core CPI MM, SA"]),
    ("cpi.core_yoy", &["Core CPI YY, NSA"]),
    ("ppi.mom", &["PPI Final Demand MM"]),
    ("jolts.openings", &["JOLTS Job Openings"]),
    ("eci.qoq", &["Employment Costs"]),
    ("import_prices.mom", &["Import Prices MM"]),
    ("claims.initial", &["Initial Jobless Clm"]),
    ("claims.continuing", &["Cont Jobless Clm"]),
    ("gdp.qoq", &["GDP Advance", "GDP 2nd Estimate", "GDP Final"]),
    ("pce.price_mom", &["PCE Price Index MM"]),
    ("pce.core_mom", &["Core PCE Price Index MM"]),
    ("pce.core_yoy", &["Core PCE Price Index YY"]),
    ("pce.spending_mom", &["Consumption, Adjusted MM"]),
    ("pce.income_mom", &["Personal Income MM"]),
    ("trade.balance", &["International Trade $"]),
    ("retail.mom", &["Retail Sales MM"]),
    ("retail.ex_auto_mom", &["Retail Sales Ex-Autos MM"]),
    ("housing_starts.starts", &["Housing Starts Number"]),
    ("housing_starts.permits", &["Building Permits: Number"]),
    ("new_home_sales.sales", &["New Home Sales-Units"]),
    ("durable_goods.mom", &["Durable Goods"]),
    ("factory_orders.mom", &["Factory Orders MM"]),
    ("construction.mom", &["Construction Spending MM"]),
    ("industrial_production.mom", &["Industrial Production MM"]),
    (
        "industrial_production.capacity",
        &["Capacity Utilization SA"],
    ),
    ("fomc.rate", &[crate::FED_DECISION]),
];

/// What Yahoo declares.
const FUTURE_LATE_S: i64 = 600;
const FUTURE_LATE: Access = Access::Delayed {
    late_s: FUTURE_LATE_S,
};
/// OPRA's quotes reach Yahoo's chain 15 min late ([`DELAYED_FEED`]).
const OPTION_LATE: Access = Access::Delayed { late_s: 900 };

pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: taji_plugin::vendor::Seat::Asked,
    reads: READS,
    fills: FILLS,
    words: WORDS,
    unclassed: UNCLASSED,
    market_wide: MARKET_WIDE,
    kinds: KINDS,
    hotlists: HOTLISTS,
    details_from: DETAILS_FROM,
    // Its details are its quote summary's, at now ([`Source::details`]).
    own_details: &[
        InstrumentClass::Equity,
        InstrumentClass::Index,
        InstrumentClass::Future,
        InstrumentClass::Crypto,
    ],
    sessions: &[(
        InstrumentClass::Equity,
        EquitySession::Extended,
        &[DataProduct::Bars],
    )],
    // A capped answer.
    unranged: &[DataProduct::News],
    // Its quarterly income statements.
    revenue_actual: Stated::Statement,
    formats: &FORMATS,
    permits: SOCKETS,
    // One v7 quote request of 503 symbols answered in 0.2 s (measured 2026-12-03).
    quote_batch: 500,
    // CME's prints and quotes reach Yahoo 10 min late (https://help.yahoo.com/kb/SLN2310.html;
    // measured: `ESZ26.CME` 601 s); a row also states its own `exchangeDataDelayedBy`.
    live_access: &[
        (InstrumentClass::Future, DataProduct::Quotes, FUTURE_LATE),
        (InstrumentClass::Future, DataProduct::Trades, FUTURE_LATE),
        (InstrumentClass::Option, DataProduct::Chains, OPTION_LATE),
        (InstrumentClass::Option, DataProduct::Quotes, OPTION_LATE),
    ],
    // Yahoo dates its open interest and its estimates nowhere and holds no earlier one.
    now_only: &[
        (InstrumentClass::Equity, DataProduct::Search),
        (InstrumentClass::Index, DataProduct::Search),
        (InstrumentClass::Future, DataProduct::Search),
        (InstrumentClass::Crypto, DataProduct::Search),
        (InstrumentClass::Equity, DataProduct::Details),
        (InstrumentClass::Index, DataProduct::Details),
        (InstrumentClass::Future, DataProduct::Details),
        (InstrumentClass::Crypto, DataProduct::Details),
        (InstrumentClass::Equity, DataProduct::Instrument),
        (InstrumentClass::Index, DataProduct::Instrument),
        (InstrumentClass::Future, DataProduct::Instrument),
        (InstrumentClass::Crypto, DataProduct::Instrument),
        (InstrumentClass::Equity, DataProduct::Fundamentals),
        (InstrumentClass::Equity, DataProduct::Estimates),
        (InstrumentClass::Equity, DataProduct::Screener),
        (InstrumentClass::Future, DataProduct::Statistics),
        (InstrumentClass::Option, DataProduct::Statistics),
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
    delayed_feeds: &[DELAYED_FEED],
    offer: Some(&crate::offer::OFFER),
    releases: Some(releases::Role::Calendar(HEADLINE)),
    ..Facts::NONE
};

/// `raw`'s typed rows of `product`.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    match product {
        DataProduct::Instrument => Rows::Instrument(instrument_rows(raw, seen)),
        DataProduct::Search => Rows::Search(search_rows(raw, seen)),
        DataProduct::Fundamentals => Rows::Fundamentals(fundamentals_rows(raw, seen)),
        DataProduct::News => Rows::News(news_rows(raw, seen)),
        DataProduct::Ipos => Rows::Ipos(ipos_rows(raw, seen)),
        DataProduct::CorporateActions => Rows::CorporateActions(corporate_actions_rows(raw, seen)),
        DataProduct::Earnings => Rows::Earnings(earnings_rows(raw, seen)),
        DataProduct::Estimates => Rows::Estimates(estimates_rows(raw, seen)),
        DataProduct::Ratings => Rows::Ratings(ratings_rows(raw)),
        DataProduct::Screener => Rows::Screener(screener_rows(raw, seen)),
        DataProduct::Statistics => Rows::Statistics(statistics_rows(raw, seen)),
        _ => Rows::None,
    }
}

/// `pages`' bars, as `pulled` asked them.
fn bars(
    format: &str,
    pages: &[Bytes],
    _item: &Subject,
    pulled: Pulled,
) -> Result<Vec<OHLCV>, String> {
    crate::parse_bars(format, pages, pulled.timeframe, pulled.span, pulled.now)
        .map_err(|e| BrokerageError::Provider(e).to_string())
}

/// Yahoo as a [`Source`]: its one client over its Python worker, seated
/// once and kept, and its one streamer socket.
#[derive(Default)]
pub struct Yahoo {
    seated: Mutex<Option<Arc<crate::Client>>>,
    /// Opened by the first tick stream on it.
    stream: crate::stream::Stream,
    /// The client a test seats in place of its worker's.
    #[cfg(any(test, feature = "test-support"))]
    held: Option<Arc<crate::Client>>,
}

impl Yahoo {
    /// A Yahoo whose seat is `client`. Behind `test-support`.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn over(client: crate::Client) -> Self {
        Self {
            held: Some(Arc::new(client)),
            ..Self::default()
        }
    }

    /// A client over its worker, confined to [`crate::HOSTS`]; none
    /// where this kernel has no Python.
    fn build(&self, cx: &Cx) -> Option<Arc<crate::Client>> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(held) = &self.held {
            return Some(held.clone());
        }
        let ask = WorkerAsk {
            hosts: crate::HOSTS,
            env: vec![],
        };
        let Some(worker) = cx.worker(ask) else {
            log::warn!("hub: yahoo not seated (no Python)");
            return None;
        };
        Some(Arc::new(crate::Client::new(worker)))
    }

    /// The seated client.
    fn client(&self) -> Result<Arc<crate::Client>, VendorError> {
        lock(&self.seated)
            .clone()
            .ok_or(VendorError::NoStoredCredentials)
    }
}

#[async_trait::async_trait]
impl Source for Yahoo {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// Keyless: linked wherever the kernel has Python, a seated client kept;
    /// it serves reads alone, its bars off [`Source::history`]. The worker
    /// starts on the first read.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let mut seated = lock(&self.seated);
        let kept = seated.is_some();
        if !kept {
            *seated = Some(self.build(cx)?);
        }
        Some(Seated {
            history: None,
            live: None,
            kept,
        })
    }

    /// No key, so no plan to learn: the hub keeps no grants for Yahoo.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    fn history(&self, _cx: &Cx) -> Result<Arc<dyn HistoricalData>, VendorError> {
        Ok(Arc::new(YahooBars(self.client()?)))
    }

    /// An item it cannot spell is one it serves no bars of ([`spelled`]), not a vendor fault.
    fn error(&self, item: &Subject, e: BrokerageError) -> VendorError {
        spelled(item).err().unwrap_or_else(|| vendor_error(e))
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

    async fn quotes_now(
        &self,
        cx: &Cx,
        class: InstrumentClass,
        items: &[Subject],
        now: i64,
    ) -> Result<Vec<(Subject, Result<Pair, ReadError>)>, VendorError> {
        quotes_now(self, cx, class, items, now).await
    }

    async fn quote_legs(
        &self,
        cx: &Cx,
        rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        quote_legs(self, cx, rows)
            .await
            .map(|()| Some(DELAYED_FEED))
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

    async fn details(&self, cx: &Cx, item: &Subject, now: i64) -> Result<Vec<Row>, String> {
        let seated = lock(&self.seated).clone();
        details(seated, cx, item, now).await
    }

    fn open_ticks(&self, cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
        open_ticks(self, cx, ask, tx)
    }
}

/// `mutex`, poison ignored: every holder here leaves it consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A curated CSV's rows past its header, as columns.
fn csv(text: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    text.lines()
        .skip(1)
        .filter(|line| !line.is_empty())
        .map(|line| line.split(',').collect())
}

/// A futures root's Yahoo exchange suffix, off its exchange in
/// `listings/futures_roots.csv`; Yahoo lists no CFE contract.
fn suffix(root: &str) -> Option<&'static str> {
    let exchange = csv(read::FUTURES).find(|cols| cols[0] == root)?[2];
    match exchange {
        "CME" => Some("CME"),
        "CBOT" => Some("CBT"),
        "NYMEX" => Some("NYM"),
        "COMEX" => Some("CMX"),
        _ => None,
    }
}

/// `item` in Yahoo's spelling: a share class dashed (`BRK.B` is `BRK-B`), a
/// pair dashed (`BTC/USD`), a currency pair `=X` (`EUR/USD` is `EURUSD=X`), an
/// index as `listings/indices.csv` names it (`$SPX` is `^GSPC`), a dated future on its exchange (`ESZ26` is
/// `ESZ26.CME`), a front continuous one `=F` (`@ES` is `ES=F`), an OCC
/// contract as is. `Err` says why Yahoo has no spelling of it.
pub(crate) fn spell(item: &Subject) -> Result<String, String> {
    use brokerage::Instrument as I;
    let key = item.key();
    let none = || format!("yahoo spells no {key}");
    match item {
        Subject::Instrument(I::Equity { symbol }) => Ok(symbol.replace('.', "-")),
        Subject::Instrument(I::Option { .. }) => Ok(key.clone()),
        Subject::Instrument(I::Crypto { pair }) => Ok(pair.replace('/', "-")),
        Subject::Instrument(I::Forex { pair }) => Ok(format!("{}=X", pair.replace('/', ""))),
        Subject::Instrument(I::Index { .. }) => csv(read::INDICES)
            .find(|cols| cols[0] == key && !cols[1].is_empty())
            .map(|cols| cols[1].to_string())
            .ok_or_else(none),
        Subject::Instrument(I::Future { .. }) => {
            let root = brokerage::data_request::future_root(&key).ok_or_else(none)?;
            Ok(format!("{key}.{}", suffix(root).ok_or_else(none)?))
        }
        Subject::Continuous { spelling } => {
            let root = (spelling.strip_prefix('@'))
                .or_else(|| spelling.strip_suffix("1!"))
                .ok_or_else(none)?;
            suffix(root).ok_or_else(none)?;
            Ok(format!("{root}=F"))
        }
        _ => Err(none()),
    }
}

/// [`spell`], or why Yahoo names no such ticker.
fn spelled(item: &Subject) -> Result<String, VendorError> {
    spell(item).map_err(VendorError::NoSource)
}

/// Yahoo's ticker for the chain of `underlying` (bare, of `class`): an
/// index's options list under `^SPX`, not under `^GSPC`, its quote's ticker,
/// which lists none.
fn chain_ticker((underlying, class): (&str, InstrumentClass)) -> Result<String, String> {
    if class == InstrumentClass::Index {
        Ok(format!("^{underlying}"))
    } else {
        spell(&Subject::of_row(class, underlying)?)
    }
}

/// A Yahoo symbol of quote type `kind` (`EQUITY`, `INDEX`, …) in Taji's
/// spelling, [`spell`] read back; `None` for one Taji has no spelling
/// of (a listing off the US venues, `AAPL.TO`).
pub(crate) fn taji_symbol(symbol: &str, kind: &str) -> Option<String> {
    use InstrumentClass as C;
    let class = class_of(kind)?;
    let taji = match class {
        C::Equity if !symbol.contains('.') => symbol.replace('-', "."),
        C::Index => csv(read::INDICES)
            .find(|cols| cols[1] == symbol)
            .map(|cols| cols[0].to_string())?,
        C::Crypto => symbol.replacen('-', "/", 1),
        C::Forex => {
            let pair = symbol.strip_suffix("=X")?;
            let (base, quote) = pair.split_at_checked(3).filter(|(_, q)| q.len() == 3)?;
            format!("{base}/{quote}")
        }
        C::Future => match symbol.split_once('.') {
            Some((dated, _)) => dated.to_string(),
            None => format!("@{}", symbol.strip_suffix("=F")?),
        },
        C::Option => symbol.to_string(),
        _ => return None,
    };
    let item = Subject::of_row(class, &taji).ok()?;
    (spell(&item).as_deref() == Ok(symbol)).then_some(taji)
}

/// `item`'s one details row off Yahoo now, known at `now`; `Err` names why.
async fn details(
    yahoo: Option<Arc<crate::Client>>,
    cx: &Cx,
    item: &Subject,
    now: i64,
) -> Result<Vec<Row>, String> {
    let yahoo = yahoo.ok_or("yahoo is off")?;
    let (spelled, symbol) = (spell(item)?, &item.key());
    let info = cx
        .call(async { yahoo.info(&[spelled]).await.map_err(trading_err) })
        .await
        .map_err(|e| e.to_string())?;
    info.first()
        .filter(|info| listed(info))
        .map(|info| vec![details_row(symbol, info, now)])
        .ok_or_else(|| format!("yahoo knows no {symbol}"))
}

fn trading_err(e: String) -> VendorError {
    match crate::rate_limited_ms(&e) {
        Some(retry_after_ms) => VendorError::RateLimited { retry_after_ms },
        None => VendorError::Vendor(e),
    }
}

fn brokerage_err(e: String) -> BrokerageError {
    match crate::rate_limited_ms(&e) {
        Some(retry_after_ms) => BrokerageError::RateLimited { retry_after_ms },
        None => BrokerageError::Provider(e),
    }
}

/// Yahoo lists a symbol whose `info` names an exchange time zone; an unknown
/// one answers a stub without it.
fn listed(info: &Info) -> bool {
    info.time_zone.is_some()
}

/// An `empty` answer for `symbol` is a refusal where `info` shows Yahoo
/// does not list it, else a true empty.
fn refuse_unlisted(empty: bool, info: &[Info], symbol: &str) -> Result<(), VendorError> {
    if empty && !info.first().is_some_and(listed) {
        return Err(VendorError::NotListed {
            provider: provider(),
            symbol: symbol.to_string(),
        });
    }
    Ok(())
}

/// [`refuse_unlisted`], asking Yahoo's `info` only for an empty answer.
async fn unless_unlisted(
    yahoo: &crate::Client,
    empty: bool,
    spelled: &str,
    symbol: &str,
) -> Result<(), VendorError> {
    if !empty {
        return Ok(());
    }
    let info = yahoo
        .info(&[spelled.to_string()])
        .await
        .map_err(trading_err)?;
    refuse_unlisted(empty, &info, symbol)
}

/// `ask` off Yahoo that [`raw_read`] keeps no answer of: the economic
/// calendar's events of [`releases::events_ask`] as Yahoo named them; any
/// other, refused.
async fn read(yahoo: &Yahoo, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    if let Some((first, last, countries)) = releases::events_asked(ask) {
        let (first, last) = (first.to_string(), last.to_string());
        let client = yahoo.client()?;
        let events = cx
            .call(async { (client.economic(&first, &last, &countries).await).map_err(trading_err) })
            .await?;
        return Ok(json!({ "rows": events.iter().map(releases::event_row).collect::<Vec<_>>() }));
    }
    Err(VendorError::NoSource(format!(
        "yahoo reads no {} {}",
        ask.class.wire(),
        ask.product.wire()
    )))
}

/// The format [`raw_read`] keeps `ask`'s answer under, `None` where it keeps
/// none.
fn format_of(ask: &Unit) -> Option<&'static str> {
    use DataProduct as P;
    let symbol = ask.asked.is_some();
    Some(match ask.product {
        P::Search => crate::SEARCH_FORMAT,
        P::Screener => crate::SCREENER_FORMAT,
        P::Earnings => crate::EARNINGS_FORMAT,
        P::CorporateActions => crate::CORPORATE_ACTIONS_FORMAT,
        P::Ipos => crate::IPOS_FORMAT,
        P::Instrument if symbol => crate::INSTRUMENT_FORMAT,
        P::Fundamentals if symbol => crate::FUNDAMENTALS_FORMAT,
        P::Statistics if symbol => crate::STATISTICS_FORMAT,
        P::News if symbol => crate::NEWS_FORMAT,
        P::Estimates if symbol => crate::ESTIMATES_FORMAT,
        P::Ratings if symbol => crate::RATINGS_FORMAT,
        _ => return None,
    })
}

/// A product answered raw where the store keeps it (`products::kept`):
/// Python's JSON, a page per `yahoo.py` call, [`parse`] its other half.
async fn raw_read(yahoo: &Yahoo, cx: &Cx, ask: &Unit) -> Option<Result<Raw, VendorError>> {
    if ask.product == DataProduct::Chains {
        return Some(chains_raw(yahoo, cx, ask).await);
    }
    let format = format_of(ask)?;
    Some(pages(yahoo, cx, ask).await.map(|pages| {
        Raw {
            format,
            request: pages.iter().flat_map(|page| page.request.clone()).collect(),
            pages: pages
                .into_iter()
                .map(|page| Bytes::from(page.body))
                .collect(),
        }
    }))
}

/// A chain ask's every vendor call, in order: the chain's page (on `strikes=0` the
/// expiries'), the `info` page that showed an empty answer to be a listed
/// symbol's, and the instant the last call answered, which no Yahoo answer states.
async fn chains_raw(source: &Yahoo, cx: &Cx, ask: &Unit) -> Result<Raw, VendorError> {
    let yahoo = source.client()?;
    let page = async |name: &'static str, args: Vec<Value>| {
        cx.call(async { yahoo.page(name, args).await.map_err(trading_err) })
            .await
    };
    let (underlying, of) = read::underlying(ask)?;
    let spelled = chain_ticker((&underlying, of)).map_err(VendorError::NoSource)?;
    let window = read::chain_window(ask, taji_plugin::clock::now().as_second())?;
    let listing = window.strikes == Some(0);
    let got = if listing {
        page("expiries", vec![spelled.clone().into()]).await?
    } else {
        let (first, last) = (window.from.to_string(), window.to.to_string());
        page(
            "chain",
            vec![spelled.clone().into(), first.into(), last.into()],
        )
        .await?
    };
    let empty = if listing {
        typed::<Vec<String>>(&got)?.is_empty()
    } else {
        typed::<crate::Chain>(&got)?.rows.is_empty()
    };
    let mut pages = vec![got];
    if empty {
        let info = page("info", vec![vec![spelled].into()]).await?;
        refuse_unlisted(true, &typed::<Vec<Info>>(&info)?, &underlying)?;
        pages.push(info);
    }
    let request = pages.iter().flat_map(|page| page.request.clone()).collect();
    let mut pages: Vec<Bytes> = pages.into_iter().map(|p| Bytes::from(p.body)).collect();
    let answered_us = taji_plugin::clock::now().as_microsecond();
    pages.push(Bytes::from(
        json!({"chain_read": {"answered_us": answered_us}}).to_string(),
    ));
    Ok(Raw {
        format: crate::CHAINS_FORMAT,
        request,
        pages,
    })
}

/// Every document in `pages`, a page holding one or several back to back.
fn documents(pages: &[Bytes]) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for page in pages {
        for got in serde_json::Deserializer::from_slice(page).into_iter::<Value>() {
            out.push(got.map_err(|e| format!("yahoo answer: {e}"))?);
        }
    }
    Ok(out)
}

/// The roots `underlying`'s contracts of `day` list under. Yahoo's listing is
/// `dates` alone, so an index's roots are Cboe's and Nasdaq's rule: its own on
/// the monthly date, its weekly one on every other, and both on SPX's, NDX's
/// and RUT's monthly. The monthly is the third Friday, VIX's the Wednesday 30
/// days before the next month's, and the day before where a holiday leaves
/// that day unlisted.
fn roots_on(underlying: &str, day: Date, dates: &[Date]) -> Vec<String> {
    let roots = brokerage::chain::roots_of(underlying);
    let [own, weekly] = roots.as_slice() else {
        return roots;
    };
    let friday = |month: Date| month.nth_weekday_of_month(3, Weekday::Friday);
    let monthly = if underlying == "VIX" {
        (day.first_of_month().checked_add(1.month()))
            .and_then(friday)
            .and_then(|friday| friday.checked_sub(30.days()))
    } else {
        friday(day)
    };
    let monthly = monthly.is_ok_and(|on| {
        day == on || (!dates.contains(&on) && on.yesterday().is_ok_and(|before| before == day))
    });
    match underlying {
        "SPX" | "NDX" | "RUT" if monthly => roots,
        _ => vec![if monthly { own } else { weekly }.clone()],
    }
}

/// The chain [`chains_raw`]'s `pages` answer, stamped when its last call answered,
/// so nothing reads it knowable before it was.
fn chain_answer(pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    let (underlying, _) = read::underlying(ask).map_err(|e| e.to_string())?;
    let window = read::chain_window(ask, at_utc).map_err(|e| e.to_string())?;
    let documents = documents(pages)?;
    let answered_us = (documents.iter())
        .find_map(|document| document["chain_read"]["answered_us"].as_i64())
        .ok_or("no chain_read in the answer")?;
    let answer = |call: &str| {
        (documents.iter())
            .find(|document| document["request"][0]["url"] == call)
            .map(|document| document["answer"].clone())
            .ok_or_else(|| format!("no {call} in the answer"))
    };
    let mut body = if window.strikes == Some(0) {
        let dates: Vec<Date> = serde_json::from_value::<Vec<String>>(answer("expiries")?)
            .map_err(|e| e.to_string())?
            .iter()
            .filter_map(|d| d.parse().ok())
            .collect();
        let listed = (dates.iter())
            .flat_map(|day| {
                (roots_on(&underlying, *day, &dates).into_iter())
                    .map(|root| Expiry::listed(*day, root, window.today))
            })
            .collect();
        chain::listing_body(&underlying, provider(), None, listed, &window, Vec::new())
    } else {
        let got: crate::Chain =
            serde_json::from_value(answer("chain")?).map_err(|e| e.to_string())?;
        let rows = (got.rows.iter())
            .filter_map(|c| chain_row(&underlying, c))
            .collect();
        chain::chain_body(
            &underlying,
            provider(),
            dec(got.spot),
            rows,
            &window,
            Vec::new(),
        )
    };
    body["ts"] = json!(jiff::Timestamp::from_microsecond(answered_us).map_err(|e| e.to_string())?);
    body["feed"] = json!(DELAYED_FEED);
    Ok(body)
}

/// `page`'s answer as a `T`.
fn typed<T: serde::de::DeserializeOwned>(page: &Page) -> Result<T, VendorError> {
    crate::answer(&[Bytes::from(page.body.clone())]).map_err(VendorError::Vendor)
}

/// The calls [`format_of`]'s product makes for `ask`, an answer that shows
/// Yahoo lists no such symbol refused before it is kept.
async fn pages(source: &Yahoo, cx: &Cx, ask: &Unit) -> Result<Vec<Page>, VendorError> {
    let yahoo = source.client()?;
    let page = async |name: &'static str, args: Vec<Value>| {
        cx.call(async { yahoo.page(name, args).await.map_err(trading_err) })
            .await
    };
    if ask.product == DataProduct::Search {
        let text = ask.words.get("search").map_or("", String::as_str);
        let limit = ask.limit.unwrap_or(25);
        return Ok(vec![page("search", vec![text.into(), limit.into()]).await?]);
    }
    if ask.product == DataProduct::Screener {
        let scan = read::one_of(ask, "scan", "day_gainers", &SCANS)?;
        // Whole: the hub cuts a held point to `limit` as it serves it.
        let args = vec![scan.into(), crate::SCREEN_MAX.into()];
        return Ok(vec![page("screen", args).await?]);
    }
    if ask.asked.is_none() {
        return calendar_pages(&yahoo, cx, ask).await;
    }
    let asked =
        (ask.asked.as_ref()).ok_or_else(|| VendorError::Vendor("a symbol is required".into()))?;
    let (spelled, symbol) = (spelled(asked)?, asked.key());
    let by_symbol = || -> Vec<Value> { vec![spelled.clone().into()] };
    match ask.product {
        DataProduct::Instrument => {
            let got = page("listings", vec![vec![spelled.clone()].into()]).await?;
            let listed = typed::<Vec<crate::Listing>>(&got)?
                .first()
                .is_some_and(|l| l.time_zone.is_some());
            if !listed {
                return Err(VendorError::NotListed {
                    provider: provider(),
                    symbol,
                });
            }
            Ok(vec![got])
        }
        DataProduct::Fundamentals => {
            let kind = read::kind(ask)?;
            if !KINDS.contains(&kind) {
                return Err(VendorError::NoSource(format!(
                    "yahoo serves no {} fundamentals",
                    kind.word()
                )));
            }
            let (name, args) = match kind {
                FundamentalKind::Float => ("info", vec![vec![spelled.clone()].into()]),
                FundamentalKind::ShortInterest => ("shorts", by_symbol()),
                FundamentalKind::Analyst => ("analyst", by_symbol()),
                _ => (
                    "statements",
                    vec![spelled.clone().into(), kind.word().into()],
                ),
            };
            let got = page(name, args).await?;
            let pages = [Bytes::from(got.body.clone())];
            let (_, empty) = fundamentals_body(ask, &pages).map_err(VendorError::Vendor)?;
            unless_unlisted(&yahoo, empty, &spelled, &symbol).await?;
            if empty {
                let what = if SNAPSHOTS.contains(&kind) {
                    ""
                } else {
                    " statement"
                };
                return Err(VendorError::NoSource(format!(
                    "yahoo: no {}{what} for {symbol}",
                    kind.word()
                )));
            }
            Ok(vec![got])
        }
        DataProduct::CorporateActions => {
            let got = page("actions", by_symbol()).await?;
            let actions: Actions = typed(&got)?;
            let empty = actions.dividends.is_empty() && actions.splits.is_empty();
            unless_unlisted(&yahoo, empty, &spelled, &symbol).await?;
            Ok(vec![got])
        }
        DataProduct::Earnings => {
            let earnings = page("earnings", by_symbol()).await?;
            let empty = typed::<Vec<crate::Earning>>(&earnings)?.is_empty();
            unless_unlisted(&yahoo, empty, &spelled, &symbol).await?;
            let actions = page("actions", by_symbol()).await?;
            Ok(vec![earnings, actions])
        }
        DataProduct::Estimates | DataProduct::Ratings => {
            let word = ask.product.wire();
            let got = page(word, by_symbol()).await?;
            let empty = if ask.product == DataProduct::Estimates {
                estimate_body_rows(ask, &symbol, &typed::<Vec<crate::Estimate>>(&got)?).is_empty()
            } else {
                rating_body_rows(&symbol, typed::<Vec<crate::Rated>>(&got)?).is_empty()
            };
            unless_unlisted(&yahoo, empty, &spelled, &symbol).await?;
            if empty {
                return Err(VendorError::NoSource(format!(
                    "yahoo: no {word} for {symbol}"
                )));
            }
            Ok(vec![got])
        }
        DataProduct::Statistics => {
            let got = page("open_interest", by_symbol()).await?;
            let empty = typed::<Option<i64>>(&got)?.is_none();
            unless_unlisted(&yahoo, empty, &spelled, &symbol).await?;
            Ok(vec![got])
        }
        DataProduct::News => {
            let limit = ask.limit.unwrap_or(25);
            let got = page("news", vec![spelled.clone().into(), limit.into()]).await?;
            let empty = typed::<Vec<crate::Story>>(&got)?.is_empty();
            unless_unlisted(&yahoo, empty, &spelled, &symbol).await?;
            Ok(vec![got])
        }
        other => Err(VendorError::NoSource(format!(
            "yahoo serves no {}",
            other.wire()
        ))),
    }
}

/// The first day of `ask`'s span and the day past its last, `YYYY-MM-DD`:
/// the client's `end` is excluded.
fn calendar_days(ask: &Unit) -> Result<(String, String), VendorError> {
    let (Some(from), Some(to)) = (ask.from, ask.to) else {
        return Err(VendorError::Vendor("from and to are required".into()));
    };
    let day = |at: i64| chrono::DateTime::from_timestamp(at, 0).map(|t| t.date_naive());
    let (Some(first), Some(past)) = (day(from), day(to - 1).and_then(|d| d.succ_opt())) else {
        return Err(VendorError::Ask(format!("no days in [{from}, {to})")));
    };
    Ok((first.to_string(), past.to_string()))
}

/// The calls of `ask` off Yahoo's market calendars over `[from, to)`: the
/// market's earnings, its splits (Yahoo has no dividends calendar) or its
/// offerings.
async fn calendar_pages(
    yahoo: &crate::Client,
    cx: &Cx,
    ask: &Unit,
) -> Result<Vec<Page>, VendorError> {
    let (start, end) = calendar_days(ask)?;
    let kind = match ask.product {
        DataProduct::Earnings => "earnings",
        DataProduct::CorporateActions => "splits",
        DataProduct::Ipos => "ipos",
        other => {
            return Err(VendorError::NoSource(format!(
                "yahoo reads no market-wide {}",
                other.wire()
            )));
        }
    };
    cx.call(async {
        yahoo
            .calendar_pages(kind, &start, &end)
            .await
            .map_err(trading_err)
    })
    .await
}

/// The formats [`parse`] reads.
const FORMATS: [&str; 12] = [
    crate::SEARCH_FORMAT,
    crate::SCREENER_FORMAT,
    crate::INSTRUMENT_FORMAT,
    crate::FUNDAMENTALS_FORMAT,
    crate::STATISTICS_FORMAT,
    crate::NEWS_FORMAT,
    crate::EARNINGS_FORMAT,
    crate::ESTIMATES_FORMAT,
    crate::RATINGS_FORMAT,
    crate::CORPORATE_ACTIONS_FORMAT,
    crate::IPOS_FORMAT,
    crate::CHAINS_FORMAT,
];

/// The body [`raw_read`]'s `pages` answer `ask`: a live read's and a replay's
/// one parse, a body of `rows` each stamped `ts_utc` for the dated products.
///
/// # Errors
/// A format this does not read, or a body that is not its answer.
fn parse(format: &str, pages: &[Bytes], ask: &Unit, at_utc: i64) -> Result<Value, String> {
    use crate as y;
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let symbol = || {
        (ask.asked.as_ref())
            .map(Subject::key)
            .ok_or_else(|| "a symbol is required".to_string())
    };
    Ok(match format {
        y::SEARCH_FORMAT => {
            let rows: Vec<Value> = y::answer::<Vec<y::Found>>(pages)?
                .iter()
                .filter_map(|f| {
                    Some(
                        json!({ "symbol": taji_symbol(&f.symbol, &f.kind)?, "kind": f.kind,
                        "name": f.name, "exchange": f.exchange }),
                    )
                })
                .collect();
            json!({ "rows": rows })
        }
        y::SCREENER_FORMAT => {
            let mut body = screen_body(&y::answer::<Vec<y::Screened>>(pages)?);
            let scan = ask.words.get("scan").map_or("day_gainers", String::as_str);
            body["list"] = (HOTLISTS.iter())
                .find(|h| h.words.contains(&("scan", scan)))
                .map(|h| h.list)
                .into();
            body
        }
        y::INSTRUMENT_FORMAT => {
            let listing = (y::answer::<Vec<y::Listing>>(pages)?.into_iter().next())
                .filter(|l| l.time_zone.is_some())
                .ok_or("yahoo lists no such symbol")?;
            let mut row = json!({ "symbol": symbol()?, "quote_type": listing.quote_type,
            "exchange": listing.exchange, "exchange_name": listing.exchange_name,
            "currency": listing.currency, "market_state": listing.market_state,
            "time_zone": listing.time_zone, "tradeable": listing.tradeable,
            "first_trade_utc": listing.first_trade_utc, "expire_utc": listing.expire_utc });
            // `NQ=F` states the contract it trades as (`underlyingSymbol`,
            // `NQZ26.CME`) and that contract's last day (`expireDate`).
            if matches!(ask.asked, Some(Subject::Continuous { .. })) {
                row["trades_as"] = (listing.front.as_deref())
                    .and_then(|front| front.split('.').next())
                    .and_then(|contract| Subject::of_row(InstrumentClass::Future, contract).ok())
                    .map(|contract| contract.to_string())
                    .into();
                row["until"] = (listing.expire_utc)
                    .and_then(|at| day(at, "UTC"))
                    .map(|date| date.to_string())
                    .into();
            }
            json!({ "rows": [row] })
        }
        y::CHAINS_FORMAT => return chain_answer(pages, ask, at_utc),
        y::FUNDAMENTALS_FORMAT => fundamentals_body(ask, pages)?.0,
        y::STATISTICS_FORMAT => {
            let rows: Vec<Value> = y::answer::<Option<i64>>(pages)?
                .map(|n| json!({ "open_interest": n }))
                .into_iter()
                .collect();
            json!({ "symbol": symbol()?, "rows": rows })
        }
        y::NEWS_FORMAT => inside(story_rows(&y::answer::<Vec<y::Story>>(pages)?), from, to),
        y::EARNINGS_FORMAT if ask.asked.is_none() => {
            let taji = |symbol: &str| taji_symbol(symbol, "EQUITY");
            let rows = y::listed::<y::Earning>(pages)?
                .iter()
                .filter_map(|(symbol, e)| {
                    Some(
                        json!({ "ts_utc": midnight(&e.day)?, "symbol": taji(symbol)?, "day": e.day,
                        "timing": e.timing, "estimate": e.estimate, "actual": e.actual,
                        "surprise_pct": e.surprise_pct }),
                    )
                })
                .collect();
            inside(rows, from, to)
        }
        y::EARNINGS_FORMAT => {
            let docs = y::answers::<Value>(pages)?;
            let earnings: Vec<y::Earning> = nth(&docs, 0)?;
            let actions: Actions = nth(&docs, 1)?;
            let mut rows = earning_body_rows(&symbol()?, &earnings, &actions.splits);
            // The page lists a release twice at times.
            rows.dedup();
            inside(rows, from, to)
        }
        y::ESTIMATES_FORMAT => {
            json!({ "rows": estimate_body_rows(ask, &symbol()?, &y::answer::<Vec<y::Estimate>>(pages)?) })
        }
        // Newest first here: the hub cuts to `limit` before it sorts.
        y::RATINGS_FORMAT => {
            let rows = rating_body_rows(&symbol()?, y::answer::<Vec<y::Rated>>(pages)?);
            let mut body = inside(rows, from, to);
            if let (Some(limit), Some(rows)) = (ask.limit, body["rows"].as_array_mut()) {
                rows.truncate(limit);
            }
            body
        }
        y::CORPORATE_ACTIONS_FORMAT if ask.asked.is_none() => {
            let taji = |symbol: &str| taji_symbol(symbol, "EQUITY");
            let rows = y::listed::<y::CalendarSplit>(pages)?
                .iter()
                .filter_map(|(symbol, split)| {
                    Some(
                        json!({ "ts_utc": midnight(&split.day)?, "kind": "split",
                        "symbol": taji(symbol)?, "day": split.day, "old": split.old, "new": split.new }),
                    )
                })
                .collect();
            inside(rows, from, to)
        }
        y::CORPORATE_ACTIONS_FORMAT => inside(
            action_rows(&symbol()?, &y::answer::<Actions>(pages)?),
            from,
            to,
        ),
        // Yahoo's query also matches a filing or amended date: the listing day
        // is the row's, a listing off the US venues dropped.
        y::IPOS_FORMAT => {
            let rows = y::listed::<y::Ipo>(pages)?
                .iter()
                .filter_map(|(symbol, i)| {
                    Some(json!({ "ts_utc": midnight(i.listing.as_deref()?)?,
                        "symbol": taji_symbol(symbol, "EQUITY")?, "company": i.company,
                        "exchange": i.exchange, "filed": i.filed, "amended": i.amended,
                        "listing": i.listing, "price_low": i.price_low, "price_high": i.price_high,
                        "offer_price": i.offer_price, "shares": i.shares, "currency": i.currency,
                        "deal_type": i.deal_type }))
                })
                .collect();
            inside(rows, from, to)
        }
        _ => return Err(format!("no parser for {format}")),
    })
}

/// The `i`th document of a joined body, as a `T`.
fn nth<T: serde::de::DeserializeOwned>(docs: &[Value], i: usize) -> Result<T, String> {
    let doc = docs.get(i).ok_or("yahoo: a call's answer is missing")?;
    serde_json::from_value(doc.clone()).map_err(|e| format!("yahoo answer: {e}"))
}

/// A `fundamentals` body of `pages`, and whether Yahoo stated nothing: a
/// statement's periods, or a snapshot's figures beside the `symbol` and
/// `kind`.
fn fundamentals_body(ask: &Unit, pages: &[Bytes]) -> Result<(Value, bool), String> {
    use crate as y;
    let kind = read::kind(ask).map_err(|e| e.to_string())?;
    let symbol = (ask.asked.as_ref())
        .map(Subject::key)
        .ok_or("a symbol is required")?;
    if !SNAPSHOTS.contains(&kind) {
        let got: y::Statements = y::answer(pages)?;
        let periods = |list: &[y::Period]| -> Vec<Value> {
            list.iter()
                .map(|p| json!({ "end": p.end, "lines": p.lines }))
                .collect()
        };
        let empty = got.annual.is_empty() && got.quarterly.is_empty();
        return Ok((
            json!({ "symbol": symbol, "kind": kind.word(), "currency": got.currency,
            "annual": periods(&got.annual), "quarterly": periods(&got.quarterly) }),
            empty,
        ));
    }
    let (mut body, empty) = match kind {
        FundamentalKind::Float => {
            let float = y::answer::<Vec<Info>>(pages)?
                .first()
                .and_then(|i| i.float_shares);
            (json!({ "float": float }), float.is_none())
        }
        FundamentalKind::ShortInterest => {
            let s: y::Shorts = y::answer(pages)?;
            let empty = s.shares.is_none() && s.prior_shares.is_none();
            (
                json!({ "shares": s.shares, "day": s.day, "prior_shares": s.prior_shares,
                    "prior_day": s.prior_day, "days_to_cover": s.days_to_cover,
                    "percent_of_float": s.percent_of_float }),
                empty,
            )
        }
        _ => {
            let a: y::Analyst = y::answer(pages)?;
            let empty = a.target.mean.is_none() && a.ratings.is_empty() && a.changes.is_empty();
            let t = &a.target;
            let ratings: Vec<Value> = a
                .ratings
                .iter()
                .map(|r| {
                    json!({ "period": r.period, "strong_buy": r.strong_buy, "buy": r.buy,
                    "hold": r.hold, "sell": r.sell, "strong_sell": r.strong_sell })
                })
                .collect();
            let changes: Vec<Value> = a
                .changes
                .iter()
                .map(|c| {
                    let mut row = change_row(&c.change);
                    row["day"] = json!(c.day);
                    row
                })
                .collect();
            (
                json!({ "target": { "current": t.current, "high": t.high, "low": t.low,
                    "mean": t.mean, "median": t.median }, "ratings": ratings, "changes": changes }),
                empty,
            )
        }
    };
    body["symbol"] = json!(symbol);
    body["kind"] = json!(kind.word());
    Ok((body, empty))
}

/// `change` as a body row, but when it was.
fn change_row(change: &crate::Change) -> Value {
    json!({ "firm": change.firm, "to_grade": change.to_grade, "from_grade": change.from_grade,
        "action": change.action, "target_action": change.target_action, "target": change.target,
        "prior_target": change.prior_target })
}

/// A [`change_row`]'s price target under `key`; Yahoo's 0 is none stated.
fn stated_target(row: &Value, key: &str) -> Option<Decimal> {
    px::from_json(&row[key]).filter(|t| t.is_sign_positive() && !t.is_zero())
}

/// A body of a screen's quotes in Yahoo's order; a listing Taji cannot spell
/// is dropped.
fn screen_body(got: &[crate::Screened]) -> Value {
    // A quote naming no type is the ask's, an equity; one Taji has no class
    // for keeps Yahoo's spelling for the read to name it `unnamed`.
    let rows: Vec<Value> = got
        .iter()
        .filter_map(|q| {
            let kind = q.quote_type.as_deref().unwrap_or("EQUITY");
            let symbol = match class_of(kind) {
                Some(_) => taji_symbol(&q.symbol, kind)?,
                None => q.symbol.clone(),
            };
            Some(
                json!({ "symbol": symbol, "quote_type": kind, "name": q.name,
                "last": q.last, "change": q.change, "change_pct": q.change_pct,
                "volume": q.volume, "market_cap": q.market_cap, "exchange": q.exchange }),
            )
        })
        .collect();
    json!({ "rows": rows })
}

/// Each Yahoo `statistics` body row: the open interest, known and dated when
/// fetched.
pub(crate) fn statistics_rows(raw: &Value, first_seen: i64) -> Vec<reference::statistics::Row> {
    let Some(at) = first_seen.checked_mul(1_000_000_000) else {
        return Vec::new();
    };
    let Some(symbol) = raw["symbol"].as_str() else {
        return Vec::new();
    };
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(reference::statistics::Row {
                symbol: symbol.to_string(),
                ts_event: at,
                ts_init: at,
                stat: Some(reference::Stat::OpenInterest),
                quantity: Some(px::from_json(&row["open_interest"])?),
                ..Default::default()
            })
        })
        .collect()
}

/// A body of the `rows` stamped inside `[from, to)`.
fn inside(rows: Vec<Value>, from: i64, to: i64) -> Value {
    let inside = |row: &Value| {
        row["ts_utc"]
            .as_i64()
            .is_some_and(|ts| (from..to).contains(&ts))
    };
    json!({ "rows": rows.into_iter().filter(inside).collect::<Vec<_>>() })
}

/// `got` as body rows, each at its publish instant, its tickers in Taji's
/// spelling (one it has none of is dropped).
fn story_rows(got: &[crate::Story]) -> Vec<Value> {
    got.iter()
        .map(|s| {
            let symbols: Vec<String> = s
                .symbols
                .iter()
                .filter_map(|t| {
                    let kind = match t {
                        _ if t.starts_with('^') => "INDEX",
                        _ if t.ends_with("-USD") => "CRYPTOCURRENCY",
                        _ => "EQUITY",
                    };
                    taji_symbol(t, kind)
                })
                .collect();
            json!({ "ts_utc": s.time, "id": s.id, "symbols": symbols, "title": s.title,
            "publisher": s.publisher, "url": s.url, "image_url": s.image_url, "kind": s.kind })
        })
        .collect()
}

/// Each Yahoo `news` body row, knowable when published (Yahoo states no
/// update instant). Yahoo states no summary, body or author.
pub(crate) fn news_rows(raw: &Value, _first_seen: i64) -> Vec<reference::news::Row> {
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let text = |key: &str| row[key].as_str().map(str::to_string);
            let published_utc = row["ts_utc"].as_i64()?;
            Some(reference::news::Row {
                id: text("id")?,
                symbols: row["symbols"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect(),
                knowable_utc: published_utc,
                published_utc,
                updated_utc: None,
                headline: text("title")?,
                summary: None,
                body: None,
                url: text("url"),
                author: None,
                source: text("publisher"),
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

/// Each Yahoo `ipos` body row, known when fetched: `dealtype` `Expected` is
/// `expected`, any other word (none measured) a null status.
pub(crate) fn ipos_rows(raw: &Value, first_seen: i64) -> Vec<reference::ipos::Row> {
    let date = |v: &Value| {
        v.as_str()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
    };
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let text = |key: &str| row[key].as_str().map(str::to_string);
            let status =
                (row["deal_type"].as_str() == Some("Expected")).then(|| "expected".to_string());
            Some(reference::ipos::Row {
                symbol: text("symbol")?,
                item: String::new(),
                knowable_utc: first_seen,
                company: text("company"),
                exchange: row["exchange"]
                    .as_str()
                    .map(brokerage::details::exchange_word),
                status,
                filed_date: date(&row["filed"]),
                amended_date: date(&row["amended"]),
                listing_date: date(&row["listing"]),
                price_low: px::from_json(&row["price_low"]),
                price_high: px::from_json(&row["price_high"]),
                offer_price: px::from_json(&row["offer_price"]),
                shares: px::from_json(&row["shares"]),
                currency: text("currency"),
                provider: None,
            })
        })
        .collect()
}

/// The `feed` of a Yahoo chain: OPRA, 15 minutes late (help.yahoo.com/kb/SLN2310.html).
const DELAYED_FEED: &str = "delayed";

/// One Yahoo contract as a chain row: bid, ask, last, volume, open interest
/// and IV as served, a side of 0 (no book) absent and with it, where neither
/// side stands, the IV: Yahoo then states a placeholder (0.5, 0.25, 0.125, …,
/// 0.00001). Its last print is dated and it has no quote time (Yahoo states
/// none); mid and greeks stay the kernel's.
fn chain_row(underlying: &str, c: &crate::Contract) -> Option<ChainRow> {
    let mut row = ChainRow::listing(underlying, &c.contract)?;
    let side = |v: Option<f64>| dec(v.filter(|v| *v > 0.0));
    row.bid = side(c.bid);
    row.ask = side(c.ask);
    row.last = dec(c.last);
    row.volume = c.volume.and_then(|v| u64::try_from(v).ok());
    row.open_interest = c.open_interest.and_then(|v| u64::try_from(v).ok());
    row.iv = dec(c.iv).filter(|_| row.bid.is_some() || row.ask.is_some());
    row.last_ts = c
        .last_trade
        .and_then(|at| jiff::Timestamp::from_second(at).ok());
    Some(row)
}

/// A period ending `end` as its fiscal year and quarter, off a fiscal year
/// ending in month `last` (Yahoo's month ends): the year is the one its
/// fiscal year ends in, a quarter `None` for a year or for an end off the
/// fiscal quarters.
fn fiscal(end: NaiveDate, last: u32, period: Period) -> (Option<i64>, Option<i64>) {
    use chrono::Datelike;
    let year = i64::from(end.year()) + i64::from(end.month() > last);
    let offset = (end.month() + 11 - last) % 12;
    let quarter =
        (period == Period::Quarterly && offset % 3 == 2).then(|| i64::from(offset / 3 + 1));
    (Some(year), quarter)
}

/// The statement rows a [`read`] `fundamentals` body holds: one per line and
/// period, Yahoo's annual and quarterly, signed as EDGAR's
/// ([`brokerage::reference::Line::signed`]), in the fiscal year and quarter its latest
/// annual period's month closes, none without one. Yahoo states no filing
/// date and serves the statements as they stand, so each is known when
/// fetched. A money line is in the body's `currency` (`financialCurrency`),
/// its value null where Yahoo states none.
pub(crate) fn fundamentals_rows(raw: &Value, first_seen: i64) -> Vec<reference::fundamentals::Row> {
    use chrono::Datelike;
    let (Some(symbol), Some(kind)) = (
        raw["symbol"].as_str(),
        raw["kind"].as_str().and_then(FundamentalKind::of_word),
    ) else {
        return Vec::new();
    };
    if SNAPSHOTS.contains(&kind) {
        return snapshot_rows(raw, symbol, kind, first_seen);
    }
    let end = |p: &Value| {
        p["end"]
            .as_str()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
    };
    let last = end(&raw["annual"][0]).map(|d| d.month());
    let currency = raw["currency"]
        .as_str()
        .and_then(reference::Currency::of_code);
    let mut rows = Vec::new();
    for (period, key) in [(Period::Annual, "annual"), (Period::Quarterly, "quarterly")] {
        for p in raw[key].as_array().into_iter().flatten() {
            let Some(day) = end(p) else { continue };
            let (year, quarter) = last.map_or((None, None), |last| fiscal(day, last, period));
            let stated = LINES
                .iter()
                .filter(|(k, ..)| *k == kind)
                .map(|(_, line, name)| (*line, dec(p["lines"][*name].as_f64())));
            let other = (kind == FundamentalKind::Income)
                .then(|| (Line::TotalOtherIncomeExpense, other_income(&p["lines"])));
            for (line, value) in stated.chain(other) {
                let Some(value) = value else {
                    continue;
                };
                let money = line.unit().currency().is_some();
                rows.push(reference::fundamentals::Row {
                    symbol: symbol.to_string(),
                    knowable_utc: first_seen,
                    kind: Some(kind),
                    period: Some(period),
                    period_end_date: Some(day),
                    fiscal_year: year,
                    fiscal_quarter: quarter,
                    line: Some(line),
                    value: (!money || currency.is_some()).then(|| line.signed(value)),
                    unit: Some(currency.map_or(line.unit(), |c| line.unit_in(c))),
                    ..Default::default()
                });
            }
        }
    }
    rows
}

/// Other income as every source states it, pretax less operating income
/// ("Non-operating income, total"): Yahoo's `OtherIncomeExpense`
/// leaves out its `NetNonOperatingInterestIncomeExpense`.
fn other_income(lines: &Value) -> Option<Decimal> {
    let line = |name: &str| dec(lines[name].as_f64());
    Some(line("PretaxIncome")? - line("OperatingIncome")?)
}

/// Each Yahoo `search` body row in Yahoo's order, in Taji's spelling (one
/// it has none of was dropped in the read), its class and kind off Yahoo's
/// quote type, known when fetched.
pub(crate) fn search_rows(raw: &Value, first_seen: i64) -> Vec<reference::search::Row> {
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let (class, kind) = match row["kind"].as_str()? {
                "EQUITY" => ("equity", "stock"),
                "ETF" => ("equity", "etf"),
                "MUTUALFUND" => ("equity", "fund"),
                "INDEX" => ("index", "index"),
                "FUTURE" => ("future", "future"),
                "CRYPTOCURRENCY" => ("crypto", "crypto"),
                "OPTION" => ("option", "option"),
                _ => return None,
            };
            let text = |key: &str| row[key].as_str().map(str::to_string);
            Some(reference::search::Row {
                symbol: text("symbol")?,
                knowable_utc: first_seen,
                provider: Some(provider().wire().into()),
                name: text("name"),
                class: Some(class.into()),
                kind: Some(kind.into()),
                exchange: row["exchange"]
                    .as_str()
                    .map(brokerage::details::exchange_word),
                ..reference::search::Row::default()
            })
        })
        .collect()
}

/// `symbol`'s quote now: Yahoo's bid and ask, and its last price as a print
/// at the regular session's last instant, at `priceHint` decimals. `delayed`
/// is `exchangeDataDelayedBy > 0`. Yahoo's sizes state no unit and are not
/// served.
async fn quote(source: &Yahoo, cx: &Cx, item: &Subject, now: i64) -> Result<Pair, VendorError> {
    let (symbol, spelled) = (&item.key(), spelled(item)?);
    let Some(class) = item.class().filter(|c| *c != InstrumentClass::Option) else {
        return option_quote(source, cx, symbol, now).await;
    };
    let yahoo = source.client()?;
    let got = one_quote(&yahoo, cx, &spelled).await?;
    let empty = got.last.is_none() && got.bid.is_none() && got.ask.is_none();
    unless_unlisted(&yahoo, empty, &spelled, symbol).await?;
    Ok(quote_pair(symbol, class, &got, now))
}

/// `spelled`'s quote, every figure `None` where Yahoo lists none.
async fn one_quote(
    yahoo: &crate::Client,
    cx: &Cx,
    spelled: &str,
) -> Result<crate::Quote, VendorError> {
    let got = cx
        .call(async { (yahoo.quotes(&[spelled.to_string()]).await).map_err(trading_err) })
        .await?;
    Ok(got
        .into_iter()
        .find(|q| q.symbol == spelled)
        .unwrap_or_default())
}

/// `items`' quotes as [`quote`] states each, off one request; an item Yahoo
/// lists none of is left out.
async fn quotes_now(
    source: &Yahoo,
    cx: &Cx,
    class: InstrumentClass,
    items: &[Subject],
    now: i64,
) -> Result<Vec<(Subject, Result<Pair, ReadError>)>, VendorError> {
    let spelled: HashMap<String, &Subject> = (items.iter())
        .filter_map(|item| Some((spelled(item).ok()?, item)))
        .collect();
    let symbols: Vec<String> = spelled.keys().cloned().collect();
    let yahoo = source.client()?;
    let got = cx
        .call(async { yahoo.quotes(&symbols).await.map_err(trading_err) })
        .await?;
    Ok(got
        .iter()
        .filter_map(|q| {
            let item = *spelled.get(&q.symbol)?;
            Some((item.clone(), Ok(quote_pair(&item.key(), class, q, now))))
        })
        .collect())
}

/// The equity `item`'s forming day off its quote's `regularMarket*` figures,
/// for the session opening at `open`.
async fn forming_day(
    source: &Yahoo,
    cx: &Cx,
    item: &Subject,
    open: i64,
) -> Result<Option<Day>, VendorError> {
    let spelled = spelled(item)?;
    let yahoo = source.client()?;
    Ok(day_of(&one_quote(&yahoo, cx, &spelled).await?, open))
}

/// The quote's regular-session figures where `time` falls in the session
/// opening at `open` (before the open they are still the day before's), at
/// `priceHint` decimals; `as_of` is `time`. The volume is the regular session's
/// only, as sent.
fn day_of(got: &crate::Quote, open: i64) -> Option<Day> {
    let time = got.time?;
    if bar_start(time, Timeframe::Daily) != bar_start(open, Timeframe::Daily) {
        return None;
    }
    let dp = got
        .price_hint
        .and_then(|hint| u32::try_from(hint).ok())
        .unwrap_or(2);
    let px = |v: Option<f64>| dec(v).map(|d| d.round_dp(dp));
    Some(Day {
        bar: OHLCV {
            time: bar_start(time, Timeframe::Daily),
            open: px(got.open)?,
            high: px(got.high)?,
            low: px(got.low)?,
            close: px(got.close)?,
            volume: Decimal::from(got.volume?),
            ..OHLCV::default()
        },
        provider: provider(),
        as_of: time,
    })
}

/// Every contract Yahoo lists under `underlying` expiring on `expiry`, as
/// chain rows; empty only for a symbol Yahoo lists no options of.
async fn expiry_rows(
    cx: &Cx,
    yahoo: &crate::Client,
    underlying: &str,
    expiry: Date,
) -> Result<Vec<ChainRow>, VendorError> {
    // A chain row's underlying is untyped text: `$SPX`, `SPX.X` and an
    // `INDEX_ROOTS` index are the index.
    let bare = brokerage::chain::bare_underlying(underlying);
    let spelled = underlying.trim().to_uppercase();
    let index = spelled.starts_with('$')
        || spelled.ends_with(".X")
        || (brokerage::chain::INDEX_ROOTS.iter()).any(|(index, _)| *index == bare);
    let class = if index {
        InstrumentClass::Index
    } else {
        InstrumentClass::Equity
    };
    let ticker = chain_ticker((&bare, class)).map_err(VendorError::NoSource)?;
    let day = expiry.to_string();
    let got = cx
        .call(async { yahoo.chain(&ticker, &day, &day).await.map_err(trading_err) })
        .await?;
    unless_unlisted(yahoo, got.rows.is_empty(), &ticker, underlying).await?;
    Ok(got
        .rows
        .iter()
        .filter_map(|c| chain_row(underlying, c))
        .collect())
}

/// Each leg's bid, ask, last, volume, open interest and IV off its expiry's
/// chain, one call per underlying and expiry; a contract Yahoo lists none of
/// stays a listing.
async fn quote_legs(source: &Yahoo, cx: &Cx, rows: &mut [ChainRow]) -> Result<(), VendorError> {
    let yahoo = source.client()?;
    let mut chains: BTreeMap<(String, Date), Vec<ChainRow>> = BTreeMap::new();
    for row in rows {
        let key = (row.underlying.clone(), row.expiry);
        if !chains.contains_key(&key) {
            let listed = expiry_rows(cx, &yahoo, &row.underlying, row.expiry).await?;
            chains.insert(key.clone(), listed);
        }
        if let Some(got) = chains[&key].iter().find(|c| c.contract == row.contract) {
            row.bid = got.bid;
            row.ask = got.ask;
            row.last = got.last;
            row.volume = got.volume;
            row.open_interest = got.open_interest;
            row.iv = got.iv;
            row.last_ts = got.last_ts;
        }
    }
    Ok(())
}

/// The option `symbol`'s book, last print and IV off its expiry's chain
/// ([`option_pair`]); `NotListed` where Yahoo lists no such contract.
async fn option_quote(
    source: &Yahoo,
    cx: &Cx,
    symbol: &str,
    now: i64,
) -> Result<Pair, VendorError> {
    let yahoo = source.client()?;
    let listing = ChainRow::listing("", symbol)
        .ok_or_else(|| VendorError::NoSource(format!("yahoo spells no {symbol}")))?;
    let listed = expiry_rows(cx, &yahoo, &listing.root, listing.expiry).await?;
    let row = listed
        .into_iter()
        .find(|c| c.contract == listing.contract)
        .ok_or_else(|| VendorError::NotListed {
            provider: provider(),
            symbol: symbol.to_string(),
        })?;
    Ok(option_pair(symbol, &row, now))
}

/// `row`, a chain row of the option `symbol`, as its quote and last print,
/// both delayed as the chain is ([`DELAYED_FEED`]).
fn option_pair(symbol: &str, row: &ChainRow, now: i64) -> Pair {
    let of = (symbol, InstrumentClass::Option, provider());
    let at = |t: Option<jiff::Timestamp>| t.and_then(|t| i64::try_from(t.as_nanosecond()).ok());
    let quote = ticks::quote_tick(of, [row.bid, row.ask, None, None], (None, now), Some(true));
    let trade = row
        .last
        .and_then(|price| ticks::trade_tick(of, (price, None), (at(row.last_ts), now), Some(true)));
    (quote, trade)
}

/// `got` as `symbol`'s book and last print, with the regular session's day; a
/// future's is left out, Yahoo's own reads stating two previous closes for it
/// (README § Options and futures), and a coin's, whose change is over the last
/// 24 hours where its day, stream and bars are the UTC one.
fn quote_pair(symbol: &str, class: InstrumentClass, got: &crate::Quote, now: i64) -> Pair {
    let of = (symbol, class, provider());
    let dp = got
        .price_hint
        .and_then(|hint| u32::try_from(hint).ok())
        .unwrap_or(2);
    let px = |v: Option<f64>| dec(v).map(|d| d.round_dp(dp));
    // Yahoo states a side nobody quotes, both while the market is shut, as 0.
    let side = |v: Option<f64>| px(v.filter(|v| *v != 0.0));
    let delayed = got.delayed_by.map(|minutes| minutes > 0);
    let quote = ticks::quote_tick(
        of,
        [side(got.bid), side(got.ask), None, None],
        (None, now),
        delayed,
    );
    let day = match class {
        InstrumentClass::Future | InstrumentClass::Crypto => [None; 3],
        _ => [
            // Yahoo's own can be a session older than the one its change is from.
            px((got.last.zip(got.change))
                .map_or(got.prev_close, |(last, change)| Some(last - change))),
            px(got.change),
            dec(got.change_pct).map(|pct| pct.round_dp(4)),
        ],
    };
    let quote = QuoteTick::with_day(quote, of, day, now, delayed);
    let trade = px(got.last).and_then(|price| {
        let at = got.time.map(|s| match class {
            // Its closing print, stamped a second or more late, is the close's.
            InstrumentClass::Equity => regular_close(s).map_or(s, |close| s.min(close)),
            _ => s,
        });
        let at = at.map(|s| s * 1_000_000_000);
        ticks::trade_tick(of, (price, None), (at, now), delayed)
    });
    (quote, trade)
}

/// The regular close of the US equities session on `s`'s New York date.
fn regular_close(s: i64) -> Option<i64> {
    let at = jiff::Timestamp::from_second(s).ok()?;
    session_at(SessionCalendar::UsEquities, at).map(|session| session.close.as_second())
}

/// The `(time, price)` keys a stream remembers: a repeat of one is no print.
const SEEN: usize = 32;

/// A print this far behind its receipt is delayed (measured: real time
/// 0.7-8.9 s, `ESZ26.CME` 601 s).
const DELAYED_NS: i64 = 60_000_000_000;

/// `ask`'s prints off Yahoo's streamer as trades, never a quote: the stream
/// holds no book. A continuous future (`ES=F`) streams nothing:
/// [`VendorError::NoContinuous`].
fn open_ticks(
    source: &Yahoo,
    cx: &Cx,
    ask: &TickAsk,
    tx: TickTx,
) -> Result<AbortHandle, VendorError> {
    if !matches!(ask.product, DataProduct::Quotes | DataProduct::Trades) {
        return Err(VendorError::NoSource(format!(
            "yahoo streams no {}",
            ask.product.wire()
        )));
    }
    if matches!(ask.asked, Subject::Continuous { .. }) {
        return Err(VendorError::NoContinuous(
            "yahoo streams no continuous future".into(),
        ));
    }
    source.client()?;
    let spelled = spelled(&ask.asked)?;
    let (stream, symbol, class) = (source.stream.clone(), ask.asked.key(), ask.class);
    Ok(cx.spawn(async move {
        let rx = stream.subscribe(&spelled);
        if let Some(end) = relay_ticks(rx, &tx, &symbol, class).await.0 {
            let _ = tx.send(end);
        }
    }))
}

async fn relay_ticks(
    mut rx: broadcast::Receiver<crate::stream::Pricing>,
    tx: &TickTx,
    symbol: &str,
    class: InstrumentClass,
) -> (Option<TickEvent>, u64) {
    let mut seen = VecDeque::with_capacity(SEEN);
    let mut lagged = 0u64;
    loop {
        match rx.recv().await {
            Ok(p) => {
                let now = ticks::now_ns();
                if let Some(trade) = print(symbol, class, &p, now, &mut seen)
                    && tx.send(TickEvent::Trade(trade)).is_err()
                {
                    return (None, lagged);
                }
            }
            Err(broadcast::error::RecvError::Lagged(n)) => {
                lagged = lagged.saturating_add(n);
                log::warn!("yahoo tick relay lagged by {n} frames for {symbol}");
            }
            Err(broadcast::error::RecvError::Closed) => {
                return (
                    Some(TickEvent::Lapsed("the yahoo stream closed".into())),
                    lagged,
                );
            }
        }
    }
}

/// One frame of `symbol` taken at `now` as its print, `None` where it
/// repeats a `(time, price)` in `seen`: the price rounded to `price_hint`
/// (as stated where none is), the size `last_size` but a coin's (its day
/// volume), `delayed` whether `time` is over a minute behind `now`.
pub fn print(
    symbol: &str,
    class: InstrumentClass,
    p: &crate::stream::Pricing,
    now: i64,
    seen: &mut VecDeque<(i64, Decimal)>,
) -> Option<TradeTick> {
    // A float32's shortest decimal: 100.1 for 100.0999984741211.
    let stated: Decimal = p.price.to_string().parse().ok()?;
    let price = match p.price_hint.and_then(|hint| u32::try_from(hint).ok()) {
        Some(dp) => stated.round_dp(dp),
        None => stated,
    };
    if price <= Decimal::ZERO || seen.contains(&(p.time, price)) {
        return None;
    }
    if seen.len() == SEEN {
        seen.pop_front();
    }
    seen.push_back((p.time, price));
    let at = p.time.checked_mul(1_000_000)?;
    let size = (class != InstrumentClass::Crypto)
        .then_some(p.last_size)
        .flatten()
        .map(Decimal::from);
    ticks::trade_tick(
        (symbol, class, provider()),
        (price, size),
        (Some(at), now),
        Some(now - at > DELAYED_NS),
    )
}

/// Midnight UTC of a `YYYY-MM-DD`.
fn midnight(day: &str) -> Option<i64> {
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    Some(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

/// `got` as body rows of `symbol`, each at its ex-date. Yahoo divides a
/// dividend by every split on or after its ex-date: such a dividend is served
/// as Yahoo states it, flagged `split_restated`.
fn action_rows(symbol: &str, got: &Actions) -> Vec<Value> {
    let splits = got.splits.iter().filter_map(|split| {
        Some(
            json!({ "ts_utc": midnight(&split.day)?, "kind": "split", "symbol": symbol,
            "day": split.day, "ratio": split.ratio }),
        )
    });
    let dividends = got.dividends.iter().filter_map(|dividend| {
        Some(
            json!({ "ts_utc": midnight(&dividend.day)?, "kind": "dividend",
            "symbol": symbol, "day": dividend.day, "currency": got.currency,
            "amount": dividend.amount,
            "split_restated": got.splits.iter().any(|split| split.day >= dividend.day) }),
        )
    });
    let mut rows: Vec<Value> = splits.chain(dividends).collect();
    rows.sort_by_key(|row| row["ts_utc"].as_i64());
    rows
}

/// Each Yahoo `corporate_actions` body row: knowable at the end of its
/// ex-date or when fetched, whichever is first; the market calendar's split
/// from its `old` shares to its `new`, a symbol's split of `ratio` new shares
/// per old forward from 1 to it, reverse from its inverse to 1.
pub(crate) fn corporate_actions_rows(
    raw: &Value,
    first_seen: i64,
) -> Vec<reference::corporate_actions::Row> {
    use reference::Caev;
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let (kind, symbol, day) = (
                row["kind"].as_str()?,
                row["symbol"].as_str()?,
                row["day"].as_str()?,
            );
            let date = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok();
            let mut out = reference::corporate_actions::Row {
                id: format!("yahoo:{symbol}:{kind}:{day}"),
                symbol: symbol.to_string(),
                knowable_utc: knowable(None, date, first_seen).min(first_seen),
                ex_date: date,
                ..reference::corporate_actions::Row::default()
            };
            match kind {
                "dividend" => {
                    out.caev = Some(Caev::Dvca);
                    out.amount = px::from_json(&row["amount"]);
                    out.currency = row["currency"].as_str().map(str::to_string);
                }
                "split" => {
                    let whole = |v: f64| px::from_f64(v).map(|d| d.round_dp(6).normalize());
                    let (from, to) = match (row["old"].as_f64(), row["new"].as_f64()) {
                        (Some(old), Some(new)) => (whole(old)?, whole(new)?),
                        _ => {
                            let ratio = row["ratio"].as_f64().filter(|r| *r > 0.0)?;
                            if ratio >= 1.0 {
                                (Decimal::ONE, whole(ratio)?)
                            } else {
                                (whole(1.0 / ratio)?, Decimal::ONE)
                            }
                        }
                    };
                    let caev = if to >= from { Caev::Splf } else { Caev::Splr };
                    out.caev = Some(caev);
                    out.effective_date = date;
                    out.ratio_from = Some(from);
                    out.ratio_to = Some(to);
                }
                _ => return None,
            }
            Some(out)
        })
        .collect()
}

/// `got` as body rows of `symbol`, a release with a split on or after its date
/// flagged `split_restated`.
fn earning_body_rows(symbol: &str, got: &[crate::Earning], splits: &[crate::Split]) -> Vec<Value> {
    got.iter()
        .filter_map(|e| {
            Some(
                json!({ "ts_utc": midnight(&e.day)?, "symbol": symbol, "day": e.day,
                "timing": e.timing, "estimate": e.estimate, "actual": e.actual,
                "surprise_pct": e.surprise_pct, "revenue_estimate": e.revenue_estimate,
                "split_restated": splits.iter().any(|split| split.day >= e.day) }),
            )
        })
        .collect()
}

/// Each Yahoo `earnings` body row, its `timing` Yahoo's ([`crate::Earning`]).
/// Known at its date's end, or when fetched if sooner: the page's hour is
/// rounded down ("4 PM" for 16:30), so it would date the report before it
/// was out.
pub(crate) fn earnings_rows(raw: &Value, first_seen: i64) -> Vec<reference::earnings::Row> {
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let date = NaiveDate::parse_from_str(row["day"].as_str()?, "%Y-%m-%d").ok()?;
            Some(reference::earnings::Row {
                symbol: row["symbol"].as_str()?.to_string(),
                knowable_utc: knowable(None, Some(date), first_seen).min(first_seen),
                report_date: Some(date),
                timing: row["timing"].as_str().map(str::to_string),
                eps_estimate: px::from_json(&row["estimate"]),
                eps_actual: px::from_json(&row["actual"]),
                eps_surprise_pct: px::from_json(&row["surprise_pct"]),
                revenue_estimate: px::from_json(&row["revenue_estimate"]),
                ..reference::earnings::Row::default()
            })
        })
        .collect()
}

/// `got`'s figures of `symbol` as body rows, one per period and line, of the
/// ask's `period` where it names one; a figure no analyst states is no row.
fn estimate_body_rows(ask: &Unit, symbol: &str, got: &[crate::Estimate]) -> Vec<Value> {
    let asked = ask.words.get("period").map(String::as_str);
    let mut rows = Vec::new();
    for estimate in got {
        let period = match estimate.period.as_deref().and_then(|p| p.chars().last()) {
            Some('q') => Period::Quarterly.word(),
            Some('y') => Period::Annual.word(),
            _ => continue,
        };
        let Some(end) = &estimate.end else { continue };
        if asked.is_some_and(|asked| asked != period) {
            continue;
        }
        for (line, of) in [
            (EstimateLine::Eps, &estimate.eps),
            (EstimateLine::Revenue, &estimate.revenue),
        ] {
            let stated = of.low.or(of.mean).or(of.high).is_some() && of.analysts != Some(0);
            if stated {
                rows.push(json!({ "symbol": symbol, "period": period, "end": end,
                    "line": line.word(), "low": of.low, "mean": of.mean, "high": of.high,
                    "analysts": of.analysts, "currency": of.currency }));
            }
        }
    }
    rows
}

/// Each Yahoo `estimates` body row, known when fetched.
pub(crate) fn estimates_rows(raw: &Value, first_seen: i64) -> Vec<reference::estimates::Row> {
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(reference::estimates::Row {
                symbol: row["symbol"].as_str()?.to_string(),
                knowable_utc: first_seen,
                period: Some(Period::of_word(row["period"].as_str()?)?),
                period_end_date: Some(row["end"].as_str()?.parse().ok()?),
                line: Some(EstimateLine::of_word(row["line"].as_str()?)?),
                low: px::from_json(&row["low"]),
                mean: px::from_json(&row["mean"]),
                high: px::from_json(&row["high"]),
                analysts: row["analysts"].as_i64(),
                unit: (row["currency"].as_str())
                    .and_then(reference::Currency::of_code)
                    .map(reference::Unit::Money),
                ..reference::estimates::Row::default()
            })
        })
        .collect()
}

/// `got` as body rows of `symbol`, newest first, each at its instant; one
/// naming no firm is no row.
fn rating_body_rows(symbol: &str, mut got: Vec<crate::Rated>) -> Vec<Value> {
    got.sort_by_key(|rated| std::cmp::Reverse(rated.at));
    (got.iter())
        .filter(|rated| rated.change.firm.is_some())
        .map(|rated| {
            let mut row = change_row(&rated.change);
            row["ts_utc"] = json!(rated.at);
            row["symbol"] = json!(symbol);
            row
        })
        .collect()
}

/// Each Yahoo `ratings` body row, knowable at its instant.
pub(crate) fn ratings_rows(raw: &Value) -> Vec<reference::ratings::Row> {
    let action = |word: &str| {
        Some(match word {
            "up" => RatingAction::Upgrade,
            "down" => RatingAction::Downgrade,
            "init" => RatingAction::Initiate,
            "main" => RatingAction::Maintain,
            "reit" => RatingAction::Reiterate,
            _ => return None,
        })
    };
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let text = |key: &str| row[key].as_str().map(str::to_string);
            let at = row["ts_utc"].as_i64()?;
            Some(reference::ratings::Row {
                symbol: text("symbol")?,
                knowable_utc: at,
                date: day(at, "America/New_York"),
                firm: text("firm")?,
                action: row["action"].as_str().and_then(action),
                grade_from: text("from_grade"),
                grade_to: text("to_grade"),
                target_from: stated_target(row, "prior_target"),
                target_to: stated_target(row, "target"),
                ..reference::ratings::Row::default()
            })
        })
        .collect()
}

type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// Yahoo as the hub's bars client: 1m, 5m, 30m and daily, split-adjusted alone, an
/// equity's extended session too. An option's session ends at 23:59, so its
/// day's bar waits for midnight.
pub struct YahooBars(pub Arc<crate::Client>);

const SPLIT_ONLY: &str = "yahoo states split-adjusted bars alone";

impl YahooBars {
    /// Yahoo's answer to a bars ask as it entered Rust, `prepost` the extended
    /// session's minutes too.
    async fn raw(
        &self,
        item: Subject,
        timeframe: Timeframe,
        (start, end): (i64, i64),
        adjustment: Adjustment,
        prepost: bool,
    ) -> Result<Raw, BrokerageError> {
        if adjustment != Adjustment::Split {
            return Err(BrokerageError::Provider(SPLIT_ONLY.into()));
        }
        if timeframe == Timeframe::FourHour && item.class() == Some(InstrumentClass::Future) {
            return Err(BrokerageError::Provider(
                "yahoo's futures 4h bars count from a UTC grid, not the Globex open; fold from 30m"
                    .into(),
            ));
        }
        let interval = Interval::of(timeframe).ok_or_else(|| {
            BrokerageError::Provider(format!(
                "yahoo serves 1m, 5m, 30m, 1h, 4h and daily bars, not {timeframe}"
            ))
        })?;
        let spelled = spell(&item).map_err(BrokerageError::Provider)?;
        let got = self
            .0
            .bars_raw(&spelled, interval, start, end, prepost)
            .await
            .map_err(brokerage_err)?;
        Ok(Raw {
            format: crate::BARS_FORMAT,
            request: got.request,
            pages: vec![Bytes::from(got.body)],
        })
    }

    /// [`Self::raw`] parsed as the hub parses a kept pull.
    async fn read(
        &self,
        item: Subject,
        timeframe: Timeframe,
        span: (i64, i64),
        adjustment: Adjustment,
        prepost: bool,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        let raw = self.raw(item, timeframe, span, adjustment, prepost).await?;
        crate::parse_bars(
            raw.format,
            &raw.pages,
            timeframe,
            span,
            taji_plugin::clock::now().as_second(),
        )
        .map_err(BrokerageError::Provider)
    }
}

/// Whether `session`'s minutes come with the extended hours.
fn prepost_of(session: EquitySession) -> Result<bool, BrokerageError> {
    match session {
        EquitySession::Regular => Ok(false),
        EquitySession::Extended => Ok(true),
        other => Err(unserved_session(other)),
    }
}

impl HistoricalData for YahooBars {
    fn get_bars(&self, _: &Subject, _: Timeframe, _: i64, _: i64) -> Answer<'_, Vec<OHLCV>> {
        Box::pin(async { Err(BrokerageError::Provider(SPLIT_ONLY.into())) })
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Answer<'_, Vec<OHLCV>> {
        Box::pin(self.read(item.clone(), timeframe, (start, end), adjustment, false))
    }

    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Answer<'_, Vec<OHLCV>> {
        match prepost_of(session) {
            Ok(prepost) => {
                Box::pin(self.read(item.clone(), timeframe, (start, end), adjustment, prepost))
            }
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn get_bars_session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Option<RawBars<'_>> {
        Some(match prepost_of(session) {
            Ok(prepost) => {
                Box::pin(self.raw(item.clone(), timeframe, (start, end), adjustment, prepost))
            }
            Err(e) => Box::pin(async move { Err(e) }),
        })
    }

    fn listed(&self, item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        let spelled = spell(item).ok();
        Box::pin(async move {
            let info = self.0.info(&[spelled?]).await.ok()?;
            Some(info.first().is_some_and(listed))
        })
    }

    /// Its reads run one at a time on one Python thread, so more chunks queue.
    fn reach_share(&self, _: &Subject) -> usize {
        1
    }
}

fn dec(value: Option<f64>) -> Option<Decimal> {
    value.and_then(|v| v.to_string().parse().ok())
}

/// The day `at` falls on in `tz`, UTC where `tz` is not a zone.
fn day(at: i64, tz: &str) -> Option<NaiveDate> {
    let at = jiff::Timestamp::from_second(at).ok()?;
    let date = at.in_tz(tz).map_or_else(
        |_| at.to_zoned_datetime(jiff::tz::TimeZone::UTC).date(),
        |z| z.date(),
    );
    NaiveDate::from_ymd_opt(
        i32::from(date.year()),
        u32::try_from(date.month()).ok()?,
        u32::try_from(date.day()).ok()?,
    )
}

/// The class Yahoo's `quoteType` names; `None` for one Taji has no class
/// for (`ECNQUOTE`).
fn class_of(quote_type: &str) -> Option<InstrumentClass> {
    use InstrumentClass as C;
    Some(match quote_type {
        "EQUITY" | "ETF" | "MUTUALFUND" => C::Equity,
        "INDEX" => C::Index,
        "FUTURE" => C::Future,
        "CRYPTOCURRENCY" => C::Crypto,
        "CURRENCY" => C::Forex,
        "OPTION" => C::Option,
        _ => return None,
    })
}

/// The kind Yahoo's `quoteType` names, in Taji's word.
fn kind(quote_type: &str) -> Option<String> {
    use brokerage::details::Kind;
    let kind = match quote_type {
        "EQUITY" => Kind::Stock,
        "ETF" => Kind::Etf,
        "MUTUALFUND" => Kind::Fund,
        "INDEX" => Kind::Index,
        "FUTURE" => Kind::Future,
        "CRYPTOCURRENCY" => Kind::Crypto,
        "OPTION" => Kind::Option,
        _ => return None,
    };
    serde_json::to_value(kind)
        .ok()?
        .as_str()
        .map(str::to_string)
}

/// The display word for a Yahoo exchange code; `None` for one it has no
/// word for (an index's `SNP`, a coin's `CCC`).
fn exchange(code: &str) -> Option<&'static str> {
    match code {
        "NMS" | "NGM" | "NCM" => Some("NASDAQ"),
        "NYQ" => Some("NYSE"),
        "PCX" | "ASE" => Some("AMEX"),
        "BATS" => Some("CBOE"),
        "CME" => Some("CME"),
        "CBT" => Some("CBOT"),
        "NYM" => Some("NYMEX"),
        "CMX" => Some("COMEX"),
        _ => None,
    }
}

/// `info`'s row for `symbol`, known at `now`. The ex-dividend instant is the
/// day's midnight UTC; an earnings window already started is no next one.
pub(crate) fn details_row(symbol: &str, info: &Info, now: i64) -> Row {
    let tz = info.time_zone.as_deref().unwrap_or("UTC");
    Row {
        symbol: symbol.into(),
        knowable_utc: now,
        name: info.name.clone().or_else(|| info.short_name.clone()),
        kind: info.quote_type.as_deref().and_then(kind),
        exchange: info.exchange.as_deref().and_then(exchange).map(Into::into),
        currency: info.currency.as_deref().map(str::to_ascii_uppercase),
        country: (info.country.as_deref() == Some("United States")).then(|| "US".into()),
        sector: info.sector.clone(),
        industry: info.industry.clone(),
        description: info.summary.clone(),
        homepage: info.website.clone(),
        headquarters: match (&info.city, &info.state) {
            (Some(city), Some(state)) => Some(format!("{city}, {state}")),
            (city, state) => city.clone().or_else(|| state.clone()),
        },
        ceo: info.ceo.clone(),
        employees: info.employees,
        session_time_zone: info.time_zone.clone(),
        price_decimals: info.price_hint,
        market_cap: dec(info.market_cap),
        pe: dec(info.pe),
        pb: dec(info.pb),
        eps_ttm: dec(info.eps_ttm),
        beta: dec(info.beta),
        shares_outstanding: dec(info.shares_outstanding),
        float: dec(info.float_shares),
        high_52w: dec(info.high_52w),
        low_52w: dec(info.low_52w),
        avg_volume_10d: dec(info.avg_volume_10d),
        avg_volume_3m: dec(info.avg_volume_3m),
        dividend_yield: dec(info.dividend_yield),
        dividend_per_share: dec(info.dividend_rate),
        ex_dividend_date: info.ex_dividend_utc.and_then(|at| day(at, "UTC")),
        next_earnings: info
            .earnings_utc
            .filter(|at| *at > now)
            .and_then(|at| day(at, tz)),
        ..Row::default()
    }
}

/// The `fundamentals` kinds Yahoo states as one snapshot of `info`, its
/// analyst tables and its screens, not as statements.
const SNAPSHOTS: &[FundamentalKind] = &[
    FundamentalKind::Float,
    FundamentalKind::ShortInterest,
    FundamentalKind::Analyst,
];

/// Where Yahoo is asked a hotlist it ranks: after every provider that ranks
/// it, its rows state price, change and volume.
const HOTLIST_RANK: u8 = 4;

/// The hotlists Yahoo ranks over every US listing: its predefined equity
/// screens (yfinance `screener/screener.py:22`), `day_gainers` and
/// `day_losers` by percent change, `most_actives` by share volume.
pub(crate) const HOTLISTS: &[Hotlist] = &[
    Hotlist {
        list: "percent_change_gainers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "day_gainers")],
    },
    Hotlist {
        list: "percent_change_losers",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "day_losers")],
    },
    Hotlist {
        list: "share_volume_leaders",
        market: read::EVERY_US,
        rank: HOTLIST_RANK,
        words: &[("scan", "most_actives")],
    },
];

/// Yahoo's predefined equity screens: the rest of its predefined queries
/// screen funds and ETFs.
const SCANS: [&str; 9] = [
    "aggressive_small_caps",
    "day_gainers",
    "day_losers",
    "growth_technology_stocks",
    "most_actives",
    "most_shorted_stocks",
    "small_cap_gainers",
    "undervalued_growth_stocks",
    "undervalued_large_caps",
];

/// Each Yahoo `screener` body row ranked in Yahoo's order, known when
/// fetched, its item off its `quote_type` and its `list` the body's hotlist.
pub(crate) fn screener_rows(raw: &Value, first_seen: i64) -> Vec<reference::screener::Row> {
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .zip(1_i64..)
        .filter_map(|(row, rank)| {
            let symbol = row["symbol"].as_str()?;
            Some(reference::screener::Row {
                rank,
                symbol: symbol.to_string(),
                item: row["quote_type"]
                    .as_str()
                    .map(|kind| read::stated_item(class_of(kind), kind, symbol))
                    .unwrap_or_default(),
                knowable_utc: first_seen,
                name: row["name"].as_str().map(str::to_string),
                last: px::from_json(&row["last"]),
                change: px::from_json(&row["change"]),
                change_pct: px::from_json(&row["change_pct"]),
                volume: px::from_json(&row["volume"]),
                list: read::text(&raw["list"]),
                trade_count: None,
            })
        })
        .collect()
}

/// Each Yahoo `instrument` body row, known when fetched. `tradable` stays
/// null: Yahoo's `tradeable` is its own trading flag (false for AAPL) and
/// `marketState` states no halt. An expiry is a dated future's alone; a continuous one's contract is its
/// `trades_as`.
pub(crate) fn instrument_rows(raw: &Value, first_seen: i64) -> Vec<reference::instrument::Row> {
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let symbol = row["symbol"].as_str()?.to_string();
            let tz = row["time_zone"].as_str().unwrap_or("UTC");
            let dated = brokerage::is_dated_future(&symbol);
            Some(reference::instrument::Row {
                knowable_utc: first_seen,
                item: row["quote_type"]
                    .as_str()
                    .map(|word| read::stated_item(class_of(word), word, &symbol))
                    .unwrap_or_default(),
                class: row["quote_type"]
                    .as_str()
                    .and_then(class_of)
                    .map(|class| class.wire().into()),
                kind: row["quote_type"].as_str().and_then(kind),
                exchange: row["exchange"].as_str().and_then(exchange).map(Into::into),
                currency: row["currency"].as_str().map(str::to_ascii_uppercase),
                listed_date: row["first_trade_utc"].as_i64().and_then(|at| day(at, tz)),
                expiry_date: row["expire_utc"]
                    .as_i64()
                    .filter(|_| dated)
                    .and_then(|at| day(at, "UTC")),
                symbol,
                ..reference::instrument::Row::default()
            })
        })
        .collect()
}

/// A snapshot `raw` body as `fundamentals` rows. `float` and `analyst`'s mean,
/// low and high target and its counts of this month's views, a strong one with
/// its side's, are known when fetched. `analyst` adds a `target_price` row per grade
/// change that states a target, known the day after its grade date (Massive's
/// shape).
/// `short_interest` is the month's figure and the one before, each known two
/// weeks after its settlement day as Massive's is (FINRA publishes about seven
/// business days later), never at it; the month's row is followed by its
/// `days_to_cover` (Yahoo's `shortRatio`).
fn snapshot_rows(
    raw: &Value,
    symbol: &str,
    kind: FundamentalKind,
    first_seen: i64,
) -> Vec<reference::fundamentals::Row> {
    let row = |line: Line, value, knowable_utc, end| reference::fundamentals::Row {
        symbol: symbol.to_string(),
        knowable_utc,
        kind: Some(kind),
        period: Some(Period::Snapshot),
        period_end_date: end,
        line: Some(line),
        value: Some(value),
        unit: Some(line.unit()),
        ..Default::default()
    };
    match kind {
        FundamentalKind::Float => px::from_json(&raw["float"])
            .map(|float| row(Line::Float, float, first_seen, None))
            .into_iter()
            .collect(),
        FundamentalKind::ShortInterest => [("shares", "day"), ("prior_shares", "prior_day")]
            .into_iter()
            .enumerate()
            .flat_map(|(i, (shares, day))| {
                let end = raw[day]
                    .as_str()
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
                let published = end.and_then(|d| d.checked_add_days(chrono::Days::new(14)));
                let at = knowable(None, published, first_seen).min(first_seen);
                let interest = px::from_json(&raw[shares])
                    .map(|value| row(Line::ShortInterest, value, at, end));
                let days = (i == 0)
                    .then(|| px::from_json(&raw["days_to_cover"]))
                    .flatten()
                    .map(|value| row(Line::DaysToCover, value, at, end));
                interest.into_iter().chain(days)
            })
            .collect(),
        FundamentalKind::Analyst => {
            let targets = [
                (Line::TargetPrice, "mean"),
                (Line::TargetLow, "low"),
                (Line::TargetHigh, "high"),
            ]
            .into_iter()
            .filter_map(|(line, key)| Some((line, stated_target(&raw["target"], key)?)));
            let views = (raw["ratings"].as_array().into_iter().flatten())
                .find(|month| month["period"] == "0m")
                .map(|month| {
                    let count =
                        |keys: &[&str]| keys.iter().filter_map(|k| month[*k].as_i64()).sum();
                    [
                        (Line::AnalystBuy, count(&["strong_buy", "buy"])),
                        (Line::AnalystHold, count(&["hold"])),
                        (Line::AnalystSell, count(&["sell", "strong_sell"])),
                    ]
                })
                .filter(|views| views.iter().any(|(_, count): &(Line, i64)| *count > 0))
                .into_iter()
                .flatten()
                .map(|(line, count)| (line, Decimal::from(count)));
            let now = (targets.chain(views)).map(|(line, v)| row(line, v, first_seen, None));
            // One row per firm action at its own target; none states a
            // reiteration's 0.
            let changes = raw["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    let target = stated_target(c, "target")?;
                    let day = c["day"]
                        .as_str()
                        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())?;
                    let at = knowable(None, Some(day), first_seen).min(first_seen);
                    Some(row(Line::TargetPrice, target, at, None))
                });
            now.chain(changes).collect()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use taji_plugin::vendor::brokerage::read::Filled;
    use taji_trading::hub::{Hub, fake};

    use super::*;

    /// `rows`, what a fixture decodes of `class` and `product`, fill what [`FACTS`] declares.
    pub(crate) fn holds<R: Filled>(class: InstrumentClass, product: DataProduct, rows: &[R]) {
        taji_plugin::vendor::assert_fills(&FACTS, class, product, rows.iter().flat_map(R::filled));
    }

    #[test]
    fn every_headline_name_is_one_event() {
        let mut seen = std::collections::BTreeSet::new();
        for (_, names) in HEADLINE {
            for name in *names {
                assert!(seen.insert(*name), "{name} twice");
                let bare = name.trim().trim_end_matches('*').trim_end();
                assert_eq!(bare, *name, "{name} carries no *");
            }
        }
    }

    /// A client whose every call is refused: a seat no read asks.
    fn unasked() -> crate::Client {
        let refused = |_: &str, name: &str, _: &Value| {
            Err(taji_python::CallError::Worker(format!(
                "yahoo.{name} was asked"
            )))
        };
        crate::Client::stubbed(taji_python::Worker::fake(refused), "")
    }

    /// Yahoo's futures 4h counts from a UTC grid, not Globex's 18:00 open: the
    /// ask is refused before any request, though its interval map takes 4h.
    #[tokio::test]
    async fn a_futures_4h_ask_is_refused_unsent() {
        let bars = YahooBars(Arc::new(unasked()));
        let future = Subject::Continuous {
            spelling: "@ES".into(),
        };
        for session in [EquitySession::Regular, EquitySession::Extended] {
            let refused = bars
                .get_bars_session(
                    &future,
                    Timeframe::FourHour,
                    1_793_000_000,
                    1_793_086_400,
                    Adjustment::Split,
                    session,
                )
                .await;
            let Err(BrokerageError::Provider(why)) = refused else {
                panic!("{session:?}: {refused:?}");
            };
            assert!(why.contains("UTC grid"), "{why}");
        }
    }

    /// `ES=F` streams nothing: a continuous's prints are refused
    /// `NoContinuous`, for the hub to stream the contract it trades as.
    #[tokio::test]
    async fn a_continuous_streams_nothing_and_says_so() {
        let (_tmp, store) = fake::store();
        let hub = Hub::sourced(
            Vec::new(),
            Vec::new(),
            tokio::runtime::Handle::current(),
            store,
        );
        let (tx, _rx) = taji_plugin::vendor::tick_channel(16);
        let ask = TickAsk {
            class: InstrumentClass::Future,
            product: DataProduct::Trades,
            asked: Subject::Continuous {
                spelling: "@ES".into(),
            },
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: Default::default(),
            session: EquitySession::H24,
        };
        let refused = Yahoo::default().open_ticks(&fake::cx(&hub, provider()), &ask, tx);
        assert!(
            matches!(&refused, Err(VendorError::NoContinuous(_))),
            "{refused:?}"
        );
    }

    /// A bars read of an item Yahoo cannot spell is one it serves none of, so a
    /// reader past every source hears `not_served`; one it spells keeps the vendor's words.
    #[test]
    fn bars_of_an_item_yahoo_spells_not_are_not_served() {
        let refused = || BrokerageError::Provider("yahoo spells no $GEX".into());
        let gex = Subject::of_row(InstrumentClass::Index, "$GEX").expect("an index");
        let spx = Subject::of_row(InstrumentClass::Index, "$SPX").expect("an index");
        let said = Yahoo::default().error(&gex, refused());
        assert!(
            matches!(&said, VendorError::NoSource(why) if why == "yahoo spells no $GEX"),
            "{said:?}"
        );
        let said = Yahoo::default().error(&spx, refused());
        assert!(matches!(&said, VendorError::Vendor(_)), "{said:?}");
    }

    /// An empty answer is a refusal where `info` names no time zone, a true
    /// empty where it does; a non-empty answer never asks.
    #[test]
    fn an_empty_answer_for_an_unlisted_symbol_is_a_refusal() {
        let stub = Info {
            symbol: "ZZZZQ".into(),
            ..Info::default()
        };
        let known = Info {
            time_zone: Some("America/New_York".into()),
            ..stub.clone()
        };
        assert!(matches!(
            refuse_unlisted(true, std::slice::from_ref(&stub), "ZZZZQ"),
            Err(VendorError::NotListed { provider: p, symbol }) if p == provider() && symbol == "ZZZZQ"
        ));
        assert!(refuse_unlisted(true, &[], "ZZZZQ").is_err());
        assert!(refuse_unlisted(true, &[known], "AAPL").is_ok());
        assert!(refuse_unlisted(false, &[stub], "ZZZZQ").is_ok());
    }

    #[test]
    fn a_story_maps_to_a_news_row_knowable_when_published() {
        let story = crate::Story {
            id: "da2b3a81".into(),
            title: "Berkshire's tech bets".into(),
            publisher: Some("Motley Fool".into()),
            url: Some("https://finance.yahoo.com/a.html".into()),
            time: 1_793_133_300,
            kind: Some("STORY".into()),
            image_url: None,
            symbols: vec![
                "BRK-B".into(),
                "^GSPC".into(),
                "AAPL.TO".into(),
                "BTC-USD".into(),
                "AAPL".into(),
            ],
        };
        let rows = story_rows(&[story]);
        assert_eq!(
            rows[0]["symbols"],
            json!(["BRK.B", "$SPX", "BTC/USD", "AAPL"])
        );
        let rows = news_rows(&json!({ "rows": rows }), 0);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        holds(InstrumentClass::Equity, DataProduct::News, &rows);
        assert_eq!(
            (row.published_utc, row.knowable_utc, row.updated_utc),
            (1_793_133_300, 1_793_133_300, None)
        );
        assert_eq!(row.symbols, ["BRK.B", "$SPX", "BTC/USD", "AAPL"]);
        assert_eq!(
            (row.headline.as_str(), row.source.as_deref()),
            ("Berkshire's tech bets", Some("Motley Fool"))
        );
        assert_eq!(
            (&row.summary, &row.body, &row.author),
            (&None, &None, &None)
        );
    }

    #[test]
    fn an_option_row_quotes_its_book_last_and_iv() {
        let c = crate::Contract {
            contract: "AAPL261030C00200000".into(),
            last_trade: Some(1_793_133_300),
            last: Some(7.4),
            bid: Some(7.3),
            ask: Some(7.6),
            volume: Some(12),
            open_interest: Some(340),
            iv: Some(0.31),
        };
        let row = chain_row("AAPL", &c).expect("an OCC contract");
        let (quote, trade) = option_pair("AAPL261030C00200000", &row, 5);
        holds(
            InstrumentClass::Option,
            DataProduct::Quotes,
            &[(quote.clone(), trade.clone())],
        );
        let quote = quote.expect("a book");
        assert_eq!(
            (quote.bid_price, quote.ask_price),
            (dec(Some(7.3)), dec(Some(7.6)))
        );
        let trade = trade.expect("a print");
        assert_eq!(trade.ts_event, Some(1_793_133_300_000_000_000));
        // Regression (2026-12-16): the chain's book is 15 minutes late, and
        // the option's quote off it said nothing.
        assert_eq!((quote.delayed, trade.delayed), (Some(true), Some(true)));
    }

    #[test]
    fn an_equitys_info_maps_to_its_row() {
        let info = Info {
            symbol: "BRK-B".into(),
            market_cap: Some(1_000_000_000_000.0),
            pe: Some(25.5),
            float_shares: Some(2_150_000_000.0),
            high_52w: Some(400.5),
            dividend_yield: Some(0.5),
            dividend_rate: Some(1.0),
            ex_dividend_utc: Some(1_786_320_000),
            // 20:00 UTC, 15:00 in New York the same day.
            earnings_utc: Some(1_793_649_600),
            employees: Some(150_000),
            ceo: Some("Mr. Timothy D. Cook".into()),
            time_zone: Some("America/New_York".into()),
            price_hint: Some(2),
            name: Some("Berkshire Hathaway Inc.".into()),
            quote_type: Some("EQUITY".into()),
            exchange: Some("NYQ".into()),
            currency: Some("USD".into()),
            sector: Some("Financial Services".into()),
            industry: Some("Insurance - Diversified".into()),
            summary: Some("Berkshire Hathaway Inc., together with its subsidiaries.".into()),
            website: Some("https://www.berkshirehathaway.com".into()),
            city: Some("Omaha".into()),
            state: Some("NE".into()),
            country: Some("United States".into()),
            ..Info::default()
        };
        let row = details_row("BRK.B", &info, 1_793_000_000);
        holds(
            InstrumentClass::Equity,
            DataProduct::Details,
            std::slice::from_ref(&row),
        );
        let d = |s: &str| s.parse::<Decimal>().ok();
        assert_eq!(
            (row.symbol.as_str(), row.knowable_utc),
            ("BRK.B", 1_793_000_000)
        );
        assert_eq!(
            (row.market_cap, row.pe, row.high_52w),
            (d("1000000000000"), d("25.5"), d("400.5"))
        );
        assert_eq!(
            (row.dividend_yield, row.dividend_per_share),
            (d("0.5"), d("1"))
        );
        assert_eq!(row.ex_dividend_date, NaiveDate::from_ymd_opt(2026, 8, 10));
        assert_eq!(row.next_earnings, NaiveDate::from_ymd_opt(2026, 11, 2));
        assert_eq!(
            (row.employees, row.price_decimals),
            (Some(150_000), Some(2))
        );
        assert_eq!(row.session_time_zone.as_deref(), Some("America/New_York"));
        let s = |v: &Option<String>| v.clone();
        assert_eq!(
            (
                s(&row.name),
                s(&row.kind),
                s(&row.exchange),
                s(&row.currency)
            ),
            (
                Some("Berkshire Hathaway Inc.".into()),
                Some("stock".into()),
                Some("NYSE".into()),
                Some("USD".into())
            )
        );
        assert_eq!(
            (s(&row.sector), s(&row.industry), s(&row.headquarters)),
            (
                Some("Financial Services".into()),
                Some("Insurance - Diversified".into()),
                Some("Omaha, NE".into())
            )
        );
        assert_eq!(
            (s(&row.homepage), s(&row.country)),
            (
                Some("https://www.berkshirehathaway.com".into()),
                Some("US".into())
            )
        );
        // Past the window's start there is no next earnings.
        assert_eq!(
            details_row("BRK.B", &info, 1_793_649_600).next_earnings,
            None
        );
    }

    /// An index, a future and a coin each map the columns Yahoo states for
    /// its class, and none of the equity-only ones.
    #[test]
    fn info_maps_for_an_index_a_future_and_a_coin() {
        let d = |s: &str| s.parse::<Decimal>().ok();
        let index = Info {
            symbol: "^GSPC".into(),
            high_52w: Some(5_000.5),
            low_52w: Some(4_000.5),
            avg_volume_10d: Some(2_300_000_000.0),
            avg_volume_3m: Some(2_100_000_000.0),
            time_zone: Some("America/New_York".into()),
            price_hint: Some(2),
            name: Some("S&P 500".into()),
            quote_type: Some("INDEX".into()),
            exchange: Some("SNP".into()),
            currency: Some("USD".into()),
            ..Info::default()
        };
        let row = details_row("SPX", &index, 1_793_000_000);
        holds(
            InstrumentClass::Index,
            DataProduct::Details,
            std::slice::from_ref(&row),
        );
        // SNP names no exchange.
        assert_eq!(
            (row.name.as_deref(), row.kind.as_deref(), row.exchange),
            (Some("S&P 500"), Some("index"), None)
        );
        assert_eq!(
            (row.session_time_zone.as_deref(), row.price_decimals),
            (Some("America/New_York"), Some(2))
        );
        assert_eq!(
            (row.high_52w, row.low_52w, row.avg_volume_3m),
            (d("5000.5"), d("4000.5"), d("2100000000"))
        );
        assert_eq!((row.market_cap, row.pe, row.ceo), (None, None, None));

        let future = Info {
            symbol: "ES=F".into(),
            high_52w: Some(5_100.5),
            low_52w: Some(4_100.25),
            avg_volume_10d: Some(1_200_000.0),
            time_zone: Some("America/New_York".into()),
            price_hint: Some(2),
            underlying_symbol: Some("ESZ26.CME".into()),
            short_name: Some("E-Mini S&P 500 Dec 26".into()),
            quote_type: Some("FUTURE".into()),
            exchange: Some("CME".into()),
            ..Info::default()
        };
        let row = details_row("@ES", &future, 1_793_000_000);
        holds(
            InstrumentClass::Future,
            DataProduct::Details,
            std::slice::from_ref(&row),
        );
        assert_eq!(row.symbol, "@ES");
        assert_eq!(
            (
                row.name.as_deref(),
                row.kind.as_deref(),
                row.exchange.as_deref()
            ),
            (Some("E-Mini S&P 500 Dec 26"), Some("future"), Some("CME"))
        );
        assert_eq!(
            (row.high_52w, row.avg_volume_10d, row.price_decimals),
            (d("5100.5"), d("1200000"), Some(2))
        );
        assert_eq!(
            (row.employees, row.eps_ttm, row.market_cap),
            (None, None, None)
        );

        let coin = Info {
            symbol: "BTC-USD".into(),
            market_cap: Some(2_150_000_000_000.0),
            high_52w: Some(100_000.5),
            low_52w: Some(50_000.5),
            avg_volume_10d: Some(70_000_000_000.0),
            time_zone: Some("UTC".into()),
            price_hint: Some(2),
            name: Some("Bitcoin USD".into()),
            quote_type: Some("CRYPTOCURRENCY".into()),
            exchange: Some("CCC".into()),
            website: Some("https://bitcoin.org/".into()),
            ..Info::default()
        };
        let row = details_row("BTC/USD", &coin, 1_793_000_000);
        holds(
            InstrumentClass::Crypto,
            DataProduct::Details,
            std::slice::from_ref(&row),
        );
        assert_eq!(
            (row.kind.as_deref(), row.exchange, row.homepage.as_deref()),
            (Some("crypto"), None, Some("https://bitcoin.org/"))
        );
        assert_eq!(
            (
                row.market_cap,
                row.low_52w,
                row.session_time_zone.as_deref()
            ),
            (d("2150000000000"), d("50000.5"), Some("UTC"))
        );
        assert_eq!((row.pe, row.ceo, row.dividend_yield), (None, None, None));
    }

    /// A 4-for-1 split is 1 to 4, a 1-for-10 is 10 to 1; each at its
    /// ex-date's end, or when fetched if sooner.
    #[test]
    fn dividends_and_splits_map_to_corporate_actions() {
        use reference::Caev;
        let got = Actions {
            dividends: vec![
                crate::Dividend {
                    day: "2020-05-08".into(),
                    amount: 0.25,
                },
                crate::Dividend {
                    day: "2020-11-06".into(),
                    amount: 0.25,
                },
            ],
            splits: vec![
                crate::Split {
                    day: "2020-08-31".into(),
                    ratio: 4.0,
                },
                crate::Split {
                    day: "2021-01-04".into(),
                    ratio: 0.1,
                },
            ],
            currency: Some("USD".into()),
        };
        let body = json!({ "rows": action_rows("AAPL", &got) });
        let seen = 2_000_000_000;
        let rows = corporate_actions_rows(&body, seen);
        let caevs: Vec<_> = rows.iter().map(|r| r.caev).collect();
        assert_eq!(
            caevs,
            [
                Some(Caev::Dvca),
                Some(Caev::Splf),
                Some(Caev::Dvca),
                Some(Caev::Splr)
            ]
        );
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        assert_eq!(
            (rows[0].amount, rows[2].amount),
            (Some(d("0.25")), Some(d("0.25")))
        );
        assert_eq!(
            (
                rows[1].ratio_from,
                rows[1].ratio_to,
                rows[3].ratio_from,
                rows[3].ratio_to
            ),
            (Some(d("1")), Some(d("4")), Some(d("10")), Some(d("1")))
        );
        assert_eq!(rows[1].effective_date, NaiveDate::from_ymd_opt(2020, 8, 31));
        // 2020-09-01 00:00 in New York.
        assert_eq!(rows[1].knowable_utc, 1_598_932_800);
        let after = Actions {
            dividends: vec![crate::Dividend {
                day: "2021-02-05".into(),
                amount: 0.25,
            }],
            ..got
        };
        let rows = corporate_actions_rows(&json!({ "rows": action_rows("AAPL", &after) }), seen);
        let last = rows.last().unwrap();
        assert_eq!(
            (last.amount, last.currency.as_deref()),
            (Some(d("0.25")), Some("USD"))
        );
        assert_eq!(last.id, "yahoo:AAPL:dividend:2021-02-05");
        let early = corporate_actions_rows(&body, 1);
        assert!(early.iter().all(|r| r.knowable_utc == 1));
        holds(
            InstrumentClass::Equity,
            DataProduct::CorporateActions,
            &rows,
        );
    }

    /// The market calendar's split is Yahoo's share counts as stated: a
    /// 3-for-2 is 2 to 3, a 1-for-8 is 8 to 1.
    #[test]
    fn a_market_split_keeps_yahoos_share_counts() {
        use reference::Caev;
        let body = json!({ "rows": [
            { "ts_utc": 1, "kind": "split", "symbol": "ABC", "day": "2026-10-26", "old": 2.0, "new": 3.0 },
            { "ts_utc": 1, "kind": "split", "symbol": "XYZ", "day": "2026-10-26", "old": 8.0, "new": 1.0 },
        ]});
        let rows = corporate_actions_rows(&body, 2_000_000_000);
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        let split = |i: usize| (rows[i].caev, rows[i].ratio_from, rows[i].ratio_to);
        assert_eq!(split(0), (Some(Caev::Splf), Some(d("2")), Some(d("3"))));
        assert_eq!(split(1), (Some(Caev::Splr), Some(d("8")), Some(d("1"))));
    }

    /// A release's timing and surprise in percent are Yahoo's, none where it
    /// states none; each known at its date's end in New York.
    #[test]
    fn earnings_map_on_their_new_york_date() {
        let body = json!({ "rows": [
            { "ts_utc": 1, "symbol": "AAPL", "day": "2026-07-30", "timing": "amc", "estimate": 1.5, "actual": 1.6, "surprise_pct": 6.71 },
            { "ts_utc": 2, "symbol": "AAPL", "day": "2026-10-29", "timing": "bmo", "estimate": 1.7, "actual": null },
            { "ts_utc": 3, "symbol": "AAPL", "day": "2026-11-02", "timing": null, "estimate": null, "actual": null, "revenue_estimate": 100_000_000_000_i64 },
        ]});
        let rows = earnings_rows(&body, 2_000_000_000);
        holds(InstrumentClass::Equity, DataProduct::Earnings, &rows);
        let timing: Vec<_> = rows.iter().map(|r| r.timing.as_deref()).collect();
        assert_eq!(timing, [Some("amc"), Some("bmo"), None]);
        // 2026-07-31 00:00 in New York.
        assert_eq!(rows[0].knowable_utc, 1_785_470_400);
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        assert_eq!(
            (rows[0].eps_estimate, rows[0].eps_actual, rows[1].eps_actual),
            (Some(d("1.5")), Some(d("1.6")), None)
        );
        assert_eq!(
            (rows[0].revenue_estimate, rows[2].revenue_estimate),
            (None, Some(d("100000000000")))
        );
        assert_eq!(
            (rows[0].eps_surprise, rows[0].eps_surprise_pct),
            (None, Some(d("6.71"))),
            "the dollars are the hub's to work out"
        );
        assert_eq!(rows[1].eps_surprise_pct, None);
    }

    /// An ask of `item`'s `product` under `words`.
    fn unit(product: DataProduct, item: &str, words: &[(&str, &str)]) -> Unit {
        Unit {
            product,
            class: InstrumentClass::Equity,
            asked: item.parse().ok(),
            from: None,
            to: None,
            limit: None,
            words: (words.iter())
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            refresh: false,
        }
    }

    /// `answer` as `yahoo.py`'s page of it.
    fn page_of(answer: &Value) -> [Bytes; 1] {
        [Bytes::from(
            json!({ "request": [], "answer": answer }).to_string(),
        )]
    }

    /// A period is a row a line, each figure in its own currency, known when
    /// fetched; `period` keeps its own, and Yahoo's zeros of 0 analysts, a
    /// figure of none and a period with no end are no row.
    #[test]
    fn estimates_are_a_row_a_period_and_line() {
        let of = |figures: [f64; 3], analysts: i64, currency: Value| {
            json!({ "low": figures[0], "mean": figures[1], "high": figures[2],
                "analysts": analysts, "currency": currency })
        };
        let none = json!({ "low": null, "mean": null, "high": null, "analysts": null,
            "currency": null });
        let zeros = of([0.0; 3], 0, Value::Null);
        let answer = json!([
            { "period": "0q", "end": "2026-12-31", "eps": of([1.5, 2.25, 3.0], 4, json!("USD")),
              "revenue": of([1e13, 1.25e13, 1.5e13], 5, json!("JPY")) },
            { "period": "+1q", "end": "2027-03-31", "eps": none, "revenue": zeros },
            { "period": "0y", "end": "2027-03-31", "eps": of([10.0, 11.5, 12.0], 6, Value::Null),
              "revenue": none },
            { "period": "+1y", "end": null, "eps": of([1.0, 2.0, 3.0], 7, json!("USD")),
              "revenue": zeros },
        ]);
        let read = |words: &[(&str, &str)]| {
            let ask = unit(DataProduct::Estimates, "equity:SYNA", words);
            let body = parse(crate::ESTIMATES_FORMAT, &page_of(&answer), &ask, 7).expect("parsed");
            estimates_rows(&body, 7)
        };
        let rows = read(&[]);
        holds(InstrumentClass::Equity, DataProduct::Estimates, &rows);
        let shown: Vec<_> = (rows.iter())
            .map(|r| {
                let figures = [r.low, r.mean, r.high].map(|v| v.expect("a figure").normalize());
                (
                    r.period.expect("a period").word(),
                    r.period_end_date.expect("an end").to_string(),
                    r.line.expect("a line").word(),
                    figures.map(|v| v.to_string()).join(" "),
                    r.analysts,
                    r.unit.map(|u| u.word().to_string()),
                )
            })
            .collect();
        let row = |period, end: &str, line, figures: &str, analysts, unit: Option<&str>| {
            let (end, figures) = (end.to_string(), figures.to_string());
            (
                period,
                end,
                line,
                figures,
                Some(analysts),
                unit.map(str::to_string),
            )
        };
        assert_eq!(
            shown,
            [
                row(
                    "quarterly",
                    "2026-12-31",
                    "eps",
                    "1.5 2.25 3",
                    4,
                    Some("usd")
                ),
                row(
                    "quarterly",
                    "2026-12-31",
                    "revenue",
                    "10000000000000 12500000000000 15000000000000",
                    5,
                    Some("jpy")
                ),
                row("annual", "2027-03-31", "eps", "10 11.5 12", 6, None),
            ]
        );
        assert!(
            (rows.iter()).all(|r| (r.symbol.as_str(), r.knowable_utc) == ("SYNA", 7)
                && (r.fiscal_year, r.fiscal_quarter) == (None, None))
        );
        let ends = |word: &str| -> Vec<Option<Period>> {
            read(&[("period", word)]).iter().map(|r| r.period).collect()
        };
        assert_eq!(ends("quarterly"), [Some(Period::Quarterly); 2]);
        assert_eq!(ends("annual"), [Some(Period::Annual)]);
    }

    /// An action is knowable at its instant and dated in New York; Yahoo's
    /// word for it is Taji's or null, a target of 0 and a blank grade not
    /// stated. Rows are the newest first whatever Yahoo's order, inside the
    /// span, at most `limit`.
    #[test]
    fn ratings_are_each_action_newest_first() {
        // 2026-10-02T01:30:00Z, the evening before in New York.
        let at = 1_790_904_600;
        let change = |at: i64, firm: Value, action: &str, targets: [f64; 2]| {
            json!({ "at": at, "firm": firm, "to_grade": "Buy", "from_grade": null,
                "action": action, "target_action": "", "target": targets[0],
                "prior_target": targets[1] })
        };
        let mut upgrade = change(at, json!("Up Co"), "up", [120.5, 100.0]);
        upgrade["from_grade"] = json!("Hold");
        let answer = json!([
            change(at - 40, json!("Reit Co"), "reit", [0.0, 0.0]),
            upgrade,
            change(at - 10, json!("Down Co"), "down", [90.0, 0.0]),
            change(at - 30, json!("Main Co"), "main", [0.0, 0.0]),
            change(at - 20, json!("Init Co"), "init", [0.0, 0.0]),
            change(at - 50, json!("Other Co"), "resumed", [0.0, 0.0]),
            change(at - 5, Value::Null, "main", [80.0, 80.0]),
        ]);
        let read = |from, to, limit| {
            let ask = Unit {
                from,
                to,
                limit,
                ..unit(DataProduct::Ratings, "equity:SYNA", &[])
            };
            let body = parse(crate::RATINGS_FORMAT, &page_of(&answer), &ask, 0).expect("parsed");
            ratings_rows(&body)
        };
        let rows = read(None, None, None);
        holds(InstrumentClass::Equity, DataProduct::Ratings, &rows);
        let actions: Vec<_> = (rows.iter())
            .map(|r| (r.firm.as_str(), r.action.map(RatingAction::word)))
            .collect();
        assert_eq!(
            actions,
            [
                ("Up Co", Some("upgrade")),
                ("Down Co", Some("downgrade")),
                ("Init Co", Some("initiate")),
                ("Main Co", Some("maintain")),
                ("Reit Co", Some("reiterate")),
                ("Other Co", None),
            ]
        );
        let d = |s: &str| s.parse::<Decimal>().ok();
        let first = &rows[0];
        assert_eq!(
            (first.symbol.as_str(), first.knowable_utc, first.date),
            ("SYNA", at, NaiveDate::from_ymd_opt(2026, 10, 1))
        );
        assert_eq!(
            (first.grade_from.as_deref(), first.grade_to.as_deref()),
            (Some("Hold"), Some("Buy"))
        );
        assert_eq!((first.target_from, first.target_to), (d("100"), d("120.5")));
        assert_eq!((rows[1].target_from, rows[1].target_to), (None, d("90")));
        assert_eq!((rows[2].target_to, &rows[2].grade_from), (None, &None));
        let firms = |from, to, limit| -> Vec<String> {
            (read(from, to, limit).into_iter().map(|r| r.firm)).collect()
        };
        assert_eq!(firms(None, None, Some(2)), ["Up Co", "Down Co"]);
        assert_eq!(
            firms(Some(at - 30), Some(at), Some(5)),
            ["Down Co", "Init Co", "Main Co"]
        );
    }

    /// Nothing stated is a refusal: of a symbol Yahoo does not list, and of
    /// one it lists that no analyst covers, each in its own words.
    #[tokio::test]
    async fn an_unlisted_and_an_uncovered_symbol_are_told_apart() {
        let worker = taji_python::Worker::fake(|_, _, call| {
            let args = call[1].as_str().unwrap_or_default();
            let answer = match call[0].as_str() {
                Some("info") => json!([{ "symbol": "",
                    "time_zone": args.contains("SYNF").then_some("America/New_York") }]),
                Some("estimates") if args.contains("SYNF") => {
                    let zeros = json!({ "low": 0.0, "mean": 0.0, "high": 0.0, "analysts": 0 });
                    json!([{ "period": "0y", "end": "2011-12-31", "eps": zeros, "revenue": zeros }])
                }
                _ => json!([]),
            };
            Ok(json!(
                json!({ "request": [], "answer": answer }).to_string()
            ))
        });
        let (_tmp, store) = fake::store();
        let yahoo = Arc::new(Yahoo::over(crate::Client::stubbed(worker, "")));
        let hub = Hub::sourced(
            Vec::new(),
            vec![yahoo.clone()],
            tokio::runtime::Handle::current(),
            store,
        );
        let cx = fake::cx(&hub, provider());
        yahoo.seat(&cx).expect("a seat");
        for product in [DataProduct::Estimates, DataProduct::Ratings] {
            let read = async |item| {
                (yahoo.raw_read(&cx, &unit(product, item, &[])).await)
                    .expect("a kept product")
                    .expect_err("nothing stated")
            };
            let unlisted = read("equity:ZZZZQ").await;
            assert!(
                matches!(&unlisted, VendorError::NotListed { symbol, .. } if symbol == "ZZZZQ"),
                "{unlisted:?}"
            );
            let uncovered = read("equity:SYNF").await;
            let said = format!("yahoo: no {} for SYNF", product.wire());
            assert!(
                matches!(&uncovered, VendorError::NoSource(why) if *why == said),
                "{uncovered:?}"
            );
        }
    }

    /// An offering listing outside the span is dropped (Yahoo matched its
    /// filing date); `Expected` is `expected`, another word a null status
    /// beside it; each known when fetched.
    #[test]
    fn ipos_map_by_listing_day_and_deal_type() {
        let day = midnight("2026-10-27").unwrap();
        let body = inside(
            vec![
                json!({ "ts_utc": day, "symbol": "MSGR", "company": "MSG Rangers Corp.",
                    "exchange": "NYSEArca", "listing": "2026-10-27", "price_low": 19.0,
                    "price_high": 21.0, "currency": "USD", "deal_type": "Expected" }),
                json!({ "ts_utc": day + 86_400, "symbol": "ODD", "listing": "2026-10-28",
                    "deal_type": "Rumored" }),
                json!({ "ts_utc": day + 30 * 86_400, "symbol": "LATE", "listing": "2026-11-26",
                    "filed": "2026-10-27", "deal_type": "Expected" }),
            ],
            day,
            day + 7 * 86_400,
        );
        let rows = ipos_rows(&body, 5);
        let got: Vec<_> = rows
            .iter()
            .map(|r| (r.symbol.as_str(), r.status.as_deref(), r.knowable_utc))
            .collect();
        assert_eq!(got, [("MSGR", Some("expected"), 5), ("ODD", None, 5)]);
        assert_eq!(rows[0].exchange.as_deref(), Some("AMEX"));
        assert_eq!(rows[0].price_low, Some(Decimal::from(19)));
        assert_eq!(rows[0].listing_date, NaiveDate::from_ymd_opt(2026, 10, 27));
        assert!(reference::ipos::to_batch(&rows).is_ok());
    }

    /// A screen's quotes rank in Yahoo's order, change in percent, a listing
    /// Taji cannot spell is dropped by the read (`taji_symbol`).
    #[test]
    fn screens_map_to_ranked_rows() {
        let body = json!({ "list": "percent_change_gainers", "rows": [
            { "symbol": "HRI", "name": "Example Holdings Inc.", "last": 100.5, "change": 10.5,
              "change_pct": 11.7, "volume": 1_000_000.0, "market_cap": 5.2e9, "exchange": "NYQ" },
            { "symbol": "NVDA", "last": 190.5 },
        ] });
        let rows = screener_rows(&body, 9);
        assert_eq!(
            rows.iter()
                .map(|r| (r.rank, r.symbol.as_str(), r.knowable_utc))
                .collect::<Vec<_>>(),
            [(1, "HRI", 9), (2, "NVDA", 9)]
        );
        assert_eq!(rows[0].change_pct, px::from_json(&json!(11.7)));
        assert_eq!(rows[0].volume, px::from_json(&json!(1_000_000.0)));
        assert_eq!(rows[0].list.as_deref(), Some("percent_change_gainers"));
        assert!(reference::screener::to_batch(&rows).is_ok());
        holds(InstrumentClass::Equity, DataProduct::Screener, &rows);
        assert_eq!(
            HOTLISTS.iter().map(|h| h.list).collect::<Vec<_>>(),
            [
                "percent_change_gainers",
                "percent_change_losers",
                "share_volume_leaders"
            ]
        );
        assert!(
            HOTLISTS
                .iter()
                .all(|h| taji_trading::hub::products::HOTLISTS.contains(&h.list)
                    && h.words.iter().all(|(_, scan)| SCANS.contains(scan)))
        );
    }

    /// Yahoo's `info` identity maps to the instrument row: class off the
    /// symbol, kind and exchange as `details` words them, a dated future's
    /// expiry, none of a continuous one's, and no `tradable` from Yahoo's own
    /// flag.
    #[test]
    fn instrument_rows_map_info_identity() {
        let body = json!({ "rows": [
            { "symbol": "AAPL", "quote_type": "EQUITY", "exchange": "NMS",
              "exchange_name": "NasdaqGS", "currency": "usd", "market_state": "REGULAR",
              "time_zone": "America/New_York", "tradeable": false, "first_trade_utc": 946_909_800 },
            { "symbol": "@ES", "quote_type": "FUTURE", "exchange": "CME", "currency": "USD",
              "time_zone": "America/New_York", "trades_as": "future:ESZ26", "expire_utc": 1_797_552_000 },
            { "symbol": "ESZ26", "quote_type": "FUTURE", "exchange": "CME",
              "time_zone": "America/New_York", "expire_utc": 1_797_552_000 },
            { "symbol": "BTC/USD", "quote_type": "CRYPTOCURRENCY", "exchange": "CCC",
              "time_zone": "UTC" },
        ] });
        let rows = instrument_rows(&body, 7);
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.symbol.as_str(),
                    r.class.as_deref(),
                    r.kind.as_deref(),
                    r.exchange.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("AAPL", Some("equity"), Some("stock"), Some("NASDAQ")),
                ("@ES", Some("future"), Some("future"), Some("CME")),
                ("ESZ26", Some("future"), Some("future"), Some("CME")),
                ("BTC/USD", Some("crypto"), Some("crypto"), None),
            ]
        );
        assert_eq!(rows[0].currency.as_deref(), Some("USD"));
        assert_eq!(rows[0].listed_date, NaiveDate::from_ymd_opt(2000, 1, 3));
        assert_eq!(rows[0].tradable, None);
        assert_eq!(rows[1].expiry_date, None);
        assert_eq!(rows[2].expiry_date, NaiveDate::from_ymd_opt(2026, 12, 18));
        assert!(rows.iter().all(|r| r.knowable_utc == 7));
        assert!(reference::instrument::to_batch(&rows).is_ok());
        holds(InstrumentClass::Equity, DataProduct::Instrument, &rows[..1]);
        holds(
            InstrumentClass::Future,
            DataProduct::Instrument,
            &rows[1..3],
        );
        holds(InstrumentClass::Crypto, DataProduct::Instrument, &rows[3..]);
    }

    /// `float` is `floatShares` as one snapshot, known when fetched.
    #[test]
    fn float_is_one_snapshot_known_when_fetched() {
        use reference::Unit;
        let body = json!({ "symbol": "AAPL", "kind": "float", "float": 15_000_000_000_i64 });
        let rows = fundamentals_rows(&body, 11);
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (r.kind, r.period, r.line, r.unit, r.knowable_utc),
            (
                Some(FundamentalKind::Float),
                Some(Period::Snapshot),
                Some(Line::Float),
                Some(Unit::Shares),
                11
            )
        );
        assert_eq!(r.value, Some(Decimal::from(15_000_000_000_i64)));
        assert!(reference::fundamentals::to_batch(&rows).is_ok());
    }

    /// The month's short interest and the one before, each dated by its
    /// settlement and known two weeks after it (never at it), `days_to_cover`
    /// a line of the month's own row and `percent_of_float` its vendor property.
    #[test]
    fn short_interest_is_two_dated_rows_known_after_publication() {
        let body = json!({ "symbol": "AAPL", "kind": "short_interest", "shares": 120_000_000.0,
            "day": "2026-09-30", "prior_shares": 140_000_000.0, "prior_day": "2026-08-31",
            "days_to_cover": 2.5, "percent_of_float": 0.01 });
        let rows = fundamentals_rows(&body, 2_000_000_000);
        assert_eq!(rows.len(), 3);
        let ny = |y, m, d| knowable(None, NaiveDate::from_ymd_opt(y, m, d), 0);
        assert_eq!(
            rows.iter()
                .map(|r| (r.line, r.period_end_date, r.knowable_utc))
                .collect::<Vec<_>>(),
            [
                (
                    Some(Line::ShortInterest),
                    NaiveDate::from_ymd_opt(2026, 9, 30),
                    ny(2026, 10, 14)
                ),
                (
                    Some(Line::DaysToCover),
                    NaiveDate::from_ymd_opt(2026, 9, 30),
                    ny(2026, 10, 14)
                ),
                (
                    Some(Line::ShortInterest),
                    NaiveDate::from_ymd_opt(2026, 8, 31),
                    ny(2026, 9, 14)
                ),
            ]
        );
        assert_eq!(
            (rows[1].value, rows[1].unit),
            (Some(Decimal::new(25, 1)), Some(reference::Unit::Ratio))
        );
        // Never later than the fetch.
        assert_eq!(fundamentals_rows(&body, 5)[0].knowable_utc, 5);
        assert!(reference::fundamentals::to_batch(&rows).is_ok());
    }

    /// `analyst` is the mean `target_price` row (the spread and rating counts
    /// beside it) known at the fetch, then one row per grade change at its
    /// own target, known the day after its grade date; a change stating no
    /// target is no row, and no mean target no mean row.
    #[test]
    fn analyst_is_the_targets_the_views_and_a_dated_row_per_change_with_a_target() {
        let new_york = |d: &str| {
            reference::new_york(
                NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap(),
                chrono::NaiveTime::MIN,
            )
            .unwrap()
        };
        let fetch = new_york("2026-10-27") + 3600;
        let body = json!({ "symbol": "AAPL", "kind": "analyst",
            "target": { "current": 350.0, "high": 400.0, "low": 250.0, "mean": 335.5,
                "median": 335.0 },
            "ratings": [{ "period": "0m", "strong_buy": 5, "buy": 10, "hold": 10, "sell": 5,
                "strong_sell": 5 }],
            "changes": [
                { "day": "2026-10-27", "firm": "Today Co", "to_grade": "Buy",
                  "from_grade": "Buy", "action": "main", "target_action": "Raises",
                  "target": 400.0, "prior_target": 390.0 },
                { "day": "2026-10-20", "firm": "Down Co", "to_grade": "Hold",
                  "from_grade": "Buy", "action": "down", "target_action": "Lowers",
                  "target": 330.0, "prior_target": 370.0 },
                { "day": "2026-10-01", "firm": "Reit Co", "to_grade": "Hold",
                  "from_grade": "Hold", "action": "reit", "target_action": "",
                  "target": 0.0, "prior_target": 0.0 },
                { "day": "2026-09-01", "firm": "Init Co", "to_grade": "Buy",
                  "from_grade": null, "action": "init", "target_action": "Announces",
                  "target": 300.0, "prior_target": 0.0 },
                { "day": "2026-08-01", "firm": "No Target", "to_grade": "Buy",
                  "from_grade": "Buy", "action": "main", "target": null,
                  "prior_target": null }] });
        let rows = fundamentals_rows(&body, fetch);
        let snapshot = (Some(FundamentalKind::Analyst), Some(Period::Snapshot));
        assert!(rows.iter().all(|r| (r.kind, r.period) == snapshot));
        // The month's counts, a strong view with its side's; the changes follow.
        let now: Vec<_> = (rows.iter().take(6))
            .map(|r| (r.line.unwrap(), r.value, r.knowable_utc))
            .collect();
        let figure = |line, value: f64| (line, px::from_json(&json!(value)), fetch);
        assert_eq!(
            now,
            [
                figure(Line::TargetPrice, 335.5),
                figure(Line::TargetLow, 250.0),
                figure(Line::TargetHigh, 400.0),
                figure(Line::AnalystBuy, 15.0),
                figure(Line::AnalystHold, 10.0),
                figure(Line::AnalystSell, 10.0),
            ]
        );
        let rows = &rows[5..];
        assert_eq!(rows.len(), 4, "three changes with a target");
        assert!((rows[1..].iter()).all(|r| r.line == Some(Line::TargetPrice)));
        // Dated today: never later than the fetch.
        assert_eq!(rows[1].knowable_utc, fetch);
        let loop_capital = &rows[2];
        assert_eq!(loop_capital.value, px::from_json(&json!(330.0)));
        assert_eq!(loop_capital.knowable_utc, new_york("2026-10-21"));
        // A past `at` keeps the changes dated before it.
        let batch = reference::fundamentals::to_batch(rows).unwrap();
        let cut =
            taji_trading::hub::reference::cut_at(&batch, "knowable_utc", new_york("2026-10-21"))
                .unwrap();
        assert_eq!(cut.num_rows(), 2, "Down Co and Init Co");
        let none = json!({ "symbol": "AAPL", "kind": "analyst", "target": { "mean": null },
            "ratings": [], "changes": [] });
        assert!(fundamentals_rows(&none, 13).is_empty());
        // Yahoo's months of a stock nobody covers, and one gone by, are no counts.
        let zeros = json!({ "period": "0m", "strong_buy": 0, "buy": 0, "hold": 0, "sell": 0,
            "strong_sell": 0 });
        let past = json!({ "period": "-1m", "strong_buy": 1, "buy": 2, "hold": 3, "sell": 4,
            "strong_sell": 5 });
        let uncovered = json!({ "symbol": "AAPL", "kind": "analyst",
            "target": { "low": 0.0, "mean": 0.0, "high": null }, "ratings": [zeros, past],
            "changes": [] });
        assert!(fundamentals_rows(&uncovered, 13).is_empty());
        let only_changes = json!({ "symbol": "AAPL", "kind": "analyst", "target": { "mean": null },
            "ratings": [], "changes": [body["changes"][1].clone()] });
        assert_eq!(fundamentals_rows(&only_changes, fetch).len(), 1);
    }

    /// A contract keeps Yahoo's figures and its OCC; no greek is Yahoo's.
    #[test]
    fn a_contract_is_a_chain_row_without_greeks() {
        let c = crate::Contract {
            contract: "AAPL261030C00200000".into(),
            last_trade: Some(1_793_030_000),
            last: Some(10.5),
            bid: Some(10.0),
            ask: Some(11.0),
            volume: Some(3),
            open_interest: Some(120),
            iv: Some(1.25),
        };
        let row = chain_row("AAPL", &c).expect("an OCC contract");
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        assert_eq!(row.contract, "AAPL261030C00200000");
        assert_eq!(row.strike, d("200"));
        assert_eq!(
            (row.bid, row.ask, row.last),
            (Some(d("10")), Some(d("11")), Some(d("10.5")))
        );
        assert_eq!(
            (row.volume, row.open_interest, row.iv),
            (Some(3), Some(120), Some(d("1.25")))
        );
        assert_eq!(row.last_ts.map(|t| t.as_second()), Some(1_793_030_000));
        assert!(row.delta.is_none() && row.mid.is_none() && row.ts.is_none());
        holds(InstrumentClass::Option, DataProduct::Chains, &[row]);
        // The market shut: no book, and an IV that is a power of two.
        let shut = crate::Contract {
            bid: Some(0.0),
            ask: Some(0.0),
            iv: Some(0.250_007_5),
            ..c.clone()
        };
        assert_eq!(chain_row("AAPL", &shut).expect("listed").iv, None);
        let worthless = crate::Contract {
            bid: Some(0.0),
            ask: Some(0.01),
            ..c.clone()
        };
        assert_eq!(
            chain_row("AAPL", &worthless).expect("listed").iv,
            Some(d("1.25"))
        );
        let bad = crate::Contract {
            contract: "NOTOCC".into(),
            ..c
        };
        assert!(chain_row("AAPL", &bad).is_none());
    }

    /// Regression (2026-12-16): a keyless chain read stated no delay and
    /// served a side of 0 as a price; its rows state the last print's time
    /// alone, never as a quote time.
    #[test]
    fn a_chain_is_dated_delayed_and_drops_an_empty_side() {
        let contract = |c: &str, bid: f64, ask: f64| {
            json!({"contract": c, "last_trade": 1_793_030_000, "last": 1.2, "bid": bid, "ask": ask,
                   "volume": 3, "open_interest": 120, "iv": 0.3})
        };
        let chain = json!({"request": [{"url": "chain"}], "answer": {
            "expiries": ["2026-10-30"], "spot": 200.0,
            "rows": [contract("AAPL261030C00200000", 0.0, 1.3), contract("AAPL261030P00200000", 1.1, 0.0)]}});
        let pages = [
            Bytes::from(chain.to_string()),
            Bytes::from(
                json!({"chain_read": {"answered_us": 1_793_031_000_000_000_i64}}).to_string(),
            ),
        ];
        let ask = Unit {
            product: DataProduct::Chains,
            class: InstrumentClass::Option,
            asked: "equity:AAPL".parse().ok(),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let body = chain_answer(&pages, &ask, 1_793_031_000).expect("a chain");
        assert_eq!(body["feed"], DELAYED_FEED);
        assert!(FACTS.delayed_feeds.contains(&DELAYED_FEED));
        let rows = body["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert_eq!(row["ts"], Value::Null, "{row}");
            assert_eq!(row["last_ts"], "2026-10-26T15:53:20Z", "{row}");
        }
        assert_eq!(
            (&rows[0]["bid"], &rows[0]["ask"]),
            (&Value::Null, &json!("1.3"))
        );
        assert_eq!(
            (&rows[1]["bid"], &rows[1]["ask"]),
            (&json!("1.1"), &Value::Null)
        );
    }

    /// Every date of an index listed under its own root, so each weekly opened
    /// to no strikes. June 18, 2027 is a third Friday and a holiday.
    #[test]
    fn an_index_listing_names_the_root_each_date_lists_under() {
        let listed = |index: &str, dates: &[&str]| {
            let pages = [
                json!({"request": [{"url": "expiries"}], "answer": dates}),
                json!({"chain_read": {"answered_us": 1_798_000_000_000_000_i64}}),
            ]
            .map(|page| Bytes::from(page.to_string()));
            let ask = Unit {
                product: DataProduct::Chains,
                class: InstrumentClass::Option,
                asked: index.parse().ok(),
                from: None,
                to: None,
                limit: None,
                words: BTreeMap::from([
                    ("strikes".into(), "0".into()),
                    ("dte_to".into(), "900".into()),
                ]),
                refresh: false,
            };
            let body = chain_answer(&pages, &ask, 1_798_000_000).expect("a listing");
            let expiries = body["expiries"].as_array().expect("expiries").clone();
            (expiries.iter())
                .map(|e| format!("{} {}", e["expiry"], e["root"]).replace('"', ""))
                .collect::<Vec<_>>()
        };
        let dates = ["2026-12-24", "2027-01-15", "2027-06-17"];
        for (index, own, weekly) in [("SPX", "SPX", "SPXW"), ("NDX", "NDX", "NDXP")] {
            assert_eq!(
                listed(&format!("index:${index}"), &dates),
                [
                    format!("2026-12-24 {weekly}"),
                    format!("2027-01-15 {own}"),
                    format!("2027-01-15 {weekly}"),
                    format!("2027-06-17 {own}"),
                    format!("2027-06-17 {weekly}"),
                ]
            );
        }
        assert_eq!(
            listed("index:$VIX", &["2026-12-30", "2027-01-20", "2027-05-18"]),
            ["2026-12-30 VIXW", "2027-01-20 VIX", "2027-05-18 VIX"]
        );
        assert_eq!(listed("equity:SPY", &["2027-01-15"]), ["2027-01-15 SPY"]);
    }

    /// Regression (2026-10-27): an index chain asks yfinance for `^SPX`, the
    /// ticker that lists SPX and SPXW; `^GSPC` and bare `SPX` list none.
    #[test]
    fn an_index_chain_asks_yfinance_for_its_caret_ticker() {
        let spx = ("SPX", InstrumentClass::Index);
        assert_eq!(chain_ticker(spx).as_deref(), Ok("^SPX"));
    }

    /// Yahoo's quotes keep their order in Taji's spelling and words: a fund
    /// an equity of kind etf, NYSE Arca as AMEX; an unknown type dropped.
    #[test]
    fn search_quotes_map_to_search_rows() {
        let body = json!({ "rows": [
            { "symbol": "AAPL", "kind": "EQUITY", "name": "Apple Inc.", "exchange": "NASDAQ" },
            { "symbol": "SPY", "kind": "ETF", "name": "SPDR S&P 500", "exchange": "NYSEArca" },
            { "symbol": "$SPX", "kind": "INDEX", "name": "S&P 500", "exchange": "SNP" },
            { "symbol": "X", "kind": "CURRENCY" },
        ]});
        let rows = search_rows(&body, 7);
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.symbol.as_str(),
                    r.class.as_deref(),
                    r.kind.as_deref(),
                    r.exchange.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("AAPL", Some("equity"), Some("stock"), Some("NASDAQ")),
                ("SPY", Some("equity"), Some("etf"), Some("AMEX")),
                ("$SPX", Some("index"), Some("index"), Some("SNP")),
            ]
        );
        assert!(
            rows.iter()
                .all(|r| r.provider.as_deref() == Some("yahoo") && r.knowable_utc == 7)
        );
        holds(InstrumentClass::Equity, DataProduct::Search, &rows[..2]);
        holds(InstrumentClass::Index, DataProduct::Search, &rows[2..]);
    }

    /// An index's 503 members quoted now through the hub ask Yahoo in
    /// batches, never one call a symbol: one at a time on its worker's lane,
    /// they outlasted the gate's wait and left most members unquoted. A
    /// symbol Yahoo lists none of is missing, and a dotted class is quoted
    /// under its own key.
    #[test]
    fn a_quote_list_is_asked_in_batches() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let answer =
            |symbol: &str| json!({"symbol": symbol, "last": 10.5, "time": 1, "price_hint": 2});
        let worker = taji_python::Worker::fake(move |_, name, args: &Value| {
            counted.fetch_add(1, Ordering::SeqCst);
            let asked = (args[0].as_array().into_iter().flatten()).filter_map(Value::as_str);
            Ok(match name {
                "quotes" => json!(
                    asked
                        .filter(|s| *s != "ZZZZQ")
                        .map(answer)
                        .collect::<Vec<_>>()
                ),
                _ => json!([]),
            })
        });
        let rt = tokio::runtime::Runtime::new().expect("a runtime");
        let (_tmp, store) = fake::store();
        let hub = Hub::sourced(
            Vec::new(),
            vec![Arc::new(Yahoo::over(crate::Client::stubbed(worker, ""))) as Arc<dyn Source>],
            rt.handle().clone(),
            store,
        );
        fake::reseat(&hub, provider());
        let mut symbols: Vec<String> = (0..500).map(|i| format!("M{i:03}")).collect();
        symbols.extend(["BRK.B".into(), "BF.B".into(), "ZZZZQ".into()]);
        let items: Vec<Subject> = (symbols.iter())
            .map(|s| Subject::of_row(InstrumentClass::Equity, s).expect("an equity"))
            .collect();
        let now = taji_plugin::clock::now().as_second();
        let ask = brokerage::Get {
            at: Some(now),
            ..brokerage::Get::new(DataProduct::Quotes, items, now)
        };
        let answer = rt
            .block_on(hub.fetch_cut(&ask, &brokerage::Policy::default()))
            .expect("quoted");
        let quoted: Vec<String> = (answer.parts.iter())
            .filter_map(|part| part.symbol.as_ref().map(Subject::key))
            .collect();
        assert_eq!(quoted.len(), 502, "{:?}", answer.missing);
        assert!(quoted.contains(&"BRK.B".to_string()), "{quoted:?}");
        let missing: Vec<String> = (answer.missing.iter()).map(|m| m.symbol.key()).collect();
        assert_eq!(missing, ["ZZZZQ"]);
        assert!(
            calls.load(Ordering::SeqCst) <= 2,
            "{} calls",
            calls.load(Ordering::SeqCst)
        );
    }

    /// The book and the last print at the symbol's decimals; Yahoo's sizes
    /// ride unread, its delay is `delayed`, and no figure is no tick.
    #[test]
    fn a_quote_is_a_book_and_a_print() {
        let got = crate::Quote {
            last: Some(50_000.078_125),
            time: Some(1_793_062_146),
            bid: None,
            ask: None,
            delayed_by: Some(0),
            source: Some("CoinMarketCap".into()),
            price_hint: Some(2),
            ..crate::Quote::default()
        };
        let (quote, trade) = quote_pair("BTC/USD", InstrumentClass::Crypto, &got, 5);
        assert!(quote.is_none());
        let trade = trade.expect("a print");
        assert_eq!(trade.price, "50000.08".parse::<Decimal>().unwrap());
        assert_eq!(
            (trade.ts_event, trade.ts_init, trade.delayed),
            (Some(1_793_062_146_000_000_000), 5, Some(false))
        );
        let book = crate::Quote {
            bid: Some(100.0),
            ask: Some(100.5),
            bid_size: Some(1.0),
            ..got
        };
        let (quote, _) = quote_pair("AAPL", InstrumentClass::Equity, &book, 5);
        let quote = quote.expect("a book");
        assert_eq!((quote.bid_size, quote.ask_size), (None, None));
        assert_eq!(quote.ask_price, Some("100.5".parse().unwrap()));
        assert_eq!(quote.delayed, Some(false));
        let (_, trade) = quote_pair("AAPL", InstrumentClass::Equity, &book, 5);
        assert!(trade.is_some(), "a print");
        let late = crate::Quote {
            delayed_by: Some(15),
            ..book.clone()
        };
        let (quote, trade) = quote_pair("AAPL", InstrumentClass::Equity, &late, 5);
        assert_eq!(quote.expect("a book").delayed, Some(true));
        assert_eq!(trade.expect("a print").delayed, Some(true));
        let shut = crate::Quote {
            bid: Some(0.0),
            ask: Some(0.0),
            ..book.clone()
        };
        let (quote, trade) = quote_pair("AAPL", InstrumentClass::Equity, &shut, 5);
        assert!(quote.is_none(), "no book while the market is shut");
        assert!(trade.is_some(), "its last print stands");
        let one_side = crate::Quote {
            bid: Some(0.0),
            ..book.clone()
        };
        let (quote, _) = quote_pair("AAPL", InstrumentClass::Equity, &one_side, 5);
        let quote = quote.expect("an ask");
        assert_eq!(quote.bid_price, None);
        assert_eq!(quote.ask_price, Some("100.5".parse().unwrap()));
        let none = quote_pair("AAPL", InstrumentClass::Equity, &crate::Quote::default(), 5);
        assert!(none.0.is_none() && none.1.is_none());
    }

    /// Yahoo stamps a stock's closing print a second or more past the close,
    /// where it would read as an extended-hours trade: it is the close's.
    #[test]
    fn a_regular_market_price_is_never_past_the_close() {
        let at = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_second();
        let stamped = |class, time| {
            let got = crate::Quote {
                last: Some(98.0),
                time: Some(at(time)),
                ..crate::Quote::default()
            };
            let (_, trade) = quote_pair("AAPL", class, &got, 5);
            trade
                .expect("its last")
                .ts_event
                .map(|ns| ns / 1_000_000_000)
        };
        let equity = |time| stamped(InstrumentClass::Equity, time);
        let close = Some(at("2026-10-21T20:00:00Z"));
        assert_eq!(equity("2026-10-21T20:00:01Z"), close);
        assert_eq!(equity("2026-10-21T19:59:59Z"), close.map(|s| s - 1));
        assert_eq!(
            stamped(InstrumentClass::Crypto, "2026-10-21T20:00:01Z"),
            close.map(|s| s + 1)
        );
    }

    /// `regularMarketPreviousClose` can be a session older than the change
    /// beside it (`$SPX`, `$VIX` and `$RUT` after the close of 2026-12-22).
    #[test]
    fn a_quotes_previous_close_is_what_its_change_is_from() {
        let stated = |change| {
            let got = crate::Quote {
                last: Some(98.0),
                time: Some(1_793_062_146),
                price_hint: Some(2),
                prev_close: Some(90.0),
                change,
                ..crate::Quote::default()
            };
            let (quote, _) = quote_pair("$SPX", InstrumentClass::Index, &got, 5);
            quote.and_then(|q| q.day).and_then(|day| day.prev_close)
        };
        assert_eq!(stated(Some(-2.004)), Some(Decimal::from(100)));
        assert_eq!(stated(None), Some(Decimal::from(90)));
    }

    /// A quote's day is Yahoo's `regularMarket*` one, its prices at the
    /// symbol's decimals, beside a book or none; a future's is unstated, and a
    /// coin's, its change over 24 hours, read as the day's: a watchlist opened
    /// it up and streamed it down.
    #[test]
    fn a_quotes_day_is_its_regular_markets() {
        let got = crate::Quote {
            last: Some(102.0),
            time: Some(1_793_062_146),
            delayed_by: Some(0),
            price_hint: Some(2),
            prev_close: Some(100.0),
            change: Some(2.000_004),
            change_pct: Some(2.000_004),
            ..crate::Quote::default()
        };
        let whole = |n: i64| Some(Decimal::from(n));
        let index = InstrumentClass::Index;
        let pair = quote_pair("$SPX", index, &got, 5);
        holds(index, DataProduct::Quotes, std::slice::from_ref(&pair));
        let quote = pair.0.expect("its day, no book");
        assert_eq!((quote.bid_price, quote.ask_price), (None, None));
        let day = quote.day.expect("its day");
        assert_eq!(
            (day.prev_close, day.change, day.change_pct),
            (whole(100), whole(2), whole(2))
        );
        for (symbol, class) in [
            ("@ES", InstrumentClass::Future),
            ("BTC/USD", InstrumentClass::Crypto),
        ] {
            let (quote, last) = quote_pair(symbol, class, &got, 5);
            assert!(quote.is_none(), "{symbol}'s day is unread");
            assert!(last.is_some(), "{symbol}'s last stands");
        }
        let book = crate::Quote {
            bid: Some(101.5),
            ask: Some(102.5),
            ..got
        };
        let pair = quote_pair("AAPL", InstrumentClass::Equity, &book, 5);
        holds(InstrumentClass::Equity, DataProduct::Quotes, &[pair]);
    }

    /// A `Ticker.info` shaped as SPY's read 2026-10-30 18:43 ET (figures made up): `regularMarket*` is the
    /// 10-30 day (`regularMarketTime` 16:00 ET) only on its own session; the
    /// next morning's pre-market still shows it, and a missing figure is none.
    #[test]
    fn a_quotes_regular_market_is_the_forming_day_only_on_its_session() {
        let got = crate::Quote {
            time: Some(1_793_390_400),
            price_hint: Some(2),
            open: Some(500.0),
            high: Some(505.5),
            low: Some(495.5),
            close: Some(500.5),
            volume: Some(1_000_000),
            ..crate::Quote::default()
        };
        let open_1030 = 1_793_367_000; // 09:30 ET
        let day = day_of(&got, open_1030).expect("the 10-30 day");
        let bar = day.bar;
        assert_eq!(
            (bar.time, bar.open, bar.high, bar.low, bar.close, bar.volume),
            (
                1_793_318_400,
                "500".parse().unwrap(),
                "505.5".parse().unwrap(),
                "495.5".parse().unwrap(),
                "500.5".parse().unwrap(),
                Decimal::from(1_000_000)
            )
        );
        assert_eq!((day.provider, day.as_of), (provider(), 1_793_390_400));
        assert_eq!(day_of(&got, open_1030 + 86_400), None);
        let no_volume = crate::Quote {
            volume: None,
            ..got
        };
        assert_eq!(day_of(&no_volume, open_1030), None);
    }

    /// A streamed frame is a print at `price_hint` decimals, sized but a
    /// coin's, delayed past a minute behind receipt; a repeated (`time`,
    /// `price`) is none.
    #[test]
    fn a_streamed_frame_is_a_print_once() {
        use crate::stream::Pricing;
        let s = 1_000_000_000;
        let aapl = Pricing {
            id: "AAPL".into(),
            price: 100.495_6,
            time: 1_793_125_001_000,
            last_size: Some(40),
            price_hint: Some(2),
        };
        let at = 1_793_125_001 * s;
        let mut seen = VecDeque::new();
        let trade =
            print("AAPL", InstrumentClass::Equity, &aapl, at + s, &mut seen).expect("a print");
        assert_eq!(trade.price, "100.50".parse::<Decimal>().unwrap());
        assert_eq!(trade.size, Some(Decimal::from(40)));
        assert_eq!((trade.ts_event, trade.delayed), (Some(at), Some(false)));
        holds(InstrumentClass::Equity, DataProduct::Trades, &[trade]);
        let repeat = Pricing {
            last_size: None,
            ..aapl.clone()
        };
        assert_eq!(
            print("AAPL", InstrumentClass::Equity, &repeat, at, &mut seen),
            None
        );
        let es = Pricing {
            id: "ESZ26.CME".into(),
            price: 5000.25,
            price_hint: None,
            last_size: None,
            ..aapl.clone()
        };
        let late = print(
            "ESZ26",
            InstrumentClass::Future,
            &es,
            at + 601 * s,
            &mut seen,
        )
        .expect("a print");
        assert_eq!(late.price, "5000.25".parse::<Decimal>().unwrap());
        assert_eq!(late.delayed, Some(true));
        holds(InstrumentClass::Future, DataProduct::Trades, &[late]);
        let btc = Pricing {
            id: "BTC-USD".into(),
            price: 50_000.17,
            last_size: Some(1_000_000_000),
            ..aapl
        };
        let coin = print("BTC/USD", InstrumentClass::Crypto, &btc, at, &mut seen).expect("a print");
        assert_eq!(coin.price, "50000.17".parse::<Decimal>().unwrap());
        assert_eq!(coin.size, None);
        holds(InstrumentClass::Crypto, DataProduct::Trades, &[coin]);
    }

    /// Apple's year ends in September: its December quarter is the next
    /// fiscal year's first, June its third, the year its fourth only as a
    /// year; costs and capex negative as EDGAR's, an unmapped key dropped.
    #[test]
    fn statements_map_to_edgars_lines_in_the_fiscal_calendar() {
        let body = json!({ "symbol": "AAPL", "kind": "income", "currency": "USD",
            "annual": [{ "end": "2025-09-30", "lines": { "TotalRevenue": 400_000_000_000.0,
                "CostOfRevenue": 200_000_000_000.0, "EBITDA": 1.0 } }],
            "quarterly": [
                { "end": "2026-06-30", "lines": { "TaxProvision": 5.0 } },
                { "end": "2025-12-31", "lines": { "TotalRevenue": 100_000_000_000.0 } },
                { "end": "2025-11-30", "lines": { "TotalRevenue": 1.0 } },
            ] });
        let rows = fundamentals_rows(&body, 9);
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.period.unwrap(),
                    r.line.unwrap(),
                    r.fiscal_year,
                    r.fiscal_quarter,
                    r.value.unwrap().to_string(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    Period::Annual,
                    Line::Revenue,
                    Some(2025),
                    None,
                    "400000000000".into()
                ),
                (
                    Period::Annual,
                    Line::CostOfRevenue,
                    Some(2025),
                    None,
                    "-200000000000".into()
                ),
                (
                    Period::Quarterly,
                    Line::IncomeTaxes,
                    Some(2026),
                    Some(3),
                    "-5".into()
                ),
                (
                    Period::Quarterly,
                    Line::Revenue,
                    Some(2026),
                    Some(1),
                    "100000000000".into()
                ),
                (
                    Period::Quarterly,
                    Line::Revenue,
                    Some(2026),
                    None,
                    "1".into()
                ),
            ]
        );
        assert!(
            rows.iter()
                .all(|r| r.knowable_utc == 9 && r.kind == Some(FundamentalKind::Income))
        );
        let flow = json!({ "symbol": "AAPL", "kind": "cash_flow", "currency": "USD", "annual": [],
            "quarterly": [{ "end": "2026-06-30", "lines": { "CapitalExpenditure": -3.0 } }] });
        let rows = fundamentals_rows(&flow, 9);
        assert_eq!(
            (rows[0].line, rows[0].value, rows[0].fiscal_year),
            (Some(Line::Capex), Some(Decimal::from(-3)), None)
        );
    }

    /// The balance sheet's and cash flow's keys of JPM's FY2025, their figures made up:
    /// treasury stock, given positive, negative; a buyback and a dividend as
    /// Yahoo signs them, negative; a subtotal of Yahoo's own unmapped.
    #[test]
    fn balance_and_cash_flow_keys_map_signed() {
        let lines = |kind: &str, lines: Value| {
            let body = json!({ "symbol": "JPM", "kind": kind, "currency": "USD", "quarterly": [],
                "annual": [{ "end": "2025-12-31", "lines": lines }] });
            fundamentals_rows(&body, 9)
                .into_iter()
                .map(|r| (r.line.unwrap(), r.value.unwrap().to_string()))
                .collect::<Vec<_>>()
        };
        let sheet = lines(
            "balance",
            json!({ "AccountsReceivable": 100_000_000_000.0, "TreasuryStock": 150_000_000_000.0,
                "StockholdersEquity": 300_000_000_000.0, "PreferredStock": 20_000_000_000.0,
                "GainsLossesNotAffectingRetainedEarnings": -4_000_000_000.0, "Receivables": 1.0 }),
        );
        assert_eq!(
            sheet,
            [
                (Line::AccountsReceivable, "100000000000".into()),
                (Line::ShareholdersEquity, "300000000000".into()),
                (Line::TreasuryStock, "-150000000000".into()),
                (
                    Line::AccumulatedOtherComprehensiveIncome,
                    "-4000000000".into()
                ),
                (Line::PreferredStock, "20000000000".into()),
            ]
        );
        let flow = lines(
            "cash_flow",
            json!({ "CommonStockPayments": -30_000_000_000.0, "CashDividendsPaid": -16_000_000_000.0,
                "IssuanceOfCapitalStock": 3_000_000_000.0, "DeferredIncomeTax": 5_000_000_000.0,
                "ChangesInAccountReceivables": -11_000_000_000.0, "RepurchaseOfCapitalStock": 2.0 }),
        );
        assert_eq!(
            flow,
            [
                (Line::DeferredIncomeTaxes, "5000000000".into()),
                (Line::ChangeInAccountsReceivable, "-11000000000".into()),
                (Line::SaleOfStock, "3000000000".into()),
                (Line::RepurchaseOfStock, "-30000000000".into()),
                (Line::DividendsPaid, "-16000000000".into()),
            ]
        );
    }

    /// Other income is pretax less operating income, its net interest in
    /// (pretax less operating income), not Yahoo's `OtherIncomeExpense`.
    #[test]
    fn other_income_is_pretax_less_operating_income() {
        let body = json!({ "symbol": "XOM", "kind": "income", "currency": "USD", "quarterly": [],
            "annual": [{ "end": "2025-12-31", "lines": { "OperatingIncome": 30_000_000_000.0,
                "PretaxIncome": 40_000_000_000.0, "OtherIncomeExpense": 5_000_000_000.0 } }] });
        let other: Vec<_> = fundamentals_rows(&body, 9)
            .into_iter()
            .filter(|r| r.line == Some(Line::TotalOtherIncomeExpense))
            .map(|r| r.value.unwrap().to_string())
            .collect();
        assert_eq!(other, ["10000000000"]);
    }

    /// A money line is in the reporting currency Yahoo states (TM's JPY);
    /// none stated, its value is null.
    #[test]
    fn statements_are_in_the_reporting_currency() {
        let body = |currency: Value| {
            json!({ "symbol": "TM", "kind": "income", "currency": currency, "annual": [],
                "quarterly": [{ "end": "2026-06-30", "lines": { "TotalRevenue": 12.0 } }] })
        };
        let rows = fundamentals_rows(&body(json!("JPY")), 9);
        assert_eq!(
            (rows[0].unit.map(|u| u.word().to_string()), rows[0].value),
            (Some("jpy".into()), Some(Decimal::from(12)))
        );
        let rows = fundamentals_rows(&body(Value::Null), 9);
        assert_eq!((rows.len(), rows[0].value), (1, None));
    }

    /// A statement's lines and each snapshot's fill what the class declares.
    #[test]
    fn statements_and_snapshots_fill_what_facts_declares() {
        let bodies = [
            json!({ "symbol": "AAPL", "kind": "income", "currency": "USD",
                "annual": [{ "end": "2025-09-30", "lines": { "TotalRevenue": 400_000_000_000.0 } }],
                "quarterly": [{ "end": "2025-12-31", "lines": { "TotalRevenue": 100_000_000_000.0 } }] }),
            json!({ "symbol": "AAPL", "kind": "float", "float": 15_000_000_000_i64 }),
            json!({ "symbol": "AAPL", "kind": "short_interest", "shares": 120_000_000.0,
                "day": "2026-09-30", "prior_shares": 140_000_000.0, "prior_day": "2026-08-31",
                "days_to_cover": 2.5 }),
            json!({ "symbol": "AAPL", "kind": "analyst", "target": { "mean": 335.5 },
                "ratings": [], "changes": [] }),
        ];
        let rows: Vec<_> = (bodies.iter())
            .flat_map(|body| fundamentals_rows(body, 9))
            .collect();
        holds(InstrumentClass::Equity, DataProduct::Fundamentals, &rows);
    }

    #[test]
    fn forex_bars_are_a_yahoo_read() {
        assert!(READS.contains(&(InstrumentClass::Forex, DataProduct::Bars, Span::History)));
    }

    #[test]
    fn open_interest_is_a_statistic_dated_when_fetched() {
        let body = json!({ "symbol": "@ES", "rows": [{ "open_interest": 1_000_000 }] });
        let rows = statistics_rows(&body, 1_793_130_486);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(
            (row.symbol.as_str(), row.stat, row.quantity, row.price),
            (
                "@ES",
                Some(reference::Stat::OpenInterest),
                dec(Some(1_000_000.0)),
                None
            )
        );
        assert_eq!(row.ts_event, 1_793_130_486_000_000_000);
        assert_eq!(row.ts_init, row.ts_event);
        reference::statistics::to_batch(&rows).unwrap();
        holds(InstrumentClass::Future, DataProduct::Statistics, &rows);
        // None stated is no row.
        let none = json!({ "symbol": "@ES", "rows": [] });
        assert!(statistics_rows(&none, 1_793_130_486).is_empty());
    }

    #[test]
    fn tajis_spelling_maps_to_yahoos_and_back() {
        for (taji, yahoo, kind) in [
            ("BRK.B", "BRK-B", "EQUITY"),
            ("AAPL", "AAPL", "EQUITY"),
            ("$SPX", "^GSPC", "INDEX"),
            ("$DXY", "^NYICDX", "INDEX"),
            ("BTC/USD", "BTC-USD", "CRYPTOCURRENCY"),
            ("EUR/USD", "EURUSD=X", "CURRENCY"),
            ("USD/JPY", "USDJPY=X", "CURRENCY"),
            ("ESZ26", "ESZ26.CME", "FUTURE"),
            ("ZCZ26", "ZCZ26.CBT", "FUTURE"),
            ("@ES", "ES=F", "FUTURE"),
            ("@GC", "GC=F", "FUTURE"),
            ("AAPL260116C00200000", "AAPL260116C00200000", "OPTION"),
        ] {
            let class = match kind {
                "EQUITY" => InstrumentClass::Equity,
                "INDEX" => InstrumentClass::Index,
                "CRYPTOCURRENCY" => InstrumentClass::Crypto,
                "CURRENCY" => InstrumentClass::Forex,
                "FUTURE" => InstrumentClass::Future,
                _ => InstrumentClass::Option,
            };
            let item = Subject::of_row(class, taji).unwrap();
            assert_eq!(spell(&item).as_deref(), Ok(yahoo), "{taji}");
            assert_eq!(taji_symbol(yahoo, kind).as_deref(), Some(taji), "{yahoo}");
        }
        for (class, unspelled) in [
            (InstrumentClass::Index, "$VIX1D"),
            (InstrumentClass::Future, "@VX"),
            (InstrumentClass::FutureOption, "ESZ26 C6500"),
        ] {
            assert_eq!(
                spell(&Subject::of_row(class, unspelled).unwrap()),
                Err(format!("yahoo spells no {unspelled}"))
            );
        }
        for (yahoo, kind) in [
            ("AAPL.TO", "EQUITY"),
            ("^FTSE", "INDEX"),
            ("SAAPL=F", "FUTURE"),
            ("EUR=X", "CURRENCY"),
            ("EURUSD", "CURRENCY"),
        ] {
            assert_eq!(taji_symbol(yahoo, kind), None, "{yahoo}");
        }
    }

    #[tokio::test]
    async fn tick_relay_logs_lag_and_continues() {
        let (in_tx, in_rx) = broadcast::channel(1);
        let (out_tx, mut out_rx) = taji_plugin::vendor::tick_channel(4);
        let p1 = crate::stream::Pricing {
            price: 100.0,
            time: 1_700_000_000_000,
            price_hint: Some(2),
            ..Default::default()
        };
        let p2 = crate::stream::Pricing {
            price: 101.0,
            time: 1_700_000_001_000,
            price_hint: Some(2),
            ..Default::default()
        };
        let _ = in_tx.send(p1);
        let _ = in_tx.send(p2);
        drop(in_tx);
        let (end, lagged) = relay_ticks(in_rx, &out_tx, "AAPL", InstrumentClass::Equity).await;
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
}
