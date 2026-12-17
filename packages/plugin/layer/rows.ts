// Served rows held column-oriented, and the token colours a layer reads: shared by the chart's layers and the plugin `Chart`.
import type { Columns, Tokens } from "./contract";

export type Rows = Columns<Record<string, number>>;

/** Column buffers with room past `n` rows: a number column one `Float64Array`, a list one per row, a string column one `string` per row (`""` where null). */
export type Buffers = { n: number; numeric: Record<string, Float64Array>; lists: Record<string, Float64Array[]>; strings: Record<string, string[]> };

const num = (v: unknown) => (v === null || v === undefined ? NaN : Number(v));

/** `row` written at row `k` (at most `b.n`), a full number column doubled. */
export function put(b: Buffers, k: number, row: Record<string, unknown>): void {
  for (const [name, column] of Object.entries(b.numeric)) {
    let into = column;
    if (k >= into.length) (into = new Float64Array(into.length * 2)).set(column);
    b.numeric[name] = into;
    into[k] = num(row[name]);
  }
  for (const [name, column] of Object.entries(b.lists)) column[k] = Float64Array.from((row[name] as unknown[] | null) ?? [], num);
  for (const [name, column] of Object.entries(b.strings)) column[k] = String(row[name] ?? "");
  b.n = Math.max(b.n, k + 1);
}

export function buffers(rows: Record<string, unknown>[], numeric: Iterable<string>, lists: Iterable<string>, strings: Iterable<string>): Buffers {
  const room = Math.max(16, 2 * rows.length);
  const b: Buffers = {
    n: 0,
    numeric: Object.fromEntries([...numeric].map((name) => [name, new Float64Array(room)])),
    lists: Object.fromEntries([...lists].map((name) => [name, []])),
    strings: Object.fromEntries([...strings].map((name) => [name, []])),
  };
  rows.forEach((row, k) => put(b, k, row));
  return b;
}

/** The buffers' rows as the builders take them: views over them, so a later append or last-row rewrite reaches these too. */
export const viewOf = (b: Buffers): Rows => ({ length: b.n, ...Object.fromEntries(Object.entries(b.numeric).map(([name, column]) => [name, column.subarray(0, b.n)])), ...b.lists, ...b.strings }) as unknown as Rows;

/** Rows column-oriented: a number column one `Float64Array`, a list one per row, a string column a `string[]`; decimals as numbers, null `NaN` (a string `""`). */
export const columnsOf = (rows: Record<string, unknown>[], numeric: Iterable<string>, lists: Iterable<string>, strings: Iterable<string> = []): Rows => viewOf(buffers(rows, numeric, lists, strings));

/** A token colour (`#rrggbb`, `#rrggbbaa`) as `0xRRGGBBAA`. */
export function rgbaOf(css: string): number {
  const hex = /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(css.trim());
  return hex ? Number.parseInt(hex[1]! + (hex[2] ?? "ff"), 16) >>> 0 : 0;
}
/** `style[key]` (`#rrggbb`) where set, else the theme's `tokens[key]`: a chart whose field is not the page's can take colours that read on it. */
export const toneOf = (style: Record<string, unknown>, tokens: Tokens, key: keyof Tokens) => (typeof style[key] === "string" && style[key] !== "" ? rgbaOf(style[key] as string) : tokens[key]);
export const tokensOf = (t: { up: string; down: string; ink: string; accent: string; muted: string }): Tokens => ({ up: rgbaOf(t.up), down: rgbaOf(t.down), ink: rgbaOf(t.ink), accent: rgbaOf(t.accent), muted: rgbaOf(t.muted) });
/** `0xRRGGBBAA` as `#rrggbbaa`. */
export const cssOf = (rgba: number) => `#${(rgba >>> 0).toString(16).padStart(8, "0")}`;
