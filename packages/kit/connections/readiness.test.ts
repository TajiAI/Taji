import { expect, test } from "bun:test";
import { classTitle, linkForm, merged, notFor, notForGroup, pluginLine, readyOn, turnedOff, type Readiness } from "./readiness";

const DEPTH = { product: "depth", span: "live", providers: ["ibkr", "schwab", "tradestation"] };
const NEEDS_DEPTH = "Needs order book on equities: link Interactive Brokers, Schwab or TradeStation";
const NO_DEPTH = "Needs order book on futures: no provider serves it";
/** Liquidity: ready on crypto, an order book short on equities, and on futures one no provider serves; each row's `sentence` as the kernel serves it. */
const LIQUIDITY: Readiness = [
  { class: "equity", missing: [DEPTH], sentence: NEEDS_DEPTH, short: "Needs a source · Interactive Brokers, Schwab +1" },
  { class: "crypto", missing: [], sentence: "Ready: order book from Alpaca", short: "Ready · Alpaca" },
  { class: "future", missing: [{ product: "depth", span: "live", providers: [] }], sentence: NO_DEPTH, short: "Not available" },
];

test("a class's state: ready with nothing missing, link when each need has a provider, none when one has none or the class is absent; the kernel's sentence beside it", () => {
  expect(readyOn(LIQUIDITY, "crypto")).toEqual({ state: "ready", missing: [], sentence: "Ready: order book from Alpaca", short: "Ready · Alpaca" });
  expect(readyOn(LIQUIDITY, "equity")).toEqual({ state: "link", missing: [DEPTH], sentence: NEEDS_DEPTH, short: "Needs a source · Interactive Brokers, Schwab +1" });
  expect(readyOn(LIQUIDITY, "future")?.state).toBe("none");
  expect(readyOn(LIQUIDITY, "future")?.sentence).toBe(NO_DEPTH);
  expect(readyOn(LIQUIDITY, "option")).toEqual({ state: "none", missing: [], sentence: "", short: "" });
  // A kernel that serves no readiness leaves a row as it was.
  expect(readyOn(undefined, "equity")).toBeNull();
});

test("not for a class: the kernel's sentence for the class, or the classes it draws on where the kernel has no row", () => {
  expect(notFor("Liquidity", LIQUIDITY, "option")).toBe("Liquidity draws on equities, crypto and futures");
  expect(notFor("Liquidity", LIQUIDITY, "future")).toBe(NO_DEPTH);
  expect(notForGroup("option")).toBe("Not for options");
});

test("the providers turned off are the link's data rows set enabled false", () => {
  expect([...turnedOff({ data: { ssga: { enabled: false }, databento: { enabled: true }, fred: null } })]).toEqual(["ssga"]);
  expect(turnedOff(undefined).size).toBe(0);
});

test("a plugin's readiness merges its layers' and panes' by class: each missing need once, the kernel's sentences of the features short, else of those ready", () => {
  const trades = { product: "trades", span: "live", providers: ["ibkr"] };
  const both = "Needs order book on equities: link Interactive Brokers, Schwab or TradeStation; Needs trades on equities: link Interactive Brokers";
  const plugin = merged([{ label: "Liquidity", readiness: LIQUIDITY }, { label: "Book", readiness: [{ class: "equity", missing: [DEPTH, trades], sentence: both, short: "Needs a source · Interactive Brokers, Schwab +1" }] }, { label: "Pane" }]);
  expect(plugin).toEqual([
    { class: "equity", short: [DEPTH, trades], sentence: `${NEEDS_DEPTH}; ${both}` },
    { class: "crypto", short: [], sentence: "Ready: order book from Alpaca" },
    { class: "future", short: [{ product: "depth", span: "live", providers: [] }], sentence: NO_DEPTH },
  ]);
  expect(merged([{ label: "a" }, { label: "b" }])).toBeNull();
  expect(classTitle("future_option")).toBe("Future options");
});

test("a class partly ready says what the features short of it need, one sentence once; wholly ready, what the features say; a plugin's line is its first class short, else every class's", () => {
  const ready = (cls: string, sentence: string) => [{ class: cls, missing: [], sentence, short: "Ready" }];
  const short = [LIQUIDITY[0]];
  const flow = merged([
    { label: "Prints", readiness: ready("equity", "Ready: trades from Alpaca") },
    { label: "Footprint", readiness: ready("equity", "Ready: trades from Alpaca") },
    { label: "Liquidity", readiness: short },
    { label: "Best bid and ask", readiness: short },
    { label: "Book", readiness: [...short, ...ready("crypto", "Ready: order book from Alpaca")] },
  ])!;
  expect(flow.map((one) => one.sentence)).toEqual([NEEDS_DEPTH, "Ready: order book from Alpaca"]);
  expect(pluginLine(flow)).toBe(NEEDS_DEPTH);
  const pool = merged([{ label: "Levels", readiness: [...ready("equity", "Ready: trades from Alpaca"), ...ready("future", "Ready: trades from Yahoo Finance")] }, { label: "Prints", readiness: ready("equity", "Ready: trades from Alpaca") }])!;
  expect(pool.map((one) => one.sentence)).toEqual(["Ready: trades from Alpaca", "Ready: trades from Yahoo Finance"]);
  expect(pluginLine(pool)).toBe("Ready: trades from Alpaca; Ready: trades from Yahoo Finance");
});

test("a provider's Link opens its form; one linked and off, or with no form, opens Connections", () => {
  const forms = [{ plugin: "schwab", form: "schwab" }, { plugin: "ssga", form: "ssga" }];
  expect(linkForm("schwab", new Set(), forms)).toBe("schwab");
  expect(linkForm("ssga", new Set(["ssga"]), forms)).toBeNull();
  expect(linkForm("ibkr", new Set(), forms)).toBeNull();
  expect(linkForm("schwab", new Set(), undefined)).toBeNull();
});
