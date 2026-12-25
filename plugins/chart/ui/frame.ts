// The pane's window in time, pure: the conversions between a bar index and the
// time it stands for, and the range a settled window commits.
import type { Row } from "@taji/plugin";

/** The mean bar spacing in seconds, which names an index before the loaded bars. */
const spacingOf = (rows: Row[]) => (rows.at(-1)!.t - rows[0]!.t) / Math.max(rows.length - 1, 1);

/** The last bars' median gap, which names an index past the last bar: a reread of the history at another span or
 * start keeps a window held in the right margin its bars past the last, where the mean's would move it tens of bars. */
export const stepOf = (rows: Row[]) => {
  const gaps = rows.slice(-65).flatMap((row, n, recent) => (n > 0 ? [row.t - recent[n - 1]!.t] : [])).sort((a, b) => a - b);
  return gaps.length > 0 ? gaps[gaps.length >> 1]! : spacingOf(rows);
};

/** The instant an index stands for: between two bars, interpolated; before them, off the mean spacing; past them, off the last bar's step. */
export function timeAt(rows: Row[], i: number): number {
  const last = rows.length - 1;
  if (i > 0 && i >= last) return rows[last]!.t + (i - last) * stepOf(rows);
  if (i <= 0 || i >= last) return rows[0]!.t + i * spacingOf(rows);
  const lo = Math.floor(i);
  return rows[lo]!.t + (i - lo) * (rows[lo + 1]!.t - rows[lo]!.t);
}

/** The first bar at or after an instant, or the last one there is. */
function atOrAfter(rows: Row[], t: number): number {
  let low = 0;
  let high = rows.length - 1;
  if (rows.length === 0 || rows[high]!.t < t) return high;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (rows[mid]!.t >= t) high = mid;
    else low = mid + 1;
  }
  return low;
}

/** The last bar at or before an instant, -1 before them all. */
export function atOrBefore(rows: Row[], t: number): number {
  let [low, high] = [0, rows.length];
  while (low < high) {
    const mid = (low + high) >> 1;
    if (rows[mid]!.t <= t) low = mid + 1;
    else high = mid;
  }
  return low - 1;
}

/** A keyboard-aimed crosshair's bar: its time, its place `k` among the rows at that time (a brick style's bar that
 *  crossed several boxes makes several), on the series (`identity|bricks`) it was aimed on. */
export type Keyed = { t: number; k: number; series: string };

/** The `Keyed` of row `i`. */
export const keyedOf = (rows: Row[], i: number, series: string): Keyed => ({ t: rows[i]!.t, k: i - atOrAfter(rows, rows[i]!.t), series });

/** A keyed crosshair's index in `rows`: its bar wherever bars read on before it put it; null once the series changed or
 *  that bar is gone. */
export function keyedIndex(rows: Row[], keyed: Keyed, series: string): number | null {
  if (keyed.series !== series) return null;
  const i = atOrAfter(rows, keyed.t) + keyed.k;
  return rows[i]?.t === keyed.t ? i : null;
}

/** `timeAt`'s inverse. */
export function indexOf(rows: Row[], t: number): number {
  if (t > rows[0]!.t && t >= rows.at(-1)!.t) return rows.length - 1 + (t - rows.at(-1)!.t) / stepOf(rows);
  if (t <= rows[0]!.t || t >= rows.at(-1)!.t) return (t - rows[0]!.t) / spacingOf(rows);
  let lo = 0;
  let hi = rows.length - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (rows[mid]!.t <= t) lo = mid;
    else hi = mid;
  }
  return lo + (t - rows[lo]!.t) / (rows[hi]!.t - rows[lo]!.t);
}

/** `indexOf`, but a time inside a gap wider than 1.5 steps (a session's close to its next open) lands on the nearer of the two bars around it. */
export function nearestIndexOf(rows: Row[], t: number): number {
  const j = indexOf(rows, t);
  const lo = Math.floor(j);
  if (j <= 0 || j >= rows.length - 1 || rows[lo + 1]!.t - rows[lo]!.t <= 1.5 * stepOf(rows)) return j;
  return t - rows[lo]!.t <= rows[lo + 1]!.t - t ? lo : lo + 1;
}

