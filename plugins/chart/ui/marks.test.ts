import { expect, test } from "bun:test";
import { looksOf } from "./looks";
import {
  applyBar,
  areaOf,
  arrowLengths,
  bandIds,
  boxMethod,
  boxPickOf,
  brickKey,
  brickTitle,
  byBinding,
  colouredPairs,
  footprintLayer,
  pathOf,
  priceLike,
  segments,
  styleWords,
  toMarks,
  toSeries,
  unitFormat,
  volume,
  withValues,
  type Indicator,
  type Meta,
} from "./marks";
import type { Row } from "@taji/plugin";
import { resolve, stripsOf } from "./panes";
import type { Unit } from "@taji/plugin/layer";

const rows: Row[] = [
  { t: 1_700_000_000, o: 10, h: 12, l: 9, c: 11, v: 1 },
  { t: 1_700_000_060, o: 11, h: 13, l: 10, c: 10, v: 2 },
  { t: 1_700_000_120, o: 10, h: 11, l: 8, c: 9, v: 3 },
  { t: 1_700_000_180, o: 9, h: 10, l: 8, c: 10, v: 4 },
];

test("a bars reply becomes candles indexed by position, not by time", () => {
  const marks = toMarks(
    {
      rows,
      indicators: [
        { id: "a", name: "sma", color: "#cd568b", v: [null, 10.5, 10, null] },
        { id: "b", name: "rsi", pane: "subplot", v: [1, 2, 3, 4] },
      ],
    },
    [],
  );
  expect(marks.candles.map((c) => c.i)).toEqual([0, 1, 2, 3]);
  expect(marks.candles[2]).toEqual({ i: 2, o: 10, h: 11, l: 8, c: 9, v: 3 });
  expect("volumes" in marks).toBe(false);
  // EVERY bound series is drawn, not the first one, a subplot's in its strip,
  // in its picked colour or (null) its palette slot.
  expect(marks.series).toEqual([
    { id: "a", values: [null, 10.5, 10, null], strip: -1, color: "#cd568b", kind: "line", style: "line", width: 1, band: false },
    { id: "b", values: [1, 2, 3, 4], strip: 0, color: null, kind: "line", style: "line", width: 1, band: false },
  ]);
});

test("an overlay histogram and the lines of its binding draw in the volume band, the columns in their served colours", () => {
  const colors = ["#1fc7a080", "#ff4d5e80", "#1fc7a080", null];
  const marks = toMarks(
    {
      rows,
      indicators: [
        { id: "a", name: "sma", v: [null, 10.5, 10, null] },
        { id: "vol", name: "volume", pane: "overlay", kind: "histogram", colors, v: [1, 2, 3, 4] },
        { id: "vol", name: "ma", pane: "overlay", kind: "line", v: [null, 1.5, 2.5, 3.5] },
      ],
    },
    [],
  );
  expect(marks.series.map((one) => [one.kind, one.band, one.colors ?? null])).toEqual([
    ["line", false, null],
    ["histogram", true, colors],
    ["line", true, null],
  ]);
});

test("a series the legend's eye hides keeps its slot, strip, band and values, and is marked hidden", () => {
  const indicators = [
    { id: "a", name: "sma", v: [null, 10.5, 10, null] },
    { id: "vol", name: "volume", pane: "overlay" as const, kind: "histogram" as const, v: [1, 2, 3, 4] },
    { id: "b", name: "rsi", pane: "subplot" as const, v: [1, 2, 3, 4] },
  ];
  const shown = toMarks({ rows, indicators }, []);
  const hidden = toMarks({ rows, indicators }, [], new Set(["a", "vol"]));
  expect(hidden.series.map((one) => one.hidden ?? false)).toEqual([true, true, false]);
  expect(hidden.series.map(({ hidden: _, ...rest }) => rest)).toEqual(shown.series);
});

test("the eye hides a binding whole, every output it draws", () => {
  const indicators = [
    { id: "vwap", name: "vwap", v: [1, 2, 3, 4] },
    { id: "vwap", name: "band_upper", v: [2, 3, 4, 5] },
    { id: "a", name: "sma", v: [null, 10.5, 10, null] },
  ];
  expect(toSeries(indicators, new Set(["vwap"])).map((one) => one.hidden ?? false)).toEqual([true, true, false]);
});

