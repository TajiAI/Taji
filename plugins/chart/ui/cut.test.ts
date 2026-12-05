import { expect, test } from "bun:test";
import { NO_ROW, NOT_RECORDED, OUT_OF_BOOK, type Shapes } from "@taji/plugin/layer";
import { cutoffs, recut } from "./cut";

type Raster = NonNullable<Shapes["raster"]>;
/** A `w` by `h` raster over x 0..w and y 0..h, one unit a texel. */
const raster = (w: number, h: number, value: (c: number, r: number) => number): Raster => {
  const v = new Float32Array(w * h);
  for (let r = 0; r < h; r++) for (let c = 0; c < w; c++) v[r * w + c] = value(c, r);
  return { x0: 0, x1: w, y0: 0, y1: h, w, h, value: v, row: new Uint32Array(w).fill(NO_ROW) };
};

test("the cut-offs are the 30th and 98th percentiles of the positive texels", () => {
  const r = raster(10, 10, (c, row) => row * 10 + c + 1);
  expect(cutoffs(r, { x0: 0, x1: 10, y0: 0, y1: 10 })).toEqual({ lo: 31, hi: 99 });
  expect(cutoffs(r, { x0: 0, x1: 10, y0: 0, y1: 10 }, 50, 90)).toEqual({ lo: 51, hi: 91 });
});

test("only the texels the visible view covers count", () => {
  const r = raster(10, 10, (c) => (c < 5 ? 1000 : c - 4));
  // Columns 5..9 hold 1..5 in each of rows 0..9: 50 samples.
  expect(cutoffs(r, { x0: 5, x1: 10, y0: 0, y1: 10 })).toEqual({ lo: 2, hi: 5 });
  expect(cutoffs(r, { x0: 5.5, x1: 20, y0: -5, y1: 3.5 })).toEqual({ lo: 2, hi: 5 });
});

test("not recorded, out of the book and empty texels are not samples", () => {
  const r = raster(10, 10, (c, row) => (c === 0 ? NOT_RECORDED : row < 5 ? 0 : c));
  // Rows 5..9 of columns 1..9: 45 samples of 1..9.
  expect(cutoffs(r, { x0: 0, x1: 10, y0: 0, y1: 10 })).toEqual({ lo: 3, hi: 9 });
  expect(cutoffs(raster(10, 10, (c, row) => (c === 0 ? NOT_RECORDED : row < 3 ? OUT_OF_BOOK : row < 5 ? 0 : c)), { x0: 0, x1: 10, y0: 0, y1: 10 })).toEqual({ lo: 3, hi: 9 });
});

test("under 16 samples the cut-offs are 0 and the largest", () => {
  const r = raster(10, 10, (c, row) => (row === 0 && c < 15 ? c + 2 : 0));
  expect(cutoffs(r, { x0: 0, x1: 10, y0: 0, y1: 10 })).toEqual({ lo: 0, hi: 11 });
  expect(cutoffs(raster(4, 4, () => 0), { x0: 0, x1: 4, y0: 0, y1: 4 })).toEqual({ lo: 0, hi: 0 });
  expect(cutoffs(r, { x0: 20, x1: 30, y0: 0, y1: 10 })).toEqual({ lo: 0, hi: 0 });
});

test("a million texels are sampled on an even stride of at most 65,536", () => {
  const r = raster(1000, 1000, (c, row) => row * 1000 + c + 1);
  const { lo, hi } = cutoffs(r, { x0: 0, x1: 1000, y0: 0, y1: 1000 });
  // A stride of 16: every sample is 1 past a multiple of 16.
  expect((lo - 1) % 16).toBe(0);
  expect((hi - 1) % 16).toBe(0);
  expect(Math.abs(lo - 300_000)).toBeLessThan(100);
  expect(Math.abs(hi - 980_000)).toBeLessThan(100);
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
