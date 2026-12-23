// Each symbol's quote as the kernel streams it on `/ws/market` (`product: "quotes"`): Arrow rows on `get/quotes`'
// columns, one stream per item (`equity:AAPL`), however many surfaces read it. Every figure is the kernel's decimal text
// (change, session change, the next session), never computed here. A new stream is seeded by a `get` on the socket,
// whose answer is shown as a row. A lapsed or refused stream is asked again under a fresh id (`retry.ts`).
// A row is read twice: its day (`DayQuote`) and its book and last print (`Quote`), each stating `delayed` where the
// row's `delayed` column or the stream's `status` liveness does; the book also `stale` on that liveness and its own time. A frame writes its stream at once and wakes only that
// item's readers, in the next animation frame (`frame.ts`'s quote lane), so a reader of another symbol never renders for it.
import { useCallback, useEffect, useSyncExternalStore } from "react";
import { tableFromIPC, type Table } from "apache-arrow";
import { decimalString, num } from "@taji/kit/state/arrow";
import { keyedReaders, useKeyed } from "./keyed";
import { symbolsWord } from "@taji/kit/state/item";
import { market } from "./market";
import { retry, type Retry } from "./retry";
import type { MarketEvent } from "./socket";
import type { DayQuote, Delay } from "@taji/kit/state/quote";

/** The bid, ask, their sizes and the last trade, null each the row does not state; `bookAt` the book's own time (UTC
 *  seconds) where the vendor dated it; `provider` who serves it; `delayed` or `stale` only where the kernel says the feed is, and `refused`,
 *  `refused_code` or `lapsed` (`DayQuote`'s words) where the stream is not live. */
export type Quote = { bid: number | null; ask: number | null; bidSize: number | null; askSize: number | null; trade: { price: number; at: number } | null; bookAt?: number; provider?: string; delayed?: true; delay?: Delay; stale?: true; refused?: string; refused_code?: string; lapsed?: string };

export const NO_QUOTE: Quote = { bid: null, ask: null, bidSize: null, askSize: null, trade: null };
const positive = (n: number | null) => (n === null || !(n > 0) ? null : n);

/** The first row of a `quotes` table (a one-symbol read's only) as the book and last print; `NO_QUOTE` for none. */
export function quoteFromArrow(table: Table): Quote {
  if (table.numRows === 0) return NO_QUOTE;
  const cell = (name: string) => table.getChild(name)?.get(0) ?? null;
  const price = (name: string) => (cell(name) === null ? null : num(cell(name)));
  const at = cell("last_ts") === null ? null : Number(cell("last_ts")) / 1000;
  const last = positive(price("last"));
  return {
    bid: positive(price("bid")),
    ask: positive(price("ask")),
    bidSize: positive(price("bid_size")),
    askSize: positive(price("ask_size")),
    trade: last !== null && at !== null ? { price: last, at: Math.floor(at) } : null,
    ...(cell("book_ts") === null ? {} : { bookAt: Math.floor(Number(cell("book_ts")) / 1000) }),
    ...rowSource(cell),
  };
}

/** Who serves the row, and how late where its own `delayed` says so. */
function rowSource(cell: (name: string) => unknown): { provider?: string; delayed?: true; delay?: Delay } {
  const [provider, late] = [cell("provider"), cell("delay_s")];
  const by = typeof provider === "string" ? { provider } : {};
  if (cell("delayed") !== true) return by;
  return { ...by, delayed: true, delay: { provider: by.provider ?? null, delay_s: typeof late === "number" ? late : null } };
}

/** Why a stream is not live, in the kernel's words: refused, or its upstream lapsed. */
type Off = { refused: string; refused_code?: string } | { lapsed: string } | null;

/** The classes whose quote the watchlist and the legend stream. */
export const QUOTED: ReadonlySet<string> = new Set(["equity", "index", "future", "crypto", "option"]);

