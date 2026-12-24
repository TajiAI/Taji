//! The sealed request vocabulary and the wire shapes it decodes into.
//!
//! The THREE enums are the containment: no function at any visibility in this
//! module tree takes a tool name as DATA, so a read path cannot name an order tool
//! — it cannot be spelled. [`DataCall`] is every read, [`OrderCall`] every
//! order-shaped request, [`AgentCall`] every watchlist, alert, scan and Legend chart
//! write. See
//! the [`crate::mcp`] module doc for the full argument and the admission rule.
//!
//! Every argument name here is the server's own, off its `tools/list`.
//! Optional arguments are OMITTED when unset
//! rather than sent null: every input schema is `additionalProperties: false`, so
//! a null where a string is declared is a `-32602`.
//!
//! The submodules hold the per-domain request types; the enums, the shared
//! newtypes and the response decoders stay here.

use serde_json::{Value, json};
use uuid::Uuid;

use super::{MAX_SYMBOLS_PER_CALL, MAX_SYMBOLS_PER_QUOTE};
pub use taji_robinhood_reads::frame::{McpError, RATE_LIMIT_HOLD, tool_payload};
pub(crate) use taji_robinhood_reads::frame::{
    data_of, is_refusal_text, next_of, rows_of, text, tool_error,
};

pub mod account;
pub mod agent;
pub mod crypto;
pub mod equity;
pub mod options;
pub mod orders;

pub use account::{EquityTaxLots, PnlTradeHistory, RealizedPnl, Transactions};
pub use agent::{
    AddLegendIndicator, AlertCreate, AlertDelete, AlertLog, AlertUpdate, Alerts, AlertsRead,
    LegendChartSettings, LegendInterval, OptionWatchlistChange, ScanConfig, ScanCreate,
    ScanFilters, ScanPreview, WatchlistChange, WatchlistCreate, WatchlistItems, WatchlistUpdate,
};
pub use crypto::{
    CancelCryptoOrder, CryptoKind, CryptoOrder, CryptoOrders, CryptoPositions, CryptoQuotes,
    CryptoSize, CurrencyPairs, RhsAccount,
};
pub use equity::{
    Adjustment, AnalystRatings, Bounds, EarningsCalendar, EquityFundamentals, EquityTradability,
    Financials, FinancialsPeriod, IndexHistoricals, IndexSymbols, Indexes, IndicatorKind,
    InstrumentIds, PoliticianTrades, Search, SecFiling, SecFilingFacts, SecFilingFactsCatalog,
    SecFilingIndex, TechnicalIndicators,
};
pub use options::{
    CancelOptionExercise, ComboLeg, OptionChains, OptionDirection, OptionExercise,
    OptionHistoricals, OptionHours, OptionInstruments, OptionKind, OptionOrder, OptionOrders,
    OptionPositions,
};
pub use orders::{
    AdvancedOrders, CancelOrder, EquityHours, EquityKind, EquityOrder, EquitySide, EquitySize,
    EquityTif, OcoOrder,
};

/// Every READ this module can put on the wire.
///
/// Sealed: no generic `call_tool(name, json)` exists at any visibility, so
/// `place_option_order` is not rejected — it cannot be spelled. See the
/// [`crate::mcp`] module doc for why that is the containment rather than a string
/// check.
///
/// The enum is what makes `tool_name`'s `match` exhaustive: adding a variant without
/// a name is a compile error, and `every_data_call_variant_maps_into_the_allow_list`
/// is the tripwire that fires in review when someone adds one that compiles.
pub enum DataCall {
    Accounts,
    Portfolio(AccountRef),
    EquityPositions {
        account: AccountRef,
        /// `false` only the positions the account no longer holds; the venue's default is `true`.
        nonzero: Option<bool>,
        cursor: Option<String>,
    },
    EquityOrders {
        account: AccountRef,
        order_id: Option<String>,
        /// Any of these states.
        states: Option<Vec<String>>,
        /// `open` or `closed`.
        state_group: Option<String>,
        symbol: Option<String>,
        /// `buy`, `sell` or `sell_short`.
        side: Option<String>,
        /// Orders a page, 1 to 200; 200 when `None`.
        limit: Option<u32>,
        created_at_gte: Option<String>,
        updated_at_gte: Option<String>,
        /// `user`, `agentic`, `recurring`, `drip`, …
        placed_agent: Option<String>,
        /// `true` only agent-initiated orders, `false` only the customer's own.
        agent_initiated: Option<bool>,
        cursor: Option<String>,
    },
    AdvancedOrders(orders::AdvancedOrders),
    EquityQuotes(QuoteRequest),
    EquityHistoricals(HistoricalsRequest),
    EquityPriceBook(SymbolsRequest),
    // Below: typed, checked requests whose answers come back as raw `Value`.
    EquityTradability(equity::EquityTradability),
    EquityFundamentals(equity::EquityFundamentals),
    Financials(equity::Financials),
    AnalystRatings(equity::AnalystRatings),
    TechnicalIndicators(Box<equity::TechnicalIndicators>),
    EarningsCalendar(equity::EarningsCalendar),
    EarningsResults(One),
    SecFilingIndex(equity::SecFilingIndex),
    SecFiling(equity::SecFiling),
    SecFilingFacts(equity::SecFilingFacts),
    SecFilingFactsCatalog(equity::SecFilingFactsCatalog),
    Search(equity::Search),
    PoliticianTrades(equity::PoliticianTrades),
    Indexes(equity::Indexes),
    IndexQuotes(equity::InstrumentIds),
    IndexQuotesBySymbol(equity::IndexSymbols),
    IndexHistoricals(equity::IndexHistoricals),
    OptionChains(options::OptionChains),
    OptionInstruments(Box<options::OptionInstruments>),
    OptionQuotes(equity::InstrumentIds),
    OptionHistoricals(options::OptionHistoricals),
    OptionPositions(Box<options::OptionPositions>),
    OptionOrders(Box<options::OptionOrders>),
    OptionWatchlist,
    CryptoOnboardingInfo,
    CurrencyPairs(crypto::CurrencyPairs),
    CryptoQuotes(crypto::CryptoQuotes),
    CryptoPositions(crypto::CryptoPositions),
    CryptoOrders(Box<crypto::CryptoOrders>),
    EquityTaxLots(account::EquityTaxLots),
    PnlTradeHistory(account::PnlTradeHistory),
    RealizedPnl(Box<account::RealizedPnl>),
    LimitedMarginUpgradeInfo(AccountRef),
    OptionLevelUpgradeInfo(AccountRef),
    TradeApprovalSetting(AccountRef),
    TradeApprovals {
        account: AccountRef,
        approval_ids: Option<ApprovalIds>,
        asset_class: Option<String>,
        cursor: Option<String>,
    },
    Watchlists,
    WatchlistItems(One),
    PopularWatchlists,
    Alerts(agent::Alerts),
    AlertLog(agent::AlertLog),
    Scans,
    ScannerFilterSpecs,
    ScannerDatapoints(One),
    RunScan(One),
    BankAccounts,
    BankingTransactions {
        account_id: Option<String>,
        filter: account::Transactions,
    },
    CreditCardAccount,
    CreditTransactions(account::Transactions),
    LegendLayouts,
    LegendCharts,
    LegendIndicators,
    LegendIndicatorCatalog,
}

