import { expect, test } from "bun:test";
import { HEAT_PLUGIN, heatDepth, midAt, type DepthRow, type HeatSpec } from "../../../../ui/mock/app/heat";
import { checkShapes, NO_ROW, NOT_RECORDED, OUT_OF_BOOK, type Columns, type Input, type Shapes } from "../index";
import { heatmap } from "./heatmap";
import { entry, gradient, lut } from "./ramp";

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

/** `rows` with each row's `bid` and `ask` (NaN: null). */
const quoted = (rows: Record<string, unknown>, bid: number[], ask: number[]) => ({ ...rows, bid: Float64Array.from(bid), ask: Float64Array.from(ask) });
const at = (rows: Record<string, unknown>, view: View, pricePerPx: number) => ({ ...input(rows, view), lod: { msPerPx: 1000, pricePerPx } }) as Input<never>;
/** D4's kernel by hand, both ends replicated: `sigma` rows, taps to `round(2.5 sigma)` each way. */
const gaussian = (xs: number[], sigma: number) => {
  const reach = Math.round(2.5 * sigma);
  const wt = Array.from({ length: 2 * reach + 1 }, (_, k) => Math.exp(-((k - reach) ** 2) / (2 * sigma * sigma)));
  const sum = wt.reduce((a, b) => a + b, 0);
  return xs.map((_, r) => wt.reduce((v, wk, k) => v + wk * xs[Math.min(Math.max(r + k - reach, 0), xs.length - 1)]!, 0) / sum);
};
// Prices 0..20 a step of 1, padded 2 each side: texel t is the price t - 2, out of the book under 2 and over 22.
const ladder = Array.from({ length: 21 }, (_, k) => k);
const bookView = { x0: 0, x1: 1000, y0: -100, y1: 100 };
const o = OUT_OF_BOOK;

test("heatmap: rows under 15 px are smoothed inside each side", () => {
  const value = ladder.map((k) => (k === 5 ? 100 : k === 15 ? 40 : 1));
  // A row 4 px tall: sigma 5 / 4 rows.
  const v = col(build(at(quoted(columns([row(0, ladder, value)]), [10], [11]), bookView, 0.25)), 0);
  const want = [o, o, ...gaussian(value.slice(0, 11), 1.25), ...gaussian(value.slice(11), 1.25), o, o];
  v.forEach((x, t) => expect(x).toBeCloseTo(want[t]!, 4));
  expect(v[7]).toBeLessThan(100);
  expect(v[6]).toBeGreaterThan(1);
});

test("heatmap: a wall at the best bid adds nothing to any ask cell, and the spread's cells are untouched", () => {
  // Bid side 0..10, the wall at the bid; 11..13 the spread, not listed; ask side 14..20.
  const price = ladder.filter((k) => k <= 10 || k >= 14);
  const value = price.map((k) => (k === 10 ? 1000 : 1));
  const v = col(build(at(quoted(columns([row(0, price, value)]), [10], [14]), bookView, 0.25)), 0);
  expect(v.slice(13, 16)).toEqual([0, 0, 0]);
  expect(v.slice(16, 23)).toEqual(Array(7).fill(1));
  expect(v[12]).toBeLessThan(1000);
  expect(v[11]).toBeGreaterThan(1);
});

test("heatmap: rows 15 px or taller are not smoothed", () => {
  const value = ladder.map((k) => (k === 5 ? 100 : 1));
  const v = col(build(at(quoted(columns([row(0, ladder, value)]), [10], [11]), bookView, 1 / 15)), 0);
  expect(v).toEqual([o, o, ...value, o, o]);
});

test("heatmap: a row with no bid and ask is not smoothed; a null one leaves its side as served", () => {
  const value = ladder.map((k) => (k === 5 || k === 15 ? 100 : 1));
  const raw = [o, o, ...value, o, o];
  expect(col(build(at(columns([row(0, ladder, value)]), bookView, 0.25)), 0)).toEqual(raw);
  expect(col(build(at(quoted(columns([row(0, ladder, value)]), [NaN], [NaN]), bookView, 0.25)), 0)).toEqual(raw);
  const v = col(build(at(quoted(columns([row(0, ladder, value)]), [NaN], [11]), bookView, 0.25)), 0);
  expect(v.slice(0, 13)).toEqual(raw.slice(0, 13));
  expect(v[17]).toBeLessThan(100);
});

