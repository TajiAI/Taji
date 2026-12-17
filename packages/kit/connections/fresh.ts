// The `data/freshness` shape: each source's lag and how it is served, with the words a lag takes and whether a source is late.
import type { Delay } from "../state/quote";

export type FreshSource = {
  source: string;
  lag_s: number;
  how: "stream" | "poll";
  every_s: number | null;
  symbols_at_once: number | "any";
  hours: string | null;
  why: string | null;
};

export type FreshRow = {
  class: string;
  product: string;
  granularity: string | null;
  freshest: { source: string; lag_s: number };
  sources: FreshSource[];
};

/** A lag in seconds as a cell says it. */
export const lagWords = (lag: number): string =>
  lag === 0 ? "Real-time" : lag < 60 ? `${lag} s behind` : lag < 3600 ? `${Math.round(lag / 60)} min delayed` : "End of day";

/** Whether `key` serves late, as a delayed chip says it: the smallest lag at or past a minute (`lagWords`' line between
 *  "s behind" and "min delayed") among the sources named `key`; null where it serves within the minute or not at all. */
export function delayOf(fresh: FreshRow[], key: string): Delay | null {
  const lags = fresh.flatMap((row) => row.sources).filter((one) => one.source === key && one.lag_s >= 60).map((one) => one.lag_s);
  return lags.length ? { provider: key, delay_s: Math.min(...lags) } : null;
}