impl DataCall {
    /// Exhaustive by construction. The name it maps to must be in `ALLOWED_TOOLS`
    /// or the release-mode assert refuses the send.
    ///
    /// `pub` so `tests/official_schema.rs` can check every variant dispatches through
    /// exactly one list. It is a projection OUT of a constructed call;
    /// nothing anywhere takes a name IN.
    #[must_use]
    pub fn tool_name(&self) -> &'static str {
        match self {
            DataCall::Accounts => "get_accounts",
            DataCall::Portfolio(_) => "get_portfolio",
            DataCall::EquityPositions { .. } => "get_equity_positions",
            DataCall::EquityOrders { .. } => "get_equity_orders",
            DataCall::EquityQuotes(_) => "get_equity_quotes",
            DataCall::EquityHistoricals(_) => "get_equity_historicals",
            DataCall::EquityPriceBook(_) => "get_equity_price_book",
            DataCall::EquityTradability(_) => "get_equity_tradability",
            DataCall::EquityFundamentals(_) => "get_equity_fundamentals",
            DataCall::Financials(_) => "get_financials",
            DataCall::AnalystRatings(_) => "get_equity_analyst_ratings",
            DataCall::TechnicalIndicators(_) => "get_equity_technical_indicators",
            DataCall::EarningsCalendar(_) => "get_earnings_calendar",
            DataCall::EarningsResults(_) => "get_earnings_results",
            DataCall::SecFilingIndex(_) => "get_sec_filing_index",
            DataCall::SecFiling(_) => "get_sec_filing",
            DataCall::SecFilingFacts(_) => "get_sec_filing_facts",
            DataCall::SecFilingFactsCatalog(_) => "get_sec_filing_facts_catalog",
            DataCall::Search(_) => "search",
            DataCall::PoliticianTrades(_) => "get_politician_trades",
            DataCall::Indexes(_) => "get_indexes",
            DataCall::IndexQuotes(_) => "get_index_quotes",
            DataCall::IndexHistoricals(_) => "get_index_historicals",
            DataCall::OptionChains(_) => "get_option_chains",
            DataCall::OptionInstruments(_) => "get_option_instruments",
            DataCall::OptionQuotes(_) => "get_option_quotes",
            DataCall::OptionHistoricals(_) => "get_option_historicals",
            DataCall::OptionPositions(_) => "get_option_positions",
            DataCall::OptionOrders(_) => "get_option_orders",
            DataCall::OptionWatchlist => "get_option_watchlist",
            DataCall::CryptoOnboardingInfo => "get_crypto_account_onboarding_info",
            DataCall::CurrencyPairs(_) => "get_currency_pairs",
            DataCall::CryptoQuotes(_) => "get_crypto_quotes",
            DataCall::CryptoPositions(_) => "get_crypto_positions",
            DataCall::CryptoOrders(_) => "get_crypto_orders",
            DataCall::EquityTaxLots(_) => "get_equity_tax_lots",
            DataCall::PnlTradeHistory(_) => "get_pnl_trade_history",
            DataCall::RealizedPnl(_) => "get_realized_pnl",
            DataCall::LimitedMarginUpgradeInfo(_) => "get_limited_margin_upgrade_info",
            DataCall::OptionLevelUpgradeInfo(_) => "get_option_level_upgrade_info",
            DataCall::TradeApprovalSetting(_) => "get_trade_approval_setting",
            DataCall::TradeApprovals { .. } => "get_trade_approvals",
            DataCall::Watchlists => "get_watchlists",
            DataCall::WatchlistItems(_) => "get_watchlist_items",
            DataCall::PopularWatchlists => "get_popular_watchlists",
            DataCall::Alerts(_) => "get_alerts",
            DataCall::AlertLog(_) => "get_alert_log",
            DataCall::Scans => "get_scans",
            DataCall::ScannerFilterSpecs => "get_scanner_filter_specs",
            DataCall::ScannerDatapoints(_) => "get_scanner_datapoints",
            DataCall::RunScan(_) => "run_scan",
            DataCall::AdvancedOrders(_) => "get_advanced_orders",
            DataCall::IndexQuotesBySymbol(_) => "get_index_quotes",
            DataCall::BankAccounts => "get_bank_accounts",
            DataCall::BankingTransactions { .. } => "get_banking_transactions",
            DataCall::CreditCardAccount => "get_credit_card_account",
            DataCall::CreditTransactions(_) => "get_credit_transactions",
            DataCall::LegendLayouts => "get_legend_layouts",
            DataCall::LegendCharts => "get_legend_charts",
            DataCall::LegendIndicators => "get_legend_indicators",
            DataCall::LegendIndicatorCatalog => "get_legend_indicator_catalog",
        }
    }

    /// The `arguments` object for `tools/call`.
    ///
    /// `adjustment_type` is written here as a CONSTANT rather than read off the
    /// request, which is what makes it un-varyable per call — see
    /// [`HistoricalsRequest`]. An optional argument is OMITTED when it is `None`
    /// rather than sent null: every schema is `additionalProperties: false` and a
    /// null where a string is declared is a `-32602`, not a default.
    #[must_use]
    pub fn arguments(&self) -> Value {
        match self {
            DataCall::Accounts => json!({}),
            DataCall::Portfolio(account) => json!({"account_number": account.0}),
            DataCall::EquityPositions {
                account,
                nonzero,
                cursor,
            } => {
                let mut args = json!({"account_number": account.0});
                put_json(&mut args, "nonzero", nonzero.map(Value::Bool));
                put(&mut args, "cursor", cursor.as_deref());
                args
            }
            DataCall::EquityOrders {
                account,
                order_id,
                states,
                state_group,
                symbol,
                side,
                limit,
                created_at_gte,
                updated_at_gte,
                placed_agent,
                agent_initiated,
                cursor,
            } => {
                let mut args = json!({"account_number": account.0});
                put(&mut args, "order_id", order_id.as_deref());
                put_json(&mut args, "states", states.as_ref().map(|v| json!(v)));
                put(&mut args, "state_group", state_group.as_deref());
                put(&mut args, "symbol", symbol.as_deref());
                put(&mut args, "side", side.as_deref());
                put_json(&mut args, "limit", limit.map(|v| json!(v)));
                put(&mut args, "created_at_gte", created_at_gte.as_deref());
                put(&mut args, "updated_at_gte", updated_at_gte.as_deref());
                put(&mut args, "placed_agent", placed_agent.as_deref());
                put_json(
                    &mut args,
                    "agent_initiated",
                    agent_initiated.map(Value::Bool),
                );
                put(&mut args, "cursor", cursor.as_deref());
                args
            }
            DataCall::EquityQuotes(r) => json!({"symbols": r.symbols}),
            DataCall::EquityHistoricals(r) => json!({
                "symbols": r.symbols,
                "start_time": rfc3339(r.start_time),
                "end_time": rfc3339(r.end_time),
                // ALWAYS explicit, at every interval. Omitting `interval` makes the server
                // auto-select one targeting ~2,500 bars across the range -- it silently changes
                // the GRANULARITY of the answer and, separately, disables the 5,000-bar cap a
                // caller chunks against. A hydration that let the server pick would seed an
                // engine with weekly bars and no error.
                "interval": r.interval.wire(),
                // RTH unless built by `extended`. The vendor's default, written out because a
                // default that moves is a repriced series with nothing refusing.
                "bounds": r.bounds.wire(),
                // `"split"` adjusts for splits and spin-offs, not dividends: each bar carries one
                // cumulative factor, every split and spin-off between it and today (2026-08-21,
                // an identical window asked with `split` and `none`):
                //
                // | Event | Ex-date | `split` against `none` |
                // |---|---|---|
                // | NVDA 10:1 forward split | 2024-06-10 | prices divided by 10; volume scaled inversely |
                // | PG, a dividend payer, no split or spin-off | -- | identical on all six bars |
                // | GE Vernova spin-off | 2024-04-02 | raw's overnight gap removed; factor under 1 |
                // | GE 1-for-8 reverse split | 2021-08-02 | ratio not 8: two later spin-offs also scale those bars |
                //
                // That is `Adjustment::SplitSpinoff`. `day` + `all` answers dividend-adjusted bars;
                // `hour` + `all` is refused `interval must be at least day for adjustment_type all`.
                "adjustment_type": "split",
            }),
            DataCall::EquityPriceBook(r) => json!({"symbols": r.symbols}),
            DataCall::AdvancedOrders(r) => r.arguments(),
            DataCall::IndexQuotesBySymbol(r) => r.arguments(),
            DataCall::BankingTransactions { account_id, filter } => {
                let mut args = filter.arguments();
                put(&mut args, "account_id", account_id.as_deref());
                args
            }
            DataCall::CreditTransactions(filter) => filter.arguments(),
            DataCall::EquityTradability(r) => r.arguments(),
            DataCall::EquityFundamentals(r) => r.arguments(),
            DataCall::Financials(r) => r.arguments(),
            DataCall::AnalystRatings(r) => r.arguments(),
            DataCall::TechnicalIndicators(r) => r.arguments(),
            DataCall::EarningsCalendar(r) => r.arguments(),
            DataCall::SecFilingIndex(r) => r.arguments(),
            DataCall::SecFiling(r) => r.arguments(),
            DataCall::SecFilingFacts(r) => r.arguments(),
            DataCall::SecFilingFactsCatalog(r) => r.arguments(),
            DataCall::Search(r) => r.arguments(),
            DataCall::PoliticianTrades(r) => r.arguments(),
            DataCall::Indexes(r) => r.arguments(),
            DataCall::IndexQuotes(r) | DataCall::OptionQuotes(r) => r.arguments(),
            DataCall::IndexHistoricals(r) => r.arguments(),
            DataCall::OptionChains(r) => r.arguments(),
            DataCall::OptionInstruments(r) => r.arguments(),
            DataCall::OptionHistoricals(r) => r.arguments(),
            DataCall::OptionPositions(r) => r.arguments(),
            DataCall::OptionOrders(r) => r.arguments(),
            DataCall::CurrencyPairs(r) => r.arguments(),
            DataCall::CryptoQuotes(r) => r.arguments(),
            DataCall::CryptoPositions(r) => r.arguments(),
            DataCall::CryptoOrders(r) => r.arguments(),
            DataCall::EquityTaxLots(r) => r.arguments(),
            DataCall::PnlTradeHistory(r) => r.arguments(),
            DataCall::RealizedPnl(r) => r.arguments(),
            DataCall::LimitedMarginUpgradeInfo(account)
            | DataCall::OptionLevelUpgradeInfo(account)
            | DataCall::TradeApprovalSetting(account) => {
                json!({"account_number": account.0})
            }
            DataCall::TradeApprovals {
                account,
                approval_ids,
                asset_class,
                cursor,
            } => {
                let mut args = json!({"account_number": account.0});
                if let Some(ids) = approval_ids {
                    args["approval_ids"] = json!(ids.0.as_slice());
                }
                put(&mut args, "asset_class", asset_class.as_deref());
                put(&mut args, "cursor", cursor.as_deref());
                args
            }
            DataCall::EarningsResults(r)
            | DataCall::WatchlistItems(r)
            | DataCall::ScannerDatapoints(r)
            | DataCall::RunScan(r) => r.arguments(),
            DataCall::Alerts(r) => r.arguments(),
            DataCall::AlertLog(r) => r.arguments(),
            // Every no-argument read: the account is the credential's, and the
            // schema declares no properties at all.
            DataCall::OptionWatchlist
            | DataCall::CryptoOnboardingInfo
            | DataCall::Watchlists
            | DataCall::PopularWatchlists
            | DataCall::Scans
            | DataCall::ScannerFilterSpecs
            | DataCall::BankAccounts
            | DataCall::CreditCardAccount
            | DataCall::LegendLayouts
            | DataCall::LegendCharts
            | DataCall::LegendIndicators
            | DataCall::LegendIndicatorCatalog => json!({}),
        }
    }
}

/// Set `key` when there is a value, and leave the object without it when there is
/// not: every schema here is `additionalProperties: false` and refuses a null where
/// it declares a string.
fn put(args: &mut Value, key: &str, value: Option<&str>) {
    if let (Some(value), Some(map)) = (value, args.as_object_mut()) {
        map.insert(key.to_string(), json!(value));
    }
}

/// [`put`] for an argument that is not a string — a number, a bool, an array or a
/// provider object the schema publishes as free JSON.
fn put_json(args: &mut Value, key: &str, value: Option<Value>) {
    if let (Some(value), Some(map)) = (value, args.as_object_mut()) {
        map.insert(key.to_string(), value);
    }
}

/// A required list argument: non-empty, and inside the vendor's own cap where the
/// tool's description states one.
///
/// It does NOT uppercase: the server normalizes symbols itself, and the lists that
/// are not symbols are UUIDs, where a case change would be a different id.
/// [`SymbolsRequest`] uppercases; the price-book path uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdList(Vec<String>);

impl IdList {
    /// # Errors
    ///
    /// An empty list, an empty entry, or more than `max` where the tool states one.
    pub fn new(values: &[String], max: Option<usize>) -> Result<Self, String> {
        let values: Vec<String> = values.iter().map(|v| v.trim().to_string()).collect();
        if values.is_empty() || values.iter().any(String::is_empty) {
            return Err("this argument is a non-empty list of non-empty words".to_string());
        }
        if let Some(max) = max
            && values.len() > max
        {
            return Err(format!(
                "{} entries in one call; the vendor's cap is {max}",
                values.len()
            ));
        }
        Ok(Self(values))
    }

