import { expect, jest, mock, setSystemTime, test } from "bun:test";
import { readFileSync } from "node:fs";
import { createElement } from "react";
import { Bool, Field, Float64, List, makeVector, Table, tableFromArrays, tableToIPC, Utf8, vectorFromArray } from "apache-arrow";
import * as windowSdk from "@taji/plugin/window";
import { renderToStaticMarkup } from "react-dom/server";
import { LayerLabels, levelGlows, layerTags, LayerTags, type Drawn } from "./PluginLayers";
import type { Builder, Columns, ShaderModule } from "@taji/plugin/layer";
import { STOCK } from "@taji/plugin/layer/stock";
import { BUDGET_MS, NO_ROW, NOT_RECORDED, OUT_OF_BOOK, STRIKES, WINDOW, columnsOf, fresh, tipLines } from "@taji/plugin/layer";
import {
  LOADING_MS,
  PHONE_CUSTOM_REASON,
  SHADER_CAP,
  appendable,
  askOf,
  barIndex,
  barsOf,
  boundsOf,
  onBars,
  footBands,
  footLabels,
  holdsFoot,
  rowOf,
  spanOf,
  windowAsk,
  unwindowed,
  windowed,
  circlesIn,
  type Windowed,
  barSpan,
  codeOf,
  customName,
  cutDetail,
  judgeSample,
  layerData,
  layerError,
  layerShader,
  loadShader,
  merged,
  newestKnowable,
  overlaid,
  mergedLabels,
  overShaderCap,
  pickAt,
  projected,
  boxTexts,
  readingText,
  refusedBy,
  shapedBy,
  shaderOffText,
  shaderUnused,
  slowBuildText,
  spanText,
  stale,
  STALE_S,
  staleAfter,
  stepOf,
  wantsShader,
  watchLayer,
  widened,
  type Built,
  type Kind,
} from "./layers";

// The page's `/ws/market`, as the test answers it.
let hear: Parameters<typeof windowSdk.market>[0] | null = null;
type Frame = Parameters<Parameters<typeof windowSdk.market>[0]["frame"]>[0];
const sent: Record<string, unknown>[] = [];
mock.module("@taji/plugin/window", () => ({
  ...windowSdk,
  market: (user: Parameters<typeof windowSdk.market>[0]) => ((hear = user), (msg: object) => void sent.push(msg as Record<string, unknown>)),
}));

const OPEN = Date.UTC(2026, 8, 29, 13, 30) / 1000;
const DAY = 86_400;
/** Two sessions of 5m bars, three each, the overnight between them. */
const times = [0, 1, 2].map((k) => OPEN + k * 300).concat([0, 1, 2].map((k) => OPEN + DAY + k * 300));
const step = stepOf(times);

test("a time maps into its bar's slot, the bar's start half a slot left of its candle and its middle on it, across a session gap", () => {
  expect(step).toBe(300);
  expect(barIndex(times, step, OPEN * 1000)).toBe(-0.5);
  expect(barIndex(times, step, (OPEN + 150) * 1000)).toBe(0);
  expect(barIndex(times, step, (OPEN + 600 + 60) * 1000)).toBeCloseTo(1.7, 12);
  // The next session's first bar is index 3: the gap takes no index.
  expect(barIndex(times, step, (OPEN + DAY + 30) * 1000)).toBeCloseTo(2.6, 12);
  // Past the last bar: the right margin's slots, a bar step each.
  expect(barIndex(times, step, (OPEN + DAY + 600 + 600) * 1000)).toBe(6.5);
});

test("a footprint bar's cells sit either side of its candle: sells left of the whole index, buys right", async () => {
  const bar = OPEN + 300;
  const out = await STOCK["taji.footprint"]!.build({
    rows: { length: 1, ts_utc: Float64Array.of(bar), span_ms: Float64Array.of(300_000), price: [Float64Array.of(1)], sell: [Float64Array.of(2)], buy: [Float64Array.of(3)], value: [Float64Array.of(5)], unknown: [Float64Array.of(0)], gap: Float64Array.of(0) },
    units: {}, view: { x0: 0, x1: 1e13, y0: 0, y1: 10 }, lod: { msPerPx: 1000, pricePerPx: 0.01 }, style: {}, tokens: { up: 1, down: 2, ink: 3, accent: 4, muted: 5 }, zone: "UTC", read: null,
  } as unknown as Parameters<Builder["build"]>[0]);
  const { x0, x1 } = project(out).shapes.rects!;
  expect([x0[0]!, x1[0]!, x0[1]!, x1[1]!].map((x) => +x.toFixed(9))).toEqual([0.54, 0.96, 1.04, 1.46]);
});

const ms = (t: number) => t * 1000;
const NIGHT = OPEN + 900 + 3600;
const own = { rgba: Uint32Array.of(10), row: Uint32Array.of(7) };
const rect = (x0: number, x1: number) => ({ x0: Float64Array.of(ms(x0)), x1: Float64Array.of(ms(x1)), y0: Float64Array.of(1), y1: Float64Array.of(2), ...own });
const segment = (x0: number, x1: number, y0: number, y1: number) => ({ x0: Float64Array.of(ms(x0)), x1: Float64Array.of(ms(x1)), y0: Float64Array.of(y0), y1: Float64Array.of(y1), ...own, widthPx: 1 as const, dash: [6, 4] as [number, number] });
const VALUES: Kind = { shape: "values", columns: ["ts_utc", "v"], streams: true };
const MARKS: Kind = { shape: "marks", columns: ["ts_utc", "ts_ms", "price"], streams: true };
const project = (shapes: Parameters<typeof projected>[0]) => projected(shapes, { times, step }, (y) => -y);

test("a time in no bar (the overnight, before the first bar) is NaN", () => {
  expect(barIndex(times, step, ms(NIGHT))).toBeNaN();
  expect(barIndex(times, step, ms(OPEN - 60))).toBeNaN();
});

test("a rect clips at the bars: a left end before the first bar starts at the first slot's left edge, in a gap at the next bar's, a right end in a gap at the prior bar's right edge", () => {
  const { shapes, dropped } = project({ rects: rect(OPEN - 600, OPEN + 450) });
  expect(dropped).toBe(0);
  expect([...shapes.rects!.x0]).toEqual([-0.5]);
  expect([...shapes.rects!.x1]).toEqual([1]);
  expect([...shapes.rects!.y0]).toEqual([-1]);
  expect([...shapes.rects!.rgba]).toEqual([10]);
  expect([...shapes.rects!.row]).toEqual([7]);
  const left = project({ rects: rect(NIGHT, OPEN + DAY + 150) }).shapes.rects!;
  expect([[...left.x0], [...left.x1]]).toEqual([[2.5], [3]]);
  const right = project({ rects: rect(OPEN + 150, NIGHT) }).shapes.rects!;
  expect([[...right.x0], [...right.x1]]).toEqual([[0], [2.5]]);
});

test("a rect drawn backwards clips by time order and keeps each column's role", () => {
  const { x0, x1 } = project({ rects: rect(OPEN + DAY + 150, OPEN - 600) }).shapes.rects!;
  expect([[...x0], [...x1]]).toEqual([[3], [-0.5]]);
  const gap = project({ rects: rect(NIGHT, OPEN + 150) }).shapes.rects!;
  expect([[...gap.x0], [...gap.x1]]).toEqual([[2.5], [0]]);
  expect(barSpan(times, step, ms(NIGHT), ms(OPEN + 150))!.i).toEqual([2.5, 0]);
});

test("a span with no bar between its ends is dropped and counted", () => {
  const before = project({ rects: rect(OPEN - 900, OPEN - 300) });
  expect(before.dropped).toBe(1);
  expect(before.shapes.rects!.x0.length).toBe(0);
  const gap = project({ rects: rect(NIGHT, NIGHT + 600), segments: [segment(NIGHT, NIGHT + 60, 1, 2)] });
  expect(gap.dropped).toBe(2);
  expect(gap.shapes.segments![0]!.x0.length).toBe(0);
});

test("a segment clipped at the bars keeps the y its line has at the clip", () => {
  const front = project({ segments: [segment(OPEN - 300, OPEN + 300, 0, 10)] });
  const set = front.shapes.segments![0]!;
  expect([[...set.x0], [...set.x1], [...set.y0], [...set.y1]]).toEqual([[-0.5], [0.5], [-5], [-10]]);
  expect([...set.row]).toEqual([7]);
  expect(set.dash).toEqual([6, 4]);
  // Bar 2 ends at OPEN + 900, halfway along the line from OPEN + 600 to OPEN + 1200.
  const back = project({ segments: [segment(OPEN + 600, OPEN + 1200, 100, 200)] }).shapes.segments![0]!;
  expect([[...back.x0], [...back.x1], [...back.y0], [...back.y1]]).toEqual([[1.5], [2.5], [-100], [-150]]);
});

test("a circle or label in no bar is still dropped and counted", () => {
  const [x, y] = [Float64Array.of(ms(OPEN - 60), ms(OPEN + 60), ms(NIGHT)), Float64Array.of(1, 2, 3)];
  const row = Uint32Array.of(0, 1, 2);
  const { shapes, dropped } = project({ circles: { x, y, rPx: Float32Array.of(1, 2, 3), rgba: Uint32Array.of(1, 2, 3), row }, labels: [{ x, y, row, column: "flip" }] });
  expect(dropped).toBe(4);
  expect([...shapes.circles!.x]).toEqual([-0.3]);
  expect([...shapes.circles!.y]).toEqual([-2]);
  expect([...shapes.circles!.rgba]).toEqual([2]);
  expect([...shapes.labels![0]!.x]).toEqual([-0.3]);
});

test("a box label clips at the bars as a rect does, keeps its cell, and prints its cell by its column's unit", () => {
  const box = { x: Float64Array.of(ms(OPEN - 600), ms(NIGHT)), x1: Float64Array.of(ms(OPEN + 450), ms(NIGHT + 60)), y: Float64Array.of(1, 1), y1: Float64Array.of(2, 2), row: Uint32Array.of(0, 1), cell: Uint32Array.of(1, 0), column: "sell" };
  const { shapes, dropped } = project({ labels: [box] });
  const set = shapes.labels![0]!;
  expect(dropped).toBe(1);
  expect([[...set.x], [...set.x1!], [...set.y], [...set.y1!], [...set.cell!]]).toEqual([[-0.5], [1], [-1], [-2], [1]]);
  const rows = { length: 1, sell: [Float64Array.of(3, 1250)], price: [Float64Array.of(6000, 6000.25)] } as unknown as Columns<unknown>;
  const [texts] = boxTexts(shapes.labels, rows as never, {}, String);
  expect([texts!.text(0), texts!.text(0, 1), texts!.text(0, 0)]).toEqual(["1.25K", "1.3K", "1K"]);
  expect(boxTexts([{ ...set, column: "price" }], rows as never, { price: "price" }, (v) => v.toFixed(2))[0]!.text(0)).toBe("6000.25");
  expect(boxTexts([{ x: set.x, y: set.y, row: set.row, column: "sell" }], rows as never, {}, String)).toEqual([]);
});

test("a box label's name leads a served value as written, and not a missing one", () => {
  const rows = { length: 2, move: Float64Array.of(145, NaN) } as unknown as Columns<unknown>;
  const set = { x: Float64Array.of(0, 0), x1: Float64Array.of(1, 1), y: Float64Array.of(0, 0), y1: Float64Array.of(1, 1), row: Uint32Array.of(0, 1), column: "move", name: "Expected move ±" };
  const [one] = boxTexts([set], rows as never, { move: "price" }, (v) => v.toFixed(2));
  expect([one!.text(0), one!.text(1)]).toEqual(["Expected move ±145.00", "\u2014"]);
});

test("a box label's suffix follows a served value and not a missing one", () => {
  const rows = { length: 1, inside: [Float64Array.of(16, NaN)] } as unknown as Columns<unknown>;
  const set = { x: Float64Array.of(0), x1: Float64Array.of(1), y: Float64Array.of(0), y1: Float64Array.of(1), row: Uint32Array.of(0), column: "inside", suffix: " of 34" };
  const [one] = boxTexts([{ ...set, cell: Uint32Array.of(0) }], rows as never, {}, String);
  expect(one!.text(0)).toBe("16 of 34");
  const [none] = boxTexts([{ ...set, cell: Uint32Array.of(1) }], rows as never, {}, String);
  expect(none!.text(0)).toBe("\u2014");
  const [unserved] = boxTexts([set], { length: 1, inside: [null] } as never, {}, String);
  expect(unserved!.text(0)).not.toContain(" of 34");
});

test("a layer is rebuilt on new rows, style or a 2x LOD bucket, or a pan past the view it was built on; never on a pan inside it", () => {
  const rows = { length: 0 } as Columns<Record<string, number>>;
  const view = { x0: 0, x1: 1000, y0: 100, y1: 200 };
  const lod = { msPerPx: 10, pricePerPx: 0.1 };
  const built: Built = { rows, style: "{}", view: widened(view), lod, shapes: {}, source: null, epoch: 0, read: null };
  expect(stale(null, rows, "{}", view, lod)).toBe(true);
  expect(stale(built, rows, "{}", { ...view, x0: 400, x1: 1400 }, lod)).toBe(false);
  expect(stale(built, rows, "{}", view, { msPerPx: 15, pricePerPx: 0.12 })).toBe(false);
  expect(stale(built, rows, "{}", view, { msPerPx: 20, pricePerPx: 0.1 })).toBe(true);
  expect(stale(built, { length: 0 } as typeof rows, "{}", view, lod)).toBe(true);
  expect(stale(built, rows, '{"opacity":0.5}', view, lod)).toBe(true);
  expect(stale(built, rows, "{}", { ...view, x0: 1500, x1: 2500 }, lod)).toBe(true);
});

test("a built layer takes an append where only rows were added under its epoch, style, view and LOD bucket, and a whole build otherwise", () => {
  const source = { product: "m.book", query: "symbols=ES" };
  const rows = { length: 4 } as Built["rows"];
  const more = { length: 6 } as Built["rows"];
  const view = { x0: 0, x1: 1000, y0: 100, y1: 200 };
  const lod = { msPerPx: 10, pricePerPx: 0.1 };
  const read = { from: 0, to: 5000 };
  const built: Built = { rows, style: "{}", view: widened(view), lod, shapes: {}, source, epoch: 3, read };
  const data = { columns: more, epoch: 3, read: { ...read } };
  const stock = { build: () => ({}), append: () => null };
  expect(appendable(built, data, source, stock, "{}", view, lod)).toBe(true);
  expect(appendable(built, { ...data, columns: rows }, source, stock, "{}", view, lod)).toBe(false);
  expect(appendable(built, data, source, stock, '{"ramp":"mono"}', view, lod)).toBe(false);
  expect(appendable(built, data, source, stock, "{}", view, { msPerPx: 20, pricePerPx: 0.1 })).toBe(false);
  expect(appendable(built, { ...data, epoch: 4 }, source, stock, "{}", view, lod)).toBe(false);
  expect(appendable(built, { ...data, read: { from: 0, to: 6000 } }, source, stock, "{}", view, lod)).toBe(false);
  expect(appendable(built, data, { ...source }, stock, "{}", view, lod)).toBe(false);
  expect(appendable(built, data, source, stock, "{}", { ...view, x0: 1500, x1: 2500 }, lod)).toBe(false);
  expect(appendable(built, data, source, { build: () => ({}) }, "{}", view, lod)).toBe(false);
  expect(appendable(null, data, source, stock, "{}", view, lod)).toBe(false);
});

