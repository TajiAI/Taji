// A watchlist row as the window holds it.
import type { components } from "@taji/wire";
import type { Spec } from "../chart/instrument";
import type { DayQuote } from "../state/quote";

/** A served column after the symbol: a figure word, else a column added off a product (`{product}`) or a stored table
 *  (`{tool}`), labelled by the kernel. */
export type WatchColumn = components["schemas"]["WatchColumn"];
/** An added column's cell: its figure, who served it and when it was knowable. */
export type AddedCell = components["schemas"]["TableCell"];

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
  /** With `delayed`: who and how late. */
  delay?: DayQuote["delay"];
  /** One cell per added column, in the served columns' order; `null` where the column has no row. */
  added: (AddedCell | null)[];
  /** One per added column, as `added`: why a product column's read was refused, the kernel's words, where its cell
   *  holds no row. */
  added_refused?: (string | null)[];
};
