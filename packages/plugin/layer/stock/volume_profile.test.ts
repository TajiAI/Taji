import { expect, test } from "bun:test";
import { checkShapes, type Columns, type Input } from "../index";
import { STOCK } from "./index";
import { volumeProfile } from "./volume_profile";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const view = { x0: 0, x1: 1e6, y0: 0, y1: 200 };
const lod = { msPerPx: 1, pricePerPx: 0.01 };
const T = 1_790_000_000;

type Slice = { price: number[]; sell: number[]; buy: number[]; unknown: number[]; row: number | null; poc: number; val: number; vah: number };
// Rows 100, 100.5, 101, 101.5; value 10, 20, 40, 5; the value area 100.5..101, the POC 101.
const slice: Slice = { price: [100, 100.5, 101, 101.5], sell: [4, 5, 10, 1], buy: [5, 15, 20, 4], unknown: [1, 0, 10, 0], row: 0.5, poc: 101, val: 100.5, vah: 101 };
const older: Slice = { ...slice, price: [90], sell: [1], buy: [1], unknown: [0], poc: 90, val: 90, vah: 90 };
const input = (style: Input<never>["style"], slices = [older, slice]) => {
  const list = (k: "price" | "sell" | "buy" | "unknown") => slices.map((s) => Float64Array.from(s[k]));
  const figure = (k: "row" | "poc" | "val" | "vah") => Float64Array.from(slices, (s) => s[k] ?? NaN);
  const rows = {
    length: slices.length,
    ts_utc: Float64Array.from(slices, (_, i) => T + 86_400 * i),
    price: list("price"),
    sell: list("sell"),
    buy: list("buy"),
    unknown: list("unknown"),
    value: slices.map((s) => Float64Array.from(s.price, (_, i) => s.sell[i]! + s.buy[i]! + s.unknown[i]!)),
    row: figure("row"),
    poc: figure("poc"),
    val: figure("val"),
    vah: figure("vah"),
  };
  return { rows, units: {}, view, lod, style, tokens, zone: "UTC", read: null } as unknown as Input<never>;
};
const rgb = (c: number) => c >>> 8;
const alpha = (c: number) => c & 255;

test("volume profile: the newest row draws a bar a row from the axis edge, sell then buy then unknown, scaled to the busiest row", async () => {
  const i = input({});
  const out = await volumeProfile.build(i);
  const r = out.rects!;
  expect([...r.row]).toEqual(Array(10).fill(1));
  expect([...r.cell!]).toEqual([0, 0, 0, 1, 1, 2, 2, 2, 3, 3]);
  // Row 100: sell 4, buy 5, unknown 1 of the peak 40.
  expect([...r.x1.slice(0, 3)]).toEqual([1, 0.9, 0.775]);
  expect([...r.x0.slice(0, 3)]).toEqual([0.9, 0.775, 0.75]);
  expect([...r.rgba.slice(0, 3)].map(rgb)).toEqual([tokens.down, tokens.up, tokens.muted].map(rgb));
  // The busiest row fills the dock.
  expect(r.x0[7]).toBeCloseTo(0, 12);
  // A row is its label to its label plus the served row.
  expect([...r.y0.slice(0, 3)]).toEqual([100, 100, 100]);
  expect([...r.y1.slice(0, 3)]).toEqual([100.5, 100.5, 100.5]);
  checkShapes(out, i.rows as Columns<unknown>);
});

test("volume profile: the POC row is accent", async () => {
  const r = (await volumeProfile.build(input({}))).rects!;
  const poc = [...r.cell!].map((c, k) => (c === 2 ? rgb(r.rgba[k]!) : null)).filter((c) => c !== null);
  expect(poc).toEqual(Array(3).fill(rgb(tokens.accent)));
  expect([...r.rgba].filter((_, k) => r.cell![k] !== 2).map(rgb)).not.toContain(rgb(tokens.accent));
});

test("volume profile: rows outside val..vah are dimmer, at the style's opacity", async () => {
  const r = (await volumeProfile.build(input({ opacity: 0.5 }))).rects!;
  const byCell = (c: number) => [...new Set([...r.rgba].filter((_, k) => r.cell![k] === c).map(alpha))];
  expect([byCell(1), byCell(2)]).toEqual([[128], [128]]);
  expect([byCell(0), byCell(3)]).toEqual([[51], [51]]);
});

