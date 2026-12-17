import { expect, test } from "bun:test";
import { checkShapes, type Columns, type Input, type Mark, type Shapes } from "../index";
import { marks } from "./marks";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const T = 1_790_000_000;
const view = { x0: T * 1000, x1: (T + 100) * 1000, y0: 0, y1: 100 };
const fill = (rgba: number) => ((rgba & 0xffffff00) | 0x1f) >>> 0;

// Two rows by default: an hour's zone each, `until_utc` its end.
const zones = { ts_utc: [T, T + 10], until_utc: [T + 5, T + 15], low: [10, 20], high: [12, 24], mid: [11, 22], bias: [1, -1] };
type Cols = Record<string, (number | string)[]>;

const input = (m: Mark[], cols: Cols = zones, style: Input<never>["style"] = {}) => {
  const rows: Record<string, unknown> = { length: cols.ts_utc!.length };
  for (const [k, v] of Object.entries(cols)) rows[k] = typeof v[0] === "string" ? v : Float64Array.from(v as number[]);
  return { rows, units: { low: "price", high: "price", mid: "price" }, view, lod: { msPerPx: 2, pricePerPx: 0.5 }, style, tokens, zone: "UTC", read: null, marks: m } as unknown as Input<never>;
};
const built = (m: Mark[], cols?: Cols, style?: Input<never>["style"]) => {
  const i = input(m, cols, style);
  const out = marks.build(i);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  return out;
};
const plain = (o: object) => Object.fromEntries(Object.entries(o).map(([k, v]) => [k, ArrayBuffer.isView(v) ? [...(v as Float64Array)] : v]));
const s = (n: number) => (T + n) * 1000;

test("marks: none is no shapes", () => {
  expect(built([])).toEqual({});
  expect(marks.build({ ...input([]), marks: undefined })).toEqual({});
});

test("marks rect: a box low to high from the row's time to x2, filled faint in its tone", () => {
  const out = built([{ mark: "rect", x2: "until_utc", y: "low", y2: "high", tone: "ink" }]);
  expect(plain(out.rects!)).toEqual({ x0: [s(0), s(10)], x1: [s(5), s(15)], y0: [10, 20], y1: [12, 24], rgba: [fill(tokens.ink), fill(tokens.ink)], row: [0, 1] });
});

test("marks rect: x2 null or absent runs to view.x1, a zone still open", () => {
  expect([...built([{ mark: "rect", x2: "until_utc", y: "low", y2: "high" }], { ...zones, until_utc: [T + 5, NaN] }).rects!.x1]).toEqual([s(5), view.x1]);
  expect([...built([{ mark: "rect", y: "low", y2: "high" }]).rects!.x1]).toEqual([view.x1, view.x1]);
});

test("marks rect: an x column moves its start, and a null in it drops the row", () => {
  const out = built([{ mark: "rect", x: "until_utc", y: "low", y2: "high" }], { ...zones, until_utc: [T + 5, NaN] });
  expect(plain(out.rects!)).toMatchObject({ x0: [s(5)], row: [0] });
});

test("marks band: a box from the row's time to the next row's, the last to view.x1; a skipped row is a gap", () => {
  const cols = { ts_utc: [T, T + 10, T + 20], low: [10, NaN, 30], high: [12, 22, 32] };
  const out = built([{ mark: "band", y: "low", y2: "high" }], cols);
  expect(plain(out.rects!)).toEqual({ x0: [s(0), s(20)], x1: [s(10), view.x1], y0: [10, 30], y1: [12, 32], rgba: [fill(tokens.accent), fill(tokens.accent)], row: [0, 2] });
});

test("marks rect and band share one rect set, in list order", () => {
  const out = built([
    { mark: "band", y: "low", y2: "high" },
    { mark: "rect", y: "mid", y2: "high" },
  ]);
  expect([...out.rects!.y0]).toEqual([10, 20, 11, 22]);
  expect([...out.rects!.row]).toEqual([0, 1, 0, 1]);
});

test("marks segment: flat at y from the row's time to x2 or view.x1, its width and dash", () => {
  const out = built([{ mark: "segment", y: "mid", x2: "until_utc", width: 2, dash: true }], { ...zones, until_utc: [T + 5, NaN] });
  expect(out.segments!.map(plain)).toEqual([{ x0: [s(0), s(10)], x1: [s(5), view.x1], y0: [11, 22], y1: [11, 22], rgba: [tokens.accent, tokens.accent], row: [0, 1], widthPx: 2, dash: [6, 4] }]);
});

test("marks segment: with y2, from (x, y) to (x2, y2), a null at either end dropping the row; one set a mark", () => {
  const out = built([
    { mark: "segment", y: "low", x2: "until_utc", y2: "high" },
    { mark: "segment", y: "mid" },
  ], { ...zones, high: [12, NaN] });
  expect(out.segments!.map(plain)).toEqual([
    { x0: [s(0)], x1: [s(5)], y0: [10], y1: [12], rgba: [tokens.accent], row: [0], widthPx: 1 },
    { x0: [s(0), s(10)], x1: [view.x1, view.x1], y0: [11, 22], y1: [11, 22], rgba: [tokens.accent, tokens.accent], row: [0, 1], widthPx: 1 },
  ]);
});

