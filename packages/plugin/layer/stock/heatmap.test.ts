import { expect, test } from "bun:test";
import { HEAT_PLUGIN, heatDepth, type DepthRow, type HeatSpec } from "../../../../ui/mock/app/heat";
import { checkShapes, NO_ROW, NOT_RECORDED, OUT_OF_BOOK, type Columns, type Input, type Shapes } from "../index";
import { heatmap } from "./heatmap";
import { entry, lut } from "./ramp";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xe5e6e8ff, accent: 0xffd700ff, muted: 0x808080ff };
const lod = { msPerPx: 1000, pricePerPx: 0.25 };
type View = Input<never>["view"];

const columns = (rs: Omit<DepthRow, "ts_ms">[], withStep = true) => {
  const rows = {
    length: rs.length,
    ts_utc: Float64Array.from(rs, (r) => r.ts_utc),
    span_ms: Float64Array.from(rs, (r) => r.span_ms),
    price: rs.map((r) => Float64Array.from(r.price)),
    value: rs.map((r) => Float64Array.from(r.value)),
  } as Record<string, unknown>;
  if (withStep) rows.step = Float64Array.from(rs, (r) => r.step);
  return rows;
};
const input = (rows: Record<string, unknown>, view: View, read: Input<never>["read"] = null) => ({ rows, units: {}, view, lod, style: {}, tokens, zone: "America/New_York", read }) as unknown as Input<never>;
const row = (t: number, price: number[], value: number[], step = 1) => ({ ts_utc: t, span_ms: 1000, step, price, value });
const build = (i: Input<never>) => heatmap.build(i) as Shapes;
/** Column `c` of the raster, texel rows bottom up. */
const col = (s: Shapes, c: number) => Array.from({ length: s.raster!.h }, (_, r) => s.raster!.value[r * s.raster!.w + c]);

test("heatmap: without a step column it throws, naming it", () => {
  expect(() => heatmap.build(input(columns([row(0, [1], [1])], false), { x0: 0, x1: 1000, y0: 0, y1: 10 }))).toThrow("taji.heatmap needs a `step` column: a cell's height in price");
});

test("heatmap: a column a row from the first row in view to view.x1; texel rows the price extent padded 10% each side", () => {
  const rows = columns([row(0, [100, 101], [5, 6]), row(1, [100, 110], [7, 8]), row(2, [100], [9])]);
  const s = build(input(rows, { x0: 1500, x1: 5000, y0: 0, y1: 1000 }));
  // From row 1 (it covers 1,000 to 2,000 ms); 4 columns to 5,000 ms. Extent 100..110 padded 1 each side: steps 99..111.
  expect(s.raster).toMatchObject({ x0: 1000, x1: 5000, w: 4, h: 13, y0: 98.5, y1: 111.5 });
  expect([...s.raster!.row]).toEqual([1, 2, NO_ROW, NO_ROW]);
  expect(col(s, 0)).toEqual([OUT_OF_BOOK, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, OUT_OF_BOOK]);
  expect(col(s, 1)).toEqual([OUT_OF_BOOK, 9, ...Array(11).fill(OUT_OF_BOOK)]);
  expect(col(s, 2)).toEqual(Array(13).fill(0));
  checkShapes(s, rows as Columns<unknown>);
});

test("heatmap: a column inside read with no row is not recorded; outside read or past the newest row it is 0", () => {
  const rows = columns([row(0, [10], [1]), row(1, [10], [1]), row(4, [10], [1]), row(6, [10], [1])]);
  const s = build(input(rows, { x0: 0, x1: 8000, y0: 0, y1: 20 }, { from: 0, to: 3000 }));
  const top = [...s.raster!.row].map((_, c) => col(s, c)[0]);
  expect(top).toEqual([1, 1, NOT_RECORDED, 0, 1, 0, 1, 0]);
  expect(col(s, 2).every((v) => v === NOT_RECORDED)).toBe(true);
  expect(col(build(input(rows, { x0: 0, x1: 8000, y0: 0, y1: 20 })), 2)[0]).toBe(0);
});

