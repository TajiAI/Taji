import { expect, test } from "bun:test";
import type { Visibility } from "./acts";
import { admits, barsPattern, textOf, visibleOn, FIB_LEVELS, forecast, huesFor, LABELLED, notePoints, POINTS, pointsOf, rangeReadout, screenAngle, shapeOf, tagsOf, timeSpan, type Drawing, type DrawingTool } from "./drawings";
import type { Row } from "@taji/plugin";
import type { DrawingValue } from "./figures";
import { fitOf, type Point } from "./objects";

const HUES = { level: () => undefined, up: "up", down: "down" };
const EDGE = { i0: 0, i1: 100, p0: 0, p1: 1000 };
const fmt = (p: number) => p.toFixed(2);
const drawing = (tool: DrawingTool, points: Point[], more: Partial<Drawing> = {}): Drawing => ({
  id: "d",
  label: null,
  color: "#dbdbdb",
  opacity: 1,
  dashed: false,
  width: 1,
  kind: "drawing",
  tool,
  points,
  levels: FIB_LEVELS,
  fit: [],
  r: null,
  ...more,
});
/** Hourly bars from t=0, closes as given, volume 1000 each. */
const bars = (closes: number[]): Row[] => closes.map((c, i) => ({ t: i * 3600, o: c, h: c, l: c, c, v: 1000 }));

test("a measure reads the words: change, percent, ticks; bars and span; volume between", () => {
  const rows = bars(Array.from({ length: 30 }, () => 100));
  const up = rangeReadout(rows, { i: 2, price: 100 }, { i: 26, price: 102.5 }, 0.01, fmt);
  expect(up).toEqual({ price: "2.50 (2.50%) 250", time: "24 bars, 1d", vol: "Vol 25.00 K" });
  const down = rangeReadout(rows, { i: 10, price: 200 }, { i: 7, price: 190 }, 0.5, fmt);
  expect(down).toEqual({ price: "−10.00 (−5.00%) −20", time: "−3 bars, −3h", vol: "Vol 4.00\u202fK" });
});

test("a time span leaves out the zero units", () => {
  expect(timeSpan(0)).toBe("0m");
  expect(timeSpan(90061)).toBe("1d 1h 1m 1s");
  expect(timeSpan(7200)).toBe("2h");
  expect(timeSpan(-3660)).toBe("−1h 1m");
});

test("a parallel channel's second line is the first moved to its third point, its midline dashed", () => {
  const o = drawing("parallel_channel", [
    { i: 0, price: 10 },
    { i: 10, price: 20 },
    { i: 5, price: 25 },
  ]);
  const { segs, fills } = shapeOf(o, EDGE, HUES);
  expect(segs.map((s) => [s.a.price, s.b.price, !!s.dashed])).toEqual([
    [10, 20, false],
    [20, 30, false],
    [15, 25, true],
  ]);
  expect(fills).toHaveLength(1);
});

test("a disjoint channel's second line starts at the second point's time on the third's price, mirroring the first's move", () => {
  const o = drawing("disjoint_channel", [
    { i: 0, price: 10 },
    { i: 10, price: 20 },
    { i: 4, price: 50 },
  ]);
  expect(shapeOf(o, EDGE, HUES).segs[1]).toEqual({ a: { i: 10, price: 50 }, b: { i: 0, price: 60 } });
});

test("a flat top/bottom draws its level across the trend's span", () => {
  const o = drawing("flat_top_bottom", [
    { i: 2, price: 10 },
    { i: 8, price: 20 },
    { i: 5, price: 30 },
  ]);
  expect(shapeOf(o, EDGE, HUES).segs[1]).toEqual({ a: { i: 2, price: 30 }, b: { i: 8, price: 30 } });
});

test("lines: a horizontal ray runs to the window's edge, a cross line spans both axes", () => {
  expect(shapeOf(drawing("horizontal_ray", [{ i: 40, price: 7 }]), EDGE, HUES).segs).toEqual([{ a: { i: 40, price: 7 }, b: { i: 100, price: 7 } }]);
  const cross = shapeOf(drawing("cross_line", [{ i: 40, price: 7 }]), EDGE, HUES).segs;
  expect(cross.map((s) => [s.a.i, s.a.price, s.b.i, s.b.price])).toEqual([
    [0, 7, 100, 7],
    [40, 0, 40, 1000],
  ]);
  expect(screenAngle(0, 100, 100, 0)).toBeCloseTo(45, 9);
});