type Stream = {
  id: string;
  item: string;
  readers: number;
  /** The newest row's day and book as decoded, and who and how late where the stream's `status` says its feed is delayed,
   *  and whether it says stale. */
  day: DayQuote | undefined;
  book: Quote | undefined;
  /** Whether `day`'s price was stated before a lapse or a refusal: shown with it until a row ends that, and dropped then. */
  before: boolean;
  late: Delay | null;
  stale: boolean;
  off: Off;
  /** What refused the seed: the day's words while no row has come, since a stream of a symbol nobody lists is live and silent. */
  unread: Off;
  shown: DayQuote | undefined;
  quote: Quote | undefined;
  /** How many rows frames the stream has framed. */
  streamed: number;
  /** A reader asked for a seed: every open states the quote by a `get` until the stream has a row. */
  seeded: boolean;
  /** `streamed` when the open reread was sent: its answer is shown only if no streamed row came after it. */
  rereadAt: number | null;
  retry: Retry;
  /** The day's, stamped from one counter at each change, so a stream unsubscribed and asked again never repeats a version. */
  version: number;
};

const streams = new Map<string, Stream>();
/** Each stream by its own id and by its rereads' (`<id>.get`). */
const byId = new Map<string, Stream>();
/** Each item's readers, whatever stream serves it now. */
const wakes = keyedReaders("quote");
let stamps = 0;
let ids = 0;
let send: ((msg: object) => void) | null = null;

// Every session's quotes: the day's pre, regular and post figures ride them.
const ask = (one: Stream) => send?.({ type: "stream", id: one.id, product: "quotes", symbols: [one.item], session: "24h" });
const reread = (one: Stream) => send?.({ type: "get", id: `${one.id}.get`, product: "quotes", query: symbolsWord(one.item) });

const SESSIONS = new Set(["pre", "regular", "post", "overnight", "closed"]);

/** A one-item stream's (or reread's) newest row as `item`'s day: `market_session` the session, `next_session` at
 *  `next_at` the next; undefined for no row. The row's own `symbol` is the kernel's `Display` form of the item asked,
 *  so it is not matched. */
export function dayFromArrow(table: Table, item: string): DayQuote | undefined {
  const i = table.numRows - 1;
  if (i < 0) return undefined;
  const cell = (name: string) => table.getChild(name)?.get(i) ?? null;
  const text = (name: string) => (cell(name) === null ? null : decimalString(cell(name) as Uint32Array));
  const word = (name: string) => (cell(name) === null ? null : String(cell(name)));
  const seconds = (name: string) => (cell(name) === null ? null : Math.floor(Number(cell(name)) / 1000));
  const session = word("market_session");
  const next = word("next_session");
  const at = seconds("next_at");
  return {
    symbol: item,
    last: text("last"),
    as_of: seconds("last_ts") ?? seconds("ts"),
    prev_close: text("prev_close"),
    change: text("change"),
    change_pct: text("change_pct"),
    session_close: text("session_close"),
    session: session !== null && SESSIONS.has(session) ? (session as DayQuote["session"]) : null,
    session_change: text("session_change"),
    session_change_pct: text("session_change_pct"),
    next: next !== null && at !== null ? { session: next, at } : null,
    ...rowSource(cell),
  };
}

const EMPTY = { last: null, as_of: null, prev_close: null, change: null, change_pct: null, session_close: null, session: null, session_change: null, session_change_pct: null, next: null };

/** A refusal frame as `Off`: its `reason`, else its `error`, else its status, and its tag. */
function refusalOf(header: Extract<MarketEvent, { type: "error" }>): Off {
  const body = header.error as { error?: string; reason?: string } | string | null;
  const refused = typeof body === "string" ? body : (body?.reason ?? body?.error ?? `status ${String(header.status)}`);
  const code = typeof body === "object" && typeof body?.error === "string" ? body.error : null;
  return code ? { refused, refused_code: code } : { refused };
}

/** `next`, or `was` where they state the same: a reader renders only for a figure that moved. */
const settled = <T>(was: T, next: T): T => (JSON.stringify(was) === JSON.stringify(next) ? was : next);

/** The row as shown: delayed where the row or the stream's status says so, stale where the status does (the book only), and why it is not live where it is not, a
 *  day or none. Its readers wake once in the next frame, and only where the day or the book moved. */
