// The Volatility and Volume modes' arithmetic over `read/options/surface`: its figures as
// numbers, compact volume words, nice axis steps, the strikes around spot and the Display pick's columns
// (the read's path and answer are `@taji/kit/options/surface`).
import { DASH } from "./model";
import type { Atm, VolumeRow } from "@taji/plugin/kit";

/** An expiry of one root: SPX and SPXW list the same dates, each its own contracts. */
export type Series = { key: string; expiry: string; root: string };
export const seriesKey = (expiry: string, root: string) => `${expiry}|${root}`;
/** A volume row's key: its series and strike. */
export const rowKey = (series: string, strike: number) => `${series}|${strike}`;
/** The series `rows` list, by expiry then root. */
export function seriesOf(rows: { expiry: string; root: string }[]): Series[] {
  const seen = new Map<string, Series>();
  for (const { expiry, root } of rows) seen.set(seriesKey(expiry, root), { key: seriesKey(expiry, root), expiry, root });
  return [...seen.values()].sort((a, b) => a.expiry.localeCompare(b.expiry) || a.root.localeCompare(b.root));
}
/** A series' words: its date, and its root where another root lists the same date. */
export const seriesText = (one: Pick<Series, "expiry" | "root">, all: Pick<Series, "expiry" | "root">[], date: (d: string) => string) =>
  all.some((other) => other.expiry === one.expiry && other.root !== one.root) ? `${date(one.expiry)} ${one.root}` : date(one.expiry);

/** The volume words: `845`, `2.58 K`, `95.4 K`, `1 M`. */
export function volumeText(n: number | null): string {
  if (n === null) return DASH;
  const [v, unit] = n >= 1e6 ? [n / 1e6, " M"] : n >= 1e3 ? [n / 1e3, " K"] : [n, ""];
  return `${Number(v.toFixed(2))}${unit}`;
}

/** About `n` round steps over `lo`..`hi`, the ends rounded out to them. */
export function ticks(lo: number, hi: number, n = 6): number[] {
  if (!(hi > lo)) hi = lo + 1;
  const raw = (hi - lo) / n;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 2.5, 5, 10].find((m) => m * mag >= raw) ?? 10) * mag;
  const out: number[] = [];
  for (let v = Math.floor(lo / step) * step; v <= Math.ceil(hi / step) * step + step / 2; v += step) out.push(Number(v.toFixed(10)));
  return out;
}

/** The `n` strikes each side of spot (`null` all of them). */
export function around(strikes: number[], spot: number, n: number | null): number[] {
  if (n === null) return strikes;
  const at = strikes.findIndex((k) => k >= spot);
  const mid = at === -1 ? strikes.length : at;
  return strikes.slice(Math.max(0, mid - n), mid + n);
}

export type Display = "calls" | "puts" | "both" | "sum";
export const DISPLAYS: { id: Display; name: string }[] = [
  { id: "calls", name: "Calls" },
  { id: "puts", name: "Puts" },
  { id: "both", name: "Calls and puts" },
  { id: "sum", name: "Sum of calls and puts" },
];
export type Column = { id: "calls" | "puts" | "sum"; name: string };
/** What Display leaves of a strike's calls and puts: one column each, or their sum in one. */
export function columnsOf(display: Display): Column[] {
  if (display === "sum") return [{ id: "sum", name: "Sum" }];
  return (["calls", "puts"] as const).filter((id) => display === "both" || display === id).map((id) => ({ id, name: id === "calls" ? "Calls" : "Puts" }));
}
/** One column's figure of a row: the sum `null` only where both sides are. */
export const valueOf = (row: Pick<VolumeRow, "calls" | "puts"> | undefined, id: Column["id"]): number | null =>
  !row ? null : id === "sum" ? (row.calls === null && row.puts === null ? null : (row.calls ?? 0) + (row.puts ?? 0)) : row[id];

/** A heatmap cell's tint: it grows with the volume (about 1/8 small, solid at the most). */
export const heat = (v: number, most: number) => Math.min(1, Math.max(0.1, Math.sqrt(v / Math.max(1, most))));

export const TENOR_NAMES: Record<string, string> = { "1W": "1 week", "2W": "2 weeks", "1M": "1 month", "2M": "2 months", "3M": "3 months", "6M": "6 months", "9M": "9 months", "1Y": "1 year" };

/** An IV fraction as the axis and hover write it: `17.33%`. */
export const ivText = (iv: number | null) => (iv === null ? DASH : `${(iv * 100).toFixed(2)}%`);

/** The dates `atm` lists, each once: the kernel's `expiries` are dates, every root's smile on one asked together. */
export function datesOf(atm: Pick<Atm, "expiry" | "dte">[]): { expiry: string; dte: number }[] {
  const seen = new Map<string, { expiry: string; dte: number }>();
  for (const { expiry, dte } of atm) if (!seen.has(expiry)) seen.set(expiry, { expiry, dte });
  return [...seen.values()];
}
