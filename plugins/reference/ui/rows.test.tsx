import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { compOf, dollars } from "./Executives";
import { Body, performance, type Answer, type Read } from "./Financials";
import { FinTable } from "./parts";
import { figure } from "@taji/kit/financials/Chart";
import { financialsOf, statementOf, statisticsOf, targetOf, type StatementKind, TABS } from "@taji/kit/financials/rows";
import { SectionsOf } from "./Sections";
import { tableFromIPC } from "apache-arrow";
import { dataAnswer, fixture } from "@taji/plugin/test";
import { fixtureRows, type Fixture } from "@taji/kit/test/fixture";
import { rowsFromArrow, type FundamentalRow, Refused } from "@taji/plugin";
import { setProviders } from "@taji/kit/link/forms";
setProviders([
  { id: "edgar", name: "SEC EDGAR" },
  { id: "yahoo", name: "Yahoo Finance" },
  { id: "alpaca", name: "Alpaca" },
]);
const fundamentals = fixture<Fixture & { rows: number }>("wire/data-fundamentals.json");

/** `page` over a kernel that names AAPL a stock; every other read pending. */
const client = (page: ReactNode) => {
  const seeded = new QueryClient();
  seeded.setQueryData(["read", `get/details?symbols=${encodeURIComponent("equity:AAPL")}`], { name: "Apple Inc.", kind: "stock" });
  return renderToStaticMarkup(<QueryClientProvider client={seeded}>{page}</QueryClientProvider>);
};
const read = (answer: unknown, error: Error | null = null): Read => ({ ...financialsOf(answer), pending: false, error });
const answered = (data: unknown, error: Error | null = null, pending = false): Answer => ({ data, pending, error });
const incomeOf = (answer: unknown) => statementOf(answer, "income");

/** A `get/fundamentals` row as the kernel's reader hands it: one line of one period, decimals as text. */
const fact = (period: string, period_end_date: string, fiscal_year: number, fiscal_quarter: number | null, line: string, value: number, growth_pct: number | null = null, kind = "income") => ({
  symbol: "AAPL",
  knowable_utc: Date.parse(period_end_date) / 1000 + 30 * 86_400,
  kind,
  period,
  period_end_date,
  fiscal_year,
  fiscal_quarter,
  line,
  value: String(value),
  unit: "usd",
  growth_pct: growth_pct === null ? null : String(growth_pct),
});
const period = (p: string, end: string, fy: number, fq: number | null, revenue: number, net: number, growth: [number, number] | null = null) => [
  fact(p, end, fy, fq, "revenue", revenue, growth?.[0] ?? null),
  fact(p, end, fy, fq, "cost_of_revenue", -revenue * 0.6),
  fact(p, end, fy, fq, "gross_profit", revenue * 0.4),
  fact(p, end, fy, fq, "consolidated_net_income_loss", net, growth?.[1] ?? null),
];

