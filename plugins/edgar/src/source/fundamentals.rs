//! SEC EDGAR's `fundamentals` statements, keyless, off each filing's
//! statements as edgartools standardizes them ([`crate::Edgar::statements`]):
//! income, balance and cash flow in the lines and quarter semantics Massive's
//! rows carry (a discrete quarter or a year, a cost and a capex negative),
//! every filed vintage of a period knowable at its filing's acceptance and
//! naming its accession. A 10-Q states year-to-dates and no filing a fourth
//! quarter, so a quarter is the 3-month value where one is filed, else the
//! difference of two year-to-dates of one start (`plugins/edgar/README.md`); a
//! tie serves the agreed or preferred value (`prefer`), a line the filing
//! leaves unstated its own lines' sum (`DERIVED`). A
//! `ratios` ask reads all three statements and the cover's share count, the
//! kernel computing the ratios off them ([`crate::hub::derived::ratios`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{Filing, Who};
use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{self, FundamentalKind, Line, Period, knowable};
use taji_plugin::vendor::brokerage::traits::Raw;

use super::Edgar;
use super::filings::{indexed, knowable_at};
use super::raw::{FUNDAMENTALS_FORMAT, Need, Pages, Step, failed, fetch_page};
use taji_plugin::Cx;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;
use taji_plugin::vendor::read::PERIODS_FROM;

/// The `fundamentals` kinds this source serves.
pub(crate) const KINDS: &[FundamentalKind] = &[
    FundamentalKind::Income,
    FundamentalKind::Balance,
    FundamentalKind::CashFlow,
    FundamentalKind::Ratios,
];

/// edgartools' standard ids to Taji's lines, per statement: the first id a
/// filing's statement holds answers the line there; a line of two entries is
/// their sum, either alone where one is filed (AAPL files commercial paper
/// and current term debt apart). A [`concept`] id answers with that filed
/// concept's rows whatever edgartools maps them to, and they answer no
/// standard's line: `us-gaap_CommonStockValue` and JPM's preferred stock have no
/// standard, and the working-capital entries name filed concepts because those
/// standards mix parts. `UNREAD` suppresses concepts whose `6.5.0` standard
/// maps to a different line.
const LINES: &[(FundamentalKind, &[&str], Line)] = {
    use FundamentalKind::{Balance, CashFlow, Income};
    &[
        (Income, &["Revenue"], Line::Revenue),
        (Income, &["CostOfGoodsAndServicesSold"], Line::CostOfRevenue),
        (Income, &["GrossProfit"], Line::GrossProfit),
        (
            Income,
            &["TotalOperatingExpenses"],
            Line::TotalOperatingExpenses,
        ),
        (Income, &["OperatingIncomeLoss"], Line::OperatingIncome),
        (Income, &["PretaxIncomeLoss"], Line::IncomeBeforeIncomeTaxes),
        (
            Income,
            &["EquityMethodInvestmentIncome"],
            Line::EquityInAffiliates,
        ),
        (Income, &["IncomeTaxes"], Line::IncomeTaxes),
        (
            Income,
            &["MinorityInterestIncomeExpense"],
            Line::NoncontrollingInterest,
        ),
        (
            Income,
            &["DiscontinuedOperationsIncome"],
            Line::DiscontinuedOperations,
        ),
        (Income, &["ProfitLoss", "NetIncome"], Line::NetIncome),
        (
            Income,
            &["NetIncomeToCommonShareholders", "NetIncome"],
            Line::NetIncomeCommon,
        ),
        (
            Income,
            &["PreferredDividendExpense"],
            Line::PreferredDividends,
        ),
        // edgartools' stitcher holds the two equivalent.
        (
            Balance,
            &["CashAndMarketableSecurities", "CashAndCashEquivalents"],
            Line::CashAndEquivalents,
        ),
        (Balance, &["CurrentAssetsTotal"], Line::TotalCurrentAssets),
        (Balance, &["Assets"], Line::TotalAssets),
        (
            Balance,
            &["CurrentLiabilitiesTotal"],
            Line::TotalCurrentLiabilities,
        ),
        (Balance, &["ShortTermDebt"], Line::DebtCurrent),
        (
            Balance,
            &["CurrentPortionOfLongTermDebt"],
            Line::DebtCurrent,
        ),
        (Balance, &["LongTermDebt"], Line::LongTermDebt),
        (Balance, &["Liabilities"], Line::TotalLiabilities),
        (
            Balance,
            &[
                "AllEquityBalanceIncludingMinorityInterest",
                "AllEquityBalance",
            ],
            Line::TotalEquity,
        ),
        (
            Balance,
            &["LiabilitiesAndEquity"],
            Line::TotalLiabilitiesAndEquity,
        ),
        (
            Balance,
            &["ShortTermInvestments"],
            Line::ShortTermInvestments,
        ),
        (Balance, &["TradeReceivables"], Line::AccountsReceivable),
        (Balance, &["Inventories"], Line::Inventories),
        (
            Balance,
            &["OtherNonOperatingCurrentAssets"],
            Line::OtherCurrentAssets,
        ),
        (
            Balance,
            &["NonCurrentAssetsTotal"],
            Line::TotalNonCurrentAssets,
        ),
        (Balance, &["LongtermInvestments"], Line::LongTermInvestments),
        (
            Balance,
            &["PlantPropertyEquipmentNet"],
            Line::PropertyPlantEquipmentNet,
        ),
        (
            Balance,
            &["DeferredTaxNoncurrentAssets"],
            Line::DeferredTaxAssets,
        ),
        (Balance, &["Goodwill"], Line::Goodwill),
        (Balance, &["IntangibleAssets"], Line::IntangibleAssetsNet),
        (
            Balance,
            &["OtherNonOperatingNonCurrentAssets"],
            Line::OtherNonCurrentAssets,
        ),
        (
            Balance,
            &["CurrentPortionOfLongTermDebt"],
            Line::CurrentPortionOfLongTermDebt,
        ),
        (Balance, &["ShortTermDebt"], Line::ShortTermBorrowings),
        (Balance, &["TradePayables"], Line::AccountsPayable),
        (Balance, &["AccruedIncomeTaxes"], Line::IncomeTaxPayable),
        (Balance, &["AccruedCompensation"], Line::AccruedPayroll),
        (
            Balance,
            &["DeferredRevenueCurrent"],
            Line::DeferredRevenueCurrent,
        ),
        (
            Balance,
            &["OtherNonOperatingCurrentLiabilities"],
            Line::OtherCurrentLiabilities,
        ),
        (
            Balance,
            &["NonCurrentLiabilitiesTotal"],
            Line::TotalNonCurrentLiabilities,
        ),
        (
            Balance,
            &["OperatingLeaseNonCurrentDebtEquivalent"],
            Line::OperatingLeaseLiabilities,
        ),
        (
            Balance,
            &["DeferredTaxNonCurrentLiabilities"],
            Line::DeferredTaxLiabilities,
        ),
        (
            Balance,
            &["OtherNonOperatingNonCurrentLiabilities"],
            Line::OtherNonCurrentLiabilities,
        ),
        (Balance, &["AllEquityBalance"], Line::ShareholdersEquity),
        (Balance, &["RetainedEarnings"], Line::RetainedEarnings),
        (
            Balance,
            &["us-gaap_CommonStockValue", "CommonEquity"],
            Line::CommonStock,
        ),
        (
            Balance,
            &["AdditionalPaidInCapital"],
            Line::AdditionalPaidInCapital,
        ),
        (Balance, &["TreasuryShares"], Line::TreasuryStock),
        (
            Balance,
            &["AccumulatedOtherComprehensiveIncome"],
            Line::AccumulatedOtherComprehensiveIncome,
        ),
        (
            Balance,
            &[
                "PreferredStock",
                "us-gaap_PreferredStockIncludingAdditionalPaidInCapitalNetOfDiscount",
            ],
            Line::PreferredStock,
        ),
        (
            Balance,
            &["MinorityInterestBalance"],
            Line::MinorityInterest,
        ),
        (
            CashFlow,
            &["NetCashFromOperatingActivities"],
            Line::OperatingCashFlow,
        ),
        (
            CashFlow,
            &["NetCashFromInvestingActivities"],
            Line::InvestingCashFlow,
        ),
        (
            CashFlow,
            &["NetCashFromFinancingActivities"],
            Line::FinancingCashFlow,
        ),
        (CashFlow, &["CapitalExpenses"], Line::Capex),
        (
            CashFlow,
            &["ProfitLoss", "NetIncome"],
            Line::CashFlowNetIncome,
        ),
        (
            CashFlow,
            &["DepreciationExpense"],
            Line::DepreciationAndAmortization,
        ),
        (
            CashFlow,
            &["ChangeInAccruedLiabilities"],
            Line::ChangeInAccruedExpenses,
        ),
        (
            CashFlow,
            &[
                "us-gaap_IncreaseDecreaseInAccountsReceivable",
                "us-gaap_IncreaseDecreaseInAccountsAndOtherReceivables",
                "us-gaap_IncreaseDecreaseInAccountsAndNotesReceivable",
            ],
            Line::ChangeInAccountsReceivable,
        ),
        (
            CashFlow,
            &[
                "us-gaap_IncreaseDecreaseInInventories",
                "us-gaap_IncreaseDecreaseInRetailRelatedInventories",
            ],
            Line::ChangeInInventories,
        ),
        (
            CashFlow,
            &["us-gaap_IncreaseDecreaseInAccountsPayable"],
            Line::ChangeInAccountsPayable,
        ),
        (
            CashFlow,
            &["ProceedsFromSaleOfPPE"],
            Line::SaleOfFixedAssets,
        ),
        (CashFlow, &["AcquisitionsNet"], Line::PurchaseOfBusiness),
        (CashFlow, &["StockIssuanceProceeds"], Line::SaleOfStock),
        (
            CashFlow,
            &["EquityExpenseIncome(BuybackIssued)"],
            Line::RepurchaseOfStock,
        ),
    ]
};

