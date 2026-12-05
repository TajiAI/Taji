import { expect, test } from "bun:test";
import { checkShapes, MAX_INSTANCES, type Columns, type Input } from "../index";
import { footprint } from "./footprint";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const view = { x0: 0, x1: 1e13, y0: 0, y1: 1e4 };
const lod = { msPerPx: 100, pricePerPx: 0.25 };
const T = 1_790_000_000;

type Bar = { price: number[]; sell: number[]; buy: number[]; span_ms?: number };
const input = (bars: Bar[]) => {
  const col = (k: "price" | "sell" | "buy") => bars.map((b) => Float64Array.from(b[k]));
  const rows = {
    length: bars.length,
    ts_utc: Float64Array.from(bars, (_, i) => T + 60 * i),
    span_ms: Float64Array.from(bars, (b) => b.span_ms ?? 60_000),
    price: col("price"),
    sell: col("sell"),
    buy: col("buy"),
    value: bars.map((b) => Float64Array.from(b.sell, (s, i) => s + b.buy[i]!)),
    unknown: bars.map((b) => new Float64Array(b.price.length)),
    gap: new Float64Array(bars.length),
  };
  return { rows, units: {}, view, lod, style: {}, tokens, zone: "UTC", read: null } as unknown as Input<never>;
};
const alpha = (rgba: number) => rgba & 255;

test("footprint: sell cells fill the bar's left, buy cells its right, each row 92% of the smallest price gap", () => {
  const out = footprint.build(input([{ price: [100, 100.5, 101.5], sell: [1, 0, 4], buy: [2, 3, 0] }]));
  const r = out.rects!;
  const t = T * 1000;
  // Sells at cells 0 and 2, buys at cells 0 and 1; h = 0.5.
  expect([...r.row]).toEqual([0, 0, 0, 0]);
  expect([...r.cell!]).toEqual([0, 2, 0, 1]);
  expect([...r.x0]).toEqual([t + 2400, t + 2400, t + 32_400, t + 32_400]);
  expect([...r.x1]).toEqual([t + 27_600, t + 27_600, t + 57_600, t + 57_600]);
  expect([...r.y0]).toEqual([99.77, 101.27, 99.77, 100.27]);
  expect([...r.y1]).toEqual([100.23, 101.73, 100.23, 100.73]);
  expect([...r.rgba].map((c) => c >>> 8)).toEqual([0xff0000, 0xff0000, 0x00ff00, 0x00ff00]);
});

test("footprint: with no price gap anywhere a row is 14 px of price", () => {
  const out = footprint.build(input([{ price: [100], sell: [1], buy: [1] }]));
  const r = out.rects!;
  expect(r.y1[0]! - r.y0[0]!).toBeCloseTo(0.92 * 14 * 0.25, 10);
});

test("footprint: the smallest gap of any bar sets the row height", () => {
  const r = footprint.build(input([{ price: [100, 102], sell: [1, 1], buy: [0, 0] }, { price: [100, 100.25], sell: [1, 1], buy: [0, 0] }])).rects!;
  expect(r.y1[0]! - r.y0[0]!).toBeCloseTo(0.92 * 0.25, 10);
});

test("footprint: alpha steps by the size's share of the bar's largest on its side", () => {
  // Sell shares .1, .25, .5, .75, 1 of 100; the steps are exclusive at the top: under .25, .5, .75, else.
  const out = footprint.build(input([{ price: [1, 2, 3, 4, 5], sell: [10, 25, 50, 75, 100], buy: [0, 0, 0, 0, 0] }]));
  expect([...out.rects!.rgba].map(alpha)).toEqual([0.14, 0.26, 0.4, 0.56, 0.56].map((a) => Math.round(a * 255)));
});

test("footprint: the largest size of a side is its own bar's, not the whole read's", () => {
  const out = footprint.build(input([{ price: [1], sell: [100], buy: [0] }, { price: [1], sell: [5], buy: [0] }]));
  expect([...out.rects!.rgba].map(alpha)).toEqual([Math.round(0.56 * 255), Math.round(0.56 * 255)]);
});

test("footprint: a label set per side holds a box at every price, a zero included, with its row and cell", () => {
  const bars = [{ price: [100, 101], sell: [0, 3], buy: [2, 0] }, { price: [100], sell: [1], buy: [1] }];
  const i = input(bars);
  const out = footprint.build(i);
  const [sell, buy] = out.labels!;
  expect([sell!.column, buy!.column]).toEqual(["sell", "buy"]);
  expect([...sell!.row]).toEqual([0, 0, 1]);
  expect([...sell!.cell!]).toEqual([0, 1, 0]);
  expect([...buy!.row]).toEqual([0, 0, 1]);
  const r = out.rects!;
  const sellRect = [...r.x0].indexOf(sell!.x[1]!);
  expect(r.x1[sellRect]).toBe(sell!.x1![1]);
  expect([sell!.y[1], sell!.y1![1]]).toEqual([100.5, 101.5]);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
});

test("footprint: no rows draw nothing", () => {
  const out = footprint.build(input([]));
  expect(out.rects!.x0.length).toBe(0);
  expect(out.labels!.map((l) => l.x.length)).toEqual([0, 0]);
  expect(out.note).toBeUndefined();
});

test("footprint: past the instance cap the newest bars that fit are kept, rows keep their served index, and the note names how many", () => {
  const n = 50_000;
  const bar = (): Bar => ({ price: Array.from({ length: n }, (_, i) => i), sell: Array(n).fill(1), buy: Array(n).fill(1) });
  const i = input([bar(), bar(), bar()]);
  const out = footprint.build(i);
  // 4 instances a price: 200,000 a bar, so two fit under 500,000.
  expect(out.note).toBe("Newest 2 bars");
  expect(new Set(out.rects!.row)).toEqual(new Set([1, 2]));
  expect(new Set(out.labels![0]!.row)).toEqual(new Set([1, 2]));
  expect(out.rects!.x0.length + out.labels![0]!.x.length * 2).toBeLessThanOrEqual(MAX_INSTANCES);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
});
