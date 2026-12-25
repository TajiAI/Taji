import { expect, test } from "bun:test";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import type { FormsNode } from "../link/forms";
import { setProviders } from "@taji/kit/link/forms";
import { aboutOf, addsLine, caps, could, covered, drawn, keyless, offerLine, offerOf, panelRows, providers, readies, serversOf, unlocks, venuesOf, type Cap, type CoverageNode, type PanelsNode, type PluginKind } from "./model";

const NODE = coverage as unknown as CoverageNode;
const LINK = linked as unknown as LinkNode;
const FORMS = (served as unknown as FormsNode).forms;
const PLUGINS = root.plugins as PluginKind[];
const ROWS = providers(NODE, LINK, FORMS, PLUGINS);
const ALL = caps(NODE);
setProviders([
  { id: "alpaca", name: "Alpaca" },
  { id: "ibkr", name: "Interactive Brokers" },
  { id: "massive", name: "Massive" },
  { id: "schwab", name: "Schwab" },
  { id: "tradestation", name: "TradeStation" },
]);
const cap = (id: string): Cap => ALL.find((one) => one.id === id)!;

test("marks are the wire's offer, and a silence is unmeasured", () => {
  expect(cap("equity.advanced").marks.alpaca).toBe("yes");
  expect(cap("equity.advanced").parts).toEqual(["moc", "moo", "loo", "loc"]);
  expect(cap("option.extended").marks.alpaca).toBe("no");
  expect(cap("equity.market").marks.databento).toBe("absent");
  expect(cap("equity.market").marks.tradovate).toBe("unmeasured");
  // Index has no facets: no venue trades it.
  expect(ALL.some((one) => one.cls === "index")).toBe(false);
});

test("providers are every venue and data provider, in the kernel's order, each with its kind", () => {
  const rows = providers(NODE, LINK, FORMS, PLUGINS);
  expect(rows.map((row) => row.key)).toEqual(["alpaca", "tradestation", "robinhood-agentic", "ibkr", "schwab", "tradovate", "databento", "massive", "unusual-whales", "fmp", "edgar", "fred", "cboe-daily", "ssga", "coinbase", "kraken", "bitstamp", "yahoo"]);
  expect(rows[0]).toMatchObject({ label: "Alpaca", form: "alpaca-paper", linked: true, tier: "basic", kind: "venue" });
  expect(rows[3]).toMatchObject({ key: "ibkr", label: "Interactive Brokers", form: "ibkr-paper", linked: false, tier: null });
  expect(rows[4]).toMatchObject({ key: "schwab", label: "Schwab", form: "schwab", linked: false, tier: null });
  expect(rows[6]).toMatchObject({ key: "databento", linked: false, tier: "plan" });
});

test("a class's columns: offered or unmeasured venues, linked first; offered false is no column", () => {
  const rows = providers(NODE, LINK, FORMS, PLUGINS);
  expect(venuesOf(NODE, rows, "future").map((row) => row.key)).toEqual(["tradestation", "ibkr", "tradovate"]);
  expect(venuesOf(NODE, rows, "equity").map((row) => row.key)).toEqual(["alpaca", "tradestation", "robinhood-agentic", "ibkr", "schwab", "tradovate"]);
  const ibkrLinked = rows.map((row) => (row.key === "ibkr" ? { ...row, linked: true } : row));
  expect(venuesOf(NODE, ibkrLinked, "future")[0]!.key).toBe("ibkr");
});

test("servers split linked from not", () => {
  // Every kernel reads EDGAR, SSGA (its funds' holdings) and Yahoo, keyless.
  expect(serversOf(NODE, ROWS, "equity")).toEqual({ linked: ["alpaca", "edgar", "ssga", "yahoo"], others: ["tradestation", "robinhood-agentic", "ibkr", "schwab", "databento", "massive", "unusual-whales", "fmp"] });
  expect(serversOf(NODE, ROWS, "future").linked).toEqual(["yahoo"]);
});

