// A symbol's financials: the kernel's `get/fundamentals` lines (`kind`, `period`, `line`, `value`, `growth_pct`) laid
// out as statement rows, each period's line its newest-known row (Latest) or its oldest (As first reported). Every
// figure is the kernel's; the window only selects and places it. The rows are
// `state`'s Arrow decode (`FundamentalRow`): decimals exact text, `knowable_utc` UTC seconds, a period end its day.
import { figure, type Unit } from "./Chart";
import { decimalNumber } from "../state/arrow";
import type { FundamentalRow } from "../state/rows";

/** One vintage of a line: its value, when it was knowable (UTC seconds) and the filing it was read from. */
export type Vintage = { value: number | null; known: number; accession: string | null };
/** A cell whose newest row the kernel marks `restated`: the line as first reported and as restated. */
export type Restated = { first: Vintage; latest: Vintage };

/** A table row: its values one per period, then the last column's (TTM, Current) where the table has one. `color` puts
 *  it in the chart, its series' colour; `growth` the YoY line under it, one per period (the kernel's `growth_pct`);
 *  `restated` one per value where some cell is restated; `providers` each value's provider (the row's `provider`);
 *  `group` is a section label row. */
export type Line = { name: string; values: (number | null)[]; unit?: Unit; color?: number; growth?: (number | null)[]; restated?: (Restated | null)[]; providers?: (string | null)[]; group?: true; children?: Line[] };

/** Periods label the columns (`2025`, `Q3 '26`), `ends` their period-end line (`Dec 2025`), `dates` their period end
 *  (`2025-12-31`), `accessions` the filing that first reported each where the rows name one; `margin` the net margin in
 *  percent, one per period then the last column's (the kernel's `net_margin` line); `currency` the money rows' code
 *  (`JPY`), absent where none is money, null where a money row states none. */
export type Table = { periods: string[]; ends?: string[]; dates?: string[]; opens?: number; accessions?: (string | null)[]; last?: string; lines: Line[]; margin?: (number | null)[]; currency?: string | null };

/** `vintaged` where the rows carry the kernel's `restated` (every vintage a filing source keeps), so As first reported can show. */
export type Pair = { annual: Table; quarterly: Table; vintaged: boolean };

/** Which vintage of each period's line a statement shows. */
export type Basis = "latest" | "first";

/** `income` the served income statement, `target` the kernel's 1 year price target and its upside (the two from one row); null where the answer holds none. */
export type Financials = { income: Pair | null; target: Target | null };
export type Target = { price: number; upside: number };

/** A `get/fundamentals` row: one line of one period, `value` and `growth_pct` the kernel's decimals as text. */
type Row = FundamentalRow;
const num = decimalNumber;
/** A period end (`YYYY-MM-DD`) in ms. */
const endOf = (row: Row): number | null => {
  const ms = typeof row.period_end_date === "string" ? Date.parse(row.period_end_date) : NaN;
  return Number.isFinite(ms) ? ms : null;
};

/** A table row off the kernel's lines: the first of `ids` a period holds, its chart colour, the rows it opens. */
type Spec = [name: string, ids: string[], color?: number, parts?: Spec[]];

/** The kernel's income lines as the income rows; growth rows are charted in this order. Costs arrive negative. */
const INCOME: Spec[] = [
  ["Total revenue", ["revenue"], 0],
  ["Cost of goods sold", ["cost_of_revenue"]],
  ["Gross profit", ["gross_profit"], 1],
  ["Operating expenses (excl. COGS)", ["total_operating_expenses"]],
  ["Operating income", ["operating_income"], 2],
  ["Non-operating income (total)", ["total_other_income_expense"]],
  ["Pretax income", ["income_before_income_taxes"], 3],
  ["Equity in earnings", ["equity_in_affiliates"]],
  ["Taxes", ["income_taxes"]],
  ["Non-controlling/minority interest", ["noncontrolling_interest"]],
  ["Discontinued operations", ["discontinued_operations"]],
  ["Net income", ["consolidated_net_income_loss", "net_income_loss_attributable_common_shareholders"], 4],
  ["Preferred dividends", ["preferred_stock_dividends_declared"]],
];