test("marks circle: a disc of r px at (t, y), 4 by default, in its token as it is", () => {
  expect(plain(built([{ mark: "circle", y: "mid", tone: "ink", r: 3 }]).circles!)).toEqual({ x: [s(0), s(10)], y: [11, 22], rPx: [3, 3], rgba: [tokens.ink, tokens.ink], row: [0, 1] });
  expect([...built([{ mark: "circle", y: "mid", x: "until_utc" }]).circles!.x]).toEqual([s(5), s(15)]);
  expect([...built([{ mark: "circle", y: "mid" }]).circles!.rPx]).toEqual([4, 4]);
});

test("marks: a null in a required field draws no instance of that mark", () => {
  const out = built([{ mark: "circle", y: "mid" }, { mark: "rect", y: "low", y2: "high" }], { ...zones, mid: [NaN, 22], high: [12, NaN] });
  expect([...out.circles!.row]).toEqual([1]);
  expect([...out.rects!.row]).toEqual([0]);
});

test("marks side: above 0 up, below 0 down, 0 or null muted; a rect's at the fill alpha", () => {
  const cols = { ...zones, ts_utc: [T, T + 1, T + 2, T + 3], mid: [1, 2, 3, 4], low: [1, 2, 3, 4], high: [2, 3, 4, 5], bias: [1, -1, 0, NaN], until_utc: [T, T, T, T] };
  expect([...built([{ mark: "circle", y: "mid", side: "bias" }], cols).circles!.rgba]).toEqual([tokens.up, tokens.down, tokens.muted, tokens.muted]);
  expect([...built([{ mark: "rect", y: "low", y2: "high", side: "bias" }], cols).rects!.rgba]).toEqual([tokens.up, tokens.down, tokens.muted, tokens.muted].map(fill));
});

test("marks label: a box from (t, y), 64 px by 14 px, naming its column, with no name or suffix", () => {
  const out = built([{ mark: "label", y: "high", text: "mid" }]);
  expect(out.labels!.map(plain)).toEqual([{ x: [s(0), s(10)], y: [12, 24], x1: [s(0) + 128, s(10) + 128], y1: [19, 31], row: [0, 1], column: "mid", align: "start" }]);
  expect(out.note).toBeUndefined();
});

test("marks label: a string column widens every box 7 px a character of the longest text drawn; an empty text draws none", () => {
  const out = built([{ mark: "label", y: "high", text: "word" }], { ...zones, ts_utc: [T, T + 10, T + 20], high: [1, 2, 3], word: ["a".repeat(12), "", "b".repeat(5)] });
  const [g] = out.labels!;
  expect([...g!.row]).toEqual([0, 2]);
  expect([...g!.x1!].map((x, k) => (x - g!.x[k]!) / 2)).toEqual([84, 84]);
});

// 64 px at 2 ms a pixel is a 128 ms box, 7 price units tall: rows 50 ms apart overlap.
const near = { ...zones, ts_utc: [T, T + 0.05], high: [12, 12], mid: [11, 22] };

test("marks label: of two overlapping boxes the newer is kept", () => {
  expect([...built([{ mark: "label", y: "high", text: "mid" }], near).labels![0]!.row]).toEqual([1]);
});

test("marks label: disjoint boxes both stay, rows ascending", () => {
  expect([...built([{ mark: "label", y: "high", text: "mid" }], { ...near, high: [12, 40] }).labels![0]!.row]).toEqual([0, 1]);
});

test("marks label: two label marks overlapping each other keep the newest", () => {
  const out = built([{ mark: "label", y: "high", text: "mid" }, { mark: "label", y: "low", text: "bias" }], { ...near, low: [12, 12] });
  expect(out.labels!.map((g) => [g.column, [...g.row]])).toEqual([["mid", [1]]]);
});

test("marks label: zooming in keeps both", () => {
  const i = { ...input([{ mark: "label", y: "high", text: "mid" }], near), lod: { msPerPx: 0.1, pricePerPx: 0.5 } } as Input<never>;
  expect([...marks.build(i).labels![0]!.row]).toEqual([0, 1]);
});

test("marks: a column named but not served reads as all null and draws nothing", () => {
  expect(built([{ mark: "circle", y: "gone" }, { mark: "label", y: "high", text: "gone" }, { mark: "segment", y: "mid", x2: "gone" }])).toEqual({
    segments: [built([{ mark: "segment", y: "mid" }]).segments![0]!],
  });
});

test("marks: ts_ms is the row's instant where the rows hold it", () => {
  expect([...built([{ mark: "circle", y: "mid" }], { ...zones, ts_ms: [s(0) + 250, s(10) + 750] }).circles!.x]).toEqual([s(0) + 250, s(10) + 750]);
});

test("marks: a style holding up = #123456 changes nothing", () => {
  const m: Mark[] = [{ mark: "rect", y: "low", y2: "high", side: "bias" }, { mark: "circle", y: "mid", tone: "up" }];
  const a: Shapes = built(m);
  expect(built(m, zones, { up: "#123456" })).toEqual(a);
});