test("a push rewriting the open slice's forming row is an append of no new rows, not a whole build", () => {
  const one = held("H6", CELLS);
  one.answer(slices([OPEN, 0, false], [OPEN + 120, 1, true]));
  const data = one.shown();
  const view = { x0: ms(OPEN), x1: ms(OPEN + 900), y0: 0, y1: 10 };
  const lod = { msPerPx: 1000, pricePerPx: 0.1 };
  const built: Built = { rows: data.columns!, style: "{}", view: widened(view), lod, shapes: {}, source: one.read, epoch: data.epoch, read: data.read };
  one.stream(slices([OPEN + 120, 2, true]));
  const next = one.shown() as typeof data & { columns: Built["rows"] };
  expect(next.columns.length).toBe(2);
  const stock = { build: () => ({}), append: () => null };
  expect(appendable(built, next, one.read, stock, "{}", view, lod)).toBe(true);
  // Nothing new since the build: no append.
  expect(appendable({ ...built, rows: next.columns }, next, one.read, stock, "{}", view, lod)).toBe(false);
  one.stop();
});

test("a raster's column span is in words, and a pick on no recorded row is one Not recorded line", () => {
  expect([1_000, 15_000, 60_000, 900_000, 3_600_000].map(spanText)).toEqual(["1 s", "15 s", "1 min", "15 min", "1 h"]);
  const cells = columnsOf([{ ts_utc: OPEN, span_ms: 15_000, price: ["6000"], value: [4] }], ["ts_utc", "span_ms"], ["price", "value"]);
  expect(tipLines(cells, NO_ROW, 6000, { units: {}, estimated: new Set(), names: [], shape: null }, String)).toEqual([{ name: "Not recorded", text: "", est: false }]);
});

test("a pick outside the row's book is one Outside the book line, naming the levels the row states", () => {
  const cells = columnsOf([{ ts_utc: OPEN, span_ms: 15_000, price: ["6000"], value: [4], levels: 10 }, { ts_utc: OPEN + 15, span_ms: 15_000, price: ["6000"], value: [4] }], ["ts_utc", "span_ms", "levels"], ["price", "value"]);
  const cols = { units: {}, estimated: new Set<string>(), names: [], shape: null };
  expect(tipLines(cells, 0, 6010, cols, String, undefined, true)).toEqual([{ name: "Outside the book's 10 levels", text: "", est: false }]);
  expect(tipLines(cells, 1, 6010, cols, String, undefined, true)).toEqual([{ name: "Outside the book", text: "", est: false }]);
});

test("a stream is refused by an error frame or a status carrying an error, and a status without one clears it", () => {
  const lapsed = "taji-gex: streams no option chains";
  expect(refusedBy({ type: "status", id: "l1", seq: 1, liveness: "disconnected", error: lapsed, code: "vendor" } as unknown as Frame)).toBe(lapsed);
  expect(refusedBy({ type: "error", id: "l1", seq: 1, error: { reason: lapsed } } as unknown as Frame)).toBe(lapsed);
  expect(refusedBy({ type: "status", id: "l1", seq: 1, liveness: "live" } as unknown as Frame)).toBeNull();
  expect(refusedBy({ type: "rows", id: "l1", seq: 1 } as unknown as Frame)).toBeUndefined();
});

test("a plugin's refusal is its own sentence, without the id, status and code the kernel leads it with", () => {
  const reason = "taji-gex: 409 not_quoted: This symbol's options have no quotes right now.";
  expect(refusedBy({ type: "error", id: "g1", seq: 1, error: { reason } } as unknown as Frame)).toBe("This symbol's options have no quotes right now.");
});

test("a layer says what it reads, off the kernel's Ready sentence", () => {
  expect(["Ready: option chains from Yahoo Finance", "mine@2: Ready: bars from Alpaca", "Ready", undefined].map(readingText)).toEqual(["Reading option chains from Yahoo Finance…", "Reading bars from Alpaca…", "Reading its data…", "Reading its data…"]);
});

test("an axis tag's code: two words' initials, one word's first letter and the consonant after it, a letter and its number whole", () => {
  expect(["flip", "call_wall", "put_wall", "magnet", "max_pain", "spot"].map(codeOf)).toEqual(["FL", "CW", "PW", "MG", "MP", "SP"]);
  expect(["p10", "p25", "median", "p75", "p90"].map(codeOf)).toEqual(["P10", "P25", "MD", "P75", "P90"]);
});

test("rows merge by time: a final row replaces a forming one, a forming one never a final one, and of two final rows the held one wins; the read is asked with its words beside its symbols", () => {
  const rows = merged([{ ts_utc: 2, v: 1 }, { ts_utc: 1, v: 0 }], [{ ts_utc: 2, v: 5 }, { ts_utc: 3, v: 6 }]);
  expect(rows).toEqual([{ ts_utc: 1, v: 0 }, { ts_utc: 2, v: 1 }, { ts_utc: 3, v: 6 }]);
  const forming = { ts_utc: 2, v: 7, forming: true };
  expect(merged([forming], [{ ts_utc: 2, v: 8, forming: false }])).toEqual([{ ts_utc: 2, v: 8, forming: false }]);
  expect(merged([{ ts_utc: 2, v: 8, forming: false }], [forming])).toEqual([{ ts_utc: 2, v: 8, forming: false }]);
  expect(merged([forming], [{ ...forming, v: 9 }])).toEqual([{ ...forming, v: 9 }]);
  expect(askOf({ product: "taji-gex.levels", query: "symbols=index%3A%24SPX&lens=gamma&rate_pct=4" }, "l1")).toEqual({ type: "stream", id: "l1", product: "taji-gex.levels", symbols: ["index:$SPX"], lens: "gamma", rate_pct: "4" });
});

test("a marks product keeps every event: two at one time both stay, the same event from history and live once, oldest first", () => {
  const a = { ts_utc: 1, ts_ms: 1000, price: 10 };
  const b = { ts_utc: 1, ts_ms: 1000, price: 11 };
  const c = { ts_utc: 2, ts_ms: 2500, price: 12 };
  expect(overlaid([], [a, b], MARKS)).toEqual([a, b]);
  expect(overlaid([], [a, { ...a }], MARKS)).toHaveLength(2);
  expect(overlaid([c, a], [{ ...a }, b, { ...c }], MARKS)).toEqual([a, b, c]);
  expect(overlaid([{ ts_utc: 1, ts_ms: 1000, price: 10, size: 1n }], [{ ts_utc: 1, ts_ms: 1000, price: 10, size: 1n }], { ...MARKS, columns: [...MARKS.columns, "size"] })).toHaveLength(1);
  expect(merged([a], [{ ...b, ts_ms: 1000 }])).toEqual([a]);
});

test("a marks event read by history and by live is one though only history carries the kernel's recorded column", () => {
  const history = { ts_utc: 1, ts_ms: 1000, price: 10, recorded: true };
  const live = { ts_utc: 1, ts_ms: 1000, price: 10 };
  expect(overlaid([history], [live], MARKS)).toEqual([live]);
  expect(overlaid([live], [{ ...history, price: 11 }], MARKS)).toHaveLength(2);
});

/** A `marks` read of `prints` (one per entry: its price) at `ts`, as the stream or a read frames it. */
const prints = (ts: number, ...prices: number[]) => tableToIPC(tableFromArrays({ ts_utc: Float64Array.from(prices, () => ts), ts_ms: Float64Array.from(prices, () => ts * 1000), price: Float64Array.from(prices) }));

test("two identical marks events draw twice: from the stream alone, from the stream then a read, and from two stream frames", () => {
  /** The rows drawn after a stream frame of each of `live`, then one read answering `history` identical prints. */
  const drawn = (word: string, history: number, live: number[]) => {
    const read = { product: "taji-tape.prints", query: `symbols=${word}` };
    const stop = watchLayer(read, { from: OPEN, to: OPEN + 900 }, MARKS);
    const ask = sent.findLast((msg) => msg.product === read.product && msg.type === "stream" && (msg.symbols as string[])[0] === word)!;
    const got = sent.findLast((msg) => msg.product === read.product && msg.type === "get" && String(msg.query).startsWith(read.query))!;
    const frame = (id: unknown, n: number) => hear!.frame({ type: "rows", id, seq: 1 } as unknown as Frame, prints(OPEN + 10, ...Array<number>(n).fill(5)));
    for (const n of live) frame(ask.id, n);
    if (history > 0) frame(got.id, history);
    const n = layerData(read).columns!.length;
    stop();
    return n;
  };
  expect(drawn("A", 0, [2])).toBe(2);
  expect(drawn("B", 2, [2])).toBe(2);
  expect(drawn("C", 2, [1])).toBe(2);
  expect(drawn("D", 0, [1, 1])).toBe(2);
});

/** A held layer of `kind` on `symbol`, read over the first three bars: its stream, its read's answer and what it shows. */
function held(symbol: string, kind: Kind) {
  const read = { product: "taji-heat.depth", query: `symbols=${symbol}` };
  const stop = watchLayer(read, { from: OPEN, to: OPEN + 900 }, kind);
  const ask = sent.findLast((msg) => msg.type === "stream" && msg.product === read.product && (msg.symbols as string[])[0] === symbol)!;
  const got = sent.findLast((msg) => msg.type === "get" && msg.product === read.product && String(msg.query).startsWith(read.query))!;
  const push = (id: unknown, table: Uint8Array) => hear!.frame({ type: "rows", id, seq: 1 } as unknown as Frame, table);
  const shown = () => layerData(read);
  const column = (name: string) => [...(shown().columns as unknown as Record<string, Float64Array>)[name]!];
  const say = (header: Record<string, unknown>) => hear!.frame({ ...header, id: ask.id, seq: 1 } as unknown as Frame, null);
  const refuse = (reason: string) => hear!.frame({ type: "error", id: got.id, seq: 1, error: { reason } } as unknown as Frame, null);
  return { read, stop, stream: (t: Uint8Array) => push(ask.id, t), answer: (t: Uint8Array) => push(got.id, t), refuse, push, say, shown, column };
}
/** Rows at `[ts_utc s, v, forming]`, as an `every` read or stream frames them. */
const slices = (...rows: [number, number, boolean][]) => tableToIPC(tableFromArrays({ ts_utc: Float64Array.from(rows, ([t]) => t), v: Float64Array.from(rows, ([, v]) => v), forming: rows.map(([, , f]) => f) }));
const CELLS: Kind = { shape: "cells", columns: ["ts_utc", "v"], streams: true };

test("a layer waits from 100 ms into its first read until that read answers, is refused or a row streams", () => {
  jest.useFakeTimers();
  try {
    const waits = (symbol: string, end: (one: ReturnType<typeof held>) => void) => {
      const one = held(symbol, CELLS);
      const seen = [one.shown().waiting];
      jest.advanceTimersByTime(LOADING_MS);
      seen.push(one.shown().waiting);
      end(one);
      seen.push(one.shown().waiting);
      one.answer(slices());
      one.stop();
      return seen;
    };
    expect(waits("W1", (one) => one.answer(slices()))).toEqual([false, true, false]);
    expect(waits("W2", (one) => one.stream(slices([OPEN, 1, false])))).toEqual([false, true, false]);
    expect(waits("W3", (one) => one.refuse("no quotes"))).toEqual([false, true, false]);
    const quick = held("W4", CELLS);
    quick.answer(slices());
    jest.advanceTimersByTime(LOADING_MS);
    expect(quick.shown().waiting).toBe(false);
    quick.stop();
  } finally {
    jest.useRealTimers();
  }
});

test("a string column reaches the builders' rows beside the numbers, \"\" where null; a string list stays out", () => {
  const one = held("H0", CELLS);
  const frame = (ts: number[], venues: (string | null)[], tags: string[][]) =>
    tableToIPC(new Table({ ts_utc: makeVector(Float64Array.from(ts)), v: makeVector(Float64Array.from(ts, () => 1)), venues: vectorFromArray(venues, new Utf8()), tags: vectorFromArray(tags, new List(new Field("item", new Utf8()))) }));
  one.stream(frame([OPEN, OPEN + 60], ["CME", null], [["a"], ["b"]]));
  const rows = one.shown().columns as unknown as Record<string, unknown>;
  expect(rows.venues).toEqual(["CME", ""]);
  expect("tags" in rows).toBe(false);
  one.stream(frame([OPEN + 120], ["CME"], [["c"]]));
  expect((one.shown().columns as unknown as Record<string, unknown>).venues).toEqual(["CME", "", "CME"]);
  one.stop();
});

test("a disconnected status (a shut or lapsed feed) holds a stream shut until its next row or a live status; an error frame never does", () => {
  const one = held("H9", CELLS);
  one.stream(slices([OPEN, 1, false]));
  one.say({ type: "status", liveness: "disconnected", error: "book shut" });
  expect([one.shown().shut, one.shown().refused]).toEqual([true, "book shut"]);
  one.stream(slices([OPEN + 60, 2, false]));
  expect([one.shown().shut, one.shown().refused]).toEqual([false, null]);
  one.say({ type: "status", liveness: "disconnected", error: "book shut" });
  one.say({ type: "status", liveness: "live" });
  expect([one.shown().shut, one.shown().refused]).toEqual([false, null]);
  one.say({ type: "error", status: 404, error: { reason: "no book" } });
  expect([one.shown().shut, one.shown().refused]).toEqual([false, "no book"]);
  one.stop();
});

/** Rows at `[ts_utc s, knowable_utc s]`. */
const knowables = (...rows: [number, number][]) => tableToIPC(tableFromArrays({ ts_utc: Float64Array.from(rows, ([t]) => t), v: Float64Array.from(rows, () => 1), knowable_utc: Float64Array.from(rows, ([, k]) => k) }));

test("a delayed status sets a layer's delay in seconds; a live status clears it, an error frame and a row keep it", () => {
  const one = held("H10", CELLS);
  expect(one.shown().delay).toBeNull();
  one.say({ type: "status", liveness: "delayed", delay_s: 900 });
  expect(one.shown().delay).toBe(900);
  one.say({ type: "error", status: 404, error: { reason: "no book" } });
  expect(one.shown().delay).toBe(900);
  one.stream(slices([OPEN, 1, false]));
  expect(one.shown().delay).toBe(900);
  one.say({ type: "status", liveness: "live" });
  expect(one.shown().delay).toBeNull();
  one.say({ type: "status", liveness: "delayed", delay_s: 60 });
  one.say({ type: "status", liveness: "disconnected", error: "book shut" });
  expect(one.shown().delay).toBeNull();
  one.stop();
});

test("a layer's newest knowable is its newest row's knowable_utc, null for marks, a window that ends, a shut or refused stream and no rows", () => {
  const one = held("H11", CELLS);
  expect(STALE_S).toBe(120);
  expect(newestKnowable(one.shown(), CELLS, one.read)).toBeNull();
  one.stream(knowables([OPEN, OPEN + 5], [OPEN + 60, OPEN + 65]));
  expect(one.shown().knowable).toBe(OPEN + 65);
  expect(newestKnowable(one.shown(), CELLS, one.read)).toBe(OPEN + 65);
  expect(newestKnowable(one.shown(), MARKS, one.read)).toBeNull();
  expect(newestKnowable(one.shown(), CELLS, { ...one.read, window: { from: OPEN, to: OPEN + 600 } })).toBe(null);
  expect(newestKnowable(one.shown(), CELLS, { ...one.read, window: { from: OPEN, to: null } })).toBe(OPEN + 65);
  one.say({ type: "status", liveness: "disconnected", error: "book shut" });
  expect(newestKnowable(one.shown(), CELLS, one.read)).toBeNull();
  one.stream(knowables([OPEN + 120, OPEN + 125]));
  expect(newestKnowable(one.shown(), CELLS, one.read)).toBe(OPEN + 125);
  one.say({ type: "error", status: 404, error: { reason: "no book" } });
  expect(newestKnowable(one.shown(), CELLS, one.read)).toBeNull();
  one.stop();
});

