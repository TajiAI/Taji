import { expect, test } from "bun:test";
import fixture from "../../../plugins/taji-gex/tests/fixture.json";
import { checkShapes, defineLayer, MAX_INSTANCES, MAX_RASTER_CELLS, MAX_RASTER_SIDE, NO_ROW, NOT_RECORDED, type Columns, type Input, type Shapes } from "./index";
import { BUDGET_MS, fresh, judge, STRIKES, WINDOW, type Judge } from "./budget";
import { shadeInputs, styleInputs, type ShaderModule } from "./shade";
import { STOCK } from "./stock";
import { levels } from "./stock/levels";
import { profile } from "./stock/profile";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const view = { x0: 0, x1: 10_000_000, y0: 5800, y1: 6200 };
const lod = { msPerPx: 1, pricePerPx: 1 };
const gamma = fixture.cases["gamma:usd"];

const UNITS: Record<string, string> = { spot: "price", flip: "price", call_wall: "price", put_wall: "price", magnet: "price", max_pain: "price", net: "usd" };

function levelRows(n: number, nanFlipAt = -1) {
  const rows = { length: n, ts_utc: new Float64Array(n) } as Record<string, Float64Array | number>;
  for (const key of Object.keys(gamma.levels)) rows[key] = new Float64Array(n).fill(gamma.levels[key as keyof typeof gamma.levels]);
  for (let i = 0; i < n; i++) (rows.ts_utc as Float64Array)[i] = fixture.now_utc + 60 * i;
  if (nanFlipAt >= 0) (rows.flip as Float64Array)[nanFlipAt] = NaN;
  return rows;
}

const levelInput = (rows: Record<string, Float64Array | number>, style: Input<never>["style"] = {}) =>
  ({ rows, units: UNITS, view, lod, style, tokens }) as unknown as Input<{ ts_utc: number } & Record<string, number>>;

test("levels: a step line per price column, each row to the next, the last to the view's end", () => {
  const { segments, labels } = levels.build(levelInput(levelRows(3)));
  const spot = segments!.find((s) => s.y0[0] === gamma.levels.flip)!;
  expect([...spot.x0]).toEqual([1796050800000, 1796050860000, 1796050920000]);
  expect([...spot.x1]).toEqual([1796050860000, 1796050920000, view.x1]);
  expect([...spot.row]).toEqual([0, 1, 2]);
  expect(segments!.reduce((n, s) => n + s.x0.length, 0)).toBe(15);
  expect(labels!.map((l) => l.column)).toEqual(["flip", "call_wall", "put_wall", "magnet", "max_pain"]);
  expect([...labels![0]!.y]).toEqual([gamma.levels.flip]);
  expect([...labels![0]!.row]).toEqual([2]);
});

test("levels: a NaN flip draws nothing for that row; the emphasised column is 2px, the rest 1px", () => {
  const { segments } = levels.build(levelInput(levelRows(3, 1), { emphasis: "flip" }));
  const flip = segments!.filter((s) => s.widthPx === 2);
  expect(flip).toHaveLength(1);
  expect([...flip[0]!.row]).toEqual([0, 2]);
  expect(segments!.filter((s) => s.widthPx === 1).every((s) => s.x0.length === 3)).toBe(true);
});

test("levels: the first price column is emphasised by default; colours follow the token order", () => {
  const { segments } = levels.build(levelInput(levelRows(2)));
  expect(segments!.filter((s) => s.widthPx === 2).map((s) => s.y0[0])).toEqual([gamma.levels.flip]);
  const byY = (y: number) => segments!.find((s) => s.y0[0] === y)!.rgba[0];
  expect(byY(gamma.levels.flip)).toBe(tokens.accent);
  expect(byY(gamma.levels.call_wall)).toBe(tokens.up);
  expect(byY(gamma.levels.put_wall)).toBe(tokens.down);
});

test("checkShapes: a note is one line of text", () => {
  const rows = { length: 0 } as Columns<unknown>;
  expect(() => checkShapes({ note: "CME · 10 levels" }, rows)).not.toThrow();
  expect(() => checkShapes({ note: "a\nb" }, rows)).toThrow("note is not one line");
  expect(() => checkShapes({ note: 7 as unknown as string }, rows)).toThrow("note is not one line");
});