    #[must_use]
    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
}

/// `get_trade_approvals`' `approval_ids`: at most 100 per call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalIds(IdList);

impl ApprovalIds {
    /// # Errors
    ///
    /// An empty list, an empty entry, or more than 100.
    pub fn new(ids: &[String]) -> Result<Self, String> {
        IdList::new(ids, Some(100)).map(Self)
    }
}

/// The reads and writes whose whole argument object is ONE named word. The enum
/// variant names the tool; this carries the word and the key the schema spells it
/// under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct One {
    key: &'static str,
    value: String,
}

impl One {
    fn new(key: &'static str, value: &str) -> Self {
        Self {
            key,
            value: value.trim().to_string(),
        }
    }

    /// `get_earnings_results`, one symbol a call.
    #[must_use]
    pub fn earnings_results(symbol: &str) -> Self {
        Self::new("symbol", &symbol.to_uppercase())
    }

    /// `get_scanner_datapoints`: `technical`, `price_volume`, `fundamental`, …
    #[must_use]
    pub fn scanner_category(category: &str) -> Self {
        Self::new("category", category)
    }

    /// `run_scan`.
    #[must_use]
    pub fn scan(scan_id: &str) -> Self {
        Self::new("scan_id", scan_id)
    }

    /// `get_watchlist_items`, `follow_watchlist`, `unfollow_watchlist`.
    #[must_use]
    pub fn list(list_id: &str) -> Self {
        Self::new("list_id", list_id)
    }

    fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, self.key, Some(self.value.as_str()));
        args
    }
}

/// The venue's own account number, as every scoped read and every order carries it.
///
/// A newtype rather than a `String` so that an adapter bound to one account cannot
/// pass a symbol, a row id or an empty string where the routing word belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRef(String);

impl AccountRef {
    /// # Errors
    ///
    /// An empty number, or one carrying anything outside the alphabet the venue's
    /// own numbers use — this word goes into a JSON argument the server routes on.
    pub fn new(number: &str) -> Result<Self, String> {
        let number = number.trim();
        if number.is_empty()
            || !number
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!("{} is not an account number", masked(number)));
        }
        Ok(Self(number.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An account number as an error, a log line or a kept request names it: its last four characters.
pub(crate) fn masked(number: &str) -> String {
    let skip = number.chars().count().saturating_sub(4);
    format!("****{}", number.chars().skip(skip).collect::<String>())
}

/// Every bar granularity the vendor spells, off its own schema.
///
/// Closed, and deliberately not a `&str`: an interval the vendor does not spell is
/// a refusal at the adapter, never a string that reaches the wire and comes back as
/// an auto-selected granularity. A Taji timeframe with no member here is unmapped
/// ([`Interval::of_minutes`] answers `None`) and the adapter says so.
///
/// Not every tool takes every word — `5second` is the index tool's alone, which
/// [`HistoricalsRequest::new`] refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interval {
    FiveSecond,
    FifteenSecond,
    ThirtySecond,
    Minute,
    FiveMinute,
    TenMinute,
    ThirtyMinute,
    Hour,
    FourHour,
    Day,
    Week,
    Month,
    ThreeMonth,
    SixMonth,
    Year,
    FiveYear,
    TenYear,
    TwentyYear,
    FiftyYear,
}

impl Interval {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::FiveSecond => "5second",
            Self::FifteenSecond => "15second",
            Self::ThirtySecond => "30second",
            // The 1-minute bar is `minute`, not `1minute`.
            Self::Minute => "minute",
            Self::FiveMinute => "5minute",
            Self::TenMinute => "10minute",
            Self::ThirtyMinute => "30minute",
            Self::Hour => "hour",
            Self::FourHour => "4hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::ThreeMonth => "3month",
            Self::SixMonth => "6month",
            Self::Year => "year",
            Self::FiveYear => "5year",
            Self::TenYear => "10year",
            Self::TwentyYear => "20year",
            Self::FiftyYear => "50year",
        }
    }

    /// The vendor word for a bar of `minutes`, or `None` where it spells none.
    /// A caller passes its own timeframe's minute count; a 15-minute bar has no
    /// vendor word and is unmapped rather than approximated, and the calendar
    /// intervals (month and coarser) have no fixed minute count to ask by.
    #[must_use]
    pub const fn of_minutes(minutes: i64) -> Option<Self> {
        match minutes {
            1 => Some(Self::Minute),
            5 => Some(Self::FiveMinute),
            10 => Some(Self::TenMinute),
            30 => Some(Self::ThirtyMinute),
            60 => Some(Self::Hour),
            240 => Some(Self::FourHour),
            1_440 => Some(Self::Day),
            10_080 => Some(Self::Week),
            _ => None,
        }
    }
}

/// One `get_equity_historicals` request, constructor-checked against the wire's own
/// limits.
///
/// **Adjustment is NOT a field.** It is a constant baked into
/// `DataCall::arguments` (`"split"`), so no caller can vary the price basis per
/// call — the knob whose silent movement would reprice every series a consumer
/// ranks. Bounds is `Regular` from [`Self::new`]; only [`Self::extended`] and
/// [`Self::h24`] set another. `interval` IS a field, because
/// the granularity is the caller's question, but it is an [`Interval`] and never a
/// string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalsRequest {
    /// 1..=[`MAX_SYMBOLS_PER_CALL`], uppercase, in the caller's order.
    ///
    /// `pub(super)` rather than private so that [`crate::mcp::venue_reads::live_minutes`]
    /// can set `bounds` on a request [`Self::new`] built; no code
    /// outside `mcp` can reach these fields, so [`Self::new`] remains the only way
    /// in from anywhere a consumer lives.
    pub(super) symbols: Vec<String>,
    pub(super) start_time: jiff::Timestamp,
    /// EXCLUSIVE on the wire: the window is half-open `[start, end)` and honored
    /// exactly.
    pub(super) end_time: jiff::Timestamp,
    pub(super) interval: Interval,
    pub(super) bounds: Bounds,
}

impl HistoricalsRequest {
    /// # Errors
    ///
    /// 0 or more than [`MAX_SYMBOLS_PER_CALL`] symbols, `start >= end_exclusive`, or
    /// [`Interval::FiveSecond`], which only `get_index_historicals` lists.
    ///
    /// This constructor enforces only what the WIRE enforces, deliberately. The
    /// bar-cap chunk arithmetic is the caller's job against its own calendar, so a
    /// violation here is always our bug and is loud rather than a 400 from the
    /// vendor three seconds later.
    pub fn new(
        symbols: &[String],
        start: jiff::Timestamp,
        end_exclusive: jiff::Timestamp,
        interval: Interval,
    ) -> Result<Self, String> {
        if symbols.is_empty() {
            return Err("a historicals request needs at least one symbol".to_string());
        }
        if symbols.len() > MAX_SYMBOLS_PER_CALL {
            return Err(format!(
                "{} symbols in one get_equity_historicals call; the vendor cap is \
                 {MAX_SYMBOLS_PER_CALL} and refuses {} loudly",
                symbols.len(),
                symbols.len()
            ));
        }
        if interval == Interval::FiveSecond {
            return Err("get_equity_historicals does not list 5second; only \
                 get_index_historicals does"
                .to_string());
        }
        if start >= end_exclusive {
            return Err(format!(
                "the wire window is half-open [start, end) so start must precede end; got \
                 {start} .. {end_exclusive}"
            ));
        }
        Ok(Self {
            // The schema says uppercase. Normalizing here rather than trusting the
            // caller keeps the one place that talks to the vendor responsible for
            // the vendor's spelling rule.
            symbols: symbols.iter().map(|s| s.to_uppercase()).collect(),
            start_time: start,
            end_time: end_exclusive,
            interval,
            bounds: Bounds::Regular,
        })
    }

    /// Bars of `interval` over the extended session (04:00–20:00 ET), the
    /// in-progress minute included.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn extended(
        symbols: &[String],
        start: jiff::Timestamp,
        end_exclusive: jiff::Timestamp,
        interval: Interval,
    ) -> Result<Self, String> {
        Ok(Self {
            bounds: Bounds::Extended,
            ..Self::new(symbols, start, end_exclusive, interval)?
        })
    }

    /// Bars of `interval` over the 24/5 bounds (`24_5`): the whole day, the
    /// night included.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn h24(
        symbols: &[String],
        start: jiff::Timestamp,
        end_exclusive: jiff::Timestamp,
        interval: Interval,
    ) -> Result<Self, String> {
        Ok(Self {
            bounds: Bounds::Hours24x5,
            ..Self::new(symbols, start, end_exclusive, interval)?
        })
    }

    /// The symbols as they will go on the wire — what a caller reconciles
    /// `not_found` against.
    pub fn symbols(&self) -> &[String] {
        &self.symbols
    }
}

/// One `get_equity_quotes` request: 1..=[`MAX_SYMBOLS_PER_QUOTE`] uppercase symbols.
/// The cap is the type's, not an argument, because it is the vendor's own
/// degradation threshold rather than a caller's preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteRequest {
    symbols: Vec<String>,
}

impl QuoteRequest {
    /// # Errors
    ///
    /// 0 or more than [`MAX_SYMBOLS_PER_QUOTE`] symbols.
    pub fn new(symbols: &[String]) -> Result<Self, String> {
        if symbols.is_empty() || symbols.len() > MAX_SYMBOLS_PER_QUOTE {
            return Err(format!(
                "a quotes request takes 1..={MAX_SYMBOLS_PER_QUOTE} symbols; above the cap the \
                 venue omits `closes` from every row rather than refusing. Got {}",
                symbols.len()
            ));
        }
        Ok(Self {
            symbols: symbols.iter().map(|s| s.to_uppercase()).collect(),
        })
    }

    #[must_use]
    pub fn symbols(&self) -> &[String] {
        &self.symbols
    }
}

/// A `get_equity_price_book` request: 1..=`max` uppercase symbols (the book takes
/// at most 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolsRequest {
    symbols: Vec<String>,
}

impl SymbolsRequest {
    /// # Errors
    ///
    /// 0 or more than `max` symbols.
    pub fn new(symbols: &[String], max: usize) -> Result<Self, String> {
        if symbols.is_empty() || symbols.len() > max {
            return Err(format!(
                "a symbols request takes 1..={max} symbols; got {}",
                symbols.len()
            ));
        }
        Ok(Self {
            symbols: symbols.iter().map(|s| s.to_uppercase()).collect(),
        })
    }

