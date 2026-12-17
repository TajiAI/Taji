//! The equity and market-data reads beyond the six the engine already uses:
//! fundamentals and financials, ratings, indicators, earnings, SEC filings,
//! search, politician trades and the index trio.
//!
//! Each type carries the schema's OWN argument names, optional fields as
//! `Option<T>` (omitted, never null), and the vendor's cap where the tool's
//! description states one. The response decoders are `taji-robinhood-reads`'s,
//! not these types'.

use serde_json::{Value, json};

use super::{AccountRef, IdList, Interval, put, put_json, rfc3339};

/// Session bounds, as the historicals and indicator tools spell them. A superset:
/// `get_equity_fundamentals` takes `regular`, `trading`, `extended` and `24_5`;
/// `get_equity_technical_indicators` `regular` and `extended`;
/// `get_option_historicals` `regular`, `24_5` and `24_7`. The tools that take a
/// subset refuse the rest in their own constructors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bounds {
    Regular,
    Extended,
    Trading,
    Hours24x5,
    Hours24x7,
    HyperTrading,
}

impl Bounds {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Extended => "extended",
            Self::Trading => "trading",
            Self::Hours24x5 => "24_5",
            Self::Hours24x7 => "24_7",
            Self::HyperTrading => "hyper_trading",
        }
    }
}

/// The corporate-action basis. `Split` is split + SPIN-OFF — see the comment on
/// `DataCall::EquityHistoricals`'s constant, which is the measured account of what
/// this word does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adjustment {
    None,
    Split,
    All,
}

impl Adjustment {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Split => "split",
            Self::All => "all",
        }
    }
}

/// `get_equity_tradability`: what this account may do with each symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquityTradability {
    pub account: AccountRef,
    pub symbols: IdList,
}

impl EquityTradability {
    /// # Errors
    ///
    /// 0 or more than 20 symbols — the tool's own cap.
    pub fn new(account: AccountRef, symbols: &[String]) -> Result<Self, String> {
        Ok(Self {
            account,
            symbols: IdList::new(symbols, Some(20))?,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"account_number": self.account.as_str(), "symbols": self.symbols.as_slice()})
    }
}

/// `get_equity_fundamentals`: the day-level fields drawn from `bounds`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquityFundamentals {
    pub symbols: IdList,
    bounds: Option<Bounds>,
}

impl EquityFundamentals {
    /// # Errors
    ///
    /// 0 or more than 20 symbols — the tool's own cap.
    pub fn new(symbols: &[String]) -> Result<Self, String> {
        Ok(Self {
            symbols: IdList::new(symbols, Some(20))?,
            bounds: None,
        })
    }

    /// The session the day-level fields are drawn from; `regular` when never set.
    ///
    /// # Errors
    ///
    /// `24_7` or `hyper_trading`: the tool takes `regular`, `trading`, `extended`
    /// and `24_5`.
    pub fn with_bounds(mut self, bounds: Bounds) -> Result<Self, String> {
        if matches!(bounds, Bounds::Hours24x7 | Bounds::HyperTrading) {
            return Err(format!(
                "get_equity_fundamentals bounds is regular, trading, extended or 24_5, not {}",
                bounds.wire()
            ));
        }
        self.bounds = Some(bounds);
        Ok(self)
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"symbols": self.symbols.as_slice()});
        put(&mut args, "bounds", self.bounds.map(Bounds::wire));
        args
    }
}

/// `get_financials`: the reporting period the statements are cut on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinancialsPeriod {
    Quarterly,
    Annual,
}

impl FinancialsPeriod {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Quarterly => "quarterly",
            Self::Annual => "annual",
        }
    }
}

/// `get_financials`: revenue, gross profit, net income and net margin per fiscal
/// period, for each symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Financials {
    pub symbols: IdList,
    pub period: Option<FinancialsPeriod>,
    /// Most-recent periods per symbol. The server caps it at 40.
    pub limit: Option<u32>,
}

impl Financials {
    /// # Errors
    ///
    /// 0 or more than 20 symbols — the tool's own cap.
    pub fn new(symbols: &[String]) -> Result<Self, String> {
        Ok(Self {
            symbols: IdList::new(symbols, Some(20))?,
            period: None,
            limit: None,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"symbols": self.symbols.as_slice()});
        put(&mut args, "period", self.period.map(FinancialsPeriod::wire));
        put_json(&mut args, "limit", self.limit.map(|v| json!(v)));
        args
    }
}

