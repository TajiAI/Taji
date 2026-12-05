// The chart's chip row on the phone: its range presets post the bottom bar's, Draw shows and hides the drawing strip,
// and Sell | Buy open the ticket on their side, or, the link down, say why they open none.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { loadSettings } = await import("@taji/plugin/test");
const { default: Chips } = await import("./Chips");
const { default: RangeBar } = await import("./RangeBar");
const { default: Sides } = await import("./Sides");
const { LinkNow } = await import("@taji/kit/state/link");
type Link = import("@taji/kit/state/link").Link;

const CHART = "desk/d/chart/1";
const posts: { path: string; body: unknown }[] = [];
const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      posts.push({ path: url.slice("/verb/".length), body: JSON.parse(String(init?.body)) });
      return Response.json({});
    }
    return url === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 });
  }) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const settle = (done: () => boolean) => act(async () => { for (let i = 0; i < 50 && !done(); i++) await new Promise((wake) => setTimeout(wake, 20)); });
const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

async function mount(child: ReturnType<typeof h>) {
  const client = new QueryClient();
  client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:AAPL", timeframe: "1m", style: "candles" });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, child)));
  return root;
}

test("a range chip posts the window its bottom bar preset posts", async () => {
  const rows = [{ t: 1_759_262_400, o: 1, h: 1, l: 1, c: 1, v: 1, closed: true }];
  const sent = async (eid?: string) => {
    posts.length = 0;
    const root = await mount(h(Toolbar.Root, null, h(RangeBar, { chart: CHART, symbol: "equity:AAPL", timeframe: "1m", range: null, rows, onRange: () => {}, eid })));
    await act(async () => at(`${eid ?? "bottom.range"}.1D`)!.click());
    await settle(() => posts.length > 0);
    await act(async () => root.unmount());
    return [...posts];
  };
  const bar = await sent();
  expect(bar.length).toBeGreaterThan(0);
  expect(await sent("ph.chart.range")).toEqual(bar);
});

test("Draw shows the drawing strip as a row under the chips, and hides it pressed again", async () => {
  function Row() {
    const [draw, setDraw] = useState(false);
    return h(Chips, { deskId: "d", chart: CHART, active: true, draw, onDraw: setDraw, onExpand: null });
  }
  const root = await mount(h(Row));
  const draw = at("ph.chart.draw")!;
  expect(draw.getAttribute("aria-pressed")).toBe("false");
  expect(document.querySelector(".ch-top .tl-dock")).toBeNull();
  await act(async () => draw.click());
  expect(draw.getAttribute("aria-pressed")).toBe("true");
  expect(document.querySelector(".ch-top .tl-dock")?.getAttribute("aria-orientation")).toBe("horizontal");
  await act(async () => draw.click());
  expect(document.querySelector(".ch-top .tl-dock")).toBeNull();
  await act(async () => root.unmount());
});

test("Buy opens the ticket on Buy and Sell on Sell, each priced off its side of the quote; words alone while the link is down", async () => {
  const opened: string[] = [];
  const price = (px: number) => px.toFixed(2);
  const sides = (state: Link["state"]) => h(LinkNow.Provider, { value: { state, heard: "2:41 PM", stale: false } }, h(Sides, { bid: 185.2, ask: 185.24, price, onSide: (side) => opened.push(side) }));
  const root = await mount(sides("on"));
  expect([at("ph.chart.sell")!.textContent, at("ph.chart.buy")!.textContent]).toEqual(["Sell 185.20", "Buy 185.24"]);
  await act(async () => at("ph.chart.buy")!.click());
  await act(async () => at("ph.chart.sell")!.click());
  expect(opened).toEqual(["Buy", "Sell"]);
  await act(async () => root.render(sides("off")));
  expect(at("ph.chart.sides")!.hasAttribute("data-off")).toBe(true);
  expect(at("ph.chart.buy")!.textContent).toBe("Buy");
  expect(at("ph.chart.refusal")).toBeNull();
  await act(async () => root.unmount());
});

test("Sell while the link is down opens no ticket: the line under Sell and Buy says why", async () => {
  const opened: string[] = [];
  const root = await mount(h(LinkNow.Provider, { value: { state: "off", heard: "2:41 PM", stale: false } }, h(Sides, { bid: 185.2, ask: 185.24, price: (px) => px.toFixed(2), onSide: (side) => opened.push(side) })));
  await act(async () => at("ph.chart.sell")!.click());
  expect(opened).toEqual([]);
  expect(at("ph.chart.refusal")!.textContent).toBe("Can't reach your device. Orders are refused, not queued.");
  expect(at("ph.chart.sell")!.getAttribute("aria-describedby")).toBe(at("ph.chart.refusal")!.id);
  await act(async () => root.unmount());
});