test("an output with no value anywhere in the range is dropped; one legend row per binding, each output keeping its slot", () => {
  const indicators = [
    { id: "vol", name: "volume", kind: "histogram" as const, v: [1, 2, 3, 4] },
    { id: "vwap", name: "vwap", v: [null, 10, 11, 12] },
    // VWAP with `bands: false` still emits its band outputs, all-invalid.
    { id: "vwap", name: "band_upper", v: [null, null, null, null] },
    { id: "vwap", name: "band_lower", v: [null, null, null, null] },
    { id: "ema", name: "ema", v: [9, 10, 11, 12] },
  ];
  const kept = withValues(indicators);
  expect(kept.map((one) => one.name)).toEqual(["volume", "vwap", "ema"]);
  expect(withValues(kept)).toBe(kept);
  expect(byBinding(kept).map(({ id, outputs }) => [id, outputs.map(({ indicator, n }) => [indicator.name, n])])).toEqual([
    ["vol", [["volume", 0]]],
    ["vwap", [["vwap", 1]]],
    ["ema", [["ema", 2]]],
  ]);
  const banded = indicators.map((one) => (one.id === "vwap" ? { ...one, v: [null, 10, 11, 12] } : one));
  expect(byBinding(withValues(banded)).map(({ outputs }) => outputs.map(({ indicator }) => indicator.name))).toEqual([
    ["volume"],
    ["vwap", "band_upper", "band_lower"],
    ["ema"],
  ]);
});

test("a binding with no value anywhere keeps its first output, so its row and ✕ stay", () => {
  // A session VWAP on daily bars computes nothing (`vwap.rs` skips daily and above).
  const indicators = [
    { id: "vwap", name: "vwap", v: [null, null] },
    { id: "vwap", name: "band_upper", v: [null, null] },
    { id: "ema", name: "ema", v: [1, 2] },
  ];
  expect(withValues(indicators).map((one) => [one.id, one.name])).toEqual([
    ["vwap", "vwap"],
    ["ema", "ema"],
  ]);
});

test("an indicator change draws its series alone: toSeries is the marks' series without a candle", () => {
  const indicators = [
    { id: "a", name: "sma", v: [null, 10.5, 10, null] },
    { id: "vol", name: "volume", pane: "overlay" as const, kind: "histogram" as const, v: [1, 2, 3, 4] },
  ];
  const hidden = new Set(["vol"]);
  expect(toSeries(indicators, hidden)).toEqual(toMarks({ rows, indicators }, [], hidden).series);
});

test("marks draw candles and carry the tail's vendor close", () => {
  const marks = toMarks({ rows }, []);
  expect(marks.style).toBe("candles");
  expect(marks.last).toBe(10);
});

test("an empty reply is empty marks rather than a throw", () => {
  expect(toMarks({}, [])).toEqual({ candles: [], series: [], objects: [], style: "candles", last: null });
});

test("a run of nulls breaks the indicator into segments instead of bridging it", () => {
  expect(segments([1, 2, 3])).toEqual([
    [0, 1, 1, 2],
    [1, 2, 2, 3],
  ]);
  // The null ends the run before it and starts nothing of its own.
  expect(segments([1, 2, null, 4, 5])).toEqual([
    [0, 1, 1, 2],
    [3, 4, 4, 5],
  ]);
  expect(segments([null, null, 7])).toEqual([]);
  expect(segments([])).toEqual([]);
});

test("a bridged line joins each value to the next across the nulls", () => {
  expect(segments([1, null, null, 4, null, 6], true)).toEqual([
    [0, 1, 3, 4],
    [3, 4, 5, 6],
  ]);
  expect(segments([null, 2, null], true)).toEqual([]);
  expect(segments([1, 2, 3], true)).toEqual(segments([1, 2, 3]));
});

test("over four rows with one null, Line, Step line and Area join across it; their break forms leave the gap", () => {
  const v = [1, 2, null, 4];
  expect(pathOf(v, "line")).toEqual([
    [0, 1, 1, 2],
    [1, 2, 3, 4],
  ]);
  expect(pathOf(v, "line_breaks")).toEqual([[0, 1, 1, 2]]);
  expect(pathOf(v, "area")).toEqual(pathOf(v, "line"));
  expect(pathOf(v, "area_breaks")).toEqual(pathOf(v, "line_breaks"));
  // A step holds the value to the next bar's middle and rises there.
  expect(pathOf(v, "step")).toEqual([
    [0, 1, 1, 1],
    [1, 1, 1, 2],
    [1, 2, 3, 2],
    [3, 2, 3, 4],
  ]);
  expect(pathOf(v, "step_diamonds")).toEqual(pathOf(v, "step"));
  expect(pathOf(v, "step_breaks")).toEqual([
    [0, 1, 1, 1],
    [1, 1, 1, 2],
  ]);
  // The kernel's bridge joins a break style too.
  expect(pathOf(v, "line_breaks", true)).toEqual(pathOf(v, "line"));
});