/// `get_equity_analyst_ratings`: the street's ratings, up to 75 symbols a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalystRatings {
    pub symbols: IdList,
}

impl AnalystRatings {
    /// # Errors
    ///
    /// 0 or more than 75 symbols — the tool's own cap.
    pub fn new(symbols: &[String]) -> Result<Self, String> {
        Ok(Self {
            symbols: IdList::new(symbols, Some(75))?,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"symbols": self.symbols.as_slice()})
    }
}

/// The eighteen studies `get_equity_technical_indicators` computes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndicatorKind {
    Ema,
    Sma,
    Rsi,
    Momentum,
    Roc,
    Cci,
    WilliamsR,
    Atr,
    Mfi,
    Adx,
    DonchianChannels,
    BollingerBands,
    Macd,
    KeltnerChannels,
    Supertrend,
    Vwap,
    Obv,
    PivotPoints,
}

impl IndicatorKind {
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Ema => "ema",
            Self::Sma => "sma",
            Self::Rsi => "rsi",
            Self::Momentum => "momentum",
            Self::Roc => "roc",
            Self::Cci => "cci",
            Self::WilliamsR => "williams_r",
            Self::Atr => "atr",
            Self::Mfi => "mfi",
            Self::Adx => "adx",
            Self::DonchianChannels => "donchian_channels",
            Self::BollingerBands => "bollinger_bands",
            Self::Macd => "macd",
            Self::KeltnerChannels => "keltner_channels",
            Self::Supertrend => "supertrend",
            Self::Vwap => "vwap",
            Self::Obv => "obv",
            Self::PivotPoints => "pivot_points",
        }
    }
}

/// The tuning parameters of one study: `period` for the lookback family, `num_std`
/// for Bollinger, the three MACD periods, `multiplier` for Keltner and Supertrend,
/// `method` for pivot points. Omitted ones take the server's default.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tuning {
    pub period: Option<u32>,
    pub num_std: Option<f64>,
    pub fast_period: Option<u32>,
    pub slow_period: Option<u32>,
    pub signal_period: Option<u32>,
    pub multiplier: Option<f64>,
    /// `pivot_points` only; the venue spells one method, `classic`.
    pub method: Option<String>,
}

impl Tuning {
    /// The tool's table of which study accepts which parameter.
    fn check(&self, kind: IndicatorKind) -> Result<(), String> {
        use IndicatorKind::{
            BollingerBands, KeltnerChannels, Macd, Obv, PivotPoints, Supertrend, Vwap,
        };
        let (period, num_std, macd, multiplier, method) = match kind {
            BollingerBands => (true, true, false, false, false),
            Macd => (false, false, true, false, false),
            KeltnerChannels | Supertrend => (true, false, false, true, false),
            PivotPoints => (false, false, false, false, true),
            Vwap | Obv => (false, false, false, false, false),
            _ => (true, false, false, false, false),
        };
        let given = [
            ("period", self.period.is_some(), period),
            ("num_std", self.num_std.is_some(), num_std),
            ("fast_period", self.fast_period.is_some(), macd),
            ("slow_period", self.slow_period.is_some(), macd),
            ("signal_period", self.signal_period.is_some(), macd),
            ("multiplier", self.multiplier.is_some(), multiplier),
            ("method", self.method.is_some(), method),
        ];
        if let Some(method) = &self.method
            && method != "classic"
        {
            return Err(format!(
                "get_equity_technical_indicators method {method}: only classic"
            ));
        }
        for (name, set, accepted) in given {
            if set && !accepted {
                return Err(format!(
                    "get_equity_technical_indicators type {} does not accept {name}",
                    kind.wire()
                ));
            }
        }
        Ok(())
    }
}

/// `get_equity_technical_indicators`: one study on one symbol over one window.
#[derive(Debug, Clone, PartialEq)]
pub struct TechnicalIndicators {
    pub symbol: String,
    pub kind: IndicatorKind,
    pub interval: Interval,
    pub start_time: jiff::Timestamp,
    pub end_time: Option<jiff::Timestamp>,
    bounds: Option<Bounds>,
    adjustment_type: Option<Adjustment>,
    /// `series` (default), `latest`, or `last:N`.
    pub output: Option<String>,
    tuning: Tuning,
}

