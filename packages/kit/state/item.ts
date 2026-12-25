// An instrument as the wire writes it, `kind:text` (`taji_brokerage::Subject`): every `symbols=` item and every socket
// message names its own kind, and the kernel never infers one from a spelling. The window holds the items the kernel
// serves (`view.symbol`, a watchlist row's `symbol`, a search hit's `item`) and sends them back as they came.

/** A bars session, the kernel's word (`EquitySession`): RTH and ETH, and the 24/5 day. */
export type Session = "regular" | "extended" | "24h";

/** An item of a class the page itself fixes (an equity-only page): `equity:AAPL`. */
export const itemOf = (cls: string, text: string): string => `${cls}:${text}`;

/** The text of an item, what the window shows: `index:$SPX` → `$SPX`. */
export const textOf = (item: string): string => item.slice(item.indexOf(":") + 1);

/** The class of an item, as `taji_brokerage::Subject::class` reads it: its kind, a continuous future's `future`. */
export const classOf = (item: string): string => {
  const kind = item.slice(0, item.indexOf(":"));
  return kind === "continuous" ? "future" : kind;
};

/** The items of a `symbols` word, split as the kernel does (`parse_symbols`): a leg after a comma is its spread's, no item of its own. */
export const itemsIn = (symbols: string): string[] => (symbols ? symbols.split(/,(?!(?:buy|sell):)/) : []);

/** The item a served row's `symbol` names: itself where it is one, else the one of that text among those `asked` (a `symbols` word). */
export const namedItem = (symbol: unknown, asked = ""): string | undefined =>
  typeof symbol === "string" && symbol.includes(":") ? symbol : itemsIn(asked).find((item) => textOf(item) === symbol);

/** The item whose units a served row's figures take: the one its `symbol` names, else the first `asked`. */
export const rowItem = (symbol: unknown, asked = ""): string | undefined => namedItem(symbol, asked) ?? itemsIn(asked)[0];

/** `symbols=<item>`, ready for a query string. */
export const symbolsWord = (item: string): string => `symbols=${encodeURIComponent(item)}`;

/**
 * A bars stream's `session` word: the view's own. An equity's ask must name one at every timeframe (the kernel's 400
 * otherwise), so with none it is `regular`; every other class omits it and the kernel's default applies (a future's
 * is extended), RTH never guessed.
 */
export const sessionWord = (symbol: string, session: Session | undefined): { session?: Session } => {
  const word = session ?? (classOf(symbol) === "equity" ? "regular" : undefined);
  return word ? { session: word } : {};
};
