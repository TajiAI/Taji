// What a plugin's numbers print as: a unit's text, a served cell and a row's tooltip lines (docs/plugins/layer.md). A leaf over the contract.
import { NO_ROW } from "./contract";
import type { Rows } from "./rows";

/** What a number counts: the manifest's unit set, which the window formats (`unitText`). */
export type Unit = "price" | "usd" | "shares" | "contracts" | "ratio" | "percent" | "count";

/** The K, M, B ladder: what an absolute value divides by, its suffix and its word. */
export function magnitude(abs: number): { size: 1 | 1e3 | 1e6 | 1e9; suffix: "" | "K" | "M" | "B"; word: "" | "thousands" | "millions" | "billions" } {
  if (abs >= 1e9) return { size: 1e9, suffix: "B", word: "billions" };
  if (abs >= 1e6) return { size: 1e6, suffix: "M", word: "millions" };
  if (abs >= 1e3) return { size: 1e3, suffix: "K", word: "thousands" };
  return { size: 1, suffix: "", word: "" };
}

/** A unit's number as the window prints it: `text` with its sign, `suffix` the K, M or B after it; "\u2014" where the value is missing. `places` is the K, M, B fraction's digits. */
export function unitText(value: number | null, unit: Unit, signed: boolean, price: (v: number) => string, places: 0 | 1 | 2 = 2): { text: string; suffix: string } {
  if (value === null || !Number.isFinite(value)) return { text: "\u2014", suffix: "" };
  const abs = Math.abs(value);
  const sign = value < 0 ? "\u2212" : signed ? "+" : "";
  if (unit === "price") return { text: sign + price(abs), suffix: "" };
  if (unit === "percent") return { text: `${sign}${abs.toFixed(2)}%`, suffix: "" };
  if (unit === "ratio") return { text: sign + abs.toFixed(2), suffix: "" };
  let { size, suffix } = magnitude(abs);
  // 999,600 at 0 places is 1M, not 1000K: the ladder steps up where the rounding reaches the next rung.
  if (size > 1 && size < 1e9 && Number((abs / size).toFixed(places)) >= 1000) ({ size, suffix } = magnitude(size * 1e3));
  if (size > 1) return { text: sign + (abs / size).toFixed(places), suffix };
  return { text: sign + (unit === "usd" ? abs.toFixed(2) : String(Math.round(abs))), suffix: "" };
}

/** A column's name in words: `call_wall` is "Call wall". */
export const wordsOf = (column: string) => column.charAt(0).toUpperCase() + column.slice(1).replaceAll("_", " ");

/** A served cell as printed: a string as written (`—` where empty), a number by its unit (`unitText`, `+` on a positive one where `signed`), a column with none on the K, M, B ladder with its fraction's trailing zeros trimmed. */
export function cellText(value: number | string, unit: Unit | undefined, price: (v: number) => string, signed = false, places: 0 | 1 | 2 = 2): string {
  if (typeof value === "string") return value === "" ? "\u2014" : value;
  const { text, suffix } = unitText(Number.isNaN(value) ? null : value, unit ?? "usd", signed && value > 0, price, places);
  if (unit === "usd") return `${text.startsWith("−") ? "−$" + text.slice(1) : "$" + text}${suffix}`;
  return (unit === undefined && text.includes(".") ? text.replace(/0+$/, "").replace(/\.$/, "") : text) + suffix;
}

/** `units` and `estimated` by column; `names` the product's manifest columns in manifest order and `shape` its shape, both empty where the catalogue has no product; `signed` the columns printed with `+` on a positive cell. */
export type Cols = { units: Record<string, Unit>; estimated: Set<string>; names: readonly string[]; shape: string | null; signed?: readonly string[] };
/** A `cells` row's geometry (`span_ms`, `step`, and `bid` and `ask`, where the renderer smooths) and its legend's note (`levels`, `venues`): never a tooltip line. */
const NOT_LISTED = new Set(["span_ms", "step", "bid", "ask", "levels", "venues"]);
/**
 * The tooltip's lines for `row`: each column the product's manifest declares and the rows hold, but its times, in manifest order,
 * a list's element at `cell` where present else the `price` nearest `y`, a string column's cell, `est.` on an estimated one; a `cells` product's `value`
 * is a "Size" and a `marks` product's `side` a Buy, a Sell or Unknown; a raster column with no row, "Not recorded"; a raster
 * cell `outside` its row's book, "Outside the book", with the `levels` the row states.
 */
export function tipLines(rows: Rows, row: number, y: number, cols: Cols, price: (v: number) => string, cell?: number, outside?: boolean): { name: string; text: string; est: boolean }[] {
  if (row === NO_ROW) return [{ name: "Not recorded", text: "", est: false }];
  const all = rows as unknown as Record<string, Float64Array | Float64Array[] | string[]>;
  if (outside) {
    const levels = (all.levels as Float64Array | undefined)?.[row];
    return [{ name: levels === undefined || Number.isNaN(levels) ? "Outside the book" : `Outside the book's ${levels} levels`, text: "", est: false }];
  }
  let element = cell !== undefined ? cell : -1;
  if (element < 0) {
    const prices = all.price?.[row];
    if (typeof prices === "object") for (let k = 0; k < prices.length; k++) if (element < 0 || Math.abs(prices[k]! - y) < Math.abs(prices[element]! - y)) element = k;
  }
  return cols.names.flatMap((name) => {
    if (name === "ts_utc" || name === "ts_ms" || (cols.shape === "cells" && NOT_LISTED.has(name)) || !(name in all)) return [];
    const column = all[name]!;
    const entry = column[row];
    const value = typeof entry === "object" ? (element < 0 ? undefined : entry[element]) : entry;
    if (value === undefined) return [];
    const text = cols.shape === "marks" && name === "side" && typeof value === "number" ? (value > 0 ? "Buy" : value < 0 ? "Sell" : "Unknown") : cellText(value, cols.units[name], price, cols.signed?.includes(name));
    return [{ name: cols.shape === "cells" && name === "value" ? "Size" : wordsOf(name), text, est: cols.estimated.has(name) }];
  });
}

/** How long the pointer rests on an item before its tooltip pins (WCAG 1.4.13: hoverable), and the slack around a pinned one. */
export const DWELL_MS = 400;
export const PAD = 8;

/** Whether the pointer `at` still holds a pinned tooltip: inside the box spanning the pin point and the tooltip's rect, padded `PAD`. */
export function keeps(pin: { x: number; y: number }, tip: { x: number; y: number; w: number; h: number }, at: { x: number; y: number }): boolean {
  return at.x >= Math.min(pin.x, tip.x) - PAD && at.x <= Math.max(pin.x, tip.x + tip.w) + PAD && at.y >= Math.min(pin.y, tip.y) - PAD && at.y <= Math.max(pin.y, tip.y + tip.h) + PAD;
}