const entry = (name: string, id: string, parts?: Spec[]): Spec => [name, [id], undefined, parts];

/** The balance sheet tree over the lines a provider serves; a row none serves is not listed, its
 *  served rows under its nearest listed parent (the filing source's § Fundamentals on its plugin page). */
const BALANCE: Spec[] = [
  [
    "Total assets",
    ["total_assets"],
    0,
    [
      entry("Total current assets", "total_current_assets", [
        entry("Cash & equivalents", "cash_and_equivalents"),
        entry("Short term investments", "short_term_investments"),
        entry("Accounts receivable (trade, net)", "accounts_receivable"),
        entry("Other receivables", "other_receivables"),
        entry("Total inventory", "inventories"),
        entry("Other current assets (total)", "other_current_assets"),
      ]),
      entry("Total non-current assets", "total_non_current_assets", [
        entry("Long term investments", "long_term_investments"),
        entry("Net property/plant/equipment", "property_plant_equipment_net"),
        entry("Deferred tax assets", "deferred_tax_assets"),
        entry("Goodwill (net)", "goodwill"),
        entry("Other intangibles (net)", "intangible_assets_net"),
        entry("Other long term assets (total)", "other_non_current_assets"),
      ]),
    ],
  ],
  [
    "Total liabilities",
    ["total_liabilities"],
    1,
    [
      entry("Total current liabilities", "total_current_liabilities", [
        entry("Short term debt", "debt_current", [
          entry("Current portion of LT debt and capital leases", "current_portion_of_long_term_debt"),
          entry("Short term debt (excl. current portion of LT debt)", "short_term_borrowings"),
        ]),
        entry("Accounts payable", "accounts_payable"),
        entry("Income tax payable", "income_tax_payable"),
        entry("Accrued payroll", "accrued_payroll"),
        entry("Deferred income (current)", "deferred_revenue_current"),
        entry("Other current liabilities", "other_current_liabilities"),
      ]),
      entry("Total non-current liabilities", "total_non_current_liabilities", [
        entry("Long term debt", "long_term_debt_and_capital_lease_obligations", [entry("Operating lease liabilities", "operating_lease_liabilities")]),
        entry("Deferred tax liabilities", "deferred_tax_liabilities"),
        entry("Other non-current liabilities (total)", "other_non_current_liabilities"),
      ]),
    ],
  ],
  [
    "Total equity",
    ["total_equity"],
    2,
    [
      entry("Shareholders' equity", "shareholders_equity", [
        entry("Retained earnings", "retained_earnings"),
        entry("Common stock par / Carrying value", "common_stock"),
        entry("Additional paid-in capital / Capital surplus", "additional_paid_in_capital"),
        entry("Treasury stock (common)", "treasury_stock"),
        entry("Other common equity", "accumulated_other_comprehensive_income"),
        entry("Preferred stock (carrying value)", "preferred_stock"),
      ]),
      entry("Minority interest", "minority_interest"),
    ],
  ],
  entry("Total liabilities & shareholders' equities", "total_liabilities_and_equity"),
  entry("Total debt", "total_debt"),
  entry("Net debt", "net_debt"),
];

