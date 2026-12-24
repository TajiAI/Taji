//! Arrow row schemas of the reference and tick products: `instrument`, `search`, `details`, `fundamentals`, `news`,
//! `corporate_actions`, `earnings`, `filings`, `filing_sections`,
//! `insider_trades`, `holdings`, `ownership_stakes`, `executive_comp`, `political_trades`, `estimates`, `ratings`, `transcripts`, `economic`, `screener`,
//! `statistics`, `imbalance`, `status`, `depth`, `index_daily`, `constituents`. Each module holds its `Row`, `schema()` and `to_batch`. A field a
//! vendor lacks is `None`, null in the batch; prices and quantities are
//! `Decimal128(38,10)` ([`crate::read::DEC`]), instants `Int64`, calendar
//! dates `Date32`. `knowable_utc` and every `*_utc` are UTC seconds; tick
//! `ts_event`/`ts_init` are nanoseconds. `to_batch` refuses a row whose key
//! instant is not positive, whose `symbol`/`id` is empty, or whose key enum
//! is null: a defaulted row would pass every `at` cut. A row's `item` beside
//! its `symbol` is that symbol as an item (`equity:AAPL`), named by the hub
//! off the row's class, never its spelling; null only where `symbol` is.

use std::sync::Arc;

use arrow::array::{
    ArrayRef, BooleanArray, Date32Array, Int64Array, ListArray, StringArray, StructArray,
};
use arrow::buffer::{NullBuffer, OffsetBuffer};
use arrow::datatypes::{DataType, Field, Fields, Schema, SchemaRef};
use arrow::error::ArrowError;
use arrow::record_batch::RecordBatch;
use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};
use rust_decimal::Decimal;

use crate::read::{DEC, dec_array};

/// When a row is knowable (the one knowable rule): the vendor's
/// own instant if it states one, else the start of the day after `date` in
/// America/New_York (the date has fully ended), else `first_seen`.
#[must_use]
pub fn knowable(stated: Option<i64>, date: Option<NaiveDate>, first_seen: i64) -> i64 {
    stated
        .or_else(|| new_york(date?.succ_opt()?, NaiveTime::MIN))
        .unwrap_or(first_seen)
}

/// `time` on `date` in America/New_York, UTC seconds.
#[must_use]
pub fn new_york(date: NaiveDate, time: NaiveTime) -> Option<i64> {
    let tz = jiff::tz::TimeZone::get("America/New_York").ok()?;
    let civil = jiff::civil::Date::new(
        i16::try_from(date.year()).ok()?,
        i8::try_from(date.month()).ok()?,
        i8::try_from(date.day()).ok()?,
    )
    .ok()?
    .to_datetime(
        jiff::civil::Time::new(
            i8::try_from(time.hour()).ok()?,
            i8::try_from(time.minute()).ok()?,
            i8::try_from(time.second()).ok()?,
            0,
        )
        .ok()?,
    );
    tz.to_ambiguous_zoned_datetime(civil)
        .earlier()
        .ok()
        .map(|z| z.timestamp().as_second())
}

/// One increment holding from price `from` up.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct TickRung {
    pub from: Decimal,
    pub increment: Decimal,
}

/// A `details` column and the provider that stated it.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Source {
    pub column: String,
    pub provider: String,
}

macro_rules! word_enum {
    ($(#[$m:meta])* $name:ident { $($v:ident = $w:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
        pub enum $name { $(#[serde(rename = $w)] $v),+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$v),+];
            pub const WORDS: &[&'static str] = &[$($w),+];

            #[must_use]
            pub const fn word(self) -> &'static str {
                match self { $(Self::$v => $w),+ }
            }

            #[must_use]
            pub fn of_word(word: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.word() == word)
            }
        }

        impl Key for Option<$name> {
            fn bad(&self) -> bool { self.is_none() }
        }

        impl Col for Option<$name> {
            const NULLABLE_KEY: bool = false;
            fn set(&self) -> bool { self.is_some() }
            fn dtype() -> DataType { DataType::Utf8 }
            fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
                Arc::new(v.map(|x| x.map($name::word)).collect::<StringArray>())
            }
        }
    };
}

word_enum! {
    /// `fundamentals.kind`.
    FundamentalKind {
        Income = "income", Balance = "balance", CashFlow = "cash_flow", Ratios = "ratios",
        ShortInterest = "short_interest", ShortVolume = "short_volume", Float = "float",
        Analyst = "analyst",
    }
}

word_enum! {
    /// `fundamentals.period`.
    Period {
        Annual = "annual", Quarterly = "quarterly", Ttm = "ttm", Snapshot = "snapshot",
        Day = "day",
    }
}

word_enum! {
    /// `estimates.line`; `eps` is analysts' EPS, usually normalized, not the
    /// statement's diluted line.
    EstimateLine {
        Revenue = "revenue", Eps = "eps", Ebitda = "ebitda", Ebit = "ebit",
        NetIncome = "net_income",
    }
}

word_enum! {
    /// `ratings.action`.
    RatingAction {
        Upgrade = "upgrade", Downgrade = "downgrade", Initiate = "initiate",
        Maintain = "maintain", Reiterate = "reiterate",
    }
}

/// The `screener` scans: the day's movers, or every ticker's snapshot. A
/// provider that refuses them falls through to the next.
pub const SCANS: [&str; 3] = ["gainers", "losers", "all"];

/// An ISO 4217 code, lower case: `usd`, `jpy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Currency([u8; 3]);

impl Currency {
    pub const USD: Self = Self(*b"usd");

    /// `code` (`JPY`, `jpy`) as a currency: three ASCII letters.
    #[must_use]
    pub fn of_code(code: &str) -> Option<Self> {
        let code: [u8; 3] = code.as_bytes().try_into().ok()?;
        code.iter()
            .all(u8::is_ascii_alphabetic)
            .then(|| Self(code.map(|c| c.to_ascii_lowercase())))
    }

    #[must_use]
    pub fn code(&self) -> &str {
        std::str::from_utf8(&self.0).expect("ASCII letters")
    }
}

/// `fundamentals.unit`: a money line's currency, the issuer's reporting one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    Money(Currency),
    Shares,
    Ratio,
    Percent,
    Count,
}

impl Unit {
    pub const USD: Self = Self::Money(Currency::USD);

    #[must_use]
    pub fn word(&self) -> &str {
        match self {
            Self::Money(c) => c.code(),
            Self::Shares => "shares",
            Self::Ratio => "ratio",
            Self::Percent => "percent",
            Self::Count => "count",
        }
    }

    #[must_use]
    pub fn of_word(word: &str) -> Option<Self> {
        [Self::Shares, Self::Ratio, Self::Percent, Self::Count]
            .into_iter()
            .find(|u| u.word() == word)
            .or_else(|| Currency::of_code(word).map(Self::Money))
    }

    #[must_use]
    pub const fn currency(self) -> Option<Currency> {
        match self {
            Self::Money(c) => Some(c),
            _ => None,
        }
    }
}

impl<'de> serde::Deserialize<'de> for Unit {
    /// Its [`Unit::word`].
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let word = <String as serde::Deserialize>::deserialize(d)?;
        Self::of_word(&word).ok_or_else(|| serde::de::Error::custom(format!("no unit {word}")))
    }
}

impl Key for Option<Unit> {
    fn bad(&self) -> bool {
        self.is_none()
    }
}

impl Col for Option<Unit> {
    const NULLABLE_KEY: bool = false;
    fn set(&self) -> bool {
        self.is_some()
    }
    fn dtype() -> DataType {
        DataType::Utf8
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(
            v.map(|u| u.as_ref().map(Unit::word))
                .collect::<StringArray>(),
        )
    }
}

word_enum! {
    /// ISO 15022 corporate-action event types.
    Caev {
        Dvca = "DVCA", Dvse = "DVSE", Splf = "SPLF", Splr = "SPLR", Soff = "SOFF", Chan = "CHAN",
        Mrgr = "MRGR", Rhts = "RHTS", Capg = "CAPG", Redm = "REDM", Pcal = "PCAL", Wrth = "WRTH",
        Dlst = "DLST",
    }
}

word_enum! {
    /// DBN `StatMsg` kinds, then an underlying's option statistics: `iv` and
    /// `hv` fractions, `iv_rank` and `iv_percentile` 0 to 100, the ratios plain;
    /// `expiry_iv` one option expiration's IV, a fraction, its `ts_ref` the
    /// expiration's UTC midnight; `implied_move` the at-the-money straddle's
    /// mid over the spot, a fraction, off one chain snapshot, its `ts_ref` the
    /// straddle's expiration's UTC midnight; `hv_high_52w` and `hv_low_52w`
    /// fractions like `iv_high_52w`; the nine `*_at_*` words (`call`, `put`,
    /// `option` at the bid, mid or ask) the share of that volume traded there,
    /// 0 to 1.
    Stat {
        Open = "open", High = "high", Low = "low", Close = "close", Settlement = "settlement",
        OpenInterest = "open_interest", ClearedVolume = "cleared_volume",
        AuctionOpen = "auction_open", AuctionClose = "auction_close", Indicative = "indicative",
        LuldUpper = "luld_upper", LuldLower = "luld_lower", Hv = "hv", Iv = "iv",
        FeeRate = "fee_rate", ShortInterest = "short_interest", ShortVolume = "short_volume",
        High52w = "high_52w", Low52w = "low_52w", Vwap = "vwap", HighLimit = "high_limit",
        LowLimit = "low_limit", CallVolume = "call_volume", PutVolume = "put_volume",
        CallOi = "call_oi", PutOi = "put_oi", PutCallVolume = "put_call_volume",
        PutCallOi = "put_call_oi", IvRank = "iv_rank", IvPercentile = "iv_percentile",
        IvHigh52w = "iv_high_52w", IvLow52w = "iv_low_52w", ExpiryIv = "expiry_iv",
        ImpliedMove = "implied_move", HvHigh52w = "hv_high_52w", HvLow52w = "hv_low_52w",
        CallAtBid = "call_at_bid", CallAtMid = "call_at_mid", CallAtAsk = "call_at_ask",
        PutAtBid = "put_at_bid", PutAtMid = "put_at_mid", PutAtAsk = "put_at_ask",
        OptionAtBid = "option_at_bid", OptionAtMid = "option_at_mid", OptionAtAsk = "option_at_ask",
    }
}

