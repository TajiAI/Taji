import { afterEach, beforeEach, expect, jest, test } from "bun:test";

import { colouredPairs, pathOf, toSeries, type DrawnLine, type Meta } from "./marks";
import { until } from "@taji/kit/test/until";
import { indicatorRows, install, live, reopen, sent } from "@taji/plugin/test";
const { drawn, drawnOf, indicatorsOf, versionOf, watchIndicators } = await import("./indicators");
/** One turn of the event loop: every microtask queued before it has run. */
const turn = () => until(() => true);
/** The product's flush of the frames sent since (a timer of its own off a browser): until `chart`'s version has moved. */
const flush = async (chart = CHART) => {
  const was = versionOf(chart);
  await until(() => versionOf(chart) !== was);
};
const asked = (chart: string) => sent.find((one) => one.product === "indicators" && one.chart === chart);

const CHART = "desk/d1/chart/1";
const stops: (() => void)[] = [];
beforeEach(install);
afterEach(async () => {
  jest.useRealTimers();
  for (const stop of stops.splice(0)) stop();
  await turn();
  sent.length = 0;
});

const bar = (t: number) => ({ t, o: 1, h: 1, l: 1, c: 1, v: 1 });
const volume = [{ name: "Volume", kind: "histogram" }];
const vwap = [
  { name: "vwap", kind: "line" },
  { name: "band_upper", kind: "line" },
];

const SHOWN: Meta["show"] = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const VWAP: Meta = {
  name: "VWAP",
  definition: "vwap@1",
  legend: [{ text: "Session", key: "anchor" }, { text: "hlc3" }],
  levels: [{ value: 70, color: "#c0c0c0" }, { value: 30, color: "#c0c0c0" }],
  fills: [{ between: { levels: [0, 1] }, title: "Background", colors: ["#9915ff"], alpha: 0.1 }],
  show: { ...SHOWN, scale_labels: false },
  precision: 2,
};

/** Watches `CHART`; the stream's id once the page has asked. */
async function watched(): Promise<string> {
  stops.push(watchIndicators(CHART));
  await until(() => asked(CHART) !== undefined);
  const ask = asked(CHART)!;
  expect(ask).toEqual({ type: "stream", id: ask.id, product: "indicators", chart: CHART });
  return ask.id;
}

test("nothing is shown until the first frame; then each binding's own rows, outputs as columns, the look from the schema", async () => {
  const id = await watched();
  expect(indicatorsOf(CHART)).toBeUndefined();
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({ name: "Vol", definition: "volume@1", pane: "overlay", legend: "[]", levels: "[]" }, volume, [10, 20, 30], [[5, null, 7]]));
  const look = {
    name: "VWAP",
    definition: "vwap@1",
    pane: "subplot",
    legend: JSON.stringify(VWAP.legend),
    levels: JSON.stringify(VWAP.levels),
    fills: JSON.stringify(VWAP.fills),
    show: JSON.stringify(VWAP.show),
    precision: "2",
  };
  const titled = [{ name: "vwap", kind: "marker", shape: "triangle-down", at: "above", title: "VWAP", color: "accent", width: 2 }, { name: "band_upper", kind: "line", title: "Upper", color: "#112233", offset: 1, visible: false }];
  live().frame({ type: "rows", id, binding: "vw" }, indicatorRows(look, titled, [10, 20, 30], [[1, 2, 3], [null, 3, 4]]));
  await flush();
  const read = indicatorsOf(CHART)!;
  expect([read.count, read.first_utc, read.last_utc]).toEqual([3, 10, 30]);
  expect(read.indicators).toEqual([
    {
      id: "vol",
      name: "Volume",
      pane: "overlay",
      color: null,
      kind: "histogram",
      style: "histogram",
      // Fields the kernel omits: no fills, everything shown.
      meta: { name: "Vol", definition: "volume@1", legend: [], levels: [], fills: [], show: SHOWN },
      plot: { title: "Volume", color: "", offset: 0, width: 1, visible: true },
      v: [5, null, 7],
    },
    // A script's marker carries its shape; the output's colour is its own served one.
    { id: "vw", name: "vwap", pane: "subplot", color: "accent", kind: "line", style: "marker", meta: VWAP, plot: { title: "VWAP", color: "accent", offset: 0, width: 2, visible: true, mark: { shape: "triangle-down", at: "above" } }, v: [1, 2, 3] },
    // A positive offset runs past the last bar.
    { id: "vw", name: "band_upper", pane: "subplot", color: "#112233", kind: "line", style: "line", meta: VWAP, plot: { title: "Upper", color: "#112233", offset: 1, width: 1, visible: false }, v: [null, null, 3, 4] },
  ]);
});

