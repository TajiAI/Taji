// A chart head's quick picks, and the plot menu's rows that reach its folded Compare and bar style.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Menu } = await import("@base-ui/react/menu");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { loadSettings } = await import("@taji/plugin/test");
const { setApi } = await import("./apis");
const { default: Head, PlotRows, StyleMenu } = await import("./Head");
type PaneApi = import("./Pane").PaneApi;

const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL) =>
    String(input) === "/read/ui/settings" ? Response.json({ "taji.styles.pinned": ["line", "area"] }) : new Response("{}", { status: 404 })) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const CHART = "desk/d/chart/1";
const pane = { deskId: "d", chart: CHART, place: "d/1", paneId: 1, active: true, maximized: false, onMaximize: null, linked: false };
const settle = (done: () => boolean) => act(async () => { for (let i = 0; i < 50 && !done(); i++) await new Promise((wake) => setTimeout(wake, 20)); });

const FOOT = "taji-orderflow.footprint";
const plugin = { id: "taji-orderflow", enabled: true, layers: [{ id: FOOT, label: "Footprint", product: FOOT, renderer: "taji.footprint", slot: "main" }] };

async function mount(children: ReturnType<typeof h>[], reads: Record<string, unknown> = {}) {
  const client = new QueryClient();
  client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:AAPL", timeframe: "5m", style: "candles" });
  for (const [node, data] of Object.entries(reads)) client.setQueryData(["read", node], data);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, ...children)));
  return root;
}

test("the head shows one pinned style, the last pinned; the rest stay in its menu", async () => {
  const root = await mount([h(Head, pane)]);
  expect([...document.querySelectorAll('[data-eid^="w.1.style."]')].map((one) => one.getAttribute("data-eid"))).toEqual(["w.1.style.area"]);
  await act(async () => root.unmount());
});

test("the plot menu's Compare row opens the head's Compare dialog, and its style rows set the pane's style", async () => {
  const styles: string[] = [];
  setApi(CHART, { setStyle: (style: string) => styles.push(style) } as unknown as PaneApi);
  const menu = h(Menu.Root, { open: true }, h(Menu.Trigger, { hidden: true }), h(Menu.Portal, null, h(Menu.Positioner, null, h(Menu.Popup, null, h(PlotRows, { chart: CHART, style: "candles" })))));
  const root = await mount([h(Head, pane), menu]);
  expect(document.querySelector('[data-eid="search"]')).toBeNull();
  await act(async () => (document.querySelector('[data-eid="pane.menu.compare"]') as HTMLElement).click());
  await settle(() => document.querySelector('[data-eid="search"]') !== null);
  expect(document.querySelector('[data-eid="search"]')).not.toBeNull();

  await act(async () => (document.querySelector('[data-eid="pane.menu.style"]') as HTMLElement).click());
  await settle(() => document.querySelector('[data-eid="pane.menu.style.menu"]') !== null);
  const rows = [...document.querySelectorAll('[data-eid="pane.menu.style.menu"] [role="menuitemradio"]')] as HTMLElement[];
  expect(rows.find((row) => row.getAttribute("aria-checked") === "true")?.textContent).toBe("Candles");
  await act(async () => rows.find((row) => row.textContent === "Line")!.click());
  expect(styles).toEqual(["line"]);
  setApi(CHART, null);
  await act(async () => root.unmount());
});

async function openStyles(reads: Record<string, unknown>) {
  const root = await mount([h(Toolbar.Root, null, h(StyleMenu, { eid: "w.1.style", chart: CHART, style: "candles" }))], reads);
  await act(async () => (document.querySelector('[data-eid="w.1.style"]') as HTMLElement).click());
  await settle(() => document.querySelector('[data-style="volume_footprint"]') !== null);
  return { root, entry: () => document.querySelector('[data-style="volume_footprint"]') as HTMLElement };
}

test("Volume footprint stays off, saying why, until a footprint layer is installed; tick styles keep their reason", async () => {
  const { root, entry } = await openStyles({});
  expect(entry().hasAttribute("data-disabled")).toBe(true);
  expect(entry().getAttribute("data-tip")).toBe("Needs a footprint plugin");
  expect(document.querySelector('[data-style="tpo"]')!.getAttribute("data-tip")).toBe("Needs tick data; Taji charts 1m and up");
  await act(async () => root.unmount());
});

test("Volume footprint is checked while the chart binds the layer, and a click adds or removes that binding", async () => {
  const posts: { path: string; body: unknown }[] = [];
  const was = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method === "POST") {
      posts.push({ path: String(input), body: JSON.parse(String(init.body)) });
      return Response.json({});
    }
    return was(input, init);
  }) as typeof fetch;
  const catalog = [{ definition: FOOT, defaults: { depth: 3 } }];
  const off = await openStyles({ plugins: [plugin], [`desk/d/catalog`]: catalog, [`${CHART}/indicators`]: [] });
  expect(off.entry().hasAttribute("data-disabled")).toBe(false);
  expect(off.entry().hasAttribute("data-checked")).toBe(false);
  await act(async () => off.entry().click());
  await act(async () => off.root.unmount());
  const on = await openStyles({ plugins: [plugin], [`desk/d/catalog`]: catalog, [`${CHART}/indicators`]: [{ id: "b1", definition: { id: FOOT, source: "" } }] });
  expect(on.entry().hasAttribute("data-checked")).toBe(true);
  await act(async () => on.entry().click());
  await act(async () => on.root.unmount());
  globalThis.fetch = was;
  expect(posts.map(({ path, body }) => [path, body])).toEqual([
    [expect.stringContaining(`${CHART}/add_indicator`), { definition: FOOT, params: { depth: 3 } }],
    [expect.stringContaining(`${CHART}/remove_indicator`), { id: "b1" }],
  ]);
});