word_enum! {
    /// The `fundamentals` line vocabulary: the ids `packages/kit/financials/rows.ts`
    /// reads, the balance-sheet and cash-flow lines, the `details` stats, the
    /// short-interest, `days_to_cover` and short-volume figures, an analyst's `target_price`, `target_high` and `target_low` and `analyst_buy`, `analyst_hold` and `analyst_sell` counts,
    /// and the kernel's derived `total_debt`, `net_debt`, `free_cash_flow`,
    /// `net_margin`, `target_upside` and `ratios` lines. A vendor line outside
    /// it is not emitted. Every source states a line in its own
    /// [`Line::unit`], a cost, an outflow and a contra-account negative.
    Line {
        Revenue = "revenue", CostOfRevenue = "cost_of_revenue", GrossProfit = "gross_profit",
        TotalOperatingExpenses = "total_operating_expenses",
        OperatingIncome = "operating_income",
        TotalOtherIncomeExpense = "total_other_income_expense",
        IncomeBeforeIncomeTaxes = "income_before_income_taxes",
        EquityInAffiliates = "equity_in_affiliates", IncomeTaxes = "income_taxes",
        NoncontrollingInterest = "noncontrolling_interest",
        DiscontinuedOperations = "discontinued_operations",
        NetIncome = "consolidated_net_income_loss",
        NetIncomeCommon = "net_income_loss_attributable_common_shareholders",
        PreferredDividends = "preferred_stock_dividends_declared",
        CashAndEquivalents = "cash_and_equivalents",
        TotalCurrentAssets = "total_current_assets", TotalAssets = "total_assets",
        TotalCurrentLiabilities = "total_current_liabilities", DebtCurrent = "debt_current",
        LongTermDebt = "long_term_debt_and_capital_lease_obligations",
        TotalLiabilities = "total_liabilities", TotalEquity = "total_equity",
        TotalLiabilitiesAndEquity = "total_liabilities_and_equity",
        TotalDebt = "total_debt", NetDebt = "net_debt",
        OperatingCashFlow = "net_cash_from_operating_activities",
        InvestingCashFlow = "net_cash_from_investing_activities",
        FinancingCashFlow = "net_cash_from_financing_activities",
        Capex = "purchase_of_property_plant_and_equipment", FreeCashFlow = "free_cash_flow",
        ShortTermInvestments = "short_term_investments", AccountsReceivable = "accounts_receivable",
        OtherReceivables = "other_receivables", Inventories = "inventories",
        OtherCurrentAssets = "other_current_assets",
        TotalNonCurrentAssets = "total_non_current_assets",
        LongTermInvestments = "long_term_investments",
        PropertyPlantEquipmentNet = "property_plant_equipment_net",
        DeferredTaxAssets = "deferred_tax_assets", Goodwill = "goodwill",
        IntangibleAssetsNet = "intangible_assets_net",
        OtherNonCurrentAssets = "other_non_current_assets",
        CurrentPortionOfLongTermDebt = "current_portion_of_long_term_debt",
        ShortTermBorrowings = "short_term_borrowings", AccountsPayable = "accounts_payable",
        IncomeTaxPayable = "income_tax_payable", AccruedPayroll = "accrued_payroll",
        DeferredRevenueCurrent = "deferred_revenue_current",
        OtherCurrentLiabilities = "other_current_liabilities",
        TotalNonCurrentLiabilities = "total_non_current_liabilities",
        OperatingLeaseLiabilities = "operating_lease_liabilities",
        DeferredTaxLiabilities = "deferred_tax_liabilities",
        OtherNonCurrentLiabilities = "other_non_current_liabilities",
        ShareholdersEquity = "shareholders_equity", RetainedEarnings = "retained_earnings",
        CommonStock = "common_stock", AdditionalPaidInCapital = "additional_paid_in_capital",
        TreasuryStock = "treasury_stock",
        AccumulatedOtherComprehensiveIncome = "accumulated_other_comprehensive_income",
        PreferredStock = "preferred_stock", MinorityInterest = "minority_interest",
        CashFlowNetIncome = "cash_flow_net_income",
        DepreciationAndAmortization = "depreciation_depletion_and_amortization",
        DeferredIncomeTaxes = "deferred_income_taxes",
        ChangeInAccountsReceivable = "change_in_accounts_receivable",
        ChangeInTaxesPayable = "change_in_taxes_payable",
        ChangeInAccountsPayable = "change_in_accounts_payable",
        ChangeInAccruedExpenses = "change_in_accrued_expenses",
        ChangeInInventories = "change_in_inventories",
        SaleOfFixedAssets = "sale_of_property_plant_and_equipment",
        PurchaseOfBusiness = "purchase_of_business",
        OtherInvestingActivities = "other_investing_activities", SaleOfStock = "sale_of_stock",
        RepurchaseOfStock = "repurchase_of_stock",
        IssuanceOfLongTermDebt = "issuance_of_long_term_debt",
        DividendsPaid = "dividends_paid", CommonDividendsPaid = "common_dividends_paid",
        MarketCap = "market_cap", Pe = "pe", Pb = "pb", SharesOutstanding = "shares_outstanding",
        Float = "float", High52w = "high_52w", Low52w = "low_52w",
        AvgVolume10d = "avg_volume_10d", AvgVolume30d = "avg_volume_30d",
        DividendYield = "dividend_yield", DividendPerShare = "dividend_per_share",
        EpsTtm = "eps_ttm", Beta = "beta", ShortInterest = "short_interest",
        DaysToCover = "days_to_cover", ShortVolume = "short_volume", NetMargin = "net_margin", TargetPrice = "target_price",
        AnalystBuy = "analyst_buy", AnalystHold = "analyst_hold", AnalystSell = "analyst_sell",
        TargetHigh = "target_high", TargetLow = "target_low",
        TargetUpside = "target_upside", GrossMargin = "gross_margin",
        OperatingMargin = "operating_margin", ReturnOnEquity = "return_on_equity",
        ReturnOnAssets = "return_on_assets", CurrentRatio = "current_ratio",
        DebtToEquity = "debt_to_equity", Ps = "price_to_sales", Pfcf = "price_to_free_cash_flow",
        EnterpriseValue = "enterprise_value",
    }
}

impl Line {
    /// `value` as every source's row states it: a cost negative; so are a cash
    /// outflow and a contra-account, which XBRL states as a positive payment or
    /// balance and some providers negative.
    #[must_use]
    pub fn signed(self, value: Decimal) -> Decimal {
        use Line::{
            Capex, CommonDividendsPaid, CostOfRevenue, DividendsPaid, IncomeTaxes,
            PurchaseOfBusiness, RepurchaseOfStock, TotalOperatingExpenses, TreasuryStock,
        };
        match self {
            Capex | PurchaseOfBusiness | RepurchaseOfStock | DividendsPaid
            | CommonDividendsPaid | TreasuryStock => -value.abs(),
            CostOfRevenue | TotalOperatingExpenses | IncomeTaxes => -value,
            _ => value,
        }
    }

    /// The `fundamentals` kind whose rows state the line: a `fundamentals` read names one kind.
    #[must_use]
    pub const fn kind(self) -> FundamentalKind {
        match self {
            Self::Revenue
            | Self::CostOfRevenue
            | Self::GrossProfit
            | Self::TotalOperatingExpenses
            | Self::OperatingIncome
            | Self::TotalOtherIncomeExpense
            | Self::IncomeBeforeIncomeTaxes
            | Self::EquityInAffiliates
            | Self::IncomeTaxes
            | Self::NoncontrollingInterest
            | Self::DiscontinuedOperations
            | Self::NetIncome
            | Self::NetIncomeCommon
            | Self::PreferredDividends
            | Self::NetMargin => FundamentalKind::Income,
            Self::CashAndEquivalents
            | Self::TotalCurrentAssets
            | Self::TotalAssets
            | Self::TotalCurrentLiabilities
            | Self::DebtCurrent
            | Self::LongTermDebt
            | Self::TotalLiabilities
            | Self::TotalEquity
            | Self::TotalLiabilitiesAndEquity
            | Self::TotalDebt
            | Self::NetDebt
            | Self::ShortTermInvestments
            | Self::AccountsReceivable
            | Self::OtherReceivables
            | Self::Inventories
            | Self::OtherCurrentAssets
            | Self::TotalNonCurrentAssets
            | Self::LongTermInvestments
            | Self::PropertyPlantEquipmentNet
            | Self::DeferredTaxAssets
            | Self::Goodwill
            | Self::IntangibleAssetsNet
            | Self::OtherNonCurrentAssets
            | Self::CurrentPortionOfLongTermDebt
            | Self::ShortTermBorrowings
            | Self::AccountsPayable
            | Self::IncomeTaxPayable
            | Self::AccruedPayroll
            | Self::DeferredRevenueCurrent
            | Self::OtherCurrentLiabilities
            | Self::TotalNonCurrentLiabilities
            | Self::OperatingLeaseLiabilities
            | Self::DeferredTaxLiabilities
            | Self::OtherNonCurrentLiabilities
            | Self::ShareholdersEquity
            | Self::RetainedEarnings
            | Self::CommonStock
            | Self::AdditionalPaidInCapital
            | Self::TreasuryStock
            | Self::AccumulatedOtherComprehensiveIncome
            | Self::PreferredStock
            | Self::MinorityInterest => FundamentalKind::Balance,
            Self::OperatingCashFlow
            | Self::InvestingCashFlow
            | Self::FinancingCashFlow
            | Self::Capex
            | Self::FreeCashFlow
            | Self::CashFlowNetIncome
            | Self::DepreciationAndAmortization
            | Self::DeferredIncomeTaxes
            | Self::ChangeInAccountsReceivable
            | Self::ChangeInTaxesPayable
            | Self::ChangeInAccountsPayable
            | Self::ChangeInAccruedExpenses
            | Self::ChangeInInventories
            | Self::SaleOfFixedAssets
            | Self::PurchaseOfBusiness
            | Self::OtherInvestingActivities
            | Self::SaleOfStock
            | Self::RepurchaseOfStock
            | Self::IssuanceOfLongTermDebt
            | Self::DividendsPaid
            | Self::CommonDividendsPaid => FundamentalKind::CashFlow,
            Self::MarketCap
            | Self::Pe
            | Self::Pb
            | Self::Ps
            | Self::Pfcf
            | Self::EnterpriseValue
            | Self::SharesOutstanding
            | Self::High52w
            | Self::Low52w
            | Self::AvgVolume10d
            | Self::AvgVolume30d
            | Self::DividendYield
            | Self::DividendPerShare
            | Self::EpsTtm
            | Self::Beta
            | Self::GrossMargin
            | Self::OperatingMargin
            | Self::ReturnOnEquity
            | Self::ReturnOnAssets
            | Self::CurrentRatio
            | Self::DebtToEquity => FundamentalKind::Ratios,
            Self::ShortInterest | Self::DaysToCover => FundamentalKind::ShortInterest,
            Self::ShortVolume => FundamentalKind::ShortVolume,
            Self::Float => FundamentalKind::Float,
            Self::TargetPrice
            | Self::TargetHigh
            | Self::TargetLow
            | Self::TargetUpside
            | Self::AnalystBuy
            | Self::AnalystHold
            | Self::AnalystSell => FundamentalKind::Analyst,
        }
    }

    /// The line's unit, a money line's in US dollars ([`Line::unit_in`]).
    #[must_use]
    pub const fn unit(self) -> Unit {
        match self {
            Self::Pe
            | Self::Pb
            | Self::Ps
            | Self::Pfcf
            | Self::CurrentRatio
            | Self::DebtToEquity
            | Self::DividendYield
            | Self::Beta
            | Self::DaysToCover => Unit::Ratio,
            Self::NetMargin
            | Self::GrossMargin
            | Self::OperatingMargin
            | Self::ReturnOnEquity
            | Self::ReturnOnAssets
            | Self::TargetUpside => Unit::Percent,
            Self::SharesOutstanding
            | Self::Float
            | Self::AvgVolume10d
            | Self::AvgVolume30d
            | Self::ShortInterest
            | Self::ShortVolume => Unit::Shares,
            Self::Revenue
            | Self::CostOfRevenue
            | Self::GrossProfit
            | Self::TotalOperatingExpenses
            | Self::OperatingIncome
            | Self::TotalOtherIncomeExpense
            | Self::IncomeBeforeIncomeTaxes
            | Self::EquityInAffiliates
            | Self::IncomeTaxes
            | Self::NoncontrollingInterest
            | Self::DiscontinuedOperations
            | Self::NetIncome
            | Self::NetIncomeCommon
            | Self::PreferredDividends
            | Self::CashAndEquivalents
            | Self::TotalCurrentAssets
            | Self::TotalAssets
            | Self::TotalCurrentLiabilities
            | Self::DebtCurrent
            | Self::LongTermDebt
            | Self::TotalLiabilities
            | Self::TotalEquity
            | Self::TotalLiabilitiesAndEquity
            | Self::TotalDebt
            | Self::NetDebt
            | Self::OperatingCashFlow
            | Self::InvestingCashFlow
            | Self::FinancingCashFlow
            | Self::Capex
            | Self::FreeCashFlow
            | Self::ShortTermInvestments
            | Self::AccountsReceivable
            | Self::OtherReceivables
            | Self::Inventories
            | Self::OtherCurrentAssets
            | Self::TotalNonCurrentAssets
            | Self::LongTermInvestments
            | Self::PropertyPlantEquipmentNet
            | Self::DeferredTaxAssets
            | Self::Goodwill
            | Self::IntangibleAssetsNet
            | Self::OtherNonCurrentAssets
            | Self::CurrentPortionOfLongTermDebt
            | Self::ShortTermBorrowings
            | Self::AccountsPayable
            | Self::IncomeTaxPayable
            | Self::AccruedPayroll
            | Self::DeferredRevenueCurrent
            | Self::OtherCurrentLiabilities
            | Self::TotalNonCurrentLiabilities
            | Self::OperatingLeaseLiabilities
            | Self::DeferredTaxLiabilities
            | Self::OtherNonCurrentLiabilities
            | Self::ShareholdersEquity
            | Self::RetainedEarnings
            | Self::CommonStock
            | Self::AdditionalPaidInCapital
            | Self::TreasuryStock
            | Self::AccumulatedOtherComprehensiveIncome
            | Self::PreferredStock
            | Self::MinorityInterest
            | Self::CashFlowNetIncome
            | Self::DepreciationAndAmortization
            | Self::DeferredIncomeTaxes
            | Self::ChangeInAccountsReceivable
            | Self::ChangeInTaxesPayable
            | Self::ChangeInAccountsPayable
            | Self::ChangeInAccruedExpenses
            | Self::ChangeInInventories
            | Self::SaleOfFixedAssets
            | Self::PurchaseOfBusiness
            | Self::OtherInvestingActivities
            | Self::SaleOfStock
            | Self::RepurchaseOfStock
            | Self::IssuanceOfLongTermDebt
            | Self::DividendsPaid
            | Self::CommonDividendsPaid
            | Self::MarketCap
            | Self::EnterpriseValue
            | Self::High52w
            | Self::Low52w
            | Self::DividendPerShare
            | Self::EpsTtm
            | Self::TargetPrice
            | Self::TargetHigh
            | Self::TargetLow => Unit::USD,
            Self::AnalystBuy | Self::AnalystHold | Self::AnalystSell => Unit::Count,
        }
    }

    /// The line's unit, a money line's in `currency`.
    #[must_use]
    pub const fn unit_in(self, currency: Currency) -> Unit {
        match self.unit() {
            Unit::Money(_) => Unit::Money(currency),
            unit => unit,
        }
    }
}

/// A key column's invalid value: a default a mapper forgot to fill.
trait Key {
    fn bad(&self) -> bool;
}

impl Key for i64 {
    fn bad(&self) -> bool {
        *self <= 0
    }
}

impl Key for String {
    fn bad(&self) -> bool {
        self.is_empty()
    }
}