test("a layer's pace is the median gap of its last 8 knowable rows, and it is stale after twice that, at least 120 s", () => {
  const hourly = held("H12", CELLS);
  hourly.stream(knowables([OPEN, OPEN], [OPEN + 3600, OPEN + 3600]));
  expect(hourly.shown().pace).toBeNull();
  expect(staleAfter(hourly.shown().pace)).toBe(120);
  hourly.stream(knowables([OPEN + 7200, OPEN + 7200]));
  expect(hourly.shown().pace).toBe(3600);
  const last = OPEN + 7200;
  expect(last + 3000 - last > staleAfter(hourly.shown().pace)).toBe(false);
  expect(last + 7300 - last > staleAfter(hourly.shown().pace)).toBe(true);
  hourly.stop();
  const minutely = held("H13", CELLS);
  minutely.stream(knowables([OPEN, OPEN], [OPEN + 60, OPEN + 60], [OPEN + 120, OPEN + 120]));
  expect(minutely.shown().pace).toBe(60);
  expect(staleAfter(minutely.shown().pace)).toBe(120);
  minutely.stop();
});

test("a layer's tape and sampled are its newest row's, null and false where it has none", () => {
  const one = held("H14", CELLS);
  expect([one.shown().tape, one.shown().sampled]).toEqual([null, false]);
  const named = (t: number, tape: string | null, sampled: boolean | null) =>
    tableToIPC(new Table({ ts_utc: vectorFromArray([t], new Float64()), v: vectorFromArray([1], new Float64()), tape: vectorFromArray([tape], new Utf8()), sampled: vectorFromArray([sampled], new Bool()) }));
  one.stream(named(OPEN, "massive", true));
  expect([one.shown().tape, one.shown().sampled]).toEqual(["massive", true]);
  one.stream(named(OPEN + 60, null, null));
  expect([one.shown().tape, one.shown().sampled]).toEqual([null, false]);
  one.stop();
});

test("a layer's delay is its newest row's where that row says it is delayed, else its stream's status's", () => {
  const one = held("H15", CELLS);
  const marked = (t: number, delayed: boolean | null, delay_s: number | null) =>
    tableToIPC(new Table({ ts_utc: vectorFromArray([t], new Float64()), v: vectorFromArray([1], new Float64()), delayed: vectorFromArray([delayed], new Bool()), delay_s: vectorFromArray([delay_s], new Float64()) }));
  one.stream(marked(OPEN, true, 900));
  expect(one.shown().delay).toBe(900);
  one.stream(marked(OPEN + 60, null, null));
  expect(one.shown().delay).toBeNull();
  one.stop();
});

test("a final row wins its instant over a forming one, whether the read or the stream brings it", () => {
  const one = held("H1", CELLS);
  // The stream's forming slice lands first; the read answers that slice final beneath it.
  one.stream(slices([OPEN + 60, 1, true]));
  one.answer(slices([OPEN, 0, false], [OPEN + 60, 2, false]));
  expect(one.column("v")).toEqual([0, 2]);
  one.stream(slices([OPEN + 60, 3, true]));
  one.stream(slices([OPEN + 60, 4, false]));
  expect(one.column("v")).toEqual([0, 2]);
  one.stream(slices([OPEN + 120, 5, true]));
  one.stream(slices([OPEN + 120, 6, true]));
  expect(one.column("v")).toEqual([0, 2, 6]);
  one.stream(slices([OPEN + 120, 7, false]));
  expect(one.column("v")).toEqual([0, 2, 7]);
  one.stop();
});

test("a reopened socket reads from the newest held instant to now, so rows missed while closed leave no hole", () => {
  const one = held("H2", CELLS);
  one.answer(slices([OPEN, 0, false], [OPEN + 60, 1, false]));
  one.stream(slices([OPEN + 120, 2, true]));
  setSystemTime(new Date((OPEN + 3600) * 1000 + 500));
  try {
    hear!.opened();
  } finally {
    setSystemTime();
  }
  const tail = sent.findLast((msg) => msg.type === "get" && String(msg.query).startsWith(one.read.query))!;
  const words = new URLSearchParams(String(tail.query));
  expect(words.get("from")).toBe(String(OPEN + 120));
  expect(words.get("to")).toBe(String(OPEN + 3601));
  one.push(tail.id, slices([OPEN + 120, 3, false], [OPEN + 180, 4, false]));
  expect(one.column("ts_utc")).toEqual([OPEN, OPEN + 60, OPEN + 120, OPEN + 180]);
  expect(one.column("v")).toEqual([0, 1, 3, 4]);
  expect(one.shown().read!.to).toBe(Number(words.get("to")) * 1000);
  one.stop();
});

test("an append or a rewrite of the last row writes the held buffers in place and keeps the epoch; an earlier row or a new column bumps it", () => {
  const one = held("H3", CELLS);
  one.answer(slices([OPEN, 0, false], [OPEN + 60, 1, false]));
  const first = one.shown();
  expect(first.read).toEqual({ from: OPEN * 1000, to: (OPEN + 900) * 1000 });
  one.stream(slices([OPEN + 120, 2, true]));
  one.stream(slices([OPEN + 120, 3, false]));
  const next = one.shown();
  expect(next.epoch).toBe(first.epoch);
  expect(next.columns!.length).toBe(3);
  const buffer = (data: typeof first) => (data.columns as unknown as Record<string, Float64Array>).v!.buffer;
  expect(buffer(next)).toBe(buffer(first));
  expect(one.column("v")).toEqual([0, 1, 3]);
  one.stream(tableToIPC(tableFromArrays({ ts_utc: Float64Array.of(OPEN + 180), v: Float64Array.of(4), w: Float64Array.of(9) })));
  expect(one.shown().epoch).toBeGreaterThan(next.epoch);
  const widened = one.shown().epoch;
  const earlier = watchLayer(one.read, { from: OPEN - 300, to: OPEN + 900 }, CELLS);
  const got = sent.findLast((msg) => msg.type === "get" && new URLSearchParams(String(msg.query)).get("from") === String(OPEN - 300))!;
  one.push(got.id, slices([OPEN - 60, -1, false]));
  expect(one.shown().epoch).toBeGreaterThan(widened);
  expect(one.column("ts_utc")).toEqual([OPEN - 60, OPEN, OPEN + 60, OPEN + 120, OPEN + 180]);
  expect(one.shown().read).toEqual({ from: (OPEN - 300) * 1000, to: (OPEN + 900) * 1000 });
  earlier();
  one.stop();
});

test("a layer asks the smallest step at or over a pixel and 3/4000 of the view, over the widened view on its grid, and asks again only when the step changes, the view leaves the span or 8,000 rows are held", () => {
  const bounds = { from: OPEN - 3 * DAY, to: OPEN + DAY };
  const view = (from: number, to: number) => ({ x0: ms(from), x1: ms(to), y0: 100, y1: 200 });
  const px = (from: number, to: number) => ({ msPerPx: ms(to - from) / 1000, pricePerPx: 0.1 });
  const hour = windowAsk(null, view(OPEN, OPEN + 3600), px(OPEN, OPEN + 3600), bounds, 0);
  expect(hour).toEqual({ every: 5, from: OPEN - 3600, to: OPEN + 7200 });
  expect(windowAsk(hour, view(OPEN + 1800, OPEN + 5400), px(OPEN, OPEN + 3600), bounds, 4000)).toBe(hour);
  expect(windowAsk(hour, view(OPEN + 1800, OPEN + 5400), px(OPEN, OPEN + 3600), bounds, 8001)).toEqual({ every: 5, from: OPEN - 1800, to: OPEN + 9000 });
  expect(windowAsk(hour, view(OPEN + 4000, OPEN + 7600), px(OPEN, OPEN + 3600), bounds, 0)).toEqual({ every: 5, from: OPEN + 400, to: OPEN + 11200 });
  // A step's grid: 3/4000 of 23 hours is 62.1 s a column under 82.8 s a pixel, so 120 s.
  const day = windowAsk(hour, view(OPEN - 23 * 3600, OPEN), px(OPEN - 23 * 3600, OPEN), bounds, 0);
  expect(day.every).toBe(120);
  expect([day.from % 120, day.to! % 120]).toEqual([0, 0]);
  expect(windowAsk(null, view(OPEN, OPEN + 60), px(OPEN, OPEN + 60), bounds, 0).every).toBe(1);
  // Clipped at the first bar; reaching now, open-ended.
  expect(windowAsk(null, view(bounds.from, bounds.from + 3600), px(OPEN, OPEN + 3600), bounds, 0).from).toBe(bounds.from);
  expect(windowAsk(null, view(bounds.to - 1800, bounds.to + 1800), px(OPEN, OPEN + 3600), bounds, 0).to).toBeNull();
});

test("a windowed ask never spans over 10,000 slices: a 500-day view at hour steps asks its last 10,000 ending at the view's right edge", () => {
  const bounds = { from: OPEN - 600 * DAY, to: OPEN + DAY };
  const [x0, x1] = [OPEN - 500 * DAY, OPEN];
  const ask = windowAsk(null, { x0: ms(x0), x1: ms(x1), y0: 100, y1: 200 }, { msPerPx: ms(x1 - x0) / 1000, pricePerPx: 0.1 }, bounds, 0);
  expect(ask.every).toBe(3600);
  const top = ask.to ?? bounds.to;
  expect(Math.ceil(top / 3600) - ask.from / 3600).toBeLessThanOrEqual(10_000);
  expect(ask.from % 3600).toBe(0);
  expect(top).toBeGreaterThanOrEqual(x1);
  // Under the cap the first bar still bounds it.
  expect(windowAsk(null, { x0: ms(bounds.from), x1: ms(bounds.from + 3600), y0: 100, y1: 200 }, { msPerPx: 3600, pricePerPx: 0.1 }, bounds, 0).from).toBe(bounds.from);
});

test("a layer reads its window with every, drops rows at or past its end, holds the row before its start, and keeps drawing the last read until the next answers", async () => {
  const read = { product: "taji-heat.depth", query: "symbols=W1" };
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const lod = { msPerPx: 3600, pricePerPx: 0.1 };
  const w: Windowed = { drawn: null, want: null, fine: null };
  const at = (from: number) => windowed(w, read, CELLS, { x0: ms(from), x1: ms(from + 3600), y0: 100, y1: 200 }, lod, bounds);
  const asked = () => sent.findLast((msg) => msg.type === "get" && msg.product === read.product)!;
  expect(at(OPEN)).toBeNull();
  const first = asked();
  expect(Object.fromEntries(new URLSearchParams(String(first.query)))).toEqual({ symbols: "W1", every: "5", from: String(OPEN - 3600), to: String(OPEN + 7200) });
  const stream = sent.findLast((msg) => msg.type === "stream" && msg.product === read.product)!;
  expect([stream.symbols, stream.every]).toEqual([["W1"], "5"]);
  hear!.frame({ type: "rows", id: first.id, seq: 1 } as unknown as Frame, slices([OPEN - 3605, 9, false], [OPEN, 1, false], [OPEN + 7200, 9, true]));
  const drawn = at(OPEN)!;
  expect([...(layerData(drawn).columns as unknown as Record<string, Float64Array>).v!]).toEqual([9, 1]);
  expect(layerData(drawn).read).toEqual({ from: ms(OPEN - 3600), to: ms(OPEN + 7200) });
  // Panned past the span: the new window is asked, the old drawn until it answers.
  expect(at(OPEN + 7200)).toBe(drawn);
  const second = asked();
  expect(second.id).not.toBe(first.id);
  expect(at(OPEN + 7200)).toBe(drawn);
  hear!.frame({ type: "rows", id: second.id, seq: 1 } as unknown as Frame, slices([OPEN + 7200, 2, false]));
  const next = at(OPEN + 7200)!;
  expect(next.window).toEqual({ from: OPEN + 3600, to: OPEN + 14400 });
  await Promise.resolve();
  expect(sent.at(-1)).toEqual({ type: "unsubscribe", id: stream.id });
  expect(layerData(drawn).columns).toBeNull();
  unwindowed(w);
});

const FINE: Kind = { ...CELLS, span: { min: 100, default: 1000 } };
const fineRows = (...rows: [number, number][]) => tableToIPC(tableFromArrays({ ts_utc: Float64Array.from(rows, ([t]) => Math.floor(t / 1000)), ts_ms: Float64Array.from(rows, ([t]) => t), v: Float64Array.from(rows, ([, v]) => v) }));

test("a 60 s view of a product with span_ms asks span_ms=100&every=0.1 beside the 1 s read, draws the 1 s tier until the fine one's first row is at or before the left edge, then the fine one", () => {
  const read = { product: "taji-heat.fine", query: "symbols=W1" };
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const lod = { msPerPx: 60, pricePerPx: 0.1 };
  const w: Windowed = { drawn: null, want: null, fine: null };
  const at = (from: number) => windowed(w, read, FINE, { x0: ms(from), x1: ms(from + 60), y0: 100, y1: 200 }, lod, bounds);
  const gets = () => sent.filter((msg) => msg.type === "get" && msg.product === read.product);
  const query = (msg: Record<string, unknown>) => Object.fromEntries(new URLSearchParams(String(msg.query)));
  expect(at(OPEN)).toBeNull();
  const [coarse, fine] = gets();
  expect([query(coarse!).every, "span_ms" in query(coarse!)]).toEqual(["1", false]);
  expect([query(fine!).every, query(fine!).span_ms]).toEqual(["0.1", "100"]);
  expect([Number(query(fine!).from) % 1, Number(query(fine!).to) % 1]).toEqual([0, 0]);
  hear!.frame({ type: "rows", id: coarse!.id, seq: 1 } as unknown as Frame, slices([OPEN, 1, false]));
  const tier = at(OPEN)!;
  expect(query({ query: tier.query }).every).toBe("1");
  // The fine read starts 3 s into the view: not drawn yet.
  hear!.frame({ type: "rows", id: fine!.id, seq: 1 } as unknown as Frame, fineRows([ms(OPEN + 3), 2], [ms(OPEN + 3) + 100, 3]));
  expect(at(OPEN)).toBe(tier);
  // The view's left edge moves inside it: the fine one is drawn.
  const drawn = at(OPEN + 4)!;
  expect(query({ query: drawn.query })).toMatchObject({ every: "0.1", span_ms: "100" });
  expect(gets()).toHaveLength(2);
  unwindowed(w);
});

