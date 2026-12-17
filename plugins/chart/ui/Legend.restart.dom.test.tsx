// A layer whose plugin hung and was stopped: its row's ! card says so and carries Restart, which revives the plugin.
import { expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { EQUITY } = await import("@taji/kit/chart/instrument");
const { signal } = await import("./frames");
const { default: Legend } = await import("./Legend");

const CHART = "desk/d/chart/1";
const said = "Loop stopped responding, so Taji stopped it.";
const binding = {
  id: "a",
  name: "Bands",
  meta: { name: "Bands", definition: "loop.bands", legend: [], levels: [], fills: [], show: { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true } },
  v: [50],
} as never;

async function shown(restart: (() => void) | null) {
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  client.setQueryData(["read", `${CHART}/view`], { settings: {} });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const layer = { id: "a", plugin: "loop", model: null, error: said, need: null, dropped: 0, delay: null, newest: null, note: null, raster: null, restart };
  await act(async () =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(Legend, {
          chart: CHART, item: "equity:AAPL", symbol: "AAPL", timeframe: "5m", listing: { description: null, exchange: null }, liveness: "live", delay: null, source: "alpaca", lastTick: 1_790_710_200,
          error: null, code: null, segments: [], gaps: [], draws: [], providers: [], pin: null, rows: [{ t: 1_790_709_900, o: 1, h: 1, l: 1, c: 1, v: 1 }], ha: null, style: "candles", boxSize: null, boxMethod: "ATR(14)",
          onBox: () => {}, hover: () => null, cursor: signal(), indicators: [binding], colours: ["#2962ff"], digits: 2, spec: { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } }, strips: [-1], bands: [],
          compares: [], legs: [], zeroAt: 0, onUncompare: () => {}, hidden: new Set(), onHide: () => {}, moves: () => [], quoted: null, onTitle: () => {}, layers: [layer],
        } as never),
      ),
    ),
  );
  await act(async () => host.querySelector<HTMLButtonElement>(".lg-fault")!.click());
  await until(() => document.querySelector('[data-eid="pane.legend.fault"]') !== null);
  const card = document.querySelector<HTMLElement>('[data-eid="pane.legend.fault"]')!;
  return { card, done: () => act(async () => root.unmount()) };
}

test("a stopped layer's ! card says Taji stopped its plugin, and its Restart revives it", async () => {
  let revived = 0;
  const { card, done } = await shown(() => void revived++);
  expect(card.textContent).toContain(said);
  await act(async () => card.querySelector<HTMLButtonElement>('[data-eid="pane.legend.restart"]')!.click());
  expect(revived).toBe(1);
  await done();
});

test("a layer's other error carries no Restart", async () => {
  const { card, done } = await shown(null);
  expect(card.querySelector('[data-eid="pane.legend.restart"]')).toBeNull();
  await done();
});