/** The cash flow tree over the served lines, listed as the balance sheet's. Outflows arrive negative. */
const CASH_FLOW: Spec[] = [
  [
    "Cash flow from operating activities",
    ["net_cash_from_operating_activities"],
    0,
    [
      entry("Net income (cash flow)", "cash_flow_net_income"),
      entry("Depreciation & amortization (cash flow)", "depreciation_depletion_and_amortization"),
      entry("Deferred taxes (cash flow)", "deferred_income_taxes"),
      entry("Change in accounts receivable", "change_in_accounts_receivable"),
      entry("Change in taxes payable", "change_in_taxes_payable"),
      entry("Change in accounts payable", "change_in_accounts_payable"),
      entry("Change in accrued expenses", "change_in_accrued_expenses"),
      entry("Change in inventories", "change_in_inventories"),
    ],
  ],
  [
    "Cash flow from investing activities",
    ["net_cash_from_investing_activities"],
    1,
    [
      entry("Sale of fixed assets & businesses", "sale_of_property_plant_and_equipment"),
      entry("Purchase/acquisition of business", "purchase_of_business"),
      entry("Capital expenditures", "purchase_of_property_plant_and_equipment"),
      entry("Other investing cash flow items (total)", "other_investing_activities"),
    ],
  ],
  [
    "Cash flow from financing activities",
    ["net_cash_from_financing_activities"],
    2,
    [
      entry("Sale of common & preferred stock", "sale_of_stock"),
      entry("Repurchase of common & preferred stock", "repurchase_of_stock"),
      entry("Issuance of long term debt", "issuance_of_long_term_debt"),
      entry("Total cash dividends paid", "dividends_paid", [entry("Common dividends paid", "common_dividends_paid")]),
    ],
  ],
  ["Free cash flow", ["free_cash_flow"], 3],
];

export type StatementKind = "income" | "balance" | "cash_flow";
const STATEMENTS: Record<StatementKind, Spec[]> = { income: INCOME, balance: BALANCE, cash_flow: CASH_FLOW };

/** A period end's month: `Dec 2025`. */
export const MONTH = new Intl.DateTimeFormat("en-US", { month: "short", year: "numeric", timeZone: "UTC" });

/** A line's oldest-known and newest-known rows in one period. */
type Vintages = { first: Row; latest: Row };

/** One period's lines. */
type Period = { end: number; date: string; year: number | null; quarter: number | null; lines: Map<string, Vintages> };

/** `rows` (one period kind) grouped by period end, oldest first. */
function periodsOf(rows: Row[]): Period[] {
  const by = new Map<number, Period>();
  for (const row of rows) {
    const end = endOf(row);
    if (end === null || typeof row.line !== "string") continue;
    const held = by.get(end) ?? { end, date: row.period_end_date!, year: num(row.fiscal_year), quarter: num(row.fiscal_quarter), lines: new Map() };
    // Whatever the rows' order; of two known at once, the earlier row is first and the later latest.
    const was = held.lines.get(row.line);
    held.lines.set(row.line, { first: was && was.first.knowable_utc <= row.knowable_utc ? was.first : row, latest: was && was.latest.knowable_utc > row.knowable_utc ? was.latest : row });
    by.set(end, held);
  }
  return [...by.values()].sort((a, b) => a.end - b.end);
}

const vintage = (row: Row): Vintage => ({ value: num(row.value), known: row.knowable_utc, accession: row.accession ?? null });

/** The filing that first reported `period`: its oldest-known row's accession. */
function accessionOf(period: Period): string | null {
  const firsts = [...period.lines.values()].map((one) => one.first).filter((row) => row.accession);
  return firsts.sort((a, b) => a.knowable_utc - b.knowable_utc)[0]?.accession ?? null;
}