test("only a linked row covers a cell", () => {
  const market = cap("equity.market");
  const rows = providers(NODE, LINK, FORMS, PLUGINS);
  const only = (key: string) => rows.filter((row) => row.key === key);
  expect(could(market, only("tradestation")[0]!)).toBe(true);
  expect(covered(market, only("tradestation"))).toBe(false);
  expect(covered(market, only("alpaca"))).toBe(true);
});

test("a facet nobody offers or leaves unmeasured is not drawn", () => {
  const rows = providers(NODE, LINK, FORMS, PLUGINS);
  expect(drawn(cap("crypto.trailing_stop"), rows.filter((row) => row.key === "alpaca"))).toBe(false);
  expect(drawn(cap("equity.market"), rows)).toBe(true);
});

test("multi_leg is marked only where docs/reference/coverage/README.md has it", () => {
  for (const row of NODE.execution) {
    const one = ALL.find((each) => each.id === `${row.class}.multi_leg`);
    if (!one) continue;
    const sent = row.multi_leg === true || row.offered_multi_leg === true;
    expect([row.venue, row.class, one.marks[row.venue]]).toEqual([row.venue, row.class, sent ? "yes" : "no"]);
  }
});

test("unlocks: per class, the orders and the products no linked row covers, and data where nothing linked serves", () => {
  const rows = providers(NODE, LINK, FORMS, PLUGINS);
  expect(unlocks(NODE, ALL, rows, "alpaca", PLUGINS)).toEqual([]);
  expect(unlocks(NODE, ALL, rows, "nobody", PLUGINS)).toEqual([]);
  const ts = rows.find((row) => row.key === "tradestation")!;
  const found = unlocks(NODE, ALL, rows, "tradestation", PLUGINS);
  // Yahoo, keyless, already serves futures data; nothing linked serves future options' data.
  const futures = found.find((one) => one.cls === "future")!;
  expect(futures).toMatchObject({ name: "Futures", data: false });
  expect(found.find((one) => one.cls === "future_option")).toMatchObject({ data: true });
  expect(futures.orders).toBe(ALL.filter((one) => one.cls === "future" && could(one, ts)).length);
  const equity = found.find((one) => one.cls === "equity")!;
  expect(equity.data).toBe(false);
  expect(equity.orders).toBe(ALL.filter((one) => one.cls === "equity" && could(one, ts) && !covered(one, rows)).length);
  // Databento serves future options (`DBIX`/`GLBX` bars), which nothing linked does, and the order book on the rest.
  expect(unlocks(NODE, ALL, rows, "databento", PLUGINS).map((one) => [one.cls, one.data, one.products])).toEqual([
    ["equity", false, ["auction imbalances", "order book"]],
    ["option", false, ["option flow"]],
    ["future", false, ["order book"]],
    ["future_option", true, ["bars"]],
  ]);
});

const need = (product: string, providers: string[]) => ({ product, span: "live", providers });
/** Order flow's layers: Liquidity missing an order book IBKR or Schwab serves, Prints ready, Both missing two needs no one provider serves. */
const FLOW: PluginKind = {
  id: "taji-orderflow",
  kind: "data",
  layers: [
    { label: "Liquidity", readiness: [{ class: "equity", sentence: "", short: "", missing: [need("depth", ["ibkr", "schwab"])] }, { class: "crypto", sentence: "", short: "", missing: [need("depth", ["alpaca"])] }] },
    { label: "Prints", readiness: [{ class: "equity", sentence: "", short: "", missing: [] }] },
    { label: "Both", readiness: [{ class: "equity", sentence: "", short: "", missing: [need("depth", ["schwab"]), need("trades", ["massive"])] }] },
  ],
};

test("readies inverts readiness: the layers and panes on a class whose every missing need names the provider, an off plugin's none", () => {
  expect(readies([FLOW, { ...FLOW, id: "off", enabled: false }], "schwab", "equity")).toEqual(["Liquidity"]);
  expect(readies([FLOW], "massive", "equity")).toEqual([]);
  expect(readies([FLOW], "schwab", "future")).toEqual([]);
  const sectors: PluginKind = { id: "taji-sectors", kind: "data", ui: { panes: [{ label: "Sector heatmap", readiness: [{ class: "index", sentence: "", short: "", missing: [{ product: "constituents", span: "now", providers: ["ssga"] }] }] }] } };
  expect(readies([sectors], "ssga", "index")).toEqual(["Sector heatmap"]);
});

