// The day's quote a symbol's `quotes` stream serves.

/** Who serves a delayed quote and how many seconds late, the kernel's (a stream status's `provider` and `delay_s`, else
 *  the row's `provider`); either null where it does not say. */
export type Delay = { provider: string | null; delay_s: number | null };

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
  /** Who serves it, live or late, where the kernel says. */
  provider?: string;
  delayed?: true;
  /** With `delayed`: who and how late. */
  delay?: Delay;
  /** The stream is refused (`provider: "failed"` or an `error` frame), or its seed is and no row has come: the kernel's
   *  words; a day shown is the seed's one read, not live. */
  refused?: string;
  /** The refusal's `ReadError` tag (`not_served`), where the kernel gives one. */
  refused_code?: string;
  /** The stream's upstream lapsed (`liveness: "disconnected"`): its words. */
  lapsed?: string;
};

/** The session an extended move trades in, as a price line names it. */
export const extendedWords = (session: DayQuote["session"]) => (session === "pre" ? "Pre-market" : session === "overnight" ? "Overnight" : session === "closed" ? "Closed" : "Post-market");

/** The price `change` is of, beside it on every surface: the session's regular close once it ended, else the last. */
export const priceOf = <T extends string | number>(quote: { session_close: T | null; last: T | null }): T | null => quote.session_close ?? quote.last;

/** The last's own move, beside a live last: since the session's close once it ended, else the regular session's. */
export const lastMove = (day: Pick<DayQuote, "change" | "change_pct" | "session_change" | "session_change_pct">): { change: string | null; pct: string | null } =>
  day.session_change === null ? { change: day.change, pct: day.change_pct } : { change: day.session_change, pct: day.session_change_pct };
