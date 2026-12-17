// What a print costs the ladder: never a rescan of the chart's history, and a render of only the rungs it changed.
import { afterAll, afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom, until } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom();
globalThis.ResizeObserver = class {
  observe() {}
  disconnect() {}
  unobserve() {}
} as unknown as typeof ResizeObserver;
// Twenty 24px rows.
const height = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 480 });
afterAll(() => Object.defineProperty(HTMLElement.prototype, "clientHeight", height!));
globalThis.fetch = (async () => new Response(JSON.stringify({ error: "not_found" }), { status: 404 })) as unknown as typeof fetch;

/** Rows `precision` scanned, and rungs drawn: each rung's render places its two cells (`edge`). */
const seen = { scanned: 0, edges: 0 };
const at = (spec: string) => Bun.resolveSync(spec, import.meta.dir);
await mockModule<typeof import("@taji/kit/chart/instrument")>(at("@taji/kit/chart/instrument"), (real) => ({
  precision: (rows: Parameters<typeof real.precision>[0], spec: Parameters<typeof real.precision>[1]) => ((seen.scanned += rows.length), real.precision(rows, spec)),
}));
await mockModule<typeof import("./rows")>(at("./rows"), (real) => ({
  edge: (...args: Parameters<typeof real.edge>) => (seen.edges++, real.edge(...args)),
}));
const { barsArrow, live, ROW_ARROWS, sent } = await import("@taji/plugin/test");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Ladder } = await import("./Ladder");

const CHART = "desk/d/chart/1";
// A pair with no served tick, as Alpaca's: its precision is read off the bars.
const BTC = { symbol: "crypto:BTC/USD", timeframe: "5m", instrument: { class: "crypto", price_format: "decimal", facts: { ticks: [], qty_step: "0.0001", min_qty: "0.0001" } } };
const BARS = 500;
const streamId = (product: string) => sent.findLast((one) => one.type === "stream" && one.product === product)!.id;
const print = (price: string) => live().frame({ type: "rows", id: streamId("trades"), history: false }, ROW_ARROWS["get/trades"]({ rows: [{ symbol: "BTC/USD", price, size: "0.01" }] }));
const history = () => {
  const t = Array.from({ length: BARS }, (_, i) => 1_790_000_000 + 300 * i);
  const c = t.map((_, i) => 100 + (i % 7) * 0.01);
  live().frame({ type: "rows", id: streamId("bars"), history: true, load: true }, barsArrow({ parts: [{ symbol: "BTC/USD", rows: { t, o: c, h: c, l: c, c, v: t.map(() => 1) } }] }, new URLSearchParams({ timeframe: "5m" })));
};
const lastRow = () => document.querySelector<HTMLElement>('[data-eid="ladder.row"][data-last]');

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  unmount = async () => {};
});

/** The ladder on BTC/USD over its history, its last 100.03 off a print, unmounted after the test. */
async function mounted() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], BTC);
  sent.length = 0;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/1" />
      </QueryClientProvider>,
    ),
  );
  await until(() => ["trades", "bars"].every((product) => sent.some((one) => one.type === "stream" && one.product === product)));
  await act(async () => (history(), print("100.03")));
  expect(document.querySelectorAll('[data-eid="ladder.row"]').length).toBe(20);
  expect(lastRow()?.dataset.price).toBe("100.03");
  seen.scanned = 0;
  seen.edges = 0;
  unmount = () => act(async () => root.unmount());
}

const prints = async (price: string, n: number) => {
  for (let k = 0; k < n; k++) {
    await act(async () => print(price));
  }
};

test("a print rescans none of the chart's history", async () => {
  await mounted();
  await prints("100.03", 5);
  expect(seen.scanned).toBeLessThan(BARS);
});

test("a print renders only the rungs it moved, and the new one draws the last at once", async () => {
  await mounted();
  await prints("100.03", 5);
  expect(seen.edges).toBe(0);
  // The last moves a row: its old rung and its new one render, each placing its two cells.
  await prints("100.04", 1);
  expect(lastRow()?.dataset.price).toBe("100.04");
  expect(seen.edges).toBe(4);
});
