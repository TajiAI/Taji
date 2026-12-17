import { expect, test } from "bun:test";
import { checkShapes, type Columns, type Input } from "../index";
import { profile } from "./profile";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const view = { x0: 0, x1: 1e6, y0: 0, y1: 100 };
const lod = { msPerPx: 1, pricePerPx: 1 };
const T = 1_790_000_000;

type Row = { ts_utc: number; price: readonly number[]; value: readonly number[] };
const input = (style: Input<never>["style"], extra: Record<string, unknown> = {}, rows = 1, pricePerPx = lod.pricePerPx) =>
  ({
    rows: { length: rows, ts_utc: Float64Array.from({ length: rows }, (_, i) => T + 5 * i), price: Array(rows).fill(Float64Array.of(10, 20, 30)), value: Array(rows).fill(Float64Array.of(10, -20, 5)), ...extra },
    units: {},
    view,
    lod: { ...lod, pricePerPx },
    style,
    tokens,
    zone: "UTC",
    read: null,
  }) as unknown as Input<Row>;
const alpha = (rgba: number, a: number) => ((rgba & 0xffffff00) | a) >>> 0;
const bucketed = { d0: [Float64Array.of(1, 4, 0)], d1_7: [Float64Array.of(2, 0, 0)], d8_30: [Float64Array.of(3, 0, 0)], d31_60: [Float64Array.of(0, 0, 0)], d61_120: [Float64Array.of(0, 0, 0)], d121: [Float64Array.of(0, 0, 0)] };
const stale = { from: T * 1000, to: (T + 5 + 11) * 1000 };

test("profile center: the default; bars grow from the midline and one zero line spans the dock", () => {
  const out = profile.build(input({}));
  const r = out.rects!;
  expect([...r.x0]).toEqual([0.5, 0, 0.5]);
  expect([...r.x1]).toEqual([0.75, 0.5, 0.625]);
  expect(out.segments).toHaveLength(1);
  expect([out.segments![0]!.x0[0], out.segments![0]!.x1[0]]).toEqual([0.5, 0.5]);
  expect(profile.build(input({ anchor: "center" }))).toEqual(out);
});

test("profile edge: every bar ends at the dock's edge and grows into the plot, the largest strike full width, with no zero line", () => {
  const i = input({ anchor: "edge" });
  const out = profile.build(i);
  const r = out.rects!;
  expect([...r.x1]).toEqual([1, 1, 1]);
  expect([...r.x0]).toEqual([0.5, 0, 0.75]);
  expect([...r.rgba]).toEqual([alpha(tokens.up, 204), alpha(tokens.down, 204), alpha(tokens.up, 204)]);
  expect(out.segments).toBeUndefined();
  checkShapes(out, i.rows as Columns<unknown>);
});

test("profile edge buckets: a strike's parts stack leftward without gaps, scaled to the largest strike's total", () => {
  const out = profile.build(input({ anchor: "edge", buckets: true }, bucketed));
  const r = out.rects!;
  // Strike 0 holds 1, 2, 3 (total 6, the peak), strike 1 holds 4.
  expect([...r.cell!]).toEqual([0, 0, 0, 1]);
  expect([...r.x1].map((v) => +v.toFixed(12))).toEqual([1, +(1 - 1 / 6).toFixed(12), 0.5, 1]);
  expect(r.x0[0]).toBeCloseTo(r.x1[1]!, 12);
  expect(r.x0[1]).toBeCloseTo(r.x1[2]!, 12);
  expect(r.x0[2]).toBeCloseTo(0, 12);
  expect(r.x0[3]).toBeCloseTo(1 - 4 / 6, 12);
});

test("profile: a stale row is muted with its age in the note, in both modes", () => {
  for (const anchor of ["center", "edge"]) {
    const i = { ...input({ anchor }, {}, 2), read: stale } as Input<Row>;
    const out = profile.build(i);
    expect(out.note).toBe(`as of ${new Intl.DateTimeFormat("en-GB", { timeZone: "UTC", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format((T + 5) * 1000)}`);
    expect([...out.rects!.rgba]).toEqual(Array(3).fill(alpha(tokens.muted, 204)));
    checkShapes(out, i.rows as Columns<unknown>);
  }
});

test("profile edge: under two strikes there are no shapes, the stale note still due", () => {
  const one = (read: Input<Row>["read"]) => ({ ...input({ anchor: "edge" }, { price: Array(2).fill(Float64Array.of(10)), value: Array(2).fill(Float64Array.of(10)) }, 2), read }) as Input<Row>;
  expect(profile.build(one(null))).toEqual({});
  expect(profile.build(one(stale)).note).toStartWith("as of ");
});

test("profile labels: rows of 13 px or more each print their served list column in the row, the dock wide, by the edge the bars are anchored to", () => {
  for (const anchor of ["center", "edge"]) {
    const i = input({ anchor, labels: "size" }, { size: [Float64Array.of(7, 8, 9)] }, 1, 10 / 13);
    const out = profile.build(i);
    const l = out.labels![0]!;
    expect(out.labels).toHaveLength(1);
    expect([l.column, l.align]).toEqual(["size", anchor === "edge" ? "end" : "start"]);
    expect([...l.x]).toEqual([0, 0, 0]);
    expect([...l.x1!]).toEqual([1, 1, 1]);
    expect([...l.y]).toEqual([5, 15, 25]);
    expect([...l.y1!]).toEqual([15, 25, 35]);
    expect([...l.cell!]).toEqual([0, 1, 2]);
    expect([...l.row]).toEqual([0, 0, 0]);
    checkShapes(out, i.rows as Columns<unknown>);
  }
});

test("profile labels: a level refused for room keeps smaller levels' labels out of its box", () => {
  const price = Float64Array.from({ length: 10 }, (_, i) => 10 + i);
  // 19 places; 17's box overlaps it, so 17 has none; 14's box clears 19's but overlaps 17's, so 14 (smaller than 17) has none either.
  const value = Float64Array.of(0, 0, 0, 0, 3, 0, 0, 90, 0, 100);
  const l = profile.build(input({ labels: "size" }, { price: [price], value: [value], size: [value] }, 1, 0.25)).labels![0]!;
  expect([...l.cell!]).toEqual([9]);
});

test("profile labels: absent, or naming no served list column, draws no labels", () => {
  expect(profile.build(input({})).labels).toBeUndefined();
  for (const labels of ["nope", "ts_utc", "", 3, true, "toString"]) expect(profile.build(input({ labels }, { size: [Float64Array.of(7, 8, 9)] })).labels).toBeUndefined();
});

test("profile labels: rows under 13 px label the largest levels in 13 px boxes inside the profile, none overlapping", () => {
  const price = Float64Array.from({ length: 10 }, (_, i) => 10 + i);
  // Rows are 4 px; boxes 3.25 price units. 19 (largest) clamps to the top, 18 then overlaps it, 14 fits, 10 clamps to the bottom and overlaps 14.
  const value = Float64Array.of(-70, 1, 2, 3, 80, 4, 60, 5, -90, 100);
  const i = input({ labels: "size" }, { price: [price], value: [value], size: [value] }, 1, 0.25);
  const out = profile.build(i);
  const l = out.labels![0]!;
  expect([...l.cell!]).toEqual([4, 9]);
  expect([...l.y]).toEqual([12.375, 16.25]);
  expect([...l.y1!]).toEqual([15.625, 19.5]);
  expect([l.column, l.align]).toEqual(["size", "start"]);
  expect([...l.x1!]).toEqual([1, 1]);
  checkShapes(out, i.rows as Columns<unknown>);
});