test("unlocks lists a class for the plugin features alone a link readies there", () => {
  const rows = providers(NODE, LINK, FORMS, PLUGINS);
  expect(unlocks(NODE, ALL, rows, "schwab", [FLOW]).find((one) => one.cls === "equity")!.features).toEqual(["Liquidity"]);
  // Alpaca, linked, adds no orders or data; Liquidity on crypto is all it would ready.
  expect(unlocks(NODE, ALL, rows, "alpaca", [FLOW])).toEqual([{ cls: "crypto", name: "Crypto", orders: 0, data: false, products: [], features: ["Liquidity"] }]);
});

const serve = (provider: string, panel: string, title: string, product: string, classes: string[], ahead: string[]) => ({ provider, panel, title, product, classes, ahead });
const PANELS: PanelsNode = {
  providers: [{ provider: "yahoo", about: "Free market data." }],
  serves: [
    serve("yahoo", "chart", "Chart", "bars", ["equity", "index", "future", "crypto"], ["alpaca", "massive"]),
    serve("yahoo", "chart", "Chart", "quotes", ["equity", "index", "future", "crypto"], ["alpaca", "massive"]),
    serve("yahoo", "chart-events", "Chart events", "earnings", ["equity"], []),
    serve("yahoo", "chart-events", "Chart events", "corporate_actions", ["equity"], ["alpaca"]),
    serve("yahoo", "option-chain", "Option chain", "chains", ["option"], ["alpaca", "tradestation", "massive"]),
    serve("yahoo", "calendar", "Calendar", "earnings", ["equity"], ["massive"]),
    serve("edgar", "financials", "Financials", "fundamentals", ["equity"], []),
    serve("fred", "calendar", "Calendar", "economic", [], []),
  ],
};

test("a panel row says the products, the classes and the chart's intervals; the first-ranked has no tail", () => {
  expect(panelRows(PANELS, NODE, "edgar")).toEqual([{ panel: "financials", title: "Financials", products: [{ word: "statements", after: null }], scope: "equities", after: null }]);
  const [chart] = panelRows(PANELS, NODE, "yahoo");
  expect(chart).toEqual({
    panel: "chart",
    title: "Chart",
    products: [{ word: "bars", after: null }, { word: "quotes", after: null }],
    scope: "equities, crypto, futures, index · 1m, 5m, 30m, 1h, 4h, D",
    after: "after Alpaca, Massive",
  });
});

test("products that rank differently each carry their own tail and the row has none", () => {
  const events = panelRows(PANELS, NODE, "yahoo").find((row) => row.panel === "chart-events")!;
  expect(events.products).toEqual([{ word: "earnings", after: null }, { word: "dividends and splits", after: "after Alpaca" }]);
  expect(events.after).toBeNull();
});

test("one ahead names it; three or more name two and count the rest", () => {
  const rows = panelRows(PANELS, NODE, "yahoo");
  expect(rows.find((row) => row.panel === "calendar")!.after).toBe("after Massive");
  expect(rows.find((row) => row.panel === "option-chain")!.after).toBe("after Alpaca, TradeStation and 1 more");
});

test("a classless product (the economic calendar) has no classes in its words", () => {
  expect(panelRows(PANELS, NODE, "fred")).toEqual([{ panel: "calendar", title: "Calendar", products: [{ word: "economic releases", after: null }], scope: "", after: null }]);
  expect(panelRows(PANELS, NODE, "nobody")).toEqual([]);
  expect(aboutOf(PANELS, "yahoo")).toBe("Free market data.");
});

test("a provider with no link form has no key to unlink; the rest do", () => {
  expect(["yahoo", "edgar"].map((key) => keyless(key, FORMS))).toEqual([true, true]);
  expect(["alpaca", "fred", "databento", "schwab"].map((key) => keyless(key, FORMS))).toEqual([false, false, false, false]);
});