test("the fine step is the smallest of 0.1, 0.2 and 0.5 s at or over the step the view needs; a step of 1 s or over drops the fine read", async () => {
  const read = { product: "taji-heat.fine2", query: "symbols=W2" };
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const w: Windowed = { drawn: null, want: null, fine: null };
  const fineAsk = () => sent.findLast((msg) => msg.type === "get" && msg.product === read.product && String(msg.query).includes("span_ms"));
  const at = (len: number, msPerPx: number) => windowed(w, read, FINE, { x0: ms(OPEN), x1: ms(OPEN + len), y0: 100, y1: 200 }, { msPerPx, pricePerPx: 0.1 }, bounds);
  at(60, 150);
  expect(new URLSearchParams(String(fineAsk()!.query)).get("every")).toBe("0.2");
  at(60, 400);
  expect(new URLSearchParams(String(fineAsk()!.query)).get("every")).toBe("0.5");
  const fine = w.fine!;
  at(60, 700);
  expect(w.fine).toBeNull();
  await Promise.resolve();
  expect(sent.some((msg) => msg.type === "unsubscribe")).toBe(true);
  expect(fine.read.query).toContain("span_ms=100");
  unwindowed(w);
});

test("a product without a span_ms word never asks under 1 s", () => {
  const read = { product: "taji-heat.plain", query: "symbols=W3" };
  const w: Windowed = { drawn: null, want: null, fine: null };
  windowed(w, read, CELLS, { x0: ms(OPEN), x1: ms(OPEN + 60), y0: 100, y1: 200 }, { msPerPx: 60, pricePerPx: 0.1 }, { from: OPEN - DAY, to: OPEN + DAY });
  const asks = sent.filter((msg) => msg.type === "get" && msg.product === read.product).map((msg) => Object.fromEntries(new URLSearchParams(String(msg.query))));
  expect(asks.map((ask) => [ask.every, "span_ms" in ask])).toEqual([["1", false]]);
  expect(w.fine).toBeNull();
  unwindowed(w);
});

test("spanOf reads an int span_ms word's min and default, nothing else", () => {
  expect(spanOf([{ name: "band", type: "int", default: 200, min: 1 }, { name: "span_ms", type: "int", default: 1000, min: 100 }])).toEqual({ min: 100, default: 1000 });
  expect(spanOf([{ name: "span_ms", type: "string", default: "x" }])).toBeUndefined();
  expect(spanOf([{ name: "span_ms", type: "int", default: 1000 }])).toBeUndefined();
  expect(spanOf(undefined)).toBeUndefined();
});

test("a main layer reads on the chart's bars: timeframe and session in place of every, the bar's seconds its step at any zoom, a new session a new read; off intraday it has no bars", () => {
  expect(barsOf("5m", "regular")).toEqual({ timeframe: "5m", seconds: 300, session: "regular" });
  expect(barsOf("45m", null)?.seconds).toBe(2700);
  expect(barsOf("15s", "regular")).toEqual({ timeframe: "15s", seconds: 15, session: "regular" });
  expect(barsOf("4h", null)?.seconds).toBe(14_400);
  for (const tf of ["D", "W", "M", "3D", ""]) expect(barsOf(tf, null)).toBeNull();
  const read = { product: "taji-orderflow.footprint", query: "symbols=future:F1" };
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const view = { x0: ms(OPEN), x1: ms(OPEN + 3600), y0: 100, y1: 200 };
  const w: Windowed = { drawn: null, want: null, fine: null };
  const asked = () => Object.fromEntries(new URLSearchParams(String(sent.findLast((msg) => msg.type === "get" && msg.product === read.product)!.query)));
  // A pixel of 1 s would ask every=1; the bars hold the step at 5m.
  expect(windowed(w, read, CELLS, view, { msPerPx: 1000, pricePerPx: 0.1 }, bounds, barsOf("5m", "regular")!)).toBeNull();
  const first = asked();
  expect(first).toEqual({ symbols: "future:F1", timeframe: "5m", session: "regular", from: String(OPEN - 3600), to: String(OPEN + 7200) });
  const stream = sent.findLast((msg) => msg.type === "stream" && msg.product === read.product)!;
  expect([stream.timeframe, stream.session, stream.every]).toEqual(["5m", "regular", undefined]);
  windowed(w, read, CELLS, view, { msPerPx: 1000, pricePerPx: 0.1 }, bounds, barsOf("5m", "extended")!);
  expect(asked().session).toBe("extended");
  windowed(w, read, CELLS, view, { msPerPx: 1000, pricePerPx: 0.1 }, bounds, barsOf("1h", null)!);
  const hour = asked();
  expect([hour.timeframe, "session" in hour, Number(hour.from) % 3600]).toEqual(["1h", false, 0]);
  unwindowed(w);
});

const gets = (product: string) => sent.filter((msg) => msg.type === "get" && msg.product === product).map((msg) => Object.fromEntries(new URLSearchParams(String(msg.query))));
const streamsOf = (product: string) => sent.filter((msg) => msg.type === "stream" && msg.product === product);

test("a builder with no ask reads as the binding says", () => {
  const read = { product: "taji-heat.unshaped", query: "symbols=W1&row=2" };
  const lod = { msPerPx: 3600, pricePerPx: 0.1 };
  expect(shapedBy({ build: () => ({}) }, {}, lod, read)).toBeUndefined();
  expect(shapedBy(undefined, {}, lod, read)).toBeUndefined();
  const w: Windowed = { drawn: null, want: null, fine: null };
  windowed(w, read, CELLS, { x0: ms(OPEN), x1: ms(OPEN + 3600), y0: 100, y1: 200 }, lod, { from: OPEN - DAY, to: OPEN + DAY }, undefined, shapedBy({ build: () => ({}) }, {}, lod, read));
  expect(gets(read.product)).toEqual([{ symbols: "W1", row: "2", every: "5", from: String(OPEN - 3600), to: String(OPEN + 7200) }]);
  unwindowed(w);
});

test("a builder's word replaces the binding's, and a changed word keeps the last read drawn until the new one answers", () => {
  const read = { product: "taji-orderflow.worded", query: "symbols=F1&row=1&imbalance=3" };
  const view = { x0: ms(OPEN), x1: ms(OPEN + 3600), y0: 100, y1: 200 };
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const builder: Builder = { build: () => ({}), ask: ({ style, words }) => ({ words: { row: String(Number(words.row) + Number(style.extra)) } }) };
  const w: Windowed = { drawn: null, want: null, fine: null };
  const at = (extra: number) => windowed(w, read, CELLS, view, { msPerPx: 3600, pricePerPx: 0.1 }, bounds, undefined, shapedBy(builder, { extra }, { msPerPx: 3600, pricePerPx: 0.1 }, read));
  at(3);
  const first = sent.findLast((msg) => msg.type === "get" && msg.product === read.product)!;
  expect(gets(read.product).at(-1)).toMatchObject({ symbols: "F1", row: "4", imbalance: "3", every: "5" });
  expect(streamsOf(read.product).at(-1)).toMatchObject({ symbols: ["F1"], row: "4", imbalance: "3" });
  hear!.frame({ type: "rows", id: first.id, seq: 1 } as unknown as Frame, slices([OPEN, 1, false]));
  const drawn = at(3)!;
  expect(new URLSearchParams(drawn.query).get("row")).toBe("4");
  expect(at(5)).toBe(drawn);
  expect(gets(read.product).at(-1)!.row).toBe("6");
  unwindowed(w);
});

test("a session grid asks grid=session with the chart's session from a day before the view's right edge, both on the hour, streamed; to the right edge where the view ends before now", () => {
  const read = { product: "taji-orderflow.session", query: "symbols=F1" };
  const view = { x0: ms(OPEN), x1: ms(OPEN + 3600), y0: 100, y1: 200 };
  const lod = { msPerPx: 3600, pricePerPx: 0.1 };
  const w: Windowed = { drawn: null, want: null, fine: null };
  windowed(w, read, CELLS, view, lod, { from: OPEN - DAY, to: OPEN + DAY }, undefined, { grid: "session" }, "regular");
  expect(gets(read.product).at(-1)).toEqual({ symbols: "F1", grid: "session", session: "regular", from: String(OPEN + 5400 - DAY), to: String(OPEN + 5400) });
  expect(streamsOf(read.product).at(-1)).toMatchObject({ grid: "session", session: "regular" });
  expect("every" in streamsOf(read.product).at(-1)!).toBe(false);
  // A pan inside the hour asks nothing new.
  const asked = gets(read.product).length;
  windowed(w, read, CELLS, { ...view, x0: ms(OPEN + 600), x1: ms(OPEN + 4200) }, lod, { from: OPEN - DAY, to: OPEN + DAY }, undefined, { grid: "session" }, "regular");
  expect(gets(read.product)).toHaveLength(asked);
  // Another session is another read: the held one is dropped, never drawn.
  const first = sent.findLast((msg) => msg.type === "get" && msg.product === read.product)!;
  hear!.frame({ type: "rows", id: first.id, seq: 1 } as unknown as Frame, slices([OPEN, 1, false]));
  expect(windowed(w, read, CELLS, view, lod, { from: OPEN - DAY, to: OPEN + DAY }, undefined, { grid: "session" }, "regular")).not.toBeNull();
  expect(windowed(w, read, CELLS, view, lod, { from: OPEN - DAY, to: OPEN + DAY }, undefined, { grid: "session" }, "extended")).toBeNull();
  expect(gets(read.product).at(-1)!.session).toBe("extended");
  unwindowed(w);
  // The view reaching now, no session word (the kernel's default): streamed to no end, from a day before now on the hour.
  windowed(w, read, CELLS, view, lod, { from: OPEN - DAY, to: OPEN + 600 }, undefined, { grid: "session" }, null);
  expect(gets(read.product).at(-1)).toEqual({ symbols: "F1", grid: "session", from: String(OPEN - 1800 - DAY), to: String(OPEN + 600) });
  expect(w.want!.read.window).toEqual({ from: OPEN - 1800 - DAY, to: null });
  expect(w.want!.read.refresh).toBeUndefined();
  unwindowed(w);
});

test("a range read's edges snap to a twentieth of the view's width: a pan inside it asks nothing new", () => {
  const read = { product: "taji-orderflow.snapped", query: "symbols=F1" };
  const lod = { msPerPx: 3600, pricePerPx: 0.1 };
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const w: Windowed = { drawn: null, want: null, fine: null };
  const at = (x0: number) => windowed(w, read, CELLS, { x0: ms(x0), x1: ms(x0 + 3600), y0: 100, y1: 200 }, lod, bounds, undefined, { grid: "range" });
  at(OPEN + 10);
  expect(gets(read.product)).toEqual([{ symbols: "F1", grid: "range", from: String(OPEN), to: String(OPEN + 3780) }]);
  at(OPEN + 170);
  expect(gets(read.product)).toHaveLength(1);
  at(OPEN + 190);
  expect(gets(read.product).at(-1)).toMatchObject({ from: String(OPEN + 180), to: String(OPEN + 3960) });
  unwindowed(w);
});

test("a range read asks grid=range over the view on a twentieth of its width, is never streamed, and is re-read each step while it reaches now, once otherwise", async () => {
  const read = { product: "taji-orderflow.range", query: "symbols=F1" };
  const lod = { msPerPx: 3600, pricePerPx: 0.1 };
  const w: Windowed = { drawn: null, want: null, fine: null };
  jest.useFakeTimers();
  try {
    const now = OPEN + 3000;
    jest.setSystemTime(new Date(ms(now)));
    windowed(w, read, CELLS, { x0: ms(OPEN + 2), x1: ms(OPEN + 3600), y0: 100, y1: 200 }, lod, { from: OPEN - DAY, to: now + 1 }, undefined, { grid: "range" });
    expect(w.want!.read).toMatchObject({ window: { from: OPEN, to: null }, refresh: 5 });
    expect(gets(read.product)).toEqual([{ symbols: "F1", grid: "range", from: String(OPEN), to: String(now + 1) }]);
    const first = sent.findLast((msg) => msg.type === "get" && msg.product === read.product)!;
    hear!.frame({ type: "rows", id: first.id, seq: 1 } as unknown as Frame, slices([OPEN, 1, true]));
    hear!.opened();
    expect(streamsOf(read.product)).toEqual([]);
    jest.advanceTimersByTime(5_000);
    expect(gets(read.product).at(-1)).toEqual({ symbols: "F1", grid: "range", from: String(OPEN), to: String(now + 6) });
    jest.advanceTimersByTime(5_000);
    expect(gets(read.product)).toHaveLength(3);
    // Panned back off now: read once to the view's right edge.
    windowed(w, read, CELLS, { x0: ms(OPEN - 7200), x1: ms(OPEN - 3602), y0: 100, y1: 200 }, lod, { from: OPEN - DAY, to: now + 1 }, undefined, { grid: "range" });
    expect(w.want!.read.refresh).toBeNull();
    expect(gets(read.product).at(-1)).toEqual({ symbols: "F1", grid: "range", from: String(OPEN - 7200), to: String(OPEN - 3600) });
    unwindowed(w);
    await Promise.resolve();
    const asked = gets(read.product).length;
    jest.advanceTimersByTime(60_000);
    expect(gets(read.product)).toHaveLength(asked);
    expect(streamsOf(read.product)).toEqual([]);
  } finally {
    jest.useRealTimers();
  }
});

test("a layer whose read changes at an unchanged view (a symbol switch, a word) asks the new read and never draws the old one", () => {
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const lod = { msPerPx: 3600, pricePerPx: 0.1 };
  const view = { x0: ms(OPEN), x1: ms(OPEN + 3600), y0: 100, y1: 200 };
  for (const [a, b] of [["symbols=S1", "symbols=S2"], ["symbols=S3&lens=gamma", "symbols=S3&lens=vanna"]] as const) {
    const w: Windowed = { drawn: null, want: null, fine: null };
    const read = (query: string) => ({ product: "taji-switch.levels", query });
    windowed(w, read(a), CELLS, view, lod, bounds);
    const first = sent.findLast((msg) => msg.type === "get" && String(msg.query).startsWith(`${a}&`))!;
    hear!.frame({ type: "rows", id: first.id, seq: 1 } as unknown as Frame, slices([OPEN, 1, false]));
    expect(windowed(w, read(a), CELLS, view, lod, bounds)?.query).toStartWith(`${a}&`);
    expect(windowed(w, read(b), CELLS, view, lod, bounds)).toBeNull();
    const second = sent.findLast((msg) => msg.type === "get" && String(msg.query).startsWith(`${b}&`))!;
    hear!.frame({ type: "rows", id: second.id, seq: 1 } as unknown as Frame, slices([OPEN, 2, false]));
    expect(windowed(w, read(b), CELLS, view, lod, bounds)?.query).toStartWith(`${b}&`);
    unwindowed(w);
  }
});

test("a values, profile and marks layer ask their window with every as a cells layer does, and hold the row before window.from the kernel seeds", () => {
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const lod = { msPerPx: 3600, pricePerPx: 0.1 };
  const view = { x0: ms(OPEN), x1: ms(OPEN + 3600), y0: 100, y1: 200 };
  for (const [shape, word] of [["values", "V1"], ["profile", "V2"], ["marks", "V3"]] as const) {
    const read = { product: "taji-orderflow.bbo", query: `symbols=${word}` };
    const w: Windowed = { drawn: null, want: null, fine: null };
    const kind: Kind = { shape, columns: ["ts_utc", "v"], streams: true };
    expect(windowed(w, read, kind, view, lod, bounds)).toBeNull();
    const ask = sent.findLast((msg) => msg.type === "get" && msg.product === read.product && String(msg.query).startsWith(`symbols=${word}`))!;
    expect(Object.fromEntries(new URLSearchParams(String(ask.query)))).toEqual({ symbols: word, every: "5", from: String(OPEN - 3600), to: String(OPEN + 7200) });
    hear!.frame({ type: "rows", id: ask.id, seq: 1 } as unknown as Frame, slices([OPEN - 3660, 1, false], [OPEN, 2, false], [OPEN + 7200, 9, true]));
    const drawn = windowed(w, read, kind, view, lod, bounds)!;
    expect([...(layerData(drawn).columns as unknown as Record<string, Float64Array>).v!]).toEqual([1, 2]);
    unwindowed(w);
  }
});

