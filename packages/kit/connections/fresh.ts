// The `data/freshness` shape: each source's lag and how it is served, with the words a lag takes.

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
