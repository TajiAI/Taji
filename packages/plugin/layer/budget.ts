// The GPU-time budget of a shader layer: the window judges its own draws (docs/plugins/layer.md, `plugin check`'s `budget`).

export const BUDGET_MS = 2, WINDOW = 30, STRIKES = 3;

export type Judge = { samples: number[]; over: number };

export const fresh = (): Judge => ({ samples: [], over: 0 });

/** One drawn frame's GPU ms. Every WINDOW samples the median is judged; STRIKES windows in a row over BUDGET_MS answer `off`, e.g. `3.4ms/2ms`. */
export function judge(j: Judge, ms: number): { next: Judge; off: string | null } {
  const samples = [...j.samples, ms];
  if (samples.length < WINDOW) return { next: { samples, over: j.over }, off: null };
  const sorted = samples.sort((a, b) => a - b);
  const median = (sorted[WINDOW / 2 - 1]! + sorted[WINDOW / 2]!) / 2;
  const over = median > BUDGET_MS ? j.over + 1 : 0;
  return { next: { samples: [], over }, off: over >= STRIKES ? `${median.toFixed(1)}ms/${BUDGET_MS}ms` : null };
}
