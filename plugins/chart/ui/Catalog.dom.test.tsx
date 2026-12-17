// The Indicators dialog over the plugin layers' readiness on an option chart: ready, then a link's with its Link beside
// the row, then the folded rows not for options, each disabled with its reason.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import type { CatalogRow } from "./Catalog";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { loadSettings } = await import("@taji/plugin/test");
const { default: Catalog } = await import("./Catalog");

const CHART = "desk/d/chart/1";
const READY = "Ready: order book from Alpaca";
const NEEDS = "Needs order book on options: link Schwab";
const ready = (cls: string, providers?: string[]) => [{ class: cls, sentence: providers ? NEEDS : READY, short: "", missing: providers ? [{ product: "depth", span: "live", providers }] : [] }];
const row = (id: string, title: string, category: string, readiness?: CatalogRow["readiness"]): CatalogRow => ({
  id,
  kind: category === "Plugins" ? "layer" : "indicator",
  title,
  about: "",
  origin: "taji",
  schema: null,
  indicator: { name: id, short: title, category, defaults: {} },
  needs: [],
  readiness: readiness ?? [],
});
const CATALOG = [
  row("sma@1", "Moving Average Simple", "Trend"),
  row("p.prints", "Prints", "Plugins", ready("option")),
  row("p.liq", "Liquidity", "Plugins", ready("option", ["schwab"])),
  row("p.gex", "GEX levels", "Plugins", ready("equity")),
];

const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL) => (String(input) === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 }))) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const groups = () => [...document.querySelectorAll('.ix-list [role="rowgroup"]')].map((one) => [one.getAttribute("aria-label"), [...one.querySelectorAll(".ix-row")].map((cell) => cell.getAttribute("data-name"))]);

test("plugin rows sort by readiness; a link's Link is a button beside its option; the rows not for options fold, disabled with their reason", async () => {
  const client = new QueryClient();
  for (const [path, data] of [
    ["desk/d/catalog?kind=indicator,layer", { rows: CATALOG }],
    [`${CHART}/view`, { symbol: "option:AAPL251017C00190000" }],
    ["link", {}],
    ["link/forms", { forms: [{ plugin: "schwab", form: "schwab" }] }],
  ] as const)
    client.setQueryData(["read", path], data);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Catalog, { chart: CHART, trigger: h("button", { "data-eid": "open" }, "Indicators") }))));
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="open"]')!.click());

  expect(groups()).toEqual([
    ["Script name", ["sma@1"]],
    ["Plugins", ["p.prints", "p.liq"]],
    ["Not for options", []],
  ]);
  const liquidity = document.querySelector('[data-name="p.liq"]')!;
  expect(liquidity.querySelector("button")).toBeNull();
  expect(liquidity.querySelector(".ix-need")!.textContent).toBe(NEEDS);
  expect(liquidity.getAttribute("data-tip")).toBe(NEEDS);
  const link = liquidity.nextElementSibling!.querySelector("button")!;
  expect([link.tagName, link.textContent, link.getAttribute("aria-label")]).toEqual(["BUTTON", "Link", "Link for Liquidity"]);

  const fold = document.querySelector<HTMLButtonElement>('[data-eid="indicators.aside"]')!;
  expect(fold.getAttribute("aria-expanded")).toBe("false");
  await act(async () => fold.click());
  expect(fold.getAttribute("aria-expanded")).toBe("true");
  const gex = document.querySelector('[data-name="p.gex"]')!;
  // `data-disabled` is what the float's option ink leaves to the row's own disabled ink.
  expect([gex.getAttribute("aria-disabled"), gex.getAttribute("data-disabled"), gex.getAttribute("data-tip")]).toEqual(["true", "true", "GEX levels draws on equities"]);
  await act(async () => root.unmount());
});

const SENTENCE = "tested on AAPL, MSFT, crosses above the 20-bar mean: Mean reversion: 61% hit over 5 bars, 214 signals";

test("a tested row draws its badge's sentence as muted text with the whole of it in the tip; an untested row or one without a badge draws none", async () => {
  const client = new QueryClient();
  const rows = [
    { ...row("rsi@1", "Relative Strength Index", "Momentum"), badge: { tested: false, study: null, at_utc: null, text: "untested" } },
    { ...row("sma@1", "Moving Average Simple", "Trend"), badge: { tested: true, study: "s1", at_utc: 1_700_000_000, text: SENTENCE } },
    row("ema@1", "Moving Average Exponential", "Trend"),
  ];
  for (const [path, data] of [
    ["desk/d/catalog?kind=indicator,layer", { rows }],
    [`${CHART}/view`, { symbol: "AAPL" }],
    ["link", {}],
    ["link/forms", { forms: [] }],
  ] as const)
    client.setQueryData(["read", path], data);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Catalog, { chart: CHART, trigger: h("button", { "data-eid": "open" }, "Indicators") }))));
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="open"]')!.click());

  const badge = (name: string) => document.querySelector(`[data-name="${name}"] .badge`);
  expect(badge("rsi@1")).toBeNull();
  expect(badge("sma@1")!.textContent).toBe(SENTENCE);
  expect(badge("sma@1")!.getAttribute("data-tip")).toBe(SENTENCE);
  expect(badge("ema@1")).toBeNull();
  await act(async () => root.unmount());
});

test("My scripts lists a Desk custom that compiles and leaves out one whose seated version did not", async () => {
  const client = new QueryClient();
  const rows = [
    { ...row("pulse", "Pulse", "My scripts"), origin: "yours" },
    { ...row("broken", "broken", "My scripts"), origin: "yours", about: "@1 did not compile", indicator: null },
  ];
  for (const [path, data] of [
    ["desk/d/catalog?kind=indicator,layer", { rows }],
    [`${CHART}/view`, { symbol: "AAPL" }],
    ["link", {}],
    ["link/forms", { forms: [] }],
  ] as const)
    client.setQueryData(["read", path], data);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Catalog, { chart: CHART, trigger: h("button", { "data-eid": "open" }, "Indicators") }))));
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="open"]')!.click());
  const mine = [...document.querySelectorAll<HTMLElement>('.ix-nav [role="tab"]')].find((tab) => tab.textContent === "My scripts")!;
  await act(async () => mine.click());

  expect(groups()).toEqual([["Script name", ["pulse"]]]);
  await act(async () => root.unmount());
});