/// Null is a value of an identity (a 13F share position has no `put_call`).
impl Key for Option<String> {
    fn bad(&self) -> bool {
        false
    }
}

impl Key for Option<i64> {
    fn bad(&self) -> bool {
        false
    }
}

impl Key for Option<NaiveDate> {
    fn bad(&self) -> bool {
        self.is_none()
    }
}

/// A column's Rust type: its Arrow type and how a run of values becomes one array.
trait Col: Sized {
    const NULLABLE: bool = true;
    /// [`Self::NULLABLE`] of a key column: false where [`Key::bad`] refuses a null.
    const NULLABLE_KEY: bool = Self::NULLABLE;
    /// Whether a nullable column's value is there.
    fn set(&self) -> bool {
        true
    }
    fn dtype() -> DataType;
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef
    where
        Self: 'a;
}

impl Col for String {
    const NULLABLE: bool = false;
    fn dtype() -> DataType {
        DataType::Utf8
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(v.map(|s| Some(s.as_str())).collect::<StringArray>())
    }
}

impl Col for Option<String> {
    fn set(&self) -> bool {
        self.is_some()
    }
    fn dtype() -> DataType {
        DataType::Utf8
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(v.map(Option::as_deref).collect::<StringArray>())
    }
}

impl Col for i64 {
    const NULLABLE: bool = false;
    fn dtype() -> DataType {
        DataType::Int64
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(v.copied().collect::<Int64Array>())
    }
}

impl Col for Option<i64> {
    fn set(&self) -> bool {
        self.is_some()
    }
    fn dtype() -> DataType {
        DataType::Int64
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(v.copied().collect::<Int64Array>())
    }
}

impl Col for Option<bool> {
    fn set(&self) -> bool {
        self.is_some()
    }
    fn dtype() -> DataType {
        DataType::Boolean
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(v.copied().collect::<BooleanArray>())
    }
}

impl Col for Decimal {
    const NULLABLE: bool = false;
    fn dtype() -> DataType {
        DEC
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(dec_array(v.map(|d| Some(*d))))
    }
}

impl Col for Option<Decimal> {
    fn set(&self) -> bool {
        self.is_some()
    }
    fn dtype() -> DataType {
        DEC
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        Arc::new(dec_array(v.copied()))
    }
}

impl Col for Option<NaiveDate> {
    const NULLABLE_KEY: bool = false;
    fn set(&self) -> bool {
        self.is_some()
    }
    fn dtype() -> DataType {
        DataType::Date32
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).expect("a date");
        Arc::new(
            v.map(|d| {
                d.and_then(|d| i32::try_from(d.signed_duration_since(epoch).num_days()).ok())
            })
            .collect::<Date32Array>(),
        )
    }
}

fn list_of(item: DataType) -> DataType {
    DataType::List(Arc::new(Field::new_list_field(item, true)))
}

fn offsets<T>(lists: &[&Vec<T>]) -> OffsetBuffer<i32> {
    OffsetBuffer::from_lengths(lists.iter().map(|l| l.len()))
}

impl Col for Vec<String> {
    const NULLABLE: bool = false;
    fn dtype() -> DataType {
        list_of(DataType::Utf8)
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        let lists: Vec<&Vec<String>> = v.collect();
        let values: StringArray = lists
            .iter()
            .flat_map(|l| l.iter().map(String::as_str))
            .map(Some)
            .collect();
        Arc::new(ListArray::new(
            Arc::new(Field::new_list_field(DataType::Utf8, true)),
            offsets(&lists),
            Arc::new(values),
            None,
        ))
    }
}

pub(crate) fn rung_fields() -> Fields {
    Fields::from(vec![
        Field::new("from", DEC, true),
        Field::new("increment", DEC, true),
    ])
}

impl Col for Option<Vec<String>> {
    fn set(&self) -> bool {
        self.is_some()
    }
    fn dtype() -> DataType {
        list_of(DataType::Utf8)
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        let lists: Vec<&Option<Vec<String>>> = v.collect();
        let values: StringArray = lists
            .iter()
            .flat_map(|l| l.iter().flatten().map(String::as_str))
            .map(Some)
            .collect();
        Arc::new(ListArray::new(
            Arc::new(Field::new_list_field(DataType::Utf8, true)),
            OffsetBuffer::from_lengths(lists.iter().map(|l| l.as_ref().map_or(0, Vec::len))),
            Arc::new(values),
            Some(NullBuffer::from_iter(lists.iter().map(|l| l.is_some()))),
        ))
    }
}

impl Col for Vec<TickRung> {
    const NULLABLE: bool = false;
    fn dtype() -> DataType {
        list_of(DataType::Struct(rung_fields()))
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        let lists: Vec<&Vec<TickRung>> = v.collect();
        let rungs = || lists.iter().flat_map(|l| l.iter());
        let column = |pick: fn(&TickRung) -> Decimal| -> ArrayRef {
            Arc::new(dec_array(rungs().map(|r| Some(pick(r)))))
        };
        let values = StructArray::new(
            rung_fields(),
            vec![column(|r| r.from), column(|r| r.increment)],
            None,
        );
        Arc::new(ListArray::new(
            Arc::new(Field::new_list_field(DataType::Struct(rung_fields()), true)),
            offsets(&lists),
            Arc::new(values),
            None,
        ))
    }
}

fn source_fields() -> Fields {
    Fields::from(vec![
        Field::new("column", DataType::Utf8, true),
        Field::new("provider", DataType::Utf8, true),
    ])
}

impl Col for Vec<Source> {
    const NULLABLE: bool = false;
    fn dtype() -> DataType {
        list_of(DataType::Struct(source_fields()))
    }
    fn array<'a>(v: impl Iterator<Item = &'a Self>) -> ArrayRef {
        let lists: Vec<&Vec<Source>> = v.collect();
        let sources = || lists.iter().flat_map(|l| l.iter());
        let column = |pick: fn(&Source) -> &str| -> ArrayRef {
            Arc::new(sources().map(|s| Some(pick(s))).collect::<StringArray>())
        };
        let values = StructArray::new(
            source_fields(),
            vec![column(|s| &s.column), column(|s| &s.provider)],
            None,
        );
        Arc::new(ListArray::new(
            Arc::new(Field::new_list_field(
                DataType::Struct(source_fields()),
                true,
            )),
            offsets(&lists),
            Arc::new(values),
            None,
        ))
    }
}

/// Whether column `name` of a row keyed by `keys` may be null.
const fn nulls<C: Col>(name: &str, keys: &[&str]) -> bool {
    let name = name.as_bytes();
    let mut i = 0;
    while i < keys.len() {
        let key = keys[i].as_bytes();
        let mut at = 0;
        while at < key.len() && at < name.len() && key[at] == name[at] {
            at += 1;
        }
        if at == key.len() && at == name.len() {
            return C::NULLABLE_KEY;
        }
        i += 1;
    }
    C::NULLABLE
}

const fn count_nullable(columns: &[(&str, bool)]) -> usize {
    let (mut n, mut i) = (0, 0);
    while i < columns.len() {
        if columns[i].1 {
            n += 1;
        }
        i += 1;
    }
    n
}

