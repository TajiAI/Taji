// The Screener's rows: the kernel's `get/screener` rows mapped to rows, filtered and sorted by
// the kernel on the read's `where` and `sort_by` words.
import type { Field } from "./fields";

export type Value = number | string | null;
/** `item` the kernel's (`equity:AAPL`), `symbol` its text. */
export type Row = { symbol: string; item: string; name: string | null; values: Record<string, Value> };

/** A pill: a field and, once applied, its test; `value` null is the pill shown but not applied. */
export type Filter = { field: string; op: ">" | "<" | "="; value: Value };

type Raw = Record<string, unknown>;
const num = (...vs: unknown[]): number | null => {
  for (const v of vs) {
    const n = typeof v === "string" ? Number(v) : v;
    if (typeof n === "number" && Number.isFinite(n)) return n;
  }
  return null;
};

/** The fields a `get/screener` row serves, each with its column. */
export const COLUMNS: Record<string, string> = { price: "last", chg: "change_pct", vol: "volume" };

/** Whether the kernel sorts by `field`: the symbol, or a figure its rows serve. */
export const sorts = (field: string): boolean => field === "symbol" || Object.hasOwn(COLUMNS, field);

/** One `get/screener` row (`rank, symbol, item, name, last, change, change_pct, volume`, the provider's top movers; decimals as text); null without a symbol or item. */
export function rowOf(raw: Raw): Row | null {
  const symbol = typeof raw.symbol === "string" && raw.symbol ? raw.symbol : null;
  const item = typeof raw.item === "string" && raw.item ? raw.item : null;
  if (!symbol || !item) return null;
  const values: Record<string, Value> = {};
  for (const [field, column] of Object.entries(COLUMNS)) {
    const v = num(raw[column]);
    if (v !== null) values[field] = v;
  }
  return { symbol, item, name: typeof raw.name === "string" ? raw.name : null, values };
}

/** The rows a `get/screener` answer holds, in its order, each item once (its first row); null when it holds none. */
export function rowsOf(answer: unknown): Row[] | null {
  const rows = (answer as { rows?: unknown } | null)?.rows;
  if (!Array.isArray(rows)) return null;
  const seen = new Set<string>();
  const out = rows.flatMap((raw) => {
    const one = raw && typeof raw === "object" ? rowOf(raw as Raw) : null;
    if (!one || seen.has(one.item)) return [];
    seen.add(one.item);
    return [one];
  });
  return out.length ? out : null;
}

const OPS = { ">": "gt", "<": "lt", "=": "eq" } as const;

/** The `get/screener` words for the applied pills and the sort (`&where=change_pct.gt.5&sort_by=last.desc`), `""` for none. A
 *  pill on a field no row serves is asked under its own id, for the kernel to refuse; a sort on one asks none, as every row's
 *  value is empty and the served order stands. */
export function screenWords(filters: Filter[], sort: { field: string; dir: "asc" | "desc" }): string {
  const words = new URLSearchParams();
  const tests = filters.filter((one) => one.value !== null).map(({ field, op, value }) => `${COLUMNS[field] ?? field}.${OPS[op]}.${value}`);
  if (tests.length) words.set("where", tests.join(","));
  const by = sort.field === "symbol" ? "symbol" : COLUMNS[sort.field];
  if (by) words.set("sort_by", `${by}.${sort.dir}`);
  const said = words.toString();
  return said ? `&${said}` : "";
}

const SCALE: [number, string][] = [
  [1e12, "T"],
  [1e9, "B"],
  [1e6, "M"],
  [1e3, "K"],
];
const MINUS = "−";
const signed = (n: number, digits: number) => `${n < 0 ? MINUS : ""}${Math.abs(n).toFixed(digits)}`;

/** `13.43 B`, `935.56 K`, `50.9 M`: a compact figure, trailing zeros cut. */
export function compactOf(n: number): string {
  const [at, unit] = SCALE.find(([at]) => Math.abs(n) >= at) ?? [1, ""];
  const digits = signed(n / at, 2).replace(/\.?0+$/, "");
  return unit ? `${digits} ${unit}` : digits;
}

/** A value as its column reads it: the figure, then its unit (`USD`) apart; `—` for none. */
export function shown(field: Field, v: Value): { text: string; unit?: string; tone?: "up" | "down" } {
  if (v === null) return { text: "—" };
  if (typeof v === "string") {
    return { text: field.kind === "date" ? new Date(`${v}T12:00:00Z`).toLocaleDateString("en-US", { timeZone: "UTC", month: "short", day: "numeric", year: "numeric" }) : v };
  }
  switch (field.kind) {
    case "chg":
      return { text: `${v > 0 ? "+" : ""}${signed(v, 2)}%`, ...(v > 0 ? { tone: "up" as const } : v < 0 ? { tone: "down" as const } : {}) };
    case "pct":
      return { text: `${signed(v, 2)}%` };
    case "usd":
      return { text: signed(v, 2), unit: "USD" };
    case "big":
      return { text: compactOf(v), unit: "USD" };
    case "vol":
      return { text: compactOf(v) };
    default:
      return { text: signed(v, 2) };
  }
}

/** A pill's typed value: `50M`, `3`, `-2.5`; null when it is no number. */
export function amountOf(text: string): number | null {
  const m = /^(-?\d+(?:\.\d+)?)\s*([KMBT])?$/i.exec(text.trim());
  if (!m) return null;
  const unit = m[2] ? SCALE.find(([, u]) => u === m[2]!.toUpperCase())![0] : 1;
  return Number(m[1]) * unit;
}
