import { expect, test } from "bun:test";
import { cellText, checkShapes, type Columns, type Input } from "../index";
import { stats } from "./stats";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const T = 1_790_000_000;
const t = (s: number) => (T + s) * 1000;
const view = { x0: t(0), x1: t(10), y0: 0, y1: 1 };
const STYLE = { columns: "delta, volume", signed: "delta", names: "Delta,Volume" };

const input = (style: Input<never>["style"], served: Record<string, number[] | number[][]>, at: number[]) =>
  ({
    rows: {
      length: at.length,
      ts_utc: Float64Array.from(at, (s) => T + s),
      ...Object.fromEntries(Object.entries(served).map(([k, v]) => [k, Array.isArray(v[0]) ? (v as number[][]).map((l) => Float64Array.from(l)) : Float64Array.from(v as number[])])),
    },
    units: {},
    view,
    lod: { msPerPx: 2, pricePerPx: 1 },
    style,
    tokens,
    zone: "UTC",
    read: null,
  }) as unknown as Input<never>;

const built = (i: Input<never>) => {
  const out = stats.build(i) as ReturnType<typeof stats.build> & object;
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  return out;
};

test("stats: a values product's rows in view, one box row per named column top first, signed ones filled by sign, the rows named in the note", () => {
  const i = input(STYLE, { span_ms: [5000, 5000, 5000], delta: [-40, 1660, 0], volume: [900, 1660, 3] }, [-20, 0, 5]);
  const out = built(i);
  const [delta, volume] = out.labels!;
  expect(out.labels).toHaveLength(2);
  for (const set of [delta!, volume!]) {
    expect([...set.x]).toEqual([t(0), t(5)]);
    expect([...set.x1!]).toEqual([t(5), t(10)]);
    expect([...set.row]).toEqual([1, 2]);
    expect(set.align).toBeUndefined();
    expect(set.cell).toBeUndefined();
  }
  expect([delta!.column, volume!.column]).toEqual(["delta", "volume"]);
  expect([...delta!.y, ...delta!.y1!]).toEqual([0.5, 0.5, 1, 1]);
  expect([...volume!.y, ...volume!.y1!]).toEqual([0, 0, 0.5, 0.5]);
  expect(out.note).toBe("Delta · Volume");
  // Delta 0 gets no fill; volume (unsigned) fills muted, its cells inside the span's 0.04 to 0.96.
  const r = out.rects!;
  expect([...r.row]).toEqual([1, 1, 2]);
  expect([...r.y0]).toEqual([0.5, 0, 0]);
  expect([...r.y1]).toEqual([1, 0.5, 0.5]);
  expect([...r.x0]).toEqual([t(0) + 200, t(0) + 200, t(5) + 200]);
  expect([...r.x1]).toEqual([t(5) - 200, t(5) - 200, t(10) - 200]);
  // The label boxes keep the whole span.
  expect([...delta!.x]).toEqual([t(0), t(5)]);
  // The host prints a figure in the compact form.
  expect(cellText((i.rows as unknown as Record<string, Float64Array>).delta![delta!.row[0]!]!, undefined, String)).toBe("1.66K");
});

test("stats: a cells product's scalar figures fill it; a negative figure is filled down; names default to the columns", () => {
  const out = built(input({ columns: "delta", signed: "delta" }, { span_ms: [5000], price: [[1, 2]], value: [[3, 4]], delta: [-2] }, [0]));
  expect(out.labels!.map((l) => l.column)).toEqual(["delta"]);
  expect(out.note).toBe("delta");
  expect([...out.rects!.rgba]).toEqual([0xff000073]);
  expect([...out.labels![0]!.y, ...out.labels![0]!.y1!]).toEqual([0, 1]);
});

test("stats: no columns, no span_ms or no row in view draw nothing; an unserved column or more names than columns is refused", () => {
  expect(stats.build(input({}, { span_ms: [1000], delta: [1] }, [0]))).toEqual({ note: "names no columns" });
  expect(stats.build(input(STYLE, { delta: [1], volume: [1] }, [0]))).toEqual({ note: "needs span_ms" });
  expect(stats.build(input(STYLE, { span_ms: [1000], delta: [1], volume: [1] }, [-60]))).toEqual({});
  expect(() => stats.build(input(STYLE, { span_ms: [1000], delta: [1] }, [0]))).toThrow("taji.stats column `volume` is not served");
  expect(() => stats.build(input({ ...STYLE, names: "Delta,Volume,Max" }, { span_ms: [1000], delta: [1], volume: [1] }, [0]))).toThrow("taji.stats names 3 rows for 2 columns");
  expect(stats.build(input({ ...STYLE, columns: "delta,volume,max_delta" }, { span_ms: [1000], delta: [1], volume: [1], max_delta: [1] }, [0])).note).toBe("Delta · Volume · max_delta");
});

const alpha = (rgba: number) => rgba & 0xff;

test("stats: a row's alpha is 0.15 + 0.30 x |v| / the row's largest; an unsigned row fills muted; zero and NaN fill nothing", () => {
  const out = built(input({ columns: "delta,volume", signed: "delta" }, { span_ms: [5000, 5000, 5000, 5000], delta: [-100, 50, 0, NaN], volume: [10, 0, NaN, 5] }, [0, 1, 2, 3]));
  const r = out.rects!;
  const at = (k: number) => Math.round((0.15 + 0.3 * k) * 255);
  // Delta rows (y 0.5..1): -100 down at 0.45, 50 up at 0.30; volume rows (y 0..0.5): 10 and 5 muted at 0.45 and 0.30.
  expect([...r.y0]).toEqual([0.5, 0.5, 0, 0]);
  expect([...r.row]).toEqual([0, 1, 0, 3]);
  expect([...r.rgba].map((c) => c >>> 8)).toEqual([0xff0000, 0x00ff00, 0x808080, 0x808080]);
  expect([...r.rgba].map(alpha)).toEqual([at(1), at(0.5), at(1), at(0.5)]);
});

test("stats: footRows names the text rows top first, `names` over `columns`; none where no column is named", () => {
  expect(stats.footRows({ columns: "delta,volume", names: "Delta" })).toEqual(["Delta", "volume"]);
  expect(stats.footRows({ columns: "delta" })).toEqual(["delta"]);
  expect(stats.footRows({})).toEqual([]);
});