test("an area fills each pair down to the base, a pair crossing it cut where it crosses", () => {
  expect(areaOf([[0, 2, 1, 4]])).toEqual([0, 2, 0, 0, 1, 4, 1, 4, 0, 0, 1, 0]);
  expect(areaOf([[0, 2, 1, -2]])).toEqual([0, 2, 0, 0, 0.5, 0, 0.5, 0, 1, 0, 1, -2]);
  expect(areaOf([[0, 12, 2, 14]], 10)).toEqual([0, 12, 0, 10, 2, 14, 2, 14, 0, 10, 2, 10]);
});

test("a live bar rewrites the forming row and a later one appends", () => {
  const tail = rows.slice();
  const forming = applyBar(tail, { t: 1_700_000_180, o: 9, h: 11, l: 8, c: 10.5, v: 6 })!;
  expect(forming.append).toBe(false);
  expect(tail).toHaveLength(4);
  expect(forming.candle).toEqual({ i: 3, o: 9, h: 11, l: 8, c: 10.5, v: 6 });
  expect(tail[3]).toEqual({ t: 1_700_000_180, o: 9, h: 11, l: 8, c: 10.5, v: 6 });

  // A forming frame older than the tail is dropped: the tail keeps its own stamp.
  expect(applyBar(tail, { t: 1_700_000_120, o: 9, h: 12, l: 8, c: 11, v: 7, closed: false })).toBeNull();
  expect(tail).toHaveLength(4);
  expect(tail[2]).toEqual(rows[2]);
  expect(tail[3]).toEqual({ t: 1_700_000_180, o: 9, h: 11, l: 8, c: 10.5, v: 6 });

  const next = applyBar(tail, { t: 1_700_000_240, o: 11, h: 12, l: 10, c: 11.5, v: 1 })!;
  expect(next.append).toBe(true);
  expect(tail).toHaveLength(5);
  expect(next.candle).toEqual({ i: 4, o: 11, h: 12, l: 10, c: 11.5, v: 1 });

  // An empty tail takes the frame as its first row.
  const empty: Row[] = [];
  expect(applyBar(empty, rows[0]!)?.append).toBe(true);
  expect(empty).toHaveLength(1);
});

test("a forming frame never reopens a history row, which carries no closed key", () => {
  const tail = rows.slice();
  expect(applyBar(tail, { ...tail[3]!, c: 99, closed: false })).toBeNull();
  expect(tail[3]).toEqual(rows[3]!);
});

test("a late close after the next minute formed replaces its row in place, or goes in at its place", () => {
  const tail = rows.slice(0, 3).map((row) => ({ ...row }));
  const t = 1_700_000_180;
  // forming N, forming N+1, N's close late, forming N+1, N+1's close.
  applyBar(tail, { t, o: 9, h: 10, l: 8, c: 9.5, v: 1, closed: false });
  applyBar(tail, { t: t + 60, o: 9.5, h: 9.5, l: 9.5, c: 9.5, v: 1, closed: false });
  const held = tail;
  const late = applyBar(tail, { t, o: 9, h: 10.5, l: 7.5, c: 9.25, v: 4, closed: true })!;
  expect(tail).toBe(held);
  expect(late).toEqual({ append: false, candle: { i: 3, o: 9, h: 10.5, l: 7.5, c: 9.25, v: 4 } });
  expect(tail.map((row) => [row.t, row.c, row.closed])).toEqual([
    [1_700_000_000, 11, undefined],
    [1_700_000_060, 10, undefined],
    [1_700_000_120, 9, undefined],
    [t, 9.25, true],
    [t + 60, 9.5, false],
  ]);
  // A forming frame for the closed minute never reopens it.
  expect(applyBar(tail, { t, o: 9, h: 11, l: 7, c: 10, v: 5, closed: false })).toBeNull();
  expect(applyBar(tail, { t: t + 60, o: 9.5, h: 9.75, l: 9.5, c: 9.75, v: 2, closed: false })?.candle.i).toBe(4);
  expect(applyBar(tail, { t: t + 60, o: 9.5, h: 9.75, l: 9.5, c: 9.6, v: 3, closed: true })?.candle).toMatchObject({ i: 4, c: 9.6 });
  // A quiet minute's close with no row of its own goes in at its place.
  applyBar(tail, { t: t + 180, o: 9.6, h: 9.6, l: 9.6, c: 9.6, v: 1, closed: false });
  const quiet = applyBar(tail, { t: t + 120, o: 9.6, h: 9.7, l: 9.5, c: 9.55, v: 0, closed: true })!;
  expect(quiet.inserted).toBe(true);
  expect(quiet.candle.i).toBe(5);
  expect(tail.map((row) => row.t)).toEqual([1_700_000_000, 1_700_000_060, 1_700_000_120, t, t + 60, t + 120, t + 180]);
});