const MACD = [
  { name: "macd", kind: "line", color: "accent" },
  { name: "hist", kind: "columns", color: "#26a69a", colors: ["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"] },
];

test("a script's `provider` metadata is the providers its reads were served by; absent, none", async () => {
  const id = await watched();
  const look = { name: "IV rank", definition: "iv_rank", pane: "subplot", legend: "[]", levels: "[]", provider: JSON.stringify(["alpaca", "ibkr"]) };
  live().frame({ type: "rows", id, binding: "r" }, indicatorRows(look, [{ name: "rank", kind: "line" }], [10, 20], [[1, 2]]));
  live().frame({ type: "rows", id, binding: "v" }, indicatorRows({ name: "Vol", definition: "volume@1", pane: "overlay", legend: "[]", levels: "[]" }, volume, [10, 20], [[5, 6]]));
  await flush();
  const meta = Object.fromEntries(indicatorsOf(CHART)!.indicators.map((one) => [one.id, one.meta!]));
  expect(meta.r!.provider).toEqual(["alpaca", "ibkr"]);
  expect(meta.v!.provider).toBeUndefined();
});

test("a frame decodes whole: epoch times to the second, each output's nulls where served, an all-null output, palette and RGBA slots with nulls", async () => {
  const id = await watched();
  const times = [1_763_000_000, 1_763_000_060, 1_763_000_120, 1_763_000_180];
  const outputs = [{ name: "a", kind: "line" }, { name: "b", kind: "line", colors: ["#111111", "#222222"] }, { name: "c", kind: "line", computed: true }, { name: "d", kind: "line" }];
  const columns = [[null, 1.5, -2.25, null], [0.1, null, null, 1e12], [3, 4, null, 5], [null, null, null, null]];
  const slots = [{ of: "b", v: [1, null, 0, 1] }, { of: "c", v: [0xffffffff, null, 0, 0x01020380], rgba: true }];
  live().frame({ type: "rows", id, binding: "x" }, indicatorRows({}, outputs, times, columns, slots));
  await flush();
  const read = indicatorsOf(CHART)!;
  expect([read.count, read.first_utc, read.last_utc]).toEqual([4, 1_763_000_000, 1_763_000_180]);
  expect(read.indicators.map((one) => one.v)).toEqual(columns);
  expect(read.indicators.map((one) => one.colors)).toEqual([undefined, ["#222222", null, "#111111", "#222222"], ["#ffffffff", null, null, "#01020380"], undefined]);
});

test("a slot column is its output's colour per row off its palette, null staying null; it splices on a Rows frame as the values do", async () => {
  const id = await watched();
  const slots = (v: (number | null)[]) => [{ of: "hist", v }];
  live().frame({ type: "rows", id, binding: "m" }, indicatorRows({ pane: "subplot" }, MACD, [10, 20, 30], [[1, 2, 3], [0.5, null, -0.5]], slots([0, null, 3])));
  await flush();
  const [line, hist] = indicatorsOf(CHART)!.indicators;
  expect(line!.colors).toBeUndefined();
  expect(indicatorsOf(CHART)!.indicators.map((one) => one.name)).toEqual(["macd", "hist"]);
  expect([hist!.kind, hist!.style, hist!.color, hist!.plot!.colors]).toEqual(["histogram", "columns", "#26a69a", MACD[1]!.colors]);
  expect(hist!.colors).toEqual(["#26a69a", null, "#ff5252"]);
  live().frame({ type: "rows", id, binding: "m" }, indicatorRows({ pane: "subplot" }, MACD, [30, 40], [[3, 4], [-0.25, -0.75]], slots([2, 9])));
  await flush();
  const spliced = indicatorsOf(CHART, [bar(10), bar(20), bar(30), bar(40)])!.indicators[1]!;
  expect(spliced.v).toEqual([0.5, null, -0.25, -0.75]);
  // A slot past the palette draws nothing.
  expect(spliced.colors).toEqual(["#26a69a", null, "#ffcdd2", null]);
});

