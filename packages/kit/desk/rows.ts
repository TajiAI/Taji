// A watchlist row as the window holds it.
import type { Spec } from "../chart/instrument";
import type { DayQuote } from "../state/quote";

export type WatchRow = {
  /** The row's item, as the kernel serves it (`equity:AAPL`, `continuous:ES.c.0`): its key, and what every act sends back. */
  symbol: string;
  class: string;
  instrument: Spec;
  last: number | null;
  prev_close: number | null;
  change: number | null;
  change_pct: number | null;
  volume: number | null;
  session_close: number | null;
  ext_change: number | null;
  ext_change_pct: number | null;
  source: string | null;
  /** Why the symbol is not quoted live, the kernel's words: the node's, else its quotes stream's refusal. */
  refused: string | null;
  /** The refusal's `ReadError` tag (`not_served`), where the stream gives one. */
  refused_code?: string;
  /** The quotes stream's upstream lapsed: its words. */
  lapsed?: string;
  /** The kernel's session word, where the quotes stream states the symbol's day. */
  session?: DayQuote["session"];
  /** The kernel marks the stream's quote delayed. */
  delayed?: true;
};