impl TechnicalIndicators {
    /// # Errors
    ///
    /// [`Interval::FiveSecond`], which the tool's interval list leaves out.
    pub fn new(
        symbol: &str,
        kind: IndicatorKind,
        interval: Interval,
        start_time: jiff::Timestamp,
    ) -> Result<Self, String> {
        if interval == Interval::FiveSecond {
            return Err("get_equity_technical_indicators does not list 5second".to_string());
        }
        Ok(Self {
            symbol: symbol.trim().to_uppercase(),
            kind,
            interval,
            start_time,
            end_time: None,
            bounds: None,
            adjustment_type: None,
            output: None,
            tuning: Tuning::default(),
        })
    }

    /// # Errors
    ///
    /// Any session but `regular` and `extended`, the two the tool lists.
    pub fn with_bounds(mut self, bounds: Bounds) -> Result<Self, String> {
        if !matches!(bounds, Bounds::Regular | Bounds::Extended) {
            return Err(format!(
                "get_equity_technical_indicators bounds {}: regular or extended",
                bounds.wire()
            ));
        }
        self.bounds = Some(bounds);
        Ok(self)
    }

    /// # Errors
    ///
    /// `all` on an intraday interval: "'all' (split + dividend) requires a
    /// day-or-coarser interval".
    pub fn with_adjustment(mut self, adjustment: Adjustment) -> Result<Self, String> {
        use Interval::{
            FifteenSecond, FiveMinute, FiveSecond, FourHour, Hour, Minute, TenMinute, ThirtyMinute,
            ThirtySecond,
        };
        let intraday = matches!(
            self.interval,
            FiveSecond
                | FifteenSecond
                | ThirtySecond
                | Minute
                | FiveMinute
                | TenMinute
                | ThirtyMinute
                | Hour
                | FourHour
        );
        if adjustment == Adjustment::All && intraday {
            return Err(format!(
                "get_equity_technical_indicators adjustment_type all needs a day-or-coarser \
                 interval, not {}",
                self.interval.wire()
            ));
        }
        self.adjustment_type = Some(adjustment);
        Ok(self)
    }

    /// Tune the study.
    ///
    /// # Errors
    ///
    /// A parameter this study's `type` does not accept — the tool rejects it.
    pub fn tuned(mut self, tuning: Tuning) -> Result<Self, String> {
        tuning.check(self.kind)?;
        self.tuning = tuning;
        Ok(self)
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({
            "symbols": [self.symbol],
            "type": self.kind.wire(),
            "interval": self.interval.wire(),
            "start_time": rfc3339(self.start_time),
        });
        put(&mut args, "end_time", self.end_time.map(rfc3339).as_deref());
        put(&mut args, "bounds", self.bounds.map(Bounds::wire));
        put(
            &mut args,
            "adjustment_type",
            self.adjustment_type.map(Adjustment::wire),
        );
        put(&mut args, "output", self.output.as_deref());
        let t = &self.tuning;
        put_json(&mut args, "period", t.period.map(|v| json!(v)));
        put_json(&mut args, "num_std", t.num_std.map(|v| json!(v)));
        put_json(&mut args, "fast_period", t.fast_period.map(|v| json!(v)));
        put_json(&mut args, "slow_period", t.slow_period.map(|v| json!(v)));
        put_json(
            &mut args,
            "signal_period",
            t.signal_period.map(|v| json!(v)),
        );
        put_json(&mut args, "multiplier", t.multiplier.map(|v| json!(v)));
        put(&mut args, "method", t.method.as_deref());
        args
    }
}

/// A `YYYY-MM-DD` date, parsed: the tools take this spelling and refuse any other.
pub(super) fn civil_date(what: &str, text: &str) -> Result<jiff::civil::Date, String> {
    text.trim()
        .parse()
        .map_err(|_| format!("{what} {text:?} is not a YYYY-MM-DD date"))
}

/// Today's date in US/Eastern, the zone `get_earnings_calendar` defaults to.
fn eastern_today() -> Result<jiff::civil::Date, String> {
    taji_plugin::clock::now()
        .in_tz("America/New_York")
        .map(|now| now.date())
        .map_err(|e| format!("US/Eastern today: {e}"))
}

