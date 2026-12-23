//! The figures the kernel computes off `fundamentals` rows (the
//! kernel computes; clients draw): the statement fallbacks and sums
//! (`gross_profit`, `total_liabilities`, `total_debt`, `net_debt`,
//! `free_cash_flow`), a `ttm` row summing four consecutive discrete quarters
//! for every source, `growth_pct` on every statement row, the `net_margin`
//! line, the `target_upside` line, the `ratios` lines off the statements and
//! daily closes; and an `earnings` row's surprises. Each fills only what the
//! rows do not state, and a `fundamentals` row made here names [`TAJI`] its
//! provider. Each reads only the rows it is given:
//! [`super::reference::answer`] hands it the rows already cut at the read's
//! instant, so a derived figure never uses a row the cut removed, and each
//! derived row is knowable at the latest of its inputs.

use std::collections::{BTreeMap, HashMap};

use arrow::array::{Array, AsArray, Decimal128Array, PrimitiveArray, RecordBatch, StringArray};
use arrow::datatypes::{Date32Type, Int64Type};
use chrono::{Days, Months, NaiveDate};
use rust_decimal::Decimal;
use taji_brokerage::read::dec_at;
use taji_brokerage::reference::fundamentals::Row;
use taji_brokerage::reference::{Currency, FundamentalKind, Line, Period, TAJI, Unit};

/// Each `earnings` row's `eps_surprise`, actual less estimate, and
/// `eps_surprise_pct`, that over the estimate's magnitude in percent, where
/// the row states none: both left null where either is null or the estimate
/// is zero. `revenue_surprise` and `revenue_surprise_pct` the same, only
/// where one provider gave both.
pub fn surprise(rows: &mut [taji_brokerage::reference::earnings::Row]) {
    let off = |actual: Option<Decimal>, estimate: Option<Decimal>| {
        let (actual, estimate) = (actual?, estimate.filter(|e| !e.is_zero())?);
        let change = actual - estimate;
        Some((change, percent(change, estimate)))
    };
    for row in rows {
        if let Some((change, pct)) = off(row.eps_actual, row.eps_estimate) {
            row.eps_surprise = row.eps_surprise.or(Some(change));
            row.eps_surprise_pct = row.eps_surprise_pct.or(pct);
        }
        let paired = row.revenue_actual_provider.is_some()
            && row.revenue_actual_provider == row.revenue_estimate_provider;
        if let Some((change, pct)) =
            off(row.revenue_actual, row.revenue_estimate).filter(|_| paired)
        {
            row.revenue_surprise = row.revenue_surprise.or(Some(change));
            row.revenue_surprise_pct = row.revenue_surprise_pct.or(pct);
        }
    }
}

/// The `from_num_days_from_ce` day of 1970-01-01.
const UNIX_DAY_CE: i32 = 719_163;

/// A prior-year period end may differ from this one's by a 52/53-week year.
const SLACK_DAYS: u64 = 15;

fn percent(change: Decimal, base: Decimal) -> Option<Decimal> {
    Some((change.checked_div(base.abs())? * Decimal::ONE_HUNDRED).round_dp(4))
}

fn statement(kind: Option<FundamentalKind>) -> bool {
    use FundamentalKind::{Balance, CashFlow, Income};
    matches!(kind, Some(Income | Balance | CashFlow))
}

type Series<'a> = HashMap<(&'a str, &'a str, &'a str, &'a str), Vec<&'a Row>>;

fn series(rows: &[Row]) -> Series<'_> {
    let mut by: Series = HashMap::new();
    for row in rows {
        if let (Some(kind), Some(period), Some(line), Some(_), Some(_)) = (
            row.kind,
            row.period,
            row.line,
            row.period_end_date,
            row.value,
        ) {
            by.entry((&row.symbol, kind.word(), period.word(), line.word()))
                .or_default()
                .push(row);
        }
    }
    by
}

/// Each statement row's change on the same line one year back, in percent:
/// the row of the same symbol, kind, period and line whose period end is a
/// year before this one's (the newest-known where a restatement repeats it).
/// Null where there is none or it is zero. A `ttm` row and `net_margin`
/// carry none.
pub fn growth(rows: &mut [Row]) {
    let by = series(rows);
    let was = |row: &Row| -> Option<Decimal> {
        let end = row.period_end_date?;
        let year_back = end.checked_sub_months(Months::new(12))?;
        let (lo, hi) = (
            year_back.checked_sub_days(Days::new(SLACK_DAYS))?,
            year_back.checked_add_days(Days::new(SLACK_DAYS))?,
        );
        by.get(&(
            row.symbol.as_str(),
            row.kind?.word(),
            row.period?.word(),
            row.line?.word(),
        ))?
        .iter()
        .filter(|r| r.period_end_date.is_some_and(|e| (lo..=hi).contains(&e)))
        .max_by_key(|r| r.knowable_utc)?
        .value
    };
    let grown: Vec<Option<Decimal>> = rows
        .iter()
        .map(|row| {
            let base = was(row)?;
            let now = row
                .value
                .filter(|_| statement(row.kind) && row.period != Some(Period::Ttm))
                .filter(|_| row.line != Some(Line::NetMargin))?;
            percent(now - base, base)
        })
        .collect();
    for (row, growth) in rows.iter_mut().zip(grown) {
        row.growth_pct = growth;
    }
}

/// One statement period of one symbol: its lines, each the newest-known
/// row's value and `knowable_utc`, its money in one `currency`.
struct Stmt<'a> {
    symbol: &'a str,
    kind: FundamentalKind,
    period: Period,
    end: Option<NaiveDate>,
    year: Option<i64>,
    quarter: Option<i64>,
    currency: Option<Currency>,
    lines: Vec<(Line, Decimal, i64)>,
}

impl Stmt<'_> {
    fn get(&self, line: Line) -> Option<(Decimal, i64)> {
        let (_, v, at) = self.lines.iter().find(|(l, ..)| *l == line)?;
        Some((*v, *at))
    }

    fn row(&self, line: Line, value: Decimal, at: i64) -> Row {
        Row {
            symbol: self.symbol.to_string(),
            knowable_utc: at,
            kind: Some(self.kind),
            period: Some(self.period),
            period_end_date: self.end,
            fiscal_year: self.year,
            fiscal_quarter: self.quarter,
            line: Some(line),
            value: Some(value),
            unit: Some(self.currency.map_or(line.unit(), |c| line.unit_in(c))),
            provider: Some(TAJI.to_string()),
            ..Row::default()
        }
    }

    /// `line` as `from`, unless the period already states it.
    fn fill(&mut self, out: &mut Vec<Row>, line: Line, from: Option<(Decimal, i64)>) {
        let (None, Some((value, at))) = (self.get(line), from) else {
            return;
        };
        out.push(self.row(line, value, at));
        self.lines.push((line, value, at));
    }
}

