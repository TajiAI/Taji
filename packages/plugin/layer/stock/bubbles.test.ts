import { expect, test } from "bun:test";
import { heatPrints, type HeatSpec } from "../../../../ui/mock/app/heat";
import { checkShapes, type Columns, type Input } from "../index";
import { bubbles } from "./bubbles";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const view = { x0: 0, x1: 1e12, y0: 5850, y1: 6150 }; // a 400 px plot widened by its height each way: R_MAX 24 px
const lod = { msPerPx: 100, pricePerPx: 0.25 }; // a group is an 800 ms by 2 price cell


type P = { ts_ms: number; price: number; size: number; side: number };
const input = (ps: P[], style: Input<never>["style"] = { min_size: 0 }, withSide = true, at = lod) => {
  const rows = { length: ps.length, ts_ms: Float64Array.from(ps, (p) => p.ts_ms), price: Float64Array.from(ps, (p) => p.price), size: Float64Array.from(ps, (p) => p.size) } as Record<string, Float64Array | number>;
  if (withSide) rows.side = Float64Array.from(ps, (p) => p.side);
  return { rows, units: {}, view, lod: at, style, tokens, read: null } as unknown as Input<P>;
};
const p = (ts_ms: number, price: number, size: number, side = 1): P => ({ ts_ms, price, size, side });

test("bubbles: prints in one time cell and price cell are one disc at their size-weighted time and price, sized by the sum, its row the largest member", () => {
  const c = bubbles.build(input([p(100, 6000, 3), p(200, 6000.25, 9), p(300, 6000, 4), p(5000, 6000, 16)]))!.circles!;
  expect([...c.row]).toEqual([1, 3]);
  expect([...c.x]).toEqual([(100 * 3 + 200 * 9 + 300 * 4) / 16, 5000]);
  expect([...c.y]).toEqual([(6000 * 3 + 6000.25 * 9 + 6000 * 4) / 16, 6000]);
  // ref is the largest sum (16): the first group sums 16 too, and both reach R_MAX, 24 px on this 400 px plot.
  expect([...c.rPx]).toEqual([24, 24]);
});

test("bubbles: opposite sides at one time and price are one group with the buyers' share; distant times and prices are separate", () => {
  const c = bubbles.build(input([p(100, 6000, 1, 1), p(100, 6000, 1, -1), p(100, 6040, 1, 1), p(9000, 6000, 1, 1)]))!.circles!;
  expect([...c.row].sort()).toEqual([0, 2, 3]);
  expect([...c.share!]).toEqual([0.5, 1, 1]);
});

test("bubbles: area is in proportion to size, the reference full size (R_MAX), never under 4 px; size_ref overrides the largest sum", () => {
  const ps = [p(0, 6000, 100), p(10_000, 6000, 25), p(20_000, 6000, 0.01)];
  expect([...bubbles.build(input(ps))!.circles!.rPx]).toEqual([24, 12, 4]);
  expect([...bubbles.build(input(ps, { size_ref: 400, min_size: 0 }))!.circles!.rPx]).toEqual([12, 6, 4]);
});
test("bubbles: a 400 print's disc has four times a 100 print's area; at size_ref and over, full size", () => {
  const ps = [p(0, 6000, 100), p(10_000, 6000, 400)];
  expect([...bubbles.build(input(ps, { min_size: 0, size_ref: 400 }))!.circles!.rPx]).toEqual([12, 24]);
  expect([...bubbles.build(input(ps, { min_size: 0, size_ref: 200 }))!.circles!.rPx]).toEqual([Math.fround(24 * Math.sqrt(0.5)), 24]);
});
test("bubbles: R_MAX is 6% of the plot's height, a third of the build's view, 14 to 24 px", () => {
  const at = (px: number) => Math.max(...bubbles.build({ ...input([p(0, 6000, 1)]), view: { ...view, y0: 6000, y1: 6000 + 3 * px * lod.pricePerPx } } as Input<P>)!.circles!.rPx);
  expect([at(100), at(300), at(2000)]).toEqual([14, 18, 24]);
});

test("bubbles: two groups whose centres are within a third of the smaller radius are one disc: sizes and sides summed, at their size-weighted centre, its row the largest print", () => {
  // Two time cells, 0.2 px apart.
  const near = [p(790, 6000, 100, 1), p(810, 6000, 50, -1)];
  const c = bubbles.build(input(near))!.circles!;
  expect([...c.row]).toEqual([0]);
  expect([...c.x]).toEqual([(790 * 100 + 810 * 50) / 150]);
  expect([...c.rPx]).toEqual([24]);
  expect([...c.share!]).toEqual([Math.fround(100 / 150)]);
  expect([...bubbles.build(input([near[1]!, near[0]!]))!.circles!.row]).toEqual([1]);
});