/// `get_earnings_calendar`: who reports in a window around `start_date`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarningsCalendar {
    start_date: Option<String>,
    days: Option<i32>,
    end_date: Option<String>,
    filter: Option<String>,
    /// Only these tickers, exact match.
    pub symbols: Option<Vec<String>>,
}

impl EarningsCalendar {
    /// `start_date` (`YYYY-MM-DD`, US/Eastern; today when `None`), then the window
    /// as `days` (NEGATIVE looks back from `start_date`; 7 when both are `None`) or
    /// `end_date` (inclusive), and `filter` (`high_market_cap`, names over $1B).
    ///
    /// # Errors
    ///
    /// What the tool's words rule out: `days` "a non-zero value between -31 and 31";
    /// `end_date` "an alternative to days" (both is refused), a window running
    /// "from start_date through end_date" (an `end_date` before the start is
    /// refused) that "can span at most 31 days", counting both ends; a `filter`
    /// but `high_market_cap`; a date that is not `YYYY-MM-DD`.
    pub fn new(
        start_date: Option<&str>,
        days: Option<i32>,
        end_date: Option<&str>,
        filter: Option<&str>,
    ) -> Result<Self, String> {
        let start = start_date
            .map(|d| civil_date("start_date", d))
            .transpose()?;
        let end = end_date.map(|d| civil_date("end_date", d)).transpose()?;
        if let Some(n) = days
            && (n == 0 || !(-31..=31).contains(&n))
        {
            return Err(format!(
                "days {n}: must be a non-zero value between -31 and 31"
            ));
        }
        if let Some(end) = end {
            if days.is_some() {
                return Err("end_date is an alternative to days: send one".to_string());
            }
            let start = start.map_or_else(eastern_today, Ok)?;
            if end < start {
                return Err(format!(
                    "the window runs from start_date through end_date, and {end} is before {start}"
                ));
            }
            let span = (end - start).get_days() + 1;
            if span > 31 {
                return Err(format!(
                    "{start} through {end} is {span} days; a window can span at most 31"
                ));
            }
        }
        if let Some(filter) = filter
            && filter != "high_market_cap"
        {
            return Err(format!("filter {filter:?}: only high_market_cap"));
        }
        Ok(Self {
            start_date: start.map(|d| d.to_string()),
            days,
            end_date: end.map(|d| d.to_string()),
            filter: filter.map(str::to_string),
            symbols: None,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "start_date", self.start_date.as_deref());
        put_json(&mut args, "days", self.days.map(|v| json!(v)));
        put(&mut args, "end_date", self.end_date.as_deref());
        put(&mut args, "filter", self.filter.as_deref());
        put_json(
            &mut args,
            "symbols",
            self.symbols.as_ref().map(|v| json!(v)),
        );
        args
    }
}

/// `get_sec_filing_index`: the filings this issuer has made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecFilingIndex {
    pub symbol: String,
    /// `10-K`, `10-Q`, … Omit for every form.
    pub form_type: Option<Vec<String>>,
    pub since: Option<String>,
    pub until: Option<String>,
    pub cursor: Option<String>,
}

impl SecFilingIndex {
    #[must_use]
    pub fn new(symbol: &str) -> Self {
        Self {
            symbol: symbol.trim().to_uppercase(),
            form_type: None,
            since: None,
            until: None,
            cursor: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"symbol": self.symbol});
        put_json(
            &mut args,
            "form_type",
            self.form_type.as_ref().map(|v| json!(v)),
        );
        put(&mut args, "since", self.since.as_deref());
        put(&mut args, "until", self.until.as_deref());
        put(&mut args, "cursor", self.cursor.as_deref());
        args
    }
}

/// `get_sec_filing`: the table of contents, or one section's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecFiling {
    pub filing_id: String,
    pub section: Option<String>,
}

impl SecFiling {
    #[must_use]
    pub fn new(filing_id: &str) -> Self {
        Self {
            filing_id: filing_id.trim().to_string(),
            section: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"filing_id": self.filing_id});
        put(&mut args, "section", self.section.as_deref());
        args
    }
}

/// `get_sec_filing_facts`: GAAP concepts off 1–3 filings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecFilingFacts {
    pub filing_ids: IdList,
    pub concepts: IdList,
}