test("a frame's closed flag: the tail's own t replaces it, a later t appends, a late forming frame never reopens", () => {
  const tail = rows.slice();
  const t = 1_700_000_240;
  const forming = applyBar(tail, { t, o: 10, h: 11, l: 9, c: 10.5, v: 1, closed: false });
  expect(forming?.append).toBe(true);

  const ended = applyBar(tail, { t, o: 10, h: 12, l: 9, c: 11, v: 2, closed: true });
  expect(ended?.append).toBe(false);
  expect(tail).toHaveLength(5);
  expect(tail[4]).toMatchObject({ t, c: 11, closed: true });

  expect(applyBar(tail, { t, o: 10, h: 11, l: 9, c: 10.8, v: 3, closed: false })).toBeNull();
  expect(tail[4]).toMatchObject({ c: 11, v: 2, closed: true });

  // The next minute forms on its own row.
  expect(applyBar(tail, { t: t + 60, o: 11, h: 11, l: 11, c: 11, v: 1, closed: false })?.append).toBe(true);
});

test("a reply's forming tail: the next frame for its t merges into it", () => {
  const tail = [...rows.slice(0, 3), { ...rows[3]!, closed: false }];
  const next = applyBar(tail, { t: 1_700_000_180, o: 9, h: 12, l: 8, c: 11, v: 5, closed: false });
  expect(next?.append).toBe(false);
});

test("a brick window is keyed by the picked style and box: the ATR box's drift keeps it, Line break ignores the box", () => {
  const [atr, picked, percent] = [boxMethod("atr", null), boxMethod("traditional", null), boxMethod("percent", 1)];
  expect(brickKey("candles", picked, 5)).toBe("");
  expect(brickKey("renko", atr, null)).toBe(brickKey("renko", atr, null));
  expect(brickKey("renko", atr, null)).not.toBe(brickKey("renko", picked, 5));
  expect(brickKey("renko", picked, 5)).not.toBe(brickKey("renko", picked, 6));
  expect(brickKey("renko", atr, null)).not.toBe(brickKey("renko", percent, null));
  expect(brickKey("renko", picked, 5)).not.toBe(brickKey("kagi", picked, 5));
  expect(brickKey("line_break", picked, 5)).toBe(brickKey("line_break", atr, null));
});

test("the legend's brick title names its method and size", () => {
  // The titles as read.
  const atr = boxMethod("atr", null);
  expect(brickTitle("renko", "7", atr, 3, 3)).toBe("Renko [ATR(14), 7]");
  expect(brickTitle("kagi", "7", atr, 3, 3)).toBe("Kagi [ATR(14), 7]");
  expect(brickTitle("point_figure", "7", atr, 3, 3)).toBe("PnF [ATR(14), 7, 3]");
  expect(brickTitle("line_break", "7", atr, 3, 3)).toBe("Line Break [3]");
  expect(brickTitle("point_figure", "1", boxMethod("traditional", null), 3, 3)).toBe("PnF [Traditional, 1, 3]");
  expect(brickTitle("renko", "8", boxMethod("percent", 1), 3, 3)).toBe("Renko [Percentage LTP(1%), 8]");
  expect(brickTitle("candles", "7", atr, 3, 3)).toBeNull();
});

test("a picked box wins over a percent, which wins over the ATR, in Settings; the legend words the kernel's method", () => {
  expect(boxPickOf(5, 1)).toBe("traditional");
  expect(boxPickOf(null, 1)).toBe("percentage");
  expect(boxPickOf(null, null)).toBe("atr");
  // `view.box_method` is the kernel's: before it lands (null) the legend reads the default, the ATR.
  expect([boxMethod("traditional", 1), boxMethod("percent", 2), boxMethod("atr", 1), boxMethod(null, null)]).toEqual(["Traditional", "Percentage LTP(2%)", "ATR(14)", "ATR(14)"]);
});