test("fib extension levels project the first move from the third point; a fib channel offsets the trend by the third", () => {
  const ext = drawing("trend_based_fib_extension", [{ i: 0, price: 100 }, { i: 10, price: 110 }, { i: 20, price: 105 }], { levels: [0, 0.618, 1] });
  expect(shapeOf(ext, EDGE, HUES).segs.slice(0, 3).map((s) => s.a.price)).toEqual([105, 105 + 6.18, 115]);
  const channel = drawing("fib_channel", [{ i: 0, price: 100 }, { i: 10, price: 110 }, { i: 5, price: 125 }], { levels: [0, 0.5, 1] });
  expect(shapeOf(channel, EDGE, HUES).segs.map((s) => s.a.price)).toEqual([100, 110, 120]);
});

test("fib levels take the level colours only while the drawing keeps the default colour", () => {
  const palette = { hline: "#dbdbdb", up: "#0f0", down: "#f00", fib: { "0.236": "#f00", "0.618": "#0f0" } };
  expect(huesFor("#DBDBDB", palette).level(0.236)).toBe("#f00");
  expect(huesFor("#123456", palette).level(0.236)).toBeUndefined();
});

test("a date-and-price range's readout sits above going up in the up colour, below going down in the down", () => {
  const rows = bars(Array.from({ length: 30 }, () => 100));
  const up = tagsOf(drawing("date_and_price_range", [{ i: 0, price: 100 }, { i: 10, price: 110 }]), rows, 0.01, fmt, HUES);
  expect(up).toEqual([{ at: { i: 5, price: 110 }, side: "above", rows: ["10.00 (10.00%) 1000", "10 bars, 10h", "Vol 11.00 K"], color: "up" }]);
  const down = tagsOf(drawing("price_range", [{ i: 0, price: 100 }, { i: 10, price: 90 }]), rows, 0.01, fmt, HUES);
  expect(down[0]!.side).toBe("below");
  expect(down[0]!.color).toBe("down");
  expect(down[0]!.rows).toEqual(["−10.00 (−10.00%) −1000"]);
});

/** The kernel's `drawings/values` row for a computed tool over `rows` (its figures made up, its span the rows'). */
function kernelRow(tool: DrawingTool, rows: Row[]): DrawingValue | undefined {
  const [from, to] = [rows[10]!.t, rows.at(-1)!.t];
  const profile = { low: 95, row_height: 1, up: [1, 2, 3], down: [1, 0, 2], poc: 2, poc_price: 97.5, value_area: [1, 2] as [number, number], val: 96, vah: 98 };
  if (tool === "regression_trend") return { id: "r", tool, from, to, base: [100, 101], upper: [102, 103], lower: [98, 99], pearson_r: 0.5 };
  if (tool === "anchored_vwap") return { id: "v", tool, from, to, t: rows.slice(10).map((one) => one.t), v: rows.slice(10).map((one) => one.c) };
  if (tool === "fixed_range_volume_profile" || tool === "anchored_volume_profile") return { id: "p", tool, from, to, profile };
  return undefined;
}

test("every tool draws: a shape, or for the text kinds a label, at its fewest points", () => {
  const rows = bars(Array.from({ length: 60 }, (_, i) => 100 + 10 * Math.sin(i / 5)));
  const edge = { ...EDGE, px: 8, py: 2 };
  for (const tool of Object.keys(POINTS) as DrawingTool[]) {
    const { n } = pointsOf(tool);
    const points = Array.from({ length: n }, (_, k) => ({ i: 10 + 6 * k, price: k % 2 ? 110 : 95 }));
    const o = drawing(tool, points, { label: LABELLED.has(tool) ? "Words" : null, ...fitOf(rows, tool, points, kernelRow(tool, rows)) });
    const hues = huesFor(o.color, { hline: "#dbdbdb", up: "up", down: "down", fib: {} });
    const shape = shapeOf(o, edge, hues);
    const tags = tagsOf(o, rows, 0.01, fmt, hues, edge);
    expect({ tool, drawn: shape.segs.length + shape.fills.length + tags.length > 0 }).toEqual({ tool, drawn: true });
  }
});