/// Filed concepts whose `edgartools` `6.5.0` standard names a different
/// financial line; chained into `claimed` so they answer no line.
const UNREAD: &[&str] = &[
    "us-gaap_CashAcquiredFromAcquisition",
    "us-gaap_ProceedsFromPaymentsToMinorityShareholders",
    "us-gaap_AccountsPayableAndAccruedLiabilitiesCurrentAndNoncurrent",
];

/// The concepts that serve a line whose top-confidence rows tie on unequal
/// values, first listed first; none listed, none served. Revenue is
/// `Revenues`, the total with membership and other income (WMT files it beside
/// net sales).
fn prefer(line: Line) -> &'static [&'static str] {
    match line {
        Line::Revenue => &[
            "us-gaap_Revenues",
            "us-gaap_RevenueFromContractWithCustomerExcludingAssessedTax",
        ],
        _ => &[],
    }
}

/// Whether a [`LINES`] id is a filed concept rather than a standard id.
fn concept(id: &str) -> bool {
    id.starts_with("us-gaap_")
}

/// Temporary (mezzanine) equity, neither a liability nor equity: read only to
/// leave it out of a derived total liabilities, never served (WMT's
/// redeemable noncontrolling interest).
const TEMPORARY_EQUITY: (FundamentalKind, &[&str], &str) = (
    FundamentalKind::Balance,
    &["TemporaryAndMezzanineFinancing"],
    "temporary_equity",
);

/// A line and its statement, the signed words it sums, and the lines whose
/// presence blocks it.
type Derivation = (
    (FundamentalKind, Line),
    &'static [(&'static str, i32)],
    &'static [Line],
);

/// A line a filing leaves unstated is its own other lines' sum, signs as
/// listed, in each period where all of them are stated and none of `lacks`:
/// operating expenses are what sits between revenue less cost and operating
/// income (the filing has no total: COST, WMT); pretax income is net income
/// and the tax, unless a discontinued operation, equity-method income or a
/// noncontrolling interest sits below the tax (COST files its pretax row as
/// its parent's income); total liabilities, beside temporary equity, are the
/// total of liabilities and equity less both (WMT; without it
/// `hub::derived::fallbacks`). Other income is always pretax less operating
/// income ("Non-operating income, total"), whatever other-income
/// row the filing states (WMT's is one part of it). In order: a later line
/// may sum an earlier one.
const DERIVED: &[Derivation] = {
    use FundamentalKind::{Balance, Income};
    use Line::{
        CostOfRevenue, DiscontinuedOperations, EquityInAffiliates, IncomeBeforeIncomeTaxes,
        IncomeTaxes, NetIncome, NoncontrollingInterest, OperatingIncome, Revenue, TotalEquity,
        TotalLiabilities, TotalLiabilitiesAndEquity, TotalOperatingExpenses,
        TotalOtherIncomeExpense,
    };
    &[
        (
            (Income, TotalOperatingExpenses),
            &[
                (Revenue.word(), 1),
                (CostOfRevenue.word(), -1),
                (OperatingIncome.word(), -1),
            ],
            &[],
        ),
        (
            (Income, IncomeBeforeIncomeTaxes),
            &[(NetIncome.word(), 1), (IncomeTaxes.word(), 1)],
            &[
                DiscontinuedOperations,
                EquityInAffiliates,
                NoncontrollingInterest,
            ],
        ),
        (
            (Income, TotalOtherIncomeExpense),
            &[
                (IncomeBeforeIncomeTaxes.word(), 1),
                (OperatingIncome.word(), -1),
            ],
            &[],
        ),
        (
            (Balance, TotalLiabilities),
            &[
                (TotalLiabilitiesAndEquity.word(), 1),
                (TotalEquity.word(), -1),
                (TEMPORARY_EQUITY.2, -1),
            ],
            &[],
        ),
    ]
};

/// The cover's statement word in a body: its share count, the one `ratios`
/// line only EDGAR states.
const COVER: &str = "cover";

/// The filings whose statements are read, and how far back before the read's
/// instant: ten years of annual reports, three of quarterly ones.
const DEPTH: &[(&str, i64)] = &[("10-K", 10), ("10-K/A", 10), ("10-Q", 3), ("10-Q/A", 3)];

const YEAR_SECS: i64 = 31_557_600;

/// A duration's bucket by days: a quarter, a six-month or nine-month
/// year-to-date, or a year. Any other is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span3 {
    Quarter,
    Ytd6,
    Ytd9,
    Annual,
}

