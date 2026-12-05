import { expect, test } from "bun:test";
import { setProviders } from "../link/forms";
import { classLine, classTitle, linkForm, merged, needLine, needOn, needSentence, notFor, notForGroup, pluginLine, readyLine, readyOn, turnedOff, type Readiness } from "./readiness";

setProviders([
  { id: "ibkr", name: "Interactive Brokers" },
  { id: "schwab", name: "Schwab" },
  { id: "tradestation", name: "TradeStation" },
  { id: "ssga", name: "SSGA" },
]);
const DEPTH = { product: "depth", span: "live", providers: ["ibkr", "schwab", "tradestation"] };
/** Liquidity: ready on crypto, an order book short on equities, and on futures one no provider serves. */
const LIQUIDITY: Readiness = [
  { class: "equity", missing: [DEPTH] },
  { class: "crypto", missing: [] },
  { class: "future", missing: [{ product: "depth", span: "live", providers: [] }] },
];

test("a class's state: ready with nothing missing, link when each need has a provider, none when one has none or the class is absent", () => {
  expect(readyOn(LIQUIDITY, "crypto")).toEqual({ state: "ready", missing: [] });
  expect(readyOn(LIQUIDITY, "equity")).toEqual({ state: "link", missing: [DEPTH] });
  expect(readyOn(LIQUIDITY, "future")?.state).toBe("none");
  expect(readyOn(LIQUIDITY, "option")).toEqual({ state: "none", missing: [] });
  // A kernel that serves no readiness leaves a row as it was.
  expect(readyOn(undefined, "equity")).toBeNull();
});

test("the words: a product as a person says it, providers by their names, a list ending in or", () => {
  expect(needLine(DEPTH)).toBe("Needs order book · Interactive Brokers, Schwab, TradeStation");
  expect(needSentence([DEPTH], new Set())).toBe("Needs order book: link Interactive Brokers, Schwab or TradeStation");
  expect(needSentence([{ product: "constituents", span: "now", providers: ["ssga"] }], new Set(["ssga"]))).toBe("Needs index members: turn on SSGA");
  expect(needSentence([DEPTH, { product: "chains", span: "history", providers: ["schwab"] }], new Set(["ibkr"]))).toBe(
    "Needs order book: link Schwab or TradeStation or turn on Interactive Brokers; Needs option chains: link Schwab",
  );
});

test("not for a class: the classes it draws on, or the need no provider serves there", () => {
  expect(notFor("Liquidity", LIQUIDITY, "option")).toBe("Liquidity draws on equities, crypto and futures");
  expect(notFor("Liquidity", LIQUIDITY, "future")).toBe("No provider serves order book for futures");
  expect(notForGroup("option")).toBe("Not for options");
});

test("the providers turned off are the link's data rows set enabled false", () => {
  expect([...turnedOff({ data: { ssga: { enabled: false }, databento: { enabled: true }, fred: null } })]).toEqual(["ssga"]);
  expect(turnedOff(undefined).size).toBe(0);
});

test("a plugin's readiness merges its layers' and panes' by class: the features ready there, each missing need once with the features short of it", () => {
  const trades = { product: "trades", span: "live", providers: ["ibkr"] };
  const plugin = merged([{ label: "Liquidity", readiness: LIQUIDITY }, { label: "Book", readiness: [{ class: "equity", missing: [DEPTH, trades] }] }, { label: "Pane" }]);
  expect(plugin).toEqual([
    { class: "equity", ready: [], short: [{ need: DEPTH, features: ["Liquidity", "Book"] }, { need: trades, features: ["Book"] }] },
    { class: "crypto", ready: ["Liquidity"], short: [] },
    { class: "future", ready: [], short: [{ need: { product: "depth", span: "live", providers: [] }, features: ["Liquidity"] }] },
  ]);
  expect(merged([{ label: "a" }, { label: "b" }])).toBeNull();
  expect(needOn(DEPTH, "equity", new Set(["schwab"]))).toBe("Needs order book on equities · link Interactive Brokers or TradeStation or turn on Schwab");
  expect(needOn(DEPTH, null, new Set())).toBe("Needs order book · link Interactive Brokers, Schwab or TradeStation");
  expect(readyLine([{ class: "equity" }, { class: "future" }])).toBe("Ready on equities, futures");
  expect(classTitle("future_option")).toBe("Future options");
});

test("a class partly ready names its ready features, then those short and what readies them; wholly ready or short keeps its words", () => {
  const ready = (cls: string) => [{ class: cls, missing: [] }];
  const short = [{ class: "equity", missing: [DEPTH] }];
  const flow = merged([
    { label: "Prints", readiness: ready("equity") },
    { label: "Footprint", readiness: ready("equity") },
    { label: "Liquidity", readiness: short },
    { label: "Best bid and ask", readiness: short },
    { label: "Book", readiness: [...short, ...ready("crypto")] },
  ])!;
  const off = new Set<string>();
  expect(pluginLine(flow, off)).toBe("Prints and Footprint ready on equities · Liquidity, Best bid and ask and Book need order book · link Interactive Brokers, Schwab or TradeStation");
  expect(classLine(flow[0]!, off, false)).toBe("Prints and Footprint ready · Liquidity, Best bid and ask and Book need order book · link Interactive Brokers, Schwab or TradeStation");
  expect(classLine(flow[1]!, off, false)).toBe("Ready");
  // One feature short agrees with it; one wholly short keeps today's line.
  expect(classLine({ class: "equity", ready: ["Prints"], short: [{ need: DEPTH, features: ["Book"] }] }, off, false)).toBe("Prints ready · Book needs order book · link Interactive Brokers, Schwab or TradeStation");
  expect(pluginLine(merged([{ label: "Book", readiness: short }])!, off)).toBe("Needs order book on equities · link Interactive Brokers, Schwab or TradeStation");
  expect(pluginLine(merged([{ label: "Prints", readiness: [...ready("equity"), ...ready("future")] }])!, off)).toBe("Ready on equities, futures");
});

test("a provider's Link opens its form; one linked and off, or with no form, opens Connections", () => {
  const forms = [{ plugin: "schwab", form: "schwab" }, { plugin: "ssga", form: "ssga" }];
  expect(linkForm("schwab", new Set(), forms)).toBe("schwab");
  expect(linkForm("ssga", new Set(["ssga"]), forms)).toBeNull();
  expect(linkForm("ibkr", new Set(), forms)).toBeNull();
  expect(linkForm("schwab", new Set(), undefined)).toBeNull();
});
