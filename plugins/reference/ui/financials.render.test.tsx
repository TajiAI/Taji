import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { Refused } from "@taji/plugin";
import Executives from "./Executives";
import Financials, { Body, type Answer } from "./Financials";
import { FinTable } from "./parts";
import type { Tab, Table } from "@taji/kit/financials/rows";

const ITEM = "equity:SPY";
const COMP = `get/executive_comp?symbols=${encodeURIComponent(ITEM)}`;
const REFUSED = new Refused("get/fundamentals", 501, { error: "not_served", product: "fundamentals", reason: "alpaca: reads no fundamentals" });

/** `page` over a kernel whose reads at the seeded keys answered (an `Error` refused it); every other read pending. */
function shown(page: ReactNode, answers: Record<string, unknown> = {}) {
  // A seeded refusal stays refused through the render: no mount retries it (`retryOnMount`).
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries(answers)) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, fetchStatus: "idle" });
    else client.setQueryData(["read", path], answer);
  }
  return renderToStaticMarkup(<QueryClientProvider client={client}>{page}</QueryClientProvider>);
}

const ABOUT = `get/details?symbols=${encodeURIComponent(ITEM)}`;
/** A stock, by the kernel's details. */
const STOCK = { [ABOUT]: { name: "Apple Inc.", kind: "stock" } };
const body = (tab: Tab, answer: Answer) => shown(<Body item={ITEM} answer={answer} tab={tab} statement="income" onStatement={() => {}} onTab={() => {}} />, STOCK);
const PENDING: Answer = { data: undefined, pending: true, error: null };

test("while get/fundamentals is unanswered the Overview draws its section and both cards, empty, and no empty state", () => {
  const html = body("Overview", PENDING);
  expect(html).toContain("Growth and Profitability");
  expect(html).toMatch(/data-eid="financials.performance"[^>]*data-pending="true"/);
  expect(html).toMatch(/data-eid="financials.conversion"[^>]*data-pending="true"/);
  expect(html).not.toContain("not served");
  expect(html).not.toContain("could not be read");
});

test("while get/fundamentals is unanswered Statistics draws its table's head, Metrics and Current, no rows", () => {
  const html = body("Statistics", PENDING);
  expect(html).toMatch(/data-eid="financials.table.statistics" data-pending="true"/);
  expect(html).toContain("Metrics");
  expect(html).toContain("Current");
  // Its currency is the answer's, not yet known.
  expect(html).not.toContain("Currency:");
  expect(html).not.toContain("not served");
});

test("refused, the Overview and Statistics say so in place of the frame", () => {
  for (const [tab, label] of [["Overview", "Financials"], ["Statistics", "Statistics"]] as const) {
    const html = body(tab, { data: null, pending: false, error: REFUSED });
    expect(html).toContain(`${label} is not served by your linked providers`);
    expect(html).not.toContain("data-pending");
  }
});

test("a fund's tabs say it files no statements, and nothing of what each provider answered; one still being named says neither", () => {
  const read = (kind: string) => `get/fundamentals?symbols=${encodeURIComponent(ITEM)}&kind=${kind}`;
  const forecast = { [read("analyst")]: REFUSED, [`get/estimates?symbols=${encodeURIComponent(ITEM)}`]: REFUSED, [`get/ratings?symbols=${encodeURIComponent(ITEM)}&limit=50`]: REFUSED };
  const refused = { [read("income")]: REFUSED, [read("ratios")]: REFUSED, [COMP]: REFUSED, ...forecast };
  for (const tab of ["Overview", "Statements", "Statistics", "Earnings", "Forecast", "Segments", "Executives"] as const) {
    const page = <Financials item={ITEM} tab={tab} onTab={() => {}} />;
    const html = shown(page, { ...refused, [ABOUT]: { name: "SPDR S&P 500 ETF Trust", kind: "etf" } });
    expect(html).toContain("SPY is a fund. Funds file no financial statements.");
    expect(html).not.toContain("alpaca");
    expect(html).not.toContain("not served");
  }
  const unnamed = shown(<Financials item={ITEM} tab="Overview" onTab={() => {}} />, refused);
  expect(unnamed).not.toContain("not served");
  expect(unnamed).not.toContain("alpaca");
});

test("while get/executive_comp is unanswered Executives draws its table's head over an empty row", () => {
  const html = shown(<Executives item={ITEM} />);
  for (const head of ["Executive", "Salary", "Stock awards", "Total"]) expect(html).toContain(`>${head}</th>`);
  expect(html).toMatch(/<tr class="none"><td col[sS]pan="8"><\/td><\/tr>/);
  expect(html).not.toContain("not served");
});

test("Executives refused says so; answered, its rows draw", () => {
  expect(shown(<Executives item={ITEM} />, { ...STOCK, [COMP]: REFUSED })).toContain("Executives is not served by your linked providers");
  const row = { accession: "a", symbol: "SPY", knowable_utc: 1, filed: null, year: 2025, name: "Pat Doe", title: null, salary: "1000", bonus: null, stock_awards: null, option_awards: null, non_equity: null, other: null, total: "1000" };
  const html = shown(<Executives item={ITEM} />, { [COMP]: { rows: [row] } });
  expect(html).toContain("Pat Doe");
  expect(html).not.toContain('class="none"');
});

test("the statement table is a table: Metrics and a head per period over rows of one name and a cell per period, a group row padded to the same count", () => {
  const table: Table = {
    periods: ["2024", "2025"],
    ends: ["Dec 2024", "Dec 2025"],
    last: "TTM",
    lines: [
      { name: "Income", values: [], group: true },
      { name: "Total revenue", values: [100, 120, 130], growth: [null, 0.2], children: [{ name: "Services", values: [10, 12, 13] }] },
    ],
  };
  const html = shown(<FinTable table={table} eid="financials.table.income" label="Income statement" />);
  expect(html).toMatch(/<div[^>]*(?=[^>]*role="table")(?=[^>]*aria-label="Income statement")/);
  const rows = html.split('role="row"').slice(1);
  expect(rows).toHaveLength(3);
  // Every row: its name (a column head on the first, a row head below) then one cell per period and the last column.
  for (const [i, row] of rows.entries()) {
    expect(row.match(/role="(?:columnheader|rowheader)"/g)).toHaveLength(i === 0 ? 4 : 1);
    expect(row.match(/role="cell"/g)?.length ?? 0).toBe(i === 0 ? 0 : 3);
  }
  expect(html.match(/role="columnheader"/g)).toHaveLength(4);
  expect(html).toMatch(/role="columnheader"[^>]*><span>Metrics<\/span>/);
});