test("a pane streams its style's words: the kernel's box, Line break's lines, point & figure's reversal; none on time bars", () => {
  expect(styleWords("candles", "1", 3, 3, false)).toBeNull();
  expect(styleWords("heikin", null, 3, 3, false)).toEqual({ style: "heikin" });
  expect(styleWords("renko", "0.25", 3, 3, false)).toEqual({ style: "renko", box: "0.25" });
  expect(styleWords("kagi", "7", 3, 3, false)).toEqual({ style: "kagi", box: "7" });
  expect(styleWords("range", "1", 3, 3, false)).toEqual({ style: "range", box: "1" });
  expect(styleWords("line_break", null, 4, 3, false)).toEqual({ style: "line_break", lines: 4 });
  expect(styleWords("point_figure", "1", 3, 1, true)).toEqual({ style: "point_figure", box: "1", reversal: 1, one_step_back: true });
  expect(styleWords("point_figure", "1", 3, 3, false)).toEqual({ style: "point_figure", box: "1", reversal: 3 });
  // A boxed style waits for the kernel to size its box.
  expect(styleWords("renko", null, 3, 3, false)).toBeNull();
});

test("withValues drops an all-null output of a binding that has another, and keeps a binding's first when none has a value", () => {
  const kept = withValues([
    { id: "a", name: "ema", v: [null, 10.5, 10.25] },
    { id: "a", name: "off", v: [null, null, null] },
    { id: "b", name: "x", v: [null, null, null] },
    { id: "b", name: "y", v: [null, null, null] },
  ]);
  expect(kept.map((one) => `${one.id}:${one.name}`)).toEqual(["a:ema", "b:x"]);
});

const SHOWN: Meta["show"] = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const meta = (rest: Partial<Meta> = {}): Meta => ({ name: "Zigzag", definition: "zigzag@1", legend: [], levels: [], fills: [], show: SHOWN, ...rest });
const plot = (rest: Partial<NonNullable<Indicator["plot"]>> = {}) => ({ title: "x", color: "", offset: 0, width: 1, visible: true, ...rest });
const valueless = (pane: "overlay" | "subplot", id = "z"): Indicator => ({ id, name: "", valueless: true, pane, color: null, kind: "line", style: "line", meta: meta(), plot: plot({ title: "Zigzag" }), v: [null, null, null, null] });

test("a valueless entry carries no value tag, sits on the price as an overlay and in its own strip as a subplot, and is never the volume band", () => {
  const indicators = [valueless("overlay"), { id: "rsi", name: "rsi", pane: "subplot" as const, v: [1, 2, 3, 4] }, valueless("subplot", "s")];
  expect(toSeries(indicators).map((one) => one.tag ?? true)).toEqual([false, true, false]);
  expect(stripsOf(resolve([], indicators), indicators)).toEqual([-1, 0, 1]);
  expect([...bandIds([valueless("overlay"), { id: "vol", name: "volume", pane: "overlay", kind: "histogram", v: [1] }])]).toEqual(["vol"]);
  expect(bandIds([valueless("overlay")]).size).toBe(0);
});

test("Volume bound twice on the price is two bands at the pane's foot, never priced; a script's overlay histogram stays priced", () => {
  const vol = (id: string, v: number): Indicator[] => [
    { id, name: "volume", pane: "overlay", kind: "histogram", style: "columns", meta: meta({ definition: "volume@1" }), plot: plot(), v: [v, v] },
    { id, name: "ma", pane: "overlay", kind: "line", meta: meta({ definition: "volume@1" }), plot: plot(), v: [v, v] },
  ];
  const script: Indicator = { id: "s", name: "range", pane: "overlay", kind: "histogram", style: "histogram", meta: meta(), plot: plot(), v: [10, 11] };
  const series = toSeries([...vol("a", 1.3e7), ...vol("b", 1.3e7), script, { id: "sma", name: "sma", pane: "overlay", meta: meta({ definition: "sma@1" }), plot: plot(), v: [300, 301] }]);
  expect(series.map((one) => (one.band ? "volume" : one.strip))).toEqual(["volume", "volume", "volume", "volume", -1, -1]);
});

test("an output draws nothing under the eye, when Style hides its plot, or when Visibility leaves the chart's interval unticked", () => {
  const one = (id: string, rest: Partial<Indicator> = {}): Indicator => ({ id, name: id, meta: meta(), plot: plot(), v: [1, 2], ...rest });
  const indicators = [one("eye"), one("plot", { plot: plot({ visible: false }) }), one("interval", { meta: meta({ show: { ...SHOWN, interval: false } }) }), one("shown")];
  expect(toSeries(indicators, new Set(["eye"])).map((s) => s.hidden ?? false)).toEqual([true, true, true, false]);
  expect(toSeries([one("a", { meta: meta({ show: { ...SHOWN, scale_labels: false } }) })])[0]!.tag).toBe(false);
});