test("a still view at every=1 stays under the 8,000-row cap across a day of pushes", () => {
  const read = { product: "taji-heat.depth", query: "symbols=W2" };
  const w: Windowed = { drawn: null, want: null, fine: null };
  const view = { x0: ms(OPEN - 600), x1: ms(OPEN + 600), y0: 100, y1: 200 };
  const lod = { msPerPx: 1000, pricePerPx: 0.1 };
  let now = OPEN;
  const at = () => windowed(w, read, CELLS, view, lod, { from: OPEN - DAY, to: now + 1 });
  /** Answers each read asked since the last call with the rows of its span up to now. */
  let answered = sent.length;
  const answer = () => {
    for (const msg of sent.slice(answered)) {
      if (msg.type !== "get" || msg.product !== read.product) continue;
      const q = new URLSearchParams(String(msg.query));
      const [from, to] = [Number(q.get("from")), Math.min(Number(q.get("to")), now + 1)];
      hear!.frame({ type: "rows", id: msg.id, seq: 1 } as unknown as Frame, slices(...Array.from({ length: Math.max(0, to - from) }, (_, k): [number, number, boolean] => [from + k, 1, false])));
    }
    answered = sent.length;
  };
  at();
  answer();
  let most = 0;
  for (; now < OPEN + DAY; now += 100) {
    const stream = sent.findLast((msg) => msg.type === "stream" && msg.product === read.product)!;
    hear!.frame({ type: "rows", id: stream.id, seq: 1 } as unknown as Frame, slices(...Array.from({ length: 100 }, (_, k): [number, number, boolean] => [now + k, 1, false])));
    at();
    answer();
    at();
    most = Math.max(most, layerData((w.want ?? w.drawn)!.read).columns?.length ?? 0);
  }
  expect(most).toBeLessThanOrEqual(8_100);
  unwindowed(w);
});

test("an answered read of no rows sets its span and empty columns", () => {
  const one = held("H4", CELLS);
  one.answer(tableToIPC(tableFromArrays({ ts_utc: new Float64Array(0) })));
  expect(one.shown().columns!.length).toBe(0);
  expect(one.shown().read).toEqual({ from: OPEN * 1000, to: (OPEN + 900) * 1000 });
  one.stop();
});

/** A layer of a product whose `piece_s` is 300 read over `[from, to)` with `words`: each `get` it has sent, as `[from, to]`, and the one to answer. */
function pieced(symbol: string, words: string, from: number, to: number) {
  const read = { product: "taji-orderflow.delta", query: `symbols=${symbol}&${words}` };
  const stop = watchLayer(read, { from, to }, { ...CELLS, piece: 300 });
  const gets = () => sent.filter((msg) => msg.type === "get" && msg.product === read.product && String(msg.query).startsWith(`${read.query}&`));
  const spans = () => gets().map((msg) => { const q = new URLSearchParams(String(msg.query)); return [Number(q.get("from")), Number(q.get("to"))]; });
  const answer = (table: Uint8Array) => hear!.frame({ type: "rows", id: gets().at(-1)!.id, seq: 1 } as unknown as Frame, table);
  return { read, stop, spans, answer, shown: () => layerData(read) };
}

test("a layer whose product declares piece_s reads its span newest first in step-aligned pieces, the next only after the last answers, each drawn as it lands", () => {
  const one = pieced("P1", "every=120", OPEN, OPEN + 1800);
  expect(one.spans()).toEqual([[OPEN + 1440, OPEN + 1800]]);
  one.answer(slices([OPEN + 1680, 7, false]));
  expect(one.shown().columns!.length).toBe(1);
  expect(one.shown().read).toEqual({ from: (OPEN + 1440) * 1000, to: (OPEN + 1800) * 1000 });
  expect(one.spans()).toEqual([[OPEN + 1440, OPEN + 1800], [OPEN + 1080, OPEN + 1440]]);
  for (const t of [1200, 840, 480, 120]) one.answer(slices([OPEN + t, 1, false]));
  expect(one.spans().slice(2)).toEqual([[OPEN + 720, OPEN + 1080], [OPEN + 360, OPEN + 720], [OPEN, OPEN + 360]]);
  expect([...(one.shown().columns as unknown as { ts_utc: Float64Array }).ts_utc]).toEqual([120, 480, 840, 1200, 1680].map((t) => OPEN + t));
  expect(one.shown().read).toEqual({ from: OPEN * 1000, to: (OPEN + 1800) * 1000 });
  one.stop();
});

test("a product with span_ms is pieced by piece_s columns at the default span_ms: 36,000 s pieces at step 120 under a 1 s default", () => {
  const read = { product: "taji-orderflow.cols", query: "symbols=C1&every=120" };
  const stop = watchLayer(read, { from: 0, to: 72_000 }, { ...CELLS, span: { min: 100, default: 1000 }, piece: 300 });
  const asked = () => sent.filter((msg) => msg.type === "get" && msg.product === read.product).map((msg) => { const q = new URLSearchParams(String(msg.query)); return Number(q.get("to")) - Number(q.get("from")); });
  expect(asked()).toEqual([36_000]);
  stop();
});

test("a Kind that declares a float row word reads at the least price of 1, 2 or 5 × 10^k at or over two pixels; a Kind without it asks no row", () => {
  const view = { x0: ms(OPEN), x1: ms(OPEN + 60), y0: 100, y1: 200 };
  const bounds = { from: OPEN - DAY, to: OPEN + DAY };
  const asked = (symbol: string, kind: Kind, pricePerPx: number) => {
    const read = { product: "taji-orderflow.rows", query: `symbols=${symbol}` };
    const w: Windowed = { drawn: null, want: null, fine: null };
    windowed(w, read, kind, view, { msPerPx: 60, pricePerPx }, bounds);
    const query = new URLSearchParams(String(sent.findLast((msg) => msg.type === "get" && String(msg.query).includes(`symbols=${symbol}`))!.query));
    unwindowed(w);
    return query;
  };
  expect(asked("R1", { ...CELLS, row: true }, 1.3).get("row")).toBe("5");
  expect(asked("R2", { ...CELLS, row: true }, 0.004).get("row")).toBe("0.01");
  expect(asked("R3", { ...CELLS, row: true }, 0.5).get("row")).toBe("1");
  expect(asked("R4", CELLS, 1.3).has("row")).toBe(false);
  const fine = { ...CELLS, row: true, span: { min: 100, default: 1000 } };
  const read = { product: "taji-orderflow.rows", query: "symbols=R5" };
  const w: Windowed = { drawn: null, want: null, fine: null };
  windowed(w, read, fine, view, { msPerPx: 60, pricePerPx: 1.3 }, bounds);
  expect(w.fine!.read.query).toContain("&row=5");
  unwindowed(w);
});

test("rowOf is true for a float row word only", () => {
  expect(rowOf([{ name: "row", type: "float", default: 0, min: 0 }])).toBe(true);
  expect(rowOf([{ name: "row", type: "int", default: 0 }])).toBe(false);
  expect(rowOf(undefined)).toBe(false);
});

test("a pieced layer folded onto bars steps by the bar; a refused piece ends the walk", () => {
  const one = pieced("P2", "timeframe=1m", OPEN + 30, OPEN + 900);
  expect(one.spans()).toEqual([[OPEN + 600, OPEN + 900]]);
  one.answer(slices([OPEN + 600, 1, false]));
  expect(one.spans().at(-1)).toEqual([OPEN + 300, OPEN + 600]);
  hear!.frame({ type: "error", id: sent.findLast((msg) => msg.type === "get" && msg.product === one.read.product)!.id, status: 503 } as unknown as Frame, null);
  expect(one.spans().length).toBe(2);
  expect(one.shown().refused).toBe("refused");
  one.stop();
});

test("a pieced layer's reopen asks its piece in flight again and reads its tail whole", () => {
  const one = pieced("P3", "every=60", OPEN, OPEN + 900);
  one.answer(slices([OPEN + 840, 1, false]));
  setSystemTime(new Date((OPEN + 3600) * 1000 + 500));
  try {
    hear!.opened();
  } finally {
    setSystemTime();
  }
  expect(one.spans().slice(1)).toEqual([[OPEN + 300, OPEN + 600], [OPEN + 300, OPEN + 600], [OPEN + 840, OPEN + 3601]]);
  one.stop();
});

test("marks streamed after a read append without a compare, and a reopen read adds only the events past the newest held", () => {
  const one = held("H5", MARKS);
  one.answer(prints(OPEN + 10, 5, 5));
  const epoch = one.shown().epoch;
  one.stream(prints(OPEN + 10, 5, 5));
  expect(one.shown().columns!.length).toBe(4);
  expect(one.shown().epoch).toBe(epoch);
  hear!.opened();
  const tail = sent.findLast((msg) => msg.type === "get" && String(msg.query).startsWith(one.read.query))!;
  expect(new URLSearchParams(String(tail.query)).get("from")).toBe(String(OPEN + 10));
  one.push(tail.id, tableToIPC(tableFromArrays({ ts_utc: Float64Array.of(OPEN + 10, OPEN + 20), ts_ms: Float64Array.of((OPEN + 10) * 1000, (OPEN + 20) * 1000), price: Float64Array.of(5, 6) })));
  expect(one.column("price")).toEqual([5, 5, 5, 5, 6]);
  expect(one.shown().epoch).toBe(epoch);
  one.stop();
});

/** `marks` events at `[ms past OPEN, price]`. */
const events = (...rows: [number, number][]) => tableToIPC(tableFromArrays({ ts_utc: Float64Array.from(rows, ([t]) => Math.floor(OPEN + t / 1000)), ts_ms: Float64Array.from(rows, ([t]) => OPEN * 1000 + t), price: Float64Array.from(rows, ([, p]) => p) }));
/** A held `marks` layer whose socket reopens: its tail read's answer and its stream, in the order the caller gives. */
function reopened(symbol: string) {
  const one = held(symbol, MARKS);
  one.answer(events([10_000, 5]));
  hear!.opened();
  const tail = sent.findLast((msg) => msg.type === "get" && String(msg.query).startsWith(one.read.query))!;
  return { ...one, tail: (t: Uint8Array) => one.push(tail.id, t) };
}

test("a reopen's tail read keeps the outage's prints when a live print lands before it answers", () => {
  const one = reopened("R1");
  one.stream(events([13_000, 8]));
  one.tail(events([10_000, 5], [11_000, 6], [12_000, 7], [13_000, 8]));
  expect(one.column("price")).toEqual([5, 6, 7, 8]);
  one.stop();
});

test("a reopen's tail read answering first takes the outage's prints, and the stream's copy of one it read draws once", () => {
  const one = reopened("R2");
  one.tail(events([10_000, 5], [11_000, 6], [12_000, 7], [13_000, 8]));
  one.stream(events([13_000, 8]));
  one.stream(events([14_000, 9]));
  expect(one.column("price")).toEqual([5, 6, 7, 8, 9]);
  one.stop();
});

test("a print at the newest held instant's own ms, printed while the socket was closed, is read back by the reopen", () => {
  const one = reopened("R3");
  one.tail(events([10_000, 5], [10_000, 4]));
  expect(one.column("price")).toEqual([5, 4]);
  one.stop();
});

test("a read over an earlier span replaces the history it covers: the rows outside it stay", () => {
  const read = { product: "taji-tape.prints", query: "symbols=E" };
  const rowsAt = (...events: [number, number][]) => tableToIPC(tableFromArrays({ ts_utc: Float64Array.from(events, ([t]) => t), ts_ms: Float64Array.from(events, ([t]) => t * 1000), price: Float64Array.from(events, ([, p]) => p) }));
  const answer = (span: { from: number; to: number }, table: Uint8Array) => {
    const stop = watchLayer(read, span, MARKS);
    const got = sent.findLast((msg) => msg.product === read.product && msg.type === "get" && new URLSearchParams(String(msg.query)).get("from") === String(span.from))!;
    hear!.frame({ type: "rows", id: got.id, seq: 1 } as unknown as Frame, table);
    return stop;
  };
  const first = answer({ from: OPEN + 100, to: OPEN + 700 }, rowsAt([OPEN + 150, 5], [OPEN + 150, 5], [OPEN + 500, 6]));
  const second = answer({ from: OPEN, to: OPEN + 300 }, rowsAt([OPEN + 150, 5]));
  const shown = layerData(read).columns as unknown as Record<string, Float64Array>;
  expect([...shown.price!]).toEqual([5, 6]);
  first();
  second();
});

test("a span with no bar between its ends is null even where its end is the next bar's start", () => {
  const gapped = [0, 60, 120, 600];
  expect(barSpan(gapped, 60, ms(180), ms(600))).toBeNull();
  expect(projected({ rects: rect(180, 600) }, { times: gapped, step: 60 }, (y) => -y)).toMatchObject({ dropped: 1 });
});

const raster = (x0: number, x1: number, w: number, h: number, row = new Uint32Array(w)) => ({ x0: ms(x0), x1: ms(x1), y0: 100, y1: 100 + h, w, h, value: new Float32Array(w * h), row });
const quadFields = (q: NonNullable<ReturnType<typeof projected>["quads"]>) => (["x0", "x1", "y0", "y1", "u0", "u1", "v0", "v1"] as const).map((f) => [...q[f]]);

test("a raster over two runs split by a gap gets a quad a strip of 32 texture rows in each run, its u spans the columns that fall in the run, y through space", () => {
  // One column a 100 s over [OPEN, OPEN + DAY + 900): the first run's 900 s and the second's are 9 columns each; the overnight is not drawn.
  const r = raster(OPEN, OPEN + DAY + 900, 873, 70);
  const out = project({ raster: r });
  expect(out.shapes.raster).toBe(r);
  expect(quadFields(out.quads!)).toEqual([
    [-0.5, -0.5, -0.5, 2.5, 2.5, 2.5],
    [2.5, 2.5, 2.5, 5.5, 5.5, 5.5],
    [-100, -132, -164, -100, -132, -164],
    [-132, -164, -170, -132, -164, -170],
    [0, 0, 0, 864, 864, 864],
    [9, 9, 9, 873, 873, 873],
    [0, 32, 64, 0, 32, 64],
    [32, 64, 70, 32, 64, 70],
  ]);
});

test("a raster inside one run is one quad a strip, u 0..w; a run it does not reach makes none", () => {
  const q = project({ raster: raster(OPEN + 150, OPEN + 750, 6, 40) }).quads!;
  expect([...q.x0]).toEqual([0, 0]);
  expect([...q.x1]).toEqual([2, 2]);
  expect([...q.u0]).toEqual([0, 0]);
  expect([...q.u1]).toEqual([6, 6]);
  expect([...q.v1]).toEqual([32, 40]);
  expect(project({ rects: rect(OPEN, OPEN + 60) }).quads).toBeUndefined();
});

test("a raster in a session gap draws no quad", () => {
  expect(project({ raster: raster(NIGHT, OPEN + DAY - 60, 4, 8) }).quads!.x0.length).toBe(0);
});