test("a computed output's or fill's UInt32 column is its colour per row as #rrggbbaa, alpha 0 none; its line draws each segment in it", async () => {
  const id = await watched();
  const fills = [{ between: { plot_at: [0, -1] }, title: "under", colors: [], alpha: 1, computed: true }];
  const outputs = [
    { name: "pos", kind: "line", color: "#2962ff", computed: true },
    { name: "move", kind: "columns", color: "#2962ff", computed: true },
  ];
  const rgba = [0xff0000ff, 0x800080c0, 0, 0x0000ff80];
  const slots = [
    { of: "pos", v: rgba, rgba: true },
    { of: "move", v: rgba, rgba: true },
    { of: "fill:0", v: rgba.map((c) => (c === 0 ? 0 : c - (c % 256) + 0x33)), rgba: true },
  ];
  live().frame({ type: "rows", id, binding: "g" }, indicatorRows({ fills: JSON.stringify(fills) }, outputs, [10, 20, 30, 40], [[0, 1, 2, 3], [0, 1, 2, 3]], slots));
  await flush();
  const [pos, move] = indicatorsOf(CHART)!.indicators;
  const words = ["#ff0000ff", "#800080c0", null, "#0000ff80"];
  expect(pos!.plot!.computed).toBe(true);
  expect(pos!.colors).toEqual(words);
  expect(move!.colors).toEqual(words);
  expect(pos!.fillColors).toEqual({ 0: ["#ff000033", "#80008033", null, "#0000ff33"] });
  expect(colouredPairs(pathOf(pos!.v, "line"), toSeries([pos!])[0]!.colors!)).toEqual({ pairs: [[0, 0, 1, 1], [2, 2, 3, 3]], colors: ["#800080c0", "#0000ff80"] });
  // On a Rows frame, as a palette slot does.
  live().frame({ type: "rows", id, binding: "g" }, indicatorRows({ fills: JSON.stringify(fills) }, outputs, [40], [[3], [3]], slots.map((one) => ({ ...one, v: [0xffffffff] }))));
  await flush();
  expect(indicatorsOf(CHART)!.indicators[0]!.colors).toEqual([...words.slice(0, 3), "#ffffffff"]);
});

test("a slot column naming no output is dropped; a fill's rides its first plot, shifted with it past the last bar", async () => {
  const id = await watched();
  const fills = [{ between: { plots: [0, 1] }, title: "Cloud Fill", colors: ["#43a047", "#f44336"], alpha: 0.1 }];
  const leads = [
    { name: "a", kind: "line", offset: 2 },
    { name: "b", kind: "line", offset: 2 },
  ];
  live().frame({ type: "rows", id, binding: "ichi" }, indicatorRows({ fills: JSON.stringify(fills) }, leads, [10, 20], [[2, 1], [1, 2]], [{ of: "gone", v: [0, 0] }, { of: "fill:0", v: [0, 1] }, { of: "fill:3", v: [1, 1] }]));
  await flush();
  const [a, b] = indicatorsOf(CHART)!.indicators;
  expect(a!.v).toEqual([null, null, 2, 1]);
  expect(a!.colors).toBeUndefined();
  expect(a!.fillColors).toEqual({ 0: [null, null, "#43a047", "#f44336"] });
  expect(b!.fillColors).toBeUndefined();
});

test("each plot style and a script's own kinds read as served, an unknown word as line; line, price_line, a char's glyph and a level's title and line ride along", async () => {
  const id = await watched();
  const kinds = ["line", "line_breaks", "step", "step_breaks", "step_diamonds", "histogram", "cross", "area", "area_breaks", "columns", "circles", "char", "arrow", "candle", "bar", "bgcolor", "barcolor", "ribbon"];
  const outputs = kinds.map((kind, k) => ({
    name: `p${k}`,
    kind,
    ...(k === 1 ? { line: "dashed" } : k === 2 ? { line: "dotted", priceLine: true } : kind === "char" ? { char: "★", at: "below" } : {}),
  }));
  const levels = [{ title: "RSI Upper Band", value: 70, color: "#787b86", line: "dashed" }, { value: 30, color: "#787b86", line: "solid" }];
  live().frame({ type: "rows", id, binding: "s" }, indicatorRows({ levels: JSON.stringify(levels) }, outputs, [10], kinds.map(() => [1])));
  await flush();
  const read = indicatorsOf(CHART)!.indicators;
  expect(read.map((one) => one.style)).toEqual([...kinds.slice(0, 17), "line"] as typeof read[number]["style"][]);
  expect(read[11]!.plot!.glyph).toEqual({ char: "★", at: "below" });
  expect(read.filter((one) => one.plot!.glyph).length).toBe(1);
  // Columns and Histogram scale as bars from zero; every other style as a line.
  expect(read.map((one) => one.kind)).toEqual(kinds.map((kind) => (kind === "histogram" || kind === "columns" ? "histogram" : "line")) as ("line" | "histogram")[]);
  expect(read.slice(0, 3).map((one) => [one.plot!.line, one.plot!.priceLine])).toEqual([[undefined, undefined], ["dashed", undefined], ["dotted", true]]);
  expect(read[0]!.meta!.levels).toEqual(levels as Meta["levels"]);
});

