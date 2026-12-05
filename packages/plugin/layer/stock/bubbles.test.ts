import { expect, test } from "bun:test";
import { heatPrints, type HeatSpec } from "../../../../ui/mock/app/heat";
import { checkShapes, type Columns, type Input } from "../index";
import { bubbles } from "./bubbles";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const view = { x0: 0, x1: 1e12, y0: 0, y1: 1e4 };
const lod = { msPerPx: 100, pricePerPx: 0.25 }; // a group is an 800 ms by 2 price cell

type P = { ts_ms: number; price: number; size: number; side: number };
const input = (ps: P[], style: Input<never>["style"] = { min_size: 0 }, withSide = true, at = lod) => {
  const rows = { length: ps.length, ts_ms: Float64Array.from(ps, (p) => p.ts_ms), price: Float64Array.from(ps, (p) => p.price), size: Float64Array.from(ps, (p) => p.size) } as Record<string, Float64Array | number>;
  if (withSide) rows.side = Float64Array.from(ps, (p) => p.side);
  return { rows, units: {}, view, lod: at, style, tokens, read: null } as unknown as Input<P>;
};
const p = (ts_ms: number, price: number, size: number, side = 1): P => ({ ts_ms, price, size, side });

test("bubbles: prints in one time cell, price cell and side are one circle at the largest member, sized by the sum", () => {
  const c = bubbles.build(input([p(100, 6000, 3), p(200, 6000.25, 9), p(300, 6000, 4), p(5000, 6000, 16)]))!.circles!;
  expect([...c.row]).toEqual([1, 3]);
  expect([...c.x]).toEqual([200, 5000]);
  expect([...c.y]).toEqual([6000.25, 6000]);
  // ref is the largest sum (16): the first group sums 16 too, and both reach 16 px.
  expect([...c.rPx]).toEqual([16, 16]);
});

test("bubbles: opposite sides at one time and price are one group with the buyers' share; distant times and prices are separate", () => {
  const c = bubbles.build(input([p(100, 6000, 1, 1), p(100, 6000, 1, -1), p(100, 6040, 1, 1), p(9000, 6000, 1, 1)]))!.circles!;
  expect([...c.row].sort()).toEqual([0, 2, 3]);
  expect([...c.share!]).toEqual([0.5, 1, 1]);
});

test("bubbles: area is linear in size from the smallest drawn group (3 px) to the reference (16 px); size_ref overrides the largest sum", () => {
  const ps = [p(0, 6000, 100), p(10_000, 6000, 25), p(20_000, 6000, 0.01)];
  const radius = (sum: number, ref: number) => Math.fround(Math.sqrt(9 + (247 * sum) / ref));
  expect([...bubbles.build(input(ps))!.circles!.rPx]).toEqual([radius(100, 100), radius(25, 100), radius(0.01, 100)]);
  expect([...bubbles.build(input(ps))!.circles!.rPx].map((r) => +r.toFixed(2))).toEqual([16, 8.41, 3]);
  expect([...bubbles.build(input(ps, { size_ref: 400, min_size: 0 }))!.circles!.rPx]).toEqual([radius(100, 400), radius(25, 400), radius(0.01, 400)]);
});

test("bubbles: the size at min_size is 3 px and the size at the reference 16 px", () => {
  const ps = [p(0, 6000, 10), p(10_000, 6000, 30), p(20_000, 6000, 50)];
  expect([...bubbles.build(input(ps, { min_size: 10 }))!.circles!.rPx]).toEqual([3, Math.fround(Math.sqrt(9 + (247 * 20) / 40)), 16]);
  expect([...bubbles.build(input(ps, { min_size: 10, size_ref: 10 }))!.circles!.rPx]).toEqual([16, 16, 16]);
});

test("bubbles: of two circles that would touch, the larger is kept and the smaller is not drawn", () => {
  // 10 px apart in time, one price cell: radii 16 and ~11 reach 27 px.
  const near = [p(0, 6000, 100), p(1000, 6000, 50)];
  const c = bubbles.build(input(near))!.circles!;
  expect([...c.row]).toEqual([0]);
  expect([...bubbles.build(input([near[1]!, near[0]!]))!.circles!.row]).toEqual([1]);
  expect([...bubbles.build(input([p(0, 6000, 100), p(4000, 6000, 50)]))!.circles!.row]).toEqual([0, 1]);
});

test("bubbles: in a row of three with the largest in the middle, the neighbours inside its reach are dropped", () => {
  const ps = [p(0, 6000, 40), p(1500, 6000, 100), p(3000, 6000, 40)];
  expect([...bubbles.build(input(ps))!.circles!.row]).toEqual([1]);
});

test("bubbles: kept circles come out in ascending row order", () => {
  const ps = [p(0, 6000, 10), p(10_000, 6000, 100), p(20_000, 6000, 50)];
  expect([...bubbles.build(input(ps))!.circles!.row]).toEqual([0, 1, 2]);
});

test("bubbles: 8,000 random prints build in under 50 ms with no two circles overlapping", () => {
  let seed = 1;
  const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32);
  const ps = Array.from({ length: 8000 }, () => p(Math.floor(rnd() * 400_000), 6000 + rnd() * 40, 1 + rnd() * 99, rnd() < 0.5 ? 1 : -1));
  const i = input(ps, {});
  const t0 = performance.now();
  const c = bubbles.build(i)!.circles!;
  expect(performance.now() - t0).toBeLessThan(50);
  expect(c.x.length).toBeGreaterThan(0);
  for (let a = 0; a < c.x.length; a++)
    for (let b = a + 1; b < c.x.length; b++)
      expect(Math.hypot((c.x[a]! - c.x[b]!) / lod.msPerPx, (c.y[a]! - c.y[b]!) / lod.pricePerPx)).toBeGreaterThanOrEqual(c.rPx[a]! + c.rPx[b]! - 1e-3);
});