fn bucket(days: i64) -> Option<Span3> {
    match days {
        70..=120 => Some(Span3::Quarter),
        140..=229 => Some(Span3::Ytd6),
        230..=329 => Some(Span3::Ytd9),
        330..=420 => Some(Span3::Annual),
        _ => None,
    }
}

/// The statements `kind`'s rows come from: a `ratios` ask's every one and the
/// cover.
fn statements_of(kind: FundamentalKind) -> Vec<&'static str> {
    use FundamentalKind::{Balance, CashFlow, Income, Ratios};
    match kind {
        Ratios => vec![Income.word(), Balance.word(), CashFlow.word(), COVER],
        kind => vec![kind.word()],
    }
}

/// `symbol`'s statements as the store keeps them raw ([`Pages`]): its
/// index, then the statements of each filing [`assemble`] lacks. A filing's
/// statements never change, so the ones any stored answer of the symbol holds
/// (whatever its kind or periods) are kept and only the others parsed; one
/// that fails is left out, for the next read to retry.
pub(super) async fn raw(
    source: &Edgar,
    cx: &Cx,
    ask: &Unit,
    symbol: &str,
) -> Result<Raw, VendorError> {
    let kind = taji_plugin::vendor::read::kind(ask)?;
    if !KINDS.contains(&kind) {
        return Err(no_source(kind));
    }
    let now = taji_plugin::clock::now().as_second();
    let at = ask.to.map_or(now, |to| to.min(now));
    let mut pages = Pages::new(now);
    indexed(
        source,
        cx,
        &mut pages,
        &Who::Symbol(symbol.to_string()),
        Some(at),
    )
    .await?;
    let held: HashMap<String, Value> = cx
        .newest_each(ask)
        .into_iter()
        .filter_map(|body| body["filings"].as_array().cloned())
        .flatten()
        .filter_map(|f| Some((f["accession"].as_str()?.to_string(), f)))
        .collect();
    let mut failures = Vec::new();
    while let Step::Need(need) = assemble(&pages, ask, symbol)? {
        let Need::Statements(accession) = &*need else {
            return Err(VendorError::Vendor(
                "edgar: fundamentals needs statements".into(),
            ));
        };
        if let Some(body) = held.get(accession) {
            pages.held(accession, body)?;
            continue;
        }
        match fetch_page(source, cx, &mut pages, &need).await {
            Ok(()) => {}
            Err(e @ VendorError::RateLimited { .. }) => return Err(e),
            Err(e) => {
                failures.push(format!("{accession} ({e})"));
                pages.failed(accession)?;
            }
        }
    }
    if !failures.is_empty() {
        log::warn!(
            "edgar: {symbol} statements not read: {}",
            failures.join(", ")
        );
    }
    pages.narrow(|all| reports(all, ask, at))?;
    Ok(pages.into_raw(FUNDAMENTALS_FORMAT))
}

fn no_source(kind: FundamentalKind) -> VendorError {
    VendorError::NoSource(format!("edgar serves no {} fundamentals", kind.word()))
}

/// `symbol`'s statements: `{symbol, kind, filings: [{accession, form,
/// filed, accepted_et, items}]}`, one per 10-K and 10-Q in [`DEPTH`] before
/// the read's instant (an earnings join's, [`PERIODS_FROM`] its quarters'
/// alone: [`states_from`]), every CIK of its history, each with all three
/// statements whatever the kind (a balance sheet's instants are placed by the
/// other statements' years).
pub(super) fn assemble(pages: &Pages, ask: &Unit, symbol: &str) -> Result<Step, VendorError> {
    let kind = taji_plugin::vendor::read::kind(ask)?;
    if !KINDS.contains(&kind) {
        return Err(no_source(kind));
    }
    let none = |why: &str| VendorError::NoSource(format!("edgar: {why} for {symbol}"));
    let at = ask.to.map_or(pages.at(), |to| to.min(pages.at()));
    let wanted = reports(pages.filings()?, ask, at);
    if wanted.is_empty() {
        return Err(none("no 10-K or 10-Q"));
    }
    let mut filings = Vec::new();
    for f in &wanted {
        let Some(page) = pages.item(&f.accession) else {
            return Ok(Step::Need(Box::new(Need::Statements(f.accession.clone()))));
        };
        if failed(page) {
            continue;
        }
        filings.push(
            json!({ "accession": f.accession, "form": f.form, "filed": f.filed,
            "accepted_et": page["accepted_et"], "items": page["items"] }),
        );
    }
    if filings
        .iter()
        .all(|f| f["items"].as_array().is_none_or(Vec::is_empty))
    {
        return Err(none("no USD statements"));
    }
    Ok(Step::Done(
        json!({ "symbol": symbol, "kind": kind.word(), "filings": filings }),
    ))
}

/// The reports of `all` that `ask` reads at `at`.
fn reports(all: Vec<Filing>, ask: &Unit, at: i64) -> Vec<Filing> {
    let from = ask.words.get(PERIODS_FROM).and_then(|d| date(&json!(d)));
    all.into_iter()
        .filter(|f| in_depth(f, at) && states_from(f, from))
        .collect()
}

/// Whether `filing` is a report [`DEPTH`] reads at `at`.
fn in_depth(filing: &Filing, at: i64) -> bool {
    let known = knowable_at(filing);
    DEPTH
        .iter()
        .any(|(form, years)| filing.form == *form && known <= at && known > at - years * YEAR_SECS)
}

/// How far before an ask's [`PERIODS_FROM`] its reports reach: to the one
/// before its first period, whose nine months a fourth quarter takes (COST's
/// is 16 weeks) and whose year places a first.
const BEFORE_DAYS: u64 = 120;

/// Whether `filing` is read for periods ending from `from`: its period of
/// report no more than [`BEFORE_DAYS`] before it, or unknown.
fn states_from(filing: &Filing, from: Option<NaiveDate>) -> bool {
    let period = filing.period.as_ref().and_then(|p| date(&json!(p)));
    from.zip(period)
        .is_none_or(|(from, period)| period + chrono::Days::new(BEFORE_DAYS) >= from)
}

pub(super) fn date(v: &Value) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(v.as_str()?, "%Y-%m-%d").ok()
}

/// A period: its `start` (none for an instant) and `end`.
type Key = (Option<NaiveDate>, NaiveDate);

/// An edgartools period key, `duration_<start>_<end>` or `instant_<date>`.
fn period(key: &str) -> Option<Key> {
    let day = |d: &str| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok();
    if let Some(at) = key.strip_prefix("instant_") {
        return Some((None, day(at)?));
    }
    let (start, end) = key.strip_prefix("duration_")?.split_once('_')?;
    Some((Some(day(start)?), day(end)?))
}

/// One candidate per row: edgartools' confidence in its mapping (none ranks
/// below any number), its value and its concept. One serves; of several, the
/// most confident. Tied at the top: the value all the tied rows state, else
/// the one of the tied rows whose concept `prefer` lists first, else none
/// (null over confident-wrong).
fn pick(candidates: &[Candidate], prefer: &[&str]) -> Option<Decimal> {
    let rank = |c: Option<f64>| c.unwrap_or(f64::NEG_INFINITY);
    let top = candidates
        .iter()
        .map(|c| rank(c.0))
        .fold(f64::NEG_INFINITY, f64::max);
    let tied: Vec<&Candidate> = candidates.iter().filter(|c| rank(c.0) == top).collect();
    let agreed = |rows: &[&Candidate]| {
        let first = rows.first()?.1;
        rows.iter().all(|c| c.1 == first).then_some(first)
    };
    agreed(&tied).or_else(|| {
        let at = |concept: &str| prefer.iter().position(|p| *p == concept);
        let first = tied.iter().filter_map(|c| at(c.2)).min()?;
        let chosen: Vec<_> = tied
            .iter()
            .copied()
            .filter(|c| at(c.2) == Some(first))
            .collect();
        agreed(&chosen)
    })
}