test("a series takes its served style, width and colours; a painted fill its colour per row on the output it starts from", () => {
  const tokens = { accent: "#d8b46a", up: "#089981", down: "#f23645" };
  const cloud = meta({ fills: [{ between: { plots: [0, 1] }, title: "Cloud Fill", colors: ["#43a047", "#f44336"], alpha: 0.1 }, { between: { plots: [0, 1] }, title: "Hidden", colors: ["#ffffff"], alpha: 1, visible: false }] });
  const a: Indicator = { id: "i", name: "a", kind: "line", style: "line", meta: cloud, plot: plot({ width: 3 }), fillColors: { 0: ["#43a047", "#f44336"] }, v: [2, 1] };
  const b: Indicator = { id: "i", name: "b", kind: "line", style: "line", meta: cloud, plot: plot(), v: [1, 2] };
  const hist: Indicator = { id: "m", name: "hist", pane: "subplot", kind: "histogram", style: "columns", colors: ["#26a69a", null], v: [1, null] };
  const indicators = [a, b, hist];
  const [one, two, three] = toSeries(indicators, new Set(), undefined, looksOf(indicators, tokens));
  expect([one!.style, one!.width, one!.fills]).toEqual(["line", 3, [{ color: "#43a047", alpha: 0.1, to: [1, 2], colors: ["#43a047", "#f44336"] }]]);
  expect(two!.fills).toBeUndefined();
  expect([three!.kind, three!.style, three!.colors]).toEqual(["histogram", "columns", ["#26a69a", null]]);
});

test("two plot fills starting from one output both reach its series, in order, each with its own colour", () => {
  const tokens = { accent: "#d8b46a", up: "#089981", down: "#f23645" };
  const bands = meta({
    fills: [
      { between: { plots: [0, 1] }, title: "Bands Fill #1", colors: ["#111111"], alpha: 0.1 },
      { between: { plots: [0, 2] }, title: "Bands Fill #2", colors: ["#222222"], alpha: 0.2 },
    ],
  });
  const at = (name: string, v: number[], rest: Partial<Indicator> = {}): Indicator => ({ id: "i", name, kind: "line", style: "line", meta: bands, plot: plot(), v, ...rest });
  const indicators = [at("a", [3, 3]), at("b", [2, 2]), at("c", [1, 1])];
  const [one, two] = toSeries(indicators, new Set(), undefined, looksOf(indicators, tokens));
  expect(one!.fills).toEqual([
    { color: "#111111", alpha: 0.1, to: [2, 2] },
    { color: "#222222", alpha: 0.2, to: [1, 1] },
  ]);
  expect(two!.fills).toBeUndefined();
});

test("a fill to a constant rides the plot or the first level it starts from: the plot's rows to the value, the level to it as a band", () => {
  const tokens = { accent: "#d8b46a", up: "#089981", down: "#f23645" };
  const helpers = meta({
    levels: [{ value: 1, color: "#f23645", title: "Overbought", line: "dashed" }],
    fills: [
      { between: { plot_at: [0, 0] }, title: "Oscillator fill", colors: ["#4caf50", "#ff5252"], alpha: 0.1 },
      { between: { level_at: [0, 100] }, title: "Overbought background", colors: ["#f23645"], alpha: 0.1 },
    ],
  });
  const osc: Indicator = { id: "i", name: "osc", kind: "line", style: "line", meta: helpers, plot: plot(), fillColors: { 0: ["#4caf50", "#ff5252"] }, v: [2, null, -1] };
  const [one] = toSeries([osc], new Set(), undefined, looksOf([osc], tokens));
  expect(one!.fills).toEqual([
    { color: "#4caf50", alpha: 0.1, to: [0, null, 0], colors: ["#4caf50", "#ff5252"] },
    { color: "#f23645", alpha: 0.1, between: [1, 100] },
  ]);
});

test("a binding's script lines ride its series unless the eye, Style's lines or the interval turns them off; a hidden plot keeps them", () => {
  const lines = [{ i1: 0, y1: 1, i2: 1, y2: 2, color: "#2962ff", width: 1, style: "solid" as const, extend: "none" as const }];
  const one = (id: string, rest: Partial<Indicator> = {}): Indicator => ({ ...valueless("overlay", id), lines, ...rest });
  const indicators = [
    one("eye"),
    one("lines", { meta: meta({ show: { ...SHOWN, lines: false } }) }),
    one("interval", { meta: meta({ show: { ...SHOWN, interval: false } }) }),
    one("plot", { plot: plot({ visible: false }) }),
    one("shown"),
  ];
  const series = toSeries(indicators, new Set(["eye"]));
  expect(series.map((s) => s.lines)).toEqual([undefined, undefined, undefined, lines, lines]);
  expect(series[3]!.hidden).toBe(true);
});