function compose(one: Stream): void {
  const delayed = one.late ? { delayed: true as const, delay: one.late } : {};
  const stale = one.stale ? { stale: true as const } : {};
  const off = one.off ?? {};
  const shown = settled(one.shown, one.day ? { ...one.day, ...delayed, ...off } : (one.off ?? one.unread) ? { symbol: one.item, ...EMPTY, ...(one.off ?? one.unread) } : undefined);
  const quote = settled(one.quote, one.book && { ...one.book, ...delayed, ...stale, ...off });
  if (shown === one.shown && quote === one.quote) return;
  if (shown !== one.shown) one.version = ++stamps;
  one.shown = shown;
  one.quote = quote;
  wakes.moved(one.item);
}

const priced = (one: Stream) => one.day?.last != null;

function frame(header: MarketEvent, arrow: Uint8Array | null): void {
  const one = byId.get(header.id);
  if (!one) return;
  const rereading = header.id !== one.id;
  // Its lapse and its last day stand until a row: a retry's opening status or refusal is no news.
  const lapsing = one.retry.lapsing();
  // A refused stream shows nothing rather than an old streamed day, but a day that only the seed stated stays, and a seed
  // still out is still answered, in either order. A refused reread is no longer waited for and leaves the stream's, its words
  // the day's only where there is none.
  if (header.type === "error") {
    if (rereading) {
      one.rereadAt = null;
      one.unread = refusalOf(header);
      return compose(one);
    }
    one.retry.refused();
    if (lapsing) return;
    one.off = refusalOf(header);
    if (one.streamed > 0) one.day = one.book = undefined;
    one.before = priced(one);
  } else if (header.type === "status") {
    // A feed that is down or failed states no live book until a row comes again; one that lapsed keeps its last day, marked.
    if (rereading) return;
    const late: Delay | null =
      header.liveness === "delayed" ? { provider: typeof header.provider === "string" ? header.provider : null, delay_s: typeof header.delay_s === "number" ? header.delay_s : null } : null;
    const stale = header.liveness === "stale";
    const failed = header.provider === "failed";
    const dead = header.liveness === "disconnected" || failed;
    const said = typeof header.error === "string" ? header.error : null;
    const code = typeof header.code === "string" ? { refused_code: header.code } : {};
    if (failed) one.retry.refused();
    else if (dead) one.retry.lapsed();
    const off: Off = lapsing && (failed || !dead) ? one.off : failed ? { refused: said ?? "failed", ...code } : dead ? { lapsed: said ?? "disconnected" } : null;
    if (dead) one.before = priced(one);
    if (JSON.stringify(late) === JSON.stringify(one.late) && stale === one.stale && JSON.stringify(off) === JSON.stringify(one.off) && !(dead && one.book)) return;
    one.late = late;
    one.stale = stale;
    one.off = off;
    if (dead) one.book = undefined;
    if (failed && !lapsing) one.day = undefined;
  } else if (header.type === "rows" && arrow) {
    // The socket answers a reread later, while the stream keeps framing: a price streamed since it was sent is newer.
    const behind = rereading && one.rereadAt !== one.streamed;
    if (rereading) {
      one.rereadAt = null;
      if (behind && one.day?.last !== null) return;
    } else {
      one.streamed++;
      one.off = null;
      one.retry.framed();
    }
    const table = tableFromIPC(arrow);
    const day = dayFromArrow(table, one.item);
    if (!day) return;
    one.unread = null;
    const book = quoteFromArrow(table);
    // A row of a book alone states no price: the last one stated stands beside it, with its day, unless a lapse came
    // between: that one is asked again, never shown as live.
    const dropped = one.before && one.off === null;
    const was = dropped ? { day: undefined, book: undefined } : { day: one.day, book: one.book };
    const [newer, older] = behind ? [was, { day, book }] : [{ day, book }, was];
    one.day = newer.day?.last === null && older.day?.last != null ? { ...older.day, session: newer.day.session, next: newer.day.next } : newer.day;
    one.book = newer.book && { ...newer.book, trade: newer.book.trade ?? older.book?.trade ?? null };
    one.before &&= !dropped && day.last === null;
    if (dropped && day.last === null && one.rereadAt === null) {
      one.rereadAt = one.streamed;
      reread(one);
    }
  } else return;
  compose(one);
}

/** A closed socket's streams are not live: each keeps its day marked lapsed, a quiet one's its lapse alone, and no book
 *  (an old bid is worse than none), until its reopened stream frames. A refusal it already shows stands. */