/// The statement periods of `rows`: rows of one symbol, kind, period, end,
/// fiscal year and quarter (a `ttm` period's label aside: a stated row's may
/// not be the summed quarters'), the newest-known row per line; a money row
/// in another currency than the period's first is left out.
fn statements(rows: &[Row]) -> Vec<Stmt<'_>> {
    type Key<'a> = (
        &'a str,
        &'a str,
        &'a str,
        Option<NaiveDate>,
        Option<i64>,
        Option<i64>,
    );
    let mut at: HashMap<Key, usize> = HashMap::new();
    let mut out: Vec<Stmt> = Vec::new();
    for row in rows {
        let (Some(kind), Some(period), Some(line), Some(value)) =
            (row.kind, row.period, row.line, row.value)
        else {
            continue;
        };
        if !statement(Some(kind)) {
            continue;
        }
        let labelled = period != Period::Ttm;
        let key: Key = (
            &row.symbol,
            kind.word(),
            period.word(),
            row.period_end_date,
            row.fiscal_year.filter(|_| labelled),
            row.fiscal_quarter.filter(|_| labelled),
        );
        let i = *at.entry(key).or_insert(out.len());
        if i == out.len() {
            out.push(Stmt {
                symbol: &row.symbol,
                kind,
                period,
                end: row.period_end_date,
                year: row.fiscal_year,
                quarter: row.fiscal_quarter,
                currency: None,
                lines: Vec::new(),
            });
        }
        let stmt = &mut out[i];
        if let Some(c) = row.unit.and_then(Unit::currency) {
            if stmt.currency.is_some_and(|held| held != c) {
                continue;
            }
            stmt.currency = Some(c);
        }
        match stmt.lines.iter_mut().find(|(l, ..)| *l == line) {
            Some(held) if held.2 < row.knowable_utc => {
                *held = (line, value, row.knowable_utc);
            }
            Some(_) => {}
            None => stmt.lines.push((line, value, row.knowable_utc)),
        }
    }
    out
}

fn plus(a: Option<(Decimal, i64)>, b: Option<(Decimal, i64)>) -> Option<(Decimal, i64)> {
    a.zip(b).map(|((x, s), (y, t))| (x + y, s.max(t)))
}

/// The lines a period leaves out: `gross_profit` (revenue and cost of
/// revenue), `total_liabilities` (liabilities and equity less equity),
/// `total_debt` (current debt and long-term debt, one alone with the other
/// as zero), `net_debt` (debt less cash) and `free_cash_flow` (operating
/// cash flow and capex, which is negative). Each only where the period does
/// not state it.
#[must_use]
pub fn fallbacks(rows: &[Row]) -> Vec<Row> {
    let mut out = Vec::new();
    for mut stmt in statements(rows) {
        let get = |line| stmt.get(line);
        let negate = |x: Option<(Decimal, i64)>| x.map(|(v, at)| (-v, at));
        let (gross, liabilities, debt, flow) = (
            plus(get(Line::Revenue), get(Line::CostOfRevenue)),
            plus(
                get(Line::TotalLiabilitiesAndEquity),
                negate(get(Line::TotalEquity)),
            ),
            match (get(Line::DebtCurrent), get(Line::LongTermDebt)) {
                (None, None) => None,
                (a, b) => plus(
                    Some(a.unwrap_or((Decimal::ZERO, 0))),
                    Some(b.unwrap_or((Decimal::ZERO, 0))),
                ),
            },
            plus(get(Line::OperatingCashFlow), get(Line::Capex)),
        );
        match stmt.kind {
            FundamentalKind::Income => stmt.fill(&mut out, Line::GrossProfit, gross),
            FundamentalKind::Balance => {
                stmt.fill(&mut out, Line::TotalLiabilities, liabilities);
                stmt.fill(&mut out, Line::TotalDebt, debt);
                let net = plus(
                    stmt.get(Line::TotalDebt),
                    negate(stmt.get(Line::CashAndEquivalents)),
                );
                stmt.fill(&mut out, Line::NetDebt, net);
            }
            _ => stmt.fill(&mut out, Line::FreeCashFlow, flow),
        }
    }
    out
}

/// One `ttm` row per income or cash-flow line: the sum of its four newest
/// discrete quarters, made only when their fiscal quarters are consecutive
/// and the rows hold no `ttm` row of that line; never of `net_margin`, which
/// does not sum. It is knowable when the last of the four is and carries the
/// newest quarter's end, year and quarter.
#[must_use]
pub fn ttm(rows: &[Row]) -> Vec<Row> {
    type Key<'a> = (&'a str, &'a str, &'a str);
    struct Quarter<'a> {
        index: i64,
        stmt: &'a Stmt<'a>,
        value: Decimal,
        at: i64,
    }
    let held: Vec<Key> = rows
        .iter()
        .filter(|r| r.period == Some(Period::Ttm))
        .filter_map(|r| Some((&r.symbol[..], r.kind?.word(), r.line?.word())))
        .collect();
    let stmts = statements(rows);
    let mut by: BTreeMap<Key, (Line, Vec<Quarter>)> = BTreeMap::new();
    for stmt in &stmts {
        let (Some(year), Some(quarter @ 1..=4)) = (stmt.year, stmt.quarter) else {
            continue;
        };
        if stmt.period != Period::Quarterly
            || !matches!(
                stmt.kind,
                FundamentalKind::Income | FundamentalKind::CashFlow
            )
        {
            continue;
        }
        for &(line, value, at) in &stmt.lines {
            if line == Line::NetMargin {
                continue;
            }
            by.entry((stmt.symbol, stmt.kind.word(), line.word()))
                .or_insert_with(|| (line, Vec::new()))
                .1
                .push(Quarter {
                    index: year * 4 + quarter,
                    stmt,
                    value,
                    at,
                });
        }
    }
    let mut out = Vec::new();
    for (key, (line, mut quarters)) in by {
        if held.contains(&key) {
            continue;
        }
        quarters.sort_by_key(|q| (std::cmp::Reverse(q.index), std::cmp::Reverse(q.at)));
        quarters.dedup_by_key(|q| q.index);
        let four = &quarters[..quarters.len().min(4)];
        if four.len() < 4 || four.windows(2).any(|w| w[0].index - w[1].index != 1) {
            continue;
        }
        let newest = four[0].stmt;
        out.push(Row {
            period: Some(Period::Ttm),
            ..newest.row(
                line,
                four.iter().map(|q| q.value).sum(),
                four.iter().map(|q| q.at).max().unwrap_or_default(),
            )
        });
    }
    out
}

/// One `net_margin` line per income period stating none and holding `revenue`
/// and a net income (the consolidated line, else the common shareholders'): net income
/// over revenue, in percent, knowable when the later of the two is.
#[must_use]
pub fn net_margin(rows: &[Row]) -> Vec<Row> {
    statements(rows)
        .into_iter()
        .filter(|s| s.kind == FundamentalKind::Income && s.get(Line::NetMargin).is_none())
        .filter_map(|s| {
            let ((sales, revenue_at), (income, net_at)) = (
                s.get(Line::Revenue)?,
                s.get(Line::NetIncome)
                    .or_else(|| s.get(Line::NetIncomeCommon))?,
            );
            if sales.is_zero() {
                return None;
            }
            Some(s.row(
                Line::NetMargin,
                (income / sales * Decimal::ONE_HUNDRED).round_dp(4),
                revenue_at.max(net_at),
            ))
        })
        .collect()
}

/// The symbols holding a price target.
#[must_use]
pub fn target_symbols(rows: &[Row]) -> Vec<String> {
    let mut symbols: Vec<String> = targets(rows).map(|r| r.symbol.clone()).collect();
    symbols.sort();
    symbols.dedup();
    symbols
}

