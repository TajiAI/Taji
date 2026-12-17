// The `data/freshness` shape, the wire's own, and the words a lag takes.
import type { components } from "@taji/wire";

export type FreshSource = components["schemas"]["FreshSource"];
export type FreshRow = components["schemas"]["FreshnessRow"];
export type Freshness = components["schemas"]["Freshness"];

/** A lag in seconds as a cell says it. */
export const lagWords = (lag: number): string =>
  lag === 0 ? "Real-time" : lag < 60 ? `${lag} s behind` : lag < 3600 ? `${Math.round(lag / 60)} min delayed` : "End of day";