test("with no bars a raster's quads run over its own x0..x1", () => {
  const q = projected({ raster: raster(5, 9, 4, 33) }, null, (y) => -y).quads!;
  expect([...q.x0]).toEqual([5000, 5000]);
  expect([...q.x1]).toEqual([9000, 9000]);
  expect([...q.u0, ...q.u1]).toEqual([0, 0, 4, 4]);
  expect([...q.y0]).toEqual([-100, -132]);
  expect([...q.y1]).toEqual([-132, -133]);
});

test("pickAt: a circle wins over a rect under it and takes `slop` px beyond a small one; a raster cell gives its column's row and the cell's centre price", () => {
  const toPx = (x: number, y: number): [number, number] => [x, y];
  const circles = { x: Float64Array.of(50), y: Float64Array.of(50), rPx: Float32Array.of(2), rgba: Uint32Array.of(1), row: Uint32Array.of(3) };
  const rects = { x0: Float64Array.of(0), x1: Float64Array.of(100), y0: Float64Array.of(0), y1: Float64Array.of(100), rgba: Uint32Array.of(1), row: Uint32Array.of(9) };
  expect(pickAt([{ shapes: { circles, rects }, toPx }], 52, 50)).toEqual({ layer: 0, row: 3, y: 50 });
  expect(pickAt([{ shapes: { circles }, toPx }], 53.5, 50)).toEqual({ layer: 0, row: 3, y: 50 });
  expect(pickAt([{ shapes: { circles }, toPx }], 54.5, 50)).toBeNull();
  expect(pickAt([{ shapes: { circles, rects }, toPx }], 56, 50)).toEqual({ layer: 0, row: 9, y: 50 });

  // 4 columns over px 100..200, 5 texture rows over y 0..50 drawn upside down (y grows downwards on the screen).
  const row = Uint32Array.of(10, NO_ROW, 12, 13);
  const shapes = { raster: { x0: 0, x1: 4, y0: 0, y1: 50, w: 4, h: 5, value: new Float32Array(20), row } };
  const linear = (x: number, y: number): [number, number] => [100 + x * 25, 300 - y * 2];
  const placed = [{ shapes, toPx: linear, drawn: { quads: projected(shapes, null, (y) => y).quads!, toPx: linear } }];
  expect(pickAt(placed, 110, 295)).toEqual({ layer: 0, row: 10, y: 5 });
  // A column with no row draws nothing past the newest row or outside the read (0), so no hit; hatched (NOT_RECORDED), a hit on NO_ROW.
  expect(pickAt(placed, 130, 205)).toBeNull();
  for (let r = 0; r < 5; r++) shapes.raster.value[r * 4 + 1] = NOT_RECORDED;
  expect(pickAt(placed, 130, 205)).toEqual({ layer: 0, row: NO_ROW, y: 45 });
  // Out of its row's book: a hit on the row, said outside.
  shapes.raster.value[4 * 4 + 0] = OUT_OF_BOOK;
  expect(pickAt(placed, 110, 205)).toEqual({ layer: 0, row: 10, y: 45, outside: true });
  expect(pickAt(placed, 99, 250)).toBeNull();
  expect(pickAt(placed, 150, 301)).toBeNull();
});

test("pickAt over a raster answers the column drawn under the pointer, across an overnight gap and from before the first bar", () => {
  // Two sessions of 66 5m bars a day apart; a column a bar's 300 s over 2.6 days; a bar 10 px wide, a price 10 px tall.
  const first = OPEN + 3600;
  const bars = [0, 1].flatMap((d) => Array.from({ length: 66 }, (_, k) => first + d * DAY + k * 300));
  const w = Math.floor((2.6 * DAY) / 300);
  const cells = (x0: number) => ({ x0, x1: x0 + w * 300_000, y0: 0, y1: 10, w, h: 1, value: new Float32Array(w).fill(1), row: Uint32Array.from({ length: w }, (_, i) => i) });
  const pick = (raster: ReturnType<typeof cells>, px: number) =>
    pickAt([{ shapes: { raster }, toPx: (x, y) => [barIndex(bars, 300, x) * 10, 100 - y * 10], drawn: { quads: projected({ raster }, { times: bars, step: 300 }, (y) => y).quads!, toPx: (i, y) => [i * 10, 100 - y * 10] } }], px, 50);
  const missed: number[] = [];
  // A bar's slot is 10 px centred on its index: probe each slot's middle.
  for (let px = 0; px < 1320; px += 10) if (pick(cells(ms(first)), px)?.row !== (bars[px / 10]! - first) / 300) missed.push(px);
  expect(missed).toEqual([]);
  // The middle of day 2's seventh bar, under a raster starting 1,800 s before the first bar.
  expect(pick(cells(ms(first - 1800)), 720)?.row).toBe((DAY + 1800 + 1800) / 300);
});

/** A `taji.levels` layer of one row, a label and a one-bar line a column, the `solid` column's line 2px and gold, the rest 1px and grey. */
function levelsLayer(prices: Record<string, number>, solid: string, id = "w", name = "GEX levels"): Drawn {
  const columns = Object.keys(prices);
  const rows = { length: 1, ts_utc: Float64Array.of(OPEN), ...Object.fromEntries(columns.map((c) => [c, Float64Array.of(prices[c]!)])) } as unknown as Built["rows"];
  const at = (column: string) => ({ x: Float64Array.of(OPEN * 1000), y: Float64Array.of(prices[column]!), row: Uint32Array.of(0), column });
  const line = (column: string) => ({ x0: Float64Array.of(OPEN * 1000), x1: Float64Array.of(OPEN * 1000 + 1), y0: Float64Array.of(prices[column]!), y1: Float64Array.of(prices[column]!), rgba: Uint32Array.of(column === solid ? 0xffcc00ff : 0x808080ff), row: Uint32Array.of(0), widthPx: column === solid ? (2 as const) : (1 as const) });
  return {
    id, name, plugin: "taji-gex", model: null, band: null, dropped: 0, error: null,
    decl: { id: "taji-gex.walls", label: "GEX levels", product: "taji-gex.levels", renderer: "taji.levels", slot: "above" },
    cols: { units: Object.fromEntries(columns.map((c) => [c, "price"])), estimated: new Set<string>(), names: columns as readonly string[], shape: "values" },
    built: { rows, style: "", view: { x0: 0, x1: 1, y0: 0, y1: 1 }, lod: { msPerPx: 1, pricePerPx: 1 }, shapes: { labels: columns.map(at), segments: columns.map(line) } },
  } as Drawn;
}
const scales = { times, plotW: 800, edges: [0, 10_000] as [number, number], x: (i: number) => i * 10, y: (price: number) => price * 2, foot: (v: number) => 100 - v * 100, inPrice: () => true, price: (v: number) => v.toFixed(2) };
/** A label's width in px for the tests: 8 a character. */
const flat = () => 0;
const eight = (text: string) => text.length * 8;
const texts = (html: string) => [...html.matchAll(/>([^<]+)</g)].map((m) => m[1]);

test("a taji.levels box label (the fan's count) gets no price-axis tag", () => {
  const walls = levelsLayer({ call_wall: 100 }, "call_wall");
  const box = { x: Float64Array.of(OPEN * 1000 - 9), x1: Float64Array.of(OPEN * 1000), y: Float64Array.of(90), y1: Float64Array.of(95), row: Uint32Array.of(0), column: "call_wall" };
  walls.built!.shapes.labels!.push(box);
  expect(layerTags([walls], scales).map((t) => t.text)).toEqual(["CW 100.00"]);
});

test("levels at one price, a call wall, a magnet and a max pain at 100, draw one label and one axis tag, the names in the layer's order and the price once", () => {
  const walls = levelsLayer({ call_wall: 100, magnet: 100, max_pain: 100 }, "magnet");
  const label = renderToStaticMarkup(createElement(LayerLabels, { layers: [walls], s: scales, width: flat, pills: [], legend: null }));
  expect(texts(label)).toEqual(["Call wall · Magnet · Max pain 100.00"]);
  // The solid (emphasised) magnet's colour, not the first's.
  expect(label).toContain("color:#ffcc00ff");
  const tag = renderToStaticMarkup(createElement(LayerTags, { tags: layerTags([walls], scales) }));
  expect(texts(tag)).toEqual(["100.00"]);
  expect(tag).toContain("background:#ffcc00ff");
});

test("a level's axis tag spans the price axis from its border to its far edge, on either side", () => {
  // The axis's own label under it is wider than the tag's text: a tag sized to its text leaves that label's `.00` showing.
  const css = readFileSync(new URL("./chart.css", import.meta.url), "utf8");
  expect(css).toContain(".lasttag{position:absolute;left:1px;");
  expect(css).toMatch(/\n\.lasttag\.layer-tag\{[^}]*\bright:0[;}]/);
  const left = css.slice(css.indexOf('.chart[data-axis="left"]{'));
  expect(left).toContain(".lasttag,.hilo,.xtag.p{left:auto;right:1px;");
  expect(left.slice(0, left.indexOf("\n}"))).toMatch(/\.lasttag\.layer-tag\{left:0\}/);
});

test("mergedLabels groups equal prices in first-seen order, each keeping its first level", () => {
  const one = (column: string, price: number) => ({ column, price });
  const out = mergedLabels([one("a", 5), one("b", 6), one("c", 5), one("d", 5)]);
  expect(out.map((m) => [m.price, m.levels.map((l) => l.column), m.first.column])).toEqual([[5, ["a", "c", "d"], "a"], [6, ["b"], "b"]]);
  expect(mergedLabels([])).toEqual([]);
});

test("levels at one price across two taji.levels layers draw one label and one tag with a pip a level, in layer order", () => {
  const walls = levelsLayer({ call_wall: 100, flip: 98 }, "flip");
  const sameDay = levelsLayer({ call_wall: 100 }, "call_wall", "z", "GEX 0DTE");
  sameDay.built!.shapes.labels![0]!.name = "0DTE wall";
  const label = renderToStaticMarkup(createElement(LayerLabels, { layers: [walls, sameDay], s: scales, width: flat, pills: [], legend: null }));
  expect(texts(label)).toEqual(["Flip 98.00", "Call wall · 0DTE wall 100.00"]);
  const tags = layerTags([walls, sameDay], scales);
  expect(tags.map((t) => [t.text, t.levels])).toEqual([
    ["100.00", [{ words: "Call wall", layer: "GEX levels" }, { words: "0DTE wall", layer: "GEX 0DTE" }]],
    ["FL 98.00", [{ words: "Flip", layer: "GEX levels" }]],
  ]);
  const tag = renderToStaticMarkup(createElement(LayerTags, { tags }));
  expect([...tag.matchAll(/<i class="pips">(.*?)<\/i>/g)].map((m) => m[1]!.match(/<b><\/b>/g)!.length)).toEqual([2]);
  expect(texts(tag)).toEqual(["100.00", "FL 98.00"]);
});

test("a price two taji.levels layers share glows once, along the wider line's segments at that price; a price one layer holds does not", () => {
  const walls = levelsLayer({ call_wall: 100, flip: 98 }, "flip");
  const sameDay = levelsLayer({ call_wall: 100, put_wall: 98.5 }, "call_wall", "z", "GEX 0DTE");
  // The wider call wall's line held 100 earlier too, and stood at 99 between.
  const at = (...v: number[]) => Float64Array.from(v, (t) => OPEN * 1000 + t);
  Object.assign(sameDay.built!.shapes.segments![0]!, { x0: at(-2, -1, 0), x1: at(-1, 0, 1), y0: Float64Array.of(100, 99, 100), y1: Float64Array.of(100, 99, 100), rgba: new Uint32Array(3).fill(0xffcc00ff), row: Uint32Array.of(0, 0, 0) });
  const glows = levelGlows([walls, sameDay]);
  expect([...glows.keys()]).toEqual(["w"]);
  expect(glows.get("w")!.map((set) => ({ width: set.widthPx, x0: [...set.x0], x1: [...set.x1], y0: [...set.y0], y1: [...set.y1], rgba: [...set.rgba] }))).toEqual([
    { width: 2, x0: [...at(-2, 0)], x1: [...at(-1, 1)], y0: [100, 100], y1: [100, 100], rgba: [0xffcc00ff, 0xffcc00ff] },
  ]);
  expect(levelGlows([walls, levelsLayer({ put_wall: 101 }, "put_wall", "z")]).size).toBe(0);
});

test("levels at different prices stay separate labels and tags, those that crowd spread apart", () => {
  const walls = levelsLayer({ call_wall: 100, magnet: 100, put_wall: 101 }, "put_wall");
  const label = renderToStaticMarkup(createElement(LayerLabels, { layers: [walls], s: scales, width: flat, pills: [], legend: null }));
  expect(texts(label)).toEqual(["Call wall · Magnet 100.00", "Put wall 101.00"]);
  expect([...label.matchAll(/top:(\d+)px/g)].map((m) => Number(m[1]))).toEqual([200, 218]);
  expect(texts(renderToStaticMarkup(createElement(LayerTags, { tags: layerTags([walls], scales) })))).toEqual(["100.00", "PW 101.00"]);
});

test("a layer draws its held rows under its stream: three read over the pane's span and one streamed are four in instant order", () => {
  const read = { product: "taji-gex.levels", query: "symbols=index%3A%24GEX&lens=gamma" };
  const stop = watchLayer(read, { from: OPEN, to: OPEN + 900 }, VALUES);
  const ask = sent.find((msg) => msg.product === read.product && msg.type === "stream")!;
  const got = sent.find((msg) => msg.product === read.product && msg.type === "get")!;
  expect(Object.fromEntries(new URLSearchParams(String(got.query)))).toEqual({ symbols: "index:$GEX", lens: "gamma", from: String(OPEN), to: String(OPEN + 900) });
  // The stream's row lands first; the held read answers after it, one row at the streamed instant, which the stream's keeps.
  const rows = (ts: number[], flip: number[]) => tableFromArrays({ ts_utc: Float64Array.from(ts), knowable_utc: Float64Array.from(ts, (t) => t + 1), flip: Float64Array.from(flip) });
  hear!.frame({ type: "rows", id: ask.id, seq: 1 } as unknown as Frame, tableToIPC(rows([OPEN + 600], [104])));
  hear!.frame({ type: "rows", id: got.id, seq: 1 } as unknown as Frame, tableToIPC(rows([OPEN + 300, OPEN, OPEN + 600, OPEN + 120], [102, 100, 99, 101])));
  const shown = layerData(read).columns as unknown as Record<string, Float64Array>;
  expect([...shown.ts_utc!]).toEqual([OPEN, OPEN + 120, OPEN + 300, OPEN + 600]);
  expect([...shown.flip!]).toEqual([100, 101, 102, 104]);
  stop();
});

test("a refused held read shows as a refused stream does", () => {
  const read = { product: "taji-gex.levels", query: "symbols=index%3A%24NONE" };
  const stop = watchLayer(read, { from: OPEN, to: OPEN + 900 }, VALUES);
  const got = sent.find((msg) => msg.type === "get" && String(msg.query).startsWith(read.query))!;
  hear!.frame({ type: "error", id: got.id, seq: 0, status: 404, error: { error: "not_found", reason: "taji-gex: no chain for $NONE" } } as unknown as Frame, null);
  expect(layerData(read).refused).toBe("taji-gex: no chain for $NONE");
  stop();
});

