// The chart's interaction meter: an act marked when the page posts it, measured
// when the frame that shows its answer commits. `performance` entries, so the
// harness and a window's DevTools read the same numbers.
export type Act = "first_bars" | "indicator_add" | "indicator_remove" | "timeframe" | "symbol" | "draw" | "switch" | "flag";

const ACTS: Act[] = ["first_bars", "indicator_add", "indicator_remove", "timeframe", "symbol", "draw", "switch", "flag"];
/** Acts their own surface ends by name: a bar's or a series' rebuild frame never ends one. */
const NAMED: ReadonlySet<Act> = new Set(["draw", "switch", "flag"]);

/** The one act waiting for its frame; a newer act replaces it, so a refused one is never measured. */
let pending: Act | null = null;

export function acted(act: Act): void {
  pending = act;
  performance.mark(`chart:${act}:act`);
}

/** The frame that shows `only`'s answer; with none, the chart's rebuild frame, which ends any act but a named one. */
export function drawn(only: Act | null = null, now = performance.now()): number | null {
  if (!pending || (only ? pending !== only : NAMED.has(pending))) return null;
  const act = pending;
  pending = null;
  const start = performance.getEntriesByName(`chart:${act}:act`, "mark").at(-1)?.startTime ?? now;
  return performance.measure(`chart:${act}`, { start, end: now }).duration;
}

export function measures(): Record<Act, number[]> {
  return Object.fromEntries(ACTS.map((act) => [act, performance.getEntriesByName(`chart:${act}`, "measure").map((m) => m.duration)])) as Record<Act, number[]>;
}