test("drawings parse into the meta, as the contract types them", async () => {
  const id = await watched();
  const drawings = {
    lines: [{ x1: 10, y1: 1.5, x2: 20, y2: 2.5, color: "#2962ff", width: 1, style: "solid" }],
    tables: [{ position: "top_right", columns: 1, rows: 1, bg: null, frame: null, frame_width: 0, border: null, cells: [{ column: 0, row: 0, text: "Up", color: "#363a45", bg: null, halign: "center", size: "normal" }] }],
  };
  live().frame({ type: "rows", id, binding: "z" }, indicatorRows({ name: "Zigzag", drawings: JSON.stringify(drawings) }, [], [10, 20], []));
  await flush();
  expect(indicatorsOf(CHART)!.indicators[0]!.meta!.drawings).toEqual(drawings as Meta["drawings"]);
});

test("a Desk custom's batch is `yours`, a faulted one too; any other none", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "f" }, indicatorRows({ name: "pulse", yours: "true", fault: JSON.stringify({ kind: "compile", message: "no" }) }, [], [10, 20], []));
  live().frame({ type: "rows", id, binding: "ok" }, indicatorRows({ name: "RSI" }, [], [10, 20], []));
  await flush();
  const [custom, built] = indicatorsOf(CHART)!.indicators;
  expect(custom!.meta!.yours).toBe(true);
  expect(built!.meta!.yours).toBeUndefined();
});

test("a fault's JSON parses into the meta once: the object the contract types, absent when the kernel sends none", async () => {
  const id = await watched();
  const fault = { kind: "threw", message: "Error: boom", at: 20, line: 9, column: 11 };
  live().frame({ type: "rows", id, binding: "f" }, indicatorRows({ name: "RSI TS", fault: JSON.stringify(fault) }, [], [10, 20], []));
  live().frame({ type: "rows", id, binding: "ok" }, indicatorRows({ name: "RSI" }, [], [10, 20], []));
  await flush();
  const [stopped, fine] = indicatorsOf(CHART)!.indicators;
  expect(stopped!.meta!.fault).toEqual(fault);
  expect(fine!.meta!.fault).toBeUndefined();
});

test("a binding with no outputs is one valueless entry, all-null over the pane's rows or its own, its times in step on a Rows frame", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "z" }, indicatorRows({ name: "Zigzag", pane: "overlay" }, [], [10, 20, 30], []));
  await flush();
  const [own] = indicatorsOf(CHART)!.indicators;
  expect(own).toEqual({
    id: "z",
    name: "",
    valueless: true,
    pane: "overlay",
    color: null,
    kind: "line",
    style: "line",
    meta: { name: "Zigzag", definition: "", legend: [], levels: [], fills: [], show: SHOWN },
    plot: { title: "Zigzag", color: "", offset: 0, width: 1, visible: true },
    v: [null, null, null],
  });
  expect(indicatorsOf(CHART, [bar(10), bar(20), bar(30), bar(40), bar(50)])!.indicators[0]!.v).toEqual([null, null, null, null, null]);
  live().frame({ type: "rows", id, binding: "z" }, indicatorRows({ name: "Zigzag" }, [], [30, 40], []));
  await flush();
  const read = indicatorsOf(CHART)!;
  expect([read.count, read.first_utc, read.last_utc]).toEqual([4, 10, 40]);
  expect(read.indicators[0]!.v).toEqual([null, null, null, null]);
  // To outputs and back: each a different binding under the same id, replaced whole.
  live().frame({ type: "rows", id, binding: "z" }, indicatorRows({}, volume, [40, 50], [[1, 2]]));
  await flush();
  expect(indicatorsOf(CHART)!.indicators.map((one) => [one.name, one.v])).toEqual([["Volume", [1, 2]]]);
  live().frame({ type: "rows", id, binding: "z" }, indicatorRows({}, [], [50], []));
  await flush();
  expect(indicatorsOf(CHART)!.indicators.map((one) => [one.valueless, one.v])).toEqual([[true, [null]]]);
});