test("heatmap: a recorded column's texels outside the prices its rows list are out of the book, not 0", () => {
  const book = (from: number) => Array.from({ length: 10 }, (_, k) => from + k);
  // The second book's prices shift up 5 steps: 10..19, then 15..24.
  const rows = columns([row(0, book(10), Array(10).fill(3)), row(1, book(15), Array(10).fill(4))]);
  const s = build(input(rows, { x0: 0, x1: 2000, y0: 0, y1: 100 }));
  // Extent 10..24 padded 1.4 each side: steps 9..25, texel t the price 9 + t.
  expect(s.raster).toMatchObject({ w: 2, h: 17 });
  const o = OUT_OF_BOOK;
  expect(col(s, 0)).toEqual([o, ...Array(10).fill(3), o, o, o, o, o, o]);
  expect(col(s, 1)).toEqual([o, o, o, o, o, o, ...Array(10).fill(4), o]);
  checkShapes(s, rows as Columns<unknown>);
});

test("heatmap: past 1,000 price steps a texel holds n steps, the max of its cells, out of the book where none is listed", () => {
  const price = Array.from({ length: 2001 }, (_, k) => k);
  const value = price.map((k) => k % 7);
  const s = build(input(columns([row(0, price, value)]), { x0: 0, x1: 1000, y0: 0, y1: 2000 }));
  // 2,000 padded by 200 each side: 2,401 steps, 3 a texel.
  expect(s.raster!.h).toBe(801);
  const v = col(s, 0);
  const cell = (k: number) => (k >= 0 && k <= 2000 ? k % 7 : OUT_OF_BOOK);
  for (const r of [0, 66, 67, 400, 733, 734, 800]) expect(v[r]).toBe(Math.max(cell(r * 3 - 200), cell(r * 3 - 199), cell(r * 3 - 198)));
});

test("heatmap: at most 4,000 columns; prices outside the view are not drawn; no row in view builds no raster", () => {
  const rows = columns(Array.from({ length: 5000 }, (_, t) => row(t, [5, 50], [1, 2])));
  const s = build(input(rows, { x0: 0, x1: 5_000_000, y0: 0, y1: 20 }));
  expect(s.raster!.w).toBe(4000);
  expect(s.raster!.x1).toBe(4_000_000);
  expect(s.raster!.y1).toBeLessThan(50);
  expect(build(input(rows, { x0: 6_000_000, x1: 7_000_000, y0: 0, y1: 20 })).raster).toBeUndefined();
});

const spec: HeatSpec = { seed: 7, mid0: 6000, tick: 0.25, half: 40, from: 1_800_000_000, to: 1_800_000_120, gaps: [[1_800_000_030, 1_800_000_040]], shut: [], rate: 4 };
const day = heatDepth(spec, spec.from, spec.to);
// Inside every row's book, so the extent is the view's whatever rows are built.
const dayView = { x0: spec.from * 1000, x1: (spec.from + 150) * 1000, y0: Math.max(...day.map((r) => r.price[0]!)), y1: Math.min(...day.map((r) => r.price.at(-1)!)) };
const dayRead = { from: spec.from * 1000, to: (spec.from + 150) * 1000 };

test("heatmap: the generator's book builds a raster that passes the contract, its recorder gap not recorded", () => {
  const rows = columns(day);
  const s = build(input(rows, dayView, dayRead));
  checkShapes(s, rows as Columns<unknown>);
  expect(s.raster!.w).toBe(150);
  expect(col(s, 35).every((v) => v === NOT_RECORDED)).toBe(true);
  expect(col(s, 20).some((v) => v > 0)).toBe(true);
  expect(col(s, 130).every((v) => v === 0)).toBe(true);
});

test("heatmap: append rewrites the last built column and writes each new row, as a whole build would", () => {
  const was = build(input(columns(day.slice(0, 100)), dayView, dayRead));
  const forming = day[99]!;
  // Row 99 (second 109: the gap holds 10) was a forming column; its final row replaces it, then 10 more arrive.
  const rows = columns([...day.slice(0, 99), { ...forming, value: forming.value.map((v) => v + 1) }, ...day.slice(100)]);
  expect(heatmap.append!(was, input(rows, dayView, dayRead), 100)).toEqual({ first: 109, last: 119 });
  expect(was).toEqual(build(input(rows, dayView, dayRead)));
});

test("heatmap: append asks a whole build when a new price leaves the extent or a column passes w", () => {
  const rows = [row(0, [10, 12], [1, 1]), row(1, [10, 12], [1, 1])];
  const view = { x0: 0, x1: 3000, y0: 0, y1: 100 };
  const was = () => build(input(columns(rows), view));
  expect(heatmap.append!(was(), input(columns([...rows, row(2, [10, 40], [1, 1])]), view), 2)).toBeNull();
  expect(heatmap.append!(was(), input(columns([...rows, row(3, [10], [1])]), view), 2)).toBeNull();
  expect(heatmap.append!(was(), input(columns([...rows, row(2, [10], [1])]), view), 2)).toEqual({ first: 1, last: 2 });
});

