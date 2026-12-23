import { expect, test } from "bun:test";
import equity from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage-equity.json";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import freshness from "../../../engine/crates/taji/tests/fixtures/wire/data-freshness-equity.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import type { Coverage } from "../data/model";
import type { FormsNode } from "../link/forms";
import type { FreshRow } from "@taji/kit/connections/fresh";
import { dataSheet } from "./data";
import { lagWords } from "@taji/kit/connections/fresh";
import { providers, type CoverageNode, type PluginKind } from "./model";

const NODE = coverage as unknown as CoverageNode;
const COV = equity as Coverage;
const ORDER = providers(NODE, linked as unknown as LinkNode, (served as unknown as FormsNode).forms, root.plugins as PluginKind[]).map((row) => row.key);
const FRESH = (freshness as { rows: FreshRow[] }).rows;
const sheet = (only: string | null = null) => dataSheet(NODE.data, COV, FRESH, "equity", ORDER, only);
const facet = (s: ReturnType<typeof sheet>, id: string) => s.groups.flatMap(([, facets]) => facets).find((one) => one.id === id)!;

test("the equity sheet: linked first, the keyless among them, then the provider order, four groups", () => {
  const s = sheet();
  expect(s.providers).toEqual(["alpaca", "edgar", "yahoo", "tradestation", "robinhood-agentic", "ibkr", "schwab", "databento", "massive", "unusual-whales", "fmp"]);
  expect(s.groups.map(([group]) => group)).toEqual(["Access", "History", "Live", "Reference"]);
});

test("the cost row says who bills by a plan and who by use", () => {
  const { alpaca, databento, "unusual-whales": whales } = facet(sheet(), "cost").cells;
  expect([alpaca, databento, whales].map((cell) => cell?.text)).toEqual(["Free", "Pay per use", "Paid plan"]);
});

test("history says since when, from the class sheet, else the provider's floor for bars", () => {
  const s = sheet();
  expect(facet(s, "history.bars.D").cells.massive).toEqual({ text: "Since 2003", linked: false });
  expect(facet(s, "history.depth").cells.databento).toEqual({ text: "Since 2018", linked: false });
  // TradeStation's floor is undated: offered, no year.
  expect(facet(s, "history.bars.D").cells.tradestation).toEqual({ text: "Offered", linked: false });
});

test("a rolling depth reads as a window of days, a dated one as a year", () => {
  const s = sheet();
  expect(facet(s, "history.bars.1m").cells["robinhood-agentic"]).toEqual({ text: "Last 41 days", linked: false });
  expect(facet(s, "history.bars.1m").cells.schwab).toEqual({ text: "Last 48 days", linked: false });
  expect(facet(s, "history.bars.D").cells["robinhood-agentic"]).toEqual({ text: "Since 2000", linked: false });
});

test("live says the measured lag when linked, streamed or snapshot when not", () => {
  const s = sheet();
  expect(facet(s, "live.quotes").cells.alpaca).toEqual({ text: "15 min delayed", linked: true });
  expect(facet(s, "live.quotes").cells.massive).toEqual({ text: "Streamed", linked: false });
  expect(facet(s, "live.depth").cells["robinhood-agentic"]).toEqual({ text: "Streamed", linked: false });
  const option = dataSheet(NODE.data, COV, FRESH, "option", ORDER, null);
  expect(facet(option, "live.quotes").cells.yahoo).toEqual({ text: "Snapshot", linked: true });
  expect(lagWords(0)).toBe("Real-time");
  expect(lagWords(1)).toBe("1 s behind");
});

test("EDGAR's filings, insider trades, holdings, ownership and pay each have a reference row; Yahoo's profile has one", () => {
  const s = sheet();
  for (const id of ["ref.filings", "ref.filing_sections", "ref.insider_trades", "ref.holdings", "ref.ownership_stakes", "ref.executive_comp"])
    expect([id, facet(s, id).cells.edgar]).toEqual([id, { text: "", linked: true }]);
  expect(facet(s, "ref.filings").cells.massive).toEqual({ text: "", linked: false });
  expect(facet(s, "ref.details").cells.yahoo).toEqual({ text: "", linked: true });
});

test("a picked provider is the sheet's only column, and its empty rows drop", () => {
  const s = sheet("robinhood-agentic");
  expect(s.providers).toEqual(["robinhood-agentic"]);
  expect(facet(s, "ref.fundamentals").cells["robinhood-agentic"]).toEqual({ text: "", linked: false });
  expect(s.groups.flatMap(([, facets]) => facets).some((one) => one.id === "history.depth")).toBe(false);
});