test("Style's labels off hides labels only, boxes off boxes only; polylines ride lines", () => {
  const labels = [{ i: 0, y: 1, text: "a", yloc: "price" as const, color: "#2962ff", style: "label_down", textcolor: "#fff", size: "normal" as const, textalign: "center" as const }];
  const boxes = [{ i1: 0, top: 2, i2: 1, bottom: 1, border_color: null, border_width: 1, border_style: "solid" as const, extend: "none" as const, bg: null, text: "", text_color: "#fff", text_size: "auto" as const, text_halign: "center" as const, text_valign: "center" as const }];
  const polylines = [{ points: [[0, 1]] as [number, number][], curved: false, closed: false, line_color: "#2962ff", fill_color: null, line_style: "solid" as const, line_width: 1 }];
  const drawn = { ...valueless("overlay", "d"), labels, boxes, polylines } as Indicator;
  const of = (show: Partial<Meta["show"]>) => toSeries([{ ...drawn, meta: meta({ show: { ...SHOWN, ...show } }) }])[0]!;
  expect([of({}).labels, of({}).boxes, of({}).polylines]).toEqual([labels, boxes, polylines]);
  expect([of({ labels: false }).labels, of({ labels: false }).boxes]).toEqual([undefined, boxes]);
  expect([of({ boxes: false }).labels, of({ boxes: false }).boxes]).toEqual([labels, undefined]);
  expect(of({ lines: false }).polylines).toBeUndefined();
  expect(of({ lines: false }).labels).toEqual(labels);
});

test("a per-bar colour on a line: each segment takes the colour of the row it ends on, a step's riser too, in path order", () => {
  const values = [1, 2, null, 4, 5];
  const colors = ["#a", "#b", null, "#a", null];
  // Joined across the null, 2 → 4 ends on row 3; 4 → 5 ends on row 4, which has no colour, so draws nothing.
  expect(colouredPairs(pathOf(values, "line"), colors)).toEqual({ pairs: [[0, 1, 1, 2], [1, 2, 3, 4]], colors: ["#b", "#a"] });
  expect(colouredPairs(pathOf([1, 2], "step"), ["#a", "#b"])).toEqual({ pairs: [[0, 1, 1, 1], [1, 1, 1, 2]], colors: ["#b", "#b"] });
});

test("an arrow's length runs 5 to 100 px by its share of the largest value, signed as its value; zero and na draw none", () => {
  expect(arrowLengths([2, -4, 0, null, 1])).toEqual([52.5, -100, null, null, 28.75]);
  expect(arrowLengths([0, null])).toEqual([null, null]);
  // On the price an arrow hangs on its bar's low or high: past the last bar it has none, and no length scales by it.
  expect(arrowLengths([2, -4, 3], (i) => i < 2)).toEqual([52.5, -100, null]);
});

test("a script's kinds as served: a candle draws its four outputs on its first, a char its glyph, and arrows, bgcolor and barcolor sit off the scale", () => {
  const meta: Meta = { name: "K", definition: "k@1", legend: [], levels: [], fills: [], show: { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true } };
  const plot = { title: "", color: "", offset: 0, width: 1, visible: true };
  const entry = (name: string, style: Indicator["style"], v: (number | null)[], more: Partial<Indicator> = {}): Indicator => ({ id: "k", name, pane: "overlay", kind: "line", style, meta, plot, v, ...more });
  const colors = ["#26a69a", "#ef5350"];
  const indicators = [
    entry("ha.open", "candle", [10, 11], { colors }),
    entry("ha.high", "candle", [12, 13]),
    entry("ha.low", "candle", [9, 10]),
    entry("ha.close", "candle", [11, 10]),
    entry("mark", "char", [9, 10], { plot: { ...plot, glyph: { char: "▲", at: "below" } } }),
    entry("move", "arrow", [1, -1]),
    entry("bg", "bgcolor", [1, null], { colors: ["#2962ff1a", null] }),
    entry("tint", "barcolor", [1, 1]),
  ];
  const series = toSeries(indicators);
  expect(series[0]!.ohlc).toEqual([[10, 11], [12, 13], [9, 10], [11, 10]]);
  expect(series[0]!.colors).toEqual(colors);
  expect(series[0]!.hidden).toBeUndefined();
  expect(series.slice(1, 4).map((one) => [one.hidden, one.ohlc])).toEqual([[true, undefined], [true, undefined], [true, undefined]]);
  expect(series[4]!.glyph).toEqual({ char: "▲", at: "below" });
  expect(series.map((one) => one.tag)).toEqual([undefined, undefined, undefined, undefined, undefined, false, false, false]);
  expect(indicators.map((one) => priceLike(one.style))).toEqual([true, true, true, true, true, false, false, false]);
  // A part out of order is no candle: nothing draws it.
  expect(toSeries([indicators[1]!, indicators[0]!, indicators[2]!, indicators[3]!]).some((one) => one.ohlc)).toBe(false);
});

