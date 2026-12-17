import { expect, test } from "bun:test";
import { checkShapes, type Columns, type Input } from "../index";
import { levels } from "./levels";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const T = 1_790_000_000;
const view = { x0: T * 1000, x1: (T + 4) * 1000, y0: 0, y1: 100 };

const input = (style: Input<never>["style"], bid: number[], ask: number[]) =>
  ({
    rows: { length: bid.length, ts_utc: Float64Array.from(bid, (_, i) => T + i), bid: Float64Array.from(bid), ask: Float64Array.from(ask) },
    units: { bid: "price", ask: "price" },
    view,
    lod: { msPerPx: 1, pricePerPx: 1 },
    style,
    tokens,
    zone: "UTC",
    read: null,
  }) as unknown as Input<never>;
const lines = (s: ReturnType<typeof levels.build>) => s.segments!.map((g) => ({ x0: [...g.x0], y0: [...g.y0], x1: [...g.x1], y1: [...g.y1], rgba: [...g.rgba], row: [...g.row], widthPx: g.widthPx, dash: g.dash }));

test("levels flat, the default: a held line a column, the emphasised column solid and gold, the rest dashed", () => {
  const i = input({}, [10, 11], [12, 12]);
  const out = levels.build(i);
  expect(levels.build(input({ path: "flat" }, [10, 11], [12, 12]))).toEqual(out);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  expect(lines(out)).toEqual([
    { x0: [T * 1000, (T + 1) * 1000], y0: [12, 12], x1: [(T + 1) * 1000, view.x1], y1: [12, 12], rgba: [tokens.up, tokens.up], row: [0, 1], widthPx: 1, dash: [6, 4] },
    { x0: [T * 1000, (T + 1) * 1000], y0: [10, 11], x1: [(T + 1) * 1000, view.x1], y1: [10, 11], rgba: [tokens.accent, tokens.accent], row: [0, 1], widthPx: 2, dash: undefined },
  ]);
});

test("levels step: each column is held to the next row and a riser joins a change; solid, 1px, bid up, ask down", () => {
  const i = input({ path: "step" }, [10, 11, 11, 9], [12, 12, 13, 13]);
  const out = levels.build(i);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  const [bid, ask] = lines(out);
  const t = (i: number) => (T + i) * 1000;
  expect(bid).toEqual({
    x0: [t(0), t(1), t(2), t(3), t(1), t(3)],
    y0: [10, 11, 11, 9, 10, 11],
    x1: [t(1), t(2), t(3), view.x1, t(1), t(3)],
    y1: [10, 11, 11, 9, 11, 9],
    rgba: Array(6).fill(tokens.up),
    row: [0, 1, 2, 3, 1, 3],
    widthPx: 1,
    dash: undefined,
  });
  expect(ask).toMatchObject({ x0: [t(0), t(1), t(2), t(3), t(2)], y0: [12, 12, 13, 13, 12], y1: [12, 12, 13, 13, 13], rgba: Array(5).fill(tokens.down), widthPx: 1, dash: undefined });
});

test("levels step: a NaN on either side of a change joins nothing, and the labels are the flat ones", () => {
  const i = input({ path: "step" }, [10, NaN, 11], [12, 12, 12]);
  const out = levels.build(i);
  expect(lines(out)[0]!.x0).toEqual([T * 1000, (T + 2) * 1000]);
  expect(lines(out)[0]!.row).toEqual([0, 2]);
  expect(out.labels).toEqual(levels.build(input({}, [10, NaN, 11], [12, 12, 12])).labels);
});

test("levels in one tone: every column in ink, the emphasised one gold and 2px on a step path too", () => {
  const step = lines(levels.build(input({ path: "step", tone: "one", emphasis: "bid" }, [10, 11], [12, 13])));
  expect(step.map((g) => [g.rgba[0], g.widthPx])).toEqual([
    [tokens.ink, 1],
    [tokens.accent, 2],
  ]);
  const flat = lines(levels.build(input({ tone: "one", emphasis: "ask" }, [10, 11], [12, 12])));
  expect(flat.map((g) => [g.rgba[0], g.widthPx, g.dash])).toEqual([
    [tokens.ink, 1, [6, 4]],
    [tokens.accent, 2, undefined],
  ]);
});