impl SecFilingFacts {
    /// # Errors
    ///
    /// 0 or more than 3 filings, or 0 or more than 10 concepts — the tool's caps.
    pub fn new(filing_ids: &[String], concepts: &[String]) -> Result<Self, String> {
        Ok(Self {
            filing_ids: IdList::new(filing_ids, Some(3))?,
            concepts: IdList::new(concepts, Some(10))?,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        json!({
            "filing_ids": self.filing_ids.as_slice(),
            "concepts": self.concepts.as_slice(),
        })
    }
}

/// `get_sec_filing_facts_catalog`: which concepts a filing carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecFilingFactsCatalog {
    pub filing_id: String,
    pub concept_contains: Option<String>,
    pub axis_name_in: Option<Vec<String>>,
    pub offset: Option<u32>,
}

impl SecFilingFactsCatalog {
    #[must_use]
    pub fn new(filing_id: &str) -> Self {
        Self {
            filing_id: filing_id.trim().to_string(),
            concept_contains: None,
            axis_name_in: None,
            offset: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"filing_id": self.filing_id});
        put(
            &mut args,
            "concept_contains",
            self.concept_contains.as_deref(),
        );
        put_json(
            &mut args,
            "axis_name_in",
            self.axis_name_in.as_ref().map(|v| json!(v)),
        );
        put_json(&mut args, "offset", self.offset.map(|v| json!(v)));
        args
    }
}

/// `search`: name or ticker to instrument, crypto pair or index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub query: String,
    /// `instrument` (default), `currency_pair`, `market_index`.
    pub asset_type: Option<String>,
    /// Clamped to 20 by the server.
    pub limit: Option<u32>,
}

impl Search {
    #[must_use]
    pub fn new(query: &str) -> Self {
        Self {
            query: query.trim().to_string(),
            asset_type: None,
            limit: None,
        }
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({"query": self.query});
        put(&mut args, "asset_type", self.asset_type.as_deref());
        put_json(&mut args, "limit", self.limit.map(|v| json!(v)));
        args
    }
}

/// `get_politician_trades`: disclosed US-politician transactions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoliticianTrades {
    pub politician_name: Option<String>,
    pub equity_symbol: Option<String>,
}

impl PoliticianTrades {
    /// # Errors
    ///
    /// Neither a name nor a symbol: the schema marks both optional but the tool
    /// answers nothing without one of them.
    pub fn new(politician_name: Option<&str>, equity_symbol: Option<&str>) -> Result<Self, String> {
        let name = politician_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let symbol = equity_symbol
            .map(|s| s.trim().to_uppercase())
            .filter(|s| !s.is_empty());
        if name.is_none() && symbol.is_none() {
            return Err(
                "get_politician_trades needs a politician_name or an equity_symbol".to_string(),
            );
        }
        Ok(Self {
            politician_name: name,
            equity_symbol: symbol,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(
            &mut args,
            "politician_name",
            self.politician_name.as_deref(),
        );
        put(&mut args, "equity_symbol", self.equity_symbol.as_deref());
        args
    }
}

/// `get_indexes`: the index catalog, or the ones named.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Indexes {
    /// COMMA-SEPARATED on this tool — `SPX,NDX` — not an array. Omit for all.
    pub symbols: Option<String>,
}

impl Indexes {
    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({});
        put(&mut args, "symbols", self.symbols.as_deref());
        args
    }
}

/// `get_index_quotes` and `get_option_quotes`: current values by instrument UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentIds {
    pub instrument_ids: IdList,
}

impl InstrumentIds {
    /// # Errors
    ///
    /// An empty list. `get_option_quotes` still answers above 20 ids but omits
    /// `close` and sets `closes_error`, which this does not enforce (the caller
    /// chunks); `get_index_quotes` states no cap.
    pub fn new(instrument_ids: &[String]) -> Result<Self, String> {
        Ok(Self {
            instrument_ids: IdList::new(instrument_ids, None)?,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"instrument_ids": self.instrument_ids.as_slice()})
    }
}

/// `get_index_quotes` by index symbol (`SPX`, `NDX`) instead of UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSymbols {
    pub symbols: IdList,
}