test("checkShapes: a label's name is one line of text", () => {
  const rows = { length: 1, p: Float64Array.of(1) } as unknown as Columns<unknown>;
  const label = (name: unknown) => ({ labels: [{ x: Float64Array.of(0), y: Float64Array.of(1), row: Uint32Array.of(0), column: "p", name: name as string }] });
  expect(() => checkShapes(label("0DTE wall"), rows)).not.toThrow();
  expect(() => checkShapes(label("a\nb"), rows)).toThrow("labels: name is not one line");
  expect(() => checkShapes(label(7), rows)).toThrow("labels: name is not one line");
});

test("levels: style columns names the price columns drawn; absent or empty draws them all", () => {
  const drawn = (style: Input<never>["style"]) => levels.build(levelInput(levelRows(2), style)).labels!.map((l) => l.column);
  expect(drawn({ columns: "flip, magnet" })).toEqual(["flip", "magnet"]);
  expect(drawn({ columns: "" })).toEqual(["flip", "call_wall", "put_wall", "magnet", "max_pain"]);
  expect(drawn({})).toEqual(drawn({ columns: "" }));
});

test("levels: the emphasised column is solid in accent; the others dashed [6, 4], never accent or muted, up, down, then ink", () => {
  const { segments } = levels.build(levelInput(levelRows(2), { emphasis: "put_wall" }));
  const of = (y: number) => segments!.find((s) => s.y0[0] === y)!;
  expect(of(gamma.levels.put_wall).dash).toBeUndefined();
  expect(of(gamma.levels.put_wall).rgba[0]).toBe(tokens.accent);
  const rest = segments!.filter((s) => s.dash);
  expect(rest).toHaveLength(4);
  expect(rest.every((s) => s.dash![0] === 6 && s.dash![1] === 4)).toBe(true);
  expect(rest.map((s) => s.rgba[0])).toEqual([tokens.up, tokens.down, tokens.ink, tokens.ink]);
  expect(rest.some((s) => s.rgba[0] === tokens.accent)).toBe(false);
  expect(segments!.some((s) => s.rgba[0] === tokens.muted)).toBe(false);
});

const strikes = gamma.strikes;
const column = (k: keyof (typeof strikes)[number]) => [Float64Array.from(strikes.map((s) => s[k]))];
function profileInput(style: Input<never>["style"] = {}) {
  const rows = { length: 1, ts_utc: Float64Array.of(fixture.now_utc), price: column("price"), value: column("value"), d0: column("d0"), d1_7: column("d1_7"), d8_30: column("d8_30"), d31_60: column("d31_60"), d61_120: column("d61_120"), d121: column("d121") };
  return { rows, units: {}, view, lod, style, tokens } as unknown as Input<{ ts_utc: number; price: readonly number[]; value: readonly number[] }>;
}

test("profile: a rect a strike, positive right and negative left, the largest |net| at the edge", () => {
  const { rects, segments } = profile.build(profileInput());
  const r = rects!;
  expect(r.x0).toHaveLength(4);
  strikes.forEach((s, i) => {
    if (s.value > 0) expect(r.x0[i]).toBe(0.5);
    else expect(r.x1[i]).toBe(0.5);
    expect(r.rgba[i]! >>> 8).toBe((s.value > 0 ? tokens.up : tokens.down) >>> 8);
    expect(r.rgba[i]! & 255).toBe(204);
  });
  const peak = strikes.findIndex((s) => s.value === Math.max(...strikes.map((one) => one.value)));
  expect(r.x1[peak]).toBeCloseTo(1, 12);
  expect(Math.min(...r.x0, ...r.x1)).toBeGreaterThanOrEqual(0);
  expect(Math.max(...r.x0, ...r.x1)).toBeLessThanOrEqual(1);
  expect(segments).toHaveLength(1);
  expect([segments![0]!.x0[0], segments![0]!.x1[0], segments![0]!.y0[0], segments![0]!.y1[0]]).toEqual([0.5, 0.5, view.y0, view.y1]);
});