/**
 * The map of an index of `was` to its time's index in `rows`, which carries a view across new bars of the same series
 * (`TimeScale.size`). None across another series (`same` false: a symbol or interval swapped, whose times the old
 * ones cannot name but by extrapolating), for the same array, or with fewer than two bars either side.
 */
export function carryOf(was: Row[], rows: Row[], same: boolean): ((i: number) => number) | undefined {
  return same && was !== rows && was.length > 1 && rows.length > 1 ? (i) => indexOf(rows, timeAt(was, i)) : undefined;
}

/** Whether `rows` reach the kernel's window end: a reload's first rows can be an older chunk that stops short of it. */
export const covers = (rows: Row[], range: { end_utc: number }) => rows.length > 0 && rows.at(-1)!.t >= range.end_utc - 1;

/**
 * A held window over changed bars: its end where its end's time now falls, its
 * width the `n` bars it held. A start named off the mean spacing before the
 * loaded bars can land across a closed market (a future's weekend), where few
 * bars stand for that time, so mapping it back would shrink the window.
 */
export function heldAt(rows: Row[], t1: number, n: number): [number, number] {
  const i1 = indexOf(rows, t1);
  return [i1 - n, i1];
}

/**
 * Whether the kernel's window lies inside the one this page asked for: the
 * kernel's answer to the page's own ask, cut to bars it holds, which can land
 * before the reread of the history it loaded. The page's frame stands.
 */
export const askedFor = (range: { start_utc: number; end_utc: number }, asked: { start: number; end: number } | null) =>
  asked !== null && range.start_utc >= asked.start && range.end_utc <= asked.end;

/** A window the page posted: its range, on which chart identity (symbol and interval), and when. */
export type RangeAsk = { start: number; end: number; on: string; at: number };
/** An ask unanswered this long is past: a later range inside it is someone else's. */
export const ASK_MS = 5000;
const fresh = (asks: RangeAsk[], on: string, now: number) => asks.filter((one) => one.on === on && now - one.at < ASK_MS);

/** The asks once `range` is posted on `on` at `now`: the last few still fresh, then it. */
export const asking = (asks: RangeAsk[], range: { start: number; end: number }, on: string, now: number): RangeAsk[] => [...fresh(asks, on, now).slice(-7), { ...range, on, at: now }];

/**
 * The asks left if the kernel's `range` echoes one of them, else null (a frame from outside, to follow). A drag posts
 * nested windows and its echoes can land late or merged: the newest ask holding the echo is the one answered, and it
 * and every ask before it are done, so a later range inside one of them is followed; one of another chart or past
 * `ASK_MS` answers nothing.
 */
export function echoOf(asks: RangeAsk[], range: { start_utc: number; end_utc: number }, on: string, now: number): RangeAsk[] | null {
  const live = fresh(asks, on, now);
  const k = live.findLastIndex((one) => askedFor(range, one));
  return k < 0 ? null : live.slice(k + 1);
}

/**
 * The range a settled window commits, in UTC seconds, each edge a bar's own
 * time. `older` (a start before the first bar, with history to load) names
 * both edges off the spacing instead, so the kernel loads what the pan
 * uncovered. The end never passes the last bar: the kernel refuses a window
 * past its extent, so the right margin is the page's alone. `null` for an
 * empty window.
 */
export function rangeOf(rows: Row[], i0: number, i1: number, older: boolean): { start: number; end: number } | null {
  const last = rows.length - 1;
  const bar = (i: number) => rows[Math.min(Math.max(i, 0), last)]!.t;
  const start = older ? Math.round(timeAt(rows, i0)) : bar(Math.floor(i0));
  const end = older ? Math.min(Math.round(timeAt(rows, i1)), rows[last]!.t) : bar(Math.ceil(i1));
  return start < end ? { start, end } : null;
}

/**
 * The `set_visible_range` body a settled window posts: its range ([`rangeOf`]) and whether the last move was a `pan`,
 * the one move the kernel reads older history on (it decides when). Only a pan names a start before the first bar
 * (`older`). Null for an empty window.
 */
export function rangePost(rows: Row[], i0: number, i1: number, at: { older: boolean; pan: boolean }) {
  const range = rangeOf(rows, i0, i1, at.older && at.pan);
  return range && { from: range.start, to: range.end, pan: at.pan };
}