type Candidate<'a> = (Option<f64>, Decimal, &'a str);

/// One filing's rows by statement and [`LINES`] id: each under its filed
/// concept, and under its standard unless its concept is `claimed` (a row of a
/// claimed concept answers only the entry naming it). Built once per filing,
/// as the entries are many.
type Rows<'a> = HashMap<(&'a str, &'a str), Vec<&'a Value>>;

fn rows_of<'a>(items: &'a [Value], claimed: &BTreeSet<&str>) -> Rows<'a> {
    let mut by: Rows = HashMap::new();
    for item in items {
        let (Some(statement), Some(filed)) = (item["statement"].as_str(), item["concept"].as_str())
        else {
            continue;
        };
        by.entry((statement, filed)).or_default().push(item);
        if let Some(standard) = item["standard"]
            .as_str()
            .filter(|_| !claimed.contains(filed))
        {
            by.entry((statement, standard)).or_default().push(item);
        }
    }
    by
}

/// One filing's value of one entry's line per period, `None` where its rows
/// tie past `prefer`, the tie logged once with its concepts.
fn entry_values(
    rows: &Rows,
    (kind, ids): (FundamentalKind, &[&str]),
    prefer: &[&str],
    accession: &str,
) -> BTreeMap<Key, Option<Decimal>> {
    let Some((id, items)) = ids
        .iter()
        .find_map(|id| Some((*id, rows.get(&(kind.word(), *id))?)))
    else {
        return BTreeMap::new();
    };
    let mut by: BTreeMap<Key, Vec<Candidate>> = BTreeMap::new();
    for item in items {
        let concept = item["concept"].as_str().unwrap_or_default();
        for (key, value) in item["values"].as_object().into_iter().flatten() {
            if let (Some(key), Some(value)) =
                (period(key), value.as_str().and_then(|v| v.parse().ok()))
            {
                by.entry(key)
                    .or_default()
                    .push((item["confidence"].as_f64(), value, concept));
            }
        }
    }
    let mut tied: BTreeSet<&str> = BTreeSet::new();
    let picked = by
        .into_iter()
        .map(|(key, held)| {
            let value = pick(&held, prefer);
            if value.is_none() {
                tied.extend(held.iter().map(|(.., concept)| *concept));
            }
            (key, value)
        })
        .collect();
    if !tied.is_empty() {
        log::info!("edgar: {accession} {id} tied, served none: {tied:?}");
    }
    picked
}

/// One period's values over time, ascending, a repeat of the value before
/// left out: each known from its instant (UTC seconds) and naming the filing
/// that stated it.
type Vintages = Vec<(i64, Decimal, String)>;

/// One period of one line: its vintages and its fiscal quarter, counted as
/// `fiscal_year * 4 + quarter` (a year is its fourth).
struct Series {
    vintages: Vintages,
    quarters: Option<i64>,
}

/// A fiscal quarter's days, for placing a period by whole quarters.
const QUARTER_DAYS: f64 = 91.3125;

/// The quarter count of a period ending `end`, placed by whole quarters from
/// the nearest fiscal year end of `years`, a fiscal year named by the year it
/// ends in (as Yahoo's rows are).
fn quarters(years: &BTreeSet<NaiveDate>, end: NaiveDate) -> Option<i64> {
    let year = years.iter().min_by_key(|y| (end - **y).num_days().abs())?;
    #[allow(clippy::cast_possible_truncation)]
    let gap = (((end - *year).num_days() as f64) / QUARTER_DAYS).round() as i64;
    Some(i64::from(year.year()) * 4 + 4 + gap)
}

/// `parts` summed (each with its sign) from the instant all are known, a
/// vintage at each instant any of them changes the total, naming the filing
/// of the part that changed.
fn combine(parts: &[(&Series, i32)]) -> Vintages {
    let Some(from) = parts
        .iter()
        .filter_map(|(s, _)| s.vintages.first())
        .map(|v| v.0)
        .max()
    else {
        return Vec::new();
    };
    let at = |s: &Series, t: i64| {
        s.vintages
            .iter()
            .rev()
            .find(|(known, ..)| *known <= t)
            .map(|v| v.1)
    };
    let instants: BTreeSet<i64> = parts
        .iter()
        .flat_map(|(s, _)| s.vintages.iter().map(|v| v.0))
        .filter(|t| *t >= from)
        .collect();
    let mut out: Vintages = Vec::new();
    for t in instants {
        let total: Option<Decimal> = parts
            .iter()
            .map(|(s, sign)| at(s, t).map(|v| v * Decimal::from(*sign)))
            .sum();
        let accession = parts
            .iter()
            .find_map(|(s, _)| s.vintages.iter().find(|v| v.0 == t))
            .map(|v| v.2.clone());
        if let (Some(total), Some(accession)) = (total, accession)
            && out.last().is_none_or(|(_, v, _)| *v != total)
        {
            out.push((t, total, accession));
        }
    }
    out
}

