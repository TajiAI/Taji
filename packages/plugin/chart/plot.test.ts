import { expect, test } from "bun:test";
import { columnsOf } from "../layer/rows";
import { fit, nearest, placeTip, plotOf, step, type Box, type ChartShapes } from "./plot";

test("fit: the largest of 22, 16, 12 and 10 px at which the stack fits its box less 6 by 4", () => {
  // "+1.23%" is 6 characters: 6 * 0.62 * 22 = 81.84 <= 100 - 6, and 2 lines * 1.25 * 22 = 55 <= 60 - 4
  expect(fit(["AAPL", "+1.23%"], 100, 60)).toEqual({ px: 22, lines: ["AAPL", "+1.23%"] });
  expect(fit(["AAPL", "+1.23%"], 87.83, 60)).toEqual({ px: 16, lines: ["AAPL", "+1.23%"] });
  expect(fit(["AAPL", "+1.23%"], 60, 60)).toEqual({ px: 12, lines: ["AAPL", "+1.23%"] });
  expect(fit(["AAPL", "+1.23%"], 60, 29)).toEqual({ px: 10, lines: ["AAPL", "+1.23%"] });
});

test("fit: a stack that fits at no size drops its last line and tries again; none where the first line does not fit at 10 px", () => {
  expect(fit(["AAPL", "+1.23%"], 60, 20)).toEqual({ px: 12, lines: ["AAPL"] });
  expect(fit(["AAPL", "+1.23%", "Technology"], 200, 36)).toEqual({ px: 12, lines: ["AAPL", "+1.23%"] });
  expect(fit(["AAPL"], 20, 40)).toBeNull();
  expect(fit(["AAPL"], 60, 16)).toBeNull();
});

// A, the tall tile on the left; B over C in the middle column; D on the right.
const A: Box = { x0: 0, y0: 0, x1: 100, y1: 80 };
const B: Box = { x0: 100.5, y0: 0, x1: 200, y1: 50 };
const C: Box = { x0: 100.5, y0: 50.5, x1: 200, y1: 100 };
const D: Box = { x0: 200.5, y0: 0, x1: 300, y1: 100 };

test("nearest: the aligned rect across the smallest gap in the pressed direction, ties by the nearer centre", () => {
  const tiles = [A, B, C, D];
  expect(nearest(tiles, 0, "right")).toBe(1);
  expect(nearest(tiles, 2, "left")).toBe(0);
  expect(nearest(tiles, 1, "down")).toBe(2);
  expect(nearest(tiles, 2, "up")).toBe(1);
  expect(nearest(tiles, 1, "right")).toBe(3);
  expect(nearest(tiles, 2, "right")).toBe(3);
});

test("nearest: none past the edge, an aligned rect over a nearer unaligned one, else the gap plus twice the offset", () => {
  expect(nearest([A, B, C, D], 1, "up")).toBe(-1);
  expect(nearest([A, B, C, D], 0, "left")).toBe(-1);
  const from: Box = { x0: 0, y0: 0, x1: 10, y1: 10 };
  const far: Box = { x0: 100, y0: 0, x1: 110, y1: 10 };
  const near: Box = { x0: 12, y0: 20, x1: 22, y1: 30 };
  expect(nearest([from, far, near], 0, "right")).toBe(1);
  const low: Box = { x0: 40, y0: 30, x1: 50, y1: 40 };
  expect(nearest([from, near, low], 0, "right")).toBe(1);
  // a centre to the right is not enough: the near edge must be past the far one
  const wide: Box = { x0: 5, y0: 20, x1: 60, y1: 30 };
  expect(nearest([from, wide], 0, "right")).toBe(-1);
});

test("placeTip: off the pointer, flipped and held inside the plot; beside a focused rect", () => {
  const plot = { w: 400, h: 300 };
  const tip = { w: 100, h: 60 };
  const at = (x: number, y: number): Box => ({ x0: x, y0: y, x1: x, y1: y });
  expect(placeTip(at(50, 50), tip, plot, false)).toEqual({ x: 62, y: 62 });
  expect(placeTip(at(350, 280), tip, plot, false)).toEqual({ x: 238, y: 208 });
  expect(placeTip(at(5, 5), { w: 500, h: 400 }, plot, false)).toEqual({ x: 0, y: 0 });
  expect(placeTip({ x0: 20, y0: 40, x1: 80, y1: 90 }, tip, plot, true)).toEqual({ x: 92, y: 40 });
  expect(placeTip({ x0: 250, y0: 280, x1: 350, y1: 300 }, tip, plot, true)).toEqual({ x: 138, y: 240 });
});