    pub fn symbols(&self) -> &[String] {
        &self.symbols
    }
}

/// Every ORDER-SHAPED request this module can put on the wire — the second sealed
/// enum, checked against [`super::ORDER_TOOLS`] by its own release-mode assert.
pub enum OrderCall {
    PlaceEquity(EquityOrder),
    CancelEquity {
        account: AccountRef,
        order_id: String,
    },
    /// The same order, simulated: the venue's quote and its pre-trade alerts, no
    /// book movement. Taji's gate and envelope are its own review; this exists so
    /// an agent can ask the venue for one.
    ReviewEquity(EquityOrder),
    PlaceOption(Box<options::OptionOrder>),
    ReviewOption(Box<options::OptionOrder>),
    CancelOption(orders::CancelOrder),
    ExerciseOption(options::OptionExercise),
    CancelOptionExercise(options::CancelOptionExercise),
    PlaceCrypto(Box<crypto::CryptoOrder>),
    PreviewCrypto(Box<crypto::CryptoOrder>),
    CancelCrypto(crypto::CancelCryptoOrder),
    PlaceAdvanced(Box<orders::OcoOrder>),
    ReviewAdvanced(Box<orders::OcoOrder>),
    CancelAdvanced(orders::CancelOrder),
    /// Unwired: a write on an order's fate.
    DeclineTradeApproval {
        account: AccountRef,
        approval_id: String,
    },
}

impl OrderCall {
    /// Exhaustive by construction, and every name must be in [`super::ORDER_TOOLS`]
    /// or the release-mode assert in `dispatch_order` refuses the send.
    #[must_use]
    pub fn tool_name(&self) -> &'static str {
        match self {
            OrderCall::PlaceEquity(_) => "place_equity_order",
            OrderCall::CancelEquity { .. } => "cancel_equity_order",
            OrderCall::ReviewEquity(_) => "review_equity_order",
            OrderCall::PlaceOption(_) => "place_option_order",
            OrderCall::ReviewOption(_) => "review_option_order",
            OrderCall::CancelOption(_) => "cancel_option_order",
            OrderCall::ExerciseOption(_) => "exercise_option",
            OrderCall::CancelOptionExercise(_) => "cancel_option_exercise",
            OrderCall::PlaceCrypto(_) => "place_crypto_order",
            OrderCall::PreviewCrypto(_) => "preview_crypto_order",
            OrderCall::CancelCrypto(_) => "cancel_crypto_order",
            OrderCall::PlaceAdvanced(_) => "place_advanced_order",
            OrderCall::ReviewAdvanced(_) => "review_advanced_order",
            OrderCall::CancelAdvanced(_) => "cancel_advanced_order",
            OrderCall::DeclineTradeApproval { .. } => "decline_trade_approval",
        }
    }

    #[must_use]
    pub fn arguments(&self) -> Value {
        match self {
            OrderCall::PlaceEquity(order) => order.arguments(),
            OrderCall::CancelEquity { account, order_id } => {
                json!({"account_number": account.0, "order_id": order_id})
            }
            OrderCall::ReviewEquity(order) => order.review_arguments(),
            OrderCall::CancelOption(cancel) => cancel.arguments(),
            OrderCall::PlaceOption(order) => order.arguments(),
            OrderCall::ReviewOption(order) => order.review_arguments(),
            OrderCall::ExerciseOption(exercise) => exercise.arguments(),
            OrderCall::CancelOptionExercise(cancel) => cancel.arguments(),
            OrderCall::PlaceCrypto(order) => order.arguments(),
            OrderCall::PreviewCrypto(order) => order.preview_arguments(),
            OrderCall::CancelCrypto(cancel) => cancel.arguments(),
            OrderCall::PlaceAdvanced(order) => order.arguments(),
            OrderCall::ReviewAdvanced(order) => order.review_arguments(),
            OrderCall::CancelAdvanced(cancel) => cancel.arguments(),
            OrderCall::DeclineTradeApproval {
                account,
                approval_id,
            } => json!({"account_number": account.0, "approval_id": approval_id}),
        }
    }

    /// The intent ref this call stakes, which an unanswered send is reconciled
    /// by: a PLACE (and an exercise) carries one, and everything else is either
    /// idempotent (a cancel) or moves no book (a review, a preview). Exhaustive, as a
    /// call with none is resent once after a forgotten session.
    pub(crate) fn ref_id(&self) -> Option<Uuid> {
        match self {
            OrderCall::PlaceEquity(order) => Some(order.ref_id()),
            OrderCall::PlaceOption(order) => Some(order.ref_id()),
            OrderCall::ExerciseOption(exercise) => Some(exercise.ref_id()),
            OrderCall::PlaceCrypto(order) => Some(order.ref_id()),
            OrderCall::PlaceAdvanced(order) => Some(order.ref_id()),
            OrderCall::CancelEquity { .. }
            | OrderCall::ReviewEquity(_)
            | OrderCall::ReviewOption(_)
            | OrderCall::CancelOption(_)
            | OrderCall::CancelOptionExercise(_)
            | OrderCall::PreviewCrypto(_)
            | OrderCall::CancelCrypto(_)
            | OrderCall::ReviewAdvanced(_)
            | OrderCall::CancelAdvanced(_)
            | OrderCall::DeclineTradeApproval { .. } => None,
        }
    }
}

/// Every WRITE on the agent's own half of the endpoint — watchlists, alerts,
/// scans and a Legend chart's settings — and the whole of [`super::McpSession::agent`]'s vocabulary, checked
/// against [`super::AGENT_TOOLS`] by its own release-mode assert.
///
/// A third enum rather than a wing of [`OrderCall`] because these move no book and
/// no money: keeping them apart is what lets the order dispatch stay exactly as
/// narrow as it is.
pub enum AgentCall {
    WatchlistAdd(agent::WatchlistChange),
    WatchlistRemove(agent::WatchlistChange),
    WatchlistCreate(agent::WatchlistCreate),
    WatchlistUpdate(agent::WatchlistUpdate),
    WatchlistFollow(One),
    WatchlistUnfollow(One),
    OptionWatchlistAdd(agent::OptionWatchlistChange),
    OptionWatchlistRemove(agent::OptionWatchlistChange),
    AlertCreate(agent::AlertCreate),
    AlertUpdate(agent::AlertUpdate),
    AlertDelete(agent::AlertDelete),
    AlertsMarkRead(agent::AlertsRead),
    ScanCreate(Box<agent::ScanCreate>),
    ScanUpdateConfig(agent::ScanConfig),
    ScanUpdateFilters(agent::ScanFilters),
    ScanPreview(agent::ScanPreview),
    LegendChartSettings(agent::LegendChartSettings),
    AddLegendIndicator(agent::AddLegendIndicator),
}

impl AgentCall {
    #[must_use]
    pub fn tool_name(&self) -> &'static str {
        match self {
            AgentCall::WatchlistAdd(_) => "add_to_watchlist",
            AgentCall::WatchlistRemove(_) => "remove_from_watchlist",
            AgentCall::WatchlistCreate(_) => "create_watchlist",
            AgentCall::WatchlistUpdate(_) => "update_watchlist",
            AgentCall::WatchlistFollow(_) => "follow_watchlist",
            AgentCall::WatchlistUnfollow(_) => "unfollow_watchlist",
            AgentCall::OptionWatchlistAdd(_) => "add_option_to_watchlist",
            AgentCall::OptionWatchlistRemove(_) => "remove_option_from_watchlist",
            AgentCall::AlertCreate(_) => "create_alert",
            AgentCall::AlertUpdate(_) => "update_alert",
            AgentCall::AlertDelete(_) => "delete_alert",
            AgentCall::AlertsMarkRead(_) => "mark_alerts_read",
            AgentCall::ScanCreate(_) => "create_scan",
            AgentCall::ScanUpdateConfig(_) => "update_scan_config",
            AgentCall::ScanUpdateFilters(_) => "update_scan_filters",
            AgentCall::ScanPreview(_) => "preview_scan",
            AgentCall::LegendChartSettings(_) => "set_legend_chart_settings",
            AgentCall::AddLegendIndicator(_) => "add_legend_indicator",
        }
    }

    #[must_use]
    pub fn arguments(&self) -> Value {
        match self {
            AgentCall::WatchlistAdd(change) | AgentCall::WatchlistRemove(change) => {
                change.arguments()
            }
            AgentCall::WatchlistCreate(create) => create.arguments(),
            AgentCall::WatchlistUpdate(update) => update.arguments(),
            AgentCall::WatchlistFollow(list) | AgentCall::WatchlistUnfollow(list) => {
                list.arguments()
            }
            AgentCall::OptionWatchlistAdd(change) | AgentCall::OptionWatchlistRemove(change) => {
                change.arguments()
            }
            AgentCall::AlertCreate(create) => create.arguments(),
            AgentCall::AlertUpdate(update) => update.arguments(),
            AgentCall::AlertDelete(delete) => delete.arguments(),
            AgentCall::AlertsMarkRead(read) => read.arguments(),
            AgentCall::ScanCreate(create) => create.arguments(),
            AgentCall::ScanUpdateConfig(config) => config.arguments(),
            AgentCall::ScanUpdateFilters(filters) => filters.arguments(),
            AgentCall::ScanPreview(preview) => preview.arguments(),
            AgentCall::LegendChartSettings(settings) => settings.arguments(),
            AgentCall::AddLegendIndicator(add) => add.arguments(),
        }
    }
}

/// What the venue said about an order it took: its id and its state, off the order
/// row a place answers ([`decode_ack`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderAck {
    pub order_id: String,
    pub state: String,
}

/// One account this credential reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgenticAccount {
    pub number: String,
    /// Whether the Agentic credential may TRADE this account. The credential lists
    /// every account the login holds and may trade exactly one of them.
    pub agentic_allowed: bool,
    /// The numeric id the crypto tools route on (`rhs_account_number`).
    pub rhs_number: Option<String>,
    /// The venue's own word for the kind of account (`margin`, `cash`).
    pub kind: String,
    /// `option_level_<n>`, `None` where the row carries none.
    pub option_level: Option<String>,
}

/// The account's money, in the venue's own words. Nothing here is summed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Portfolio {
    pub equity: String,
    pub buying_power: String,
}