test("profile: each strike's y bounds meet its neighbours at midpoints; an end mirrors its one neighbour", () => {
  const r = profile.build(profileInput()).rects!;
  for (let i = 0; i < 3; i++) expect(r.y1[i]).toBe(r.y0[i + 1]!);
  expect(r.y0[0]).toBe(5875);
  expect(r.y1[3]).toBe(6200);
  expect(r.y1[0]).toBe(5925);
});

test("profile buckets: six rects a strike, their signed widths summing to the net's", () => {
  const { rects } = profile.build(profileInput({ buckets: true }));
  const r = rects!;
  const nonzero = (s: (typeof strikes)[number]) => [s.d0, s.d1_7, s.d8_30, s.d31_60, s.d61_120, s.d121].filter((v) => v !== 0).length;
  expect(r.x0).toHaveLength(strikes.reduce((n, s) => n + nonzero(s), 0));
  const peak = Math.max(...strikes.map((s) => Math.abs(s.value)));
  // Strike 6050 has two non-zero buckets: d0 positive and d8_30 negative.
  const at = [...r.y0].map((y, i) => (y === 6000 ? i : -1)).filter((i) => i >= 0);
  const signed = at.reduce((sum, i) => sum + (r.x0[i] === 0.5 ? r.x1[i]! - r.x0[i]! : -(r.x1[i]! - r.x0[i]!)), 0);
  expect(at).toHaveLength(2);
  expect(signed).toBeCloseTo((0.5 * Math.max(...strikes.map((s) => s.value))) / peak, 10);
});

test("profile buckets: a full stack is six rects, outward in order, on a ramp from accent toward muted", () => {
  const full = { ...profileInput({ buckets: true }) } as unknown as { rows: Record<string, unknown> };
  for (const b of ["d0", "d1_7", "d8_30", "d31_60", "d61_120", "d121"]) full.rows[b] = [Float64Array.of(1, 1, 1, 1)];
  full.rows.value = [Float64Array.of(6, 6, 6, 6)];
  const r = profile.build(full as unknown as Input<{ ts_utc: number; price: readonly number[]; value: readonly number[] }>).rects!;
  expect(r.x0).toHaveLength(24);
  expect([...r.x0].slice(0, 6)).toEqual([0.5, 0.5 + 1 / 12, 0.5 + 2 / 12, 0.5 + 3 / 12, 0.5 + 4 / 12, 0.5 + 5 / 12].map((v) => expect.closeTo(v, 12)) as never);
  expect(r.rgba[0]! >>> 8).toBe(tokens.accent >>> 8);
  expect(r.rgba[5]! >>> 8).toBe(tokens.muted >>> 8);
});

test("profile: a book older than the read's end by over two of its row intervals draws muted, its age in the note", () => {
  // Rows 5 s apart, the newest at 10:13:25 ET.
  const t = 1_790_000_000;
  const at = (to: number | null) => {
    const one = profileInput();
    const rows = { length: 2, ts_utc: Float64Array.of(t, t + 5), price: [...column("price"), ...column("price")], value: [...column("value"), ...column("value")] };
    return profile.build({ ...one, rows, zone: "America/New_York", read: to === null ? null : { from: t * 1000, to: to * 1000 } } as typeof one);
  };
  const fresh = at(t + 15);
  expect(fresh.note).toBeUndefined();
  expect([...fresh.rects!.rgba].some((c) => c >>> 8 !== tokens.muted >>> 8)).toBe(true);
  const stale = at(t + 16);
  expect(stale.note).toBe("as of 10:13:25");
  expect([...stale.rects!.rgba]).toEqual(Array(4).fill(((tokens.muted & 0xffffff00) | 204) >>> 0));
  expect(at(null).note).toBeUndefined();
});

test("a layer over 500,000 instances throws, naming the cap", () => {
  expect(() => levels.build(levelInput(levelRows(MAX_INSTANCES + 1)))).toThrow("500,000");
  const wide = defineLayer<{ ts_utc: number }>({ build: () => ({ rects: { x0: new Float64Array(MAX_INSTANCES + 1), x1: new Float64Array(), y0: new Float64Array(), y1: new Float64Array(), rgba: new Uint32Array(), row: new Uint32Array() } }) });
  expect(() => wide.build({ rows: { length: 0 } as Columns<{ ts_utc: number }>, units: {}, view, lod, style: {}, tokens, zone: "UTC", read: null })).toThrow("500,000");
});