test("a script's lines map their ends to rows by exact time, skip an end on no row, sit on the first entry and go with the frame that drops them", async () => {
  const id = await watched();
  const line = (x1: number, x2: number, style = "solid") => ({ x1, y1: 1.5, x2, y2: 2.5, color: "#2962ff", width: 2, style });
  const framed = (outputs: typeof volume, lines: ReturnType<typeof line>[] | null) =>
    live().frame({ type: "rows", id, binding: "z" }, indicatorRows({ name: "Zigzag", ...(lines ? { drawings: JSON.stringify({ lines, tables: [] }) } : {}) }, outputs, [10, 20, 30], outputs.map(() => [1, 2, 3])));
  framed([], [line(10, 30), line(20, 25), line(20, 20, "dotted")]);
  await flush();
  const mapped = (i1: number, i2: number, style: DrawnLine["style"] = "solid"): DrawnLine => ({ i1, y1: 1.5, i2, y2: 2.5, color: "#2962ff", width: 2, style, extend: "none" });
  // The valueless entry owns them; 25 is no row; two ends on one row stay a segment.
  expect(indicatorsOf(CHART)!.indicators[0]!.lines).toEqual([mapped(0, 2), mapped(1, 1, "dotted")]);
  // Against the pane's rows, by their times.
  expect(indicatorsOf(CHART, [bar(5), bar(10), bar(20), bar(30)])!.indicators[0]!.lines).toEqual([mapped(1, 3), mapped(2, 2, "dotted")]);
  // The next frame's drawings replace the last whole; with outputs, on the first alone.
  framed(vwap, [line(20, 30)]);
  await flush();
  expect(indicatorsOf(CHART)!.indicators.map((one) => one.lines)).toEqual([[mapped(1, 2)], undefined]);
  framed(vwap, null);
  await flush();
  expect(indicatorsOf(CHART)!.indicators.map((one) => one.lines)).toEqual([undefined, undefined]);
});

test("with rows, values align by time: a time the binding lacks is null, count and ends are the rows'", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({ pane: "overlay" }, volume, [20, 30, 50], [[2, 3, 5]]));
  await flush();
  const read = indicatorsOf(CHART, [bar(10), bar(20), bar(30), bar(40), bar(50), bar(60)])!;
  expect(read.indicators[0]!.v).toEqual([null, 2, 3, null, 5, null]);
  expect([read.count, read.first_utc, read.last_utc]).toEqual([6, 10, 60]);
  expect(indicatorsOf(CHART, [bar(30), bar(40)])!.indicators[0]!.v).toEqual([3, null]);
  expect(indicatorsOf(CHART, [])!.indicators[0]!.v).toEqual([]);
});

test("a frame's rows replace every held row at or after its first start_dt: a tick is one row, a restatement a tail", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({}, volume, [10, 20, 30], [[1, 2, 3]]));
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({}, volume, [30], [[9]]));
  await flush();
  expect(indicatorsOf(CHART)!.indicators[0]!.v).toEqual([1, 2, 9]);
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({}, volume, [20, 30, 40], [[7, 8, 9]]));
  await flush();
  expect(indicatorsOf(CHART)!.indicators[0]!.v).toEqual([1, 7, 8, 9]);
  expect(indicatorsOf(CHART)!.last_utc).toBe(40);
});

test("a dropped binding is gone; the others stay", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "a" }, indicatorRows({}, volume, [10], [[1]]));
  live().frame({ type: "rows", id, binding: "b" }, indicatorRows({}, volume, [10], [[2]]));
  live().frame({ type: "dropped", id, binding: "a" });
  await flush();
  expect(indicatorsOf(CHART)!.indicators.map((one) => one.id)).toEqual(["b"]);
});

test("a binding resent whole, dropped then its rows, keeps none of its older rows, a later first row or none", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({}, volume, [10, 20, 30], [[1, 2, 3]]));
  live().frame({ type: "dropped", id, binding: "vol" });
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({}, volume, [20, 30], [[7, 8]]));
  await flush();
  expect(indicatorsOf(CHART)!.indicators[0]!.v).toEqual([7, 8]);
  expect(indicatorsOf(CHART)!.first_utc).toBe(20);
  live().frame({ type: "dropped", id, binding: "vol" });
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows({}, volume, [], [[]]));
  await flush();
  expect(indicatorsOf(CHART)!.indicators).toMatchObject([{ id: "vol", name: "Volume", pane: "overlay", color: null, kind: "histogram", v: [] }]);
});