/// One open position, undecoded. Prices stay strings for the reason [`RawBar`]'s do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPosition {
    pub symbol: String,
    pub quantity: String,
    /// The venue's own key and the venue's own meaning: what the shares were bought
    /// at. It publishes no `average_cost`, and a reader who assumes otherwise gets
    /// `Shape("no average_cost")` on every held row. `None` while the venue is
    /// still reconciling the position.
    pub average_buy_price: Option<String>,
}

/// One execution off an order row: its price and share count, as the venue spelled them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFill {
    pub price: String,
    pub quantity: String,
}

/// One order row, undecoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawOrder {
    /// Off the row's `id` — the venue spells `order_id` only as a cancel ARGUMENT.
    pub order_id: String,
    /// The venue's own word, passed through: nothing here parses it into a state
    /// machine.
    pub state: String,
    pub symbol: String,
    pub side: String,
    /// `None` on a dollar-based order, whose row states `dollar_based_amount` and
    /// sometimes no `quantity` (`get_equity_orders`).
    pub quantity: Option<String>,
    /// `dollar_based_amount.amount`: the dollars a dollar-based order asked.
    pub dollars: Option<String>,
    /// The row's own aggregates, where this venue states a fill. Absent or null on
    /// a row that has not printed.
    pub cumulative_quantity: Option<String>,
    pub average_price: Option<String>,
    /// The row's `executions[]`, read only to price a fill whose `average_price` is
    /// null (a cumulative answer and a per-execution one would book the same shares
    /// twice). An entry stating no `price` or no `quantity` is not kept.
    pub executions: Vec<RawFill>,
    pub last_transaction_at: Option<String>,
    /// The limit asked; the place read-back matches on it.
    pub price: Option<String>,
    /// A stop's trigger; an OCO's stop-loss leg is the one stating it.
    pub stop_price: Option<String>,
    /// The venue's order type word (`market`, `limit`, `stop_market`, `stop_limit`).
    pub order_type: Option<String>,
    /// The venue's trigger word (`immediate`, `stop`).
    pub trigger: Option<String>,
    /// The venue's time-in-force word (`gfd`, `gtc`).
    pub time_in_force: Option<String>,
    /// ISO 8601 UTC; the place read-back's window.
    pub created_at: Option<String>,
    /// The venue's own id for the place, never the `ref_id` sent: an equity and
    /// an OCO place with no approval both answered another (measured 2026-11-20).
    pub ref_id: Option<String>,
}

/// One symbol's bars as the vendor spelled them.
///
/// `Debug` is DERIVED here and on the other wire shapes, unlike on
/// [`crate::mcp::McpSession`], and the difference is the rule rather than an
/// inconsistency: these carry prices, symbols and vendor prose, and none of them can
/// hold credential material. `McpSession` holds an AES key, so its `Debug` is
/// hand-written to print nothing.
///
/// OHLC stay STRINGS here. Numeric mapping — and its refusals — belong to the
/// consumer, so a malformed price is refused with that consumer's per-symbol,
/// per-field context rather than as a wire-decode error that has lost it.
#[derive(Debug, Clone, PartialEq)]
pub struct RawSeries {
    pub symbol: String,
    pub bars: Vec<RawBar>,
}

/// One bar, undecoded.
#[derive(Debug, Clone, PartialEq)]
pub struct RawBar {
    pub begins_at: String,
    pub open_price: String,
    pub high_price: String,
    pub low_price: String,
    pub close_price: String,
    pub volume: u64,
    /// The vendor omits this field entirely when the bar is real; it is present and
    /// `true` only on a bar the server SYNTHESIZED to fill a gap.
    ///
    /// **Absent-means-false is documented wire semantics, not a `#[serde(default)]`
    /// on a persisted shape.** The tool's own description states it — *"If the bar's
    /// interpolated field is true, bar was synthesized to fill a gap and carry no
    /// new information"* — and 0 of 78,012 measured daily RTH bars carried it. This
    /// struct is never serialized, never persisted, and never read back from
    /// anything but a live response.
    pub interpolated: bool,
}

/// A parsed `get_equity_historicals` answer.
#[derive(Debug, Clone, PartialEq)]
pub struct RawHistoricals {
    /// `data.not_found` on the success path, and `missing_instruments` on the
    /// alone-error path.
    ///
    /// The success path does NOT sub-categorize: a mixed batch reports one flat
    /// array, so everything it names lands here. The two categories are only
    /// distinguishable when a bad symbol is asked about ALONE.
    pub missing: Vec<String>,
    /// `inactive_instruments` from the alone-error path only. Always empty on a
    /// success.
    pub inactive: Vec<String>,
    pub results: Vec<RawSeries>,
}

/// RFC3339 UTC, the spelling the schema's own example uses (`2026-01-01T00:00:00Z`).
///
/// `jiff::Timestamp`'s `Display` is RFC3339 already; it is routed through one
/// function so the wire spelling is stated in one place rather than at each of three
/// parameter sites.
fn rfc3339(ts: jiff::Timestamp) -> String {
    ts.to_string()
}

/// JSON-RPC envelope -> [`RawHistoricals`], or the error class it really is.
///
/// Split out of [`crate::mcp::McpSession::historicals`] so the whole decode is
/// testable without a wire: `a_refused_frame_classifies_by_its_text` replays an envelope through
/// `parse_rpc_body` into exactly this function, which is what makes it a test
/// of the SHIPPING path rather than of a parallel one.
pub(crate) fn decode_historicals(
    value: &Value,
    requested: &[String],
) -> Result<RawHistoricals, McpError> {
    if let Some(e) = tool_error(value, requested) {
        return Err(e);
    }

    let payload = tool_payload(value);
    let data = payload
        .get("data")
        .ok_or_else(|| McpError::Vendor("the tool result carried no `data` object".to_string()))?;

    // MANDATORY READ. A consumer that skips this hands back nine symbols out of ten
    // and believes it asked for nine -- a partial population manufactured entirely on
    // our side out of a signal the server did send.
    let missing: Vec<String> = data
        .get("not_found")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut results = Vec::new();
    for entry in data
        .get("results")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let symbol = entry
            .get("symbol")
            .and_then(Value::as_str)
            .ok_or_else(|| McpError::Vendor("a results entry carried no `symbol`".to_string()))?
            .to_string();
        let mut bars = Vec::new();
        for bar in entry
            .get("bars")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let field = |key: &str| -> Result<String, McpError> {
                bar.get(key)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| {
                        McpError::Vendor(format!("{symbol}: a bar carried no string `{key}`"))
                    })
            };
            bars.push(RawBar {
                begins_at: field("begins_at")?,
                open_price: field("open_price")?,
                high_price: field("high_price")?,
                low_price: field("low_price")?,
                close_price: field("close_price")?,
                volume: bar.get("volume").and_then(Value::as_u64).ok_or_else(|| {
                    McpError::Vendor(format!("{symbol}: a bar carried no integer `volume`"))
                })?,
                // Absent => false. See `RawBar::interpolated`.
                interpolated: bar
                    .get("interpolated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
        results.push(RawSeries { symbol, bars });
    }

    Ok(RawHistoricals {
        missing,
        // Only the alone-error path distinguishes the two categories.
        inactive: Vec::new(),
        results,
    })
}

// ── The response decoders ────────────────────────────────────────────────────
//
// ONE function per tool, each reading NAMED keys off the payload and taking only
// what a Taji node needs. Every absent key is `McpError::Shape("<tool>: no
// <key>")` and never a default: a zero buying power or an absent order state read
// as a fact would move the book on a shape nobody measured.
//
// RESPONSE keys were measured 2026-09-19 for the five reads, and the position row,
// order row and `next` cursor on 2026-09-20 against an account that held both, and
// the place ack on 2026-09-22 off the first live order; every other order-path
// answer on 2026-09-25.
// A decoder a capture breaks is a fix in the same change.

/// `get_accounts` -> every account this credential LISTS, with the one fact that
/// decides which of them it may trade.
pub fn decode_accounts(value: &Value) -> Result<Vec<AgenticAccount>, McpError> {
    const TOOL: &str = "get_accounts";
    let data = data_of(TOOL, value)?;
    rows_of(TOOL, &data, "accounts")?
        .iter()
        .map(|row| {
            Ok(AgenticAccount {
                number: text(TOOL, row, "account_number")?,
                // Absent is a REFUSAL, not `false`: a credential whose tradable
                // account we could not identify must bind nothing at all.
                agentic_allowed: row
                    .get("agentic_allowed")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| McpError::Shape(format!("{TOOL}: no agentic_allowed")))?,
                kind: text(TOOL, row, "type")?,
                rhs_number: maybe_text(row, "rhs_account_number"),
                option_level: maybe_text(row, "option_level"),
            })
        })
        .collect()
}

/// `get_portfolio` -> the account's money, verbatim (keys measured 2026-09-19).
/// `equity` is `total_value`, the account's whole value as Alpaca's `equity` means;
/// `buying_power` is the nested `buying_power.buying_power`.
pub fn decode_portfolio(value: &Value) -> Result<Portfolio, McpError> {
    const TOOL: &str = "get_portfolio";
    let data = data_of(TOOL, value)?;
    let power = data
        .get("buying_power")
        .ok_or_else(|| McpError::Shape(format!("{TOOL}: no buying_power")))?;
    Ok(Portfolio {
        equity: text(TOOL, &data, "total_value")?,
        buying_power: text(TOOL, power, "buying_power")?,
    })
}

/// `get_equity_positions` -> one page of positions and the cursor after it.
pub fn decode_positions(value: &Value) -> Result<(Vec<RawPosition>, Option<String>), McpError> {
    const TOOL: &str = "get_equity_positions";
    let data = data_of(TOOL, value)?;
    let mut rows = Vec::new();
    for row in rows_of(TOOL, &data, "positions")? {
        let quantity = text(TOOL, &row, "quantity")?;
        // A closed position stays listed at zero with no `average_buy_price`
        // (measured 2026-09-24); it is no position.
        if quantity
            .parse::<rust_decimal::Decimal>()
            .is_ok_and(|q| q.is_zero())
        {
            continue;
        }
        rows.push(RawPosition {
            symbol: text(TOOL, &row, "symbol")?,
            quantity,
            average_buy_price: maybe_text(&row, "average_buy_price"),
        });
    }
    Ok((rows, next_of(&data)))
}

