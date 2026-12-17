import { expect, test } from "bun:test";
import { columnsOf } from "../layer/rows";
import { fit, nearest, placeTip, plotOf, type Box } from "./plot";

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