test("bindings stay in the kernel's id order, whatever order their frames arrive in and whether a flush falls inside a resend", async () => {
  const id = await watched();
  // Bind order: UUID v7 object ids, minted a millisecond apart.
  const [sma, vol, alligator, alma, bb] = ["01a25997-4e00", "01a25997-4ec8", "01a25999-08aa", "01a25999-08bf", "01a25999-08d5"].map((at) => `${at}-7000-8000-000000000000`);
  const ids = () => indicatorsOf(CHART)!.indicators.map((one) => one.id);
  for (const binding of [vol, alligator, alma, bb]) live().frame({ type: "rows", id, binding }, indicatorRows({}, volume, [10], [[1]]));
  await flush();
  live().frame({ type: "dropped", id, binding: alma });
  live().frame({ type: "rows", id, binding: alma }, indicatorRows({}, volume, [10], [[2]]));
  await flush();
  expect(ids()).toEqual([vol, alligator, alma, bb]);
  live().frame({ type: "dropped", id, binding: vol });
  await flush();
  live().frame({ type: "rows", id, binding: vol }, indicatorRows({}, volume, [10], [[2]]));
  await flush();
  expect(indicatorsOf(CHART)!.indicators.map((one) => [one.id, one.v])).toEqual([[vol, [2]], [alligator, [1]], [alma, [2]], [bb, [1]]]);
  // One the kernel could not read at the first listing is first heard after the others.
  live().frame({ type: "rows", id, binding: sma }, indicatorRows({}, volume, [10], [[3]]));
  await flush();
  expect(ids()).toEqual([sma, vol, alligator, alma, bb]);
});

test("two readers share one stream, unsubscribed when the last stops", async () => {
  const id = await watched();
  stops.push(watchIndicators(CHART));
  await turn();
  expect(sent.filter((one) => one.product === "indicators")).toHaveLength(1);
  stops.shift()!();
  await turn();
  expect(sent.some((one) => one.type === "unsubscribe")).toBe(false);
  stops.shift()!();
  await turn();
  expect(sent.filter((one) => one.type === "unsubscribe")).toEqual([{ type: "unsubscribe", id }]);
  expect(indicatorsOf(CHART)).toBeUndefined();
});

test("a reopened socket streams again and its first frame replaces every binding", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "gone" }, indicatorRows({}, volume, [10], [[1]]));
  await flush();
  sent.length = 0;
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
  const again = sent.find((one) => one.type === "stream")!;
  expect(again.chart).toBe(CHART);
  live().frame({ type: "rows", id: again.id, binding: "kept" }, indicatorRows({}, volume, [10], [[2]]));
  await flush();
  expect(indicatorsOf(CHART)!.indicators.map((one) => one.id)).toEqual(["kept"]);
});

test("a frame moves its own chart's version alone, so another pane's values are not rebuilt", async () => {
  const other = "desk/d1/chart/2";
  const id = await watched();
  stops.push(watchIndicators(other));
  await until(() => asked(other) !== undefined);
  const otherId = asked(other)!.id;
  live().frame({ type: "rows", id, binding: "a" }, indicatorRows({}, volume, [10], [[1]]));
  live().frame({ type: "rows", id: otherId, binding: "b" }, indicatorRows({}, volume, [10], [[2]]));
  await flush();
  const [a, b] = [versionOf(CHART), versionOf(other)];
  live().frame({ type: "rows", id, binding: "a" }, indicatorRows({}, volume, [20], [[3]]));
  await flush();
  expect(versionOf(CHART)).toBe(a! + 1);
  expect(versionOf(other)).toBe(b);
});

test("a reopen keeps what it held until the kernel answers: no frame after it, the bindings and their rows stay", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "held" }, indicatorRows({}, volume, [10, 20], [[1, 2]]));
  await flush();
  const rows = [bar(10), bar(20)];
  const before = indicatorsOf(CHART, rows)!;
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
  expect(sent.filter((one) => one.type === "stream" && one.chart === CHART).length).toBeGreaterThan(1);
  // Not blanked: the pane would draw no Vol, no subplot and no Remove row until the kernel resends.
  expect(indicatorsOf(CHART, rows)).toEqual(before);
});

