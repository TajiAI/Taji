import { expect, test } from "bun:test";
import { NO_ROW, NOT_RECORDED, OUT_OF_BOOK, type Shapes } from "@taji/plugin/layer";
import { cutoffs, recut, stepped } from "./cut";

type Raster = NonNullable<Shapes["raster"]>;
/** A `w` by `h` raster over x 0..w and y 0..h, one unit a texel. */
const raster = (w: number, h: number, value: (c: number, r: number) => number): Raster => {
  const v = new Float32Array(w * h);
  for (let r = 0; r < h; r++) for (let c = 0; c < w; c++) v[r * w + c] = value(c, r);
  return { x0: 0, x1: w, y0: 0, y1: h, w, h, value: v, row: new Uint32Array(w).fill(NO_ROW) };
};

const all = { x0: 0, x1: 10, y0: 0, y1: 10 };

test("a full book cuts at its 15th and 96th percentiles, and top the largest", () => {
  const r = raster(10, 10, (c, row) => row * 10 + c + 1);
  expect(cutoffs(r, all)).toEqual({ lo: 16, hi: 97, top: 100 });
  expect(cutoffs(r, all, 50, 90)).toEqual({ lo: 51, hi: 91, top: 100 });
});

test("only the texels the visible view covers count", () => {
  const r = raster(10, 10, (c) => (c < 4 ? 1000 : c - 2));
  // Columns 4..9 hold 2..7 in each of rows 0..9: 60 samples.
  expect(cutoffs(r, { x0: 4, x1: 10, y0: 0, y1: 10 })).toEqual({ lo: 2, hi: 7, top: 7 });
  expect(cutoffs(r, { x0: 4.5, x1: 20, y0: -5, y1: 3.5 })).toEqual({ lo: 2, hi: 7, top: 7 });
});

test("a book with 15% of its cells empty cuts at 0", () => {
  // 20 of 100 cells empty, 80 sizes 1..80.
  const r = raster(10, 10, (c, row) => (row < 2 ? 0 : (row - 2) * 10 + c + 1));
  expect(cutoffs(r, all)).toEqual({ lo: 0, hi: 77, top: 80 });
  // 14 of 100 empty: k = 15 is one past the empties: the second-smallest size.
  const few = raster(10, 10, (c, row) => (row * 10 + c < 14 ? 0 : row * 10 + c - 13));
  expect(cutoffs(few, all).lo).toBe(2);
});

test("empty cells never lower the upper cut-off", () => {
  const sized = (c: number, row: number) => row * 5 + (c % 5) + 1;
  const dense = raster(5, 10, sized);
  const sparse = raster(10, 10, (c, row) => (c < 5 ? sized(c, row) : 0));
  expect(cutoffs(sparse, all).hi).toBe(cutoffs(dense, { x0: 0, x1: 5, y0: 0, y1: 10 }).hi);
});

test("not recorded and out-of-book texels are no sample", () => {
  const r = raster(10, 10, (c, row) => (c === 0 ? NOT_RECORDED : row < 3 ? OUT_OF_BOOK : row < 5 ? 0 : c));
  // Columns 1..9: rows 3..4 empty (18), rows 5..9 sizes 1..9 (45); lo is 0 only if 15% of 63 = 9 empties.
  expect(cutoffs(r, all)).toEqual({ lo: 0, hi: 9, top: 9 });
  // Were the 30 out-of-book and 10 unrecorded texels counted as empty, lo would stay 0 here too, so check the other way:
  const full = raster(10, 10, (c, row) => (c === 0 ? NOT_RECORDED : row < 5 ? OUT_OF_BOOK : row * 10 + c));
  expect(cutoffs(full, all).lo).toBe(cutoffs(raster(9, 5, (c, row) => (row + 5) * 10 + c + 1), { x0: 0, x1: 9, y0: 0, y1: 5 }).lo);
});

test("five distinct sizes or fewer are not clipped", () => {
  const r = raster(10, 10, (c, row) => (row < 3 ? 0 : (c % 5) + 1));
  expect(cutoffs(r, all)).toEqual({ lo: 0, hi: 5, top: 5 });
  expect(cutoffs(raster(4, 4, () => 0), { x0: 0, x1: 4, y0: 0, y1: 4 })).toEqual({ lo: 0, hi: 0, top: 0 });
  expect(cutoffs(r, { x0: 20, x1: 30, y0: 0, y1: 10 })).toEqual({ lo: 0, hi: 0, top: 0 });
});

test("a uniform book draws at the upper cut-off's entry, not the floor", () => {
  expect(cutoffs(raster(10, 10, () => 7), all)).toEqual({ lo: 0, hi: 7, top: 7 });
});

test("a million texels are sampled on an even stride of at most 65,536", () => {
  const r = raster(1000, 1000, (c, row) => row * 1000 + c + 1);
  const { lo, hi, top } = cutoffs(r, { x0: 0, x1: 1000, y0: 0, y1: 1000 });
  // A stride of 16: every sample is 1 past a multiple of 16.
  expect((lo - 1) % 16).toBe(0);
  expect((hi - 1) % 16).toBe(0);
  expect(Math.abs(lo - 150_000)).toBeLessThan(100);
  expect(Math.abs(hi - 960_000)).toBeLessThan(100);
  expect(top).toBe(1_000_000 - 15);
});

test("the cut is recomputed on a 20% move, a LOD bucket change or 10 s of appends, and not otherwise", () => {
  const view = { x0: 0, x1: 1000, y0: 100, y1: 200 };
  const lod = { msPerPx: 10, pricePerPx: 0.1 };
  const last = { view, lod, at: 50_000 };
  expect(recut(last, view, lod, 59_000, true)).toBe(false);
  expect(recut(last, { ...view, x0: 190, x1: 1190 }, lod, 50_000, false)).toBe(false);
  expect(recut(last, { ...view, y0: 115, y1: 215 }, { msPerPx: 15, pricePerPx: 0.12 }, 90_000, false)).toBe(false);
  expect(recut(last, { ...view, x0: 200, x1: 1200 }, lod, 50_000, false)).toBe(true);
  expect(recut(last, { ...view, y1: 180 }, lod, 50_000, false)).toBe(true);
  expect(recut(last, view, { msPerPx: 20, pricePerPx: 0.1 }, 50_000, false)).toBe(true);
  expect(recut(last, view, lod, 60_000, true)).toBe(true);
});

const upper = { name: "upper_percentile", default: 96, min: 80, max: 100 };

test("brighter lowers the upper percentile by 2 down to the row's min, then answers null", () => {
  expect(stepped({ ramp: "thermal" }, upper, 1)).toEqual({ ramp: "thermal", upper_percentile: 94 });
  expect(stepped({ upper_percentile: 82 }, upper, 1)).toEqual({ upper_percentile: 80 });
  expect(stepped({ upper_percentile: 81 }, upper, 1)).toEqual({ upper_percentile: 80 });
  expect(stepped({ upper_percentile: 80 }, upper, 1)).toBeNull();
});

test("dimmer raises it to the max", () => {
  expect(stepped({}, upper, -1)).toEqual({ upper_percentile: 98 });
  expect(stepped({ upper_percentile: 98 }, upper, -1)).toEqual({ upper_percentile: 100 });
  expect(stepped({ upper_percentile: 100 }, upper, -1)).toBeNull();
});

test("a layer declaring no such row answers null", () => {
  expect(stepped({ upper_percentile: 90 }, undefined, 1)).toBeNull();
});