type Row = { symbol: string; change_pct: number; weight: number };
const rows = columnsOf(
  [
    { symbol: "AAPL", change_pct: 1.234, weight: 6.5 },
    { symbol: "XOM", change_pct: -0.5, weight: 1 },
  ],
  ["change_pct", "weight"],
  [],
  ["symbol"],
) as never;
const f64 = (...v: number[]) => Float64Array.from(v);
const u32 = (...v: number[]) => Uint32Array.from(v);
const units = { weight: "percent", change_pct: { unit: "percent", signed: true } } as const;

test("plotOf: rects meeting the plot are tiles; a boxed stack prints each set's cell by its unit and sign, in set order", () => {
  const box = { x: f64(0, 500), y: f64(0, 0), x1: f64(200, 600), y1: f64(100, 100), row: u32(0, 1) };
  const drawn = plotOf<Row>(
    { rects: { x0: box.x, y0: box.y, x1: box.x1, y1: box.y1, row: box.row, rgba: u32(0xff0000ff, 0x00ff00ff) }, labels: [{ ...box, column: "symbol" }, { ...box, column: "change_pct" }] },
    rows,
    units,
    { w: 300, h: 200 },
    String,
  );
  expect(drawn.tiles).toEqual([{ x0: 0, y0: 0, x1: 200, y1: 100, row: 0, rgba: 0xff0000ff }]);
  expect(drawn.labels).toEqual([{ x0: 0, y0: 0, x1: 200, y1: 100, lines: ["AAPL", "+1.23%"], px: 22, start: false }]);
});

test("plotOf: a start label is one line each, kept whole for the sheet to clip", () => {
  const drawn = plotOf<Row>({ labels: [{ x: f64(0), y: f64(0), x1: f64(30), y1: f64(18), row: u32(1), column: "symbol", align: "start" }] }, rows, units, { w: 300, h: 200 }, String);
  expect(drawn.labels).toEqual([{ x0: 0, y0: 0, x1: 30, y1: 18, lines: ["XOM"], px: null, start: true }]);
});

test("plotOf refuses circles, segments, a raster and more than 5,000 rects, and holds every answer to checkShapes", () => {
  const plot = (s: Parameters<typeof plotOf>[0]) => () => plotOf<Row>(s, rows, units, { w: 300, h: 200 }, String);
  const waits = (what: string) => `Chart draws up to 5,000 rects and their labels; ${what} waits for its GPU backend`;
  expect(plot({ circles: { x: f64(1), y: f64(1), rPx: Float32Array.from([2]), rgba: u32(1), row: u32(0) } })).toThrow(waits("circles"));
  expect(plot({ segments: [{ x0: f64(0), y0: f64(0), x1: f64(1), y1: f64(1), rgba: u32(1), row: u32(0), widthPx: 1 }] })).toThrow(waits("segments"));
  expect(plot({ raster: { x0: 0, x1: 1, y0: 0, y1: 1, w: 1, h: 1, value: Float32Array.from([0]), row: u32(0) } })).toThrow(waits("a raster"));
  const n = 5_001;
  const many = { x0: new Float64Array(n), x1: new Float64Array(n).fill(1), y0: new Float64Array(n), y1: new Float64Array(n).fill(1), rgba: new Uint32Array(n), row: new Uint32Array(n) };
  expect(plot({ rects: many })).toThrow(waits("5,001 rects"));
  const five = Object.fromEntries(Object.entries(many).map(([k, v]) => [k, v.subarray(1)])) as typeof many;
  expect(plot({ rects: five })).not.toThrow();
  expect(plot({ rects: { ...five, row: five.row.fill(2) } })).toThrow("rects: row 2 is past the 2 rows served");
});

const marked = (s: ChartShapes) => plotOf<Row>(s, rows, units, { w: 300, h: 200 }, String);
const points = (n: number) => new Float64Array(2 * n);

