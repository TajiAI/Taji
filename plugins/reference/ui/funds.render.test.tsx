import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { setProviders } from "@taji/kit/link/forms";
import type { Tab } from "@taji/kit/financials/rows";
import { Refused } from "@taji/plugin";
import Financials from "./Financials";
import { weighed, type Holding } from "./Holdings";
import { DetailsSections } from "./Sections";

beforeAll(() => setProviders([{ id: "one", name: "One Data" }, { id: "two", name: "Two Quotes" }]));
afterAll(() => setProviders([]));

const ITEM = "equity:QFND";
const ASKED = `symbols=${encodeURIComponent(ITEM)}`;
const [ABOUT, HELD, TEN] = [`get/details?${ASKED}`, `get/constituents?${ASKED}&limit=100`, `get/constituents?${ASKED}&limit=10`];
const FUND = { [ABOUT]: { rows: [{ name: "Quill Technology Fund", kind: "etf" }] } };
const REFUSED = new Refused("get/constituents", 501, { error: "not_served", product: "constituents", class: "equity", skipped: [], reason: "" });

/** `page` over a kernel whose reads at the seeded keys answered (an `Error` refused it); every other read pending. */
function shown(page: ReactNode, answers: Record<string, unknown>) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries(answers)) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, fetchStatus: "idle" });
    else client.setQueryData(["read", path], answer);
  }
  return { html: renderToStaticMarkup(<QueryClientProvider client={client}>{page}</QueryClientProvider>), asked: client.getQueryCache().getAll().map((one) => String(one.queryKey[1])) };
}
const pane = (tab: Tab, answers: Record<string, unknown>) => shown(<Financials item={ITEM} tab={tab} onTab={() => {}} />, answers);
const words = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
const tabs = (html: string) => [...html.matchAll(/data-eid="financials\.tab\.(\w+)"/g)].map((one) => one[1]);

const holding = (symbol: string, weight: string | null, more: Partial<Holding> = {}): Holding => ({ symbol, name: `${symbol} Corp.`, sector: "Technology", weight, last: "50.25", change_pct: "-1.5", sources: [{ column: "weight", provider: "one" }, { column: "sector", provider: "listings" }, { column: "last", provider: "two" }], ...more });
const ROWS = { rows: [holding("ZQA", "8"), holding("ZQB", "4", { change_pct: "0.75" }), holding("ZQB", null, { last: null, change_pct: null })], provider: "one" };

test("a fund has two tabs, and a tab it lacks shows its holdings; no statement is read", () => {
  for (const wanted of ["Overview", "Statements", "Statistics", "Earnings", "Forecast", "Segments", "Executives", "Holdings"] as const) {
    const { html, asked } = pane(wanted, { ...FUND, [HELD]: ROWS });
    expect(tabs(html)).toEqual(["holdings", "dividends"]);
    expect(html).toMatch(/aria-selected="true"[^>]*data-eid="financials.tab.holdings"|data-eid="financials.tab.holdings"[^>]*aria-selected="true"/);
    expect(words(html)).toContain("ZQA 8.00% ZQA Corp. 50.25 −1.50% Technology");
    expect(asked.filter((path) => path.startsWith("get/fundamentals?"))).toEqual([]);
  }
  expect(pane("Dividends", FUND).html).toContain("financials.dividends.amounts");
});

test("until its kind is known the pane has a company's tabs, and Holdings, which no company has, shows the Overview", () => {
  for (const answers of [{}, { [ABOUT]: { rows: [{ name: "Quill Point", kind: "stock" }] } }]) {
    const { html, asked } = pane("Holdings", answers);
    expect(tabs(html)).toEqual(["overview", "statements", "statistics", "dividends", "earnings", "forecast", "segments", "executives"]);
    expect(html).toContain("Growth and Profitability");
    expect(asked.filter((path) => path.startsWith("get/constituents?"))).toEqual([]);
  }
});

test("the holdings' foot names who weighed them and who priced them", () => {
  expect(pane("Holdings", { ...FUND, [HELD]: ROWS }).html).toMatch(/data-eid="financials.source"[^>]*>One Data and Two Quotes</);
});

test("late prices are marked by the provider that gave them; the pane says it stops at the largest hundred", () => {
  expect(pane("Holdings", { ...FUND, [HELD]: ROWS }).html).not.toContain('data-chip="delay"');
  const late = { rows: [holding("ZQA", "8", { delayed: true, sources: [{ column: "last", provider: "two" }] }), holding("ZQB", "4")] };
  const { html } = pane("Holdings", { ...FUND, [HELD]: late });
  expect(html).toMatch(/<th[^>]*>Last<span class="chip delayed"[^>]*data-tip="Delayed data from Two Quotes"/);
  expect(words(html)).not.toContain("largest holdings");
  const hundred = { rows: Array.from({ length: 100 }, (_, i) => holding(`Z${i}`, "1")) };
  expect(words(pane("Holdings", { ...FUND, [HELD]: hundred }).html)).toContain("The 100 largest holdings.");
  expect(pane("Holdings", FUND).html).toContain('<p class="pending-line" role="status">Reading the holdings</p>');
});

test("a bar is its weight beside the largest's, a weightless holding's empty", () => {
  expect(weighed(ROWS.rows).map((row) => [row.symbol, row.of, row.share])).toEqual([["ZQA", 8, 100], ["ZQB", 4, 50], ["ZQB", null, 0]]);
  expect(weighed([holding("ZQC", null)])[0]!.share).toBe(0);
});

test("holdings nothing linked serves say so and who would, on the tab and in Details, which then offers no more", () => {
  const covered = { ...FUND, "data/coverage/equity": { rows: [{ product: "constituents", extend: [{ link: "one" }] }] } };
  expect(words(pane("Holdings", { ...covered, [HELD]: REFUSED }).html)).toContain("Holdings is not served by your linked providers Served by: One Data");
  const { html } = shown(<DetailsSections item={ITEM} keyStats={false} shown={new Set(["Holdings"])} />, { ...covered, [TEN]: REFUSED });
  expect(words(html)).toContain("Holdings is not served by your linked providers");
  expect(html).not.toContain("More holdings");
});

const EVERY = new Set(["Dividends", "Holdings", "Financials", "Analysts"]);

test("Details shows a fund its holdings after its dividends, and neither an income statement nor an analyst rating, which it never reads", () => {
  const { html, asked } = shown(<DetailsSections item={ITEM} keyStats={false} shown={EVERY} />, { ...FUND, [TEN]: ROWS });
  expect([...html.matchAll(/data-eid="(details\.(?!fundamentals)\w+)"/g)].map((one) => one[1])).toEqual(["details.dividends", "details.holdings"]);
  expect(words(html)).toContain("ZQA 8.00% ZQB 4.00% ZQB —");
  expect(html).toMatch(/<button[^>]*>More holdings/);
  expect(asked.filter((path) => path.startsWith("get/fundamentals?"))).toEqual([]);
});

test("Details shows a company no holdings, and reads none", () => {
  const { html, asked } = shown(<DetailsSections item={ITEM} keyStats={false} shown={EVERY} />, { [ABOUT]: { rows: [{ name: "Quill Point", kind: "stock" }] }, [`get/fundamentals?${ASKED}&kind=income`]: { rows: [] } });
  expect(html).toContain("details.analysts");
  expect(html).not.toContain("details.holdings");
  expect(asked.filter((path) => path.startsWith("get/constituents?"))).toEqual([]);
});
