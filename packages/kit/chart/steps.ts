// The price axis's step, shared by the chart's axes and the book's history.

/** The least gap between two price labels, in px. */
export const TICK_GAP = 30;

export const round = (v: number) => Number(v.toPrecision(12));

/**
 * The price step over `lo`–`hi` drawn `h` px tall: the least of 1, 2 and 5 times a power of ten, or of 2.5 and 4 times
 * one when the step is at least 1, that stands {@link TICK_GAP} px tall; with the instrument's `tick`, the least whole
 * number of ticks at or over that, so every label is a price it trades at.
 */
export function priceStep(lo: number, hi: number, h: number, tick: number | null = null): number {
  const range = hi - lo;
  if (!(range > 0) || !(h > 0)) return range > 0 ? range : 1;
  const least = (range * TICK_GAP) / h;
  const power = 10 ** Math.floor(Math.log10(least));
  const m = (power >= 1 ? [1, 2, 2.5, 4, 5] : [1, 2, 5]).find((m) => m * power >= least * (1 - 1e-12)) ?? 10;
  const step = round(m * power);
  return tick !== null ? round(Math.ceil(round(step / tick)) * tick) : step;
}
