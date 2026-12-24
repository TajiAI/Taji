// With no layer bound, `useLayers` renders its pane for nothing: its list is empty whatever the renderer does. The shown
// answer's lease layers draw beside the chart's bindings, on the lease's chart and symbol only, and leave when another is recalled.
import { afterAll, beforeAll, expect, jest, mock, spyOn, test } from "bun:test";
import { tableFromArrays, tableToIPC } from "apache-arrow";
import * as windowSdk from "@taji/plugin/window";
import { answered, registerDom } from "@taji/kit/test/dom";
import type { Renderer } from "./draw";
import type { Indicator } from "./marks";
import type { Answer, LayoutNode } from "@taji/kit/shell/layout";
import type { Drawn, Leased } from "./PluginLayers";

registerDom();
// The page's `/ws/market`, as the test answers it.
type Hear = Parameters<typeof windowSdk.market>[0];
let hear: Hear | null = null;
const sent: Record<string, unknown>[] = [];
mock.module("@taji/plugin/window", () => ({ ...windowSdk, market: (user: Hear) => ((hear = user), (msg: object) => void sent.push(msg as Record<string, unknown>)) }));
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { useMemo } = await import("react");
const { renderToStaticMarkup } = await import("react-dom/server");
const { bodyShare, drawnShare, labeledDiscs, LayerLabels, LayerTags, leasedOf, shareOf, useLayers } = await import("./PluginLayers");
const { signal } = await import("./frames");
const { documentPalette } = await import("./palette");

// A build is held to 50 ms by `performance.now()`: here each read of it is `tick` ms after the last, whatever the machine takes.
let [clock, tick] = [0, 0];
const now = spyOn(performance, "now").mockImplementation(() => (clock += tick));
afterAll(() => now.mockRestore());

const real = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async () => new Response("{}", { status: 404 })) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const NO_FOOT = { bands: new Map(), total: 0 };
const engine = { backend: () => "webgpu", setLayers() {}, setBodyShare() {}, setFoot() {} } as unknown as Renderer;
const [indicators, none, hidden, times, camera, canvas] = [[] as Indicator[], [] as Leased[], new Set<string>(), [] as number[], signal(), { current: null }];

test("a pane with no layer bound renders once, not again, when its renderer arrives", async () => {
  let renders = 0;
  function Probe({ engine }: { engine: Renderer | null }) {
    renders++;
    useLayers({ chart: "desk/d/chart/1", engine, canvas, lost: 0, indicators, leased: none, hidden, times, timeframe: "1m", session: null, mode: "linear", flip: false, palette: documentPalette(), camera, frame: () => null, price: String, onRasterStep: () => {}, onOverPrice: () => {}, foot: NO_FOOT });
    return null;
  }
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Probe, { engine: null }))));
  await answered(client);
  const before = renders;
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Probe, { engine }))));
  await answered(client);
  expect(renders - before).toBe(1);
  await act(async () => root.unmount());
});

test("unmounted, the layers leave the renderer with no layer and no foot", async () => {
  const calls: string[] = [];
  const spy = { backend: () => "webgpu", setLayers: (draws: unknown[]) => calls.push(`layers ${draws.length}`), setBodyShare() {}, setFoot: (share: number) => calls.push(`foot ${share}`) } as unknown as Renderer;
  function Probe() {
    useLayers({ chart: "desk/d/chart/1", engine: spy, canvas, lost: 0, indicators, leased: none, hidden, times, timeframe: "1m", session: null, mode: "linear", flip: false, palette: documentPalette(), camera, frame: () => null, price: String, onRasterStep: () => {}, onOverPrice: () => {}, foot: NO_FOOT });
    return null;
  }
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Probe))));
  await answered(client);
  calls.length = 0;
  await act(async () => root.unmount());
  expect(calls.toSorted()).toEqual(["foot 0", "layers 0"]);
});

test("a raster layer alone thins the candles to 0.08 of their slot; without it they are restored", () => {
  const raster = { slot: "behind", raster: {} } as Parameters<typeof bodyShare>[0][number];
  expect(bodyShare([raster])).toBe(0.08);
  expect(bodyShare([])).toBeNull();
  expect(bodyShare([{ slot: "above" }])).toBeNull();
  expect(bodyShare([{ slot: "main" }])).toBe(0.08);
});