fn targets(rows: &[Row]) -> impl Iterator<Item = &Row> {
    rows.iter().filter(|r| {
        r.kind == Some(FundamentalKind::Analyst)
            && r.line == Some(Line::TargetPrice)
            && r.value.is_some()
    })
}

/// One `target_upside` line per symbol off its newest-known price target and
/// its `last`: `(target - last) / last` in percent. A symbol with no `last`
/// (or a zero one) has none.
#[must_use]
pub fn target_upside(rows: &[Row], lasts: &HashMap<String, Decimal>) -> Vec<Row> {
    let mut newest: HashMap<&str, &Row> = HashMap::new();
    for row in targets(rows) {
        let held = newest.entry(&row.symbol).or_insert(row);
        if held.knowable_utc < row.knowable_utc {
            *held = row;
        }
    }
    let mut out: Vec<Row> = newest
        .into_iter()
        .filter_map(|(symbol, target)| {
            let last = *lasts.get(symbol)?;
            if last <= Decimal::ZERO {
                return None;
            }
            Some(Row {
                line: Some(Line::TargetUpside),
                value: Some(percent(target.value? - last, last)?),
                unit: Some(Line::TargetUpside.unit()),
                growth_pct: None,
                provider: Some(TAJI.to_string()),
                ..target.clone()
            })
        })
        .collect();
    out.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    out
}

/// One daily close: its day, its value and when it was knowable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Close {
    pub day: NaiveDate,
    pub value: Decimal,
    pub at: i64,
}

/// The closes a symbol's valuation reads: split-adjusted at the read's cut,
/// and split-adjusted and raw at its share count's cover date.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Closes {
    pub cut: Option<Close>,
    pub cover_split: Option<Close>,
    pub cover_raw: Option<Close>,
}

fn over(a: (Decimal, i64), b: (Decimal, i64), scale: Decimal) -> Option<(Decimal, i64)> {
    Some(((a.0.checked_div(b.0)? * scale).round_dp(4), a.1.max(b.1)))
}

/// The newest statement of `kind` at `period` of `symbol`, by period end.
fn newest<'a>(
    stmts: &'a [Stmt<'a>],
    symbol: &str,
    kind: FundamentalKind,
    period: Period,
) -> Option<&'a Stmt<'a>> {
    stmts
        .iter()
        .filter(|s| s.symbol == symbol && s.kind == kind && s.period == period)
        .max_by_key(|s| s.end)
}

/// Each symbol's newest `shares_outstanding` row: its cover date, shares and
/// when it was knowable.
pub fn shares(rows: &[Row]) -> HashMap<&str, (NaiveDate, Decimal, i64)> {
    let mut out: HashMap<&str, (NaiveDate, Decimal, i64)> = HashMap::new();
    for row in rows {
        let (Some(Line::SharesOutstanding), Some(end), Some(value)) =
            (row.line, row.period_end_date, row.value)
        else {
            continue;
        };
        let held = out
            .entry(&row.symbol)
            .or_insert((end, value, row.knowable_utc));
        if (held.0, held.2) < (end, row.knowable_utc) {
            *held = (end, value, row.knowable_utc);
        }
    }
    out
}

/// The `ratios` lines of each symbol in `rows` (statement rows with their
/// fallbacks and `ttm` rows already added). Off the newest `ttm` income and
/// cash-flow periods and the newest quarter's balance, `ttm` rows:
/// `gross_margin`, `operating_margin` and `net_margin` over revenue,
/// `return_on_equity` (net income to common, else consolidated, over equity),
/// `return_on_assets` (consolidated, else common, over assets), each in
/// percent; `current_ratio` and `debt_to_equity`. With a share count and its
/// `closes`, `snapshot` rows ending at the cut's close day: `market_cap`
/// (shares at the cover date's raw close, carried to the cut by the
/// split-adjusted closes, so a split between leaves it unchanged), `pe` and
/// `price_to_free_cash_flow` (none over a non-positive figure),
/// `price_to_sales`, `pb` and `enterprise_value` (plus debt, less cash). Each
/// is knowable at the latest of its inputs.
#[must_use]
pub fn ratios(rows: &[Row], closes: &HashMap<String, Closes>) -> Vec<Row> {
    use FundamentalKind::{Balance, CashFlow, Income};
    let stmts = statements(rows);
    let counts = shares(rows);
    let mut symbols: Vec<&str> = stmts.iter().map(|s| s.symbol).collect();
    symbols.sort_unstable();
    symbols.dedup();
    let mut out = Vec::new();
    for symbol in symbols {
        let income = newest(&stmts, symbol, Income, Period::Ttm);
        let flow = newest(&stmts, symbol, CashFlow, Period::Ttm);
        let sheet = newest(&stmts, symbol, Balance, Period::Quarterly);
        let line = |s: Option<&Stmt>, l| s.and_then(|s| s.get(l));
        // A ratio's two statements in one currency, a valuation's in the
        // closes' US dollars; else null.
        let money = |s: Option<&Stmt>| s.and_then(|s| s.currency);
        let alike = money(income) == money(sheet);
        let priced = |s: Option<&Stmt>, x: Option<(Decimal, i64)>| {
            x.filter(|_| money(s) == Some(Currency::USD))
        };
        let revenue = line(income, Line::Revenue);
        let common = line(income, Line::NetIncomeCommon).or(line(income, Line::NetIncome));
        let consolidated = line(income, Line::NetIncome).or(line(income, Line::NetIncomeCommon));
        // Over negative equity a ratio's sign says the opposite: none.
        let positive = |x: Option<(Decimal, i64)>| x.filter(|(v, _)| *v > Decimal::ZERO);
        let equity = positive(line(sheet, Line::TotalEquity));
        let hundred = Decimal::ONE_HUNDRED;
        let ratio =
            |a: Option<(Decimal, i64)>, b: Option<(Decimal, i64)>, scale| over(a?, b?, scale);
        let mut push = |stmt: Option<&Stmt>, line: Line, figure: Option<(Decimal, i64)>| {
            if let (Some(stmt), Some((value, at))) = (stmt, figure) {
                out.push(Row {
                    kind: Some(FundamentalKind::Ratios),
                    period: Some(Period::Ttm),
                    ..stmt.row(line, value, at)
                });
            }
        };
        push(
            income,
            Line::GrossMargin,
            ratio(line(income, Line::GrossProfit), revenue, hundred),
        );
        push(
            income,
            Line::OperatingMargin,
            ratio(line(income, Line::OperatingIncome), revenue, hundred),
        );
        push(
            income,
            Line::NetMargin,
            ratio(consolidated, revenue, hundred),
        );
        push(
            income,
            Line::ReturnOnEquity,
            ratio(common, equity, hundred).filter(|_| alike),
        );
        push(
            income,
            Line::ReturnOnAssets,
            ratio(consolidated, line(sheet, Line::TotalAssets), hundred).filter(|_| alike),
        );
        push(
            sheet,
            Line::CurrentRatio,
            ratio(
                line(sheet, Line::TotalCurrentAssets),
                line(sheet, Line::TotalCurrentLiabilities),
                Decimal::ONE,
            ),
        );
        push(
            sheet,
            Line::DebtToEquity,
            ratio(line(sheet, Line::TotalDebt), equity, Decimal::ONE),
        );

        let (Some(&(_, count, counted)), Some(c)) = (counts.get(symbol), closes.get(symbol)) else {
            continue;
        };
        let (Some(cut), Some(split), Some(raw)) = (c.cut, c.cover_split, c.cover_raw) else {
            continue;
        };
        let Some(cap) = (count * raw.value * cut.value).checked_div(split.value) else {
            continue;
        };
        let cap = (
            cap.round_dp(2),
            [counted, cut.at, split.at, raw.at]
                .into_iter()
                .max()
                .unwrap_or(counted),
        );
        let ev = match (
            priced(sheet, line(sheet, Line::TotalDebt)),
            priced(sheet, line(sheet, Line::CashAndEquivalents)),
        ) {
            (Some((debt, s)), Some((cash, t))) => {
                Some(((cap.0 + debt - cash).round_dp(2), cap.1.max(s).max(t)))
            }
            _ => None,
        };
        let one = Decimal::ONE;
        for (line, figure) in [
            (Line::MarketCap, Some(cap)),
            (
                Line::Pe,
                ratio(Some(cap), positive(priced(income, common)), one),
            ),
            (Line::Ps, ratio(Some(cap), priced(income, revenue), one)),
            (Line::Pb, ratio(Some(cap), priced(sheet, equity), one)),
            (
                Line::Pfcf,
                ratio(
                    Some(cap),
                    positive(priced(flow, line(flow, Line::FreeCashFlow))),
                    one,
                ),
            ),
            (Line::EnterpriseValue, ev),
        ] {
            let Some((value, at)) = figure else { continue };
            out.push(Row {
                symbol: symbol.to_string(),
                knowable_utc: at,
                kind: Some(FundamentalKind::Ratios),
                period: Some(Period::Snapshot),
                period_end_date: Some(cut.day),
                line: Some(line),
                value: Some(value),
                unit: Some(line.unit()),
                provider: Some(TAJI.to_string()),
                ..Row::default()
            });
        }
    }
    out
}

