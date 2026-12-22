// The `data/coverage/<class>` and `data/freshness` shapes the Connections data sheet reads.
export type History = "range" | "today" | "sessions";
export type Source = {
  source: string;
  from: string | null;
  /** The trailing window of days a bars source keeps; `from` is then null. */
  rolling_days: number | null;
  adjustment: string | null;
  total_return: boolean;
  sessions: string[];
  history: History;
};
export type Extend = { link: string; from: string | null; cost: "free" | "plan" | "metered"; history: History };
export type CoverageRow = {
  product: string;
  granularity: "D" | "1m" | null;
  from: string | null;
  sources: Source[];
  extend: Extend[];
};
/** `default_session` the session an intraday chart of the class is born on and an alert naming none reads. */
export type Coverage = { class: string; default_session: "regular" | "extended" | "24h"; rows: CoverageRow[] };