test("plotOf: lines, areas and bands are paths, bands under areas under lines, a non-finite pair a gap", () => {
  const { paths, tiles } = marked({
    lines: [{ points: f64(0, 0, 10, 5, NaN, 0, 30, 5), rgba: 0xff0000ff, dashed: true, label: "Spot" }],
    areas: [{ points: f64(0, 10, 20, 30), baseline: 100, rgba: 0x00ff0080, stroke: 0x00ff00ff, label: "Payoff" }],
    bands: [{ upper: f64(0, 1, 10, 2, 20, NaN), lower: f64(0, 8, 10, 9, 20, 9), rgba: 0x0000ff40 }],
  });
  expect(tiles).toEqual([]);
  expect(paths).toEqual([
    { d: "M0 1L10 2L10 9L0 8Z", fill: "#0000ff40", label: undefined },
    { d: "M0 10L20 30L20 100L0 100Z", fill: "#00ff0080", label: "Payoff" },
    { d: "M0 10L20 30", stroke: "#00ff00ff", width: 1.5 },
    { d: "M0 0L10 5M30 5h0", stroke: "#ff0000ff", width: 1.5, dashed: true, label: "Spot" },
  ]);
  expect(marked({ lines: [{ points: f64(NaN, NaN), rgba: 1, label: "Empty" }] }).paths).toEqual([]);
});

test("plotOf: scatter points meeting the plot are dot tiles boxed by their radius, after the rects", () => {
  const scatter = { x: f64(10, 500, NaN, 20), y: f64(10, 10, 10, 20), r: f64(2, 2, 2, 0), rgba: u32(1, 2, 3, 4), row: u32(1, 0, 0, 0) };
  const rect = { x0: f64(0), x1: f64(5), y0: f64(0), y1: f64(5), rgba: u32(9), row: u32(0) };
  expect(marked({ rects: rect, scatter }).tiles).toEqual([
    { x0: 0, y0: 0, x1: 5, y1: 5, row: 0, rgba: 9 },
    { x0: 8, y0: 8, x1: 12, y1: 12, row: 1, rgba: 1, dot: true },
  ]);
  expect(marked({ scatter: { x: f64(10), y: f64(10), rgba: u32(1), row: u32(0) } }).tiles[0]).toMatchObject({ x0: 6, x1: 14 });
});

test("step walks the points alone, in x order for left and right and y order for up and down, coincident ones too", () => {
  const rect = { x0: f64(0), x1: f64(100), y0: f64(0), y1: f64(100), rgba: u32(9), row: u32(0) };
  const { tiles } = marked({ rects: rect, scatter: { x: f64(30, 10, 10), y: f64(10, 30, 30), rgba: u32(1, 1, 1), row: u32(0, 0, 0) } });
  // tile 0 is the rect the points lie in
  expect([step(tiles, 2, "right"), step(tiles, 3, "right"), step(tiles, 1, "right"), step(tiles, 2, "left")]).toEqual([3, 1, -1, -1]);
  expect([step(tiles, 1, "down"), step(tiles, 2, "down"), step(tiles, 3, "down"), step(tiles, 1, "up")]).toEqual([2, 3, -1, -1]);
});

test("plotOf refuses more than 10,000 mark points in all, and uneven or unserved marks", () => {
  const scatter = (n: number) => ({ x: new Float64Array(n), y: new Float64Array(n), rgba: new Uint32Array(n), row: new Uint32Array(n) });
  const too = "Chart draws up to 10,000 points of lines, areas, bands and scatter; got 10,001";
  expect(() => marked({ lines: [{ points: points(10_000), rgba: 1 }] })).not.toThrow();
  expect(() => marked({ lines: [{ points: points(10_001), rgba: 1 }] })).toThrow(too);
  expect(() => marked({ areas: [{ points: points(5_000), baseline: 0, rgba: 1 }], bands: [{ upper: points(2_500), lower: points(2_500), rgba: 1 }], scatter: scatter(1) })).toThrow(too);
  expect(() => marked({ scatter: scatter(10_001) })).toThrow(too);
  expect(() => marked({ lines: [{ points: f64(1, 2, 3), rgba: 1 }] })).toThrow("Chart reads x, y pairs; a mark holds 3 numbers");
  expect(() => marked({ bands: [{ upper: points(2), lower: points(1), rgba: 1 }] })).toThrow("bands: upper has 2 points but lower has 1");
  expect(() => marked({ areas: [{ points: points(1), baseline: NaN, rgba: 1 }] })).toThrow("areas: baseline NaN is not a pixel");
  expect(() => marked({ scatter: { ...scatter(2), x: f64(1) } })).toThrow("scatter: x has 1 entries but row has 2");
  expect(() => marked({ scatter: { ...scatter(1), row: u32(2) } })).toThrow("scatter: row 2 is past the 2 rows served");
});