/// `rows` with the fallbacks, `ttm` rows and `net_margin` lines added,
/// `growth_pct` filled, then the `target_upside` and [`ratios`] lines, a
/// ratio the rows state for the symbol at any period left out.
#[must_use]
pub fn fundamentals(
    mut rows: Vec<Row>,
    lasts: &HashMap<String, Decimal>,
    closes: &HashMap<String, Closes>,
) -> Vec<Row> {
    for derive in [fallbacks, ttm, net_margin] {
        let derived = derive(&rows);
        rows.extend(derived);
    }
    growth(&mut rows);
    let upside = target_upside(&rows, lasts);
    rows.extend(upside);
    let mut ratios = ratios(&rows, closes);
    ratios.retain(|made| {
        !(rows.iter()).any(|r| {
            (r.kind, r.line, &r.symbol) == (made.kind, made.line, &made.symbol) && r.value.is_some()
        })
    });
    rows.extend(ratios);
    rows
}

fn opt(c: Option<&PrimitiveArray<Int64Type>>, i: usize) -> Option<i64> {
    c.filter(|c| !c.is_null(i)).map(|c| c.value(i))
}

fn word(c: Option<&StringArray>, i: usize) -> Option<&str> {
    c.filter(|c| !c.is_null(i)).map(|c| c.value(i))
}