test("STOCK names the stock renderers", () => {
  expect(Object.keys(STOCK)).toEqual(["taji.levels", "taji.columns", "taji.profile", "taji.heatmap", "taji.bubbles", "taji.footprint", "taji.volume_profile", "taji.stats", "taji.marks"]);
  expect(STOCK["taji.profile"]).toBe(profile);
});

test("profile: each rect's cell is its strike's index, the bucket rects of one strike sharing it", () => {
  expect([...profile.build(profileInput()).rects!.cell!]).toEqual([0, 1, 2, 3]);
  const { cell } = profile.build(profileInput({ buckets: true })).rects!;
  expect(cell!.length).toBeGreaterThan(4);
  expect([...cell!]).toEqual([...cell!].sort());
  expect(new Set(cell).size).toBeLessThanOrEqual(4);
});

const checkRows = { length: 2, price: [Float64Array.of(1, 2, 3), Float64Array.of(1, 2)], ts_utc: Float64Array.of(1, 2) } as unknown as Columns<unknown>;
const rect = (over: Partial<NonNullable<Shapes["rects"]>> = {}): Shapes => ({
  rects: { x0: Float64Array.of(0, 0), x1: Float64Array.of(1, 1), y0: Float64Array.of(0, 0), y1: Float64Array.of(1, 1), rgba: Uint32Array.of(1, 1), row: Uint32Array.of(0, 1), cell: Uint32Array.of(2, 1), ...over },
});
const seg = (over: Record<string, unknown> = {}): Shapes => ({
  segments: [{ x0: Float64Array.of(0), y0: Float64Array.of(0), x1: Float64Array.of(1), y1: Float64Array.of(0), rgba: Uint32Array.of(1), row: Uint32Array.of(0), widthPx: 1, ...over }],
});

test("checkShapes passes a sound set and names each fault", () => {
  expect(() => checkShapes(rect(), checkRows)).not.toThrow();
  expect(() => checkShapes({}, checkRows)).not.toThrow();
  expect(() => checkShapes(rect({ x1: Float64Array.of(1) }), checkRows)).toThrow("rects: x1 has 1 entries but x0 has 2");
  expect(() => checkShapes(rect({ row: Uint32Array.of(0, 2) }), checkRows)).toThrow("row 2 is past the 2 rows");
  expect(() => checkShapes(rect({ cell: Uint32Array.of(3, 1) }), checkRows)).toThrow("cell 3 is past the 3 entries of row 0's list");
  expect(() => checkShapes(rect({ cell: Uint32Array.of(2, 2) }), checkRows)).toThrow("cell 2 is past the 2 entries of row 1's list");
  expect(() => checkShapes(rect(), { length: 2 } as Columns<unknown>)).toThrow("cell 2 is past the 0 entries");
  const nulled = { ...checkRows, delta_at: [new Float64Array(0), Float64Array.of(5, 6)] } as unknown as Columns<unknown>;
  expect(() => checkShapes(rect(), nulled)).not.toThrow();
  expect(() => checkShapes(seg({ widthPx: 4 }), checkRows)).toThrow("widthPx 4");
  expect(() => checkShapes(seg({ cell: Uint32Array.of(2) }), checkRows)).not.toThrow();
  expect(() => checkShapes(seg({ y1: new Float64Array(2) }), checkRows)).toThrow("segments: y1 has 2 entries");
  expect(() => checkShapes({ labels: [{ x: Float64Array.of(0), y: Float64Array.of(0), row: Uint32Array.of(0), column: "net" }] }, checkRows)).toThrow("column net is not served");
  expect(() => checkShapes({ labels: [{ x: Float64Array.of(0), y: Float64Array.of(0), row: Uint32Array.of(0), column: "ts_utc" }] }, checkRows)).not.toThrow();
  expect(() => checkShapes({ circles: { x: Float64Array.of(0), y: Float64Array.of(0), rPx: new Float32Array(1), rgba: new Uint32Array(1), row: Uint32Array.of(5) } }, checkRows)).toThrow("circles: row 5");
});

