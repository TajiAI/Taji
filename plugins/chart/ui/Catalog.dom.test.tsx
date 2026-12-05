// The Indicators dialog over the plugin layers' readiness on an option chart: ready, then a link's with its Link beside
// the option, then the folded rows not for options, each disabled with its reason.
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
const ready = (cls: string, providers?: string[]) => [{ class: cls, missing: providers ? [{ product: "depth", span: "live", providers }] : [] }];
const row = (definition: string, title: string, category: string, readiness?: CatalogRow["readiness"]): CatalogRow => ({ definition, name: definition, title, short: title, description: "", category, defaults: {}, schema: null, readiness });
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

const groups = () => [...document.querySelectorAll('.ix-list [role="group"]')].map((one) => [one.getAttribute("aria-label"), [...one.querySelectorAll('[role="option"]')].map((option) => option.getAttribute("data-name"))]);

test("plugin rows sort by readiness; a link's Link is a button beside its option; the rows not for options fold, disabled with their reason", async () => {
  const client = new QueryClient();
  for (const [path, data] of [
    ["desk/d/catalog", CATALOG],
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
  expect(liquidity.querySelector(".ix-need")!.textContent).toBe("Needs order book · schwab");
  const link = liquidity.nextElementSibling as HTMLButtonElement;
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