test("offerOf and offerLine list every class traded and every class served, with economic calendar last", () => {
  const node = {
    classes: ["equity", "future"],
    execution: [{ venue: "schwab", class: "equity", offered: true }, { venue: "schwab", class: "future", offered: false }, { venue: "alpaca", class: "equity", offered: true }],
    data: [{ provider: "schwab", class: "equity", serves: true }, { provider: "schwab", class: "future", serves: true }, { provider: "alpaca", class: "equity", serves: true }, { provider: "yahoo", class: "future", serves: true }],
    economic: { provider: "fred", linked: false, releases: [], source: "", as_of: "" },
  } as unknown as CoverageNode;
  expect(offerOf(node, "alpaca")).toEqual({ trade: ["Equities"], data: ["Equities"] });
  expect(offerOf(node, "schwab")).toEqual({ trade: ["Equities"], data: ["Equities", "Futures"] });
  expect(offerOf(node, "fred")).toEqual({ trade: [], data: ["Economic calendar"] });
  expect(offerOf(node, "nobody")).toEqual({ trade: [], data: [] });
  expect(offerLine(node, "schwab")).toBe("Trades Equities · Data for Equities, Futures");
  expect(offerLine(node, "alpaca")).toBe("Trades Equities · Data for Equities");
  expect(offerLine(node, "yahoo")).toBe("Data for Futures");
  expect(offerLine(node, "fred")).toBe("Data for Economic calendar");
  expect(offerLine(node, "nobody")).toBeNull();
});

test("a row on carries its `down` entry off `data/liveness`; the same row off, or one not down, carries none", () => {
  const down = [{ provider: "edgar", reason: "Sign in to EDGAR in its window", reopen: true, state: "sign_in" as const }];
  const rows = providers(NODE, LINK, FORMS, PLUGINS, down);
  expect(rows.find((row) => row.key === "edgar")!.down).toEqual({ reason: "Sign in to EDGAR in its window", reopen: true });
  expect(rows.find((row) => row.key === "yahoo")!.down).toBeNull();
  const off = providers(NODE, { ...LINK, data: { ...LINK.data, edgar: { tier: null, expired: false, enabled: false } } }, FORMS, PLUGINS, down);
  expect(off.find((row) => row.key === "edgar")!.down).toBeNull();
});

test("addsLine names the products and the order features nothing here has yet, in number: 1 order feature, 7 order features", () => {
  expect(addsLine(NODE, LINK, FORMS, PLUGINS, "schwab")).toBe("Adds what you don't have yet: Equities 1 order feature, order book · Options 7 order features, order book · Future options data");
});

test("with nothing linked, addsLine compares each vendor's products with the free sources', and never calls those what you linked", () => {
  const unlinked = { ...NODE, execution: NODE.execution.map((row) => ({ ...row, linked: false })), data: NODE.data.map((row) => (row.provider === "alpaca" ? { ...row, linked: false } : row)) } as CoverageNode;
  expect(addsLine(unlinked, LINK, FORMS, PLUGINS, "unusual-whales")).toBe("Adds what you don't have yet: Equities daily statistics · Options option flow");
  expect(addsLine(unlinked, LINK, FORMS, PLUGINS, "massive")).toMatch(/^Adds what you don't have yet: Equities auction imbalances, daily statistics, trading status · Options /);
  // A vendor of nothing but equity bars, which Yahoo serves free.
  const bars = { ...unlinked, data: unlinked.data.filter((row) => row.provider !== "massive" || row.class === "equity").map((row) => (row.provider === "massive" ? { ...row, reads: { history: ["bars"], live: [], realtime: [], more: [] } } : row)) } as CoverageNode;
  expect(addsLine(bars, LINK, FORMS, PLUGINS, "massive")).toBe("Taji's free sources already cover everything it offers.");
  const linked = { ...bars, data: bars.data.map((row) => (row.provider === "alpaca" ? { ...row, linked: true } : row)) } as CoverageNode;
  expect(addsLine(linked, LINK, FORMS, PLUGINS, "massive")).toBe("What you linked and Taji's free sources already cover everything it offers.");
});
