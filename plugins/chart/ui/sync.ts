// The crosshair across a desk's panes: the hovered bar's span, which every
// other pane draws at its own bar for that time. Window render state only.

/** `[t, end)` the hovered bar's span in UTC seconds, `from` the pane hovered. */
type Pointer = { t: number | null; end: number | null; from: number | null };

let pointer: Pointer = { t: null, end: null, from: null };
const heard = new Set<() => void>();

export function publish(from: number, span: [number, number] | null): void {
  const [t, end] = span ?? [null, null];
  if (pointer.t === t && pointer.end === end && pointer.from === from) return;
  // A late leave from one pane must not clear the pane now hovered.
  if (t === null && pointer.from !== from) return;
  pointer = { t, end, from };
  for (const hear of heard) hear();
}

/** `hear` on every hover change, until the returned call. */
export const subscribePointer = (hear: () => void) => {
  heard.add(hear);
  return () => void heard.delete(hear);
};

export const pointerNow = (): Pointer => pointer;

/** An intraday timeframe's bar length in seconds (`Ns`, `Nm`, `Nh`), null for a day and up. */
export function intradaySeconds(timeframe: string): number | null {
  const named = /^(\d+)([smh])$/.exec(timeframe);
  return named ? Number(named[1]) * { s: 1, m: 60, h: 3600 }[named[2] as "s" | "m" | "h"] : null;
}

/** A day and up's bar length in seconds, the longest month and year: the span of a pane's last bar. */
const SPAN: Record<string, number> = { D: 86_400, W: 604_800, M: 2_678_400, Y: 31_622_400 };

/** Row `i`'s `[t, end)`: to the next row's start, the last row its timeframe's length. */
export function barSpan(rows: { t: number }[], i: number, timeframe: string | null): [number, number] | null {
  const row = rows[i];
  if (!row) return null;
  return [row.t, rows[i + 1]?.t ?? row.t + (intradaySeconds(timeframe ?? "") ?? SPAN[timeframe ?? ""] ?? 0)];
}

/**
 * The peer's bar for the source bar `[t, end)`: the first starting inside it
 * (a coarser source onto a finer peer), else the last starting at or before
 * `t` (the peer's bar containing it); `null` when `t` is before them all.
 */
export function peerIndex(rows: { t: number }[], t: number, end: number): number | null {
  if (rows.length === 0) return null;
  let [low, high] = [0, rows.length];
  while (low < high) {
    const mid = (low + high) >> 1;
    if (rows[mid]!.t < t) low = mid + 1;
    else high = mid;
  }
  if (low < rows.length && rows[low]!.t < end) return low;
  return low === 0 ? null : low - 1;
}

/**
 * One chart's window as the others follow it: its edges' instants, how many
 * bars its right edge stands past its last bar (`null` inside them), and
 * whether it is a date-range act (a preset or a zoom) rather than a scroll.
 */
export type Span = { from: number; t0: number; t1: number; past: number | null; zoom: boolean };

const spans = new Set<(span: Span) => void>();

/** Every other chart hears it; a follower never publishes what it heard. */
export function publishSpan(span: Span): void {
  for (const hear of spans) hear(span);
}

export const subscribeSpan = (hear: (span: Span) => void) => {
  spans.add(hear);
  return () => void spans.delete(hear);
};

/** Whether the charts `a` and `b` stand in the layout `panes` lists: a chart kept mounted while another layout or desk
 *  shows neither leads nor follows. */
export const together = (panes: { paneId: number }[] | undefined, a: number, b: number): boolean => [a, b].every((id) => panes?.some((pane) => pane.paneId === id) ?? false);

/**
 * The window a chart over `rows` showing `[i0, i1]` takes from another's
 * `span`, the layout sync: with Date range on, a zoom's same dates;
 * with Time on, its own width with the right edge at the other's right-edge
 * time (as many bars past its own last bar where the other's stands past
 * its); else none. `indexOf` maps an instant to this chart's bar index.
 */
export function follow(
  rows: { t: number }[],
  [i0, i1]: [number, number],
  span: Span,
  sync: { time: boolean; date_range: boolean },
  indexOf: (t: number) => number,
): [number, number] | null {
  if (rows.length < 2) return null;
  if (sync.date_range && span.zoom) return [indexOf(span.t0), span.past !== null ? rows.length - 1 + span.past : indexOf(span.t1)];
  if (!sync.time) return null;
  const right = span.past !== null ? rows.length - 1 + span.past : indexOf(span.t1);
  return [right - (i1 - i0), right];
}