test("bubbles: without min_size, groups under the 60th percentile of the view's sums are not drawn", () => {
  const ps = Array.from({ length: 10 }, (_, k) => p(k * 1000, 6000 + k * 10, k + 1));
  expect([...bubbles.build(input(ps, {}))!.circles!.row]).toEqual([6, 7, 8, 9]);
});

test("bubbles: prints outside the view are not grouped, nor counted in the view's percentile", () => {
  const ps = Array.from({ length: 10 }, (_, k) => p(k * 1000, 6000 + k * 10, k + 1));
  const inView = { ...input(ps, {}), view: { x0: 4500, x1: 9500, y0: 0, y1: 1e4 } } as Input<P>;
  // Rows 5..9 are in view: their sums 6..10, the 60th percentile 9.
  expect([...bubbles.build(inView)!.circles!.row]).toEqual([8, 9]);
});

test("bubbles: min_size drops a group whose sum is under it", () => {
  const ps = [p(0, 6000, 100), p(10_000, 6000, 5), p(10_100, 6000, 4)];
  expect([...bubbles.build(input(ps, { min_size: 10 }))!.circles!.row]).toEqual([0]);
  expect(bubbles.build(input(ps, { min_size: 9 }))!.circles!.row.length).toBe(2);
});

test("bubbles: buyers 3 and sellers 1 ring three quarters up and the rest down, each at alpha 1", () => {
  const c = bubbles.build(input([p(0, 6000, 3, 1), p(0, 6000, 1, -1)]))!.circles!;
  expect([...c.share!]).toEqual([0.75]);
  expect([...c.rgba]).toEqual([0x00ff00ff]);
  expect([...c.rgba2!]).toEqual([0xff0000ff]);
});

test("bubbles: a group of no sided size, by side 0 or an absent column, is muted in both colours with share 1", () => {
  for (const c of [bubbles.build(input([p(0, 6000, 1, 0)]))!.circles!, bubbles.build(input([p(0, 6000, 1)], {}, false))!.circles!]) {
    expect([...c.rgba]).toEqual([0x808080ff]);
    expect([...c.rgba2!]).toEqual([0x808080ff]);
    expect([...c.share!]).toEqual([1]);
  }
});

test("checkShapes refuses a share without rgba2, a share outside 0 to 1, and a share of another length", () => {
  const rows = { length: 1 } as Columns<unknown>;
  const circle = (over: Record<string, unknown>) => ({ circles: { x: Float64Array.of(0), y: Float64Array.of(0), rPx: Float32Array.of(2), rgba: Uint32Array.of(1), row: Uint32Array.of(0), ...over } });
  expect(() => checkShapes(circle({ share: Float32Array.of(0.5), rgba2: Uint32Array.of(1) }), rows)).not.toThrow();
  expect(() => checkShapes(circle({ share: Float32Array.of(0.5) }), rows)).toThrow("circles: share and rgba2 come together");
  expect(() => checkShapes(circle({ rgba2: Uint32Array.of(1) }), rows)).toThrow("circles: share and rgba2 come together");
  expect(() => checkShapes(circle({ share: Float32Array.of(1.5), rgba2: Uint32Array.of(1) }), rows)).toThrow("circles: share 1.5 is outside 0 to 1");
  expect(() => checkShapes(circle({ share: Float32Array.of(NaN), rgba2: Uint32Array.of(1) }), rows)).toThrow("circles: share NaN is outside 0 to 1");
  expect(() => checkShapes(circle({ share: Float32Array.of(0.5, 0.5), rgba2: Uint32Array.of(1, 1) }), rows)).toThrow("circles: share has 2 entries but x has 1");
});

test("bubbles: the cell is 8 px of the LOD, so zooming in splits a group", () => {
  const ps = [p(0, 6000, 1), p(700, 6000, 1)];
  expect(bubbles.build(input(ps))!.circles!.row.length).toBe(1);
  expect(bubbles.build(input(ps, {}, true, { msPerPx: 10, pricePerPx: 0.25 }))!.circles!.row.length).toBe(2);
});

test("bubbles: no prints, or prints of no size, draw no circle and no NaN radius", () => {
  expect(bubbles.build(input([]))!.circles!.x.length).toBe(0);
  expect([...bubbles.build(input([p(0, 6000, 0)]))!.circles!.rPx]).toEqual([3]);
});

test("bubbles: the seeded prints of a minute group to fewer circles that pass checkShapes", () => {
  const spec: HeatSpec = { seed: 7, mid0: 6030, tick: 0.25, half: 100, from: 1_000_000, to: 1_003_600, gaps: [], shut: [], rate: 20 };
  const prints = heatPrints(spec, 1_000_000, 1_003_600);
  const i = input(prints.map(({ ts_ms, price, size, side }) => ({ ts_ms, price, size, side })), {}, true, { msPerPx: 1000, pricePerPx: 0.25 });
  const shapes = bubbles.build(i)!;
  expect(prints.length).toBeGreaterThan(10_000);
  expect(shapes.circles!.x.length).toBeLessThan(prints.length / 2);
  expect(Math.max(...shapes.circles!.rPx)).toBe(16);
  checkShapes(shapes, i.rows as Columns<unknown>);
});