impl IndexSymbols {
    /// # Errors
    ///
    /// An empty list.
    pub fn new(symbols: &[String]) -> Result<Self, String> {
        Ok(Self {
            symbols: IdList::new(symbols, None)?,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        json!({"symbols": self.symbols.as_slice()})
    }
}

/// `get_index_historicals`: index bars. `interval` is REQUIRED — indexes have no
/// server auto-select.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexHistoricals {
    pub instrument_ids: IdList,
    pub start_time: jiff::Timestamp,
    pub end_time: Option<jiff::Timestamp>,
    pub interval: Interval,
}

impl IndexHistoricals {
    /// # Errors
    ///
    /// 0 or more than 10 instruments.
    pub fn new(
        instrument_ids: &[String],
        start_time: jiff::Timestamp,
        interval: Interval,
    ) -> Result<Self, String> {
        Ok(Self {
            instrument_ids: IdList::new(instrument_ids, Some(crate::mcp::MAX_IDS_PER_CALL))?,
            start_time,
            end_time: None,
            interval,
        })
    }

    pub(super) fn arguments(&self) -> Value {
        let mut args = json!({
            "instrument_ids": self.instrument_ids.as_slice(),
            "start_time": rfc3339(self.start_time),
            "interval": self.interval.wire(),
        });
        put(&mut args, "end_time", self.end_time.map(rfc3339).as_deref());
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn syms(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_string()).collect()
    }

    /// Each tool's own cap, refused and accepted at the boundary.
    #[test]
    fn the_stated_caps_are_the_constructors() {
        let names: Vec<String> = (0..21).map(|i| format!("SYM{i}")).collect();
        let account = AccountRef::new("RH1EXAMPLE01").unwrap();
        assert!(EquityFundamentals::new(&names).is_err());
        assert!(EquityFundamentals::new(&names[..20]).is_ok());
        assert!(EquityFundamentals::new(&[]).is_err());
        assert!(EquityTradability::new(account.clone(), &names).is_err());
        assert!(EquityTradability::new(account, &names[..20]).is_ok());
        assert!(AnalystRatings::new(&names).is_ok(), "the cap is 75");
        assert!(SecFilingFacts::new(&syms(&["f1", "f2", "f3", "f4"]), &syms(&["Assets"])).is_err());
        assert!(SecFilingFacts::new(&syms(&["f1"]), &syms(&["Assets"])).is_ok());
        assert!(PoliticianTrades::new(None, None).is_err());
        assert!(PoliticianTrades::new(None, Some("nvda")).is_ok());
    }

    /// `get_equity_fundamentals` lists four session words, not the shared enum's six.
    #[test]
    fn fundamentals_refuse_the_sessions_the_tool_does_not_list() {
        let call = || EquityFundamentals::new(&syms(&["AAPL"])).unwrap();
        assert!(call().with_bounds(Bounds::Hours24x7).is_err());
        assert!(call().with_bounds(Bounds::HyperTrading).is_err());
        let ok = call().with_bounds(Bounds::Hours24x5).expect("24_5");
        assert_eq!(ok.arguments()["bounds"], "24_5");
    }

    /// "Passing a parameter the chosen type does not accept is rejected": the
    /// tool's table, one study per row shape.
    #[test]
    fn an_indicator_refuses_a_parameter_its_type_does_not_accept() {
        let start: jiff::Timestamp = "2026-09-01T00:00:00Z".parse().unwrap();
        let study = |kind| {
            TechnicalIndicators::new("AAPL", kind, Interval::Day, start).expect("a day study")
        };
        let period = || Tuning {
            period: Some(14),
            ..Tuning::default()
        };
        assert!(study(IndicatorKind::Rsi).tuned(period()).is_ok());
        assert!(study(IndicatorKind::Macd).tuned(period()).is_err());
        assert!(study(IndicatorKind::Vwap).tuned(period()).is_err());
        let num_std = Tuning {
            num_std: Some(2.0),
            ..Tuning::default()
        };
        assert!(study(IndicatorKind::Rsi).tuned(num_std.clone()).is_err());
        assert!(study(IndicatorKind::BollingerBands).tuned(num_std).is_ok());
        let multiplier = Tuning {
            multiplier: Some(3.0),
            ..Tuning::default()
        };
        assert!(study(IndicatorKind::Ema).tuned(multiplier.clone()).is_err());
        assert!(study(IndicatorKind::Supertrend).tuned(multiplier).is_ok());
        let method = Tuning {
            method: Some("classic".to_string()),
            ..Tuning::default()
        };
        assert!(study(IndicatorKind::Sma).tuned(method.clone()).is_err());
        let pivots = study(IndicatorKind::PivotPoints)
            .tuned(method)
            .expect("classic");
        assert_eq!(pivots.arguments()["method"], "classic");
        let macd = Tuning {
            fast_period: Some(12),
            slow_period: Some(26),
            signal_period: Some(9),
            ..Tuning::default()
        };
        assert!(study(IndicatorKind::Adx).tuned(macd.clone()).is_err());
        assert!(study(IndicatorKind::Macd).tuned(macd).is_ok());
    }

