// A symbol's `depth` book, `trades` tape or an expiry's `chains` as the kernel streams it on `/ws/market`: Arrow rows on
// `get/<product>`'s columns, one stream per product, item (`equity:AAPL`) and words however many surfaces read it. Live
// rows are never stored by the kernel, so they are held here: a book is the newest frame whole, the tape its newest print,
// a chain each contract's newest row. A refused stream, a failed feed and a closed socket show no rows, and neither a book
// nor a chain outlives its feed (never a stale book on an order surface); an upstream that lapsed says why, and a delayed
// one who serves it and how late (its `status`, else its newest row's `delayed`). A lapse or a
// refusal ends the kernel's stream for good, so the stream is asked again under a fresh id: a second after a lapse,
// doubling to half a minute while it keeps lapsing, and half a minute after a refusal. A change wakes only its own
// stream's readers, in the next animation frame (`frame.ts`).
import { useEffect } from "react";
import { tableFromIPC } from "apache-arrow";
import { chainFromArrow, rowsFromArrow, type OwnProduct } from "./data";
import type { ArrowRow } from "@taji/kit/state/rows";
import type { Delay } from "@taji/kit/state/quote";
import { keyedReaders, useKeyed } from "./keyed";
import { market } from "./market";
import type { MarketEvent } from "./socket";

export type TickProduct = "depth" | "trades" | "chains" | OwnProduct;

/** What a book covers, as its frame's `scope` states it: `levels` how deep, `venues` the MICs it sums; null where unsaid. */
export type Scope = { levels: number | null; venues: string[] | null };
/** `lapsed` the kernel's words for an upstream that ended, null while live or when the stream was refused; `delay` who
 *  serves it and how late where the kernel says it is delayed, else null; `scope` a `depth` frame's own, null where it
 *  states none; `at` a `chains` stream's newest frame's `snapshot_dt` (UTC ms), when the kernel's feed took its rows. */
export type Ticks = { rows: ArrowRow[]; lapsed: string | null; delay: Delay | null; scope: Scope | null; at?: number };
const NO_TICKS: Ticks = { rows: [], lapsed: null, delay: null, scope: null };

/** A frame's `scope` metadata, read as sent (no wire type carries it yet); anything else is none. */
function scopeOf(header: MarketEvent): Scope | null {
  const raw = (header as { scope?: unknown }).scope;
  if (typeof raw !== "object" || raw === null) return null;
  const { levels, venues } = raw as { levels?: unknown; venues?: unknown };
  return {
    levels: typeof levels === "number" ? levels : null,
    venues: Array.isArray(venues) ? venues.filter((one): one is string => typeof one === "string") : null,
  };
}
/** A stream's words as its `get` takes them: a `depth` book's `ticks` the ticks a row folds, the kernel summing the book; a
 *  `chains` stream's `expiry` the one expiry it streams, `strike_min` and `strike_max` (decimal text) the strikes it keeps. */
export type TickWords = { ticks?: number; expiry?: string; strike_min?: string; strike_max?: string };
const LAPSE_RETRY_MS = 1_000;
const REFUSED_RETRY_MS = 30_000;

/** `lapseMs` the next lapse's retry, doubled by each lapse and reset by a frame; `late` the newest status's delay; `version`
 *  moves with `shown`. */
type Stream = { id: string; key: string; product: TickProduct; item: string; words: TickWords; readers: number; shown: Ticks; late: Delay | null; version: number; retry: ReturnType<typeof setTimeout> | null; lapseMs: number };

const streams = new Map<string, Stream>();
const byId = new Map<string, Stream>();
/** Each stream's readers, by its key. */
const wakes = keyedReaders("quote");
let ids = 0;
let send: ((msg: object) => void) | null = null;

// Every session's book and prints, as the order surfaces show them.
const ask = (one: Stream) => send?.({ type: "stream", id: one.id, product: one.product, symbols: [one.item], session: "24h", ...one.words });

const keyOf = (product: TickProduct, item: string, words?: TickWords) => `${product}:${item}:${words?.ticks ?? ""}:${words?.expiry ?? ""}:${words?.strike_min ?? ""}:${words?.strike_max ?? ""}`;

/** The rows held after a frame on `held`: `depth`'s book whole, `chains`' newest row per contract (a frame holds the
 *  strikes that moved), `trades`' newest print (a frame's last row). */
export function heldRows(product: TickProduct, rows: ArrowRow[], held: ArrowRow[]): ArrowRow[] {
  if (product === "depth") return rows;
  if (product !== "chains") return rows.slice(-1);
  const by = new Map(held.map((row) => [row.contract, row]));
  for (const row of rows) by.set(row.contract, row);
  return [...by.values()];
}

function show(one: Stream, next: Ticks): void {
  if (next.lapsed === one.shown.lapsed && next.rows === one.shown.rows && JSON.stringify(next.delay) === JSON.stringify(one.shown.delay) && JSON.stringify(next.scope) === JSON.stringify(one.shown.scope)) return;
  one.shown = next;
  one.version++;
  wakes.moved(one.key);
}

