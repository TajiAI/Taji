import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { checkShapes, type Columns } from "../layer/contract";
import { stepped, type PlotTokens } from "./stepped";
import { treemap } from "./treemap";

type Row = { symbol: string; sector: string; weight: number; change: number };

const css = readFileSync(`${import.meta.dir}/../../kit/tokens.css`, "utf8");
const root = css.slice(css.indexOf(":root{"), css.indexOf("}", css.indexOf(":root{")));
const token = (name: string) => {
  const hex = new RegExp(`--${name}:\\s*#([0-9a-f]{6})\\b`, "i").exec(root)?.[1];
  if (!hex) throw new Error(`--${name} is not a hex in :root`);
  return ((parseInt(hex, 16) << 8) | 0xff) >>> 0;
};
const tokens: PlotTokens = { up: token("up"), down: token("down"), ink: token("ink"), muted: token("ink-3"), surface1: token("surface-1"), surface2: token("surface-2") };

const rowsOf = (rows: Row[]) => ({ length: rows.length, symbol: rows.map((r) => r.symbol), sector: rows.map((r) => r.sector), weight: Float64Array.from(rows, (r) => r.weight), change: Float64Array.from(rows, (r) => r.change) }) as Columns<Row>;
const opts = { size: "weight", group: "sector", colour: "change", labels: ["symbol", "change"] } as const;
const SECTORS = ["Tech", "Energy", "Health", "Utilities", "Finance"];
const many = (n: number) => Array.from({ length: n }, (_, i): Row => ({ symbol: `S${i}`, sector: SECTORS[i % 5]!, weight: 1 + ((i * 37) % 23), change: ((i * 7) % 9) - 4 }));
const area = (r: NonNullable<ReturnType<typeof treemap>["rects"]>, i: number) => (r.x1[i]! - r.x0[i]!) * (r.y1[i]! - r.y0[i]!);

test("treemap: areas are proportional to sizes", () => {
  const rows = rowsOf(many(60));
  const { rects } = treemap(rows, { size: "weight", gap: 0 }, { w: 800, h: 500 }, tokens);
  const total = rows.weight.reduce((a, b) => a + b, 0);
  expect(rects!.row.length).toBe(60);
  for (let i = 0; i < 60; i++) expect(Math.abs(area(rects!, i) - (rows.weight[rects!.row[i]!]! / total) * 800 * 500)).toBeLessThan(1);
});

test("treemap: tiles stay inside the plot and never overlap, each a gap's half in from its cell", () => {
  const rows = rowsOf(many(200));
  const { rects } = treemap(rows, opts, { w: 640, h: 400 }, tokens);
  const r = rects!;
  expect(r.row.length).toBe(200);
  for (let i = 0; i < 200; i++) {
    expect(r.x0[i]).toBeGreaterThanOrEqual(0.5 - 1e-9);
    expect(r.y0[i]).toBeGreaterThanOrEqual(0.5 - 1e-9);
    expect(r.x1[i]).toBeLessThanOrEqual(640 - 0.5 + 1e-9);
    expect(r.y1[i]).toBeLessThanOrEqual(400 - 0.5 + 1e-9);
    for (let j = i + 1; j < 200; j++) {
      const [w, h] = [Math.min(r.x1[i]!, r.x1[j]!) - Math.max(r.x0[i]!, r.x0[j]!), Math.min(r.y1[i]!, r.y1[j]!) - Math.max(r.y0[i]!, r.y0[j]!)];
      expect(w > 1e-9 && h > 1e-9).toBe(false);
    }
  }
  expect(() => checkShapes(treemap(rows, opts, { w: 640, h: 400 }, tokens), rows as Columns<unknown>)).not.toThrow();
});

test("treemap: a header strip heads each group on its largest row, and a group under header + 8 high has none", () => {
  const rows = rowsOf(many(50));
  const s = treemap(rows, opts, { w: 800, h: 600 }, tokens);
  const head = s.labels![0]!;
  expect(head.column).toBe("sector");
  expect(head.align).toBe("start");
  expect(head.row.length).toBe(5);
  for (let i = 0; i < 5; i++) {
    expect(head.y1![i]! - head.y[i]!).toBe(18);
    const largest = Math.max(...rows.weight.filter((_, k) => rows.sector[k] === rows.sector[head.row[i]!]));
    expect(rows.weight[head.row[i]!]).toBe(largest);
    // no tile of the group sits in its strip
    for (let t = 0; t < s.rects!.row.length; t++) {
      if (rows.sector[s.rects!.row[t]!] !== rows.sector[head.row[i]!]) continue;
      expect(s.rects!.y0[t]! >= head.y1![i]! - 1e-9 || s.rects!.x0[t]! >= head.x1![i]! || s.rects!.x1[t]! <= head.x[i]! || s.rects!.y1[t]! <= head.y[i]!).toBe(true);
    }
  }
  expect(s.labels!.slice(1).map((l) => l.column)).toEqual(["symbol", "change"]);
  const flat = treemap(rows, opts, { w: 800, h: 25 }, tokens);
  expect(flat.labels!.map((l) => l.column)).toEqual(["symbol", "change"]);
  expect(flat.labels!.every((l) => l.align === undefined)).toBe(true);
});

