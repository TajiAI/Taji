// The watched chart (the focused chart, or the last one focused) as sibling panes read it: its
// panes' series, indicators and drawings, what this window hides and locks, and the bar the crosshair is on. The chart
// publishes it; callers read or post what the agent's tool posts.
import { useSyncExternalStore } from "react";
import { deleteObject, removeIndicator } from "./acts";
import { stampOf } from "./axes";
import type { Signal } from "./frames";
import { unblended, volume } from "./marks";
import type { Row } from "@taji/plugin";
import type { ToolId } from "./tool";

/** A tree row; a drawing's title is its tool's name in the strip, `tool`, `group` the kernel's group it sits in, `scope` its sync. */
export type TreeRow = { id: string; kind: "series" | "indicator" | "drawing"; title: string; tool?: ToolId; group?: string; scope?: string };
/** One output's column of values, in its colour or each row's `colors`, read unblended at the bar shown; `volume` reads as the volume, `price` at the pane's digits. */
export type Output = { name: string; color: string; v: (number | null)[]; format: "price" | "volume" | "value"; colors?: (string | null)[] };
export type Group = { id: string; title: string; outputs: Output[] };

export type Focused = {
  chart: string;
  /** The stack top to bottom, each pane's rows; the main pane leads with the series. */
  panes: TreeRow[][];
  hidden: ReadonlySet<string>;
  locked: ReadonlySet<string>;
  selected: string | null;
  toggle: (id: string) => void;
  lock: (id: string) => void;
  select: (id: string) => void;
  /** The tree toolbar's acts on drawings: Clone on this pane, Copy for ⌘V on any. */
  clone: (ids: string[]) => void;
  copy: (ids: string[]) => void;
  /** The Data window: the series' title (`SPY · 1D · AMEX`), its bars and each indicator's group. */
  title: string;
  /** The Table view's head: the symbol, its listing and the interval. */
  symbol: string;
  /** The pane's item, which an alert on it names. */
  item: string;
  exchange: string | null;
  description: string | null;
  timeframe: string | null;
  rows: Row[];
  groups: Group[];
  daily: boolean;
  zone: string;
  price: (value: number) => string;
  cursor: Signal;
  /** The bar the crosshair is on, else null for the last. */
  hover: () => number | null;
  /** The Create alert dialog on the pane's symbol at its last price: the Alerts panel's +. */
  alert: () => void;
};

let focused: Focused | null = null;
const heard = new Set<() => void>();

/** The watched chart's tree; a chart no longer watched, or closed, clears its own. */
export function setFocused(next: Focused | null, chart?: string): void {
  if (next === null && chart !== undefined && focused?.chart !== chart) return;
  focused = next;
  for (const hear of heard) hear();
}

/** `hear` with the focused pane's chart, null with none, at each publish; returns its stop. */
export function watchFocus(hear: (chart: string | null) => void): () => void {
  const one = () => hear(focused?.chart ?? null);
  heard.add(one);
  return () => void heard.delete(one);
}

const onFocused = (hear: () => void) => {
  heard.add(hear);
  return () => heard.delete(hear);
};
export const useFocused = () =>
  useSyncExternalStore(
    onFocused,
    () => focused,
  );

/** A drawing the window was asked to show (an import page's ref): the first pane holding it selects it. It lapses after
 *  `WANT_MS`, so one that never lands is never selected later. */
const WANT_MS = 5000;
let wanted: string | null = null;
let lapse: ReturnType<typeof setTimeout> | undefined;
const wanting = new Set<() => void>();
export function wantSelected(id: string | null): void {
  clearTimeout(lapse);
  if (id !== null) lapse = setTimeout(() => wantSelected(null), WANT_MS);
  if (wanted === id) return;
  wanted = id;
  for (const wake of wanting) wake();
}
const onWanted = (wake: () => void) => {
  wanting.add(wake);
  return () => wanting.delete(wake);
};
export const useWanted = () =>
  useSyncExternalStore(
    onWanted,
    () => wanted,
  );

/**
 * A price pane's rows as the tree lists them: its drawings top first, under the series and its indicators;
 * `drawings` bottom first, as the chart paints them. The series is a layer a Bring to front passes; the kernel
 * has none (a new drawing and a Bring to front alike take one past the top `z_index`), so the series row stays first.
 */
export const stacked = (head: TreeRow[], drawings: TreeRow[]): TreeRow[] => [...head, ...[...drawings].reverse()];

/** A row's Remove: the post the agent's tool makes; the series has none. */
export function removeAct(chart: string, row: TreeRow) {
  if (row.kind === "drawing") return deleteObject(chart, row.id);
  if (row.kind === "indicator") return removeIndicator(chart, row.id);
  return null;
}

const MINUS = "−";
/** The change: `+0.12 (+0.05%)`. */
export const changeWords = (now: number, before: number, price: (v: number) => string) => {
  const delta = now - before;
  const sign = delta < 0 ? MINUS : "+";
  return `${sign}${price(Math.abs(delta))} (${sign}${Math.abs(before === 0 ? 0 : (delta / before) * 100).toFixed(2)}%)`;
};

/** Bar `at` in the words a screen reader says as the keyboard's crosshair rests on it: as served, in the pane's price and volume. */
export const barWords = (rows: Row[], at: number, daily: boolean, zone: string, price: (v: number) => string): string => {
  const row = rows[at]!;
  return `${stampOf(row.t, daily, zone)}, open ${price(row.o)}, high ${price(row.h)}, low ${price(row.l)}, close ${price(row.c)}, volume ${volume(row.v)}`;
};

/** `tone` a token: the bar's direction. */
export type Item = { group: string; title: string; text: string; tone: "up" | "down" | null; color: string | null };

/** The Data window at bar `at`, the rows in its words: Date (and Time), the series' group, each indicator's. */
export function dataAt(f: Pick<Focused, "title" | "rows" | "groups" | "daily" | "zone" | "price">, at: number): Item[] {
  const row = f.rows[at];
  if (!row) return [];
  const before = f.rows[at - 1];
  const tone = row.c < row.o ? "down" : "up";
  const item = (group: string, title: string, text: string, t: Item["tone"] = null, color: string | null = null): Item => ({ group, title, text, tone: t, color });
  const [date, clock] = f.daily ? [stampOf(row.t, true), null] : stampOf(row.t, false, f.zone).split(/\s{2,}/);
  const out = [item("", "Date", date!), ...(clock ? [item("", "Time", clock)] : [])];
  out.push(
    item(f.title, "Open", f.price(row.o), tone),
    item(f.title, "High", f.price(row.h), tone),
    item(f.title, "Low", f.price(row.l), tone),
    item(f.title, "Close", f.price(row.c), tone),
  );
  out.push(before ? item(f.title, "Change", changeWords(row.c, before.c, f.price), row.c < before.c ? "down" : "up") : item(f.title, "Change", "∅"));
  out.push(item(f.title, "Vol", volume(row.v), tone));
  const [last, prior] = [f.rows.at(-1)!, f.rows.at(-2)];
  if (f.daily && prior) out.push(item(f.title, "Last day change", changeWords(last.c, prior.c, f.price), last.c < prior.c ? "down" : "up"));
  for (const group of f.groups)
    for (const one of group.outputs) {
      const v = one.v[at];
      const text = typeof v !== "number" ? "∅" : one.format === "volume" ? volume(v) : one.format === "price" ? f.price(v) : v.toFixed(2);
      out.push(item(group.title, one.name, text, null, unblended(one.colors?.[at]) ?? one.color));
    }
  return out;
}