/** Asks `one` again, under a fresh id, in `ms`: its last stream ended in the kernel. */
function again(one: Stream, ms: number): void {
  if (one.retry !== null) return;
  one.retry = setTimeout(() => {
    one.retry = null;
    if (streams.get(one.key) !== one) return;
    byId.delete(one.id);
    send?.({ type: "unsubscribe", id: one.id });
    one.id = `t${++ids}`;
    byId.set(one.id, one);
    ask(one);
  }, ms);
}

function frame(header: MarketEvent, arrow: Uint8Array | null): void {
  const one = byId.get(header.id);
  if (!one) return;
  if (header.type === "error") return again(one, REFUSED_RETRY_MS), show(one, NO_TICKS);
  if (header.type === "status") {
    if (header.provider === "failed") return again(one, REFUSED_RETRY_MS), show(one, NO_TICKS);
    // A lapse stands until a frame: a retry's own opening status would blink it.
    if (header.liveness !== "disconnected") {
      one.late = header.liveness === "delayed" ? { provider: typeof header.provider === "string" ? header.provider : null, delay_s: typeof header.delay_s === "number" ? header.delay_s : null } : null;
      return show(one, { ...one.shown, delay: delayOf(one, one.shown.rows) });
    }
    const ms = one.lapseMs;
    if (one.retry === null) one.lapseMs = Math.min(ms * 2, REFUSED_RETRY_MS);
    again(one, ms);
    return show(one, { rows: one.product === "depth" || one.product === "chains" ? NO_TICKS.rows : one.shown.rows, lapsed: typeof header.error === "string" ? header.error : "disconnected", delay: null, scope: null });
  }
  if (header.type !== "rows" || !arrow) return;
  const table = tableFromIPC(arrow);
  // A chain row decoded as a `get/chains` snapshot's, so it lays over one field for field; a field it states none of is absent.
  const chain = one.product === "chains" ? chainFromArrow(table, one.item) : null;
  const rows = chain?.rows ?? rowsFromArrow(table);
  if (rows.length === 0) return;
  one.lapseMs = LAPSE_RETRY_MS;
  const held = heldRows(one.product, rows, one.shown.rows);
  show(one, { rows: held, lapsed: null, delay: delayOf(one, held), scope: one.product === "depth" ? scopeOf(header) : null, ...(chain?.snapshot == null ? {} : { at: chain.snapshot }) });
}

/** The stream's delay: its status's, else its newest row's own `delayed` (who unsaid, its `delay_s` where stated). */
function delayOf(one: Stream, rows: ArrowRow[]): Delay | null {
  const row = rows.at(-1);
  if (one.late) return one.late;
  return row?.delayed === true ? { provider: null, delay_s: typeof row.delay_s === "number" ? row.delay_s : null } : null;
}

function opened(): void {
  for (const one of streams.values()) ask(one);
}

function down(): void {
  for (const one of streams.values()) show(one, NO_TICKS);
}

/** Streams `product` of `item` until the returned stop is called; each `words` its own stream. */
export function watchTicks(product: TickProduct, item: string, words: TickWords = {}): () => void {
  const key = keyOf(product, item, words);
  let one = streams.get(key);
  if (!one) {
    one = { id: `t${++ids}`, key, product, item, words, readers: 0, shown: NO_TICKS, late: null, version: 0, retry: null, lapseMs: LAPSE_RETRY_MS };
    streams.set(key, one);
    byId.set(one.id, one);
    send ??= market({ frame, opened, down });
    ask(one);
  }
  one.readers++;
  const held = one;
  return () => {
    held.readers--;
    queueMicrotask(() => {
      if (held.readers > 0 || streams.get(key) !== held) return;
      streams.delete(key);
      byId.delete(held.id);
      if (held.retry !== null) clearTimeout(held.retry);
      send?.({ type: "unsubscribe", id: held.id });
    });
  };
}

/** What the kernel has streamed of `item`'s `product`, `NO_TICKS` until its first rows. */
export const ticksOf = (product: TickProduct, item: string, words?: TickWords): Ticks => shownOf(keyOf(product, item, words));

const shownOf = (key: string): Ticks => streams.get(key)?.shown ?? NO_TICKS;
const versionOf = (key: string): number | undefined => streams.get(key)?.version;

/** `ticksOf` of each `words`, in order, for the view that shows them: one array until one of them moves; null reads none. */
export function useTicksEach(product: TickProduct, item: string | null, each: TickWords[]): Ticks[] {
  const asked = JSON.stringify(each);
  useEffect(() => {
    if (item === null) return;
    const stops = (JSON.parse(asked) as TickWords[]).map((words) => watchTicks(product, item, words));
    return () => stops.forEach((stop) => stop());
  }, [product, item, asked]);
  return useKeyed(wakes, item === null ? "" : each.map((words) => keyOf(product, item, words)).join("\n"), versionOf, shownOf);
}

/** `ticksOf` for the view that shows it; null reads none. */
export const useTicks = (product: TickProduct, item: string | null, words: TickWords = {}): Ticks => useTicksEach(product, item, [words])[0] ?? NO_TICKS;