/// `get_equity_orders` -> one page of orders and the cursor after it.
pub fn decode_orders(value: &Value) -> Result<(Vec<RawOrder>, Option<String>), McpError> {
    const TOOL: &str = "get_equity_orders";
    let data = data_of(TOOL, value)?;
    let rows = rows_of(TOOL, &data, "orders")?
        .iter()
        .map(|row| order_row(TOOL, row))
        .collect::<Result<Vec<_>, McpError>>()?;
    Ok((rows, next_of(&data)))
}

pub(crate) fn order_row(tool: &str, row: &Value) -> Result<RawOrder, McpError> {
    Ok(RawOrder {
        order_id: text(tool, row, "id")?,
        state: text(tool, row, "state")?,
        symbol: text(tool, row, "symbol")?,
        side: text(tool, row, "side")?,
        quantity: maybe_text(row, "quantity"),
        dollars: maybe_text(&row["dollar_based_amount"], "amount"),
        cumulative_quantity: maybe_text(row, "cumulative_quantity"),
        average_price: maybe_text(row, "average_price"),
        executions: row
            .get("executions")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter_map(|fill| {
                Some(RawFill {
                    price: maybe_text(fill, "price")?,
                    quantity: maybe_text(fill, "quantity")?,
                })
            })
            .collect(),
        last_transaction_at: maybe_text(row, "last_transaction_at"),
        price: maybe_text(row, "price"),
        stop_price: maybe_text(row, "stop_price"),
        order_type: maybe_text(row, "type"),
        trigger: maybe_text(row, "trigger"),
        time_in_force: maybe_text(row, "time_in_force"),
        created_at: maybe_text(row, "created_at"),
        ref_id: maybe_text(row, "ref_id"),
    })
}

/// A named string a row may omit, null or leave `""` (a market order's `price`
/// and `premium`, measured 2026-10-08). Only for fields whose absence is a fact
/// (nothing has filled yet), never for one an adapter would default.
pub(crate) fn maybe_text(row: &Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .filter(|raw| !raw.is_empty())
        .map(str::to_string)
}

/// A place answer -> the id and the state, which is all the seat consumes: the
/// ORDER ROW under `data.order` on the equity, option and crypto place tools
/// (measured 2026-09-22 and 2026-09-25), the GROUP ROW under
/// `data.advanced_order` on `place_advanced_order` (measured 2026-11-20).
pub fn decode_ack(tool: &str, value: &Value) -> Result<OrderAck, McpError> {
    let data = data_of(tool, value)?;
    let key = if tool == "place_advanced_order" {
        "advanced_order"
    } else {
        "order"
    };
    let order = data.get(key).filter(|row| !row.is_null()).ok_or_else(|| {
        McpError::Shape(format!(
            "{tool}: no order in the reply; if Robinhood trade approvals are on, this \
                 order is waiting for your approval in the Robinhood app"
        ))
    })?;
    Ok(OrderAck {
        order_id: text(tool, order, "id")?,
        state: text(tool, order, "state")?,
    })
}

/// `get_trade_approval_setting` -> whether approvals are OFF:
/// `data.setting.human_must_approve_trades` (measured 2026-10-20). Off only on a
/// JSON `false`; `true` is on, and anything else is a refusal.
pub fn decode_approvals_off(value: &Value) -> Result<bool, McpError> {
    const TOOL: &str = "get_trade_approval_setting";
    match data_of(TOOL, value)?.pointer("/setting/human_must_approve_trades") {
        Some(Value::Bool(on)) => Ok(!on),
        other => Err(McpError::Shape(format!(
            "{TOOL}: setting.human_must_approve_trades is {other:?}, not a bool"
        ))),
    }
}

/// A cancel answer: `data.accepted` on all three cancel tools (measured 2026-09-25
/// on the equity and option ones). Accepted is the REQUEST taken, not the order
/// cancelled — the order read says when it is.
pub fn decode_accepted(tool: &str, value: &Value) -> Result<(), McpError> {
    match data_of(tool, value)?
        .get("accepted")
        .and_then(Value::as_bool)
    {
        Some(true) => Ok(()),
        Some(false) => Err(McpError::Vendor(format!(
            "{tool}: the cancel was not accepted"
        ))),
        None => Err(McpError::Shape(format!("{tool}: no accepted"))),
    }
}

/// `get_equity_quotes` -> the venue's own `quote` object, one per REQUESTED symbol.
///
/// The vendor drops symbols it cannot resolve with no
/// `not_found` array and no error (measured 2026-08-21 and again 2026-09-19, 4
/// requested / 3 returned), so a missing row is a loud refusal naming every
/// casualty rather than a short list the caller would read as the whole answer.
pub fn decode_quotes(value: &Value, requested: &[String]) -> Result<Vec<Value>, McpError> {
    let (answered, missing) = decode_quote_rows(value, requested)?;
    if !missing.is_empty() {
        return Err(McpError::Shape(format!(
            "get_equity_quotes: the venue answered no row for {missing:?}; it drops symbols it \
             cannot resolve without saying so"
        )));
    }
    Ok(answered)
}

/// `get_equity_quotes` -> the rows the venue answered, in the caller's order,
/// and the requested symbols it dropped.
///
/// A row is `{quote, close}` (keys measured 2026-09-19); the `quote` half is
/// returned undecoded, flat, in the venue's own field names, and `close` is
/// dropped.
pub fn decode_quote_rows(
    value: &Value,
    requested: &[String],
) -> Result<(Vec<Value>, Vec<String>), McpError> {
    const TOOL: &str = "get_equity_quotes";
    if let Some(e) = tool_error(value, requested) {
        return Err(e);
    }
    let data = data_of(TOOL, value)?;
    let quotes: Vec<Value> = rows_of(TOOL, &data, "results")?
        .iter()
        .map(|row| {
            row.get("quote")
                .cloned()
                .ok_or_else(|| McpError::Shape(format!("{TOOL}: no quote")))
        })
        .collect::<Result<_, _>>()?;
    let mut answered = Vec::with_capacity(requested.len());
    let mut missing = Vec::new();
    for symbol in requested {
        match quotes
            .iter()
            .find(|row| row.get("symbol").and_then(Value::as_str) == Some(symbol.as_str()))
        {
            Some(row) => answered.push(row.clone()),
            None => missing.push(symbol.clone()),
        }
    }
    Ok((answered, missing))
}

#[cfg(test)]
mod tests {
    use taji_robinhood_reads::frame::is_rate_limited_text;

    use super::*;
    use crate::mcp::{AGENT_TOOLS, ALLOWED_TOOLS, ORDER_TOOLS};

    /// A REST body (a web-app read's) is its own data; a frame is unwrapped.
    #[test]
    fn a_bare_body_is_its_own_data() {
        let body = json!({"results": [{"symbol": "ZZA"}]});
        assert_eq!(data_of("t", &body).expect("the body"), body);
        let frame = json!({"result": {"structuredContent": {"data": body.clone()}}});
        assert_eq!(data_of("t", &frame).expect("the frame's data"), body);
        assert!(data_of("t", &json!({"error": {"message": "no"}})).is_err());
    }

    fn ts(s: &str) -> jiff::Timestamp {
        s.parse().expect("timestamp")
    }

