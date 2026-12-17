// A folded legend is one line of its rows' names; pressed, it posts the unfold through the view's settings.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { loadSettings } = await import("@taji/plugin/test");
const { EQUITY } = await import("@taji/kit/chart/instrument");
const { signal } = await import("./frames");
const { default: Legend, foldPost } = await import("./Legend");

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

const rsi = {
  id: "a",
  name: "RSI",
  meta: { name: "RSI", definition: "rsi@1", legend: [], levels: [], fills: [], show: { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true } },
  v: [50],
} as never;

test("a folded legend's names line, pressed, posts the unfold", async () => {
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  client.setQueryData(["read", `${CHART}/view`], { settings: { indicators_folded: true } });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(Legend, {
          chart: CHART, item: "equity:AAPL", symbol: "AAPL", timeframe: "5m", listing: { description: null, exchange: null }, liveness: "live", delay: null, source: "alpaca", lastTick: 1_790_710_200,
          error: null, code: null, segments: [], gaps: [], draws: [], providers: [], pin: null, rows: [{ t: 1_790_709_900, o: 1, h: 1, l: 1, c: 1, v: 1 }], ha: null, style: "candles", boxSize: null, boxMethod: "ATR(14)",
          onBox: () => {}, hover: () => null, cursor: signal(), indicators: [rsi], colours: ["#2962ff"], digits: 2, spec: { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } }, strips: [-1], bands: [],
          compares: [], legs: [], zeroAt: 0, onUncompare: () => {}, hidden: new Set(), onHide: () => {}, moves: () => [], quoted: null, onTitle: () => {},
        } as never),
      ),
    ),
  );
  const line = document.querySelector<HTMLElement>('[data-eid="pane.legend.folded"]')!;
  expect(line.textContent).toBe("RSI");
  await act(async () => line.click());
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: foldPost(CHART, false).path, body: { settings: { indicators_folded: false } } }]);
  await act(async () => root.unmount());
});