test("levels with labels false: the same lines, no labels; up and down replace the theme's", () => {
  const out = levels.build(input({ path: "step", labels: false, up: "#0cb460", down: "#d4282a" }, [10, 11], [12, 13]));
  expect(out.labels).toEqual([]);
  expect(lines(out).map((g) => g.rgba[0])).toEqual([0x0cb460ff, 0xd4282aff]);
  expect(lines(out).map((g) => g.x0)).toEqual(lines(levels.build(input({ path: "step" }, [10, 11], [12, 13]))).map((g) => g.x0));
});

test("levels refuses another path, naming the two", () => {
  expect(() => levels.build(input({ path: "smooth" }, [10], [12]))).toThrow("taji.levels path `smooth` is not flat or step");
});

test("levels with count: each label ends with the last row's count and the note is `n = <count>`", () => {
  const base = input({ path: "step", count: "n" }, [10, 11], [12, 13]);
  const i = { ...base, rows: { ...(base.rows as object), n: Float64Array.of(64, 64) }, units: { ...base.units, n: "int" } } as unknown as Input<never>;
  const out = levels.build(i);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  expect(out.labels!.map((l) => l.suffix)).toEqual([" · 64", " · 64"]);
  expect(out.note).toBe("n = 64");
  const plain = levels.build(input({ path: "step" }, [10, 11], [12, 13]));
  expect(plain.note).toBeUndefined();
  expect(plain.labels!.every((l) => l.suffix === undefined)).toBe(true);
});

// Three rows of a band pair p25:p75, a count n, an inside count and a list price column `lines` of three entries.
const fanned = (style: Input<never>["style"], lines: number[][] = [[1, 2, 3], [2, 3, 4], [3, 4, 5]]) =>
  ({
    rows: {
      length: lines.length,
      ts_utc: Float64Array.from(lines, (_, i) => T + i),
      p25: Float64Array.from(lines, (_, i) => 10 + i),
      p75: Float64Array.from(lines, (_, i) => 20 + i),
      n: Float64Array.from(lines, () => 34),
      inside: Float64Array.from(lines, () => 16),
      near: Float64Array.from(lines, () => 1),
      lines: lines.map((l) => Float64Array.from(l)),
    },
    units: { p25: "price", p75: "price", n: "int", inside: "int", near: "int", lines: "price" },
    view,
    lod: { msPerPx: 2, pricePerPx: 0.5 },
    style,
    tokens,
    zone: "UTC",
    read: null,
  }) as unknown as Input<never>;
const fans = (s: ReturnType<typeof levels.build>) => s.segments!.filter((g) => g.cell).map((g) => ({ ...lines({ segments: [g] })[0]!, cell: [...g.cell!] }));
const checks = (i: Input<never>) => expect(() => checkShapes(levels.build(i), i.rows as Columns<unknown>)).not.toThrow();
const faint = (a: number) => ((tokens.accent & 0xffffff00) | a) >>> 0;

test("levels: a list column not named draws nothing; the scalar price columns draw as before", () => {
  const i = fanned({});
  const out = levels.build(i);
  checks(i);
  expect(fans(out)).toEqual([]);
  expect(out.labels!.map((l) => l.column)).toEqual(["p25", "p75"]);
});

test("levels with a named list column: one joined line an entry, row i and cell j, accent at 0x80, no labels", () => {
  const i = fanned({ columns: "lines" });
  const out = levels.build(i);
  checks(i);
  const t = (k: number) => (T + k) * 1000;
  expect(out.labels).toEqual([]);
  expect(fans(out)).toEqual([
    {
      x0: [t(0), t(0), t(0), t(1), t(1), t(1)],
      y0: [1, 2, 3, 2, 3, 4],
      x1: [t(1), t(1), t(1), t(2), t(2), t(2)],
      y1: [2, 3, 4, 3, 4, 5],
      rgba: Array(6).fill(faint(0x80)),
      row: [0, 0, 0, 1, 1, 1],
      cell: [0, 1, 2, 0, 1, 2],
      widthPx: 1,
      dash: undefined,
    },
  ]);
});