test("a binding's labels, boxes and polylines ride its series, and a marker its mark", () => {
  const labels = [{ i: 1, y: 2, text: "a", yloc: "price" as const, color: "#2962ff", style: "label_down", textcolor: "#ffffff", size: "normal" as const, textalign: "center" as const }];
  const boxes = [{ i1: 0, top: 3, i2: 2, bottom: 1, border_color: null, border_width: 1, border_style: "solid" as const, extend: "none" as const, bg: "#2962ff33", text: "", text_color: "#000000", text_size: "auto" as const, text_halign: "center" as const, text_valign: "center" as const }];
  const polylines = [{ points: [[0, 1], [1, 2]] as [number, number][], curved: false, closed: false, line_color: "#2962ff", fill_color: null, line_style: "solid" as const, line_width: 1 }];
  const drawn = { ...valueless("overlay"), labels, boxes, polylines };
  const [shown, off] = toSeries([drawn, { ...drawn, id: "off", meta: meta({ show: { ...SHOWN, interval: false } }) }]);
  expect([shown!.labels, shown!.boxes, shown!.polylines]).toEqual([labels, boxes, polylines]);
  expect([off!.labels, off!.boxes, off!.polylines]).toEqual([undefined, undefined, undefined]);
  const mark = { shape: "triangle-up" as const, at: "below" as const };
  expect(toSeries([{ ...valueless("overlay"), valueless: undefined, style: "marker", plot: plot({ mark }) }])[0]!.mark).toEqual(mark);
});

test("volume prints two decimals and a narrow space before K, M or B, whole under a thousand", () => {
  expect(volume(22_620_000)).toBe("22.62 M");
  expect(volume(-1500)).toBe("-1.50 K");
  expect(volume(3.2e9)).toBe("3.20 B");
  expect(volume(999.4)).toBe("999");
  expect(volume(0)).toBe("0");
});

test("a strip whose plots state one unit prints its axis and legend values as a card does; none or two units, plain", () => {
  const plotted = (id: string, unit?: Unit): Indicator => ({
    id,
    name: id,
    v: [],
    plot: { title: id, color: "", offset: 0, width: 1, visible: true, ...(unit ? { unit } : {}) },
  });
  const usd = unitFormat([plotted("a", "usd")], [0], 0, String)!;
  expect(usd(16_702_012.75)).toBe("16.70\u202fM");
  expect(usd(-2_500)).toBe("\u22122.50\u202fK");
  expect(usd(0)).toBe("0.00");
  expect(unitFormat([plotted("a", "usd"), plotted("b")], [0, 0], 0, String)).toBeNull();
  expect(unitFormat([plotted("a", "usd"), plotted("b", "count")], [0, 0], 0, String)).toBeNull();
  expect(unitFormat([plotted("a", "usd"), plotted("b", "count")], [0, 1], 1, String)!(1_500)).toBe("1.50\u202fK");
  expect(unitFormat([plotted("a")], [0], 0, String)).toBeNull();
});

test("the style menu's Volume footprint is the first installed main layer a taji.footprint renderer draws", () => {
  const layer = (id: string, slot: "main" | "behind", renderer: string) => ({ id, label: id, product: id, renderer, slot, streams: true });
  const plugin = (id: string, layers: ReturnType<typeof layer>[], enabled = true) => ({ id, enabled, layers });
  const heat = plugin("a", [layer("a.heat", "behind", "taji.heatmap")]);
  expect(footprintLayer(undefined)).toBeNull();
  expect(footprintLayer([heat])).toBeNull();
  expect(footprintLayer([plugin("b", [layer("b.foot", "behind", "taji.footprint")])])).toBeNull();
  expect(footprintLayer([plugin("b", [layer("b.foot", "main", "taji.footprint")], false)])).toBeNull();
  expect(footprintLayer([heat, plugin("b", [layer("b.one", "main", "taji.footprint")]), plugin("c", [layer("c.two", "main", "taji.footprint")])])).toBe("b.one");
});