test("checkShapes: a boxed label has x1 and y1 together, of one length, and align is start or end", () => {
  const f = (n: number) => new Float64Array(n);
  const label = (o: object) => ({ labels: [{ x: f(2), y: f(2), row: Uint32Array.of(0, 1), column: "ts_utc", ...o }] });
  expect(() => checkShapes(label({ x1: f(2), y1: f(2), align: "start" }), checkRows)).not.toThrow();
  expect(() => checkShapes(label({ x1: f(2), y1: f(2), align: "end" }), checkRows)).not.toThrow();
  expect(() => checkShapes(label({}), checkRows)).not.toThrow();
  expect(() => checkShapes(label({ x1: f(2) }), checkRows)).toThrow("labels: x1 and y1 come together");
  expect(() => checkShapes(label({ y1: f(2) }), checkRows)).toThrow("labels: x1 and y1 come together");
  expect(() => checkShapes(label({ x1: f(1), y1: f(2) }), checkRows)).toThrow("labels: x1 has 1 entries but x has 2");
  expect(() => checkShapes(label({ x1: f(2), y1: f(2), align: "right" }), checkRows)).toThrow('align right is not "start" or "end"');
});

test("checkShapes: a label names its cell in a list column, and a scalar column takes none", () => {
  const f = (n: number) => new Float64Array(n);
  const label = (o: object) => ({ labels: [{ x: f(2), y: f(2), row: Uint32Array.of(0, 1), column: "price", ...o }] });
  expect(() => checkShapes(label({ cell: Uint32Array.of(2, 1), x1: f(2), y1: f(2) }), checkRows)).not.toThrow();
  expect(() => checkShapes(label({ x1: f(2), y1: f(2) }), checkRows)).toThrow("column price is a list column and needs cell");
  expect(() => checkShapes(label({ cell: Uint32Array.of(0) }), checkRows)).toThrow("labels: cell has 1 entries but x has 2");
  expect(() => checkShapes(label({ cell: Uint32Array.of(0, 2) }), checkRows)).toThrow("cell 2 is past the 2 entries of row 1's list");
  expect(() => checkShapes({ labels: [{ x: f(1), y: f(1), row: Uint32Array.of(0), column: "ts_utc", cell: Uint32Array.of(0) }] }, checkRows)).toThrow("column ts_utc is a scalar column, so cell is refused");
});

test("checkShapes caps the raster's cells and sides and holds value to w * h and row to w, each under the rows served or NO_ROW", () => {
  const raster = (w: number, h: number, over: Record<string, unknown> = {}) => ({
    raster: { x0: 0, x1: 1, y0: 0, y1: 1, w, h, value: new Float32Array(w * h).fill(NOT_RECORDED), row: new Uint32Array(w), ...over },
  });
  expect(() => checkShapes(raster(4, 2), checkRows)).not.toThrow();
  expect(() => checkShapes(raster(4, 2, { value: new Float32Array(7) }), checkRows)).toThrow("value has 7 entries but w * h is 8");
  expect(() => checkShapes(raster(MAX_RASTER_CELLS / 1000 + 1, 1000), checkRows)).toThrow("4,000,000");
  expect(() => checkShapes(raster(MAX_RASTER_SIDE + 1, 1), checkRows)).toThrow("a side is at most 8,192");
  expect(() => checkShapes(raster(1, MAX_RASTER_SIDE + 1), checkRows)).toThrow("a side is at most 8,192");
  expect(() => checkShapes(raster(MAX_RASTER_SIDE, 1), checkRows)).not.toThrow();
  expect(() => checkShapes(raster(4, 2, { row: new Uint32Array(3) }), checkRows)).toThrow("row has 3 entries but w is 4");
  expect(() => checkShapes(raster(4, 2, { row: Uint32Array.of(0, 1, 1, 0) }), checkRows)).not.toThrow();
  expect(() => checkShapes(raster(4, 2, { row: Uint32Array.of(0, 1, NO_ROW, 0) }), checkRows)).not.toThrow();
  expect(() => checkShapes(raster(4, 2, { row: Uint32Array.of(0, 2, 0, 0) }), checkRows)).toThrow("raster: row 2 is past the 2 rows");
});