test("which layers get a shader: webgpu with meta.shader, loaded module, rects and not off; null otherwise", () => {
  const mod: ShaderModule = { wrapper: "fn layer_shade() -> vec4f { return vec4f(1.0); }", module: "fn shade(in: ShadeIn) -> vec4f { return in.base; }", row: ["price", "value"], style: ["opacity", "buckets"] };
  const rows = columnsOf([{ ts_utc: OPEN, price: [5950, 6000], value: [-2e9, 4e9] }], ["ts_utc"], ["price", "value"]);
  const rects = {
    x0: Float64Array.of(0.25, 0.5),
    x1: Float64Array.of(0.5, 1.0),
    y0: Float64Array.of(5925, 5975),
    y1: Float64Array.of(5975, 6025),
    rgba: Uint32Array.of(0xff0000ff, 0x00ff00ff),
    row: Uint32Array.of(0, 0),
    cell: Uint32Array.of(0, 1),
  };
  const style = { opacity: 0.75, buckets: true };
  expect(wantsShader("ui/profile.wgsl", null, "webgpu")).toBe(true);
  expect(wantsShader(undefined, null, "webgpu")).toBe(false);
  expect(wantsShader("ui/profile.wgsl", { why: "lost", detail: "" }, "webgpu")).toBe(false);
  expect(wantsShader("ui/profile.wgsl", null, "webgl2")).toBe(false);

  const got = layerShader("ui/profile.wgsl", null, mod, rects, rows, style, "webgpu");
  expect(got).not.toBeNull();
  expect(got!.module).toBe(mod);
  expect([...got!.attributes.r_price!]).toEqual([5950, 6000]);
  expect([...got!.attributes.r_value!]).toEqual([-2e9, 4e9]);
  expect([...got!.t]).toEqual([0.5, 1]);
  expect(got!.style).toEqual({ s_opacity: 0.75, s_buckets: 1 });

  expect(layerShader(undefined, null, mod, rects, rows, style, "webgpu")).toBeNull();
  expect(layerShader("ui/profile.wgsl", { why: "budget", detail: "3.4ms/2ms" }, mod, rects, rows, style, "webgpu")).toBeNull();
  expect(layerShader("ui/profile.wgsl", null, mod, rects, rows, style, "webgl2")).toBeNull();
  expect(layerShader("ui/profile.wgsl", null, null, rects, rows, style, "webgpu")).toBeNull();
  expect(layerShader("ui/profile.wgsl", null, mod, undefined, rows, style, "webgpu")).toBeNull();
});

test("a chart shades its first four shader layers in binding order; a fifth is off with its reason, and a removal promotes the next", () => {
  const ids = ["a", "b", "c", "d", "e", "f"];
  expect(SHADER_CAP).toBe(4);
  const over = overShaderCap(ids);
  expect([...over.keys()]).toEqual(["e", "f"]);
  expect(shaderOffText(over.get("e")!)).toBe("shader off: at most 4 shader layers a chart");
  expect(overShaderCap(ids.filter((id) => id !== "b")).size).toBe(1);
  expect([...overShaderCap(ids.filter((id) => id !== "b")).keys()]).toEqual(["f"]);
  expect(overShaderCap(ids.slice(0, 4)).size).toBe(0);
});

test("off reasons and their legend text: budget, invalid, lost, slow build and phone custom", () => {
  expect(shaderOffText({ why: "budget", detail: "3.4ms/2ms" })).toBe("shader off: over budget (3.4ms/2ms)");
  expect(shaderOffText({ why: "invalid", detail: "line 3: loops are not allowed" })).toBe("shader off: line 3: loops are not allowed");
  expect(shaderOffText({ why: "invalid", detail: "" })).toBe("shader off: invalid");
  expect(shaderOffText({ why: "lost", detail: "" })).toBe("shader off: device lost");

  // Three consecutive windows over BUDGET_MS produce a budget off and report each window's median.
  let j = fresh();
  let off = null;
  const medians: number[] = [];
  for (let i = 0; i < STRIKES * WINDOW; i++) {
    const step = judgeSample(j, BUDGET_MS + 1.5);
    j = step.next;
    if (step.median !== null) medians.push(step.median);
    if (step.off) off = step.off;
  }
  expect(medians).toEqual([3.5, 3.5, 3.5]);
  expect(off).toEqual({ why: "budget", detail: "3.5ms/2ms" });
  expect(shaderOffText(off!)).toBe("shader off: over budget (3.5ms/2ms)");

  expect(slowBuildText(72)).toBe("built in 72 ms; the cap is 50 ms");
  expect(customName("ui/curve.js")).toBe("curve");
  expect(customName("taji.profile")).toBeNull();
  expect(customName("ui/index.js")).toBeNull();
  expect(PHONE_CUSTOM_REASON).toBe("custom layers draw in Taji's window only");
  expect(layerError({ refused: "stream down", build: "boom", slow: slowBuildText(80), shaderOff: { why: "lost", detail: "" } })).toBe("stream down");
  expect(layerError({ refused: null, build: PHONE_CUSTOM_REASON, slow: slowBuildText(80), shaderOff: { why: "lost", detail: "" } })).toBe(PHONE_CUSTOM_REASON);
  expect(layerError({ refused: null, build: null, slow: slowBuildText(80), shaderOff: { why: "lost", detail: "" } })).toBe("built in 80 ms; the cap is 50 ms");
  expect(layerError({ refused: null, build: null, slow: null, shaderOff: { why: "lost", detail: "" } })).toBe("shader off: device lost");
  expect(layerError({ refused: null, build: null, slow: null, shaderOff: null })).toBeNull();
});

test("a shader on a layer that drew marks but no rects says so in the legend, never silently", () => {
  const circles = { x: Float64Array.of(1), y: Float64Array.of(1), rPx: Float32Array.of(4), rgba: Uint32Array.of(0), row: Uint32Array.of(0) };
  const rects = { x0: Float64Array.of(0), x1: Float64Array.of(1), y0: Float64Array.of(0), y1: Float64Array.of(1), rgba: Uint32Array.of(0), row: Uint32Array.of(0) };
  const off = shaderUnused("ui/glow.wgsl", { circles });
  expect(off && shaderOffText(off)).toBe("shader off: it recolours rects and this layer drew none");
  // Rects, even out of view, keep the shader; no shader or an empty build says nothing.
  expect(shaderUnused("ui/glow.wgsl", { rects, circles })).toBeNull();
  expect(shaderUnused(undefined, { circles })).toBeNull();
  expect(shaderUnused("ui/glow.wgsl", {})).toBeNull();
  expect(shaderUnused("ui/glow.wgsl", undefined)).toBeNull();
});

test("the 120-character cut trims, collapses lines and caps at 120 chars, including 422 shader responses cached per plugin version", async () => {
  expect(cutDetail("  line 3:\n  loops are not allowed  ")).toBe("line 3: loops are not allowed");
  const long = "line 3: " + "x".repeat(200);
  const cut = cutDetail(long);
  expect(cut.length).toBe(120);
  expect(cut).toBe(long.slice(0, 120));

  let calls = 0;
  const mod: ShaderModule = { wrapper: "fn layer_shade() -> vec4f { return vec4f(1.0); }", module: "fn shade(in: ShadeIn) -> vec4f { return in.base; }", row: ["value"], style: ["opacity"] };
  const fetcher = (async (input: RequestInfo | URL) => {
    calls++;
    const url = String(input);
    if (url.endsWith("/shader/bad")) return new Response(long, { status: 422, headers: { "content-type": "text/plain" } });
    return new Response(JSON.stringify(mod), { status: 200, headers: { "content-type": "application/json" } });
  }) as unknown as typeof fetch;

  const r1 = await loadShader("taji-test-cut", "0.1.0", "bad", fetcher);
  const r2 = await loadShader("taji-test-cut", "0.1.0", "bad", fetcher);
  expect(calls).toBe(1);
  expect(r1).toEqual({ ok: false, off: { why: "invalid", detail: long.slice(0, 120) } });
  expect(r2).toEqual(r1);

  const ok1 = await loadShader("taji-test-cut", "0.1.0", "good", fetcher);
  const ok2 = await loadShader("taji-test-cut", "0.1.0", "good", fetcher);
  const okV2 = await loadShader("taji-test-cut", "0.2.0", "good", fetcher);
  expect(calls).toBe(3);
  expect(ok1).toEqual({ ok: true, module: mod });
  expect(ok2).toEqual(ok1);
  expect(okV2).toEqual({ ok: true, module: mod });
});

test("tipLines reads the instance's cell where present and falls back to the nearest price otherwise; pickAt carries cell", () => {
  const price = (v: number) => v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const strikes = columnsOf([{ ts_utc: OPEN, price: ["5950", "6000", "6050"], value: [-2e9, 1e9, 3e9] }], ["ts_utc"], ["price", "value"]);
  const cols = { units: { price: "price" } as const, estimated: new Set(["value"]), names: ["ts_utc", "price", "value"], shape: "profile" as const };
  // y=5952 is nearest to 5950 (cell 0), but explicit cell 2 picks strike 6050.
  expect(tipLines(strikes, 0, 5952, cols, price, 2)).toEqual([
    { name: "Price", text: "6,050.00", est: false },
    { name: "Value", text: "3B", est: true },
  ]);
  // Without cell, falls back to nearest price (5950).
  expect(tipLines(strikes, 0, 5952, cols, price)).toEqual([
    { name: "Price", text: "5,950.00", est: false },
    { name: "Value", text: "−2B", est: true },
  ]);
  // Explicit cell also works for list columns with no `price` column.
  const buckets = columnsOf([{ ts_utc: OPEN, gamma: [10, 20, 30] }], ["ts_utc"], ["gamma"]);
  expect(tipLines(buckets, 0, 0, { units: {}, estimated: new Set(), names: ["ts_utc", "gamma"], shape: "profile" }, price, 1)).toEqual([{ name: "Gamma", text: "20", est: false }]);

  // pickAt carries `cell` from rects and segments when present, and omits it when absent.
  const hitRect = pickAt(
    [
      {
        shapes: {
          rects: {
            x0: Float64Array.of(0),
            x1: Float64Array.of(10),
            y0: Float64Array.of(100),
            y1: Float64Array.of(110),
            rgba: Uint32Array.of(0xffffffff),
            row: Uint32Array.of(0),
            cell: Uint32Array.of(2),
          },
        },
        toPx: (x, y) => [x, y],
      },
    ],
    5,
    105,
  );
  expect(hitRect).toEqual({ layer: 0, row: 0, y: 105, cell: 2 });

  const hitSeg = pickAt(
    [
      {
        shapes: {
          segments: [
            {
              x0: Float64Array.of(0),
              x1: Float64Array.of(10),
              y0: Float64Array.of(50),
              y1: Float64Array.of(50),
              rgba: Uint32Array.of(0xffffffff),
              row: Uint32Array.of(0),
              cell: Uint32Array.of(1),
              widthPx: 2 as const,
            },
          ],
        },
        toPx: (x, y) => [x, y],
      },
    ],
    5,
    50,
  );
  expect(hitSeg).toEqual({ layer: 0, row: 0, y: 50, cell: 1 });
});

test("only the circles inside the visible view count", () => {
  const circles = { x: Float64Array.of(10, 50, 100, 50), y: Float64Array.of(5, 5, 5, 99), rPx: new Float32Array(4), rgba: new Uint32Array(4), row: new Uint32Array(4) };
  expect(circlesIn(circles, { x0: 0, x1: 100, y0: 0, y1: 10 })).toBe(3);
  expect(circlesIn(circles, { x0: 200, x1: 300, y0: 0, y1: 10 })).toBe(0);
});

test("under 520px the legend strip keeps a layer's fault !, its one way to the reason it is off", () => {
  // The strip hides a row's title for its swatch; the ! lives in the title, so hiding the title whole hid it too.
  const css = readFileSync(new URL("./chart.css", import.meta.url), "utf8");
  const narrow = css.slice(css.indexOf("@container pane (max-width:520px){"));
  const block = narrow.slice(0, narrow.indexOf("\n}")).replace(/\/\*[\s\S]*?\*\//g, "");
  const hides = [...block.matchAll(/([^{}]+)\{[^}]*display:none[^}]*\}/g)].flatMap((m) => m[1].split(",").map((s) => s.trim()));
  expect(hides).not.toContain(".lg-ind .lg-t");
  expect(hides).toContain(".lg-ind .lg-t>:not(.lg-fault)");
});

test("a future layer's read runs past now, to the widened view's right edge and on the chart's bars; any other stops at now + 1 s", () => {
  const read = { product: "taji.paths", query: "symbols=W5&study=r1" };
  const decl = (future?: boolean) => ({ id: "taji.path_bands", label: "Bands", product: "taji.paths", renderer: "taji.levels", slot: "above" as const, streams: false, ...(future && { future }) });
  const now = (OPEN + 600) * 1000;
  expect(boundsOf(decl(), OPEN, now)).toEqual({ from: OPEN, to: OPEN + 601 });
  expect(boundsOf(decl(true), OPEN, now)).toEqual({ from: OPEN, to: Infinity });
  expect([onBars(decl()), onBars(decl(true)), onBars({ ...decl(), slot: "main" })]).toEqual([false, true, true]);
  expect([onBars({ ...decl(), slot: "foot", renderer: "ui/band.js", bars: true }), onBars({ ...decl(), slot: "foot", renderer: "taji.columns" })]).toEqual([true, false]);
  const view = { x0: ms(OPEN), x1: ms(OPEN + 1800), y0: 100, y1: 200 };
  const lod = { msPerPx: 1000, pricePerPx: 0.1 };
  const bars = barsOf("5m", "regular")!;
  const asked = (future: boolean) => {
    const w: Windowed = { drawn: null, want: null, fine: null };
    windowed(w, read, VALUES, view, lod, boundsOf(decl(future), OPEN - 3600, now), bars);
    const got = new URLSearchParams(String(sent.findLast((msg) => msg.type === "get" && msg.product === read.product)!.query));
    unwindowed(w);
    return got;
  };
  const future = asked(true);
  expect(Number(future.get("to"))).toBe(OPEN + 1800 + 1800);
  expect(future.get("timeframe")).toBe("5m");
  const now1 = asked(false);
  expect(Number(now1.get("to"))).toBe(OPEN + 601);
});

test("a level label's suffix ends its text, after the price", () => {
  const bands = levelsLayer({ median: 100 }, "median");
  bands.built!.shapes.labels![0]!.suffix = " · 64";
  expect(texts(renderToStaticMarkup(createElement(LayerLabels, { layers: [bands], s: scales, width: flat, pills: [], legend: null })))).toEqual(["Median 100.00 · 64"]);
});

test("levels whose prices print the same are one label and one axis tag, not two stacked on each other", () => {
  const bands = levelsLayer({ p75: 100.001, p90: 100.004 }, "p90");
  const label = renderToStaticMarkup(createElement(LayerLabels, { layers: [bands], s: scales, width: flat, pills: [], legend: null }));
  expect(texts(label)).toEqual(["P75 · P90 100.00"]);
  expect(layerTags([bands], scales).map((t) => [t.text, t.levels.length])).toEqual([["100.00", 2]]);
});

