// A custom layer whose plugin hung: its builder is opened with the plugin's row (its name, whether your agent wrote it),
// its legend row carries the stop's sentence and a Restart, and the Restart revives the plugin and builds the layer again.
import { afterAll, beforeAll, expect, mock, test } from "bun:test";
import { tableFromArrays, tableToIPC } from "apache-arrow";
import * as windowSdk from "@taji/plugin/window";
import * as layerSdk from "@taji/plugin/layer";
import { registerDom } from "@taji/kit/test/dom";
import type { Renderer } from "./draw";
import type { Indicator } from "./marks";
import type { Drawn, Leased } from "./PluginLayers";

registerDom();
type Hear = Parameters<typeof windowSdk.market>[0];
let hear: Hear | null = null;
const sent: Record<string, unknown>[] = [];
mock.module("@taji/plugin/window", () => ({ ...windowSdk, market: (user: Hear) => ((hear = user), (msg: object) => void sent.push(msg as Record<string, unknown>)) }));
const SAID = "Loop stopped responding, so Taji stopped it.";
const opened: [string, unknown][] = [];
let gone: string | null = SAID;
let [restarts, builds] = [0, 0];
mock.module("@taji/plugin/layer", () => ({
  ...layerSdk,
  frameBuilder: (src: string, by: unknown) => {
    opened.push([src, by]);
    return {
      lastMs: 0,
      get gone() {
        return gone;
      },
      restart: () => ((restarts += 1), (gone = null)),
      build: () => ((builds += 1), gone ? Promise.reject(new Error(gone)) : Promise.resolve({})),
      dispose() {},
    };
  },
}));
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { useLayers } = await import("./PluginLayers");
const { signal } = await import("./frames");
const { documentPalette } = await import("./palette");
const [leased, hidden, camera, canvas, foot] = [[] as Leased[], new Set<string>(), signal(), { current: null }, { bands: new Map(), total: 0 }];

const real = globalThis.fetch;
beforeAll(() => void (globalThis.fetch = (async () => new Response("{}", { status: 404 })) as unknown as typeof fetch));
afterAll(() => void (globalThis.fetch = real));

const LOOP = {
  id: "loop",
  name: "Loop",
  source: "written",
  version: "1",
  layers: [{ id: "loop.bands", label: "Bands", product: "loop.levels", renderer: "ui/bands.js", shader: null, slot: "above", streams: false, style: [] }],
  products: [{ product: "loop.levels", shape: "values", columns: [{ name: "ts_utc" }, { name: "level", type: "float", unit: "price" }] }],
};
const BOUND = [{ id: "b1", meta: { definition: "loop.bands", reads: [{ product: "loop.levels", query: "symbols=equity:AAPL" }] } }] as unknown as Indicator[];
const engine = { backend: () => "webgpu", setLayers() {}, setBodyShare() {}, setFoot() {} } as unknown as Renderer;


test("a stopped custom layer names its plugin's row to its builder, says the stop with a Restart, and builds again once revived", async () => {
  const OPEN = Date.UTC(2026, 8, 29, 13, 30) / 1000;
  const bars = [0, 1, 2].map((k) => OPEN + k * 300);
  const view = { view: { x0: OPEN * 1000, x1: (OPEN + 900) * 1000, y0: 90, y1: 110 }, lod: { msPerPx: 1000, pricePerPx: 0.01 } };
  let drawn: Drawn[] = [];
  function Probe() {
    drawn = useLayers({ chart: "desk/d/chart/1", engine, canvas, lost: 0, indicators: BOUND, leased, hidden, times: bars, timeframe: "5m", session: null, mode: "linear", flip: false, palette: documentPalette(), camera, frame: () => view, price: String, onRasterStep: () => {}, onOverPrice: () => {}, foot });
    return null;
  }
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["read", "plugins"], [LOOP]);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Probe))));
  expect(opened).toEqual([["/plugin/loop/layer/bands", { name: "Loop", written: true }]]);
  const got = sent.find((msg) => msg.type === "get" && msg.product === "loop.levels")!;
  const rows = tableFromArrays({ ts_utc: Float64Array.of(OPEN), knowable_utc: Float64Array.of(OPEN), level: Float64Array.of(100) });
  await act(async () => hear!.frame({ type: "rows", id: got.id, seq: 1 } as never, tableToIPC(rows)));
  expect(drawn.map((one) => [one.error, typeof one.restart])).toEqual([[SAID, "function"]]);
  const before = builds;
  await act(async () => drawn[0]!.restart!());
  expect(restarts).toBe(1);
  expect(builds).toBeGreaterThan(before);
  expect(drawn.map((one) => [one.error, one.restart])).toEqual([[null, null]]);
  await act(async () => root.unmount());
});