test("a raster's share is counted once, and again after an append writes its texels in place and drops the count", () => {
  const held = new Map<string, { value: Float32Array; share: number }>();
  const value = Float32Array.of(1, 0, 0, 0);
  expect(shareOf(held, "a", value)).toBe(0.25);
  value.set([1, 1], 1);
  expect(shareOf(held, "a", value)).toBe(0.25);
  held.delete("a");
  expect(shareOf(held, "a", value)).toBe(0.75);
  expect(shareOf(held, "a", Float32Array.of(0, 0))).toBe(0);
});

test("a raster's drawn share counts every positive texel, however small, and no empty, not-recorded or out-of-book one", () => {
  expect(drawnShare(Float32Array.of(0.5, 3, 2000, 0, -1, -2, 0, 7))).toBe(0.5);
});

const PRICE = { type: "float", unit: "price" };
const PLUGINS = [
  {
    id: "taji",
    version: "0.1.0",
    layers: [
      { id: "taji.path_bands", label: "Path bands", product: "taji.paths", renderer: "taji.levels", shader: null, slot: "above", future: true, streams: false, style: [{ name: "path", default: "step" }, { name: "count", default: "n" }] },
      { id: "taji.session_levels", label: "Session levels", product: "taji.sessions", renderer: "taji.levels", shader: null, slot: "above", streams: false, style: [{ name: "emphasis", default: "prior_close" }] },
    ],
    products: [
      { product: "taji.paths", shape: "values", columns: [{ name: "ts_utc" }, ...["p10", "p25", "median", "p75", "p90"].map((name) => ({ name, ...PRICE })), { name: "n" }] },
      { product: "taji.sessions", shape: "values", columns: [{ name: "ts_utc" }, { name: "prior_close", ...PRICE }] },
    ],
  },
];
const BANDS = { definition: "taji.path_bands", params: { study: "st-1", style: { path: "step" } }, read: { product: "taji.paths", query: "study=st-1" } };
const LEVELS = { definition: "taji.session_levels", params: {}, read: { product: "taji.sessions", query: "" } };
const answer = (pane_id: number, lease: Answer["lease"]): Answer => ({ pane_id, kind: "taji.card", props: { study: `st-${pane_id}` }, title: null, chat: null, at_utc: 1_000, last_focus_utc: 1_000, lease, badge: null, origin: null, state: null, sentence: null });
/** Answer 10 leases bands and levels on chart 1 on AAPL, 11 the levels on chart 2, 12 nothing; `shown` the one focused last. */
const arranged = (shown: number): LayoutNode => ({
  layout: { kind: "empty" },
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: [],
  answers: [answer(10, { chart: 1, symbol: "equity:AAPL", layers: [BANDS, LEVELS] }), answer(11, { chart: 2, symbol: null, layers: [LEVELS] }), answer(12, null)],
  shown,
});
/** The chart's own binding of the levels, which stays whatever is shown. */
const BOUND = [{ id: "b1", meta: { definition: "taji.session_levels", reads: [{ product: "taji.sessions", query: "symbols=equity:AAPL" }] } }] as unknown as Indicator[];

test("the shown answer's lease reads each layer's query on the lease's symbol, else the chart's; another chart's or another symbol's lease gives this chart none", () => {
  expect(leasedOf(arranged(10), 1, "equity:AAPL")).toEqual([
    { id: "answer:10:0", definition: "taji.path_bands", params: BANDS.params, read: { product: "taji.paths", query: "symbols=equity%3AAAPL&study=st-1" } },
    { id: "answer:10:1", definition: "taji.session_levels", params: {}, read: { product: "taji.sessions", query: "symbols=equity%3AAAPL" } },
  ]);
  expect(leasedOf(arranged(10), 1, "equity:SPY")).toEqual([]);
  expect(leasedOf(arranged(11), 2, "equity:MSFT").map((one) => one.read.query)).toEqual(["symbols=equity%3AMSFT"]);
  expect(leasedOf(arranged(11), 1, "equity:SPY")).toEqual([]);
  expect(leasedOf(arranged(12), 1, "equity:SPY")).toEqual([]);
});