test("levels fan: a NaN end or an entry missing in either row skips that segment", () => {
  const out = levels.build(fanned({ columns: "lines" }, [[1, 2, 3], [2, NaN], [3, 4, 5]]));
  expect(fans(out)[0]!.row).toEqual([0, 1]);
  expect(fans(out)[0]!.cell).toEqual([0, 0]);
});

test("levels lit: entries below the last row's count in ink at 2px over the rest at 0x1f; 0 or no column lights none", () => {
  const i = fanned({ columns: "lines", lit: "near" });
  checks(i);
  const [dim, lit] = fans(levels.build(i));
  expect([dim!.cell, dim!.rgba[0], dim!.widthPx]).toEqual([[1, 2, 1, 2], faint(0x1f), 1]);
  expect([lit!.cell, lit!.rgba[0], lit!.widthPx]).toEqual([[0, 0], tokens.ink, 2]);
  const zero = fanned({ columns: "lines", lit: "near" });
  (zero.rows as unknown as { near: Float64Array }).near.fill(0);
  for (const style of [{ columns: "lines", lit: "missing" }, { columns: "lines", lit: "" }])
    expect(fans(levels.build(fanned(style))).map((g) => [g.rgba[0], g.widthPx, g.cell.length])).toEqual([[faint(0x80), 1, 6]]);
  expect(fans(levels.build(zero)).map((g) => [g.rgba[0], g.widthPx, g.cell.length])).toEqual([[faint(0x80), 1, 6]]);
});

test("levels fill: one faint accent rect a row from lo to hi, the last held to the view's end; a pair off the price columns throws", () => {
  const i = fanned({ fill: "p25:p75" });
  checks(i);
  const r = levels.build(i).rects!;
  const t = (k: number) => (T + k) * 1000;
  expect([[...r.x0], [...r.x1], [...r.y0], [...r.y1], [...r.row], [...r.rgba]]).toEqual([[t(0), t(1), t(2)], [t(1), t(2), view.x1], [10, 11, 12], [20, 21, 22], [0, 1, 2], Array(3).fill(faint(0x1f))]);
  expect(() => levels.build(fanned({ fill: "p25:n" }))).toThrow("taji.levels fill `p25:n` names no price column");
  expect(() => levels.build(fanned({ fill: "p25:p75, p10:p90" }))).toThrow("taji.levels fill `p10:p90` names no price column");
});

test("levels fill over an empty read: nothing drawn, nothing thrown", () => {
  const i = { ...fanned({}), rows: { length: 0 }, style: { fill: "p10:p90", inside: "inside" }, units: { p10: "price", p90: "price" } } as unknown as Input<never>;
  const out = levels.build(i);
  expect(out.rects).toBeUndefined();
  expect(out.labels).toEqual([]);
  checks(i);
});

test("levels inside: one box in the last band at the last row, reading the count of the cases", () => {
  const i = fanned({ fill: "p25:p75", inside: "inside", count: "n" });
  checks(i);
  const box = levels.build(i).labels!.find((l) => l.x1)!;
  const x1 = (T + 2) * 1000;
  const y1 = 22 - 7 * 0.5;
  expect(box).toEqual({ x: Float64Array.of(x1 - 92 * 2), y: Float64Array.of(y1 - 17 * 0.5), x1: Float64Array.of(x1), y1: Float64Array.of(y1), row: Uint32Array.of(2), column: "inside", suffix: " of 34" });
  expect(levels.build(fanned({ fill: "p25:p75", inside: "inside" })).labels!.find((l) => l.x1)!.suffix).toBeUndefined();
  for (const style of [{ fill: "p25:p75", inside: "missing" }, { inside: "inside" }, { fill: "p25:p75", inside: "" }] as Input<never>["style"][]) expect(levels.build(fanned(style)).labels!.some((l) => l.x1)).toBe(false);
});

test("levels inside: the box is its own key, drawn under labels false beside no level label", () => {
  const out = levels.build(fanned({ fill: "p25:p75", inside: "inside", count: "n", labels: false }));
  expect(out.labels!.map((l) => l.column)).toEqual(["inside"]);
});