    /// The tool's other words: no `5second`, `regular` or `extended` bounds,
    /// `all` adjustment on a day or coarser, and `classic` the one pivot method.
    #[test]
    fn an_indicator_takes_only_the_sessions_intervals_and_method_the_tool_lists() {
        let start: jiff::Timestamp = "2026-09-01T00:00:00Z".parse().unwrap();
        let study =
            |interval| TechnicalIndicators::new("AAPL", IndicatorKind::Rsi, interval, start);
        assert!(study(Interval::FiveSecond).is_err());
        let day = study(Interval::Day).expect("a day study");
        assert!(day.clone().with_bounds(Bounds::Extended).is_ok());
        assert!(day.clone().with_bounds(Bounds::Hours24x5).is_err());
        assert!(day.clone().with_adjustment(Adjustment::All).is_ok());
        let hour = study(Interval::Hour).expect("an hour study");
        assert!(hour.clone().with_adjustment(Adjustment::All).is_err());
        assert!(hour.with_adjustment(Adjustment::Split).is_ok());
        let pivots =
            TechnicalIndicators::new("AAPL", IndicatorKind::PivotPoints, Interval::Day, start)
                .expect("a day study");
        let method = |m: &str| Tuning {
            method: Some(m.to_string()),
            ..Tuning::default()
        };
        assert!(pivots.clone().tuned(method("fibonacci")).is_err());
        assert!(pivots.tuned(method("classic")).is_ok());
    }

    /// An optional field that was never set is an ABSENT key, because every schema
    /// is `additionalProperties: false` and a null where a string is declared is a
    /// `-32602`.
    #[test]
    fn an_unset_option_is_an_absent_key() {
        let args = SecFilingIndex::new("aapl").arguments();
        assert_eq!(args, json!({"symbol": "AAPL"}));
        let mut index = SecFilingIndex::new("AAPL");
        index.since = Some("2026-01-01".into());
        assert_eq!(index.arguments()["since"], "2026-01-01");
        assert_eq!(
            EarningsCalendar::new(None, None, None, None)
                .expect("an empty ask")
                .arguments(),
            json!({})
        );
    }

    /// `get_earnings_calendar`: `days` is non-zero within -31..=31, `end_date` is
    /// an alternative to it and runs forward from `start_date` for at most 31 days
    /// counting both ends (the venue answered 2026-12-19 and refused 12-20 off a
    /// 11-19 start).
    #[test]
    fn an_earnings_window_holds_the_tools_rules() {
        let ask = |start, days, end, filter| EarningsCalendar::new(start, days, end, filter);
        for days in [1, 7, 31, -1, -31] {
            assert!(
                ask(Some("2026-11-19"), Some(days), None, None).is_ok(),
                "{days}"
            );
        }
        for days in [0, 32, -32] {
            assert!(
                ask(Some("2026-11-19"), Some(days), None, None).is_err(),
                "{days}"
            );
        }
        assert!(ask(Some("2026-11-19"), None, Some("2026-12-19"), None).is_ok());
        assert!(ask(Some("2026-11-19"), None, Some("2026-12-20"), None).is_err());
        assert!(ask(Some("2026-11-19"), None, Some("2026-11-18"), None).is_err());
        assert!(ask(Some("2026-11-19"), Some(7), Some("2026-11-25"), None).is_err());
        assert!(ask(Some("11/19/2026"), None, None, None).is_err());
        assert!(ask(None, None, None, Some("mega")).is_err());
        let args = ask(
            Some("2026-11-19"),
            None,
            Some("2026-11-25"),
            Some("high_market_cap"),
        )
        .expect("a week")
        .arguments();
        assert_eq!(
            args,
            json!({"start_date": "2026-11-19", "end_date": "2026-11-25", "filter": "high_market_cap"})
        );
    }
}