/// The names of `columns` that are nullable, `N` of them.
const fn nullable<const N: usize>(columns: &[(&'static str, bool)]) -> [&'static str; N] {
    let mut out = [""; N];
    let (mut i, mut j) = (0, 0);
    while i < columns.len() {
        if columns[i].1 {
            out[j] = columns[i].0;
            j += 1;
        }
        i += 1;
    }
    out
}

/// `product`'s `column`, its `unit` metadata what its number counts, in the
/// words of a plugin's manifest (`taji_plugin`'s `Unit`), where that is one
/// thing on every row. `chains` names an option's row on a leg set too.
pub(crate) fn counted(product: &str, column: Field) -> Field {
    let unit = match (product, column.name().as_str()) {
        ("details", "strike" | "eps_ttm" | "high_52w" | "low_52w" | "dividend_per_share")
        | ("bars" | "trades_tape" | "index_daily", "open" | "high" | "low" | "close" | "vwap")
        | (
            "quotes",
            "bid" | "ask" | "last" | "prev_close" | "change" | "session_close" | "session_change",
        )
        | ("trades" | "insider_trades", "price")
        | (
            "chains",
            "strike" | "bid" | "ask" | "mid" | "last" | "spot" | "theo" | "breakeven" | "intrinsic"
            | "time_value" | "distance",
        )
        | ("legs", "net_bid" | "net_ask" | "net_mid")
        | ("instrument", "tick_size" | "strike")
        | ("ipos", "price_low" | "price_high" | "offer_price")
        | ("ratings", "target_from" | "target_to" | "price_then")
        | ("screener" | "constituents", "last" | "change")
        | ("imbalance", "ref_price" | "indicative_price" | "auction_price")
        | ("depth", "price" | "step")
        | ("option_flow", "strike" | "price" | "bid" | "ask") => "price",
        ("details", "market_cap")
        | ("insider_trades" | "holdings", "value")
        | (
            "executive_comp",
            "salary" | "bonus" | "stock_awards" | "option_awards" | "non_equity" | "other"
            | "total",
        )
        | ("political_trades", "amount_min" | "amount_max")
        | ("option_flow", "premium") => "usd",
        ("details", "pe" | "pb" | "beta")
        | (
            "chains",
            "iv" | "bid_iv" | "ask_iv" | "iv_spread" | "delta" | "std_dev" | "p_itm" | "p_otm"
            | "p_be" | "p_itm_iv" | "p_otm_iv" | "p_be_iv" | "p_be_short_iv",
        ) => "ratio",
        ("details", "dividend_yield")
        | ("quotes", "change_pct" | "session_change_pct")
        | (
            "chains",
            "to_breakeven_pct" | "distance_pct" | "spread_pct" | "bid_yield_pct" | "ask_yield_pct"
            | "bid_yield_ann_pct" | "ask_yield_ann_pct",
        )
        | ("fundamentals", "growth_pct")
        | ("earnings", "eps_surprise_pct" | "revenue_surprise_pct")
        | ("insider_trades", "pct_holdings_change" | "return_since")
        | ("holdings", "change_pct" | "pct_of_portfolio" | "pct_of_shares_out")
        | ("ownership_stakes", "pct_of_class")
        | ("screener", "change_pct")
        | ("constituents", "weight" | "change_pct") => "percent",
        (
            "details",
            "shares_outstanding" | "float" | "avg_volume_30d" | "avg_volume_2w" | "avg_volume_3m"
            | "avg_volume_1y",
        )
        | ("ownership_stakes" | "ipos", "shares")
        | ("imbalance", "paired_qty" | "imbalance_qty") => "shares",
        (
            "chains",
            "volume" | "open_interest" | "bid_size" | "ask_size" | "last_size" | "qty_step"
            | "min_qty",
        )
        | ("legs", "ratio")
        | ("option_flow", "size") => "contracts",
        ("bars" | "screener", "trade_count")
        | ("trades_tape", "trades")
        | ("depth", "count")
        | ("estimates", "analysts")
        | ("news", "reactions") => "count",
        _ => return column,
    };
    column.with_metadata([("unit".to_owned(), unit.to_owned())])
}

macro_rules! product {
    // A product whose fills are not its nullable columns: its `Filled` is written beside it.
    (filled_apart $(#[$m:meta])* $name:ident keys[$($k:ident),+] { $($(#[$cm:meta])* $col:ident : $t:ty),+ $(,)? }) => {
        product!(@mod $(#[$m])* $name keys[$($k),+] { $($(#[$cm])* $col: $t),+ } {});
    };
    (@mod $(#[$m:meta])* $name:ident keys[$($k:ident),+] { $($(#[$cm:meta])* $col:ident : $t:ty),+ } { $($fills:tt)* }) => {
        $(#[$m])*
        pub mod $name {
            use super::*;

            /// Deserialized from its canonical JSON form, as a process source answers it.
            #[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            pub struct Row { $($(#[$cm])* pub $col: $t),+ }

            const KEYS: &[&str] = &[$(stringify!($k)),+];

            $($fills)*

            #[must_use]
            pub fn schema() -> SchemaRef {
                Arc::new(Schema::new(vec![
                    $(counted(stringify!($name), Field::new(stringify!($col), <$t as Col>::dtype(), nulls::<$t>(stringify!($col), KEYS)))),+
                ]))
            }

            /// # Errors
            /// A row missing a key column, or a column that does not fit the schema.
            pub fn to_batch(rows: &[Row]) -> Result<RecordBatch, ArrowError> {
                for r in rows {
                    $(if Key::bad(&r.$k) {
                        return Err(ArrowError::InvalidArgumentError(format!(
                            "{}: row without {}",
                            stringify!($name),
                            stringify!($k)
                        )));
                    })+
                }
                RecordBatch::try_new(
                    schema(),
                    vec![$(<$t as Col>::array(rows.iter().map(|r| &r.$col))),+],
                )
            }
        }
    };
    ($(#[$m:meta])* $name:ident keys[$($k:ident),+] { $($col:ident : $t:ty),+ $(,)? }) => {
        product!(@mod $(#[$m])* $name keys[$($k),+] { $($col: $t),+ } {
            const COLUMNS: &[(&str, bool)] = &[$((stringify!($col), nulls::<$t>(stringify!($col), KEYS))),+];

            /// The optional columns a provider fills: every nullable one.
            pub const FILLS: &[&str] = &nullable::<{ count_nullable(COLUMNS) }>(COLUMNS);

            impl crate::read::Filled for Row {
                fn filled(&self) -> Vec<&'static str> {
                    [$((nulls::<$t>(stringify!($col), KEYS) && Col::set(&self.$col)).then_some(stringify!($col))),+]
                        .into_iter()
                        .flatten()
                        .collect()
                }
            }
        });
    };
}

type S = Option<String>;
type D = Option<Decimal>;
type B = Option<bool>;
type T = Option<i64>;
type Date = Option<NaiveDate>;

product! {
    /// `trades_as`: the item an order on the row names, its own for an
    /// instrument, the contract the vendor states for a front continuous
    /// future, null where none is stated; `until` the last New York date that
    /// holds.
    instrument keys[symbol, knowable_utc] {
        symbol: String, item: String, knowable_utc: i64, class: S, kind: S, exchange: S, currency: S,
        tick_size: D, tick_schedule: Vec<TickRung>, multiplier: D, quantity_step: D,
        min_quantity: D, tradable: B, shortable: B, easy_to_borrow: B, fractionable: B,
        marginable: B, halted: B, listed_date: Date, delisted_date: Date, expiry_date: Date, underlying: S, strike: D,
        right: S, first_notice_date: Date, last_trade_utc: T, settlement: S, style: S,
        trades_as: S, until: Date,
    }
}

product! {
    /// `item`: the row as an item (`equity:AAPL`), what a read or a binding
    /// takes. `provider`: an All search merges providers.
    /// `served_by`: the linked providers that chart the row's class; `mic`:
    /// the ISO 10383 MIC of `exchange` where the kernel names it.
    search keys[symbol, knowable_utc] {
        symbol: String, item: S, knowable_utc: i64, provider: S, served_by: Vec<String>, name: S,
        class: S, kind: S, exchange: S, mic: S, active: B, delisted: B, underlying: S,
        expiry_date: Date,
    }
}

product! {
    /// `sources`: each column the row states and the provider that stated it,
    /// in schema order.
    details keys[symbol, knowable_utc] {
        symbol: String, item: String, knowable_utc: i64, name: S, kind: S, exchange: S, currency: S,
        country: S, sector: S, industry: S, description: S, ceo: S, headquarters: S,
        employees: T, founded_year: T, homepage: S, cusip: S, figi: S, cik: S, logo_url: S,
        price_decimals: T, price_fraction: T, session_hours: S, session_liquid_hours: S,
        session_time_zone: S, list_date: Date, expiry_date: Date, underlying: S, strike: D,
        right: S, tradable: B, shortable: B, fractionable: B,
        market_cap: D, pe: D, pb: D, eps_ttm: D, beta: D, shares_outstanding: D, float: D,
        high_52w: D, low_52w: D, high_52w_date: Date, low_52w_date: Date,
        avg_volume_10d: D, avg_volume_30d: D, avg_volume_2w: D, avg_volume_3m: D,
        avg_volume_1y: D, dividend_yield: D, dividend_per_share: D, ex_dividend_date: Date,
        next_earnings: Date, sources: Vec<Source>,
    }
}

/// The `provider` of a row the kernel worked out.
pub const TAJI: &str = "taji";

product! {
    /// `kind`: income|balance|cash_flow|ratios|short_interest|short_volume|float|analyst;
    /// `period`: annual|quarterly|ttm|snapshot|day; `unit`: a money line's ISO 4217 code
    /// (usd, jpy)|shares|ratio|percent|count; `provider` the row's, `taji` one
    /// the kernel worked out.
    fundamentals keys[symbol, knowable_utc, kind, period, unit, line] {
        symbol: String, item: String, knowable_utc: i64, kind: Option<FundamentalKind>, period: Option<Period>, period_end_date: Date,
        fiscal_year: T, fiscal_quarter: T, line: Option<Line>, value: D, unit: Option<Unit>,
        growth_pct: D, accession: S, restated: B, provider: S,
    }
}

product! {
    /// `source` the publisher, `provider` the vendor: an unpinned read unions
    /// every linked one's.
    news keys[id, knowable_utc, published_utc] {
        id: String, symbols: Vec<String>, knowable_utc: i64, published_utc: i64,
        updated_utc: T, headline: String, summary: S, body: S, url: S, author: S, source: S,
        image_url: S, provider: S, category: S, kind: S, popularity: D, reactions: T,
    }
}

product! {
    /// `provider` the row's: an unpinned read unions every linked one's;
    /// `name`, `primary` the hub's, off `listings`.
    corporate_actions keys[id, symbol, knowable_utc, caev] {
        id: String, symbol: String, item: String, knowable_utc: i64, caev: Option<Caev>, announce_date: Date,
        ex_date: Date, record_date: Date, pay_date: Date, effective_date: Date, amount: D,
        currency: S, ratio_from: D, ratio_to: D, new_symbol: S, provider: S, name: S, primary: B,
    }
}

product! {
    /// One company-quarter, known at its report instant; `timing`: bmo|amc;
    /// `provider` the row's, `revenue_*_provider` each revenue figure's;
    /// `name`, `primary` the hub's, off `listings`.
    earnings keys[symbol, knowable_utc] {
        symbol: String, item: String, knowable_utc: i64, report_date: Date, timing: S, fiscal_year: T,
        fiscal_period: S, eps_estimate: D, eps_actual: D, eps_surprise: D,
        eps_surprise_pct: D, revenue_estimate: D, revenue_actual: D, revenue_surprise: D,
        revenue_surprise_pct: D, verified: B, provider: S, revenue_estimate_provider: S,
        revenue_actual_provider: S, name: S, primary: B, call_utc: T, call_url: S, report_time: S,
    }
}

product! {
    /// One SEC filing; `flags`, `event_*` and `snippet_*` are the provider's,
    /// empty where it classifies or searches nothing.
    filings keys[accession] {
        accession: String, cik: String, company: S, symbols: Vec<String>, knowable_utc: i64,
        filed: Date, period: Date, form: String, title: S, items: Vec<String>, flags: Vec<String>,
        url: S, event_kind: S, event_title: S, event_id: S, snippet_before: S, snippet_hit: S,
        snippet_after: S,
    }
}

product! {
    /// One section of one filing's text, in the filing's own order, `text`
    /// null on a table of contents row; `added` and `removed` the paragraphs
    /// the section gained and lost against the filer's `prior_accession` of
    /// the form.
    filing_sections keys[accession, id] {
        accession: String, knowable_utc: i64, id: String, title: String, level: T, text: S,
        added: Vec<String>, removed: Vec<String>, prior_accession: S, prior_filed: Date,
    }
}

product! {
    /// One line of a Form 3, 4 or 5 Table I or II; `kind`: buy|sell|award|exercise|tax|gift|other.
    insider_trades keys[accession, line] {
        accession: String, line: i64, issuer_cik: String, issuer_name: S, symbol: S, item: S, knowable_utc: i64,
        filed: Date, form: String, insider_name: String, insider_cik: S, insider_role: S,
        director: B, officer: B, ten_percent: B, date: Date, code: String, kind: S, security: S,
        derivative: B, shares: D, price: D, value: D, owned_after: D, direct: B, plan_10b5_1: B,
        pct_holdings_change: D, return_since: D, cluster: B, url: S,
    }
}

product! {
    /// One position of a 13F-HR information table; `principal`: an amount of
    /// principal, not shares; `value`: dollars; `status`: new|added|reduced|unchanged|sold_out.
    holdings keys[accession, cusip, put_call] {
        accession: String, filer_cik: String, filer_name: S, quarter: Date, knowable_utc: i64,
        filed: Date, symbol: S, item: S, cusip: String, issuer: S, class_title: S, put_call: S,
        principal: B, shares: D, value: D, change_shares: D, change_pct: D, status: S,
        pct_of_portfolio: D, pct_of_shares_out: D,
    }
}

product! {
    /// One reporting person of a Schedule 13D or 13G.
    ownership_stakes keys[accession, filer_cik] {
        accession: String, issuer_cik: String, issuer_name: S, cusip: S, symbol: S, item: S,
        knowable_utc: i64, filed: Date, form: String, filer_name: String, filer_cik: S,
        event_date: Date, shares: D, pct_of_class: D, active: B, purpose: S, amends: S,
        amendment_number: T, url: S,
    }
}

product! {
    /// One executive's summary compensation table row of one fiscal year.
    executive_comp keys[accession, name, year] {
        accession: String, symbol: String, item: String, knowable_utc: i64, filed: Date, year: T,
        name: String, title: S, salary: D, bonus: D, stock_awards: D, option_awards: D,
        non_equity: D, other: D, total: D,
    }
}

product! {
    /// One trade a member of Congress disclosed; `chamber`: house|senate;
    /// `kind`: buy|sell|exchange|other; `asset` the traded asset's type as
    /// disclosed; `amount_min` and `amount_max` the disclosed dollar range,
    /// `amount_max` null on an open top; `date` the trade's, `filed` the
    /// disclosure's; `source` the disclosure's origin as the provider states it.
    political_trades keys[politician, knowable_utc] {
        politician: String, party: S, chamber: S, symbol: S, item: S, knowable_utc: i64,
        filed: Date, date: Date, kind: S, asset: S, amount_min: D, amount_max: D, source: S,
    }
}

product! {
    /// Analysts' consensus of one `line` (revenue|eps|ebitda|ebit|net_income)
    /// of one fiscal period, as it stands when read; `period`:
    /// annual|quarterly; `analysts` how many it is of; `unit` as in
    /// `fundamentals`, null where the provider does not say.
    estimates keys[symbol, knowable_utc, period, period_end_date, line] {
        symbol: String, item: String, knowable_utc: i64, period: Option<Period>,
        period_end_date: Date, fiscal_year: T, fiscal_quarter: T, line: Option<EstimateLine>,
        low: D, mean: D, high: D, analysts: T, unit: Option<Unit>, provider: S,
    }
}

product! {
    /// One firm's action on one stock; `action`:
    /// upgrade|downgrade|initiate|maintain|reiterate, null on a target alone;
    /// `target_*` in the stock's currency, `price_then` its price when the
    /// action was published; `date` New York's.
    ratings keys[symbol, knowable_utc, firm] {
        symbol: String, item: String, knowable_utc: i64, date: Date, firm: String, analyst: S,
        action: Option<RatingAction>, grade_from: S, grade_to: S, target_from: D, target_to: D,
        price_then: D, url: S, provider: S,
    }
}

product! {
    /// One turn of one earnings call, in order; on a list of calls `turn`,
    /// `speaker` and `text` are null.
    transcripts keys[symbol, knowable_utc, fiscal_year, fiscal_quarter] {
        symbol: String, item: String, knowable_utc: i64, fiscal_year: T, fiscal_quarter: T,
        date: Date, turn: T, speaker: S, text: S, provider: S,
    }
}

product! {
    /// One economic event of one instant: `event` is a headline event's
    /// `<release>.<event>`, else the calendar's `<country lower>.<slug of its
    /// name>`. `title` is the event's own name (`CPI MoM`); `name` the
    /// calendar's raw one, or the release's name on a row the release provider
    /// dates; `country` the calendar's code (`US`, `EU`). `date` is ET; a row
    /// the release provider dates has no `time_utc`. `values` names the provider
    /// whose `actual`, `prior` and `prior_revised_from` they are; `estimate` is
    /// the calendar's. `verdict` is beat|miss|inline of `actual` against
    /// `estimate` by the event's direction, null where either is missing or the
    /// event has none. `unit` is percent|thousands|count|usd_millions, null
    /// where the provider does not say which; on a release-dated row `transform`
    /// lin|chg|pch|pc1 is what `actual` and `prior` are of `series`.
    economic keys[event, knowable_utc] {
        event: String, knowable_utc: i64, release: S, release_id: T, name: S, title: String,
        country: S, date: Date, time_utc: T, period: Date, actual: D, estimate: D, prior: D,
        prior_revised_from: D, unit: S, decimals: T, series: S, transform: S, headline: B,
        values: S, verdict: S,
    }
}

product! {
    /// One offering as revised when fetched; `status`:
    /// filed|expected|priced|withdrawn|postponed, null for any other; `provider` the row's: an
    /// unpinned read unions every linked one's.
    ipos keys[symbol, knowable_utc] {
        symbol: String, item: String, knowable_utc: i64, company: S, exchange: S, status: S,
        filed_date: Date, amended_date: Date, listing_date: Date, price_low: D, price_high: D,
        offer_price: D, shares: D, currency: S, provider: S,
    }
}

product! {
    /// `list`: the hotlist id the row is ranked in, null in none.
    screener keys[symbol, knowable_utc] {
        rank: i64, symbol: String, item: String, knowable_utc: i64, name: S, last: D, change: D,
        change_pct: D, volume: D, list: S, trade_count: D,
    }
}

product! {
    filled_apart
    /// `computed`: the columns Taji filled, `["price"]` on a figure it derived
    /// off one provider's stated ones; empty, the row is the provider's.
    /// `provider` the row's: an unpinned read unions every linked one's per
    /// (symbol, `stat`). `ts_ref` a reference day's UTC midnight where the
    /// provider names one: a settlement's or a day figure's session, an
    /// `expiry_iv` row's expiration. `delayed` a figure Taji derived off a
    /// delayed feed's read and `delay_s` how many seconds late, as a quote
    /// row's; null where neither is said.
    statistics keys[symbol, ts_event, ts_init, stat] {
        symbol: String, ts_event: i64, ts_init: i64, ts_ref: T, stat: Option<Stat>, price: D,
        quantity: D, update_action: S,
        #[serde(default)]
        computed: Vec<String>,
        provider: S,
        #[serde(default)]
        delayed: B,
        #[serde(default)]
        delay_s: T,
    }
}

/// A `statistics` provider fills the stats it states, not columns: a row
/// fills its `stat` where it carries a figure.
impl crate::read::Filled for statistics::Row {
    fn filled(&self) -> Vec<&'static str> {
        self.stat
            .filter(|_| self.price.is_some() || self.quantity.is_some())
            .map(Stat::word)
            .into_iter()
            .collect()
    }
}

product! {
    /// `side`: buy|sell|none; `auction`: open|close|halt|other.
    imbalance keys[symbol, ts_event, ts_init] {
        symbol: String, ts_event: i64, ts_init: i64, ref_price: D, indicative_price: D,
        auction_price: D, paired_qty: D, imbalance_qty: D, side: S, auction: S,
    }
}

product! {
    status keys[symbol, ts_event, ts_init] {
        symbol: String, ts_event: i64, ts_init: i64, action: S, reason: S, trading_event: S,
        is_trading: B, is_quoting: B, is_short_restricted: B,
    }
}

product! {
    /// One row per book level; `count` is null where the provider gives none.
    /// `peak` and `step` are the kernel's: a sliced, folded row's largest size
    /// in the slice, and the fold's row width; null as a provider sends it.
    /// `suspect` is null where the source says nothing of its book's integrity,
    /// true where the book's stream broke since its last snapshot.
    /// `largest`, `oldest` and `refilled` are null on a book not built from
    /// orders: the largest single order at the level, the earliest add (ns)
    /// among its orders, and the size iceberg refills showed since the last frame.
    /// `confirmed` and `feed` are the kernel's: the newest instant (ns) the source
    /// stood behind the level, and its judgement of the book's feed (`behind`,
    /// `stale` or `lost`); null as a provider sends them, and where the feed is live.
    /// `venues` and `missing` are the kernel's, on a composite book alone: the providers whose books
    /// the frame sums, and the joined providers whose book is not in it, each a comma-separated list of ids.
    depth keys[symbol, ts_event, ts_init] {
        symbol: String, ts_event: i64, ts_init: i64, side: S, level: i64, price: D, size: D,
        count: T, peak: D, step: D, suspect: B, largest: D, oldest: T, refilled: D,
        confirmed: T, feed: S, venues: S, missing: S,
    }
}

product! {
    /// One option print. `contract` is `option:<OCC-21>`. `bid` and `ask` are
    /// the consolidated quote standing at the print, as the source states it.
    /// `side` is 1 (bought) or -1 (sold) by the kernel's trade-side rule,
    /// `side_by` is `quote` or `tick`; both are null when neither decides or
    /// an OPRA-letter condition marks a cancel, a late or out-of-sequence
    /// print, or a multi-leg print. `premium` is price x size x multiplier,
    /// null unless both size and multiplier are present. `ts_utc` is the
    /// `ts_init` second.
    option_flow keys[symbol, ts_event, ts_init] {
        symbol: String, contract: String, ts_event: i64, ts_init: i64, ts_utc: i64, call: B,
        expiry: Date, strike: D, price: Decimal, size: D, bid: D, ask: D, side: T, side_by: S,
        multiplier: D, premium: D, exchange: S, conditions: Option<Vec<String>>, delayed: B,
    }
}

product! {
    /// One index's day, stamped at its date's UTC midnight; SPX and VVIX are
    /// close-only.
    index_daily keys[symbol, ts_utc, knowable_utc] {
        symbol: String, ts_utc: i64, open: D, high: D, low: D, close: Decimal, knowable_utc: i64,
    }
}

product! {
    /// One member of an index or a fund, largest `weight` first; `weight` a
    /// percent of the whole; `last`, `change`, `change_pct` and `delayed` the day's
    /// figures, null where no quote answers; `sources` as in `details`.
    constituents keys[symbol, knowable_utc] {
        symbol: String, name: S, sector: S, industry: S, weight: D, last: D, change: D,
        change_pct: D, delayed: B, knowable_utc: i64, sources: Vec<Source>,
    }
}

#[cfg(test)]
mod tests {
    use arrow::array::{Array, AsArray};
    use arrow::datatypes::Date32Type;
    use chrono::TimeZone;

    use super::*;
    use crate::read::{dec_at, decode_ipc, encode_ipc};

    /// A process source's statistics row states no `computed`: it is the provider's own.
    #[test]
    fn a_statistics_row_without_computed_is_the_providers() {
        let row: statistics::Row = serde_json::from_value(serde_json::json!({
            "symbol": "FAKE", "ts_event": 1, "ts_init": 1, "stat": "high_52w", "price": "150.00"
        }))
        .expect("a row");
        assert!(row.computed.is_empty());
    }

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    /// Through IPC and back, the batch is equal and on its schema.
    fn round_trip(batch: &RecordBatch, schema: &SchemaRef, rows: usize) {
        assert_eq!(batch.schema(), *schema);
        assert_eq!(batch.num_rows(), rows);
        assert_eq!(&decode_ipc(&encode_ipc(batch)).unwrap(), batch);
    }

    #[test]
    fn empty_batches_are_on_their_schema() {
        macro_rules! empty {
            ($($p:ident),+) => {$(
                round_trip(&$p::to_batch(&[]).unwrap(), &$p::schema(), 0);
            )+};
        }
        empty!(
            instrument,
            search,
            details,
            fundamentals,
            news,
            corporate_actions,
            earnings,
            filings,
            filing_sections,
            insider_trades,
            holdings,
            ownership_stakes,
            executive_comp,
            political_trades,
            estimates,
            ratings,
            transcripts,
            constituents,
            ipos,
            screener,
            statistics,
            imbalance,
            status,
            depth,
            option_flow
        );
    }

    #[test]
    fn details_round_trips_its_sources() {
        let stated = |column: &str, provider: &str| Source {
            column: column.into(),
            provider: provider.into(),
        };
        let rows = [
            details::Row {
                symbol: "AAPL".into(),
                knowable_utc: 10,
                sources: vec![stated("name", "alpaca"), stated("sector", "listings")],
                ..Default::default()
            },
            details::Row {
                symbol: "MSFT".into(),
                knowable_utc: 11,
                ..Default::default()
            },
        ];
        let b = details::to_batch(&rows).unwrap();
        round_trip(&b, &details::schema(), 2);
        let sources = b.column_by_name("sources").unwrap().as_list::<i32>();
        assert_eq!((sources.value(0).len(), sources.value(1).len()), (2, 0));
        let providers = sources.value(0);
        let providers = providers.as_struct().column_by_name("provider").unwrap();
        assert_eq!(providers.as_string::<i32>().value(1), "listings");
    }

    #[test]
    fn instrument_round_trips_with_a_tick_ladder() {
        let rows = [
            instrument::Row {
                symbol: "AAPL".into(),
                knowable_utc: 10,
                tick_size: Some(dec("0.01")),
                tick_schedule: vec![
                    TickRung {
                        from: dec("0"),
                        increment: dec("0.0001"),
                    },
                    TickRung {
                        from: dec("1"),
                        increment: dec("0.01"),
                    },
                ],
                tradable: Some(true),
                listed_date: Some(ymd(1980, 12, 12)),
                ..Default::default()
            },
            instrument::Row {
                symbol: "ESZ26".into(),
                knowable_utc: 11,
                ..Default::default()
            },
        ];
        let b = instrument::to_batch(&rows).unwrap();
        round_trip(&b, &instrument::schema(), 2);
        let ladder = b.column_by_name("tick_schedule").unwrap().as_list::<i32>();
        assert_eq!(ladder.value(0).len(), 2);
        assert_eq!(ladder.value(1).len(), 0);
        let inc = ladder.value(0);
        let inc = inc
            .as_struct()
            .column_by_name("increment")
            .unwrap()
            .as_primitive::<arrow::datatypes::Decimal128Type>()
            .clone();
        assert_eq!(dec_at(&inc, 1), Some(dec("0.01")));
        let listed = b
            .column_by_name("listed_date")
            .unwrap()
            .as_primitive::<Date32Type>();
        assert_eq!(listed.value(0), 3998);
        assert!(listed.is_null(1));
        assert!(b.column_by_name("tick_size").unwrap().is_null(1));
        assert!(
            !instrument::schema()
                .field_with_name("symbol")
                .unwrap()
                .is_nullable()
        );
    }

    #[test]
    fn news_lists_and_words_round_trip() {
        let rows = [
            news::Row {
                id: "n1".into(),
                symbols: vec!["AAPL".into(), "MSFT".into()],
                knowable_utc: 5,
                published_utc: 4,
                headline: "h".into(),
                ..Default::default()
            },
            news::Row {
                id: "n2".into(),
                knowable_utc: 6,
                published_utc: 6,
                headline: "m".into(),
                ..Default::default()
            },
        ];
        let b = news::to_batch(&rows).unwrap();
        round_trip(&b, &news::schema(), 2);
        let syms = b.column_by_name("symbols").unwrap().as_list::<i32>();
        assert_eq!(syms.value(0).as_string::<i32>().value(1), "MSFT");
        assert_eq!(syms.value(1).len(), 0);
    }

    #[test]
    fn economic_rows_round_trip_and_refuse_a_row_without_its_keys() {
        let rows = [economic::Row {
            event: "cpi.mom".into(),
            title: "CPI MoM".into(),
            knowable_utc: 1_791_981_000,
            date: Some(ymd(2026, 10, 14)),
            time_utc: Some(1_791_981_000),
            actual: Some(dec("0.5")),
            prior: None,
            ..Default::default()
        }];
        let b = economic::to_batch(&rows).unwrap();
        round_trip(&b, &economic::schema(), 1);
        let actual = b
            .column_by_name("actual")
            .unwrap()
            .as_primitive::<arrow::datatypes::Decimal128Type>();
        assert_eq!(dec_at(actual, 0), Some(dec("0.5")));
        assert!(b.column_by_name("prior").unwrap().is_null(0));
        let names: Vec<_> = b
            .schema()
            .fields()
            .iter()
            .map(|f| f.name().clone())
            .collect();
        let at = names.iter().position(|n| n == "name").unwrap();
        assert_eq!(names[at + 1], "title");
        assert!(!b.schema().field(at + 1).is_nullable());
        assert_eq!(b.column(at + 1).as_string::<i32>().value(0), "CPI MoM");
        assert!(economic::to_batch(&[economic::Row::default()]).is_err());
    }

    /// An index's day keeps a vendor's decimal exactly: no float between.
    #[test]
    fn index_daily_prices_are_decimals() {
        let schema = index_daily::schema();
        for name in ["open", "high", "low", "close"] {
            assert_eq!(
                schema.field_with_name(name).unwrap().data_type(),
                &crate::read::DEC
            );
        }
        let b = index_daily::to_batch(&[index_daily::Row {
            symbol: "$VIX".into(),
            ts_utc: 1_787_616_000,
            close: dec("16.29"),
            knowable_utc: 1_787_716_800,
            ..Default::default()
        }])
        .unwrap();
        let close = |name: &str| {
            b.column_by_name(name)
                .unwrap()
                .as_primitive::<arrow::datatypes::Decimal128Type>()
                .clone()
        };
        assert_eq!(dec_at(&close("close"), 0), Some(dec("16.29")));
        assert_eq!(dec_at(&close("open"), 0), None);
    }

    #[test]
    fn every_product_with_rows_round_trips() {
        let b = details::to_batch(&[details::Row {
            symbol: "AAPL".into(),
            knowable_utc: 1,
            pe: Some(dec("31.25")),
            high_52w_date: Some(ymd(2026, 3, 1)),
            employees: Some(150_000),
            ..Default::default()
        }])
        .unwrap();
        round_trip(&b, &details::schema(), 1);
        let pe = b
            .column_by_name("pe")
            .unwrap()
            .as_primitive::<arrow::datatypes::Decimal128Type>()
            .clone();
        assert_eq!(dec_at(&pe, 0), Some(dec("31.25")));

        let b = fundamentals::to_batch(&[fundamentals::Row {
            symbol: "AAPL".into(),
            knowable_utc: 1,
            kind: Some(FundamentalKind::Income),
            period: Some(Period::Annual),
            unit: Some(Unit::USD),
            line: Some(Line::Revenue),
            value: Some(dec("391035000000")),
            ..Default::default()
        }])
        .unwrap();
        round_trip(&b, &fundamentals::schema(), 1);
        assert_eq!(
            b.column_by_name("line")
                .unwrap()
                .as_string::<i32>()
                .value(0),
            "revenue"
        );

        let b = corporate_actions::to_batch(&[corporate_actions::Row {
            id: "a".into(),
            symbol: "AAPL".into(),
            knowable_utc: 1,
            caev: Some(Caev::Splf),
            ratio_from: Some(dec("1")),
            ratio_to: Some(dec("4")),
            ex_date: Some(ymd(2020, 8, 31)),
            ..Default::default()
        }])
        .unwrap();
        round_trip(&b, &corporate_actions::schema(), 1);

        let b = ipos::to_batch(&[ipos::Row {
            symbol: "MSGR".into(),
            knowable_utc: 1,
            status: Some("expected".into()),
            listing_date: Some(ymd(2026, 10, 27)),
            price_low: Some(dec("19")),
            ..Default::default()
        }])
        .unwrap();
        round_trip(&b, &ipos::schema(), 1);
        assert!(ipos::to_batch(&[ipos::Row::default()]).is_err());

        let b = index_daily::to_batch(&[index_daily::Row {
            symbol: "$SPX".into(),
            ts_utc: 1_787_616_000,
            close: dec("7677.28"),
            knowable_utc: 1_787_716_800,
            ..Default::default()
        }])
        .unwrap();
        round_trip(&b, &index_daily::schema(), 1);
        assert!(index_daily::to_batch(&[index_daily::Row::default()]).is_err());

        let b = statistics::to_batch(&[statistics::Row {
            symbol: "ESZ26".into(),
            ts_event: 1_700_000_000_000_000_000,
            ts_init: 1_700_000_000_000_000_001,
            stat: Some(Stat::High52w),
            price: Some(dec("5000.25")),
            ..Default::default()
        }])
        .unwrap();
        round_trip(&b, &statistics::schema(), 1);
        assert_eq!(
            b.column_by_name("stat")
                .unwrap()
                .as_string::<i32>()
                .value(0),
            "high_52w"
        );

        let b = statistics::to_batch(&[statistics::Row {
            symbol: "$SPX".into(),
            ts_event: 1_700_000_000_000_000_000,
            ts_init: 1_700_000_000_000_000_001,
            ts_ref: Some(1_700_352_000_000_000_000),
            stat: Some(Stat::ExpiryIv),
            price: Some(dec("0.1875")),
            ..Default::default()
        }])
        .unwrap();
        round_trip(&b, &statistics::schema(), 1);
        assert_eq!(
            b.column_by_name("stat")
                .unwrap()
                .as_string::<i32>()
                .value(0),
            "expiry_iv"
        );

        round_trip(
            &search::to_batch(&[search::Row {
                symbol: "A".into(),
                knowable_utc: 1,
                provider: Some("ibkr".into()),
                ..Default::default()
            }])
            .unwrap(),
            &search::schema(),
            1,
        );
        round_trip(
            &screener::to_batch(&[screener::Row {
                rank: 1,
                symbol: "A".into(),
                knowable_utc: 1,
                ..Default::default()
            }])
            .unwrap(),
            &screener::schema(),
            1,
        );
        round_trip(
            &imbalance::to_batch(&[imbalance::Row {
                symbol: "A".into(),
                ts_event: 1,
                ts_init: 1,
                side: Some("buy".into()),
                ..Default::default()
            }])
            .unwrap(),
            &imbalance::schema(),
            1,
        );
        round_trip(
            &status::to_batch(&[status::Row {
                symbol: "A".into(),
                ts_event: 1,
                ts_init: 1,
                is_trading: Some(true),
                ..Default::default()
            }])
            .unwrap(),
            &status::schema(),
            1,
        );
        round_trip(
            &depth::to_batch(&[depth::Row {
                symbol: "A".into(),
                ts_event: 1,
                ts_init: 1,
                level: 0,
                count: None,
                ..Default::default()
            }])
            .unwrap(),
            &depth::schema(),
            1,
        );
    }

    #[test]
    fn a_depth_row_states_no_venues_unless_given() {
        let row: depth::Row =
            serde_json::from_str(r#"{"symbol":"A","ts_event":1,"ts_init":1,"level":0}"#).unwrap();
        assert_eq!((&row.venues, &row.missing), (&None, &None));
        let batch = depth::to_batch(&[row]).unwrap();
        for col in ["venues", "missing"] {
            assert_eq!(batch.column_by_name(col).unwrap().null_count(), 1, "{col}");
        }
    }

    #[test]
    fn an_option_flow_row_states_no_conditions_as_a_null_list_not_an_empty_one() {
        let row = |conditions| option_flow::Row {
            symbol: "SPY".into(),
            contract: "option:SPY261218C00600000".into(),
            ts_event: 1,
            ts_init: 1,
            price: dec("2.5"),
            conditions,
            ..Default::default()
        };
        let batch = option_flow::to_batch(&[
            row(None),
            row(Some(vec![])),
            row(Some(vec!["a".into(), "S".into()])),
        ])
        .unwrap();
        round_trip(&batch, &option_flow::schema(), 3);
        let list = batch.column_by_name("conditions").unwrap().as_list::<i32>();
        assert_eq!(
            (list.is_null(0), list.is_null(1), list.is_null(2)),
            (true, false, false)
        );
        assert_eq!((list.value(1).len(), list.value(2).len()), (0, 2));
    }

    #[test]
    fn the_sec_products_round_trip_and_a_null_part_of_an_identity_is_a_value() {
        round_trip(
            &filing_sections::to_batch(&[filing_sections::Row {
                accession: "0000100000-25-000079".into(),
                knowable_utc: 1,
                id: "1a".into(),
                title: "Risk Factors".into(),
                added: vec!["New.".into()],
                prior_filed: Some(ymd(2024, 11, 1)),
                ..Default::default()
            }])
            .unwrap(),
            &filing_sections::schema(),
            1,
        );
        round_trip(
            &insider_trades::to_batch(&[insider_trades::Row {
                accession: "a".into(),
                line: 1,
                issuer_cik: "100000".into(),
                knowable_utc: 1,
                form: "4".into(),
                insider_name: "Doe Jane A".into(),
                code: "S".into(),
                shares: Some(dec("511000")),
                plan_10b5_1: Some(true),
                ..Default::default()
            }])
            .unwrap(),
            &insider_trades::schema(),
            1,
        );
        let position = holdings::Row {
            accession: "a".into(),
            filer_cik: "1067983".into(),
            knowable_utc: 1,
            cusip: "000000AA0".into(),
            shares: Some(dec("300000000")),
            ..Default::default()
        };
        round_trip(
            &holdings::to_batch(&[
                position.clone(),
                holdings::Row {
                    put_call: Some("Put".into()),
                    ..position
                },
            ])
            .unwrap(),
            &holdings::schema(),
            2,
        );
        round_trip(
            &ownership_stakes::to_batch(&[ownership_stakes::Row {
                accession: "a".into(),
                issuer_cik: "1".into(),
                knowable_utc: 1,
                form: "SC 13D".into(),
                filer_name: "Icahn".into(),
                pct_of_class: Some(dec("5.2")),
                ..Default::default()
            }])
            .unwrap(),
            &ownership_stakes::schema(),
            1,
        );
        round_trip(
            &executive_comp::to_batch(&[executive_comp::Row {
                accession: "a".into(),
                symbol: "AAPL".into(),
                knowable_utc: 1,
                name: "Jane A. Doe".into(),
                year: Some(2025),
                total: Some(dec("74600000")),
                ..Default::default()
            }])
            .unwrap(),
            &executive_comp::schema(),
            1,
        );
        round_trip(
            &political_trades::to_batch(&[political_trades::Row {
                politician: "Jane Q. Member".into(),
                chamber: Some("house".into()),
                symbol: Some("SYNA".into()),
                knowable_utc: 1,
                kind: Some("buy".into()),
                amount_min: Some(dec("1001")),
                amount_max: Some(dec("15000")),
                ..Default::default()
            }])
            .unwrap(),
            &political_trades::schema(),
            1,
        );
        assert!(
            political_trades::to_batch(&[political_trades::Row {
                knowable_utc: 1,
                ..Default::default()
            }])
            .is_err()
        );
        assert!(
            insider_trades::to_batch(&[insider_trades::Row {
                accession: "a".into(),
                ..Default::default()
            }])
            .is_err()
        );
    }

    /// An estimate names its period, that period's end and its line; its unit,
    /// a bare target's action and a listed call's turn may be null.
    #[test]
    fn analysts_rows_are_refused_without_their_keys_and_null_elsewhere() {
        let estimate = estimates::Row {
            symbol: "SYNA".into(),
            knowable_utc: 1,
            period: Some(Period::Quarterly),
            period_end_date: Some(ymd(2027, 3, 31)),
            line: Some(EstimateLine::Eps),
            mean: Some(dec("1.25")),
            ..Default::default()
        };
        let batch = estimates::to_batch(std::slice::from_ref(&estimate)).unwrap();
        round_trip(&batch, &estimates::schema(), 1);
        assert_eq!(batch.column_by_name("unit").unwrap().null_count(), 1);
        for unkeyed in [
            estimates::Row {
                period: None,
                ..estimate.clone()
            },
            estimates::Row {
                period_end_date: None,
                ..estimate.clone()
            },
            estimates::Row {
                line: None,
                ..estimate
            },
        ] {
            assert!(
                estimates::to_batch(std::slice::from_ref(&unkeyed)).is_err(),
                "{unkeyed:?}"
            );
        }
        let rating = ratings::Row {
            symbol: "SYNA".into(),
            knowable_utc: 1,
            firm: "Example Securities".into(),
            target_to: Some(dec("120")),
            ..Default::default()
        };
        let batch = ratings::to_batch(std::slice::from_ref(&rating)).unwrap();
        round_trip(&batch, &ratings::schema(), 1);
        assert_eq!(batch.column_by_name("action").unwrap().null_count(), 1);
        assert!(
            ratings::to_batch(&[ratings::Row {
                firm: String::new(),
                ..rating
            }])
            .is_err()
        );
        let call = transcripts::Row {
            symbol: "SYNA".into(),
            knowable_utc: 1,
            fiscal_year: Some(2026),
            fiscal_quarter: Some(3),
            ..Default::default()
        };
        round_trip(
            &transcripts::to_batch(&[call]).unwrap(),
            &transcripts::schema(),
            1,
        );
    }

    /// A key column that refuses a null is not nullable, nor a column a
    /// provider declares it fills; the same type outside the keys is both.
    #[test]
    fn a_key_column_is_not_nullable_and_no_fill() {
        let nullable = |schema: SchemaRef, name: &str| {
            let field = schema.field_with_name(name).expect("a column");
            field.is_nullable()
        };
        for key in ["kind", "period", "unit", "line"] {
            assert!(!nullable(fundamentals::schema(), key), "{key}");
            assert!(!fundamentals::FILLS.contains(&key), "{key}");
        }
        for key in ["period", "period_end_date", "line"] {
            assert!(!nullable(estimates::schema(), key), "{key}");
            assert!(!estimates::FILLS.contains(&key), "{key}");
        }
        assert!(nullable(estimates::schema(), "unit") && estimates::FILLS.contains(&"unit"));
        assert!(nullable(ratings::schema(), "action") && ratings::FILLS.contains(&"action"));
        let filled = crate::read::Filled::filled(&ratings::Row {
            action: Some(RatingAction::Upgrade),
            ..Default::default()
        });
        assert_eq!(filled, ["action"]);
    }

    #[test]
    fn a_row_without_its_key_is_refused() {
        let ok = |r: Result<RecordBatch, ArrowError>| assert!(r.is_ok());
        let no = |r: Result<RecordBatch, ArrowError>| assert!(r.is_err());
        let i = instrument::Row {
            symbol: "A".into(),
            knowable_utc: 1,
            ..Default::default()
        };
        ok(instrument::to_batch(std::slice::from_ref(&i)));
        no(instrument::to_batch(&[instrument::Row {
            knowable_utc: 0,
            ..i.clone()
        }]));
        no(instrument::to_batch(&[instrument::Row {
            symbol: String::new(),
            ..i
        }]));
        let f = fundamentals::Row {
            symbol: "A".into(),
            knowable_utc: 1,
            kind: Some(FundamentalKind::Income),
            period: Some(Period::Annual),
            unit: Some(Unit::USD),
            line: Some(Line::Revenue),
            ..Default::default()
        };
        ok(fundamentals::to_batch(std::slice::from_ref(&f)));
        no(fundamentals::to_batch(&[fundamentals::Row {
            line: None,
            ..f.clone()
        }]));
        no(fundamentals::to_batch(&[fundamentals::Row {
            kind: None,
            ..f.clone()
        }]));
        no(fundamentals::to_batch(&[fundamentals::Row {
            period: None,
            ..f.clone()
        }]));
        no(fundamentals::to_batch(&[fundamentals::Row {
            unit: None,
            ..f
        }]));
        let c = corporate_actions::Row {
            id: "x".into(),
            symbol: "A".into(),
            knowable_utc: 1,
            caev: Some(Caev::Dvca),
            ..Default::default()
        };
        ok(corporate_actions::to_batch(std::slice::from_ref(&c)));
        no(corporate_actions::to_batch(&[corporate_actions::Row {
            caev: None,
            ..c.clone()
        }]));
        no(corporate_actions::to_batch(&[corporate_actions::Row {
            id: String::new(),
            ..c
        }]));
        let st = statistics::Row {
            symbol: "A".into(),
            ts_event: 1,
            ts_init: 1,
            stat: Some(Stat::Open),
            ..Default::default()
        };
        ok(statistics::to_batch(std::slice::from_ref(&st)));
        no(statistics::to_batch(&[statistics::Row {
            stat: None,
            ..st.clone()
        }]));
        no(statistics::to_batch(&[statistics::Row {
            ts_init: 0,
            ..st.clone()
        }]));
        no(statistics::to_batch(&[statistics::Row {
            ts_event: 0,
            ..st
        }]));
        let n = news::Row {
            id: "n".into(),
            knowable_utc: 1,
            published_utc: 1,
            headline: "h".into(),
            ..Default::default()
        };
        ok(news::to_batch(std::slice::from_ref(&n)));
        no(news::to_batch(&[news::Row {
            published_utc: 0,
            ..n.clone()
        }]));
        no(news::to_batch(&[news::Row {
            knowable_utc: 0,
            ..n
        }]));
        no(depth::to_batch(&[depth::Row {
            symbol: "A".into(),
            ts_event: 1,
            ts_init: 0,
            ..Default::default()
        }]));
        no(status::to_batch(&[status::Row {
            symbol: "A".into(),
            ts_event: 0,
            ts_init: 1,
            ..Default::default()
        }]));
        no(imbalance::to_batch(&[imbalance::Row {
            ts_event: 1,
            ts_init: 1,
            ..Default::default()
        }]));
        no(screener::to_batch(&[screener::Row {
            symbol: "A".into(),
            ..Default::default()
        }]));
        no(search::to_batch(&[search::Row {
            symbol: "A".into(),
            ..Default::default()
        }]));
        no(details::to_batch(&[details::Row {
            symbol: "A".into(),
            ..Default::default()
        }]));
        let e = earnings::Row {
            symbol: "A".into(),
            knowable_utc: 1,
            ..Default::default()
        };
        ok(earnings::to_batch(std::slice::from_ref(&e)));
        no(earnings::to_batch(&[earnings::Row {
            knowable_utc: 0,
            ..e.clone()
        }]));
        no(earnings::to_batch(&[earnings::Row {
            symbol: String::new(),
            ..e
        }]));
    }

    /// Every numeric column of every core product: what it counts, or why it
    /// states no unit. A new column fails here until it is in one or the other.
    #[test]
    fn every_numeric_column_states_its_unit_or_why_it_has_none() {
        use crate::capabilities::{DataProduct, UNLISTED};
        use crate::read;
        const INSTANT: &str = "an instant";
        const ORDINAL: &str = "names a year, a quarter or a place in an order";
        const DELAY: &str = "seconds";
        const SIDE: &str = "a sign, 1 or -1";
        const BY_CLASS: &str = "shares, contracts or coins by the row's class, a currency pair's as its provider counts";
        const BY_ROW: &str = "the row's own `unit` or `stat` says";
        const MULTIPLIER: &str = "dollars per 1.0 of price per contract";
        const LADDER: &str = "prices inside a list, each rung's `from` and `increment`";
        const GREEK: &str =
            "price per day, per point of volatility or rate, or per price: no unit's word";
        const ISSUERS: &str = "the issuer's reporting currency, which the row does not name";
        const ROW_CURRENCY: &str = "in the row's own `currency`, not always the quote's";
        const RATIO_SIDE: &str = "one side of a ratio, nothing alone";
        const SECURITIES: &str = "shares, or a derivative's or a bond's own amount, by row";
        const NOT_A_FIGURE: &str = "a vendor's score, an id or a count of decimals";
        const FACT: &str = "a company's fact, no figure of its stock";
        let chain = [
            ("price", "strike bid ask mid last spot theo breakeven"),
            ("ratio", "iv bid_iv ask_iv delta std_dev"),
            (
                "ratio",
                "p_itm p_otm p_be p_itm_iv p_otm_iv p_be_iv p_be_short_iv",
            ),
            (
                "contracts",
                "volume open_interest bid_size ask_size last_size qty_step min_qty",
            ),
            (MULTIPLIER, "multiplier"),
            (GREEK, "gamma theta vega rho"),
            (LADDER, "ticks spread_ticks"),
        ];
        let with = |own: &[(&'static str, &'static str)]| [&chain[..], own].concat();
        let bars = vec![
            ("price", "open high low close vwap"),
            ("count", "trade_count"),
            (BY_CLASS, "volume up_volume down_volume"),
        ];
        /// A product, its schema, then columns under their unit or their reason.
        type Listed = (&'static str, SchemaRef, Vec<(&'static str, &'static str)>);
        let listed: Vec<Listed> = vec![
            ("bars", read::bars_schema(), bars.clone()),
            ("bars stream", read::bars_stream_schema(), bars),
            (
                "chains",
                read::chains_schema(),
                with(&[
                    ("price", "intrinsic time_value distance"),
                    ("percent", "to_breakeven_pct distance_pct spread_pct"),
                    (
                        "percent",
                        "bid_yield_pct ask_yield_pct bid_yield_ann_pct ask_yield_ann_pct",
                    ),
                    ("ratio", "iv_spread"),
                ]),
            ),
            (
                "legs",
                read::legs_schema(),
                with(&[("price", "net_bid net_ask net_mid"), ("contracts", "ratio")]),
            ),
            (
                "quotes",
                read::quotes_schema(),
                vec![
                    (
                        "price",
                        "bid ask last prev_close change session_close session_change",
                    ),
                    ("percent", "change_pct session_change_pct"),
                    (BY_CLASS, "bid_size ask_size volume"),
                    (INSTANT, "ts_init"),
                    (DELAY, "delay_s"),
                ],
            ),
            (
                "trades",
                read::trades_schema(),
                vec![
                    ("price", "price"),
                    (BY_CLASS, "size"),
                    (SIDE, "side"),
                    (INSTANT, "ts_event ts_init"),
                    (DELAY, "delay_s"),
                ],
            ),
            (
                "trades tape",
                read::trades_tape_schema(),
                vec![
                    ("price", "open high low close"),
                    ("count", "trades"),
                    (BY_CLASS, "volume buy_volume sell_volume"),
                    (INSTANT, "ts_init"),
                ],
            ),
            (
                "series",
                read::series_schema(),
                vec![("the row's `column` says", "value")],
            ),
            (
                "instrument",
                instrument::schema(),
                vec![
                    ("price", "tick_size strike"),
                    (LADDER, "tick_schedule"),
                    (MULTIPLIER, "multiplier"),
                    (BY_CLASS, "quantity_step min_quantity"),
                    (INSTANT, "knowable_utc last_trade_utc"),
                ],
            ),
            ("search", search::schema(), vec![(INSTANT, "knowable_utc")]),
            (
                "details",
                details::schema(),
                vec![
                    (
                        "price",
                        "strike eps_ttm high_52w low_52w dividend_per_share",
                    ),
                    ("usd", "market_cap"),
                    ("ratio", "pe pb beta"),
                    ("percent", "dividend_yield"),
                    ("shares", "shares_outstanding float avg_volume_30d"),
                    ("shares", "avg_volume_2w avg_volume_3m avg_volume_1y"),
                    (BY_CLASS, "avg_volume_10d"),
                    (FACT, "employees founded_year"),
                    (NOT_A_FIGURE, "price_decimals price_fraction"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "fundamentals",
                fundamentals::schema(),
                vec![
                    ("percent", "growth_pct"),
                    (BY_ROW, "value"),
                    (ORDINAL, "fiscal_year fiscal_quarter"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "news",
                news::schema(),
                vec![
                    ("count", "reactions"),
                    (NOT_A_FIGURE, "popularity"),
                    (INSTANT, "knowable_utc published_utc updated_utc"),
                ],
            ),
            (
                "corporate_actions",
                corporate_actions::schema(),
                vec![
                    (ROW_CURRENCY, "amount"),
                    (RATIO_SIDE, "ratio_from ratio_to"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "earnings",
                earnings::schema(),
                vec![
                    ("percent", "eps_surprise_pct revenue_surprise_pct"),
                    (ISSUERS, "eps_estimate eps_actual eps_surprise"),
                    (ISSUERS, "revenue_estimate revenue_actual revenue_surprise"),
                    (ORDINAL, "fiscal_year"),
                    (INSTANT, "knowable_utc call_utc"),
                ],
            ),
            (
                "filings",
                filings::schema(),
                vec![(INSTANT, "knowable_utc")],
            ),
            (
                "filing_sections",
                filing_sections::schema(),
                vec![(ORDINAL, "level"), (INSTANT, "knowable_utc")],
            ),
            (
                "insider_trades",
                insider_trades::schema(),
                vec![
                    ("price", "price"),
                    ("usd", "value"),
                    ("percent", "pct_holdings_change return_since"),
                    (SECURITIES, "shares owned_after"),
                    (ORDINAL, "line"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "holdings",
                holdings::schema(),
                vec![
                    ("usd", "value"),
                    ("percent", "change_pct pct_of_portfolio pct_of_shares_out"),
                    (SECURITIES, "shares change_shares"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "ownership_stakes",
                ownership_stakes::schema(),
                vec![
                    ("shares", "shares"),
                    ("percent", "pct_of_class"),
                    (ORDINAL, "amendment_number"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "executive_comp",
                executive_comp::schema(),
                vec![
                    (
                        "usd",
                        "salary bonus stock_awards option_awards non_equity other total",
                    ),
                    (ORDINAL, "year"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "political_trades",
                political_trades::schema(),
                vec![("usd", "amount_min amount_max"), (INSTANT, "knowable_utc")],
            ),
            (
                "estimates",
                estimates::schema(),
                vec![
                    ("count", "analysts"),
                    (BY_ROW, "low mean high"),
                    (ORDINAL, "fiscal_year fiscal_quarter"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "ratings",
                ratings::schema(),
                vec![
                    ("price", "target_from target_to price_then"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "transcripts",
                transcripts::schema(),
                vec![
                    (ORDINAL, "fiscal_year fiscal_quarter turn"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "economic",
                economic::schema(),
                vec![
                    (BY_ROW, "actual estimate prior prior_revised_from"),
                    (NOT_A_FIGURE, "release_id decimals"),
                    (INSTANT, "knowable_utc time_utc"),
                ],
            ),
            (
                "ipos",
                ipos::schema(),
                vec![
                    ("price", "price_low price_high offer_price"),
                    ("shares", "shares"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "screener",
                screener::schema(),
                vec![
                    ("price", "last change"),
                    ("percent", "change_pct"),
                    ("count", "trade_count"),
                    (BY_CLASS, "volume"),
                    (ORDINAL, "rank"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
            (
                "statistics",
                statistics::schema(),
                vec![
                    (BY_ROW, "price quantity"),
                    (INSTANT, "ts_event ts_init ts_ref"),
                    (DELAY, "delay_s"),
                ],
            ),
            (
                "imbalance",
                imbalance::schema(),
                vec![
                    ("price", "ref_price indicative_price auction_price"),
                    ("shares", "paired_qty imbalance_qty"),
                    (INSTANT, "ts_event ts_init"),
                ],
            ),
            (
                "status",
                status::schema(),
                vec![(INSTANT, "ts_event ts_init")],
            ),
            (
                "depth",
                depth::schema(),
                vec![
                    ("price", "price step"),
                    ("count", "count"),
                    (BY_CLASS, "size peak largest refilled"),
                    (ORDINAL, "level"),
                    (INSTANT, "ts_event ts_init oldest confirmed"),
                ],
            ),
            (
                "option_flow",
                option_flow::schema(),
                vec![
                    ("price", "strike price bid ask"),
                    ("contracts", "size"),
                    ("usd", "premium"),
                    (MULTIPLIER, "multiplier"),
                    (SIDE, "side"),
                    (INSTANT, "ts_event ts_init ts_utc"),
                ],
            ),
            (
                "index_daily",
                index_daily::schema(),
                vec![
                    ("price", "open high low close"),
                    (INSTANT, "ts_utc knowable_utc"),
                ],
            ),
            (
                "constituents",
                constituents::schema(),
                vec![
                    ("price", "last change"),
                    ("percent", "weight change_pct"),
                    (INSTANT, "knowable_utc"),
                ],
            ),
        ];
        const UNITS: [&str; 7] = [
            "price",
            "usd",
            "shares",
            "contracts",
            "ratio",
            "percent",
            "count",
        ];
        /// Whether a column holds numbers, alone or within a list.
        fn numbers(held: &DataType) -> bool {
            match held {
                DataType::List(item) => numbers(item.data_type()),
                DataType::Struct(fields) => fields.iter().any(|f| numbers(f.data_type())),
                held => held.is_numeric(),
            }
        }
        for (product, schema, says) in &listed {
            let mut want: Vec<(&str, Option<&str>)> = says
                .iter()
                .flat_map(|(said, columns)| {
                    let unit = UNITS.contains(said).then_some(*said);
                    columns.split(' ').map(move |column| (column, unit))
                })
                .collect();
            let mut states: Vec<(&str, Option<&str>)> = (schema.fields().iter())
                .map(|f| (f, f.metadata().get("unit").map(String::as_str)))
                .filter(|(f, unit)| numbers(f.data_type()) || unit.is_some())
                .map(|(f, unit)| (f.name().as_str(), unit))
                .collect();
            want.sort_unstable();
            states.sort_unstable();
            assert_eq!(
                states, want,
                "{product}: a stored sum is worked out by its columns' units, so moving one is breaking (docs/reference/compatibility.md)"
            );
        }
        for product in DataProduct::ALL.iter().chain(&UNLISTED) {
            assert!(
                listed.iter().any(|(name, ..)| *name == product.wire()),
                "{} lists no column",
                product.wire()
            );
        }
    }

    #[test]
    fn columns_are_pinned() {
        use DataType::{Boolean, Date32, Int64, Utf8};
        let l = |t| list_of(t);
        let cols = |schema: SchemaRef| -> Vec<(String, DataType)> {
            schema
                .fields()
                .iter()
                .map(|f| (f.name().clone(), f.data_type().clone()))
                .collect()
        };
        let pin = |schema: SchemaRef, want: Vec<(&str, DataType)>| {
            let want: Vec<(String, DataType)> =
                want.into_iter().map(|(n, t)| (n.to_string(), t)).collect();
            assert_eq!(cols(schema), want);
        };
        let rung = DataType::Struct(rung_fields());
        pin(
            instrument::schema(),
            vec![
                ("symbol", Utf8),
                ("item", Utf8),
                ("knowable_utc", Int64),
                ("class", Utf8),
                ("kind", Utf8),
                ("exchange", Utf8),
                ("currency", Utf8),
                ("tick_size", DEC),
                ("tick_schedule", l(rung)),
                ("multiplier", DEC),
                ("quantity_step", DEC),
                ("min_quantity", DEC),
                ("tradable", Boolean),
                ("shortable", Boolean),
                ("easy_to_borrow", Boolean),
                ("fractionable", Boolean),
                ("marginable", Boolean),
                ("halted", Boolean),
                ("listed_date", Date32),
                ("delisted_date", Date32),
                ("expiry_date", Date32),
                ("underlying", Utf8),
                ("strike", DEC),
                ("right", Utf8),
                ("first_notice_date", Date32),
                ("last_trade_utc", Int64),
                ("settlement", Utf8),
                ("style", Utf8),
                ("trades_as", Utf8),
                ("until", Date32),
            ],
        );
        pin(
            search::schema(),
            vec![
                ("symbol", Utf8),
                ("item", Utf8),
                ("knowable_utc", Int64),
                ("provider", Utf8),
                ("served_by", l(Utf8)),
                ("name", Utf8),
                ("class", Utf8),
                ("kind", Utf8),
                ("exchange", Utf8),
                ("mic", Utf8),
                ("active", Boolean),
                ("delisted", Boolean),
                ("underlying", Utf8),
                ("expiry_date", Date32),
            ],
        );
        let d = details::schema();
        assert_eq!(d.fields().len(), 54);
        assert_eq!(
            d.field_with_name("sources").unwrap().data_type(),
            &l(DataType::Struct(source_fields()))
        );
        assert_eq!(d.field_with_name("employees").unwrap().data_type(), &Int64);
        assert_eq!(d.field_with_name("pe").unwrap().data_type(), &DEC);
        assert_eq!(
            d.field_with_name("ex_dividend_date").unwrap().data_type(),
            &Date32
        );
        pin(
            fundamentals::schema(),
            vec![
                ("symbol", Utf8),
                ("item", Utf8),
                ("knowable_utc", Int64),
                ("kind", Utf8),
                ("period", Utf8),
                ("period_end_date", Date32),
                ("fiscal_year", Int64),
                ("fiscal_quarter", Int64),
                ("line", Utf8),
                ("value", DEC),
                ("unit", Utf8),
                ("growth_pct", DEC),
                ("accession", Utf8),
                ("restated", Boolean),
                ("provider", Utf8),
            ],
        );
        pin(
            news::schema(),
            vec![
                ("id", Utf8),
                ("symbols", l(Utf8)),
                ("knowable_utc", Int64),
                ("published_utc", Int64),
                ("updated_utc", Int64),
                ("headline", Utf8),
                ("summary", Utf8),
                ("body", Utf8),
                ("url", Utf8),
                ("author", Utf8),
                ("source", Utf8),
                ("image_url", Utf8),
                ("provider", Utf8),
                ("category", Utf8),
                ("kind", Utf8),
                ("popularity", crate::read::DEC),
                ("reactions", Int64),
            ],
        );
        pin(
            filings::schema(),
            vec![
                ("accession", Utf8),
                ("cik", Utf8),
                ("company", Utf8),
                ("symbols", l(Utf8)),
                ("knowable_utc", Int64),
                ("filed", Date32),
                ("period", Date32),
                ("form", Utf8),
                ("title", Utf8),
                ("items", l(Utf8)),
                ("flags", l(Utf8)),
                ("url", Utf8),
                ("event_kind", Utf8),
                ("event_title", Utf8),
                ("event_id", Utf8),
                ("snippet_before", Utf8),
                ("snippet_hit", Utf8),
                ("snippet_after", Utf8),
            ],
        );
        pin(
            corporate_actions::schema(),
            vec![
                ("id", Utf8),
                ("symbol", Utf8),
                ("item", Utf8),
                ("knowable_utc", Int64),
                ("caev", Utf8),
                ("announce_date", Date32),
                ("ex_date", Date32),
                ("record_date", Date32),
                ("pay_date", Date32),
                ("effective_date", Date32),
                ("amount", DEC),
                ("currency", Utf8),
                ("ratio_from", DEC),
                ("ratio_to", DEC),
                ("new_symbol", Utf8),
                ("provider", Utf8),
                ("name", Utf8),
                ("primary", Boolean),
            ],
        );
        pin(
            screener::schema(),
            vec![
                ("rank", Int64),
                ("symbol", Utf8),
                ("item", Utf8),
                ("knowable_utc", Int64),
                ("name", Utf8),
                ("last", DEC),
                ("change", DEC),
                ("change_pct", DEC),
                ("volume", DEC),
                ("list", Utf8),
                ("trade_count", DEC),
            ],
        );
        pin(
            statistics::schema(),
            vec![
                ("symbol", Utf8),
                ("ts_event", Int64),
                ("ts_init", Int64),
                ("ts_ref", Int64),
                ("stat", Utf8),
                ("price", DEC),
                ("quantity", DEC),
                ("update_action", Utf8),
                ("computed", l(Utf8)),
                ("provider", Utf8),
                ("delayed", Boolean),
                ("delay_s", Int64),
            ],
        );
        pin(
            imbalance::schema(),
            vec![
                ("symbol", Utf8),
                ("ts_event", Int64),
                ("ts_init", Int64),
                ("ref_price", DEC),
                ("indicative_price", DEC),
                ("auction_price", DEC),
                ("paired_qty", DEC),
                ("imbalance_qty", DEC),
                ("side", Utf8),
                ("auction", Utf8),
            ],
        );
        pin(
            status::schema(),
            vec![
                ("symbol", Utf8),
                ("ts_event", Int64),
                ("ts_init", Int64),
                ("action", Utf8),
                ("reason", Utf8),
                ("trading_event", Utf8),
                ("is_trading", Boolean),
                ("is_quoting", Boolean),
                ("is_short_restricted", Boolean),
            ],
        );
        pin(
            depth::schema(),
            vec![
                ("symbol", Utf8),
                ("ts_event", Int64),
                ("ts_init", Int64),
                ("side", Utf8),
                ("level", Int64),
                ("price", DEC),
                ("size", DEC),
                ("count", Int64),
                ("peak", DEC),
                ("step", DEC),
                ("suspect", Boolean),
                ("largest", DEC),
                ("oldest", Int64),
                ("refilled", DEC),
                ("confirmed", Int64),
                ("feed", Utf8),
                ("venues", Utf8),
                ("missing", Utf8),
            ],
        );
        pin(
            option_flow::schema(),
            vec![
                ("symbol", Utf8),
                ("contract", Utf8),
                ("ts_event", Int64),
                ("ts_init", Int64),
                ("ts_utc", Int64),
                ("call", Boolean),
                ("expiry", Date32),
                ("strike", DEC),
                ("price", DEC),
                ("size", DEC),
                ("bid", DEC),
                ("ask", DEC),
                ("side", Int64),
                ("side_by", Utf8),
                ("multiplier", DEC),
                ("premium", DEC),
                ("exchange", Utf8),
                ("conditions", l(Utf8)),
                ("delayed", Boolean),
            ],
        );
        pin(
            constituents::schema(),
            vec![
                ("symbol", Utf8),
                ("name", Utf8),
                ("sector", Utf8),
                ("industry", Utf8),
                ("weight", DEC),
                ("last", DEC),
                ("change", DEC),
                ("change_pct", DEC),
                ("delayed", Boolean),
                ("knowable_utc", Int64),
                ("sources", l(DataType::Struct(source_fields()))),
            ],
        );
    }

    #[test]
    fn constituents_keep_their_nulls() {
        let b = constituents::to_batch(&[
            constituents::Row {
                symbol: "BRK.B".into(),
                knowable_utc: 10,
                weight: Some(dec("1.7")),
                change_pct: Some(dec("-0.5")),
                ..Default::default()
            },
            constituents::Row {
                symbol: "AAPL".into(),
                knowable_utc: 10,
                ..Default::default()
            },
        ])
        .unwrap();
        round_trip(&b, &constituents::schema(), 2);
        assert!(b.column_by_name("last").unwrap().is_null(0));
        assert!(constituents::to_batch(&[constituents::Row::default()]).is_err());
    }

    #[test]
    fn words_round_trip() {
        for c in Caev::ALL {
            assert_eq!(Caev::of_word(c.word()), Some(*c));
        }
        for s in Stat::ALL {
            assert_eq!(Stat::of_word(s.word()), Some(*s));
        }
        for l in Line::ALL {
            assert_eq!(Line::of_word(l.word()), Some(*l));
        }
        assert_eq!((Caev::ALL.len(), Stat::ALL.len()), (13, 45));
        assert_eq!(Line::of_word("nonsense"), None);
    }

    #[test]
    fn a_line_has_one_unit() {
        assert_eq!(Line::Revenue.unit(), Unit::USD);
        assert_eq!(Line::Capex.unit(), Unit::USD);
        assert_eq!(Line::TreasuryStock.unit(), Unit::USD);
        assert_eq!(Line::Pe.unit(), Unit::Ratio);
        assert_eq!(Line::Float.unit(), Unit::Shares);
        assert_eq!(Line::NetMargin.unit(), Unit::Percent);
        let jpy = Currency::of_code("JPY").unwrap();
        assert_eq!(Line::Revenue.unit_in(jpy).word(), "jpy");
        assert_eq!(Line::Pe.unit_in(jpy), Unit::Ratio);
    }

    #[test]
    fn a_unit_word_round_trips_a_currency() {
        for word in [
            "usd", "jpy", "eur", "chf", "shares", "ratio", "percent", "count",
        ] {
            assert_eq!(
                Unit::of_word(word).map(|u| u.word().to_string()),
                Some(word.into())
            );
        }
        assert_eq!(Unit::of_word("usd"), Some(Unit::USD));
        assert_eq!(
            Unit::of_word("JPY").map(|u| u.word().to_string()),
            Some("jpy".into())
        );
        assert_eq!((Unit::of_word("us"), Unit::of_word("u5d")), (None, None));
    }

    #[test]
    fn knowable_prefers_stated_then_date_end_in_new_york_then_first_seen() {
        let utc = |y, m, d, h| {
            chrono::Utc
                .with_ymd_and_hms(y, m, d, h, 0, 0)
                .unwrap()
                .timestamp()
        };
        assert_eq!(knowable(Some(7), Some(ymd(2026, 1, 5)), 99), 7);
        // Winter (EST, UTC-5): the date ends at 05:00 UTC the next day.
        assert_eq!(
            knowable(None, Some(ymd(2026, 1, 5)), 99),
            utc(2026, 1, 6, 5)
        );
        // Summer (EDT, UTC-4).
        assert_eq!(
            knowable(None, Some(ymd(2026, 7, 5)), 99),
            utc(2026, 7, 6, 4)
        );
        // Spring-forward day (2026-03-08) is 23 hours; its end is 04:00 UTC (EDT).
        assert_eq!(
            knowable(None, Some(ymd(2026, 3, 8)), 99),
            utc(2026, 3, 9, 4)
        );
        // Fall-back day (2026-11-01): its end is 05:00 UTC (EST).
        assert_eq!(
            knowable(None, Some(ymd(2026, 11, 1)), 99),
            utc(2026, 11, 2, 5)
        );
        assert_eq!(knowable(None, None, 99), 99);
    }
}
