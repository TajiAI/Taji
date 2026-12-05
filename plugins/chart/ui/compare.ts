// The Compare: other symbols drawn over a pane as lines on its
// percent scale. The list is the pane's own, like the scale mode; each
// symbol's closes come from `useBars` over the pane's loaded bars. Pure.
import type { BarRow } from "@taji/plugin";

/** The compared closes on the pane's bars by exact bar time; a pane bar it has no row for, or no close, is `null`. */
export function aligned(times: number[], rows: BarRow[]): (number | null)[] {
  const at = new Map<number, number>();
  for (const row of rows) if (Number.isFinite(row.c)) at.set(row.t, row.c);
  return times.map((t) => at.get(t) ?? null);
}

/**
 * The closes in the main series' price, so the percent axis off `main` (the
 * main close at bar `at`) reads each one's own change: `main × c / closes[at]`.
 * No compared close at `at` is no line.
 */
export function rebased(closes: (number | null)[], at: number, main: number): (number | null)[] {
  const base = closes[at];
  if (typeof base !== "number" || base === 0) return closes.map(() => null);
  return closes.map((c) => (c === null ? null : (main * c) / base));
}

/** The compared change at bar `i` from bar `at`, in percent; `null` where either has no row. */
export function changeAt(closes: (number | null)[], at: number, i: number): number | null {
  const [base, c] = [closes[at], closes[i]];
  return typeof base === "number" && base !== 0 && typeof c === "number" ? (c / base - 1) * 100 : null;
}