test("a level off the drawn price range keeps an axis tag pinned at the nearest edge, marked with an arrow", () => {
  const walls = levelsLayer({ call_wall: 200, put_wall: -5, magnet: 100 }, "magnet");
  const pane = { ...scales, inPrice: (py: number) => py >= 0 && py <= 300, edges: [0, 300] as [number, number] };
  const tags = layerTags([walls], pane);
  expect(tags.map((t) => [t.text, t.at, t.tagAt])).toEqual([
    ["↓ CW 200.00", 300, 300],
    ["↑ PW −5.00", 0, 0],
    ["MG 100.00", 200, 200],
  ]);
});

/** A future layer's levels as a fan's bands: each line runs from the first bar to `end`, its label at the line's end. */
function fan(prices: Record<string, number>, end: number): Drawn {
  const layer = levelsLayer(prices, "none");
  layer.decl = { ...layer.decl, future: true };
  for (const set of layer.built!.shapes.labels!) set.x = Float64Array.of(ms(end));
  for (const set of layer.built!.shapes.segments!) set.x1 = Float64Array.of(ms(end));
  return layer;
}

test("a future layer's label wider than its line is cut to its name, and dropped where the name does not fit", () => {
  // The line runs from px -5 to 45: 50 px, a label of 8 px a character and 4 of padding.
  const narrow = fan({ p90: 120, median: 100 }, OPEN + DAY + 600);
  expect(texts(renderToStaticMarkup(createElement(LayerLabels, { layers: [narrow], s: scales, width: eight, pills: [], legend: null })))).toEqual(["P90"]);
  const wide = fan({ p90: 120, median: 100 }, OPEN + DAY + 3600);
  expect(texts(renderToStaticMarkup(createElement(LayerLabels, { layers: [wide], s: scales, width: eight, pills: [], legend: null })))).toEqual(["Median 100.00", "P90 120.00"]);
  const walls = levelsLayer({ p90: 120 }, "p90");
  expect(texts(renderToStaticMarkup(createElement(LayerLabels, { layers: [walls], s: scales, width: eight, pills: [], legend: null })))).toEqual(["P90 120.00"]);
});

test("a label whose row meets an order's pill moves left of it, and one whose row does not stays", () => {
  const wide = fan({ p90: 120, median: 100 }, OPEN + DAY + 3600);
  const pill = (top: number) => ({ left: 100, right: 700, top, bottom: top + 24 });
  const html = (pills: ReturnType<typeof pill>[]) => renderToStaticMarkup(createElement(LayerLabels, { layers: [wide], s: scales, width: eight, pills, legend: null }));
  // Labels end at px 145 and sit at 240 and 200; a pill over 200's row, 8 px of gap.
  expect(html([])).toContain("left:145px;top:200px");
  expect(html([pill(190)])).toContain("left:92px;top:200px");
  expect(html([pill(190)])).toContain("left:145px;top:240px");
  expect(html([pill(400)])).toContain("left:145px;top:200px");
  // A pill on the row but nowhere near the label horizontally (its text spans 33..145) leaves it; one over its start moves it, and the words that fit the room left are kept.
  const at = (left: number, right: number) => ({ left, right, top: 190, bottom: 214 });
  expect(html([at(20, 30)])).toContain("left:145px;top:200px");
  expect(html([at(150, 300)])).toContain("left:145px;top:200px");
  expect(html([at(64, 70)])).toContain("left:56px;top:200px");
});

test("a label whose text band meets the legend ends left of it, cut to its words where only they fit, and drops where nothing does", () => {
  const wide = fan({ p90: 120, median: 100 }, OPEN + DAY + 3600);
  const html = (legend: { left: number; right: number; top: number; bottom: number } | null) => renderToStaticMarkup(createElement(LayerLabels, { layers: [wide], s: scales, width: eight, pills: [], legend }));
  // "Median 100.00" spans 33..145 at 200; the legend's foot crosses its text.
  expect(html({ left: 0, right: 300, top: 150, bottom: 190 })).not.toContain("Median");
  expect(texts(html({ left: 0, right: 300, top: 150, bottom: 190 }))).toEqual(["P90 120.00"]);
  expect(html({ left: 100, right: 300, top: 150, bottom: 190 })).toContain("left:92px;top:200px");
  expect(texts(html({ left: 100, right: 300, top: 150, bottom: 190 }))).toContain("Median");
  // Over the label's leading alone, under its text: it stays.
  expect(html({ left: 0, right: 300, top: 150, bottom: 183 })).toContain("left:145px;top:200px");
  // A layer that is not `future` has no line's start to cut at: past the plot's left edge it drops.
  const walls = levelsLayer({ p90: 120 }, "p90");
  const right = { ...scales, x: (i: number) => 400 + i * 10 };
  const shown = (legend: { left: number; right: number; top: number; bottom: number } | null) => renderToStaticMarkup(createElement(LayerLabels, { layers: [walls], s: right, width: eight, pills: [], legend }));
  expect(shown(null)).toContain("left:395px;top:240px");
  expect(texts(shown({ left: 0, right: 800, top: 200, bottom: 230 }))).toEqual([]);
  expect(shown({ left: 300, right: 800, top: 200, bottom: 230 })).toContain("left:292px;top:240px");
});

test("a pill moves a label only where it meets the label's text band, not its plate's leading above or below", () => {
  const wide = fan({ p90: 120, median: 100 }, OPEN + DAY + 3600);
  const html = (top: number, bottom: number) => renderToStaticMarkup(createElement(LayerLabels, { layers: [wide], s: scales, width: eight, pills: [{ left: 100, right: 700, top, bottom }], legend: null }));
  // The label at 200 is a plate 182..198 whose 12 px of text lie 184..196.
  expect(html(160, 183)).toContain("left:145px;top:200px");
  expect(html(197, 220)).toContain("left:145px;top:200px");
  expect(html(160, 186)).toContain("left:92px;top:200px");
  expect(html(195, 220)).toContain("left:92px;top:200px");
});

test("a level label sits on an opaque plate in the chart's ground, not a halo", () => {
  const css = readFileSync(new URL("./chart.css", import.meta.url), "utf8");
  const rule = /\n\.layer-label\{([^}]*)\}/.exec(css)![1]!;
  expect(rule).toMatch(/\bbackground:var\(--ground\)/);
  expect(rule).not.toContain("text-shadow");
});

test("a label's metrics are set on it from the ones its text band is read off, and the stylesheet repeats none of them", () => {
  const html = renderToStaticMarkup(createElement(LayerLabels, { layers: [levelsLayer({ p90: 120 }, "p90")], s: scales, width: eight, pills: [], legend: null }));
  expect(html).toMatch(/style="[^"]*line-height:16px;font-size:12px;padding:0 4px;/);
  const css = readFileSync(new URL("./chart.css", import.meta.url), "utf8");
  for (const rule of [/\n\.layer-label\{([^}]*)\}/, /\n\.layer-labels\{([^}]*)\}/]) expect(rule.exec(css)![1]!).not.toMatch(/line-height|font-size|padding|transform/);
});

test("two foot layers stack in binding order, each in its own band: a height in px, else today's share of the price area", () => {
  const foot = footBands([{ id: "a", decl: { slot: "foot", height: 30 }, rows: [] }, { id: "x", decl: { slot: "above" }, rows: [] }, { id: "b", decl: { slot: "foot" }, rows: [] }], 400, null, 0.1);
  expect([...foot.bands.keys()]).toEqual(["a", "b"]);
  const [a, b] = [foot.bands.get("a")!, foot.bands.get("b")!];
  expect(a[0]).toBe(0);
  expect(a[1]).toBeCloseTo(30 / 70);
  expect(b[0]).toBeCloseTo(30 / 70);
  expect(b[1]).toBeCloseTo(40 / 70);
  expect(foot.total).toBeCloseTo(70 / 400);
  // A hidden layer, not passed, frees its band: the rest restack.
  expect(footBands([{ id: "b", decl: { slot: "foot" }, rows: [] }], 400, null, 0.1)).toEqual({ bands: new Map([["b", [0, 1]]]), total: 0.1 });
});

test("a lone foot layer without height draws as today: the whole foot, today's share; none, no foot", () => {
  expect(footBands([{ id: "a", decl: { slot: "foot" }, rows: [] }], 400, null, 0.25)).toEqual({ bands: new Map([["a", [0, 1]]]), total: 0.25 });
  expect(footBands([{ id: "x", decl: { slot: "main" }, rows: [] }], 400, null, 0.25)).toEqual({ bands: new Map(), total: 0 });
});

test("the whole foot is capped at 0.4 of the price area, every band scaled by one factor", () => {
  const foot = footBands([{ id: "a", decl: { slot: "foot", height: 200 }, rows: [] }, { id: "b", decl: { slot: "foot", height: 100 }, rows: [] }], 400, null, 0.1);
  expect(foot.total).toBe(0.4);
  expect(foot.bands.get("a")).toEqual([0, 2 / 3]);
  expect(foot.bands.get("b")![0]).toBeCloseTo(2 / 3);
  expect(foot.bands.get("b")![1]).toBeCloseTo(1 / 3);
});

test("in the volume band's own strip the foot fills it, a height a proportion of it, a layer without one the strip's px", () => {
  const foot = footBands([{ id: "a", decl: { slot: "foot", height: 30 }, rows: [] }, { id: "b", decl: { slot: "foot" }, rows: [] }], 400, 90, 0.1);
  expect(foot.total).toBe(1);
  expect(foot.bands.get("a")).toEqual([0, 0.25]);
  expect(foot.bands.get("b")).toEqual([0.25, 0.75]);
});

test("a foot layer naming its rows and setting no height is 16 px a row; a height wins; no rows keeps today's share", () => {
  const two = footBands([{ id: "a", decl: { slot: "foot" }, rows: ["Delta", "Volume"] }], 400, null, 0.1);
  expect(two.total).toBeCloseTo(32 / 400);
  const four = footBands([{ id: "a", decl: { slot: "foot" }, rows: ["a", "b", "c", "d"] }], 400, null, 0.1);
  expect(four.total).toBeCloseTo(64 / 400);
  expect(footBands([{ id: "a", decl: { slot: "foot", height: 50 }, rows: ["a", "b"] }], 400, null, 0.1).total).toBeCloseTo(50 / 400);
  expect(footBands([{ id: "a", decl: { slot: "foot" }, rows: [] }], 400, null, 0.25).total).toBe(0.25);
  const both = footBands([{ id: "a", decl: { slot: "foot" }, rows: ["a", "b"] }, { id: "b", decl: { slot: "foot" }, rows: [] }], 400, null, 0.1);
  expect(both.total).toBeCloseTo(72 / 400);
  expect(both.bands.get("a")![1]).toBeCloseTo(32 / 72);
});

test("footLabels: a two-row band's rows top first, each its top, middle and bottom in px; a band off the foot or with no rows names none", () => {
  const footY = (v: number) => 500 - 100 * v;
  expect(
    footLabels(
      [
        { rows: ["Delta", "Volume"], foot: [0.5, 0.5] },
        { rows: [], foot: [0, 0.5] },
        { rows: ["X"], foot: null },
      ],
      footY,
    ),
  ).toEqual([
    { name: "Delta", top: 400, y: 412.5, bottom: 425 },
    { name: "Volume", top: 425, y: 437.5, bottom: 450 },
  ]);
});

const footDecl = { id: "s", label: "Stats", product: "p", renderer: "taji.stats", slot: "foot", streams: false } as const;
const answered = { from: 0, to: 1 };
const one = (xs: number[]) => Float64Array.from(xs);
const drew = {
  rects: { rects: { x0: one([0]), x1: one([1]), y0: one([0]), y1: one([1]), rgba: Uint32Array.of(0), row: Uint32Array.of(0) } },
  circles: { circles: { x: one([0]), y: one([0]), rPx: Float32Array.of(1), rgba: Uint32Array.of(0), row: Uint32Array.of(0) } },
  segments: { segments: [{ x0: one([]), y0: one([]), x1: one([]), y1: one([]), rgba: Uint32Array.of(), row: Uint32Array.of(), widthPx: 1 as const }, { x0: one([0]), y0: one([0]), x1: one([1]), y1: one([1]), rgba: Uint32Array.of(0), row: Uint32Array.of(0), widthPx: 1 as const }] },
  labels: { labels: [{ x: one([0]), y: one([0]), row: Uint32Array.of(0), column: "delta" }] },
  raster: { raster: { x0: 0, x1: 1, y0: 0, y1: 1, w: 1, h: 1, value: Float32Array.of(1), row: Uint32Array.of(0) } },
};

test("holdsFoot: a foot layer whose last build drew a shape holds its band, each kind of shape, in error too", () => {
  for (const shapes of Object.values(drew)) expect(holdsFoot({ decl: footDecl, built: { shapes, read: answered }, error: null }, true)).toBe(true);
  expect(holdsFoot({ decl: footDecl, built: { shapes: drew.rects, read: answered }, error: "slow" }, true)).toBe(true);
});

test("holdsFoot: a foot layer with no error and no answered read holds its band: its first build is pending, so the price fits once", () => {
  expect(holdsFoot({ decl: footDecl, built: null, error: null }, true)).toBe(true);
  expect(holdsFoot({ decl: footDecl, built: { shapes: {}, read: null }, error: null }, true)).toBe(true);
});

test("holdsFoot: a build over an answered read that drew nothing frees the band, empty sets included", () => {
  expect(holdsFoot({ decl: footDecl, built: { shapes: {}, read: answered }, error: null }, true)).toBe(false);
  const empty = { rects: { x0: one([]), x1: one([]), y0: one([]), y1: one([]), rgba: Uint32Array.of(), row: Uint32Array.of() }, segments: [], labels: [{ x: one([]), y: one([]), row: Uint32Array.of(), column: "delta" }], raster: { x0: 0, x1: 1, y0: 0, y1: 1, w: 0, h: 0, value: Float32Array.of(), row: Uint32Array.of() } };
  expect(holdsFoot({ decl: footDecl, built: { shapes: empty, read: answered }, error: null }, true)).toBe(false);
});

test("holdsFoot: a layer in error with nothing drawn frees the band", () => {
  expect(holdsFoot({ decl: footDecl, built: null, error: "refused" }, true)).toBe(false);
  expect(holdsFoot({ decl: footDecl, built: { shapes: {}, read: null }, error: "refused" }, true)).toBe(false);
});

test("holdsFoot: a `bars` layer off an intraday timeframe frees the band, drawn or not; one not on bars keeps it there", () => {
  expect(holdsFoot({ decl: { ...footDecl, bars: true }, built: { shapes: drew.rects, read: answered }, error: null }, false)).toBe(false);
  expect(holdsFoot({ decl: { ...footDecl, bars: true }, built: null, error: null }, false)).toBe(false);
  expect(holdsFoot({ decl: { ...footDecl, bars: true }, built: null, error: null }, true)).toBe(true);
  expect(holdsFoot({ decl: footDecl, built: null, error: null }, false)).toBe(true);
});

test("holdsFoot: a layer off the foot holds no band", () => {
  expect(holdsFoot({ decl: { ...footDecl, slot: "above" }, built: { shapes: drew.rects, read: answered }, error: null }, true)).toBe(false);
});

test("a foot layer's band is keyed by its binding's id, not its definition's: the draw finds it by the binding", () => {
  const stats = { id: "chart-ind-7", decl: { id: "taji-orderflow.stats", slot: "foot" as const }, rows: [] };
  const foot = footBands([stats], 400, null, 0.1);
  expect(foot).toEqual({ bands: new Map([["chart-ind-7", [0, 1]]]), total: 0.1 });
});