test("after a reopen, the kernel's answer replaces a held binding whole and drops one it no longer sends", async () => {
  const id = await watched();
  live().frame({ type: "rows", id, binding: "kept" }, indicatorRows({}, volume, [10, 20, 30], [[1, 2, 3]]));
  live().frame({ type: "rows", id, binding: "gone" }, indicatorRows({}, volume, [10], [[9]]));
  await flush();
  sent.length = 0;
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
  const again = sent.find((one) => one.type === "stream")!;
  // Its first row later than the held one's: nothing older is kept.
  live().frame({ type: "rows", id: again.id, binding: "kept" }, indicatorRows({}, volume, [20, 30], [[5, 6]]));
  await flush();
  const read = indicatorsOf(CHART)!;
  expect(read.indicators.map((one) => [one.id, one.v])).toEqual([["kept", [5, 6]]]);
});

test("a tick on 32,500 bars realigns the bars it moved, not the whole series, and reads as a whole realignment does", async () => {
  const id = await watched();
  const n = 32_500;
  const times = Array.from({ length: n }, (_, i) => (i + 1) * 60);
  const look = { pane: "overlay" };
  const sma = [{ name: "SMA", kind: "line", offset: -1 }];
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows(look, volume, times, [times.map((t) => t / 60)]));
  live().frame({ type: "rows", id, binding: "sma" }, indicatorRows(look, sma, times.slice(19), [times.slice(19).map((t) => t / 30)]));
  await flush();
  let reads = 0;
  const bars = times.map(bar);
  // The pane's rows, which the live stream writes in place: every index read counted.
  const rows = new Proxy(bars, { get: (held, key, self) => (typeof key === "string" && /^\d+$/.test(key) && reads++, Reflect.get(held, key, self)) });
  const before = indicatorsOf(CHART, rows)!;
  reads = 0;
  live().frame({ type: "rows", id, binding: "vol" }, indicatorRows(look, volume, [n * 60], [[7]]));
  live().frame({ type: "rows", id, binding: "sma" }, indicatorRows(look, sma, [n * 60], [[8]]));
  await flush();
  const after = indicatorsOf(CHART, rows)!;
  expect(reads).toBeLessThan(100);
  expect(after).not.toBe(before);
  expect(after.indicators.map((one) => [one.id, one.v.slice(-4)])).toEqual([["sma", [(n - 2) * 2, (n - 1) * 2, 8, null]], ["vol", [n - 3, n - 2, n - 1, 7]]]);
  expect(after).toEqual(indicatorsOf(CHART, bars.slice())!);
});

test("a tick and an appended bar realign row colours, fills, leads past the last bar and script lines as a whole realignment does", async () => {
  const id = await watched();
  const fills = JSON.stringify([{ between: { plots: [0, 1] }, title: "Cloud", colors: ["#43a047", "#f44336"], alpha: 0.1 }]);
  const leads = [
    { name: "a", kind: "line", offset: 2, colors: ["#26a69a", "#ff5252"] },
    { name: "b", kind: "line", offset: 2 },
  ];
  const drawings = (x2: number) => JSON.stringify({ lines: [{ x1: 10, y1: 1, x2, y2: 2, color: "#fff", width: 1, style: "solid" }], tables: [] });
  const frame = (times: number[], v: number) =>
    live().frame({ type: "rows", id, binding: "ichi" }, indicatorRows({ fills }, leads, times, [times.map(() => v), times.map(() => -v)], [{ of: "a", v: times.map(() => v % 2) }, { of: "fill:0", v: times.map(() => 1 - (v % 2)) }]));
  frame([10, 20, 30], 2);
  live().frame({ type: "rows", id, binding: "z" }, indicatorRows({ name: "Zigzag", drawings: drawings(40) }, [], [10, 20, 30], []));
  await flush();
  const rows = [10, 20, 30].map(bar);
  indicatorsOf(CHART, rows);
  frame([30], 3);
  await flush();
  expect(indicatorsOf(CHART, rows)).toEqual(indicatorsOf(CHART, rows.slice())!);
  rows.push(bar(40));
  frame([40], 4);
  live().frame({ type: "rows", id, binding: "z" }, indicatorRows({ name: "Zigzag", drawings: drawings(40) }, [], [40], []));
  await flush();
  const after = indicatorsOf(CHART, rows)!;
  expect(after.indicators[0]!.colors).toEqual([null, null, "#26a69a", "#26a69a", "#ff5252", "#26a69a"]);
  expect(after.indicators[2]!.lines).toEqual([{ i1: 0, y1: 1, i2: 3, y2: 2, color: "#fff", width: 1, style: "solid", extend: "none" }]);
  expect(after).toEqual(indicatorsOf(CHART, rows.slice())!);
});

