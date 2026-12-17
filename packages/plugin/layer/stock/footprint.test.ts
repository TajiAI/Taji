import { expect, test } from "bun:test";
import { checkShapes, MAX_INSTANCES, type Columns, type Input } from "../index";
import { footprint } from "./footprint";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const view = { x0: 0, x1: 1e13, y0: 0, y1: 1e4 };
const lod = { msPerPx: 100, pricePerPx: 0.25 };
const T = 1_790_000_000;

type Bar = { price: number[]; sell: number[]; buy: number[]; span_ms?: number };
const input = (bars: Bar[], style: Input<never>["style"] = {}) => {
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
  return { rows, units: {}, view, lod, style, tokens, zone: "UTC", read: null } as unknown as Input<never>;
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

test("footprint: alpha steps by the size's share of the bar's largest on its side, never past 0.30", () => {
  // Sell shares .1, .25, .5, .75, 1 of 100; the steps are exclusive at the top: under .25, .5, .75, else.
  const out = footprint.build(input([{ price: [1, 2, 3, 4, 5], sell: [10, 25, 50, 75, 100], buy: [0, 0, 0, 0, 0] }]));
  expect([...out.rects!.rgba].map(alpha)).toEqual([0.08, 0.14, 0.22, 0.3, 0.3].map((a) => Math.round(a * 255)));
});

test("footprint: the largest size of a side is its own bar's, not the whole read's", () => {
  const out = footprint.build(input([{ price: [1], sell: [100], buy: [0] }, { price: [1], sell: [5], buy: [0] }]));
  expect([...out.rects!.rgba].map(alpha)).toEqual([Math.round(0.3 * 255), Math.round(0.3 * 255)]);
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

// A folded bar the kernel served figures for: rows 0.25 high, each labelled by its low edge. Synthetic values.
const BAR: Bar = { price: [100, 100.25, 100.5, 100.75], sell: [2, 1, 0, 4], buy: [1, 6, 3, 1] };
const FIGURES = {
  row: 0.25, poc: 100.25, val: 100, vah: 100.25, volume: 18, delta: 4, max_delta: 5, min_delta: -1, stacks_buy: 1, stacks_sell: 0,
  delta_at: [-1, 5, 3, -3], imbalance_buy: [0, 1, 1, 0], imbalance_sell: [1, 0, 0, 0], stack_buy: [0, 2, 2, 0], stack_sell: [0, 0, 0, 0],
};
const OFF = { poc: false, value_area: false, imbalances: false };
const figured = (style: Input<never>["style"]) => {
  const i = input([BAR], style);
  for (const [k, v] of Object.entries(FIGURES)) (i.rows as Record<string, unknown>)[k] = Array.isArray(v) ? [Float64Array.from(v)] : Float64Array.of(v);
  return i;
};
const t = T * 1000;
const alphas = (steps: number[]) => steps.map((a) => Math.round(a * 255));

test("footprint split: sell | buy as today, each cell over its served row from the row's low edge", () => {
  const out = footprint.build(figured({ ...OFF, mode: "split" }));
  expect(out.labels!.map((l) => l.column)).toEqual(["sell", "buy"]);
  expect([...out.rects!.cell!]).toEqual([0, 1, 3, 0, 1, 2, 3]);
  expect(out.rects!.y0[0]).toBeCloseTo(100.01, 10);
  expect(out.rects!.y1[0]).toBeCloseTo(100.24, 10);
  expect([out.labels![0]!.y[0], out.labels![0]!.y1![0]]).toEqual([100, 100.25]);
  expect(out.segments).toBeUndefined();
});

test("footprint delta: a cell a row across the bar, delta_at printed, tinted by its sign and shaded by its share of the bar's largest", () => {
  const out = footprint.build(figured({ ...OFF, mode: "delta" }));
  expect(out.labels!.map((l) => l.column)).toEqual(["delta_at"]);
  const r = out.rects!;
  expect([...r.cell!]).toEqual([0, 1, 2, 3]);
  expect([...r.x0]).toEqual(Array(4).fill(t + 2400));
  expect([...r.x1]).toEqual(Array(4).fill(t + 57_600));
  expect([...r.rgba].map((c) => c >>> 8)).toEqual([0xff0000, 0x00ff00, 0x00ff00, 0xff0000]);
  expect([...r.rgba].map(alpha)).toEqual(alphas([0.08, 0.3, 0.22, 0.22]));
});

test("footprint total: a cell a row across the bar, value printed", () => {
  const out = footprint.build(figured({ ...OFF, mode: "total" }));
  expect(out.labels!.map((l) => l.column)).toEqual(["value"]);
  const r = out.rects!;
  expect([...r.rgba].map((c) => c >>> 8)).toEqual(Array(4).fill(0x808080));
  expect([...r.rgba].map(alpha)).toEqual(alphas([0.14, 0.3, 0.14, 0.22]));
  expect([r.x0[0], r.x1[0]]).toEqual([t + 2400, t + 57_600]);
});

test("footprint profile: a bar a row from the bar's left, sell then buy, sized by the bar's largest value, value printed", () => {
  const out = footprint.build(figured({ ...OFF, mode: "profile" }));
  expect(out.labels!.map((l) => l.column)).toEqual(["value"]);
  const r = out.rects!;
  const w = 55_200 / 7; // the bar's largest value, 7, spans its whole width
  expect([...r.cell!]).toEqual([0, 0, 1, 1, 2, 3, 3]);
  expect([...r.rgba].map((c) => c >>> 8)).toEqual([0xff0000, 0x00ff00, 0xff0000, 0x00ff00, 0x00ff00, 0xff0000, 0x00ff00]);
  expect(r.x0[0]).toBe(t + 2400);
  expect(r.x1[0]).toBeCloseTo(t + 2400 + 2 * w, 6);
  expect(r.x0[1]).toBeCloseTo(t + 2400 + 2 * w, 6);
  expect(r.x1[1]).toBeCloseTo(t + 2400 + 3 * w, 6);
  expect(r.x1[3]).toBeCloseTo(t + 57_600, 6);
});

test("footprint poc: a 1 px accent outline round the POC row", () => {
  const segments = footprint.build(figured({ ...OFF, poc: true })).segments!;
  expect(segments.length).toBe(1);
  const s = segments[0]!;
  expect(s.widthPx).toBe(1);
  expect([...s.rgba]).toEqual(Array(4).fill(tokens.accent));
  const edges = [...s.x0].map((_, k) => [s.x0[k], s.y0[k], s.x1[k], s.y1[k]]);
  const [l, r] = [t + 2400, t + 57_600];
  expect(edges).toEqual([[l, 100.25, r, 100.25], [r, 100.25, r, 100.5], [r, 100.5, l, 100.5], [l, 100.5, l, 100.25]]);
});

test("footprint value_area: a 2 px ink segment 2 px inside the bar's sell edge from val to vah + row, clear of a sell stack's", () => {
  const s = footprint.build(figured({ ...OFF, value_area: true })).segments![0]!;
  expect(s.widthPx).toBe(2);
  const x = t + 2400 + 2 * lod.msPerPx;
  expect([s.x0[0], s.y0[0], s.x1[0], s.y1[0], s.rgba[0]]).toEqual([x, 100, x, 100.5, tokens.ink]);
});

test("footprint imbalances: a flagged cell fills at full strength, above any plain cell, a stacked run is a 2 px segment at its side's outer edge", () => {
  expect([...footprint.build(figured(OFF)).rects!.rgba].map(alpha)).toEqual(alphas([0.22, 0.14, 0.3, 0.08, 0.3, 0.22, 0.08]));
  const out = footprint.build(figured({ ...OFF, imbalances: true }));
  expect([...out.rects!.rgba].map(alpha)).toEqual(alphas([1, 0.14, 0.3, 0.08, 1, 1, 0.08]));
  const s = out.segments![0]!;
  expect(s.widthPx).toBe(2);
  expect([s.x0[0], s.y0[0], s.x1[0], s.y1[0], s.rgba[0]]).toEqual([t + 57_600, 100.25, t + 57_600, 100.75, tokens.up]);
  expect(s.x0.length).toBe(1);
});

test("footprint automatic row: row 0 asks the least 1, 2 or 5 x 10^n step whose rows are at least 12 px; a set row is left alone", () => {
  const ask = (pricePerPx: number, row: string) => footprint.ask({ style: {}, lod: { msPerPx: 100, pricePerPx }, words: { symbols: "equity:SPY", row } });
  expect(ask(0.25, "0.0")).toEqual({ words: { row: "5" } });
  expect(ask(0.03, "0")).toEqual({ words: { row: "0.5" } });
  expect(ask(0.0001, "0")).toEqual({ words: { row: "0.002" } });
  expect(ask(40, "0")).toEqual({ words: { row: "500" } });
  expect(ask(0.25, "0.5")).toEqual({});
});

test("a_product_without_figures_draws_as_before", () => {
  const bars = [{ price: [100, 100.5, 101.5], sell: [1, 0, 4], buy: [2, 3, 0] }];
  const on = { mode: "split", poc: true, value_area: true, imbalances: true };
  const out = footprint.build(input(bars, on));
  expect(out).toEqual(footprint.build(input(bars)));
  expect(out.labels!.map((l) => l.column)).toEqual(["sell", "buy"]);
  expect(out.segments).toBeUndefined();
  expect(out.note).toBeUndefined();
  expect(footprint.ask({ style: on, lod, words: { symbols: "equity:SPY" } })).toEqual({});
});

const MODES = ["split", "delta", "total", "profile"] as const;
const everyPart = { poc: true, value_area: true, imbalances: true };
// Figure columns the kernel served as null: NaN, in a list one per price.
const NULLED = Object.fromEntries(Object.entries(FIGURES).map(([k, v]) => [k, Array.isArray(v) ? [new Float64Array(v.length).fill(NaN)] : Float64Array.of(NaN)]));
const bare = (bars: Bar[], style: Input<never>["style"], nulled: boolean) => {
  const i = input(bars, style);
  if (nulled) Object.assign(i.rows, NULLED);
  return i;
};

for (const mode of MODES)
  for (const nulled of [false, true])
    test(`footprint ${mode}: rows ${nulled ? "with every figure column null" : "without figure columns"} draw their cells and no figure part`, () => {
      const out = footprint.build(bare([BAR], { ...everyPart, mode }, nulled));
      if (mode === "delta") {
        expect(out.rects!.x0.length).toBe(0);
        expect(out.labels!.reduce((n, l) => n + l.x.length, 0)).toBe(0);
        expect(out.labels!.length).toBe(nulled ? 1 : 0);
      } else {
        const plain = footprint.build(input([BAR], { mode }));
        expect(out.rects).toEqual(plain.rects);
        expect(out.labels).toEqual(plain.labels);
      }
      expect(out.segments).toBeUndefined();
      expect(out.note).toBeUndefined();
    });

test("footprint: a figure part draws from its own column, so a row stating only a POC draws the POC and nothing else", () => {
  const i = input([BAR], { ...everyPart, mode: "split" });
  Object.assign(i.rows, NULLED, { poc: Float64Array.of(100.25) });
  const out = footprint.build(i);
  expect(out.segments!.map((s) => s.widthPx)).toEqual([1]);
  expect(out.labels!.map((l) => l.column)).toEqual(["sell", "buy"]);
});