test("ramp: mono is the ink from alpha 0.06 to 0.92", () => {
  const m = lut("mono", tokens);
  expect(m).toHaveLength(1024);
  expect([...m.slice(0, 4)]).toEqual([0xe5, 0xe6, 0xe8, Math.round(0.06 * 255)]);
  expect([...m.slice(1020)]).toEqual([0xe5, 0xe6, 0xe8, Math.round(0.92 * 255)]);
});

const luminance = (r: number, g: number, b: number) => {
  const lin = (c: number) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
};

test("ramp: thermal runs blue to red, opaque, rising in luminance and never over 0.20", () => {
  const t = lut("thermal", tokens);
  const at = (i: number) => [...t.slice(i * 4, i * 4 + 4)];
  expect(at(0)).toEqual([0x1a, 0x2f, 0x6b, 255]);
  expect(at(255)).toEqual([0xe0, 0x3c, 0x1e, 255]);
  const lum = [0, 64, 128, 191, 255].map((i) => luminance(...(at(i).slice(0, 3) as [number, number, number])));
  for (let k = 1; k < lum.length; k++) expect(lum[k]!).toBeGreaterThan(lum[k - 1]!);
  for (let i = 0; i < 256; i++) expect(luminance(...(at(i).slice(0, 3) as [number, number, number]))).toBeLessThanOrEqual(0.2);
  expect(() => lut("ember" as never, tokens)).toThrow("mono or thermal");
});

test("ramp: at or under the lower cut-off draws nothing, at or over the upper the top entry; sqrt and log bend between", () => {
  expect(entry(NOT_RECORDED, 0, 100, "sqrt")).toBe(-1);
  expect(entry(10, 10, 100, "linear")).toBe(-1);
  expect(entry(100, 10, 100, "linear")).toBe(255);
  expect(entry(55, 10, 100, "linear")).toBe(128);
  expect(entry(25, 0, 100, "sqrt")).toBe(128);
  expect(entry(25, 0, 100, "log")).toBeGreaterThan(entry(25, 0, 100, "sqrt"));
});

test("ramp: log is the default scale because a bulk cell next to a wall stays visible on it", () => {
  expect(entry(125, 51, 2000, "log")).toBeGreaterThan(2 * entry(125, 51, 2000, "sqrt"));
});

test("the mock plugin's heatmap layer declares the stock defaults: thermal, log, opacity 1", () => {
  const style = HEAT_PLUGIN.layers.find((l) => l.renderer === "taji.heatmap")!.style;
  expect(Object.fromEntries(style.filter((s) => ["ramp", "scale", "opacity"].includes(s.name)).map((s) => [s.name, s.default]))).toEqual({ ramp: "thermal", scale: "log", opacity: 1 });
});

test("heatmap: the note is the newest venues and levels the rows state and the earliest instant held, each part only where served", () => {
  const view = { x0: 1_790_000_001_500, x1: 1_790_000_005_000, y0: 0, y1: 1000 };
  const rows = { ...columns([row(1_790_000_000, [100], [5]), row(1_790_000_001, [100], [6]), row(1_790_000_002, [100], [7])]), levels: Float64Array.of(10, 20, NaN), venues: ["CME", "CME, ICE", ""] };
  const since = "since Mon, Sep 21 · 10:13 AM";
  // The first row lies before the view's x0 and still dates the note.
  expect(build(input(rows, view)).note).toBe(`CME, ICE · 20 levels · ${since}`);
  const bare = columns([row(1_790_000_000, [100], [5])]);
  expect(build(input(bare, view)).note).toBe(since);
  expect(build(input({ ...bare, venues: ["CME"] }, view)).note).toBe(`CME · ${since}`);
  expect(build(input({ ...bare, levels: Float64Array.of(5) }, view)).note).toBe(`5 levels · ${since}`);
  expect(build(input(columns([]), view)).note).toBeUndefined();
});

test("the mock plugin's book and print sizes are contracts, so the legend's cut-offs read as sizes, not dollars", () => {
  const unit = (product: string, name: string) => (HEAT_PLUGIN.products.find((p) => p.product === product)!.columns.find((c) => c.name === name) as { unit?: string }).unit;
  expect([unit("taji-orderflow.depth", "value"), unit("taji-orderflow.prints", "size")]).toEqual(["contracts", "contracts"]);
});