test("a tick that leaves a script's drawings as served keeps the drawn arrays themselves, so a tail check compares references", async () => {
  const id = await watched();
  const drawings = JSON.stringify({ lines: [{ x1: 10, y1: 1, x2: 30, y2: 2, color: "#fff", width: 1, style: "solid" }], tables: [] });
  const frame = (times: number[]) => live().frame({ type: "rows", id, binding: "z" }, indicatorRows({ name: "Zigzag", drawings }, [], times, []));
  frame([10, 20, 30]);
  await flush();
  const rows = [10, 20, 30].map(bar);
  const before = indicatorsOf(CHART, rows)!;
  frame([30]);
  await flush();
  const after = indicatorsOf(CHART, rows)!;
  expect(after).not.toBe(before);
  expect(after.indicators[0]!.lines).toBe(before.indicators[0]!.lines);
});

test("an output drawn at an offset lands that many bars on: forward past the last bar, padded with null; backward dropping what falls off the first", () => {
  const v = [1, 2, 3, 4, null, 6];
  expect(drawn(v, 0)).toBe(v);
  expect(drawn(v, 2)).toEqual([null, null, 1, 2, 3, 4, null, 6]);
  expect(drawn(v, -2)).toEqual([3, 4, null, 6, null, null]);
  expect(drawn(v, 9)).toEqual([...Array(9).fill(null), ...v]);
  // Slot colours shift with their values.
  expect(drawn(["#a", null, "#b"], 2)).toEqual([null, null, "#a", null, "#b"]);
});

test("a script's labels, boxes and polylines place each x at its row, an x off the series its served bars off the bar they count from, and skip what places nowhere", () => {
  const times = [100, 200, 300];
  const label = (x: number | null, y: number | null, yloc: "price" | "abovebar" = "price") => ({ x, y, text: "t", yloc, color: "#2962ff", style: "label_down", textcolor: "#ffffff", size: "normal" as const, textalign: "center" as const, tooltip: "tip" });
  const box = { left: 100, top: 5, right: 500, bottom: 1, border_color: "#2962ff", border_width: 1, border_style: "solid" as const, extend: "right" as const, bg: null, text: "", text_color: "#000000", text_size: "auto" as const, text_halign: "center" as const, text_valign: "center" as const, off: { right: 2 } };
  const poly = { curved: false, closed: true, line_color: "#2962ff", fill_color: null, line_style: "solid" as const, line_width: 1 };
  const got = drawnOf(
    {
      lines: [
        { x1: 100, y1: null, x2: 200, y2: 1, color: "#fff", width: 1, style: "arrow_right", extend: "both" },
        { x1: -400, y1: 1, x2: 1300, y2: 2, color: "#fff", width: 1, style: "arrow_right", extend: "both", off: { x1: -5, x2: 10 } },
      ],
      labels: [label(200, 3), label(250, 3), label(null, 3), label(300, null), label(300, null, "abovebar"), { ...label(450, 4), off: { x: 1.5 } }],
      boxes: [box, { ...box, top: null }],
      polylines: [{ ...poly, points: [[100, 1], [150, 2], [300, null], [400, 3]], off: { 3: 1 } }, { ...poly, points: [[100, 1], [null, 2]] }],
      tables: [],
      first: 100,
      last: 300,
    },
    times.length,
    (i) => times[i]!,
  );
  expect(got.lines).toEqual([{ i1: -5, y1: 1, i2: 12, y2: 2, color: "#fff", width: 1, style: "arrow_right", extend: "both" }]);
  const { tooltip: _, x: __, ...rest } = label(0, 0);
  expect(got.labels).toEqual([{ ...rest, i: 1, y: 3 }, { ...rest, yloc: "abovebar", i: 2, y: 0 }, { ...rest, i: 3.5, y: 4 }]);
  const { left: _l, top: _t, right: _r, bottom: _b, off: _o, ...look } = box;
  expect(got.boxes).toEqual([{ ...look, i1: 0, top: 5, i2: 4, bottom: 1 }]);
  expect(got.polylines).toEqual([{ ...poly, points: [[0, 1], [3, 3]] }]);
  // An off whose bar is on no row places nowhere.
  expect(drawnOf({ lines: [{ x1: 100, y1: 1, x2: 900, y2: 1, color: "#fff", width: 1, style: "solid", off: { x2: 6 } }], tables: [], last: 350 }, 3, (i) => times[i]!).lines).toEqual([]);
});