test("a cell names its row's provider on hover, a filled TTM its own", () => {
  const by = (row: ReturnType<typeof fact>, provider: string) => ({ ...row, provider });
  const answer = {
    rows: [
      by(fact("annual", "2025-09-27", 2025, null, "revenue", 400), "edgar"),
      by(fact("annual", "2025-09-27", 2025, null, "gross_profit", 160), "yahoo"),
      by(fact("ttm", "2025-06-28", 2025, null, "gross_profit", 170), "yahoo"),
    ],
  };
  const table = incomeOf(answer)!.annual;
  expect(table.lines.map((one) => [one.name, one.providers])).toEqual([
    ["Total revenue", ["edgar", null]],
    ["Gross profit", ["yahoo", "yahoo"]],
  ]);
  const page = renderToStaticMarkup(<FinTable table={table} eid="t" label="t" />);
  expect(page.match(/data-tip="[^"]*"/g)).toEqual(['data-tip="From SEC EDGAR"', 'data-tip="From Yahoo Finance"', 'data-tip="From Yahoo Finance"']);
});

test("the kernel's income lines lay out as annual and quarterly rows, TTM the last column, YoY its growth_pct", () => {
  const answer = {
    rows: [
      ...period("annual", "2025-09-27", 2025, null, 400e9, 100e9, [5.2632, 11.1111]),
      ...period("annual", "2024-09-28", 2024, null, 380e9, 90e9),
      ...period("quarterly", "2025-06-28", 2025, 3, 95e9, 23e9),
      ...period("ttm", "2025-06-28", 2025, null, 410e9, 105e9),
    ],
  };
  const income = incomeOf(answer)!;
  expect(income.annual.periods).toEqual(["2024", "2025"]);
  expect(income.annual.ends).toEqual(["Sep 2024", "Sep 2025"]);
  expect(income.annual.last).toBe("TTM");
  expect(income.annual.lines.map((one) => one.name)).toEqual(["Total revenue", "Cost of goods sold", "Gross profit", "Net income"]);
  // The quarter the vendor left unnumbered has no column.
  expect(incomeOf({ rows: [...answer.rows, ...period("quarterly", "2025-03-29", 2025, null, 90e9, 20e9)] })!.quarterly.periods).toEqual(["Q3 '25"]);
  expect(income.annual.lines[0]).toEqual({ name: "Total revenue", values: [380e9, 400e9, 410e9], unit: "money", providers: [null, null, null], color: 0, growth: [null, 5.2632] });
  expect(income.annual.lines[3]!.growth).toEqual([null, 11.1111]);
  // Costs arrive negative and stay so.
  expect(income.annual.lines[1]!.values).toEqual([-228e9, -240e9, -246e9]);
  expect(income.annual.lines[1]!.growth).toBeUndefined();
  expect(income.quarterly.periods).toEqual(["Q3 '25"]);
  expect(financialsOf(answer)).toEqual({ income, target: null });
});

test("a statement in its reporting currency names it in the header, its figures as any money", () => {
  const yen = period("annual", "2025-03-31", 2025, null, 48e12, 4.7e12).map((row) => ({ ...row, unit: "jpy" }));
  const income = incomeOf({ rows: yen })!;
  expect(income.annual.currency).toBe("JPY");
  expect(income.annual.lines[0]!.unit).toBe("money");
  expect(incomeOf({ rows: period("annual", "2025-03-31", 2025, null, 1e9, 1e8) })!.annual.currency).toBe("USD");
  const html = client(<Body item="equity:TM" answer={answered({ rows: yen })} tab="Statements" statement="income" onStatement={() => {}} onTab={() => {}} />);
  expect(html).toContain("Currency: JPY");
});

test("a restated line is its newest-known row, whatever the rows' order", () => {
  const first = fact("annual", "2025-12-31", 2025, null, "revenue", 100);
  const restated = { ...fact("annual", "2025-12-31", 2025, null, "revenue", 120), knowable_utc: first.knowable_utc + 86_400 };
  // The restated row first, then the older: the last row read is not the one shown.
  const income = incomeOf([restated, first])!;
  expect(income.annual.ends).toEqual(["Dec 2025"]);
  expect(income.annual.lines[0]!.values).toEqual([120]);
  expect(incomeOf([first, restated])!.annual.lines[0]!.values).toEqual([120]);
});

test("As first reported is each period's oldest-known row and Latest its newest, a restated cell holding both with their filings", () => {
  const first = { ...fact("annual", "2017-06-30", 2017, null, "gross_profit", 50e9), accession: "a-17", restated: false };
  const later = { ...first, value: "60000000000", knowable_utc: first.knowable_utc + 365 * 86_400, accession: "a-18", restated: true };
  const plain = { ...fact("annual", "2018-06-30", 2018, null, "gross_profit", 72e9), accession: "a-18", restated: false };
  const rows = [later, plain, first];
  const latest = statementOf(rows, "income")!;
  const reported = statementOf(rows, "income", "first")!;
  expect(latest.vintaged).toBe(true);
  expect(latest.annual.lines[0]!.values).toEqual([60e9, 72e9]);
  expect(reported.annual.lines[0]!.values).toEqual([50e9, 72e9]);
  const was = { first: { value: 50e9, known: first.knowable_utc, accession: "a-17" }, latest: { value: 60e9, known: later.knowable_utc, accession: "a-18" } };
  for (const one of [latest, reported]) {
    expect(one.annual.lines[0]!.restated).toEqual([was, null]);
    // Each column's filing is the one that first reported it.
    expect(one.annual.accessions).toEqual(["a-17", "a-18"]);
    expect(one.annual.dates).toEqual(["2017-06-30", "2018-06-30"]);
  }
  // A provider of one vintage (no accession, `restated` null) holds neither.
  const once = statementOf([fact("annual", "2018-06-30", 2018, null, "gross_profit", 72e9)], "income")!;
  expect(once.vintaged).toBe(false);
  expect(once.annual.accessions).toBeUndefined();
  expect(once.annual.lines[0]!.restated).toBeUndefined();
});

test("executives' pay prints whole dollars, a zero as 0 and none as —, each executive's year off the newest proxy", () => {
  expect([dollars("1050000.0000000000"), dollars("0.0000000000"), dollars(null)]).toEqual(["1,050,000", "0", "—"]);
  const row = (accession: string, knowable_utc: number, year: number, salary: string) => ({ accession, symbol: "AAPL", knowable_utc, filed: null, year, name: "Tim Cook", title: "CEO", salary, bonus: null, stock_awards: null, option_awards: null, non_equity: null, other: null, total: salary });
  expect(compOf([row("p24", 1, 2023, "1"), row("p25", 2, 2023, "2"), row("p25", 2, 2024, "3")]).map((one) => [one.year, one.salary])).toEqual([
    [2024, "3"],
    [2023, "2"],
  ]);
});

test("the kernel's own fundamentals fixture, through the window's Arrow decode, lays out its quarters, costs negative and YoY its growth_pct", async () => {
  const response = dataAnswer("get/fundamentals", { rows: fixtureRows(fundamentals) }, new URLSearchParams())!;
  const rows = rowsFromArrow<FundamentalRow>(tableFromIPC(new Uint8Array(await response.arrayBuffer())));
  // The fixture prints its first five rows of six (`wire/fixture.rs` `batch_record`); the sixth, net_margin, is not printed.
  expect(rows).toHaveLength(Math.min(5, fundamentals.rows));
  expect(rows[2]).toMatchObject({ knowable_utc: 1_777_608_000, period_end_date: "2026-03-31", fiscal_quarter: 1, value: "1000000", growth_pct: "25" });
  const income = incomeOf({ rows })!;
  expect(income.quarterly.periods).toEqual(["Q1 '25", "Q1 '26"]);
  expect(income.quarterly.ends).toEqual(["Mar 2025", "Mar 2026"]);
  expect(income.quarterly.lines.map((one) => [one.name, one.values, one.growth])).toEqual([
    ["Total revenue", [800000, 1000000], [null, 25]],
    ["Cost of goods sold", [-500000, -600000], undefined],
    ["Net income", [null, 250000], [null, null]],
  ]);
  // No annual rows: Annual is empty, never the quarters; no analyst rows: no target.
  expect(income.annual.periods).toEqual([]);
  expect(financialsOf({ rows }).target).toBeNull();
});

test("a tax is as the kernel signs it: an expense negative, a benefit positive", () => {
  const taxed = (income_taxes: number) => [fact("annual", "2025-12-31", 2025, null, "revenue", 100), fact("annual", "2025-12-31", 2025, null, "income_taxes", income_taxes)];
  expect(incomeOf({ rows: taxed(-12) })!.annual.lines.find((one) => one.name === "Taxes")!.values).toEqual([-12]);
  expect(incomeOf({ rows: taxed(3) })!.annual.lines.find((one) => one.name === "Taxes")!.values).toEqual([3]);
});

test("the net margin is the kernel's net_margin line, else none: never computed off revenue and net income", () => {
  const plain = incomeOf({ rows: period("annual", "2025-12-31", 2025, null, 100e9, 20e9) })!;
  expect(plain.annual.margin).toBeUndefined();
  expect(performance(plain.annual).map((one) => one.name)).toEqual(["Revenue", "Net income"]);
  const margined = incomeOf({ rows: [...period("annual", "2025-12-31", 2025, null, 100e9, 20e9), fact("annual", "2025-12-31", 2025, null, "net_margin", 19.5)] })!;
  expect(margined.annual.margin).toEqual([19.5]);
  expect(performance(margined.annual).at(-1)).toMatchObject({ name: "Net margin %", values: [19.5] });
});

test("the price target is the kernel's target_price and target_upside together, else the section is the empty state", () => {
  const analyst = (line: string, value: number, knowable_utc: number) => ({ symbol: "AAPL", knowable_utc, kind: "analyst", period: "snapshot", line, value: String(value), unit: line === "target_price" ? "usd" : "percent" });
  expect(targetOf(null)).toBeNull();
  expect(targetOf({ rows: [analyst("target_upside", 4.5, 2)] })).toBeNull();
  expect(targetOf({ rows: [analyst("target_price", 266, 2)] })).toBeNull();
  // An upside off another target than the newest is not this target's.
  expect(targetOf({ rows: [analyst("target_price", 266, 3), analyst("target_upside", 4.5, 2)] })).toBeNull();
  expect(targetOf({ rows: [analyst("target_upside", 4.5, 2), analyst("target_price", 266, 2), analyst("target_price", 240, 1)] })).toEqual({ price: 266, upside: 4.5 });
  // A firm's target set today is known when the mean is: the mean, stated first, is the one the kernel's upside is off.
  expect(targetOf({ rows: [analyst("target_price", 266, 2), analyst("target_price", 300, 2), analyst("target_upside", 4.5, 2)] })).toEqual({ price: 266, upside: 4.5 });
  const details = (answer: unknown) => client(<SectionsOf item="equity:AAPL" keyStats shown={new Set(["Financials", "Analysts"])} read={read(answer)} />);
  const section = (html: string) => html.match(/data-eid="details\.analysts".*?(?=<div class="dt-sec ds-sec" data-eid="details\.(?!analysts)|$)/s)![0];
  const none = section(details(null));
  expect(none).toContain("Analyst rating is not served by your linked providers");
  expect(none).not.toContain("1 year price target");
  const served = section(details({ rows: [...period("annual", "2025-12-31", 2025, null, 100e9, 20e9), analyst("target_price", 266, 2), analyst("target_upside", 4.5, 2)] }));
  expect(served).toContain('266.00 <span class="fn-up">(+4.50%)</span>');
  expect(served).not.toContain("not served");
});

test("quarterly rows alone leave Annual empty, never the quarterly table", () => {
  const income = incomeOf({ rows: period("quarterly", "2025-06-28", 2025, 3, 95e9, 23e9) })!;
  expect(income.annual.periods).toEqual([]);
  expect(income.annual.lines).toEqual([]);
  expect(income.quarterly.periods).toEqual(["Q3 '25"]);
});

test("a served statement holding only revenue and taxes renders every view without throwing", () => {
  const rows = { rows: [fact("annual", "2025-12-31", 2025, null, "revenue", 100e9), fact("annual", "2025-12-31", 2025, null, "income_taxes", -4e9)] };
  const served = read(rows);
  expect(served.income).not.toBeNull();
  // Executives reads its own product, not this answer.
  for (const tab of TABS.filter((one) => one !== "Executives"))
    for (const statement of ["income", "balance", "cash_flow"] as const)
      expect(client(<Body item="equity:AAPL" answer={answered(rows)} tab={tab} statement={statement} onStatement={() => {}} onTab={() => {}} />).length).toBeGreaterThan(0);
  const details = client(<SectionsOf item="equity:AAPL" keyStats shown={new Set(["Financials", "Analysts"])} read={served} />);
  expect(details).toContain("Income statement");
  expect(details).not.toContain("Net margin");
});

test("a refusal, an empty answer or an unknown shape holds no income statement", () => {
  for (const answer of [null, { error: "not_served", product: "fundamentals", skipped: [] }, { rows: [] }, { rows: [{ what: 1 }] }, { rows: [{ kind: "income", period: "annual", period_end_date: "2025-01-01" }] }, { rows: [{ timeframe: "annual", period_end: "2025-01-01", revenue: 1 }] }])
    expect(financialsOf(answer).income).toBeNull();
});

test("figures read in compact words", () => {
  expect(figure(400e9)).toBe("400.00 B");
  expect(figure(-100e9)).toBe("−100.00 B");
  expect(figure(null)).toBe("—");
  expect(figure(25.5, "ratio")).toBe("25.50");
});

const balance = (end: string, fy: number, assets: number, debt: number) => [
  fact("annual", end, fy, null, "total_assets", assets, null, "balance"),
  fact("annual", end, fy, null, "total_current_assets", assets * 0.4, null, "balance"),
  fact("annual", end, fy, null, "total_debt", debt, null, "balance"),
  fact("annual", end, fy, null, "net_debt", debt - 10, null, "balance"),
];

test("each statement kind reads its own lines as the rows, parts under their parent, a line held in no period left out", () => {
  const sheet = statementOf({ rows: [...balance("2024-12-31", 2024, 300e9, 100e9), ...balance("2025-12-31", 2025, 330e9, 90e9)] }, "balance")!;
  expect(sheet.annual.periods).toEqual(["2024", "2025"]);
  // Total liabilities, equity, Cash and the debt parts are held in no period.
  expect(sheet.annual.lines.map((one) => one.name)).toEqual(["Total assets", "Total debt", "Net debt"]);
  expect(sheet.annual.lines[0]).toMatchObject({ values: [300e9, 330e9], color: 0, children: [{ name: "Total current assets", values: [120e9, 132e9] }] });
  expect(sheet.annual.lines[0]!.children![0]!.color).toBeUndefined();
  expect(sheet.annual.lines[1]!.children).toBeUndefined();
  const quarter = (end: string, fq: number, op: number, capex: number) => [
    fact("quarterly", end, 2026, fq, "net_cash_from_operating_activities", op, null, "cash_flow"),
    fact("quarterly", end, 2026, fq, "free_cash_flow", op + capex, null, "cash_flow"),
    fact("quarterly", end, 2026, fq, "purchase_of_property_plant_and_equipment", capex, null, "cash_flow"),
  ];
  const flow = statementOf({ rows: [...quarter("2026-03-31", 1, 25e9, -3e9), ...quarter("2026-06-30", 2, 27e9, -4e9), ...quarter("2026-06-30", 2, 100e9, -12e9).map((one) => ({ ...one, period: "ttm" }))] }, "cash_flow")!;
  expect(flow.quarterly.periods).toEqual(["Q1 '26", "Q2 '26"]);
  expect(flow.quarterly.last).toBe("TTM");
  // No investing total is held, so its served row, capex, stands in its place.
  expect(flow.quarterly.lines.map((one) => [one.name, one.color, one.values])).toEqual([
    ["Cash flow from operating activities", 0, [25e9, 27e9, 100e9]],
    ["Capital expenditures", undefined, [-3e9, -4e9, -12e9]],
    ["Free cash flow", 3, [22e9, 23e9, 88e9]],
  ]);
  // A statement reads only its own kind's rows.
  expect(statementOf({ rows: balance("2025-12-31", 2025, 330e9, 90e9) }, "income")).toBeNull();
  expect(statementOf({ rows: balance("2025-12-31", 2025, 330e9, 90e9) }, "cash_flow")).toBeNull();
});

const ratio = (line: string, value: number, unit: string, knowable_utc = 10) => ({ symbol: "AAPL", knowable_utc, kind: "ratios", period: "snapshot", period_end_date: null, fiscal_year: null, fiscal_quarter: null, line, value: String(value), unit, growth_pct: null });

test("Statistics is the newest-known ratios row per line in one Current column, a group with no line left out, units the row's", () => {
  expect(statisticsOf(null)).toBeNull();
  expect(statisticsOf({ rows: [fact("annual", "2025-12-31", 2025, null, "revenue", 1)] })).toBeNull();
  const stats = statisticsOf({
    rows: [ratio("market_cap", 2.9e12, "usd", 5), ratio("market_cap", 3.1e12, "usd", 9), ratio("market_cap", 2.5e12, "usd", 2), ratio("shares_outstanding", 15.2e9, "shares"), ratio("return_on_equity", 31.5, "percent"), ratio("current_ratio", 0.9, "ratio")],
  })!;
  expect(stats.periods).toEqual([]);
  expect(stats.last).toBe("Current");
  // No Valuation or Solvency line was served, so neither group shows.
  expect(stats.lines.map((one) => [one.name, one.values, one.unit, one.group])).toEqual([
    ["Key stats", [], undefined, true],
    ["Market capitalization", [3.1e12], "money", undefined],
    ["Shares outstanding", [15.2e9], "count", undefined],
    ["Profitability", [], undefined, true],
    ["Return on equity %", [31.5], "pct", undefined],
    ["Liquidity", [], undefined, true],
    ["Current ratio", [0.9], "ratio", undefined],
  ]);
  expect(statisticsOf({ rows: [ratio("pe", 28.5, "ratio")] })!.lines.map((one) => one.name)).toEqual(["Valuation", "P/E"]);
});

test("each tab shows its own kind's figures; the others, a refused read or one that is empty say it is not served", () => {
  const served = answered({ rows: [...period("annual", "2025-12-31", 2025, null, 100e9, 20e9), ratio("pe", 28.5, "ratio")] });
  const page = (one: Answer, tab: (typeof TABS)[number], statement: StatementKind = "income") => client(<Body item="equity:AAPL" answer={one} tab={tab} statement={statement} onStatement={() => {}} onTab={() => {}} />);
  // The waterfall holds the statement's revenue and net income.
  for (const html of [page(served, "Overview"), page(served, "Statements")]) {
    expect(html).toContain(figure(100e9));
    expect(html).not.toContain("not served");
  }
  const stats = page(served, "Statistics");
  expect(stats).toContain("28.50");
  expect(stats).not.toContain("not served");
  expect(stats).not.toContain("data-lit");
  for (const tab of ["Dividends", "Earnings", "Segments"] as const) expect(page(served, tab)).toContain(`${tab} is not served by your linked providers`);
  expect(page(served, "Statements", "balance")).toContain("The balance sheet is not served by your linked providers");
  expect(page(served, "Statements", "cash_flow")).toContain("The cash flow statement is not served by your linked providers");
  expect(page(answered({ rows: [ratio("pe", 28.5, "ratio")] }), "Statistics")).toContain("28.50");
  expect(page(answered({ rows: period("annual", "2025-12-31", 2025, null, 100e9, 20e9) }), "Statistics")).toContain("Statistics is not served by your linked providers");
  const refused = answered(null, new Refused("get/fundamentals", 501, { error: "not_served", product: "fundamentals", skipped: [{ provider: "alpaca", reason: "reads no fundamentals" }], reason: "alpaca: reads no fundamentals" }));
  for (const [tab, label] of [["Overview", "Financials"], ["Statistics", "Statistics"], ["Statements", "The income statement"]] as const) {
    const html = page(refused, tab);
    expect(html).toContain(`${label} is not served by your linked providers`);
    expect(html).toContain("Alpaca: reads no fundamentals");
  }
  // Still being read, the Overview is its frame, never the empty state.
  const reading = page({ ...refused, pending: true }, "Overview");
  expect(reading).not.toContain("not served");
  expect(reading).toContain('data-eid="financials.performance" data-pending="true"');
  // A statement still being read keeps its pills.
  expect(page({ ...refused, pending: true }, "Statements")).toContain("Balance sheet");
});

/** Each line's names, depth first, a child indented two spaces a level. */
const tree = (lines: { name: string; children?: unknown[] }[], depth = 0): string[] =>
  lines.flatMap((one) => [`${"  ".repeat(depth)}${one.name}`, ...tree((one.children ?? []) as typeof lines, depth + 1)]);

test("the balance sheet and cash flow are the trees in its order, outflows and contra-accounts negative", () => {
  const at = (line: string, value: number, kind = "balance") => fact("annual", "2025-09-27", 2025, null, line, value, null, kind);
  // Out of the order, to show the tree sets it.
  const sheet = statementOf(
    [
      at("total_equity", 70e9),
      at("treasury_stock", -1e9),
      at("shareholders_equity", 70e9),
      at("retained_earnings", -10e9),
      at("accounts_payable", 60e9),
      at("total_current_liabilities", 160e9),
      at("total_liabilities", 290e9),
      at("other_non_current_assets", 80e9),
      at("total_non_current_assets", 210e9),
      at("inventories", 5e9),
      at("cash_and_equivalents", 30e9),
      at("total_current_assets", 150e9),
      at("total_assets", 360e9),
      at("operating_lease_liabilities", 2e9),
      at("long_term_debt_and_capital_lease_obligations", 80e9),
      at("total_non_current_liabilities", 130e9),
      at("current_portion_of_long_term_debt", 10e9),
      at("debt_current", 20e9),
      at("short_term_borrowings", 10e9),
      at("total_debt", 100e9),
      // A line a row names that no period holds a value of.
      { ...at("goodwill", 0), value: null },
    ],
    "balance",
  )!;
  expect(tree(sheet.annual.lines)).toEqual([
    "Total assets",
    "  Total current assets",
    "    Cash & equivalents",
    "    Total inventory",
    "  Total non-current assets",
    "    Other long term assets (total)",
    "Total liabilities",
    "  Total current liabilities",
    "    Short term debt",
    "      Current portion of LT debt and capital leases",
    "      Short term debt (excl. current portion of LT debt)",
    "    Accounts payable",
    "  Total non-current liabilities",
    "    Long term debt",
    "      Operating lease liabilities",
    "Total equity",
    "  Shareholders' equity",
    "    Retained earnings",
    "    Treasury stock (common)",
    "Total debt",
  ]);
  // The chart's colours stay on the depth-0 rows.
  expect(sheet.annual.lines.map((one) => one.color)).toEqual([0, 1, 2, undefined]);
  expect(sheet.annual.lines[2]!.children![0]!.children![1]).toMatchObject({ name: "Treasury stock (common)", values: [-1e9] });
  // A bank files no current split: the current totals are left out, their rows under the depth-0 row.
  const bank = statementOf([at("total_assets", 4000e9), at("cash_and_equivalents", 300e9), at("accounts_receivable", 100e9)], "balance")!;
  expect(tree(bank.annual.lines)).toEqual(["Total assets", "  Cash & equivalents", "  Accounts receivable (trade, net)"]);
  const flow = statementOf(
    [
      at("free_cash_flow", 100e9, "cash_flow"),
      at("dividends_paid", -15e9, "cash_flow"),
      at("common_dividends_paid", -15e9, "cash_flow"),
      at("repurchase_of_stock", -90e9, "cash_flow"),
      at("net_cash_from_financing_activities", -105e9, "cash_flow"),
      at("purchase_of_property_plant_and_equipment", -10e9, "cash_flow"),
      at("net_cash_from_investing_activities", 15e9, "cash_flow"),
      at("change_in_accounts_receivable", -5e9, "cash_flow"),
      at("depreciation_depletion_and_amortization", 10e9, "cash_flow"),
      at("cash_flow_net_income", 110e9, "cash_flow"),
      at("net_cash_from_operating_activities", 110e9, "cash_flow"),
    ],
    "cash_flow",
  )!;
  expect(tree(flow.annual.lines)).toEqual([
    "Cash flow from operating activities",
    "  Net income (cash flow)",
    "  Depreciation & amortization (cash flow)",
    "  Change in accounts receivable",
    "Cash flow from investing activities",
    "  Capital expenditures",
    "Cash flow from financing activities",
    "  Repurchase of common & preferred stock",
    "  Total cash dividends paid",
    "    Common dividends paid",
    "Free cash flow",
  ]);
  expect(flow.annual.lines.map((one) => one.color)).toEqual([0, 1, 2, 3]);
  expect(flow.annual.lines[2]!.children!.map((one) => one.values[0])).toEqual([-90e9, -15e9]);
});