test("volume profile: sides = false draws one bar of value a row", async () => {
  const r = (await volumeProfile.build(input({ sides: false }))).rects!;
  expect([...r.cell!]).toEqual([0, 1, 2, 3]);
  expect([...r.x1]).toEqual([1, 1, 1, 1]);
  expect([...r.x0]).toEqual([0.75, 0.5, 0, 0.875]);
  expect(rgb(r.rgba[0]!)).toBe(rgb(tokens.muted));
  expect(rgb(r.rgba[2]!)).toBe(rgb(tokens.accent));
});

test("volume profile: labels are box labels of value over each traded row, the dock wide, set by the axis beside their bars; labels = false draws none", async () => {
  const traded = { ...slice, sell: [4, 0, 10, 1], buy: [5, 0, 20, 4], unknown: [1, 0, 10, 0] };
  const i = input({}, [traded]);
  const out = await volumeProfile.build(i);
  const l = out.labels![0]!;
  expect([l.column, l.align]).toEqual(["value", "end"]);
  expect([...l.cell!]).toEqual([0, 2, 3]);
  expect([...l.row]).toEqual([0, 0, 0]);
  expect([...l.x, ...l.x1!]).toEqual([0, 0, 0, 1, 1, 1]);
  expect([...l.y]).toEqual([100, 101, 101.5]);
  expect([...l.y1!]).toEqual([100.5, 101.5, 102]);
  checkShapes(out, i.rows as Columns<unknown>);
  expect((await volumeProfile.build(input({ labels: false }))).labels).toBeUndefined();
});

test("volume profile: range = view asks a range grid, session (the default) a session grid", () => {
  const ask = volumeProfile.ask!;
  expect(ask({ style: { range: "view" }, lod, words: { row: "0.25" } })).toEqual({ grid: "range" });
  expect(ask({ style: { range: "session" }, lod, words: { row: "0.25" } })).toEqual({ grid: "session" });
  expect(ask({ style: {}, lod, words: { row: "0.25" } })).toEqual({ grid: "session" });
});

test("volume profile: while the binding's row is 0 it asks the least 1-2-5 row 12 px tall, 4 px with labels = false", () => {
  const ask = volumeProfile.ask!;
  // 0.01 a px: 12 px is 0.12, so 0.2; 4 px is 0.04, so 0.05.
  expect(ask({ style: {}, lod, words: { row: "0" } }).words).toEqual({ row: "0.2" });
  expect(ask({ style: { labels: true }, lod, words: { row: "0" } }).words).toEqual({ row: "0.2" });
  // A binding carries each word it has, so none means the product has no row word.
  expect(ask({ style: {}, lod, words: {} })).toEqual({ grid: "session" });
  expect(ask({ style: { labels: false }, lod, words: { row: "0" } }).words).toEqual({ row: "0.05" });
  expect(ask({ style: {}, lod: { msPerPx: 1, pricePerPx: 1 / 12 }, words: { row: "0" } }).words).toEqual({ row: "1" });
});

test("volume profile: rows without figure columns draw every row at the style's opacity, no POC", async () => {
  const i = input({});
  const bare = { ...(i.rows as unknown as Record<string, unknown>) };
  for (const k of ["unknown", "row", "poc", "val", "vah"]) delete bare[k];
  const r = (await volumeProfile.build({ ...i, rows: bare } as unknown as Input<never>)).rects!;
  expect(new Set([...r.rgba].map(alpha))).toEqual(new Set([204]));
  expect([...r.rgba].map(rgb)).not.toContain(rgb(tokens.accent));
  expect([...r.cell!]).toEqual([0, 0, 1, 1, 2, 2, 3, 3]);
});

test("volume profile: no rows, or an empty newest row, draw nothing", async () => {
  expect(await volumeProfile.build(input({}, []))).toEqual({});
  expect(await volumeProfile.build(input({}, [{ ...slice, price: [], sell: [], buy: [], unknown: [] }]))).toEqual({});
});

test("volume profile: taji.volume_profile is a stock renderer", () => {
  expect(STOCK["taji.volume_profile"]).toBe(volumeProfile);
});