    fn syms(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_string()).collect()
    }

    /// A FAKE account number, never a venue's.
    const ACCOUNT: &str = "RH1EXAMPLE01";

    fn account() -> AccountRef {
        AccountRef::new(ACCOUNT).expect("a fake account number")
    }

    /// The containment control, asserted as a literal.
    ///
    /// A list is what a dispatch may name, so an entry added to one is a tool this
    /// process could put on the wire. This test is what makes that an explicit,
    /// reviewed act rather than a one-word diff nobody notices. Three lists because
    /// they guard three dispatches: a read path that could name an order tool would
    /// be one bug away from placing one.
    ///
    /// `tests/official_schema.rs` holds each variant to exactly one of the three.
    #[test]
    fn each_dispatch_names_exactly_the_tools_of_its_own_list() {
        assert_eq!(
            ORDER_TOOLS,
            [
                "place_equity_order",
                "cancel_equity_order",
                "review_equity_order",
                "place_option_order",
                "review_option_order",
                "cancel_option_order",
                "exercise_option",
                "cancel_option_exercise",
                "place_crypto_order",
                "preview_crypto_order",
                "cancel_crypto_order",
                "place_advanced_order",
                "review_advanced_order",
                "cancel_advanced_order",
                "decline_trade_approval",
            ],
            "every order-shaped request this credential can send is one of these"
        );
        assert_eq!(
            AGENT_TOOLS,
            [
                "add_to_watchlist",
                "remove_from_watchlist",
                "create_watchlist",
                "update_watchlist",
                "follow_watchlist",
                "unfollow_watchlist",
                "add_option_to_watchlist",
                "remove_option_from_watchlist",
                "create_alert",
                "update_alert",
                "delete_alert",
                "mark_alerts_read",
                "create_scan",
                "update_scan_config",
                "update_scan_filters",
                "preview_scan",
                "set_legend_chart_settings",
                "add_legend_indicator",
            ],
            "the agent's own half: no book moves through any of these"
        );
        assert_eq!(
            ALLOWED_TOOLS,
            [
                "get_accounts",
                "get_portfolio",
                "get_equity_positions",
                "get_equity_orders",
                "get_advanced_orders",
                "get_equity_quotes",
                "get_equity_historicals",
                "get_equity_price_book",
                "get_equity_tradability",
                "get_equity_fundamentals",
                "get_financials",
                "get_equity_analyst_ratings",
                "get_equity_technical_indicators",
                "get_earnings_calendar",
                "get_earnings_results",
                "get_sec_filing_index",
                "get_sec_filing",
                "get_sec_filing_facts",
                "get_sec_filing_facts_catalog",
                "search",
                "get_politician_trades",
                "get_indexes",
                "get_index_quotes",
                "get_index_historicals",
                "get_option_chains",
                "get_option_instruments",
                "get_option_quotes",
                "get_option_historicals",
                "get_option_positions",
                "get_option_orders",
                "get_option_watchlist",
                "get_crypto_account_onboarding_info",
                "get_currency_pairs",
                "get_crypto_quotes",
                "get_crypto_positions",
                "get_crypto_orders",
                "get_equity_tax_lots",
                "get_pnl_trade_history",
                "get_realized_pnl",
                "get_limited_margin_upgrade_info",
                "get_option_level_upgrade_info",
                "get_trade_approval_setting",
                "get_trade_approvals",
                "get_watchlists",
                "get_watchlist_items",
                "get_popular_watchlists",
                "get_alerts",
                "get_alert_log",
                "get_scans",
                "get_scanner_filter_specs",
                "get_scanner_datapoints",
                "run_scan",
                "get_bank_accounts",
                "get_banking_transactions",
                "get_credit_card_account",
                "get_credit_transactions",
                "get_legend_layouts",
                "get_legend_charts",
                "get_legend_indicators",
                "get_legend_indicator_catalog",
            ],
            "widening this list widens what the READ dispatch can name"
        );
    }

    /// Every constructor takes what its tool takes, at the boundary the tool's description states,
    /// and refuses the next: a refusal here is cheaper than the vendor's.
    #[test]
    fn a_request_is_refused_past_its_tools_own_limits() {
        let ids = |n: usize| (0..n).map(|i| format!("SYM{i}")).collect::<Vec<_>>();
        let quotes = |n| QuoteRequest::new(&ids(n)).map(drop);
        let approvals = |n| ApprovalIds::new(&ids(n)).map(drop);
        let fundamentals = |n| EquityFundamentals::new(&ids(n)).map(drop);
        let tradability = |n| EquityTradability::new(account(), &ids(n)).map(drop);
        let facts =
            |filings: &[&str]| SecFilingFacts::new(&syms(filings), &syms(&["Assets"])).map(drop);
        let trades = |symbol| PoliticianTrades::new(None, symbol).map(drop);
        let transactions =
            |limit| Transactions::new(None, None, None, limit, None, None, None).map(drop);
        for (case, built, taken) in [
            ("100 approvals", approvals(100), true),
            ("101 approvals", approvals(101), false),
            ("no quote", quotes(0), false),
            ("20 quotes", quotes(20), true),
            ("21 quotes", quotes(21), false),
            ("no fundamentals", fundamentals(0), false),
            ("20 fundamentals", fundamentals(20), true),
            ("21 fundamentals", fundamentals(21), false),
            ("20 tradabilities", tradability(20), true),
            ("21 tradabilities", tradability(21), false),
            (
                "21 ratings: the cap is 75",
                AnalystRatings::new(&ids(21)).map(drop),
                true,
            ),
            ("one filing's facts", facts(&["f1"]), true),
            (
                "four filings' facts",
                facts(&["f1", "f2", "f3", "f4"]),
                false,
            ),
            ("the trades of nobody in nothing", trades(None), false),
            ("the trades in one symbol", trades(Some("nvda")), true),
            ("no transaction a page", transactions(Some(0)), false),
            ("1 transaction a page", transactions(Some(1)), true),
            ("250 transactions a page", transactions(Some(250)), true),
            ("251 transactions a page", transactions(Some(251)), false),
            ("the tool's own page", transactions(None), true),
        ] {
            assert_eq!(built.is_ok(), taken, "{case}: {built:?}");
        }

        let (start, end) = (ts("2026-08-01T00:00:00Z"), ts("2026-08-08T00:00:00Z"));
        let bars = |symbols: &[String], start, end, interval| {
            HistoricalsRequest::new(symbols, start, end, interval).map(drop)
        };
        let (day, aapl) = (Interval::Day, syms(&["AAPL"]));
        for (case, built, words) in [
            (
                "zero symbols",
                bars(&[], start, end, day),
                "at least one symbol",
            ),
            ("76 symbols", bars(&ids(76), start, end, day), "75"),
            (
                "an inverted window",
                bars(&aapl, end, start, day),
                "half-open",
            ),
            (
                "the index tool's own interval",
                bars(&aapl, start, end, Interval::FiveSecond),
                "5second",
            ),
        ] {
            let refused = built.expect_err(case);
            assert!(refused.contains(words), "{case}: {refused}");
        }
        assert!(bars(&ids(75), start, end, day).is_ok(), "75 is the cap");
    }

    /// `get_equity_fundamentals` lists four session words and `get_option_historicals` `regular`,
    /// `24_5` and `24_7` alone, not the shared enum's six.
    #[test]
    fn a_read_takes_only_the_sessions_its_tool_lists() {
        let fundamentals = |bounds| {
            let ask = EquityFundamentals::new(&syms(&["AAPL"])).unwrap();
            ask.with_bounds(bounds).map(|ask| ask.arguments())
        };
        let option_bars = |bounds| {
            let ask = OptionHistoricals::new(&syms(&["opt-1"]), jiff::Timestamp::UNIX_EPOCH);
            ask.unwrap().with_bounds(bounds).map(|ask| ask.arguments())
        };
        for (case, asked, sent) in [
            ("fundamentals 24_7", fundamentals(Bounds::Hours24x7), None),
            (
                "fundamentals hyper",
                fundamentals(Bounds::HyperTrading),
                None,
            ),
            (
                "fundamentals 24_5",
                fundamentals(Bounds::Hours24x5),
                Some("24_5"),
            ),
            ("option bars extended", option_bars(Bounds::Extended), None),
            ("option bars trading", option_bars(Bounds::Trading), None),
            ("option bars hyper", option_bars(Bounds::HyperTrading), None),
            (
                "option bars 24_7",
                option_bars(Bounds::Hours24x7),
                Some("24_7"),
            ),
        ] {
            let bounds = asked.as_ref().ok().map(|args| &args["bounds"]);
            assert_eq!(bounds, sent.map(|s| json!(s)).as_ref(), "{case}: {asked:?}");
        }
    }

    /// A read carries what it was asked and NOTHING else: an option never set is an absent key,
    /// because every schema here is `additionalProperties: false` and refuses a null where it
    /// declares a string. A symbol is sent uppercased, an instant as RFC 3339 with its offset.
    #[test]
    fn a_read_omits_what_it_was_not_asked() {
        let orders = |states, agent_initiated, cursor| DataCall::EquityOrders {
            account: account(),
            order_id: None,
            states,
            state_group: None,
            symbol: None,
            side: None,
            limit: None,
            created_at_gte: None,
            updated_at_gte: None,
            placed_agent: None,
            agent_initiated,
            cursor,
        };
        let positions = DataCall::EquityPositions {
            account: account(),
            nonzero: None,
            cursor: None,
        };
        let confirmed = Some(vec!["confirmed".to_string()]);
        let quotes = QuoteRequest::new(&syms(&["hood", "SPY"])).expect("two symbols");
        let earnings = EarningsCalendar::new(None, None, None, None).expect("an empty ask");
        let mut filings = SecFilingIndex::new("AAPL");
        filings.since = Some("2026-01-01".into());
        let mut options = OptionOrders::new(account());
        options.agent_initiated = Some(true);
        let mut advanced = AdvancedOrders::new(account());
        advanced.created_at_gte = Some(ts("2026-09-01T00:00:00Z"));
        let of_the_account = json!({"account_number": ACCOUNT});
        for (case, args, sent) in [
            ("accounts", DataCall::Accounts.arguments(), json!({})),
            ("positions", positions.arguments(), of_the_account.clone()),
            (
                "a page of the orders in one state",
                orders(confirmed, None, Some("page-2".to_string())).arguments(),
                json!({
                    "account_number": ACCOUNT, "states": ["confirmed"], "cursor": "page-2",
                }),
            ),
            (
                "the orders no agent initiated",
                orders(None, Some(false), None).arguments(),
                json!({"account_number": ACCOUNT, "agent_initiated": false}),
            ),
            (
                "every order",
                orders(None, None, None).arguments(),
                of_the_account.clone(),
            ),
            (
                "two quotes",
                DataCall::EquityQuotes(quotes).arguments(),
                json!({"symbols": ["HOOD", "SPY"]}),
            ),
            (
                "every filing",
                SecFilingIndex::new("aapl").arguments(),
                json!({"symbol": "AAPL"}),
            ),
            (
                "the filings since a day",
                filings.arguments(),
                json!({"symbol": "AAPL", "since": "2026-01-01"}),
            ),
            ("this week's earnings", earnings.arguments(), json!({})),
            (
                "every option order",
                OptionOrders::new(account()).arguments(),
                of_the_account.clone(),
            ),
            (
                "the option orders an agent initiated",
                options.arguments(),
                json!({"account_number": ACCOUNT, "agent_initiated": true}),
            ),
            (
                "every advanced order",
                AdvancedOrders::new(account()).arguments(),
                of_the_account,
            ),
            (
                "the advanced orders since an instant",
                advanced.arguments(),
                json!({"account_number": ACCOUNT, "created_at_gte": "2026-09-01T00:00:00Z"}),
            ),
        ] {
            assert_eq!(args, sent, "{case}");
        }
    }

    /// The crypto account word is numeric and the equity one is not, and mixing them is a silent
    /// mis-route `RhsAccount` refuses; a refusal names a number by its last four characters.
    #[test]
    fn an_account_number_of_another_shape_is_refused_masked() {
        let equity = |number: &str| AccountRef::new(number).map(|a| a.as_str().to_string());
        let crypto = |number: &str| RhsAccount::new(number).map(|a| a.as_str().to_string());
        assert!(equity("").is_err());
        assert_eq!(
            equity("RH1 EXAMPLE").unwrap_err(),
            "****MPLE is not an account number"
        );
        assert!(crypto("").is_err());
        assert_eq!(
            crypto("RH1EXAMPLE01").unwrap_err(),
            "****LE01 is not an rhs_account_number"
        );
        assert_eq!(crypto("999000006").as_deref(), Ok("999000006"));
    }

    /// The REQUEST side of the wire: this pins what we send.
    ///
    /// These are the words whose silent movement would reprice or re-granularize
    /// every series a consumer ranks: adjustment is no field at all, and each
    /// constructor states its own bounds, `new` the regular ones.
    #[test]
    fn the_serialized_tool_call_pins_every_basis_constant() {
        let call = DataCall::EquityHistoricals(
            HistoricalsRequest::new(
                &syms(&["hood", "SPY"]),
                ts("2026-08-01T00:00:00Z"),
                ts("2026-08-08T00:00:00Z"),
                Interval::Day,
            )
            .expect("two symbols, ordered window"),
        );
        let args = call.arguments();
        assert_eq!(args["interval"], "day");
        assert_eq!(args["bounds"], "regular");
        assert_eq!(args["adjustment_type"], "split");
        assert_eq!(args["start_time"], "2026-08-01T00:00:00Z");
        assert_eq!(args["end_time"], "2026-08-08T00:00:00Z");
        // Uppercased by the constructor: the schema says uppercase, and the
        // normalization is the wire module's job rather than every caller's.
        assert_eq!(args["symbols"], serde_json::json!(["HOOD", "SPY"]));

        // The whole body, as `dispatch` builds it, so the tool NAME is pinned in the
        // position the server reads it from rather than only in `tool_name`'s return.
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": call.tool_name(), "arguments": args},
        });
        assert_eq!(body["params"]["name"], "get_equity_historicals");
        assert_eq!(body["method"], "tools/call");

        let (start, end) = (ts("2026-09-24T21:00:00Z"), ts("2026-09-24T21:02:00Z"));
        let (spy, minute) = (syms(&["spy"]), Interval::Minute);
        for (case, request, bounds, interval) in [
            (
                "extended minutes",
                HistoricalsRequest::extended(&spy, start, end, minute),
                "extended",
                "minute",
            ),
            (
                "24/5 minutes",
                HistoricalsRequest::h24(&spy, start, end, minute),
                "24_5",
                "minute",
            ),
            (
                "extended half hours",
                HistoricalsRequest::extended(&spy, start, end, Interval::ThirtyMinute),
                "extended",
                "30minute",
            ),
            (
                "regular minutes",
                HistoricalsRequest::new(&syms(&["SPY"]), start, end, minute),
                "regular",
                "minute",
            ),
        ] {
            let args = DataCall::EquityHistoricals(request.expect(case)).arguments();
            assert_eq!(args["bounds"], bounds, "{case}");
            assert_eq!(args["interval"], interval, "{case}");
            assert_eq!(args["adjustment_type"], "split", "{case}");
        }
    }

    /// `data.not_found` is read, and every bar field decodes off the vendor's own
    /// spelling. An `interpolated: true` bar survives decode as `true`: the consumer
    /// is what refuses it, and it cannot refuse what the decode has flattened.
    ///
    /// **NOT a captured frame.** The JSON here is written by this test, its
    /// figures made up; what it proves is that OUR decode reads the fields the
    /// live measurement showed.
    #[test]
    fn a_mixed_batch_reports_its_casualty_and_carries_each_bar_as_sent() {
        let value = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 7,
            "result": {"structuredContent": {
                "data": {
                    "not_found": ["BK"],
                    "results": [{
                        "symbol": "HOOD", "interval": "day", "bounds": "regular",
                        "bars": [{
                            "begins_at": "2025-01-23T00:00:00Z",
                            "open_price": "100.000000", "high_price": "102.000000",
                            "low_price": "99.000000", "close_price": "101.000000",
                            "session": "reg", "volume": 1_000_000u64,
                        }],
                    }],
                },
                "guide": "…",
            }},
        });
        let out =
            decode_historicals(&value, &syms(&["BK", "HOOD"])).expect("a mixed batch succeeds");
        assert_eq!(
            out.missing,
            ["BK"],
            "the casualty must be named, not silently dropped"
        );
        assert!(
            out.inactive.is_empty(),
            "the success path does not sub-categorize"
        );
        assert_eq!(out.results.len(), 1);
        assert_eq!(out.results[0].symbol, "HOOD");
        let bar = &out.results[0].bars[0];
        assert_eq!(bar.begins_at, "2025-01-23T00:00:00Z");
        assert_eq!(bar.open_price, "100.000000");
        assert_eq!(bar.close_price, "101.000000");
        assert_eq!(bar.volume, 1_000_000);
        assert!(!bar.interpolated, "absent on the wire means false");

        let value = serde_json::json!({
            "result": {"structuredContent": {"data": {"results": [{
                "symbol": "AAPL",
                "bars": [{
                    "begins_at": "2026-08-03T00:00:00Z",
                    "open_price": "1.000000", "high_price": "1.000000",
                    "low_price": "1.000000", "close_price": "1.000000",
                    "volume": 0u64, "interpolated": true,
                }],
            }]}}},
        });
        let out = decode_historicals(&value, &syms(&["AAPL"])).expect("decodes");
        assert!(out.results[0].bars[0].interpolated);
    }

    /// A refused tool call decodes as what its text says. A symbol the vendor names missing or
    /// inactive is [`McpError::NotFoundAlone`]. A cap refusal is OUR arithmetic being wrong and
    /// stays the vendor's own words, which name the fix: read as "does not exist" it would delete
    /// ten real symbols over a batching bug. The throttle is [`McpError::RateLimited`], and only
    /// its anchored token is: a classifier that admitted another refusal would turn a permanent
    /// one into a retry loop that spends the whole quota budget learning nothing.
    ///
    /// The texts are the server's own, transcribed verbatim (2026-08-21; the throttle
    /// 2026-08-23T06:00:06Z), and each whole envelope goes through `parse_rpc_body` first, so this
    /// is the SHIPPING decode of a frame.
    #[test]
    fn a_refused_frame_classifies_by_its_text() {
        let throttle = "error: RATE_LIMITED: too many requests, please try again shortly";
        let too_many = "too many symbols for get_equity_historicals (max 75, got 76); split your \
                        request into smaller batches";
        let too_wide = "requested range is too wide for interval \"day\" (estimated 5216 bars \
                        exceeds cap of 5000); narrow the range or coarsen the interval";
        for (text, asked, class) in [
            (
                "API error 404: {\"missing_instruments\":[\"BK\"]}",
                syms(&["BK"]),
                McpError::NotFoundAlone {
                    missing: syms(&["BK"]),
                    inactive: Vec::new(),
                },
            ),
            (
                "API error 400: {\"inactive_instruments\":[\"EA\"]}",
                syms(&["EA"]),
                McpError::NotFoundAlone {
                    missing: Vec::new(),
                    inactive: syms(&["EA"]),
                },
            ),
            (
                too_many,
                syms(&["AAPL"]),
                McpError::Vendor(too_many.to_string()),
            ),
            (
                too_wide,
                syms(&["AAPL"]),
                McpError::Vendor(too_wide.to_string()),
            ),
            (
                throttle,
                syms(&["AAPL", "MSFT"]),
                McpError::RateLimited(throttle.to_string()),
            ),
        ] {
            let body = json!({
                "jsonrpc": "2.0",
                "id": 191,
                "result": {"isError": true, "content": [{"type": "text", "text": text}]},
            })
            .to_string();
            let value = crate::mcp::parse_rpc_body("application/json", &body).expect("a JSON body");
            assert_eq!(decode_historicals(&value, &asked), Err(class), "{text}");
        }

        // The classifier itself, at every boundary of the rule it states.
        for accepted in [
            throttle,
            "  error:   RATE_LIMITED: too many requests  ",
            "RATE_LIMITED: too many requests",
            "RATE_LIMITED too many requests",
            "RATE_LIMITED",
        ] {
            assert!(is_rate_limited_text(accepted), "must accept: {accepted:?}");
        }
        for refused in [
            // Not anchored: a message that MENTIONS the token is not a throttle refusal.
            "the upstream said RATE_LIMITED: too many requests",
            // Our own `Display` output. Classifying it would mean classifying our formatting.
            "vendor: error: RATE_LIMITED: too many requests",
            // Two `error:` prefixes; the rule strips at most one.
            "error: error: RATE_LIMITED: too many requests",
            // A different vendor word that merely starts with the token.
            "RATE_LIMITED_ACCOUNT_SUSPENDED: contact support",
            // Case-folded, i.e. prose rather than the machine token.
            "error: rate_limited: too many requests",
            "",
            "error:",
        ] {
            assert!(!is_rate_limited_text(refused), "must refuse: {refused:?}");
        }
    }

    /// A place under trade approvals may carry no order row (its reply shape is
    /// unmeasured): the error tells the user where the order may be waiting.
    #[test]
    fn a_place_reply_without_an_order_names_trade_approvals() {
        for without in [
            serde_json::json!({"data": {"order": null}}),
            serde_json::json!({"data": {}}),
        ] {
            let value = serde_json::json!({"result": {"structuredContent": without}});
            match decode_ack("place_option_order", &value) {
                Err(McpError::Shape(said)) => {
                    assert!(said.contains("trade approvals are on"), "{said}")
                }
                other => panic!("must be Shape, not {other:?}"),
            }
        }
    }

    /// A figure the venue leaves off a row never fails the page, which would unbind the account.
    /// A flat position (measured 2026-09-24 after a PFE round trip) is quantity zero,
    /// `type: "empty"`, no `average_buy_price`, and is no position; a held one's price "may be
    /// omitted for positions still reconciling" (the venue's schema) and its basis is unknown. A
    /// dollar-based order may carry a null `quantity`.
    #[test]
    fn a_row_missing_a_figure_does_not_fail_its_page() {
        for (case, rows, held) in [
            (
                "a flat row",
                json!([
                    {"symbol": "PFE", "quantity": "0.000000", "type": "empty"},
                    {"symbol": "AAPL", "quantity": "2.000000", "average_buy_price": "180.5000"},
                ]),
                vec![("AAPL", Some("180.5000"))],
            ),
            (
                "no basis, and a null one",
                json!([
                    {"symbol": "PFE", "quantity": "1.000000"},
                    {"symbol": "AAPL", "quantity": "2.000000", "average_buy_price": null},
                ]),
                vec![("PFE", None), ("AAPL", None)],
            ),
        ] {
            let page = json!({"result": {"structuredContent": {"data": {"positions": rows}}}});
            let (rows, _) = decode_positions(&page).expect(case);
            let got: Vec<_> = rows
                .iter()
                .map(|row| (row.symbol.as_str(), row.average_buy_price.as_deref()))
                .collect();
            assert_eq!(got, held, "{case}");
        }

        let orders = json!({"orders": [
            {"id": "o-1", "state": "confirmed", "symbol": "AAPL", "side": "buy",
             "quantity": null, "dollar_based_amount": {"amount": "50.00"}},
            {"id": "o-2", "state": "filled", "symbol": "AAPL", "side": "buy",
             "quantity": "1.000000"},
        ]});
        let page = json!({"result": {"structuredContent": {"data": orders}}});
        let (rows, _) = decode_orders(&page).expect("the page decodes");
        assert_eq!(rows[0].quantity, None);
        assert_eq!(rows[0].dollars.as_deref(), Some("50.00"));
        assert_eq!(rows[1].quantity.as_deref(), Some("1.000000"));
    }
}