test("bubbles: discs whose centres are further apart overlap, each its own", () => {
  // 10 px apart: radii 24 and ~17 overlap, but 10 px is past a third of ~17.
  const c = bubbles.build(input([p(0, 6000, 100), p(1000, 6000, 50)]))!.circles!;
  expect([...c.row]).toEqual([0, 1]);
  expect([...c.rPx]).toEqual([24, Math.fround(24 * Math.sqrt(0.5))]);
});

test("bubbles: without size_ref, the largest disc after merging is full size and a lone group keeps its share of it", () => {
  // 100 and 50 merge to 150 (full size); 100 alone, far off, is drawn at 100 of 150.
  const c = bubbles.build(input([p(790, 6000, 100), p(810, 6000, 50), p(50_000, 6000, 100)]))!.circles!;
  expect([...c.rPx]).toEqual([24, Math.fround(24 * Math.sqrt(100 / 150))]);
});

test("bubbles: kept circles come out in ascending row order", () => {
  const ps = [p(0, 6000, 10), p(10_000, 6000, 100), p(20_000, 6000, 50)];
  expect([...bubbles.build(input(ps))!.circles!.row]).toEqual([0, 1, 2]);
});

test("bubbles: 8,000 random prints build with no two centres within a third of the smaller radius", () => {
  let seed = 1;
  const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32);
  const ps = Array.from({ length: 8000 }, () => p(Math.floor(rnd() * 400_000), 6000 + rnd() * 40, 1 + rnd() * 99, rnd() < 0.5 ? 1 : -1));
  const c = bubbles.build(input(ps, {}))!.circles!;
  expect(c.x.length).toBeGreaterThan(0);
  for (let a = 0; a < c.x.length; a++)
    for (let b = a + 1; b < c.x.length; b++)
      expect(Math.hypot((c.x[a]! - c.x[b]!) / lod.msPerPx, (c.y[a]! - c.y[b]!) / lod.pricePerPx)).toBeGreaterThanOrEqual(Math.min(c.rPx[a]!, c.rPx[b]!) / 3 - 1e-3);
});

test("bubbles: without min_size, groups under the 60th percentile of the view's sums are not drawn", () => {
  const ps = Array.from({ length: 10 }, (_, k) => p(k * 1000, 6000 + k * 10, k + 1));
  expect([...bubbles.build(input(ps, {}))!.circles!.row]).toEqual([6, 7, 8, 9]);
});

test("bubbles: min_size 0 draws every group", () => {
  const ps = Array.from({ length: 10 }, (_, k) => p(k * 1000, 6000 + k * 10, k + 1));
  expect(bubbles.build(input(ps, { min_size: 0, size_ref: 0 }))!.circles!.row.length).toBe(10);
});

test("bubbles: prints outside the view are not grouped, nor counted in the view's percentile", () => {
  const ps = Array.from({ length: 10 }, (_, k) => p(k * 1000, 6000 + k * 10, k + 1));
  const inView = { ...input(ps, {}), view: { ...view, x0: 4500, x1: 9500 } } as Input<P>;
  // Rows 5..9 are in view: their sums 6..10, the 60th percentile 9.
  expect([...bubbles.build(inView)!.circles!.row]).toEqual([8, 9]);
});

test("bubbles: min_size drops a group whose sum is under it", () => {
  const ps = [p(0, 6000, 100), p(10_000, 6000, 5), p(10_100, 6000, 4)];
  expect([...bubbles.build(input(ps, { min_size: 10 }))!.circles!.row]).toEqual([0]);
  expect(bubbles.build(input(ps, { min_size: 9 }))!.circles!.row.length).toBe(2);
});

test("bubbles: buyers 3 and sellers 1 fill three quarters up and the rest down, each at alpha 0.85", () => {
  const c = bubbles.build(input([p(0, 6000, 3, 1), p(0, 6000, 1, -1)]))!.circles!;
  expect([...c.share!]).toEqual([0.75]);
  expect([...c.rgba]).toEqual([0x00ff00d9]);
  expect([...c.rgba2!]).toEqual([0xff0000d9]);
});

test("bubbles: a group of no sided size, by side 0 or an absent column, is muted in both colours with share 1", () => {
  for (const c of [bubbles.build(input([p(0, 6000, 1, 0)]))!.circles!, bubbles.build(input([p(0, 6000, 1)], {}, false))!.circles!]) {
    expect([...c.rgba]).toEqual([0x808080d9]);
    expect([...c.rgba2!]).toEqual([0x808080d9]);
    expect([...c.share!]).toEqual([1]);
  }
});