test("defineLayer checks what its build returns", () => {
  const bad = defineLayer<{ ts_utc: number }>({ build: () => rect({ row: Uint32Array.of(0, 9) }) });
  expect(() => bad.build({ rows: checkRows as Columns<{ ts_utc: number }>, units: {}, view, lod, style: {}, tokens, zone: "UTC", read: null })).toThrow("row 9");
});

const module_: ShaderModule = { wrapper: "", module: "", row: ["price", "value"], style: ["opacity", "buckets", "dim"] };
const shadeRows = { length: 2, price: [Float64Array.of(10, 20, 30), Float64Array.of(1, 2)], value: [Float64Array.of(-4, 2, 1), Float64Array.of(8, 0)], spot: Float64Array.of(100, 200) } as unknown as Columns<unknown>;
const shadeRects = (cells: number[], rowsOf: number[]) => {
  const n = cells.length;
  return { x0: new Float64Array(n), x1: new Float64Array(n), y0: new Float64Array(n), y1: new Float64Array(n), rgba: new Uint32Array(n), row: Uint32Array.from(rowsOf), cell: Uint32Array.from(cells) };
};

test("shadeInputs: each row field per rect, a list column at the rect's cell, a plain column at its row", () => {
  const { attributes } = shadeInputs(shadeRects([2, 0, 1], [0, 0, 1]), shadeRows, { ...module_, row: ["price", "spot"] });
  expect(Object.keys(attributes)).toEqual(["r_price", "r_spot"]);
  expect([...attributes.r_price!]).toEqual([30, 10, 2]);
  expect([...attributes.r_spot!]).toEqual([100, 100, 200]);
  expect(attributes.r_price).toBeInstanceOf(Float32Array);
});

test("shadeInputs: t is |value| over the largest |value| among the rects", () => {
  const { t } = shadeInputs(shadeRects([0, 1, 2, 0], [0, 0, 0, 1]), shadeRows, module_);
  expect([...t]).toEqual([0.5, 0.25, 0.125, 1]);
  expect(t).toBeInstanceOf(Float32Array);
  expect([...shadeInputs(shadeRects([0], [0]), shadeRows, { ...module_, row: ["price"] }).t]).toEqual([0]);
  expect([...shadeInputs(shadeRects([1], [1]), shadeRows, module_).t]).toEqual([0]);
});

test("styleInputs: s_<field> for the module's style words; opacity defaults to 1, a bool is 0 or 1", () => {
  expect(styleInputs({ buckets: true, dim: 0.25, extra: 9 }, module_)).toEqual({ s_opacity: 1, s_buckets: 1, s_dim: 0.25 });
  expect(styleInputs({ opacity: 0.4, buckets: false }, module_)).toEqual({ s_opacity: 0.4, s_buckets: 0, s_dim: 0 });
});

const feed = (j: Judge, ms: number, n = WINDOW) => {
  let off: string | null = null;
  for (let i = 0; i < n; i++) ({ next: j, off } = judge(j, ms));
  return { j, off };
};

test("judge: STRIKES windows in a row over the budget answer off with the median; a window within it resets the count", () => {
  expect([BUDGET_MS, WINDOW, STRIKES]).toEqual([2, 30, 3]);
  let j = fresh();
  for (let w = 1; w < STRIKES; w++) {
    const r = feed(j, 3.4);
    expect(r.off).toBeNull();
    j = r.j;
  }
  expect(feed(j, 3.4).off).toBe("3.4ms/2ms");
  const reset = feed(feed(feed(fresh(), 3).j, 3).j, 1.9);
  expect(feed(reset.j, 3).off).toBeNull();
});

test("judge: answers only on the window's last sample, on the median, and does not mutate its argument", () => {
  const j = fresh();
  const { next } = judge(j, 9);
  expect(j.samples).toEqual([]);
  expect(next.samples).toEqual([9]);
  let w = fresh();
  for (let i = 0; i < WINDOW - 1; i++) w = judge(w, i < 10 ? 50 : 1).next;
  expect(w.samples.length).toBe(WINDOW - 1);
  expect(judge(w, 1).next).toEqual({ samples: [], over: 0 });
  const spiky = feed(feed(feed(fresh(), 1.5).j, 1.5).j, 1.5);
  expect(spiky.off).toBeNull();
});
