/** The lowest `low` and highest `high` of `of[from..to]`, nulls skipped; null when there is none. A plain scan of the window
 *  only, each row read once per accessor (`minmax.test.ts`), so a frame needs no cache. */
export function minMax<T>(of: readonly T[], from: number, to: number, low: (one: T) => number | null, high: (one: T) => number | null = low): [number, number] | null {
  let [lo, hi] = [Infinity, -Infinity];
  for (let i = Math.max(0, Math.floor(from)), end = Math.min(of.length - 1, Math.ceil(to)); i <= end; i++) {
    const [l, h] = [low(of[i]!), high(of[i]!)];
    if (l !== null && l < lo) lo = l;
    if (h !== null && h > hi) hi = h;
  }
  return lo <= hi ? [lo, hi] : null;
}

/**
 * The prices the auto-fit spans over bars `from..to`: every set of bars' lows and highs (the time bars, and Heikin Ashi's
 * drawn candles, whose wicks reach their averaged open: `chart_types.rs` `transform`), then every line's shown values;
 * null with no bar shown.
 */
export function shownSpan(bars: readonly (readonly { l: number; h: number }[])[], lines: readonly (readonly (number | null)[])[], from: number, to: number): [number, number] | null {
  let span: [number, number] | null = null;
  const take = (more: [number, number] | null) => more && (span = span ? [Math.min(span[0], more[0]), Math.max(span[1], more[1])] : more);
  for (const set of bars) take(minMax(set, from, to, (one) => one.l, (one) => one.h));
  for (const values of span ? lines : []) take(minMax(values, from, to, (v) => v));
  return span;
}