test("the shown answer's lease layers draw beside the chart's binding and are gone when another answer is recalled", async () => {
  let drawn: Drawn[] = [];
  function Probe({ node }: { node: LayoutNode }) {
    const leased = useMemo(() => leasedOf(node, 1, "equity:AAPL"), [node]);
    drawn = useLayers({ chart: "desk/d/chart/1", engine: null, canvas, lost: 0, indicators: BOUND, leased, hidden, times, timeframe: "1m", session: null, mode: "linear", flip: false, palette: documentPalette(), camera, frame: () => null, price: String, onRasterStep: () => {}, onOverPrice: () => {}, foot: NO_FOOT });
    return null;
  }
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["read", "plugins"], PLUGINS);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const show = (shown: number) => act(async () => root.render(h(QueryClientProvider, { client }, h(Probe, { node: arranged(shown) }))));
  await show(10);
  expect(drawn.map((one) => [one.id, one.decl.label])).toEqual([
    ["b1", "Session levels"],
    ["answer:10:0", "Path bands"],
    ["answer:10:1", "Session levels"],
  ]);
  await show(11);
  expect(drawn.map((one) => one.id)).toEqual(["b1"]);
  await show(10);
  expect(drawn.map((one) => one.id)).toEqual(["b1", "answer:10:0", "answer:10:1"]);
  await show(12);
  expect(drawn.map((one) => one.id)).toEqual(["b1"]);
  await act(async () => root.unmount());
});

test("hovering a merged level tag opens a card naming each level with its layer, which closes on leave; a lone level's tag opens none", async () => {
  const levels = [
    { words: "Call wall", layer: "GEX levels" },
    { words: "0DTE wall", layer: "GEX 0DTE" },
  ];
  const tags = [
    { id: "m", at: 100, tagAt: 100, text: "21,480.00", colour: undefined, levels },
    { id: "l", at: 140, tagAt: 140, text: "FL 21,310.00", colour: undefined, levels: [{ words: "Flip", layer: "GEX levels" }] },
  ];
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(h(LayerTags, { tags })));
  const card = () => host.querySelector('[data-eid="pane.layer.agree"]');
  const [merged, lone] = [...host.querySelectorAll('[data-eid="pane.layer.tag"]')] as HTMLElement[];
  const hover = (el: Element, type: "pointerover" | "pointerout") => act(async () => void el.dispatchEvent(new PointerEvent(type, { bubbles: true })));
  await hover(lone!, "pointerover");
  expect(card()).toBeNull();
  await hover(lone!, "pointerout");
  await hover(merged!, "pointerover");
  expect([...card()!.children].map((row) => [...row.childNodes].map((node) => node.textContent))).toEqual([
    ["2 levels at 21,480.00"],
    ["Call wall", "GEX levels"],
    ["0DTE wall", "GEX 0DTE"],
  ]);
  expect(merged!.getAttribute("aria-hidden")).toBe("true");
  await hover(merged!, "pointerout");
  expect(card()).toBeNull();
  await act(async () => root.unmount());
});

test.each([
  [0, null],
  [60, "built in 60 ms; the cap is 50 ms"],
])("a history-only layer whose read answers rows opens no stream; built %d ms on, its legend row's fault is %p", async (ms, fault) => {
  sent.length = 0;
  const OPEN = Date.UTC(2026, 8, 29, 13, 30) / 1000;
  const bars = [0, 1, 2].map((k) => OPEN + k * 300);
  const view = { view: { x0: OPEN * 1000, x1: (OPEN + 900) * 1000, y0: 90, y1: 110 }, lod: { msPerPx: 1000, pricePerPx: 0.01 } };
  let drawn: Drawn[] = [];
  function Probe() {
    drawn = useLayers({ chart: "desk/d/chart/1", engine, canvas, lost: 0, indicators: BOUND, leased: none, hidden, times: bars, timeframe: "5m", session: null, mode: "linear", flip: false, palette: documentPalette(), camera, frame: () => view, price: String, onRasterStep: () => {}, onOverPrice: () => {}, foot: NO_FOOT });
    return null;
  }
  // Held, since a build past `BUILD_CAP_MS` faults its row and a busy machine's is.
  const clock = spyOn(performance, "now").mockReturnValue(0);
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["read", "plugins"], PLUGINS);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Probe))));
  const got = sent.find((msg) => msg.type === "get" && msg.product === "taji.sessions")!;
  // The hub refuses a history-only product's stream: where one was asked, its refusal comes back.
  for (const ask of sent.filter((msg) => msg.type === "stream")) await act(async () => hear!.frame({ type: "error", id: ask.id, status: 501, error: { error: "not_served", reason: "taji: streams no equity taji.sessions" } } as never, null));
  const rows = tableFromArrays({ ts_utc: Float64Array.of(OPEN), knowable_utc: Float64Array.of(OPEN), prior_close: Float64Array.of(100) });
  tick = ms;
  await act(async () => hear!.frame({ type: "rows", id: got.id, seq: 1 } as never, tableToIPC(rows)));
  tick = 0;
  expect(sent.filter((msg) => msg.type === "stream")).toEqual([]);
  // The legend's `.lg-fault` is a layer's `error` or `need` (Legend.tsx).
  expect(drawn.map((one) => [one.id, one.error, one.need])).toEqual([["b1", fault, null]]);
  await act(async () => root.unmount());
  clock.mockRestore();
});