test("treemap: boxed labels are the tiles", () => {
  const rows = rowsOf(many(10));
  const s = treemap(rows, opts, { w: 300, h: 200 }, tokens);
  for (const l of s.labels!.slice(1)) {
    expect(l.x).toEqual(s.rects!.x0);
    expect(l.y1).toEqual(s.rects!.y1);
    expect(l.row).toEqual(s.rects!.row);
  }
});

test("treemap: a row with no size draws nothing and the note says so, else there is none", () => {
  const all = many(5);
  const rows = rowsOf(all.map((r, i) => ({ ...r, weight: [NaN, 0, -3, 4, 5][i]! })));
  const s = treemap(rows, opts, { w: 300, h: 200 }, tokens);
  expect([...s.rects!.row].sort()).toEqual([3, 4]);
  expect(s.note).toBe("2 of 5 sized");
  expect(treemap(rowsOf(all), opts, { w: 300, h: 200 }, tokens).note).toBeUndefined();
});

test("treemap: the colour is stepped, surface2 where none is named", () => {
  const rows = rowsOf([{ symbol: "A", sector: "x", weight: 1, change: 2.5 }]);
  expect(treemap(rows, opts, { w: 100, h: 100 }, tokens).rects!.rgba[0]).toBe(stepped(2.5, 1, tokens));
  expect(treemap(rows, { size: "weight", group: "sector" }, { w: 100, h: 100 }, tokens).rects!.rgba[0]).toBe(tokens.surface2);
});

test("treemap: groups run largest first, ties by name, and equal sizes keep row order", () => {
  const rows = rowsOf([
    { symbol: "A", sector: "b", weight: 1, change: 0 },
    { symbol: "B", sector: "a", weight: 1, change: 0 },
    { symbol: "C", sector: "b", weight: 1, change: 0 },
    { symbol: "D", sector: "a", weight: 1, change: 0 },
  ]);
  const s = treemap(rows, opts, { w: 400, h: 400 }, tokens);
  expect([...s.rects!.row]).toEqual([1, 3, 0, 2]);
  expect(treemap(rows, opts, { w: 400, h: 400 }, tokens)).toEqual(s);
  const big = rowsOf(many(120));
  expect(treemap(big, opts, { w: 700, h: 450 }, tokens)).toEqual(treemap(big, opts, { w: 700, h: 450 }, tokens));
});

test("stepped rounds symmetrically: 0.5 is step 1 and 2.5 is step 3 on either side of 0", () => {
  expect(stepped(0.5, 1, tokens)).toBe(stepped(1, 1, tokens));
  expect(stepped(-0.5, 1, tokens)).toBe(stepped(-1, 1, tokens));
  expect(stepped(2.5, 1, tokens)).toBe(stepped(3, 1, tokens));
  expect(stepped(-2.5, 1, tokens)).toBe(stepped(-3, 1, tokens));
  expect(stepped(9, 1, tokens)).toBe(stepped(3, 1, tokens));
  expect(stepped(-9, 1, tokens)).toBe(stepped(-3, 1, tokens));
  expect(stepped(0.49, 1, tokens)).toBe(stepped(0, 1, tokens));
  expect(stepped(-0.49, 1, tokens)).toBe(stepped(0, 1, tokens));
  expect(stepped(1, 0.5, tokens)).toBe(stepped(2, 1, tokens));
  expect(new Set([-3, -2, -1, 0, 1, 2, 3].map((v) => stepped(v, 1, tokens))).size).toBe(7);
});

test("stepped: NaN is surface2, never the 0 step, and every colour is opaque", () => {
  expect(stepped(NaN, 1, tokens)).toBe(tokens.surface2);
  expect(stepped(NaN, 1, tokens)).not.toBe(stepped(0, 1, tokens));
  for (const v of [-3, -2, -1, 0, 1, 2, 3]) expect(stepped(v, 1, tokens) & 0xff).toBe(0xff);
});

const luminance = (rgba: number) => {
  const [r, g, b] = [24, 16, 8].map((s) => {
    const c = ((rgba >>> s) & 0xff) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
};
const contrast = (a: number, b: number) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
};

test("stepped: --ink holds 4.5:1 on all eight colours, as the tokens.css :root has them", () => {
  const colours = [NaN, -3, -2, -1, 0, 1, 2, 3].map((v) => stepped(v, 1, tokens));
  expect(new Set(colours).size).toBe(8);
  for (const c of colours) expect(contrast(tokens.ink, c)).toBeGreaterThanOrEqual(4.5);
});