/// A period that ends within a week of another of its line and span, and that
/// fewer filings state, is a filer's stray date (one fact ending a day
/// after the end its later filings state), not a year of its own: dropped.
fn drop_strays<'a>(
    lines: &mut BTreeMap<(&'a str, Key), Vintages>,
    stated: &BTreeMap<(&'a str, Key), usize>,
) {
    let span = |(start, end): Key| bucket((end - start?).num_days());
    let mut by_word: BTreeMap<&str, Vec<(Key, usize)>> = BTreeMap::new();
    for ((word, key), n) in stated {
        by_word.entry(word).or_default().push((*key, *n));
    }
    for (word, keys) in by_word {
        for (key, n) in &keys {
            let stray = keys.iter().any(|(other, m)| {
                m > n
                    && span(*other).is_some()
                    && span(*other) == span(*key)
                    && (other.1 - key.1).num_days().abs() <= 7
            });
            if stray {
                lines.remove(&(word, *key));
            }
        }
    }
}

/// [`DERIVED`]'s lines into `by_line`, per period where the filing stated
/// none of the line.
fn derive(by_line: &mut BTreeMap<&str, BTreeMap<Key, Series>>) {
    for ((_, line), parts, lacks) in DERIVED {
        let stated = |by_line: &BTreeMap<&str, BTreeMap<Key, Series>>, l: Line, key: &Key| {
            by_line.get(l.word()).is_some_and(|by| by.contains_key(key))
        };
        let Some(first) = by_line.get(parts[0].0) else {
            continue;
        };
        let made: Vec<(Key, Series)> = first
            .keys()
            .filter(|key| {
                !stated(by_line, *line, key) && !lacks.iter().any(|l| stated(by_line, *l, key))
            })
            .filter_map(|key| {
                let held: Vec<(&Series, i32)> = parts
                    .iter()
                    .map(|(word, sign)| Some((by_line.get(word)?.get(key)?, *sign)))
                    .collect::<Option<_>>()?;
                let vintages = combine(&held);
                let quarters = held[0].0.quarters;
                (!vintages.is_empty()).then_some((*key, Series { vintages, quarters }))
            })
            .collect();
        if !made.is_empty() {
            by_line.entry(line.word()).or_default().extend(made);
        }
    }
}

/// One output period of a line before it is signed into rows.
struct Out {
    end: NaiveDate,
    period: Period,
    year: i64,
    quarter: Option<i64>,
    vintages: Vintages,
}

/// `line`'s annual and quarterly periods. A balance line is an instant: a
/// fiscal year end's is the year and its fourth quarter, another its quarter.
/// A flow's quarter is the 3-month value where filed, else the year-to-date
/// less the one before it of the same start; its fourth is the year less the
/// nine months.
fn outs(by: &BTreeMap<Key, Series>) -> Vec<Out> {
    let mut out = Vec::new();
    let of = |n: i64, end, period, quarter, vintages| Out {
        end,
        period,
        year: (n - 1).div_euclid(4),
        quarter,
        vintages,
    };
    let mut direct: BTreeSet<NaiveDate> = BTreeSet::new();
    let span = |start: NaiveDate, end: NaiveDate| bucket((end - start).num_days());
    for ((start, end), s) in by {
        let Some(n) = s.quarters else { continue };
        let quarter = (n - 1).rem_euclid(4) + 1;
        let Some(start) = start else {
            if quarter == 4 {
                out.push(of(n, *end, Period::Annual, None, s.vintages.clone()));
            }
            out.push(of(
                n,
                *end,
                Period::Quarterly,
                Some(quarter),
                s.vintages.clone(),
            ));
            continue;
        };
        match span(*start, *end) {
            Some(Span3::Annual) => out.push(of(n, *end, Period::Annual, None, s.vintages.clone())),
            Some(Span3::Quarter) if quarter < 4 => {
                direct.insert(*end);
                out.push(of(
                    n,
                    *end,
                    Period::Quarterly,
                    Some(quarter),
                    s.vintages.clone(),
                ));
            }
            _ => {}
        }
    }
    let find = |start: NaiveDate, want: Span3| {
        by.iter()
            .find(|((s, e), _)| s.is_some_and(|s| s == start && span(s, *e) == Some(want)))
    };
    for ((start, end), s) in by {
        let (Some(start), Some(n)) = (*start, s.quarters) else {
            continue;
        };
        let (minus, quarter) = match span(start, *end) {
            Some(Span3::Ytd6) if !direct.contains(end) => (find(start, Span3::Quarter), 2),
            Some(Span3::Ytd9) if !direct.contains(end) => (find(start, Span3::Ytd6), 3),
            Some(Span3::Annual) => (find(start, Span3::Ytd9), 4),
            _ => continue,
        };
        if let Some((_, less)) = minus {
            let vintages = combine(&[(s, 1), (less, -1)]);
            if !vintages.is_empty() {
                out.push(of(n, *end, Period::Quarterly, Some(quarter), vintages));
            }
        }
    }
    out
}

/// XBRL states an asset's change as its increase; the face, Yahoo and
/// Massive as its cash effect, an increase an outflow in parentheses.
fn cash_effect(line: Line, value: Decimal) -> Decimal {
    match line {
        Line::ChangeInAccountsReceivable | Line::ChangeInInventories => -value,
        _ => value,
    }
}

/// `value` known at `at` off `accession` onto `vintages`: a later filing's
/// value replaces one of the same instant, and one equal to the value before
/// it is no vintage.
fn push(vintages: &mut Vintages, at: i64, value: Decimal, accession: &str) {
    if let Some(last) = vintages.last_mut()
        && last.0 == at
    {
        *last = (at, value, accession.to_string());
    } else {
        vintages.push((at, value, accession.to_string()));
    }
    vintages.dedup_by(|later, earlier| later.1 == earlier.1);
}

/// The statement rows of its kind `raw` (a [`read`] body) holds: one per
/// line, period and vintage, each knowable at its filing's acceptance (else
/// the end of its filing date) and naming the filing, `restated` where an
/// earlier vintage differs; and, asked `ratios`, a `shares_outstanding`
/// snapshot per cover date and vintage.
pub(crate) fn fundamentals_rows(raw: &Value, first_seen: i64) -> Vec<reference::fundamentals::Row> {
    let (Some(symbol), Some(asked)) = (
        raw["symbol"].as_str(),
        raw["kind"].as_str().and_then(FundamentalKind::of_word),
    ) else {
        return Vec::new();
    };
    let read = statements_of(asked);
    let mut filings: Vec<(i64, &str, &[Value])> = raw["filings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let accepted = f["accepted_et"].as_str().and_then(crate::accepted_utc);
            Some((
                knowable(accepted, date(&f["filed"]), first_seen),
                f["accession"].as_str()?,
                f["items"].as_array()?.as_slice(),
            ))
        })
        .collect();
    filings.sort_unstable_by_key(|(at, accession, _)| (*at, *accession));
    // Keyed by the line's word: a `Line` has no order.
    let mut lines: BTreeMap<(&str, Key), Vintages> = BTreeMap::new();
    let of: HashMap<&str, (Line, FundamentalKind)> = LINES
        .iter()
        .map(|(kind, _, line)| (*kind, *line))
        .chain(DERIVED.iter().map(|(of, ..)| *of))
        .map(|(kind, line)| (line.word(), (line, kind)))
        .collect();
    let mut shares: BTreeMap<NaiveDate, Vintages> = BTreeMap::new();
    // How many filings state each period of each line.
    let mut stated: BTreeMap<(&str, Key), usize> = BTreeMap::new();
    let claimed: BTreeSet<&str> = LINES
        .iter()
        .flat_map(|(_, ids, _)| ids.iter().copied())
        .filter(|id| concept(id))
        .chain(UNREAD.iter().copied())
        .collect();
    let entries: Vec<(FundamentalKind, &[&str], &str, &[&str])> = LINES
        .iter()
        .map(|(kind, ids, line)| (*kind, *ids, line.word(), prefer(*line)))
        .chain([(
            TEMPORARY_EQUITY.0,
            TEMPORARY_EQUITY.1,
            TEMPORARY_EQUITY.2,
            &[][..],
        )])
        .collect();
    for (at, accession, items) in &filings {
        let rows = rows_of(items, &claimed);
        let mut summed: BTreeMap<(&str, Key), Option<Decimal>> = BTreeMap::new();
        for (kind, ids, word, prefer) in &entries {
            for (key, value) in entry_values(&rows, (*kind, *ids), prefer, accession) {
                let held = summed.entry((*word, key)).or_insert(Some(Decimal::ZERO));
                *held = held.zip(value).map(|(a, b)| a + b);
            }
        }
        for (key, value) in summed {
            if let Some(value) = value {
                *stated.entry(key).or_default() += 1;
                push(lines.entry(key).or_default(), *at, value, accession);
            }
        }
        for item in items
            .iter()
            .filter(|i| i["statement"].as_str() == Some(COVER))
        {
            for (key, value) in item["values"].as_object().into_iter().flatten() {
                if let (Some((None, end)), Some(value)) =
                    (period(key), value.as_str().and_then(|v| v.parse().ok()))
                {
                    push(shares.entry(end).or_default(), *at, value, accession);
                }
            }
        }
    }
    drop_strays(&mut lines, &stated);
    // A fiscal year ends where a year does, and the day before a
    // year-to-date or a year starts: a 10-Q alone places its quarters.
    let years: BTreeSet<NaiveDate> = lines
        .keys()
        .filter_map(|(_, (start, end))| Some((start.as_ref()?, end)))
        .flat_map(|(start, end)| match bucket((*end - *start).num_days()) {
            Some(Span3::Annual) => vec![*end, *start - chrono::Days::new(1)],
            Some(Span3::Ytd6 | Span3::Ytd9) => vec![*start - chrono::Days::new(1)],
            _ => Vec::new(),
        })
        .collect();
    let mut by_line: BTreeMap<&str, BTreeMap<Key, Series>> = BTreeMap::new();
    for ((line, key), vintages) in lines {
        let quarters = quarters(&years, key.1);
        by_line
            .entry(line)
            .or_default()
            .insert(key, Series { vintages, quarters });
    }
    derive(&mut by_line);
    let row =
        |kind, line: Line, period, end, value, (known, accession): (i64, String), restated| {
            reference::fundamentals::Row {
                symbol: symbol.to_string(),
                knowable_utc: known,
                kind: Some(kind),
                period: Some(period),
                period_end_date: Some(end),
                line: Some(line),
                value: Some(value),
                unit: Some(line.unit()),
                accession: Some(accession),
                restated: Some(restated),
                ..Default::default()
            }
        };
    let mut rows = Vec::new();
    for (word, by) in &by_line {
        let Some(&(line, kind)) = of.get(word) else {
            continue;
        };
        if !read.contains(&kind.word()) {
            continue;
        }
        for o in outs(by) {
            for (i, (known, value, accession)) in o.vintages.into_iter().enumerate() {
                rows.push(reference::fundamentals::Row {
                    fiscal_year: Some(o.year),
                    fiscal_quarter: o.quarter,
                    ..row(
                        kind,
                        line,
                        o.period,
                        o.end,
                        line.signed(cash_effect(line, value)),
                        (known, accession),
                        i > 0,
                    )
                });
            }
        }
    }
    for (end, vintages) in shares.into_iter().filter(|_| read.contains(&COVER)) {
        for (i, (known, value, accession)) in vintages.into_iter().enumerate() {
            rows.push(row(
                FundamentalKind::Ratios,
                Line::SharesOutstanding,
                Period::Snapshot,
                end,
                value,
                (known, accession),
                i > 0,
            ));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEN: i64 = 1_790_000_000;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    /// The newest value of `line` at `period` ending `end`.
    fn at_end(
        rows: &[reference::fundamentals::Row],
        line: Line,
        period: Period,
        end: &str,
    ) -> Option<Decimal> {
        rows.iter()
            .filter(|r| r.line == Some(line) && r.period == Some(period))
            .filter(|r| r.period_end_date == end.parse().ok())
            .max_by_key(|r| r.knowable_utc)
            .and_then(|r| r.value)
    }

    #[test]
    fn a_line_is_of_the_statement_its_kind_names() {
        for (kind, ids, line) in LINES {
            assert_eq!(line.kind(), *kind, "{line:?} of {ids:?}");
        }
    }

    /// One serves; of several the strictly most confident, a none below any
    /// number; a tie at the top serves the value its rows all state, else the
    /// listed concept's, else nothing.
    #[test]
    fn the_surest_row_serves_and_a_tie_serves_what_is_agreed_or_preferred() {
        let (one, two) = (d("1"), d("2"));
        assert_eq!(pick(&[(Some(0.4), one, "a")], &[]), Some(one));
        assert_eq!(pick(&[(None, one, "a")], &[]), Some(one));
        assert_eq!(
            pick(&[(Some(0.4), one, "a"), (Some(1.0), two, "b")], &[]),
            Some(two)
        );
        assert_eq!(
            pick(&[(None, one, "a"), (Some(0.3), two, "b")], &[]),
            Some(two)
        );
        assert_eq!(pick(&[(None, one, "a"), (None, two, "b")], &[]), None);
        let tie = [
            (Some(0.5), one, "a"),
            (Some(0.5), two, "b"),
            (Some(0.3), two, "c"),
        ];
        assert_eq!(pick(&tie, &[]), None);
        assert_eq!(pick(&tie, &["c"]), None);
        assert_eq!(pick(&tie, &["z", "b", "a"]), Some(two));
        assert_eq!(pick(&tie, &["a", "b"]), Some(one));
        let equal = [(Some(1.0), two, "a"), (Some(1.0), two, "b")];
        assert_eq!(pick(&equal, &[]), Some(two));
    }

    /// One filing of income rows, `(standard, concept, confidence, end, value)`
    /// each a year `start` to `end`.
    fn income_filing(
        accession: &str,
        accepted: &str,
        start: &str,
        rows: &[(&str, &str, f64, &str, &str)],
    ) -> Value {
        let items: Vec<Value> = rows
            .iter()
            .map(|(standard, concept, confidence, end, val)| {
                json!({"statement": "income", "concept": concept, "standard": standard,
                    "confidence": confidence, "values": {format!("duration_{start}_{end}"): val}})
            })
            .collect();
        json!({"accession": accession, "form": "10-K", "filed": null, "accepted_et": accepted, "items": items})
    }

    fn annual(body: &Value, line: Line, end: &str) -> Option<Decimal> {
        at_end(&fundamentals_rows(body, SEEN), line, Period::Annual, end)
    }

    /// COST's filing states no total operating expenses or other income, and
    /// files its pretax row as its parent's income (standard `NetIncome`, 0.5):
    /// each is the filing's own lines' sum, never a stated line replaced.
    #[test]
    fn an_unstated_line_is_its_filings_other_lines_summed() {
        let net = "us-gaap_NetIncomeLoss";
        let rows = [
            (
                "Revenue",
                "us-gaap_RevenueFromContractWithCustomerExcludingAssessedTax",
                1.0,
                "2026-08-30",
                "300000000000",
            ),
            (
                "CostOfGoodsAndServicesSold",
                "us-gaap_CostOfGoodsAndServicesSold",
                1.0,
                "2026-08-30",
                "260000000000",
            ),
            (
                "OperatingIncomeLoss",
                "us-gaap_OperatingIncomeLoss",
                1.0,
                "2026-08-30",
                "10000000000",
            ),
            (
                "NetIncome",
                "us-gaap_IncomeLossAttributableToParent",
                0.5,
                "2026-08-30",
                "12000000000",
            ),
            (
                "IncomeTaxes",
                "us-gaap_IncomeTaxExpenseBenefit",
                1.0,
                "2026-08-30",
                "3000000000",
            ),
            ("NetIncome", net, 1.0, "2026-08-30", "9000000000"),
        ];
        let body = |extra: &[(&str, &str, f64, &str, &str)]| {
            json!({"symbol": "T", "kind": "income", "filings": [
                income_filing("k", "2026-10-07 06:00:00", "2025-08-31", &[&rows[..], extra].concat())]})
        };
        let got = |body: &Value, line| annual(body, line, "2026-08-30");
        let b = body(&[]);
        assert_eq!(
            got(&b, Line::TotalOperatingExpenses),
            Some(d("-30000000000"))
        );
        assert_eq!(
            got(&b, Line::IncomeBeforeIncomeTaxes),
            Some(d("12000000000"))
        );
        assert_eq!(
            got(&b, Line::TotalOtherIncomeExpense),
            Some(d("2000000000"))
        );
        let stated = body(&[
            (
                "TotalOperatingExpenses",
                "us-gaap_OperatingExpenses",
                1.0,
                "2026-08-30",
                "1",
            ),
            (
                "PretaxIncomeLoss",
                "us-gaap_IncomeLossFromContinuingOperationsBeforeIncomeTaxes",
                1.0,
                "2026-08-30",
                "2",
            ),
        ]);
        assert_eq!(got(&stated, Line::TotalOperatingExpenses), Some(d("-1")));
        assert_eq!(got(&stated, Line::IncomeBeforeIncomeTaxes), Some(d("2")));
        assert_eq!(
            got(&stated, Line::TotalOtherIncomeExpense),
            Some(d("-10000000000") + d("2"))
        );
        let below = body(&[(
            "DiscontinuedOperationsIncome",
            "us-gaap_IncomeLossFromDiscontinuedOperationsNetOfTax",
            1.0,
            "2026-08-30",
            "5",
        )]);
        assert_eq!(got(&below, Line::IncomeBeforeIncomeTaxes), None);
        assert_eq!(got(&below, Line::TotalOtherIncomeExpense), None);
    }

    /// A period ending a day from another of its line and span, which fewer
    /// filings state, is dropped; the one most state stays (a 52/53-week filer's
    /// 10-K states one operating-income year ending 2024-01-29).
    #[test]
    fn a_stray_period_end_is_dropped_and_the_real_one_stays() {
        let op = |accession, end: &str, start| {
            income_filing(
                accession,
                "2026-02-25 06:00:00",
                start,
                &[(
                    "OperatingIncomeLoss",
                    "us-gaap_OperatingIncomeLoss",
                    1.0,
                    end,
                    "7",
                )],
            )
        };
        let body = json!({"symbol": "T", "kind": "income", "filings": [
            op("a", "2024-01-29", "2023-01-30"),
            op("b", "2024-01-28", "2023-01-30"),
            op("c", "2024-01-28", "2023-01-30"),
            op("d", "2023-01-29", "2022-01-31"),
        ]});
        assert_eq!(annual(&body, Line::OperatingIncome, "2024-01-29"), None);
        assert_eq!(
            annual(&body, Line::OperatingIncome, "2024-01-28"),
            Some(d("7"))
        );
        assert_eq!(
            annual(&body, Line::OperatingIncome, "2023-01-29"),
            Some(d("7"))
        );
    }

    /// The cover's count is a `ratios` `shares_outstanding` snapshot at its
    /// cover date, one per vintage, knowable at its filing.
    #[test]
    fn the_cover_share_count_is_a_ratios_snapshot_per_vintage() {
        let cover = |accession: &str, accepted: &str, val: &str| {
            json!({"accession": accession, "form": "10-Q", "filed": null, "accepted_et": accepted,
                "items": [{"statement": "cover", "concept": "dei:EntityCommonStockSharesOutstanding",
                    "standard": "SharesOutstanding", "confidence": null,
                    "values": {"instant_2025-07-18": val}}]})
        };
        let body = json!({"symbol": "T", "kind": "ratios", "filings": [
            cover("q3", "2025-08-01 06:00:00", "14000000000"),
            cover("q3a", "2025-09-02 06:00:00", "14000000001"),
        ]});
        let got: Vec<_> = fundamentals_rows(&body, SEEN)
            .into_iter()
            .map(|r| {
                (
                    r.kind,
                    r.period,
                    r.period_end_date,
                    r.line,
                    r.value,
                    r.unit,
                    r.accession,
                    r.restated,
                )
            })
            .collect();
        let at = |value: &str, accession: &str, restated| {
            (
                Some(FundamentalKind::Ratios),
                Some(Period::Snapshot),
                "2025-07-18".parse().ok(),
                Some(Line::SharesOutstanding),
                Some(d(value)),
                Some(reference::Unit::Shares),
                Some(accession.to_string()),
                Some(restated),
            )
        };
        assert_eq!(
            got,
            [
                at("14000000000", "q3", false),
                at("14000000001", "q3a", true)
            ]
        );
    }

    /// A filing is read while it is a report within its depth before the
    /// instant: ten years of 10-Ks, three of 10-Qs, never a later one or an
    /// 8-K.
    #[test]
    fn the_depth_is_ten_years_of_10ks_and_three_of_10qs() {
        let filing = |form: &str, filed: &str| Filing {
            accession: "a".into(),
            cik: "1".into(),
            company: None,
            form: form.into(),
            filed: filed.into(),
            accepted: None,
            period: None,
            items: Vec::new(),
            primary_doc_description: None,
            url: None,
            fiscal_year_end: None,
        };
        // 2022-05-01 00:00 UTC.
        let at = 1_651_363_200;
        assert!(in_depth(&filing("10-K", "2012-06-01"), at));
        assert!(!in_depth(&filing("10-K", "2012-04-01"), at));
        assert!(in_depth(&filing("10-Q/A", "2019-06-01"), at));
        assert!(!in_depth(&filing("10-Q", "2019-04-01"), at));
        assert!(!in_depth(&filing("10-Q", "2022-05-02"), at));
        assert!(!in_depth(&filing("8-K", "2022-04-01"), at));
    }

    /// `(statement, concept, standard, confidence, values)` of one filed row.
    type Filed<'a> = (
        &'a str,
        &'a str,
        Option<&'a str>,
        Option<f64>,
        &'a [(&'a str, &'a str)],
    );

    /// A body of one 10-K, `[accession, filed, accepted_et]`.
    fn one_10k(symbol: &str, kind: &str, filing: [&str; 3], items: &[Filed<'_>]) -> Value {
        let items: Vec<Value> = items
            .iter()
            .map(|(statement, concept, standard, confidence, values)| {
                let values: BTreeMap<&str, &str> = values.iter().copied().collect();
                json!({"statement": statement, "concept": concept, "standard": standard,
                    "confidence": confidence, "values": values})
            })
            .collect();
        let [accession, filed, accepted] = filing;
        json!({"symbol": symbol, "kind": kind, "filings": [{"accession": accession, "form": "10-K",
            "filed": filed, "accepted_et": accepted, "items": items}]})
    }

    /// A line and its every annual `(end, value)`.
    type Served = (Line, &'static [(&'static str, &'static str)]);

    /// Under edgartools 6.5.0 a line is served by its standard ids alone where
    /// they map right, by the filed concept where the mapping is gone
    /// (`us-gaap_CommonStockValue`, `standard: null`), by the preferred concept
    /// where two tie, and never by an `UNREAD` concept mapped to a standard that
    /// means something else, while the true concepts under those ids still serve.
    #[test]
    fn a_line_is_served_by_the_concepts_that_mean_it_and_no_other() {
        let wmt = [
            (
                "Revenue",
                "us-gaap_RevenueFromContractWithCustomerExcludingAssessedTax",
                1.0,
                "2026-01-31",
                "700000000000",
            ),
            (
                "Revenue",
                "us-gaap_Revenues",
                1.0,
                "2026-01-31",
                "710000000000",
            ),
        ];
        let cases: [(&str, Value, &[Served], &[Line]); 6] = [
            (
                "WMT files the total and its net-sales part, both `Revenue` at 1.0",
                json!({"symbol": "T", "kind": "income", "filings": [
                    income_filing("k", "2026-03-13 06:00:00", "2025-02-01", &wmt)]}),
                &[(Line::Revenue, &[("2026-01-31", "710000000000")])],
                &[],
            ),
            (
                "KO's CommonStockValue has no standard",
                one_10k(
                    "KO",
                    "balance",
                    ["0000000004-24-000001", "2024-02-20", "2024-02-20 07:45:00"],
                    &[
                        (
                            "income",
                            "us-gaap_Revenues",
                            Some("Revenue"),
                            Some(1.0),
                            &[("duration_2023-01-01_2023-12-31", "45000000000")],
                        ),
                        (
                            "balance",
                            "us-gaap_CommonStockValue",
                            None,
                            None,
                            &[
                                ("instant_2023-12-31", "1000000000"),
                                ("instant_2022-12-31", "1000000000"),
                            ],
                        ),
                    ],
                ),
                &[(
                    Line::CommonStock,
                    &[("2022-12-31", "1000000000"), ("2023-12-31", "1000000000")],
                )],
                &[],
            ),
            (
                "AAPL's long-term securities and deferred revenue, by standard alone",
                one_10k(
                    "AAPL",
                    "balance",
                    ["0000000001-26-000001", "2026-11-03", "2026-11-03 08:00:00"],
                    &[
                        (
                            "income",
                            "us-gaap_RevenueFromContractWithCustomerExcludingAssessedTax",
                            Some("Revenue"),
                            Some(1.0),
                            &[("duration_2025-09-28_2026-09-26", "400000000000")],
                        ),
                        (
                            "balance",
                            "us-gaap_MarketableSecuritiesNoncurrent",
                            Some("LongtermInvestments"),
                            Some(0.9),
                            &[("instant_2026-09-26", "80000000000")],
                        ),
                        (
                            "balance",
                            "us-gaap_ContractWithCustomerLiabilityCurrent",
                            Some("DeferredRevenueCurrent"),
                            Some(0.9),
                            &[("instant_2026-09-26", "9000000000")],
                        ),
                    ],
                ),
                &[
                    (Line::LongTermInvestments, &[("2026-09-26", "80000000000")]),
                    (
                        Line::DeferredRevenueCurrent,
                        &[("2026-09-26", "9000000000")],
                    ),
                ],
                &[],
            ),
            (
                "XOM's treasury stock, by standard alone",
                one_10k(
                    "XOM",
                    "balance",
                    ["0000000005-26-000001", "2026-02-18", "2026-02-18 16:00:00"],
                    &[
                        (
                            "income",
                            "us-gaap_SalesRevenueNet",
                            Some("Revenue"),
                            Some(1.0),
                            &[("duration_2025-01-01_2025-12-31", "320000000000")],
                        ),
                        (
                            "balance",
                            "us-gaap_TreasuryStockCommonValue",
                            Some("TreasuryShares"),
                            Some(0.9),
                            &[("instant_2025-12-31", "250000000000")],
                        ),
                    ],
                ),
                &[(Line::TreasuryStock, &[("2025-12-31", "-250000000000")])],
                &[],
            ),
            (
                "XOM's CashAcquiredFromAcquisition and ProceedsFromPaymentsToMinorityShareholders",
                one_10k(
                    "XOM",
                    "ratios",
                    ["0000000005-26-000001", "2026-02-18", "2026-02-18 16:00:00"],
                    &[
                        (
                            "income",
                            "us-gaap_SalesRevenueNet",
                            Some("Revenue"),
                            Some(1.0),
                            &[("duration_2025-01-01_2025-12-31", "320000000000")],
                        ),
                        (
                            "balance",
                            "us-gaap_AccountsPayableAndAccruedLiabilitiesCurrent",
                            Some("TradePayables"),
                            Some(1.0),
                            &[("instant_2025-12-31", "60000000000")],
                        ),
                        (
                            "cash_flow",
                            "us-gaap_CashAcquiredFromAcquisition",
                            Some("AcquisitionsNet"),
                            Some(0.9),
                            &[
                                ("duration_2025-01-01_2025-12-31", "0"),
                                ("duration_2024-01-01_2024-12-31", "750000000"),
                                ("duration_2023-01-01_2023-12-31", "0"),
                            ],
                        ),
                        (
                            "cash_flow",
                            "us-gaap_ProceedsFromPaymentsToMinorityShareholders",
                            Some("StockIssuanceProceeds"),
                            Some(0.9),
                            &[
                                ("duration_2025-01-01_2025-12-31", "-700000000"),
                                ("duration_2024-01-01_2024-12-31", "-800000000"),
                                ("duration_2023-01-01_2023-12-31", "-900000000"),
                            ],
                        ),
                    ],
                ),
                &[(Line::AccountsPayable, &[("2025-12-31", "60000000000")])],
                &[Line::PurchaseOfBusiness, Line::SaleOfStock],
            ),
            (
                "JPM's AccountsPayableAndAccruedLiabilitiesCurrentAndNoncurrent",
                one_10k(
                    "JPM",
                    "ratios",
                    ["0000000006-26-000001", "2026-02-13", "2026-02-13 16:20:00"],
                    &[
                        (
                            "balance",
                            "us-gaap_AccountsPayableAndAccruedLiabilitiesCurrentAndNoncurrent",
                            Some("TradePayables"),
                            Some(0.5),
                            &[("instant_2025-12-31", "300000000000")],
                        ),
                        (
                            "cash_flow",
                            "us-gaap_PaymentsToAcquireBusinessesNetOfCashAcquired",
                            Some("AcquisitionsNet"),
                            Some(1.0),
                            &[
                                ("duration_2025-01-01_2025-12-31", "0"),
                                ("duration_2024-01-01_2024-12-31", "2000000000"),
                                ("duration_2023-01-01_2023-12-31", "10000000000"),
                            ],
                        ),
                    ],
                ),
                &[(
                    Line::PurchaseOfBusiness,
                    &[
                        ("2023-12-31", "-10000000000"),
                        ("2024-12-31", "-2000000000"),
                        ("2025-12-31", "0"),
                    ],
                )],
                &[Line::AccountsPayable],
            ),
        ];
        for (case, body, served, never) in cases {
            let rows = fundamentals_rows(&body, SEEN);
            for line in never {
                assert!(
                    !rows.iter().any(|r| r.line == Some(*line)),
                    "{case} must not answer {}",
                    line.word()
                );
            }
            for (line, want) in served {
                let got: Vec<(String, Decimal)> = rows
                    .iter()
                    .filter(|r| r.line == Some(*line) && r.period == Some(Period::Annual))
                    .map(|r| (r.period_end_date.unwrap().to_string(), r.value.unwrap()))
                    .collect();
                let want: Vec<(String, Decimal)> = want
                    .iter()
                    .map(|(end, value)| ((*end).to_string(), d(value)))
                    .collect();
                assert_eq!(got, want, "{case}: {}", line.word());
            }
        }
    }
}