test("a new layer's legend row says what it reads while its first read waits, and its first streamed row draws before that read answers", async () => {
  const OPEN = Date.UTC(2026, 8, 29, 13, 30) / 1000;
  const bars = [0, 1, 2].map((k) => OPEN + k * 300);
  const view = { view: { x0: OPEN * 1000, x1: (OPEN + 900) * 1000, y0: 90, y1: 110 }, lod: { msPerPx: 1000, pricePerPx: 0.01 } };
  const walls = {
    id: "toy",
    version: "0.1.0",
    layers: [{ id: "toy.walls", label: "Walls", product: "toy.levels", renderer: "taji.levels", shader: null, slot: "above", streams: true, style: [{ name: "emphasis", default: "wall" }], readiness: [{ class: "equity", missing: [], sentence: "Ready: option chains from Toy", short: "Ready · Toy" }] }],
    products: [{ product: "toy.levels", shape: "values", columns: [{ name: "ts_utc" }, { name: "wall", ...PRICE }] }],
  };
  const bound = [{ id: "w1", meta: { definition: "toy.walls", reads: [{ product: "toy.levels", query: "symbols=equity:AAPL" }] } }] as unknown as Indicator[];
  let drawn: Drawn[] = [];
  function Probe() {
    drawn = useLayers({ chart: "desk/d/chart/1", engine, canvas, lost: 0, indicators: bound, leased: none, hidden, times: bars, timeframe: "5m", session: null, mode: "linear", flip: false, palette: documentPalette(), camera, frame: () => view, price: String, onRasterStep: () => {}, onOverPrice: () => {}, foot: NO_FOOT });
    return null;
  }
  const clock = spyOn(performance, "now").mockReturnValue(0);
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["read", "plugins"], [walls]);
  client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "equity:AAPL" });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  jest.useFakeTimers();
  try {
    act(() => root.render(h(QueryClientProvider, { client }, h(Probe))));
    act(() => void jest.advanceTimersByTime(100));
    expect(drawn.map((one) => [one.note, one.built])).toEqual([["Reading option chains from Toy…", null]]);
    const stream = sent.find((msg) => msg.type === "stream" && msg.product === "toy.levels")!;
    const rows = tableFromArrays({ ts_utc: Float64Array.of(OPEN), knowable_utc: Float64Array.of(OPEN), wall: Float64Array.of(100) });
    act(() => hear!.frame({ type: "rows", id: stream.id, seq: 1 } as never, tableToIPC(rows)));
    expect([drawn[0]!.note, drawn[0]!.built?.shapes.segments?.[0]?.y0[0]]).toEqual([null, 100]);
    act(() => root.unmount());
  } finally {
    jest.useRealTimers();
    clock.mockRestore();
  }
});

test("a bound taji.stats layer's drawn carries its foot band and its rows' names before any build", async () => {
  const orderflow = {
    id: "taji-orderflow",
    version: "0.1.0",
    layers: [{ id: "taji-orderflow.stats", label: "Footprint statistics", product: "taji-orderflow.footprint", renderer: "taji.stats", shader: null, slot: "foot", bars: true, streams: false, style: [{ name: "columns", default: "delta,volume" }, { name: "names", default: "Delta,Volume" }] }],
    products: [{ product: "taji-orderflow.footprint", shape: "values", columns: [{ name: "ts_utc" }, { name: "span_ms" }, { name: "delta" }, { name: "volume" }] }],
  };
  const stats = [{ id: "s1", meta: { definition: "taji-orderflow.stats", reads: [{ product: "taji-orderflow.footprint", query: "symbols=equity:AAPL" }] } }] as unknown as Indicator[];
  const foot = { bands: new Map([["s1", [0, 1] as [number, number]]]), total: 0.08 };
  let drawn: Drawn[] = [];
  function Probe() {
    drawn = useLayers({ chart: "desk/d/chart/1", engine: null, canvas, lost: 0, indicators: stats, leased: none, hidden, times, timeframe: "1m", session: null, mode: "linear", flip: false, palette: documentPalette(), camera, frame: () => null, price: String, onRasterStep: () => {}, onOverPrice: () => {}, foot });
    return null;
  }
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  client.setQueryData(["read", "plugins"], [orderflow]);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Probe))));
  expect(drawn.map((one) => [one.id, one.foot, one.rows])).toEqual([["s1", [0, 1], ["Delta", "Volume"]]]);
  await act(async () => root.unmount());
});