test("heatmap: a flat side stays flat to its ends", () => {
  const value = ladder.map((k) => (k <= 10 ? 5 : 9));
  // A row 1 px tall: sigma 5 rows, the cap's 12 taps each way past both ends of each side.
  const v = col(build(at(quoted(columns([row(0, ladder, value)]), [10], [11]), bookView, 1)), 0);
  v.slice(2, 23).forEach((x, t) => expect(x).toBeCloseTo(value[t]!, 5));
});

test("heatmap: an append's raster equals a build's on the same rows", () => {
  const touch = (rs: Omit<DepthRow, "ts_ms">[]) => {
    const bids = rs.map((r) => Math.floor(midAt(spec, r.ts_utc) / spec.tick) * spec.tick);
    return quoted(columns(rs), bids, bids.map((b) => b + spec.tick));
  };
  const was = build(input(touch(day.slice(0, 100)), dayView, dayRead));
  const rows = touch(day);
  const whole = build(input(rows, dayView, dayRead));
  // The rows are a tick tall at 0.25 a px: smoothed.
  expect(whole).not.toEqual(build(input(columns(day), dayView, dayRead)));
  expect(heatmap.append!(was, input(rows, dayView, dayRead), 100)).toEqual({ first: 109, last: 119 });
  expect(was).toEqual(whole);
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

test("ramp: thermal runs dark to white-hot, opaque, rising in luminance through the upper cut-off (entry 230) to the top", () => {
  const t = lut("thermal", tokens);
  const at = (i: number) => [...t.slice(i * 4, i * 4 + 4)];
  expect(at(0)).toEqual([0x0a, 0x11, 0x28, 255]);
  expect(at(255)).toEqual([0xff, 0xf1, 0xd6, 255]);
  const lum = [0, 64, 128, 191, 217, 230, 255].map((i) => luminance(...(at(i).slice(0, 3) as [number, number, number])));
  for (let k = 1; k < lum.length; k++) expect(lum[k]!).toBeGreaterThan(lum[k - 1]!);
  expect(() => lut("ember" as never, tokens)).toThrow("mono, thermal or slate");
});

test("ramp: slate is opaque from a dark steel-blue floor at or under the lower cut-off, through cyan, to red at the view's largest", () => {
  const t = lut("slate", tokens);
  const at = (i: number) => [...t.slice(i * 4, i * 4 + 4)];
  expect(at(0)).toEqual([0x13, 0x29, 0x3a, 255]);
  expect(at(140)).toEqual([0x3f, 0xa3, 0xcf, 255]);
  expect(at(255)).toEqual([0xe8, 0x28, 0x0a, 255]);
  const [r, , b] = at(0);
  expect(b! > r!).toBe(true);
  expect(luminance(...(at(0).slice(0, 3) as [number, number, number]))).toBeLessThan(0.025);
});

test("ramp: a size at or under the lower cut-off draws at the floor; no size draws nothing", () => {
  expect(entry(5, 10, 100, 200, "linear")).toBe(0);
  expect(entry(10, 10, 100, 200, "linear")).toBe(0);
  expect(entry(0, 10, 100, 200, "linear")).toBe(-1);
  expect(entry(-3, 10, 100, 200, "linear")).toBe(-1);
  expect(entry(NOT_RECORDED, 0, 100, 200, "sqrt")).toBe(-1);
  expect(entry(OUT_OF_BOOK, 0, 100, 200, "sqrt")).toBe(-1);
});

test("ramp: the cut-offs span entries 0 to 230, the sizes over the upper one the last tenth up to the view's largest", () => {
  expect(entry(55, 10, 100, 200, "linear")).toBe(Math.round(255 * 0.9 * 0.5));
  expect(entry(100, 10, 100, 200, "linear")).toBe(230);
  expect(entry(200, 10, 100, 200, "linear")).toBe(255);
  expect(entry(150, 10, 100, 200, "linear")).toBe(Math.round(255 * 0.95));
  expect(entry(300, 10, 100, 200, "linear")).toBe(255);
  expect(entry(150, 10, 100, 100, "linear")).toBe(230);
  expect(entry(25, 0, 100, 100, "sqrt")).toBe(Math.round(255 * 0.9 * 0.5));
  expect(entry(25, 0, 100, 100, "log")).toBeGreaterThan(entry(25, 0, 100, 100, "sqrt"));
});

test("ramp: a wall is hotter than a bulk size: with cut-offs 56 and 1220 and a largest 2000 on log, 505 sits under 230 and 2000 at 255", () => {
  expect(entry(505, 56, 1220, 2000, "log")).toBeLessThan(230);
  expect(entry(2000, 56, 1220, 2000, "log")).toBe(255);
});

test("ramp: the legend's gradient is nine evenly spaced entries of the table the pixels use", () => {
  const key = gradient("thermal", tokens);
  const stops = key.match(/#[0-9a-f]{8}/g)!;
  expect(key.startsWith("linear-gradient(to right, ")).toBe(true);
  expect(stops).toHaveLength(9);
  expect(stops[0]).toBe("#0a1128ff");
  expect(stops[8]).toBe("#fff1d6ff");
  const t = lut("thermal", tokens);
  const i = Math.round(255 / 2) * 4;
  expect(stops[4]).toBe(`#${[...t.slice(i, i + 4)].map((v) => v.toString(16).padStart(2, "0")).join("")}`);
  expect(gradient("mono", tokens)).toContain("#e5e6e80f");
});

test("ramp: log is the default scale because a bulk cell next to a wall stays visible on it", () => {
  expect(entry(125, 51, 2000, 2000, "log")).toBeGreaterThan(2 * entry(125, 51, 2000, 2000, "sqrt"));
});

test("the mock plugin's heatmap layer declares the manifest's rows and defaults: thermal, log, 96, 15", () => {
  const style = HEAT_PLUGIN.layers.find((l) => l.renderer === "taji.heatmap")!.style!;
  expect(Object.fromEntries(style.map((s) => [s.name, s.default]))).toEqual({ ramp: "thermal", scale: "log", upper_percentile: 96, lower_percentile: 15 });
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

test("heatmap: the note leads with the newest row's feed where it is not live", () => {
  const view = { x0: 1_790_000_001_500, x1: 1_790_000_005_000, y0: 0, y1: 1000 };
  const bare = columns([row(1_790_000_000, [100], [5]), row(1_790_000_001, [100], [6])]);
  const since = "since Mon, Sep 21 · 10:13 AM";
  expect(build(input({ ...bare, feed: ["stale", "lost"] }, view)).note).toBe(`Feed lost · ${since}`);
  expect(build(input({ ...bare, feed: ["lost", "stale"] }, view)).note).toBe(`Stale · ${since}`);
  expect(build(input({ ...bare, feed: ["", "behind"] }, view)).note).toBe(`Feed behind · ${since}`);
  expect(build(input({ ...bare, feed: ["lost", ""] }, view)).note).toBe(since);
});

test("heatmap: the note names the newest row's missing venues after the venues, where set", () => {
  const view = { x0: 1_790_000_001_500, x1: 1_790_000_005_000, y0: 0, y1: 1000 };
  const bare = columns([row(1_790_000_000, [100], [5]), row(1_790_000_001, [100], [6])]);
  const since = "since Mon, Sep 21 · 10:13 AM";
  const venues = ["alpha, beta, gamma", "alpha, beta, gamma"];
  expect(build(input({ ...bare, venues, missing: ["", "gamma"] }, view)).note).toBe(`alpha, beta, gamma · without gamma · ${since}`);
  expect(build(input({ ...bare, venues, missing: ["gamma", ""] }, view)).note).toBe(`alpha, beta, gamma · ${since}`);
  expect(build(input({ ...bare, venues: ["alpha", "alpha"], missing: ["beta, gamma", "beta, gamma"] }, view)).note).toBe(`alpha · without beta, gamma · ${since}`);
});