test("levels names: a `column=Words` pair names that column's label; a pair naming no drawn column, or a column named none, changes nothing", () => {
  const i = input({ names: "bid=Best bid, spot=Spot, ask" }, [10, 11], [12, 12]);
  const out = levels.build(i);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  expect(out.labels!.map((l) => [l.column, l.name])).toEqual([
    ["bid", "Best bid"],
    ["ask", undefined],
  ]);
});

const bracketed = (style: Input<never>["style"], served: Record<string, number[]>, unit: Record<string, string> = {}) =>
  ({
    rows: { length: 2, ts_utc: Float64Array.of(T, T + 1), ...Object.fromEntries(Object.entries(served).map(([c, v]) => [c, Float64Array.from(v)])) },
    units: { move_low: "price", move_high: "price", spot: "price", ...unit },
    view,
    lod: { msPerPx: 10, pricePerPx: 0.5 },
    style: { columns: "spot", ...style },
    tokens,
    zone: "UTC",
    read: null,
  }) as unknown as Input<never>;

test("levels move: 16 px past the last row with both ends, a faint ink capped line lo to hi, a 3 px ink bar from its middle to spot ending in a dot, and boxes right of it, each a box under the top cap and the dot", () => {
  const i = bracketed({ move: "move_low:move_high", used: "used" }, { move_low: [90, 80], move_high: [110, 120], spot: [100, 110], move: [10, 240], used: [10, 69] });
  const out = levels.build(i);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  const x = (T + 1) * 1000 + 160;
  const faint = (a: number) => ((tokens.ink & 0xffffff00) | a) >>> 0;
  expect(lines(out).slice(-2)).toEqual([
    { x0: [x, x - 40, x - 40], y0: [80, 80, 120], x1: [x, x + 40, x + 40], y1: [120, 80, 120], rgba: [faint(0x80), faint(0x80), faint(0x80)], row: [1, 1, 1], widthPx: 1, dash: undefined },
    { x0: [x], y0: [100], x1: [x], y1: [110], rgba: [tokens.ink], row: [1], widthPx: 3, dash: undefined },
  ]);
  expect(out.circles).toEqual({ x: Float64Array.of(x), y: Float64Array.of(110), rPx: Float32Array.of(3), rgba: Uint32Array.of(tokens.ink), row: Uint32Array.of(1) });
  const boxes = out.labels!.filter((l) => l.x1).map((l) => ({ column: l.column, x: [l.x[0], l.x1![0]], y: [l.y[0], l.y1![0]], name: l.name, suffix: l.suffix }));
  expect(boxes).toEqual([
    { column: "move", x: [x + 60, x + 1460], y: [107.25, 115.75], name: "Expected move ±", suffix: undefined },
    { column: "used", x: [x + 60, x + 900], y: [97.25, 105.75], name: undefined, suffix: "% used" },
  ]);
});

test("levels move: no row with both ends draws nothing; no spot draws the capped line alone; `move` naming no served price column throws", () => {
  const none = levels.build(bracketed({ move: "move_low:move_high" }, { move_low: [NaN, NaN], move_high: [110, 120], spot: [100, 100] }));
  expect(none.circles).toBeUndefined();
  const bare = levels.build(bracketed({ move: "move_low:move_high", used: "used" }, { move_low: [90, 80], move_high: [110, 120], spot: [NaN, NaN], used: [1, 1] }));
  expect(bare.circles).toBeUndefined();
  expect(bare.labels!.filter((l) => l.x1).map((l) => l.column)).toEqual([]);
  expect(bare.segments!.at(-1)!.x0.length).toBe(3);
  expect(() => levels.build(bracketed({ move: "move_low:nope" }, { move_low: [90, 80], move_high: [110, 120], spot: [100, 100] }))).toThrow("taji.levels move `move_low:nope` names no served price column");
  expect(() => levels.build(bracketed({ move: "move_low:used" }, { move_low: [90, 80], used: [1, 1], spot: [100, 100] }))).toThrow("names no served price column");
  expect(() => levels.build(bracketed({ move: "move_low:move_high" }, { move_low: [90, 80], spot: [100, 100] }))).toThrow("names no served price column");
});