function down(): void {
  for (const one of streams.values()) {
    one.book = undefined;
    one.before = priced(one);
    one.off ??= { lapsed: "disconnected" };
    compose(one);
  }
}

function opened(): void {
  for (const one of streams.values()) {
    one.retry.stop();
    ask(one);
    if (one.rereadAt === null && !one.seeded) continue;
    one.rereadAt = one.streamed;
    reread(one);
  }
}

function heard(one: Stream): void {
  byId.set(one.id, one);
  byId.set(`${one.id}.get`, one);
}

function unheard(one: Stream): void {
  byId.delete(one.id);
  byId.delete(`${one.id}.get`);
  send?.({ type: "unsubscribe", id: one.id });
}

/** Asks `one` again under a fresh id, as its last stream ended in the kernel, and its seed while it holds no day. */
function again(one: Stream): void {
  unheard(one);
  one.id = `q${++ids}`;
  heard(one);
  ask(one);
  one.rereadAt = one.seeded && !one.day ? one.streamed : null;
  if (one.rereadAt !== null) reread(one);
}

/** Streams `item`'s day until the returned stop is called. `seed`: until the stream has framed, a
 *  `get` on the socket states the quote (a quiet symbol frames nothing till its next tick). */
export function watchQuote(item: string, seed = false): () => void {
  const key = item;
  let one = streams.get(key);
  if (!one) {
    const made: Stream = { id: `q${++ids}`, item, readers: 0, day: undefined, book: undefined, before: false, late: null, stale: false, off: null, unread: null, shown: undefined, quote: undefined, streamed: 0, seeded: false, rereadAt: null, retry: retry(() => again(made)), version: ++stamps };
    one = made;
    streams.set(key, one);
    heard(one);
    send ??= market({ frame, opened, down });
    ask(one);
  }
  one.readers++;
  if (seed) one.seeded = true;
  if (seed && one.day === undefined && one.rereadAt === null) {
    one.rereadAt = one.streamed;
    reread(one);
  }
  const held = one;
  return () => {
    held.readers--;
    // A reader that moves to another set of symbols keeps the ones in both: its new set is watched before this runs.
    queueMicrotask(() => {
      if (held.readers > 0 || streams.get(key) !== held) return;
      streams.delete(key);
      held.retry.stop();
      unheard(held);
    });
  };
}

/** What the kernel has pushed for `item`, undefined until its first row. */
export const quoteOf = (item: string): DayQuote | undefined => streams.get(item)?.shown;

const versionOf = (item: string): number | undefined => streams.get(item)?.version;

/** Watches each ask, seeded (the watchlist shows a quiet symbol's last close), until the returned stop is called. */
export function watchQuotes(items: string[]): () => void {
  const stops = items.map((item) => watchQuote(item, true));
  return () => stops.forEach((stop) => stop());
}

/** Each asked item's day, in the order asked, each undefined until the kernel's first row for it: one array until one
 *  of them moves. */
export function useQuotes(items: string[]): (DayQuote | undefined)[] {
  const key = items.join("\n");
  useEffect(() => watchQuotes(key === "" ? [] : key.split("\n")), [key]);
  return useKeyed(wakes, key, versionOf, quoteOf);
}

/** `item`'s day as the watchlist shows it (`watchQuotes`'s seeded stream), undefined until its first row or for null:
 *  one row's read, woken by its own symbol alone. */
export function useDayQuote(item: string | null): DayQuote | undefined {
  useEffect(() => (item === null ? undefined : watchQuote(item, true)), [item]);
  const listen = useCallback((wake: () => void) => wakes.subscribe(item === null ? [] : [item], wake), [item]);
  const snapshot = () => (item === null ? undefined : quoteOf(item));
  return useSyncExternalStore(listen, snapshot, snapshot);
}

/** What the kernel has streamed of `item`'s book and last print, undefined until its first row (or with `on` false). */
export function useStreamedQuote(item: string, on: boolean): Quote | undefined {
  useEffect(() => (on ? watchQuote(item, true) : undefined), [item, on]);
  const listen = useCallback((wake: () => void) => wakes.subscribe(on ? [item] : [], wake), [item, on]);
  const snapshot = () => (on ? streams.get(item)?.quote : undefined);
  return useSyncExternalStore(listen, snapshot, snapshot);
}
