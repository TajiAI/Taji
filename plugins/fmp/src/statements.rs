//! FMP's `fundamentals` of a stock: its income, balance and cash flow rows,
//! annual and quarterly in one answer, each known when its filing was
//! accepted, and its float, known when fetched. A line means what EDGAR's
//! does: net income and equity hold the noncontrolling interest, a debt line
//! its leases, a cost, an outflow and a contra-account negative. FMP writes 0
//! for a figure it does not hold, so a line of 0 is left out.

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{
    Currency, FundamentalKind, Line, Period, fundamentals::Row, knowable, new_york,
};
use taji_plugin::vendor::types::px;
use taji_plugin::vendor::{Unit, VendorError, read};

use crate::source::one_of;
use crate::{Client, spell};

/// The `fundamentals` kinds this source serves.
pub(crate) const KINDS: &[FundamentalKind] = &[
    FundamentalKind::Income,
    FundamentalKind::Balance,
    FundamentalKind::CashFlow,
    FundamentalKind::Float,
];

/// Each period a statement is asked for, FMP's `period` word and how many:
/// thirty years. Its own word keys its rows in a [`read`] body.
const PERIODS: [(Period, &str, u32); 2] = [
    (Period::Annual, "annual", 30),
    (Period::Quarterly, "quarter", 120),
];

