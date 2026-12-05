// The phone's Indicators: the chart's indicators listed, Add indicator's search over the Desk's catalog, and a pick added
// through the dialog's own post, the list back and showing it.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import type { CatalogRow } from "./Catalog";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { loadSettings } = await import("@taji/plugin/test");
const { default: IndicatorSheet } = await import("./IndicatorSheet");

const CHART = "desk/d/chart/1";
const row = (definition: string, title: string, category: string): CatalogRow => ({ definition, name: title, title, short: title, description: "", category, defaults: { period: 20 }, schema: null });
const CATALOG = [row("sma@1", "Moving Average Simple", "Moving averages"), row("vwap@1", "VWAP", "Volume"), row("vwma@1", "VWMA", "Moving averages"), row("rsi@1", "Relative Strength Index", "Oscillators")];
const MA = { id: "0199a1b2-0000-7000-8000-0000000005a1", definition: { source: "MA" } };
const VWAP = { id: "0199a1b2-0000-7000-8000-0000000005a2", definition: { source: "VWAP" } };

const posts: { path: string; body: unknown }[] = [];
const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      posts.push({ path: url.slice("/verb/".length), body: JSON.parse(String(init?.body)) });
      return Response.json({ id: VWAP.id });
    }
    return url === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 });
  }) as typeof fetch;
  unload = await loadSettings();
  Object.defineProperty(globalThis, "visualViewport", { value: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }), configurable: true });
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const button = (name: string) => [...document.querySelectorAll<HTMLButtonElement>(".ksheet button")].find((one) => one.textContent === name || one.getAttribute("aria-label") === name);
const listed = () => [...document.querySelectorAll(".ind-row .ind-name")].map((one) => one.textContent);
const settle = (done: () => boolean) => act(async () => { for (let i = 0; i < 50 && !done(); i++) await Bun.sleep(20); });

test("Add indicator searches the catalog by category, a pick posts the dialog's add, and the list is back showing it", async () => {
  const client = new QueryClient();
  client.setQueryData(["read", `${CHART}/indicators`], [MA]);
  client.setQueryData(["read", `${CHART}/view`], {});
  client.setQueryData(["read", "desk/d/catalog"], CATALOG);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(IndicatorSheet, { chart: CHART, open: true, onClose: () => {} }))));
  const sheet = document.querySelector<HTMLDialogElement>(".ksheet")!;
  expect(sheet.dataset.h).toBe("half");
  expect(listed()).toEqual(["MA"]);
  expect(button("Settings for MA")).toBeDefined();
  expect(button("Remove MA")).toBeDefined();

  await act(async () => button("Add indicator")!.click());
  expect(sheet.dataset.h).toBe("full");
  const search = document.querySelector<HTMLInputElement>('[data-eid="ph.ind.search"]')!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(search, "vw");
    search.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const groups = [...document.querySelectorAll('.ksheet [role="group"]')].map((one) => [one.getAttribute("aria-label"), [...one.querySelectorAll(".ind-pick")].map((pick) => pick.textContent)]);
  expect(groups).toEqual([
    ["Moving averages", ["VWMA"]],
    ["Volume", ["VWAP"]],
  ]);

  await act(async () => button("VWAP")!.click());
  await settle(() => posts.length > 0);
  expect(posts).toEqual([{ path: `${CHART}/add_indicator`, body: { definition: "vwap@1", params: { period: 20 } } }]);
  expect(sheet.dataset.h).toBe("half");
  expect(button("Add indicator")).toBeDefined();
  // The kernel's change to the bindings lands in the read the list draws.
  await act(async () => client.setQueryData(["read", `${CHART}/indicators`], [MA, VWAP]));
  await settle(() => listed().length === 2);
  expect(listed()).toEqual(["MA", "VWAP"]);
  await act(async () => root.unmount());
});
