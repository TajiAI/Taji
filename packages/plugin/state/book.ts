// The book across every linked account of a stage: `GET /read/trading/book` (`wire/mod.rs`'s route line), built by the
// kernel on ask off each row's own nodes and framed `changed trading/book` after any of them moves. Every figure
// is the kernel's decimal text: the window finds rows here and computes none. Every money figure is assumed USD, as the
// kernel's is: no row states a currency.
import type { components } from "@taji/wire";
import type { Stage } from "./stage";
import { useNode } from "./store";

type Schemas = components["schemas"];

/** One row of the book: an account's own figures, each null on a row with no book here. */
export type BookAccount = Schemas["BookAccount"];
/** A stop covering a position: an order the venue works, or a level Taji holds. */
export type BookStop = Schemas["Stop"];
/** One row's hold on an item. */
export type BookLeg = Schemas["Holding"];
/** One item held in any row of the book, its legs merged. */
export type BookPosition = Schemas["BookPosition"];
/** Each figure the sum over the rows that state it, null where none does. */
export type BookTotals = Schemas["BookTotals"];
/** The legs one owner placed. */
export type BookPlaced = Schemas["Placed"];
/** One book across every account of a stage. */
export type BookNode = Schemas["Book"];
/** `trading/book/fills`' row: an account's fill and its account and owner. */
export type BookFill = Schemas["BookFill"];

/** The book's read path, `stage` named so a scene (and the kernel's cache) key it whatever `ui.stage` is. */
export const bookPath = (stage: Stage, list?: "trades" | "orders" | "fills", narrow: Record<string, string> = {}) => {
  const words = new URLSearchParams({ stage, ...narrow });
  return `trading/book${list ? `/${list}` : ""}?${words.toString()}`;
};

/** The book of `stage`; nothing is read while the stage is unknown. */
export function useBook(stage: Stage | null) {
  return useNode<BookNode>(stage && bookPath(stage));
}

/** The merged row `symbol` names (its text, or its item), if any account holds it. */
export const positionOf = (book: BookNode | undefined, symbol: string | null): BookPosition | undefined =>
  symbol === null ? undefined : book?.positions.find((row) => row.symbol === symbol || row.item === symbol);

/** The book's row of the account `id`. */
export const bookAccountOf = (book: BookNode | undefined, id: string): BookAccount | undefined => book?.accounts.find((row) => row.id === id);