test("a tool takes its own count of points; brushes, paths and polylines take more", () => {
  expect(admits("pitchfork", 3)).toBe(true);
  expect(admits("pitchfork", 4)).toBe(false);
  expect(admits("brush", 2) && admits("brush", 40)).toBe(true);
  expect(admits("polyline", 2)).toBe(false);
  expect(pointsOf("head_and_shoulders")).toEqual({ n: 7, more: false });
});

test("a bars pattern copies the span's highs and lows, moved to its first point", () => {
  const rows: Row[] = [
    { t: 0, o: 10, h: 12, l: 8, c: 10, v: 100 },
    { t: 1, o: 20, h: 22, l: 18, c: 20, v: 300 },
  ];
  expect(barsPattern(rows, { i: 0, price: 15 }, { i: 1, price: 0 })).toEqual([
    { i: 0, price: 17 },
    { i: 0, price: 13 },
    { i: 1, price: 27 },
    { i: 1, price: 23 },
  ]);
});

test("a forecast succeeds once a bar reaches its target by the target's bar, fails after, and waits before", () => {
  const rows = [100, 101, 103, 102].map((h, k) => ({ t: k * 86400, o: 100, h, l: 99, c: 100, v: 1 }));
  expect(forecast(rows, { i: 0, price: 100 }, { i: 2, price: 103 }).status).toBe("success");
  expect(forecast(rows, { i: 0, price: 100 }, { i: 3, price: 104 }).status).toBe("failure");
  expect(forecast(rows, { i: 0, price: 100 }, { i: 6, price: 104 })).toEqual({ status: null, span: "6d" });
});

test("a note's and callout's rows default to the kernel's", () => {
  expect(textOf({ tool: "callout", color: "#0097a7" })).toMatchObject({ color: "#ffffff", size: 14, background: "#0097a7b3", border: "#0097a7", border_width: 2, wrap: false });
  expect(textOf({ tool: "note", color: "#0097a7" })).toMatchObject({ color: "#dbdbdb", background: "#2e2e2e", border: null });
  const kept = { ...textOf({ tool: "note", color: "#000000" }), size: 20 };
  expect(textOf({ tool: "note", color: "#0097a7", text: kept })).toBe(kept);
});

test("a drawing kept to some intervals shows only on them", () => {
  const all: Visibility = { ticks: true, seconds: [1, 59], minutes: [1, 59], hours: [1, 24], days: [1, 366], weeks: [1, 52], months: [1, 12], ranges: true };
  const v: Visibility = { ...all, minutes: [5, 15], hours: null };
  expect(visibleOn(null, "1m")).toBe(true);
  expect(visibleOn(v, "5m")).toBe(true);
  expect(visibleOn(v, "1m")).toBe(false);
  expect(visibleOn(v, "30m")).toBe(false);
  expect(visibleOn(v, "1h")).toBe(false);
  expect(visibleOn(v, "D")).toBe(true);
  expect(visibleOn({ ...all, months: [1, 6] }, "Y")).toBe(false);
  expect(visibleOn(v, "5s")).toBe(true);
  expect(visibleOn({ ...all, seconds: [10, 30] }, "5s")).toBe(false);
  expect(visibleOn({ ...all, seconds: [10, 30] }, "15s")).toBe(true);
  expect(visibleOn({ ...all, seconds: null }, "15s")).toBe(false);
});

test("a note lands in one click: its label 5 bars right of the anchor at its price, at any zoom", async () => {
  const { drawnOf } = await import("./tool");
  expect(drawnOf("note")).toBeUndefined();
  expect(drawnOf("callout")).toEqual({ n: 2, more: false });
  expect(notePoints({ i: 10, price: 5 })).toEqual([{ i: 10, price: 5 }, { i: 15, price: 5 }]);
  expect(notePoints({ i: 221, price: 7573.8 })).toEqual([{ i: 221, price: 7573.8 }, { i: 226, price: 7573.8 }]);
});

test("a note's label and leg at the defaults: rgb(46,46,46), a border 1 px when on, its leg in the ink hue", () => {
  const rows = textOf({ tool: "note", color: "#dbdbdb" });
  expect(rows).toMatchObject({ background: "#2e2e2e", border: null, border_width: 1, color: "#dbdbdb", size: 14, wrap: false });
  expect(textOf({ tool: "callout", color: "#d8b46a" }).border_width).toBe(2);
});