test("bubbles: style up and down (#rrggbb) replace the theme's colours; empty keeps them", () => {
  const ps = [p(0, 6000, 3, 1), p(0, 6000, 1, -1)];
  const c = bubbles.build(input(ps, { min_size: 0, up: "#0cb460", down: "#d4282a" }))!.circles!;
  expect([...c.rgba]).toEqual([0x0cb460d9]);
  expect([...c.rgba2!]).toEqual([0xd4282ad9]);
  expect([...bubbles.build(input(ps, { min_size: 0, up: "", down: "" }))!.circles!.rgba]).toEqual([0x00ff00d9]);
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
  expect([...bubbles.build(input([p(0, 6000, 0)], {}))!.circles!.rPx]).toEqual([4]);
});

test("bubbles: the seeded prints of a minute group to fewer circles that pass checkShapes", () => {
  const spec: HeatSpec = { seed: 7, mid0: 6030, tick: 0.25, half: 100, from: 1_000_000, to: 1_003_600, gaps: [], shut: [], rate: 20 };
  const prints = heatPrints(spec, 1_000_000, 1_003_600);
  const i = input(prints.map(({ ts_ms, price, size, side }) => ({ ts_ms, price, size, side })), {}, true, { msPerPx: 1000, pricePerPx: 0.25 });
  const shapes = bubbles.build(i)!;
  expect(prints.length).toBeGreaterThan(10_000);
  expect(shapes.circles!.x.length).toBeLessThan(prints.length / 2);
  expect(Math.max(...shapes.circles!.rPx)).toBe(24);
  checkShapes(shapes, i.rows as Columns<unknown>);
});

test("bubbles: labels adds a box label of size per drawn group, above its circle from its left edge (its bottom at the circle's top), from its largest row", () => {
  const s = bubbles.build(input([p(0, 6000, 100), p(100, 6000, 30), p(10_000, 6000, 25)], { min_size: 0, labels: true }));
  const c = s.circles!;
  expect(s.labels).toHaveLength(1);
  const l = s.labels![0]!;
  expect(l.column).toBe("size");
  expect(l.align).toBe("start");
  expect(l.name).toBeUndefined();
  expect([...l.row]).toEqual([...c.row]);
  expect([...l.row]).toEqual([0, 2]);
  [...c.x].forEach((x, i) => {
    expect(l.x[i]!).toBeCloseTo(x - c.rPx[i]! * lod.msPerPx, 3);
    expect(l.x1![i]! - l.x[i]!).toBe(64 * lod.msPerPx);
    expect(l.y[i]!).toBeCloseTo(c.y[i]! + c.rPx[i]! * lod.pricePerPx, 6);
    expect(l.y1![i]! - l.y[i]!).toBeCloseTo(14 * lod.pricePerPx, 6);
  });
});

test("bubbles: a named layer's labels lead with its name, the box widened for it", () => {
  const i = { ...input([p(0, 6000, 100)], { min_size: 0, labels: true }), name: "Absorption" } as Input<P>;
  const l = bubbles.build(i).labels![0]!;
  expect(l.name).toBe("Absorption ");
  expect(l.x1![0]! - l.x[0]!).toBe((64 + 7 * "Absorption ".length) * lod.msPerPx);
});

test("bubbles: span draws a 2 px segment from the named column's price to price, in the group's larger side's colour; a null price draws none", () => {
  const i = input([p(0, 6000, 10, 1), p(10_000, 6010, 10, -1), p(20_000, 6020, 10, 0)], { min_size: 0, span: "from_price" });
  (i.rows as unknown as Record<string, Float64Array>).from_price = Float64Array.of(5990, 6015, NaN);
  const s = bubbles.build(i);
  expect(s.segments).toHaveLength(1);
  const g = s.segments![0]!;
  expect(g.widthPx).toBe(2);
  expect([...g.row]).toEqual([0, 1]);
  expect([...g.x0]).toEqual([0, 10_000]);
  expect([...g.x1]).toEqual([0, 10_000]);
  expect([...g.y0]).toEqual([5990, 6015]);
  expect([...g.y1]).toEqual([6000, 6010]);
  expect([...g.rgba]).toEqual([0x00ff00ff, 0xff0000ff]);
});

test("bubbles: span naming no column of the product draws no segment", () => {
  expect(bubbles.build(input([p(0, 6000, 10, 1)], { min_size: 0, span: "nope" })).segments).toBeUndefined();
});

test("bubbles: with neither labels nor span, only circles are drawn", () => {
  const ps = [p(0, 6000, 10), p(10_000, 6010, 20)];
  for (const style of [{ min_size: 0 }, { min_size: 0, labels: false }] as Input<never>["style"][]) expect(Object.keys(bubbles.build(input(ps, style)))).toEqual(["circles"]);
});