/** The periods of one timeframe as a table, oldest first, the TTM period (if any) its last column. */
function tableOf(spec: Spec[], held: Period[], ttm: Period | undefined, quarterly: boolean, basis: Basis, currency: string | undefined): Table | null {
  // A quarter the vendor does not number has no column to stand in.
  const shown = held.filter((one) => !quarterly || one.quarter !== null);
  if (!shown.length) return null;
  const all = [...shown, ...(ttm ? [ttm] : [])];
  const pick = (one: Vintages) => (basis === "first" ? one.first : one.latest);
  const of = (period: Period, ids: string[]) => ids.map((id) => period.lines.get(id)).find((one) => one && num(pick(one).value) !== null);
  const lineOf = ([name, ids, color, parts]: Spec): Line[] => {
    const held = all.map((period) => of(period, ids));
    const children = (parts ?? []).flatMap(lineOf);
    // A row no period holds is left out, its served rows in its place (a bank's assets, filed with no current split).
    if (held.every((one) => one === undefined)) return children;
    const rows = held.map((one) => one && pick(one));
    const values = rows.map((row) => num(row?.value));
    const providers = rows.map((row) => row?.provider ?? null);
    const growth = rows.slice(0, shown.length).map((row) => num(row?.growth_pct));
    const restated = held.map((one) => (one?.latest.restated ? { first: vintage(one.first), latest: vintage(one.latest) } : null));
    return [{ name, values, unit: "money", providers, ...(color === undefined ? {} : { color, growth }), ...(restated.some(Boolean) ? { restated } : {}), ...(children.length ? { children } : {}) }];
  };
  const lines = spec.flatMap(lineOf);
  if (!lines.length) return null;
  const margin = all.map((period) => {
    const one = period.lines.get("net_margin");
    return one ? num(pick(one).value) : null;
  });
  const accessions = shown.map(accessionOf);
  const year = (one: Period) => one.year ?? new Date(one.end).getUTCFullYear();
  return {
    periods: shown.map((one) => (quarterly ? `Q${one.quarter} '${String(year(one)).slice(2)}` : String(year(one)))),
    ends: shown.map((one) => MONTH.format(one.end)),
    dates: shown.map((one) => one.date),
    ...(accessions.some(Boolean) ? { accessions } : {}),
    ...(ttm ? { last: "TTM" } : {}),
    lines,
    ...(margin.some((v) => v !== null) ? { margin } : {}),
    ...(currency ? { currency } : {}),
  };
}

/** The rows a `get/fundamentals` answer holds: a list, or `{rows}`. */
function rowsOf(answer: unknown): Row[] | null {
  const rows = Array.isArray(answer) ? answer : (answer as { rows?: unknown } | null)?.rows;
  return Array.isArray(rows) ? rows.filter((row): row is Row => Boolean(row) && typeof row === "object") : null;
}

/** The `kind` statement a `get/fundamentals` answer holds, annual and quarterly, at `basis`; null when it holds neither. */
export function statementOf(answer: unknown, kind: StatementKind, basis: Basis = "latest"): Pair | null {
  const rows = rowsOf(answer)?.filter((row) => row.kind === kind);
  if (!rows) return null;
  const of = (period: string) => periodsOf(rows.filter((row) => row.period === period));
  const ttm = of("ttm").at(-1);
  const currency = currencyOf(rows);
  const annual = tableOf(STATEMENTS[kind], of("annual"), ttm, false, basis, currency);
  const quarterly = tableOf(STATEMENTS[kind], of("quarterly"), ttm, true, basis, currency);
  if (!annual && !quarterly) return null;
  // A timeframe the answer holds none of shows nothing, never the other timeframe's table.
  const none: Table = { periods: [], lines: [] };
  return { annual: annual ?? none, quarterly: quarterly ?? none, vintaged: rows.some((row) => typeof row.restated === "boolean") };
}

/** Statistics' groups, each a label row over the kernel's `ratios` lines. */
const STATS: [group: string, lines: [name: string, id: string][]][] = [
  ["Key stats", [["Market capitalization", "market_cap"], ["Shares outstanding", "shares_outstanding"]]],
  ["Valuation", [["P/E", "pe"], ["P/S", "price_to_sales"], ["P/FCF", "price_to_free_cash_flow"], ["P/B", "pb"], ["Enterprise value", "enterprise_value"]]],
  ["Profitability", [["Return on equity %", "return_on_equity"], ["Return on assets %", "return_on_assets"], ["Gross margin %", "gross_margin"], ["Operating margin %", "operating_margin"], ["Net margin %", "net_margin"]]],
  ["Liquidity", [["Current ratio", "current_ratio"]]],
  ["Solvency", [["Debt to equity", "debt_to_equity"]]],
];

/** A row's `unit` as the figure's: a money row's is its currency's code (`usd`, `jpy`). */
const UNITS: Record<string, Unit> = { shares: "count", count: "count", ratio: "ratio", percent: "pct" };
const unitOf = (unit: string): Unit => UNITS[unit] ?? (/^[a-z]{3}$/.test(unit) ? "money" : "ratio");