/// Each line and the FMP fields it sums, of the statement [`Line::kind`]
/// names. A field FMP states only as a net or a mix of lines
/// (`longTermNetDebtIssuance`, `accruedExpenses`) is not read.
const LINES: &[(Line, &[&str])] = &[
    (Line::Revenue, &["revenue"]),
    (Line::CostOfRevenue, &["costOfRevenue"]),
    (Line::GrossProfit, &["grossProfit"]),
    (Line::TotalOperatingExpenses, &["operatingExpenses"]),
    (Line::OperatingIncome, &["operatingIncome"]),
    (
        Line::TotalOtherIncomeExpense,
        &["totalOtherIncomeExpensesNet"],
    ),
    (Line::IncomeBeforeIncomeTaxes, &["incomeBeforeTax"]),
    (Line::IncomeTaxes, &["incomeTaxExpense"]),
    (Line::NetIncome, CONSOLIDATED),
    (Line::NetIncomeCommon, &["bottomLineNetIncome"]),
    (
        Line::DiscontinuedOperations,
        &["netIncomeFromDiscontinuedOperations"],
    ),
    (Line::CashAndEquivalents, &["cashAndCashEquivalents"]),
    (Line::ShortTermInvestments, &["shortTermInvestments"]),
    (Line::AccountsReceivable, &["accountsReceivables"]),
    (Line::OtherReceivables, &["otherReceivables"]),
    (Line::Inventories, &["inventory"]),
    // No line holds prepaids, and the column must add up.
    (
        Line::OtherCurrentAssets,
        &["prepaids", "otherCurrentAssets"],
    ),
    (Line::TotalCurrentAssets, &["totalCurrentAssets"]),
    (Line::LongTermInvestments, &["longTermInvestments"]),
    (
        Line::PropertyPlantEquipmentNet,
        &["propertyPlantEquipmentNet"],
    ),
    (Line::DeferredTaxAssets, &["taxAssets"]),
    (Line::Goodwill, &["goodwill"]),
    (Line::IntangibleAssetsNet, &["intangibleAssets"]),
    (Line::OtherNonCurrentAssets, &["otherNonCurrentAssets"]),
    (Line::TotalNonCurrentAssets, &["totalNonCurrentAssets"]),
    (Line::TotalAssets, &["totalAssets"]),
    (
        Line::DebtCurrent,
        &["shortTermDebt", "capitalLeaseObligationsCurrent"],
    ),
    (Line::AccountsPayable, &["accountPayables"]),
    (Line::IncomeTaxPayable, &["taxPayables"]),
    (Line::DeferredRevenueCurrent, &["deferredRevenue"]),
    (Line::OtherCurrentLiabilities, &["otherCurrentLiabilities"]),
    (Line::TotalCurrentLiabilities, &["totalCurrentLiabilities"]),
    (
        Line::LongTermDebt,
        &["longTermDebt", "capitalLeaseObligationsNonCurrent"],
    ),
    (
        Line::DeferredTaxLiabilities,
        &["deferredTaxLiabilitiesNonCurrent"],
    ),
    (
        Line::OtherNonCurrentLiabilities,
        &["otherNonCurrentLiabilities"],
    ),
    (
        Line::TotalNonCurrentLiabilities,
        &["totalNonCurrentLiabilities"],
    ),
    (Line::TotalLiabilities, &["totalLiabilities"]),
    (Line::PreferredStock, &["preferredStock"]),
    (Line::CommonStock, &["commonStock"]),
    (Line::AdditionalPaidInCapital, &["additionalPaidInCapital"]),
    (Line::RetainedEarnings, &["retainedEarnings"]),
    (Line::TreasuryStock, &["treasuryStock"]),
    (
        Line::AccumulatedOtherComprehensiveIncome,
        &["accumulatedOtherComprehensiveIncomeLoss"],
    ),
    (Line::ShareholdersEquity, &["totalStockholdersEquity"]),
    (Line::MinorityInterest, &["minorityInterest"]),
    (Line::TotalEquity, &["totalEquity"]),
    (
        Line::TotalLiabilitiesAndEquity,
        &["totalLiabilitiesAndTotalEquity"],
    ),
    (Line::CashFlowNetIncome, &["netIncome"]),
    (
        Line::DepreciationAndAmortization,
        &["depreciationAndAmortization"],
    ),
    (Line::DeferredIncomeTaxes, &["deferredIncomeTax"]),
    (Line::ChangeInAccountsReceivable, &["accountsReceivables"]),
    (Line::ChangeInInventories, &["inventory"]),
    (Line::ChangeInAccountsPayable, &["accountsPayables"]),
    (
        Line::OperatingCashFlow,
        &["netCashProvidedByOperatingActivities"],
    ),
    (Line::Capex, &["capitalExpenditure"]),
    (
        Line::OtherInvestingActivities,
        &["otherInvestingActivities"],
    ),
    (
        Line::InvestingCashFlow,
        &["netCashProvidedByInvestingActivities"],
    ),
    (Line::SaleOfStock, &["commonStockIssuance"]),
    (Line::RepurchaseOfStock, &["commonStockRepurchased"]),
    (Line::DividendsPaid, &["netDividendsPaid"]),
    (Line::CommonDividendsPaid, &["commonDividendsPaid"]),
    (
        Line::FinancingCashFlow,
        &["netCashProvidedByFinancingActivities"],
    ),
];

/// Net income before the noncontrolling interest's share, which FMP's
/// `netIncome` leaves out.
const CONSOLIDATED: &[&str] = &[
    "netIncomeFromContinuingOperations",
    "netIncomeFromDiscontinuedOperations",
];

/// `ask`'s statement or float as FMP answers it, `{symbol, kind, annual,
/// quarterly}` or `{symbol, kind, float}`, which [`rows`] maps.
pub(crate) async fn read(client: &Client, ask: &Unit) -> Result<Value, VendorError> {
    let kind = read::kind(ask)?;
    let route = match kind {
        FundamentalKind::Income => "/stable/income-statement",
        FundamentalKind::Balance => "/stable/balance-sheet-statement",
        FundamentalKind::CashFlow => "/stable/cash-flow-statement",
        FundamentalKind::Float => "/stable/shares-float",
        _ => {
            return Err(VendorError::NoSource(format!(
                "fmp serves no {} fundamentals",
                kind.word()
            )));
        }
    };
    let spelled = (ask.asked.as_ref().and_then(spell))
        .ok_or_else(|| VendorError::NoSource("fmp reads fundamentals of stocks alone".into()))?;
    let symbol = ("symbol", spelled);
    let mut body = json!({ "symbol": ask.symbol(), "kind": kind.word() });
    if kind == FundamentalKind::Float {
        let (_, float) = client
            .get(route, std::slice::from_ref(&symbol))
            .await
            .map_err(one_of)?;
        body["float"] = float.into();
    } else {
        // In turn: the first ask's refusal sets the limit the second goes out at.
        for (period, word, want) in PERIODS {
            let query = [symbol.clone(), ("period", word.to_string())];
            let stated = client.limited(route, &query, want).await;
            body[period.word()] = stated.map_err(one_of)?.into();
        }
    }
    if rows(&body, 0).is_empty() {
        return Err(VendorError::NoSource(format!(
            "fmp: no {} for {}",
            kind.word(),
            symbol.1
        )));
    }
    Ok(body)
}