// Five bars 100 px apart, a bar's start 50 px left of its index's; a price's px is twice it. A call wall at 120 ends at the last bar's start (px 350), its label's text band 224..236 px.
const DAY_OPEN = Date.UTC(2026, 8, 29, 13, 30) / 1000;
const BARS = [0, 1, 2, 3, 4].map((k) => DAY_OPEN + k * 300);
const ms = (bar: number) => BARS[bar]! * 1000;
const PLOT = { times: BARS, plotW: 800, edges: [0, 10_000] as [number, number], x: (i: number) => i * 100, y: (price: number) => price * 2, foot: (v: number) => v, inPrice: () => true, price: (v: number) => v.toFixed(2) };
const eight = (text: string) => text.length * 8;
const one = (v: number) => Float64Array.of(v);
const wall = {
  id: "w", name: "GEX levels", plugin: "taji-gex", model: null, band: null, foot: null, quads: null, dropped: 0, error: null,
  decl: { id: "taji-gex.walls", label: "GEX levels", product: "taji-gex.levels", renderer: "taji.levels", slot: "above" },
  cols: { units: { call_wall: "price" }, estimated: new Set<string>(), names: ["call_wall"], shape: "values" },
  built: { rows: { length: 1, ts_utc: one(DAY_OPEN), call_wall: one(120) }, style: "", view: { x0: 0, x1: 1, y0: 0, y1: 1 }, lod: { msPerPx: 1, pricePerPx: 1 }, shapes: { labels: [{ x: one(ms(4)), y: one(120), row: Uint32Array.of(0), column: "call_wall" }] } },
} as unknown as Drawn;
/** A `taji.bubbles` layer's one disc at bar 3's start and 115 (px 250, 230), radius 6; `labeled`, its size's box beside it, 250..310 px by 236..250. */
const disc = (labeled: boolean, at = 3) =>
  ({
    ...wall, id: "a", name: "Absorption", plugin: "taji-orderflow",
    decl: { id: "taji-orderflow.absorption", label: "Absorption", product: "taji-orderflow.absorption", renderer: "taji.bubbles", slot: "above" },
    cols: { units: {}, estimated: new Set<string>(), names: ["size"], shape: "marks" },
    built: {
      ...wall.built!,
      rows: { length: 1, ts_ms: one(ms(at)), size: one(890) },
      shapes: {
        circles: { x: one(ms(at)), y: one(115), rPx: Float32Array.of(6), rgba: Uint32Array.of(0), row: Uint32Array.of(0) },
        ...(labeled && { labels: [{ x: one(ms(at)), x1: one(ms(at) + 180_000), y: one(118), y1: one(125), row: Uint32Array.of(0), column: "size", align: "start" as const }] }),
      },
    },
  }) as unknown as Drawn;
const labels = (layers: Drawn[]) => renderToStaticMarkup(h(LayerLabels, { layers, s: PLOT, width: eight, pills: [], legend: null, discs: labeledDiscs(layers, PLOT) }));

test("a level label whose text band meets a labeled disc ends left of the disc and its size; an unlabeled disc there leaves it", () => {
  expect(labels([wall])).toContain("left:350px;top:240px");
  expect(labels([wall, disc(false)])).toContain("left:350px;top:240px");
  // The disc and its size's box, 244..310 by 224..250, under the label's text (222..350): the label ends 8 px left of the disc.
  expect(labels([wall, disc(true)])).toContain("left:236px;top:240px");
});

test("labeledDiscs: each in-plot disc of a draw with box texts joined with its text's box, in plot px; nothing for a draw without texts", () => {
  expect(labeledDiscs([disc(true)], PLOT)).toEqual([{ left: 244, right: 310, top: 224, bottom: 250 }]);
  expect(labeledDiscs([disc(false), wall], PLOT)).toEqual([]);
  expect(labeledDiscs([disc(true)], { ...PLOT, inPrice: () => false })).toEqual([]);
});