/** The code of the money `rows`' currency, upper case (`JPY`). */
function currencyOf(rows: Row[]): string | undefined {
  return rows.find((row) => unitOf(row.unit) === "money")?.unit.toUpperCase();
}

/** The newest-known `ratios` row per line as one `Current` column under its groups, a group holding no line left out;
 *  null when the answer holds none. */
export function statisticsOf(answer: unknown): Table | null {
  const newest = new Map<string, Row>();
  for (const row of rowsOf(answer) ?? []) {
    if (row.kind !== "ratios" || typeof row.line !== "string" || num(row.value) === null) continue;
    const was = newest.get(row.line);
    if (!was || was.knowable_utc <= row.knowable_utc) newest.set(row.line, row);
  }
  const lines = STATS.flatMap(([group, parts]): Line[] => {
    const held = parts.flatMap(([name, id]): Line[] => {
      const row = newest.get(id);
      return row ? [{ name, values: [num(row.value)], unit: unitOf(row.unit), providers: [row.provider] }] : [];
    });
    return held.length ? [{ name: group, values: [], group: true }, ...held] : [];
  });
  const currency = currencyOf([...newest.values()]);
  return lines.length ? { periods: [], last: "Current", lines, ...(currency ? { currency } : {}) } : null;
}

/** The newest-known `analyst` row of `line`; of several known at once the first, as the kernel picks the target its
 *  upside is off: a provider states the mean before the firms' own dated targets. */
export function analystOf(answer: unknown, line: string): { value: number; known: number } | null {
  let newest: { value: number; known: number } | null = null;
  for (const row of rowsOf(answer) ?? []) {
    const value = num(row.value);
    if (row.kind === "analyst" && row.line === line && value !== null && (!newest || newest.known < row.knowable_utc)) newest = { value, known: row.knowable_utc };
  }
  return newest;
}

/** The newest-known `analyst` `target_price` and the `target_upside` the kernel figured off that same target (one
 *  `knowable_utc`); null unless the answer holds both. */
export function targetOf(answer: unknown): Target | null {
  const [price, upside] = [analystOf(answer, "target_price"), analystOf(answer, "target_upside")];
  return price && upside && price.known === upside.known ? { price: price.value, upside: upside.value } : null;
}

/** The newest-settled `short_interest` row's shares and the `days_to_cover` line of that row's `period_end_date`
 *  (null where none), each with its row's provider; null unless the answer holds a row with shares. */
export type ShortInterest = { shares: number; days: number | null; by: string | null; daysBy: string | null };
export function shortInterestOf(answer: unknown): ShortInterest | null {
  const rows = rowsOf(answer) ?? [];
  const row = rows
    .filter((one) => one.kind === "short_interest" && one.line === "short_interest" && num(one.value) !== null)
    .sort((a, b) => (a.period_end_date ?? "").localeCompare(b.period_end_date ?? "") || a.knowable_utc - b.knowable_utc)
    .at(-1);
  if (!row) return null;
  const days = rows
    .filter((one) => one.kind === "short_interest" && one.line === "days_to_cover" && one.period_end_date === row.period_end_date && num(one.value) !== null)
    .sort((a, b) => a.knowable_utc - b.knowable_utc)
    .at(-1);
  return { shares: num(row.value)!, days: days ? num(days.value) : null, by: row.provider ?? null, daysBy: days?.provider ?? null };
}

/** What the Financials shows off a `get/fundamentals` answer. */
export const financialsOf = (answer: unknown): Financials => ({ income: statementOf(answer, "income"), target: targetOf(answer) });

/** A change in percent, signed as a growth line: `+6.70%`, `−2.20%`. */
export function signedPct(n: number | null): string {
  if (n === null) return "—";
  return `${n > 0 ? "+" : ""}${figure(n, "pct")}`;
}

export const TABS = ["Overview", "Statements", "Statistics", "Dividends", "Earnings", "Forecast", "Segments", "Executives"] as const;
/** A fund's, which files no statements. */
export const FUND_TABS = ["Holdings", "Dividends"] as const;

export type Tab = (typeof TABS)[number] | (typeof FUND_TABS)[number];
