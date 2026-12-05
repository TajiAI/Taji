// The day's quote a symbol's `quotes` stream serves.

/** A `quotes` row: decimals as text, instants UTC seconds, a figure the kernel cannot state `null`. */
export type DayQuote = {
  symbol: string;
  last: string | null;
  as_of: number | null;
  prev_close: string | null;
  change: string | null;
  change_pct: string | null;
  /** The session's regular close once it ended: the price `change` is of. */
  session_close: string | null;
  session: "pre" | "regular" | "post" | "overnight" | "closed" | null;
  session_change: string | null;
  session_change_pct: string | null;
  next: { session: string; at: number } | null;
  delayed?: true;
  /** The stream is refused (`provider: "failed"` or an `error` frame): the kernel's words; a day shown is the seed's
   *  one read, not live. */
  refused?: string;
  /** The refusal's `ReadError` tag (`not_served`), where the kernel gives one. */
  refused_code?: string;
  /** The stream's upstream lapsed (`liveness: "disconnected"`): its words. */
  lapsed?: string;
};