/// A `fundamentals` batch as its rows.
#[must_use]
pub fn rows_of(batch: &RecordBatch) -> Vec<Row> {
    let text = |name: &str| batch.column_by_name(name).map(|c| c.as_string::<i32>());
    let int = |name: &str| {
        batch
            .column_by_name(name)
            .map(|c| c.as_primitive::<Int64Type>())
    };
    let dec = |name: &str| {
        batch
            .column_by_name(name)
            .and_then(|c| c.as_any().downcast_ref::<Decimal128Array>())
    };
    let date = |name: &str| {
        batch
            .column_by_name(name)
            .map(|c| c.as_primitive::<Date32Type>())
    };
    let (symbol, item, kind, period, line, unit, accession, provider) = (
        text("symbol"),
        text("item"),
        text("kind"),
        text("period"),
        text("line"),
        text("unit"),
        text("accession"),
        text("provider"),
    );
    let restated = batch.column_by_name("restated").map(|c| c.as_boolean());
    let (knowable, year, quarter) = (
        int("knowable_utc"),
        int("fiscal_year"),
        int("fiscal_quarter"),
    );
    let (value, growth) = (dec("value"), dec("growth_pct"));
    let end = date("period_end_date");
    (0..batch.num_rows())
        .map(|i| Row {
            symbol: word(symbol, i).unwrap_or_default().to_string(),
            item: word(item, i).unwrap_or_default().to_string(),
            knowable_utc: opt(knowable, i).unwrap_or_default(),
            kind: word(kind, i).and_then(FundamentalKind::of_word),
            period: word(period, i).and_then(Period::of_word),
            period_end_date: end.and_then(|c| {
                if c.is_null(i) {
                    return None;
                }
                NaiveDate::from_num_days_from_ce_opt(c.value(i).checked_add(UNIX_DAY_CE)?)
            }),
            fiscal_year: opt(year, i),
            fiscal_quarter: opt(quarter, i),
            line: word(line, i).and_then(Line::of_word),
            value: value.and_then(|c| dec_at(c, i)),
            unit: word(unit, i).and_then(Unit::of_word),
            growth_pct: growth.and_then(|c| dec_at(c, i)),
            accession: word(accession, i).map(str::to_string),
            restated: restated.filter(|c| !c.is_null(i)).map(|c| c.value(i)),
            provider: word(provider, i).map(str::to_string),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_brokerage::reference::fundamentals;

    fn d(s: &str) -> Decimal {
        s.parse().expect("a decimal")
    }

    fn on(y: i32, m: u32, day: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(y, m, day)
    }

    fn row(line: Line, period: Period, end: Option<NaiveDate>, value: &str, at: i64) -> Row {
        Row {
            symbol: "AAPL".into(),
            knowable_utc: at,
            kind: Some(FundamentalKind::Income),
            period: Some(period),
            period_end_date: end,
            line: Some(line),
            value: Some(d(value)),
            unit: Some(Unit::USD),
            ..Row::default()
        }
    }

    fn growth_of(rows: &mut [Row]) -> Vec<Option<Decimal>> {
        growth(rows);
        rows.iter().map(|r| r.growth_pct).collect()
    }

    /// The window's `growth([100, 110, null, 99], 1)`: a year on year, null
    /// where either is missing (no row) or the base is zero.
    #[test]
    fn annual_growth_is_the_change_on_the_year_before() {
        let year = |y, v| row(Line::Revenue, Period::Annual, on(y, 12, 31), v, 1);
        let mut rows = [year(2021, "100"), year(2022, "110"), year(2024, "99")];
        assert_eq!(growth_of(&mut rows), [None, Some(d("10")), None]);
        let mut rows = [year(2021, "0"), year(2022, "5")];
        assert_eq!(growth_of(&mut rows), [None, None]);
    }

    /// A quarter compares with the same quarter a year back, never the one
    /// before it; a 52/53-week year's end may drift by days.
    #[test]
    fn quarterly_growth_steps_four_quarters() {
        let q = |y, m, day, v| row(Line::Revenue, Period::Quarterly, on(y, m, day), v, 1);
        let mut rows = [
            q(2024, 3, 30, "100"),
            q(2024, 6, 29, "120"),
            q(2024, 9, 28, "130"),
            q(2024, 12, 28, "140"),
            q(2025, 3, 29, "110"),
            q(2025, 6, 28, "90"),
        ];
        assert_eq!(
            growth_of(&mut rows),
            [None, None, None, None, Some(d("10")), Some(d("-25"))]
        );
    }

    /// A cost is negative on every source, so growth divides by the base's
    /// magnitude: costs growing is a falling (more negative) figure.
    #[test]
    fn growth_over_a_negative_base_uses_its_magnitude() {
        let year = |y, v| row(Line::CostOfRevenue, Period::Annual, on(y, 12, 31), v, 1);
        let mut rows = [year(2021, "-100"), year(2022, "-110")];
        assert_eq!(growth_of(&mut rows), [None, Some(d("-10"))]);
    }

    #[test]
    fn growth_matches_by_line_period_and_symbol() {
        let mut rows = [
            row(Line::Revenue, Period::Annual, on(2021, 12, 31), "100", 1),
            row(Line::GrossProfit, Period::Annual, on(2022, 12, 31), "50", 1),
            row(Line::Revenue, Period::Ttm, on(2022, 12, 31), "100", 1),
            Row {
                kind: Some(FundamentalKind::Ratios),
                ..row(Line::Pe, Period::Annual, on(2022, 12, 31), "4", 1)
            },
        ];
        assert_eq!(growth_of(&mut rows), [None, None, None, None]);
    }

    #[test]
    fn net_margin_is_net_income_over_revenue_knowable_at_the_later() {
        let end = on(2024, 12, 31);
        let rows = [
            row(Line::Revenue, Period::Annual, end, "400", 5),
            row(Line::NetIncome, Period::Annual, end, "100", 9),
            row(Line::NetIncomeCommon, Period::Annual, end, "90", 7),
            row(Line::Revenue, Period::Annual, on(2023, 12, 31), "400", 5),
            row(
                Line::NetIncomeCommon,
                Period::Annual,
                on(2023, 12, 31),
                "90",
                7,
            ),
            row(Line::Revenue, Period::Annual, on(2022, 12, 31), "0", 5),
            row(Line::NetIncome, Period::Annual, on(2022, 12, 31), "9", 5),
            row(Line::Revenue, Period::Annual, on(2021, 12, 31), "400", 5),
        ];
        let margins = net_margin(&rows);
        let got: Vec<_> = margins
            .iter()
            .map(|r| (r.period_end_date, r.value, r.knowable_utc, r.unit, r.line))
            .collect();
        assert_eq!(
            got,
            [
                (
                    end,
                    Some(d("25")),
                    9,
                    Some(Unit::Percent),
                    Some(Line::NetMargin)
                ),
                (
                    on(2023, 12, 31),
                    Some(d("22.5")),
                    7,
                    Some(Unit::Percent),
                    Some(Line::NetMargin)
                ),
            ]
        );
    }

    /// A statement line of `kind` in fiscal quarter `quarter` of `year`.
    fn stmt(
        kind: FundamentalKind,
        period: Period,
        (year, quarter): (i64, i64),
        line: Line,
        value: &str,
        at: i64,
    ) -> Row {
        let month = u32::try_from(quarter * 3).expect("a month");
        Row {
            kind: Some(kind),
            fiscal_year: Some(year),
            fiscal_quarter: Some(quarter),
            unit: Some(line.unit()),
            ..row(
                line,
                period,
                on(i32::try_from(year).expect("a year"), month, 28),
                value,
                at,
            )
        }
    }

    fn got(rows: &[Row]) -> Vec<(Line, Decimal, i64)> {
        rows.iter()
            .map(|r| (r.line.unwrap(), r.value.unwrap(), r.knowable_utc))
            .collect()
    }

    #[test]
    fn a_missing_gross_profit_is_revenue_less_cost_knowable_at_the_later() {
        use FundamentalKind::Income;
        let q = |quarter, line, value, at| {
            stmt(Income, Period::Quarterly, (2025, quarter), line, value, at)
        };
        let rows = [
            q(1, Line::Revenue, "100", 5),
            q(1, Line::CostOfRevenue, "-60", 8),
            q(2, Line::Revenue, "100", 5),
            q(2, Line::CostOfRevenue, "-60", 6),
            q(2, Line::GrossProfit, "41", 6),
            q(3, Line::Revenue, "100", 5),
        ];
        let filled = fallbacks(&rows);
        assert_eq!(got(&filled), [(Line::GrossProfit, d("40"), 8)]);
        assert_eq!(
            (filled[0].fiscal_quarter, filled[0].unit),
            (Some(1), Some(Unit::USD))
        );
    }

    #[test]
    fn balance_fallbacks_fill_only_what_the_period_leaves_out() {
        use FundamentalKind::Balance;
        let q = |line, value, at| stmt(Balance, Period::Quarterly, (2025, 1), line, value, at);
        let rows = [
            q(Line::TotalLiabilitiesAndEquity, "331", 4),
            q(Line::TotalEquity, "67", 7),
            q(Line::DebtCurrent, "5", 2),
            q(Line::LongTermDebt, "90", 3),
            q(Line::CashAndEquivalents, "36", 9),
        ];
        assert_eq!(
            got(&fallbacks(&rows)),
            [
                (Line::TotalLiabilities, d("264"), 7),
                (Line::TotalDebt, d("95"), 3),
                (Line::NetDebt, d("59"), 9),
            ]
        );
        let stated = [rows.as_slice(), &[q(Line::TotalLiabilities, "1", 4)]].concat();
        assert!(
            !got(&fallbacks(&stated))
                .iter()
                .any(|r| r.0 == Line::TotalLiabilities)
        );

        // One debt line alone is the total; neither is no total and no net.
        let alone = [
            q(Line::LongTermDebt, "90", 3),
            q(Line::CashAndEquivalents, "36", 4),
        ];
        assert_eq!(
            got(&fallbacks(&alone)),
            [(Line::TotalDebt, d("90"), 3), (Line::NetDebt, d("54"), 4)]
        );
        assert!(fallbacks(&[q(Line::CashAndEquivalents, "36", 4)]).is_empty());
    }

    #[test]
    fn free_cash_flow_is_operating_cash_flow_plus_the_negative_capex() {
        use FundamentalKind::CashFlow;
        let q = |line, value, at| stmt(CashFlow, Period::Annual, (2025, 4), line, value, at);
        let rows = [
            q(Line::OperatingCashFlow, "120", 3),
            q(Line::Capex, "-9", 5),
        ];
        assert_eq!(got(&fallbacks(&rows)), [(Line::FreeCashFlow, d("111"), 5)]);
        assert!(fallbacks(&rows[..1]).is_empty());
    }

    #[test]
    fn four_consecutive_quarters_sum_to_a_ttm_row_at_the_newest() {
        use FundamentalKind::Income;
        let q = |year, quarter, value, at| {
            stmt(
                Income,
                Period::Quarterly,
                (year, quarter),
                Line::Revenue,
                value,
                at,
            )
        };
        let rows = [
            q(2024, 3, "1", 10),
            q(2024, 4, "2", 20),
            q(2025, 1, "3", 30),
            q(2025, 2, "4", 40),
            q(2025, 2, "5", 45),
            q(2023, 1, "1000", 1),
        ];
        let sums = ttm(&rows);
        assert_eq!(got(&sums), [(Line::Revenue, d("11"), 45)]);
        let t = &sums[0];
        assert_eq!(
            (
                t.period,
                t.period_end_date,
                t.fiscal_year,
                t.fiscal_quarter,
                t.kind
            ),
            (
                Some(Period::Ttm),
                on(2025, 6, 28),
                Some(2025),
                Some(2),
                Some(Income)
            )
        );
        assert_eq!(t.unit, Some(Unit::USD));
    }

    #[test]
    fn a_gap_in_the_quarters_gives_no_ttm_and_a_stored_ttm_is_kept() {
        use FundamentalKind::{Balance, Income};
        let q = |quarter, line| stmt(Income, Period::Quarterly, (2025, quarter), line, "1", 1);
        let gap = [
            q(1, Line::Revenue),
            q(2, Line::Revenue),
            q(4, Line::Revenue),
            stmt(Income, Period::Quarterly, (2026, 1), Line::Revenue, "1", 1),
        ];
        assert!(ttm(&gap).is_empty(), "never a sum of three");
        let run = [
            q(1, Line::Revenue),
            q(2, Line::Revenue),
            q(3, Line::Revenue),
            q(4, Line::Revenue),
            q(1, Line::CostOfRevenue),
            q(2, Line::CostOfRevenue),
            q(3, Line::CostOfRevenue),
            q(4, Line::CostOfRevenue),
            stmt(Income, Period::Ttm, (2025, 4), Line::Revenue, "9", 1),
        ];
        assert_eq!(
            got(&ttm(&run)),
            [(Line::CostOfRevenue, d("4"), 1)],
            "only the line without a ttm row"
        );
        let sheet = |quarter| {
            stmt(
                Balance,
                Period::Quarterly,
                (2025, quarter),
                Line::TotalAssets,
                "1",
                1,
            )
        };
        assert!(ttm(&[sheet(1), sheet(2), sheet(3), sheet(4)]).is_empty());
    }

    #[test]
    fn fundamentals_orders_fallbacks_then_ttm_then_margin_then_growth() {
        use FundamentalKind::Income;
        let q = |year, quarter, line, value, at| {
            stmt(Income, Period::Quarterly, (year, quarter), line, value, at)
        };
        let mut rows = Vec::new();
        for (i, (year, quarter)) in [(2024, 1), (2024, 2), (2024, 3), (2024, 4), (2025, 1)]
            .into_iter()
            .enumerate()
        {
            let at = 10 + i64::try_from(i).unwrap();
            rows.push(q(year, quarter, Line::Revenue, "100", at));
            rows.push(q(year, quarter, Line::CostOfRevenue, "-60", at));
            rows.push(q(year, quarter, Line::NetIncome, "10", at));
        }
        let all = fundamentals(rows, &HashMap::new(), &HashMap::new());
        let find = |line, period| {
            all.iter()
                .filter(|r| {
                    r.line == Some(line) && r.period == Some(period) && r.fiscal_year == Some(2025)
                })
                .collect::<Vec<_>>()
        };
        let gross = find(Line::GrossProfit, Period::Quarterly);
        assert_eq!(
            (gross[0].value, gross[0].growth_pct),
            (Some(d("40")), Some(d("0")))
        );
        let sum = find(Line::Revenue, Period::Ttm);
        assert_eq!((sum[0].value, sum[0].growth_pct), (Some(d("400")), None));
        let gross_ttm = find(Line::GrossProfit, Period::Ttm);
        assert_eq!(gross_ttm[0].value, Some(d("160")));
        let margin = find(Line::NetMargin, Period::Ttm);
        assert_eq!(
            (margin[0].value, margin[0].growth_pct),
            (Some(d("10")), None)
        );
        let margin = find(Line::NetMargin, Period::Quarterly);
        assert_eq!(
            (margin[0].value, margin[0].growth_pct),
            (Some(d("10")), None)
        );
    }

    #[test]
    fn target_upside_is_the_target_over_last_for_the_newest_target() {
        let target = |v, at| Row {
            kind: Some(FundamentalKind::Analyst),
            period: Some(Period::Snapshot),
            ..row(Line::TargetPrice, Period::Snapshot, None, v, at)
        };
        let rows = [target("100", 1), target("250", 2)];
        let held = HashMap::from([("AAPL".to_string(), d("200"))]);
        let up = target_upside(&rows, &held);
        assert_eq!(up.len(), 1);
        assert_eq!(
            (up[0].line, up[0].value, up[0].unit, up[0].knowable_utc),
            (
                Some(Line::TargetUpside),
                Some(d("25")),
                Some(Unit::Percent),
                2
            )
        );
        assert_eq!(target_symbols(&rows), ["AAPL"]);
        assert!(target_upside(&rows, &HashMap::new()).is_empty());
        let zero = HashMap::from([("AAPL".to_string(), Decimal::ZERO)]);
        assert!(target_upside(&rows, &zero).is_empty());
    }

    /// A year's `ttm` income and cash flow at fiscal 2025 Q2, the quarter's
    /// balance, and 1,000 shares counted on 2025-07-18, each knowable at its
    /// own instant (the shares last, at 50).
    fn valued() -> Vec<Row> {
        use FundamentalKind::{Balance, CashFlow, Income};
        let ttm = |kind, line, value, at| stmt(kind, Period::Ttm, (2025, 2), line, value, at);
        let sheet = |line, value, at| stmt(Balance, Period::Quarterly, (2025, 2), line, value, at);
        vec![
            ttm(Income, Line::Revenue, "1000", 10),
            ttm(Income, Line::GrossProfit, "400", 11),
            ttm(Income, Line::OperatingIncome, "300", 12),
            ttm(Income, Line::NetIncome, "200", 13),
            ttm(Income, Line::NetIncomeCommon, "190", 14),
            ttm(CashFlow, Line::FreeCashFlow, "250", 15),
            // The year before: never the newest.
            stmt(Income, Period::Ttm, (2024, 2), Line::Revenue, "1", 1),
            sheet(Line::TotalEquity, "500", 20),
            sheet(Line::TotalAssets, "2000", 21),
            sheet(Line::TotalCurrentAssets, "300", 22),
            sheet(Line::TotalCurrentLiabilities, "200", 23),
            sheet(Line::TotalDebt, "400", 24),
            sheet(Line::CashAndEquivalents, "100", 25),
            Row {
                kind: Some(FundamentalKind::Ratios),
                unit: Some(Unit::Shares),
                ..row(
                    Line::SharesOutstanding,
                    Period::Snapshot,
                    on(2025, 7, 18),
                    "1000",
                    50,
                )
            },
        ]
    }

    fn close(day: Option<NaiveDate>, value: &str, at: i64) -> Option<Close> {
        Some(Close {
            day: day.expect("a day"),
            value: d(value),
            at,
        })
    }

    /// Split-adjusted 20 at the cut on 2025-10-24 (knowable at 60), 20 and
    /// raw 20 at the cover date: no split between.
    fn unsplit() -> HashMap<String, Closes> {
        HashMap::from([(
            "AAPL".to_string(),
            Closes {
                cut: close(on(2025, 10, 24), "20", 60),
                cover_split: close(on(2025, 7, 18), "20", 40),
                cover_raw: close(on(2025, 7, 18), "20", 41),
            },
        )])
    }

    fn lines(rows: &[Row]) -> Vec<(Line, Decimal, i64)> {
        let mut got = got(rows);
        got.sort_by_key(|(line, ..)| line.word());
        got
    }

    /// Debt 400 over equity −20 is −20: it would rank least indebted.
    #[test]
    fn negative_equity_has_no_ratio_over_it() {
        let mut rows = valued();
        let equity = rows
            .iter_mut()
            .find(|r| r.line == Some(Line::TotalEquity))
            .unwrap();
        equity.value = Some(d("-20"));
        let lines: Vec<Line> = lines(&ratios(&rows, &unsplit()))
            .into_iter()
            .map(|(line, ..)| line)
            .collect();
        for over in [Line::DebtToEquity, Line::ReturnOnEquity, Line::Pb] {
            assert!(!lines.contains(&over), "{over:?}");
        }
        assert!(lines.contains(&Line::CurrentRatio) && lines.contains(&Line::Pe));
    }

    #[test]
    fn each_ratio_is_its_formula_knowable_at_its_latest_input() {
        let rows = ratios(&valued(), &unsplit());
        assert!(
            rows.iter().all(
                |r| r.kind == Some(FundamentalKind::Ratios) && r.unit == r.line.map(Line::unit)
            )
        );
        let mut want = vec![
            (Line::GrossMargin, d("40"), 11),
            (Line::OperatingMargin, d("30"), 12),
            (Line::NetMargin, d("20"), 13),
            // Net income to common over equity; consolidated over assets.
            (Line::ReturnOnEquity, d("38"), 20),
            (Line::ReturnOnAssets, d("10"), 21),
            (Line::CurrentRatio, d("1.5"), 23),
            (Line::DebtToEquity, d("0.8"), 24),
            // 1,000 shares at 20.
            (Line::MarketCap, d("20000"), 60),
            (Line::Pe, d("105.2632"), 60),
            (Line::Ps, d("20"), 60),
            (Line::Pb, d("40"), 60),
            (Line::Pfcf, d("80"), 60),
            (Line::EnterpriseValue, d("20300"), 60),
        ];
        want.sort_by_key(|(line, ..)| line.word());
        assert_eq!(lines(&rows), want);
        let ttm = rows
            .iter()
            .find(|r| r.line == Some(Line::ReturnOnEquity))
            .unwrap();
        assert_eq!(
            (ttm.period, ttm.period_end_date, ttm.fiscal_quarter),
            (Some(Period::Ttm), on(2025, 6, 28), Some(2))
        );
        let cap = rows
            .iter()
            .find(|r| r.line == Some(Line::MarketCap))
            .unwrap();
        assert_eq!(
            (cap.period, cap.period_end_date, cap.fiscal_year),
            (Some(Period::Snapshot), on(2025, 10, 24), None)
        );

        // The shares known after every close: the valuation is knowable then.
        let mut late = valued();
        late.last_mut().unwrap().knowable_utc = 99;
        let late = ratios(&late, &unsplit());
        assert!(
            late.iter()
                .filter(|r| r.period == Some(Period::Snapshot))
                .all(|r| r.knowable_utc == 99)
        );
    }

    /// A 4-for-1 split after the cover date: the split-adjusted cover close
    /// is a quarter of the raw one, the cut's close a quarter of the price
    /// before it, and the market cap is unchanged.
    #[test]
    fn a_split_between_the_cover_date_and_the_cut_leaves_market_cap_unchanged() {
        let split = HashMap::from([(
            "AAPL".to_string(),
            Closes {
                cut: close(on(2025, 10, 24), "5", 60),
                cover_split: close(on(2025, 7, 18), "5", 40),
                cover_raw: close(on(2025, 7, 18), "20", 41),
            },
        )]);
        let cap = |closes| {
            ratios(&valued(), closes)
                .into_iter()
                .find(|r| r.line == Some(Line::MarketCap))
                .and_then(|r| r.value)
        };
        assert_eq!(cap(&split), Some(d("20000")));
        assert_eq!(cap(&split), cap(&unsplit()));
    }

    /// `pe` and `price_to_free_cash_flow` are none over a loss or a cash
    /// burn; no close or no share count is no valuation, the `ttm` ratios
    /// kept.
    #[test]
    fn a_nonpositive_earnings_or_cash_flow_has_no_multiple_and_no_close_no_valuation() {
        let mut losing = valued();
        for r in &mut losing {
            if matches!(
                r.line,
                Some(Line::NetIncome | Line::NetIncomeCommon | Line::FreeCashFlow)
            ) {
                r.value = Some(d("-5"));
            }
        }
        let rows = ratios(&losing, &unsplit());
        let has = |rows: &[Row], line| rows.iter().any(|r| r.line == Some(line));
        assert!(has(&rows, Line::MarketCap));
        assert!(!has(&rows, Line::Pe) && !has(&rows, Line::Pfcf));
        assert!(has(&rows, Line::ReturnOnEquity));
        let mut zero = valued();
        zero.iter_mut()
            .filter(|r| r.line == Some(Line::NetIncomeCommon))
            .for_each(|r| r.value = Some(Decimal::ZERO));
        assert!(!has(&ratios(&zero, &unsplit()), Line::Pe));

        let mut no_cut = unsplit();
        no_cut.get_mut("AAPL").unwrap().cut = None;
        for closes in [HashMap::new(), no_cut] {
            let rows = ratios(&valued(), &closes);
            assert!(rows.iter().all(|r| r.period == Some(Period::Ttm)));
            assert_eq!(rows.len(), 7);
        }
        let unshared: Vec<Row> = valued()
            .into_iter()
            .filter(|r| r.line != Some(Line::SharesOutstanding))
            .collect();
        assert_eq!(ratios(&unshared, &unsplit()).len(), 7);
    }

    /// Statements in yen against US-dollar closes: the margins and returns
    /// stand, in percent; the market cap stands in dollars; every multiple
    /// and the enterprise value are null. A derived money line is in yen.
    #[test]
    fn a_ratio_across_currencies_is_null() {
        let jpy = Unit::Money(Currency::of_code("jpy").unwrap());
        let yen: Vec<Row> = valued()
            .into_iter()
            .map(|r| Row {
                unit: r.unit.filter(|u| u.currency().is_none()).or(Some(jpy)),
                ..r
            })
            .collect();
        let rows = ratios(&yen, &unsplit());
        let has = |line| rows.iter().any(|r| r.line == Some(line));
        assert!(has(Line::ReturnOnEquity) && has(Line::GrossMargin) && has(Line::MarketCap));
        for line in [
            Line::Pe,
            Line::Ps,
            Line::Pb,
            Line::Pfcf,
            Line::EnterpriseValue,
        ] {
            assert!(!has(line), "{line:?}");
        }
        let cap = rows
            .iter()
            .find(|r| r.line == Some(Line::MarketCap))
            .unwrap();
        assert_eq!(cap.unit, Some(Unit::USD));
        let net: Vec<Row> = fallbacks(&yen);
        assert!(net.iter().all(|r| r.unit == Some(jpy)), "{net:?}");
        assert!(!net.is_empty());
    }

    fn stated(row: Row) -> Row {
        Row {
            provider: Some("vendor".into()),
            ..row
        }
    }

    /// `line`'s rows of `period` as `(value, provider)`.
    fn whose(rows: &[Row], line: Line, period: Period) -> Vec<(Decimal, &str)> {
        rows.iter()
            .filter(|r| r.line == Some(line) && r.period == Some(period))
            .map(|r| (r.value.unwrap(), r.provider.as_deref().unwrap()))
            .collect()
    }

    /// With none stated, every row added is Taji's by name: the fallbacks, the
    /// `ttm` sums, the margins and the ratios; the vendor's rows keep its.
    #[test]
    fn a_figure_taji_works_out_names_taji() {
        let rows: Vec<Row> = valued().into_iter().map(stated).collect();
        let given = rows.len();
        let all = fundamentals(rows, &HashMap::new(), &unsplit());
        let (kept, made) = all.split_at(given);
        assert!(kept.iter().all(|r| r.provider.as_deref() == Some("vendor")));
        assert!(made.iter().all(|r| r.provider.as_deref() == Some(TAJI)));
        assert_eq!(
            whose(&all, Line::ReturnOnEquity, Period::Ttm),
            [(d("38"), TAJI)]
        );
        assert_eq!(
            whose(&all, Line::Pe, Period::Snapshot),
            [(d("105.2632"), TAJI)]
        );
        let target = stated(Row {
            kind: Some(FundamentalKind::Analyst),
            ..row(Line::TargetPrice, Period::Snapshot, None, "250", 2)
        });
        let lasts = HashMap::from([("AAPL".to_string(), d("200"))]);
        let all = fundamentals(vec![target], &lasts, &HashMap::new());
        assert_eq!(
            whose(&all, Line::TargetPrice, Period::Snapshot),
            [(d("250"), "vendor")]
        );
        assert_eq!(
            whose(&all, Line::TargetUpside, Period::Snapshot),
            [(d("25"), TAJI)]
        );
    }

    /// A ratio the vendor states, at whatever period, leaves Taji's out; one
    /// it does not, and another symbol's, is Taji's.
    #[test]
    fn a_stated_ratio_leaves_tajis_out() {
        let ratio = |symbol: &str, line, value| {
            stated(Row {
                symbol: symbol.into(),
                kind: Some(FundamentalKind::Ratios),
                ..row(line, Period::Snapshot, on(2025, 10, 24), value, 70)
            })
        };
        let mut rows: Vec<Row> = valued().into_iter().map(stated).collect();
        rows.push(ratio("AAPL", Line::Pe, "99"));
        rows.push(ratio("AAPL", Line::ReturnOnEquity, "41"));
        rows.push(ratio("MSFT", Line::Pb, "7"));
        let all = fundamentals(rows, &HashMap::new(), &unsplit());
        let of = |line| -> Vec<(&str, Decimal, &str)> {
            all.iter()
                .filter(|r| r.kind == Some(FundamentalKind::Ratios) && r.line == Some(line))
                .map(|r| {
                    (
                        r.symbol.as_str(),
                        r.value.unwrap(),
                        r.provider.as_deref().unwrap(),
                    )
                })
                .collect()
        };
        assert_eq!(of(Line::Pe), [("AAPL", d("99"), "vendor")]);
        assert_eq!(of(Line::ReturnOnEquity), [("AAPL", d("41"), "vendor")]);
        assert_eq!(
            of(Line::Pb),
            [("MSFT", d("7"), "vendor"), ("AAPL", d("40"), TAJI)]
        );
    }

    /// A vendor's `ttm` revenue stands over the four quarters' sum; a line it
    /// states none of is summed, and the two are one period, whatever fiscal
    /// quarter the vendor labels it, so a margin reads both.
    #[test]
    fn a_stated_ttm_stands_and_shares_its_period_with_a_summed_line() {
        use FundamentalKind::Income;
        let mut rows = Vec::new();
        for quarter in 1..=4 {
            for (line, value) in [(Line::Revenue, "100"), (Line::OperatingIncome, "30")] {
                rows.push(stated(stmt(
                    Income,
                    Period::Quarterly,
                    (2025, quarter),
                    line,
                    value,
                    10,
                )));
            }
        }
        rows.push(stated(Row {
            fiscal_quarter: None,
            ..stmt(Income, Period::Ttm, (2025, 4), Line::Revenue, "480", 11)
        }));
        let all = fundamentals(rows, &HashMap::new(), &HashMap::new());
        assert_eq!(
            whose(&all, Line::Revenue, Period::Ttm),
            [(d("480"), "vendor")]
        );
        assert_eq!(
            whose(&all, Line::OperatingIncome, Period::Ttm),
            [(d("120"), TAJI)]
        );
        assert_eq!(
            whose(&all, Line::OperatingMargin, Period::Ttm),
            [(d("25"), TAJI)]
        );
    }

    /// A stated margin is no second one, and four quarters' margins are no
    /// year's.
    #[test]
    fn a_margin_is_stated_once_and_never_summed() {
        use FundamentalKind::Income;
        let q = |quarter, line, value| {
            stated(stmt(
                Income,
                Period::Quarterly,
                (2025, quarter),
                line,
                value,
                1,
            ))
        };
        let mut rows: Vec<Row> = (1..=4).map(|n| q(n, Line::NetMargin, "20")).collect();
        rows.push(q(4, Line::Revenue, "100"));
        rows.push(q(4, Line::NetIncome, "25"));
        assert!(ttm(&rows).is_empty());
        assert!(net_margin(&rows).is_empty());
    }

    /// A stated surprise stands, each figure alone; Taji fills the rest, a
    /// revenue surprise only off one provider's pair.
    #[test]
    fn a_stated_surprise_stands_and_taji_fills_the_rest() {
        use taji_brokerage::reference::earnings;
        let pair = |estimate: &str, actual: &str| earnings::Row {
            eps_estimate: Some(d("2")),
            eps_actual: Some(d("2.5")),
            revenue_estimate: Some(d("100")),
            revenue_actual: Some(d("110")),
            revenue_estimate_provider: Some(estimate.into()),
            revenue_actual_provider: Some(actual.into()),
            ..earnings::Row::default()
        };
        let mut rows = [
            earnings::Row {
                eps_surprise_pct: Some(d("24.9")),
                revenue_surprise: Some(d("11")),
                revenue_surprise_pct: Some(d("11.1")),
                ..pair("vendor", "vendor")
            },
            pair("vendor", "vendor"),
            pair("vendor", "other"),
        ];
        surprise(&mut rows);
        let got: Vec<_> = rows
            .iter()
            .map(|r| {
                [
                    r.eps_surprise,
                    r.eps_surprise_pct,
                    r.revenue_surprise,
                    r.revenue_surprise_pct,
                ]
            })
            .collect();
        let some = |s| Some(d(s));
        assert_eq!(
            got,
            [
                [some("0.5"), some("24.9"), some("11"), some("11.1")],
                [some("0.5"), some("25"), some("10"), some("10")],
                [some("0.5"), some("25"), None, None],
            ]
        );
    }

    #[test]
    fn the_batch_round_trips_through_rows() {
        let rows = vec![
            Row {
                fiscal_year: Some(2024),
                fiscal_quarter: Some(4),
                ..row(
                    Line::Revenue,
                    Period::Quarterly,
                    on(1969, 12, 28),
                    "-1.5",
                    3,
                )
            },
            row(Line::Revenue, Period::Annual, None, "2", 4),
        ];
        let batch = fundamentals::to_batch(&rows).expect("rows");
        assert_eq!(rows_of(&batch), rows);
    }
}