/// The rows a [`read`] body holds: one per line and period, or the float.
pub(crate) fn rows(raw: &Value, seen: i64) -> Vec<Row> {
    let (Some(symbol), Some(kind)) = (
        raw["symbol"].as_str(),
        raw["kind"].as_str().and_then(FundamentalKind::of_word),
    ) else {
        return Vec::new();
    };
    let of = |period, knowable_utc| Row {
        symbol: symbol.to_string(),
        knowable_utc,
        kind: Some(kind),
        period: Some(period),
        ..Row::default()
    };
    if kind == FundamentalKind::Float {
        return px::from_json(&raw["float"][0]["floatShares"])
            .filter(|shares| !shares.is_zero())
            .map(|shares| Row {
                line: Some(Line::Float),
                value: Some(shares),
                unit: Some(Line::Float.unit()),
                ..of(Period::Snapshot, seen)
            })
            .into_iter()
            .collect();
    }
    let mut rows = Vec::new();
    for (period, ..) in PERIODS {
        for stated in raw[period.word()].as_array().into_iter().flatten() {
            let Some(currency) = stated["reportedCurrency"]
                .as_str()
                .and_then(Currency::of_code)
            else {
                continue;
            };
            let sum = |fields: &[&str]| {
                (fields.iter())
                    .filter_map(|field| px::from_json(&stated[*field]))
                    .reduce(|a, b| a + b)
                    .filter(|value| !value.is_zero())
            };
            let computed = [
                (
                    Line::NoncontrollingInterest,
                    sum(CONSOLIDATED)
                        .zip(sum(&["netIncome"]))
                        .map(|(whole, parents)| whole - parents)
                        .filter(|share| !share.is_zero()),
                ),
                (
                    Line::PurchaseOfBusiness,
                    // A positive net is a sale.
                    sum(&["acquisitionsNet"]).filter(|net| net.is_sign_negative()),
                ),
            ];
            let day = |key: &str| stated[key].as_str().and_then(|day| day.parse().ok());
            let filing = Row {
                period_end_date: day("date"),
                fiscal_year: (stated["fiscalYear"].as_str()).and_then(|year| year.parse().ok()),
                fiscal_quarter: (stated["period"].as_str())
                    .and_then(|period| period.strip_prefix('Q')?.parse().ok()),
                ..of(period, knowable(accepted(stated), day("filingDate"), seen))
            };
            rows.extend(
                (LINES.iter().map(|(line, fields)| (*line, sum(fields))))
                    .chain(computed)
                    .filter(|(line, _)| line.kind() == kind)
                    .filter_map(|(line, value)| {
                        Some(Row {
                            line: Some(line),
                            value: Some(line.signed(value?)),
                            unit: Some(line.unit_in(currency)),
                            ..filing.clone()
                        })
                    }),
            );
        }
    }
    rows
}

/// When SEC accepted `stated`'s filing, UTC seconds: FMP states New York time.
fn accepted(stated: &Value) -> Option<i64> {
    let (date, time) = stated["acceptedDate"].as_str()?.split_once(' ')?;
    new_york(date.parse().ok()?, time.parse().ok()?)
}

#[cfg(test)]
mod tests;
