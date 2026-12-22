// A symbol's `depth` book, `trades` tape or an expiry's `chains` as the kernel streams it on `/ws/market`: Arrow rows on
// `get/<product>`'s columns, one stream per product, item (`equity:AAPL`) and words however many surfaces read it. Live
// rows are never stored by the kernel, so they are held here: a book is the newest frame whole, the tape its newest print,
// a chain each contract's newest row. A refused stream, a failed feed and a closed socket show no rows, and neither a book
// nor a chain outlives its feed (never a stale book on an order surface); an upstream that lapsed says why, a served one who
// serves it, and a delayed one how late (its `status`, else its newest row's `delayed`). A lapsed or refused stream is asked
// again under a fresh id (`retry.ts`). A change wakes only its own stream's readers, in the next animation frame (`frame.ts`).
// In a pane about the product a stream is asked of the pane's pick (`PaneSource`), as its reads are.
import { useContext, useEffect } from "react";
import { tableFromIPC } from "apache-arrow";
import { chainFromArrow, PaneSource, pinOn, rowsFromArrow, useTold, type OwnProduct } from "./data";
import type { ArrowRow } from "@taji/kit/state/rows";
import type { Delay } from "@taji/kit/state/quote";
import { keyedReaders, useKeyed } from "./keyed";
import { market } from "./market";
import { retry, type Retry } from "./retry";
import type { MarketEvent } from "./socket";
import { Refused } from "./wire";
import type { components } from "@taji/wire";

export type TickProduct = "depth" | "trades" | "chains" | OwnProduct;

/** What a book covers, as its frame's `scope` states it: `levels` how deep, `venues` the MICs it sums; null where unsaid. */
export type Scope = components["schemas"]["BookScope"];
/** `lapsed` the kernel's words for an upstream that ended, null while live or when the stream was refused; `provider` who
 *  serves it, live or late, absent until the kernel says and once it lapsed; `refused` what refused a stream asked of one
 *  provider, absent on Auto; `delay` who serves it and how late where the kernel says it is delayed, else null; `scope` a
 *  `depth` frame's own, null where it states none; `at` a `chains` stream's newest frame's `snapshot_dt` (UTC ms), when the
 *  kernel's feed took its rows. */
export type Ticks = { rows: ArrowRow[]; lapsed: string | null; delay: Delay | null; scope: Scope | null; provider?: string; refused?: Refused; at?: number };
const NO_TICKS: Ticks = { rows: [], lapsed: null, delay: null, scope: null };

/** A stream's words as its `get` takes them: a `depth` book's `ticks` the ticks a row folds, the kernel summing the book; a
 *  `chains` stream's `expiry` the one expiry it streams, `strike_min` and `strike_max` (decimal text) the strikes it keeps;
 *  `provider` the one asked, over the pane's pick. */
export type TickWords = { ticks?: number; expiry?: string; strike_min?: string; strike_max?: string; provider?: string };

/** `by` who the newest status says serves it, `late` its delay; `version` moves with `shown`. */
type Stream = { id: string; key: string; product: TickProduct; item: string; words: TickWords; readers: number; shown: Ticks; by?: string; late: Delay | null; version: number; retry: Retry };

const streams = new Map<string, Stream>();
const byId = new Map<string, Stream>();
/** Each stream's readers, by its key. */
const wakes = keyedReaders("quote");
let ids = 0;
let send: ((msg: object) => void) | null = null;

// Every session's book and prints, as the order surfaces show them.
const ask = (one: Stream) => send?.({ type: "stream", id: one.id, product: one.product, symbols: [one.item], session: "24h", ...one.words });

const keyOf = (product: TickProduct, item: string, words?: TickWords) => `${product}:${item}:${words?.ticks ?? ""}:${words?.expiry ?? ""}:${words?.strike_min ?? ""}:${words?.strike_max ?? ""}:${words?.provider ?? ""}`;

/** The rows held after a frame on `held`: `depth`'s book whole, `chains`' newest row per contract (a frame holds the
 *  strikes that moved), `trades`' newest print (a frame's last row). */
export function heldRows(product: TickProduct, rows: ArrowRow[], held: ArrowRow[]): ArrowRow[] {
  if (product === "depth") return rows;
  if (product !== "chains") return rows.slice(-1);
  const by = new Map(held.map((row) => [row.contract, row]));
  for (const row of rows) by.set(row.contract, row);
  return [...by.values()];
}

/** All of `shown` but its rows, as text. */
const saidOf = ({ lapsed, provider, refused, delay, scope }: Ticks) => JSON.stringify([lapsed, provider, refused && [refused.status, refused.body], delay, scope]);

function show(one: Stream, next: Ticks): void {
  if (next.rows === one.shown.rows && saidOf(next) === saidOf(one.shown)) return;
  one.shown = next;
  one.version++;
  wakes.moved(one.key);
}

/** Asks `one` again under a fresh id: its last stream ended in the kernel. */
function again(one: Stream): void {
  byId.delete(one.id);
  send?.({ type: "unsubscribe", id: one.id });
  one.id = `t${++ids}`;
  byId.set(one.id, one);
  ask(one);
}

/** What a refused stream shows: no rows, and why where it asked one provider. On Auto a product nobody serves is no refusal. */
const refusedTicks = (one: Stream, status: number, body: unknown): Ticks => (one.words.provider === undefined ? NO_TICKS : { ...NO_TICKS, refused: new Refused(`stream/${one.product}`, status, body) });

function frame(header: MarketEvent, arrow: Uint8Array | null): void {
  const one = byId.get(header.id);
  if (!one) return;
  if (header.type === "error") return one.retry.refused(), show(one, refusedTicks(one, header.status, header.error));
  if (header.type === "status") {
    // A status states no HTTP status: a bad ask is 400, as an `error` frame's is.
    if (header.provider === "failed") return one.retry.refused(), show(one, refusedTicks(one, header.code === "bad_ask" ? 400 : 422, { error: header.code ?? "failed", reason: header.error ?? "failed" }));
    // A lapse stands until a frame: a retry's own opening status would blink it.
    if (header.liveness !== "disconnected") {
      one.late = header.liveness === "delayed" ? { provider: typeof header.provider === "string" ? header.provider : null, delay_s: typeof header.delay_s === "number" ? header.delay_s : null } : null;
      one.by = typeof header.provider === "string" ? header.provider : undefined;
      return show(one, { ...one.shown, provider: one.shown.lapsed === null ? one.by : undefined, refused: undefined, delay: delayOf(one, one.shown.rows) });
    }
    one.retry.lapsed();
    return show(one, { rows: one.product === "depth" || one.product === "chains" ? NO_TICKS.rows : one.shown.rows, lapsed: typeof header.error === "string" ? header.error : "disconnected", delay: null, scope: null });
  }
  if (header.type !== "rows" || !arrow) return;
  const table = tableFromIPC(arrow);
  // A chain row decoded as a `get/chains` snapshot's, so it lays over one field for field; a field it states none of is absent.
  const chain = one.product === "chains" ? chainFromArrow(table, one.item) : null;
  const rows = chain?.rows ?? rowsFromArrow(table);
  if (rows.length === 0) return;
  one.retry.framed();
  const held = heldRows(one.product, rows, one.shown.rows);
  show(one, { rows: held, lapsed: null, provider: one.by, delay: delayOf(one, held), scope: one.product === "depth" ? (header.scope ?? null) : null, ...(chain?.snapshot == null ? {} : { at: chain.snapshot }) });
}

/** The stream's delay: its status's, else its newest row's own `delayed` (who unsaid, its `delay_s` where stated). */
function delayOf(one: Stream, rows: ArrowRow[]): Delay | null {
  const row = rows.at(-1);
  if (one.late) return one.late;
  return row?.delayed === true ? { provider: null, delay_s: typeof row.delay_s === "number" ? row.delay_s : null } : null;
}

function opened(): void {
  for (const one of streams.values()) {
    one.retry.stop();
    ask(one);
  }
}

function down(): void {
  for (const one of streams.values()) show(one, NO_TICKS);
}

/** Streams `product` of `item` until the returned stop is called; each `words` its own stream. */
export function watchTicks(product: TickProduct, item: string, words: TickWords = {}): () => void {
  const key = keyOf(product, item, words);
  let one = streams.get(key);
  if (!one) {
    const made: Stream = { id: `t${++ids}`, key, product, item, words, readers: 0, shown: NO_TICKS, late: null, version: 0, retry: retry(() => again(made)) };
    one = made;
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
      held.retry.stop();
      send?.({ type: "unsubscribe", id: held.id });
    });
  };
}

/** What the kernel has streamed of `item`'s `product`, `NO_TICKS` until its first rows. */
export const ticksOf = (product: TickProduct, item: string, words?: TickWords): Ticks => shownOf(keyOf(product, item, words));

const shownOf = (key: string): Ticks => streams.get(key)?.shown ?? NO_TICKS;
const versionOf = (key: string): number | undefined => streams.get(key)?.version;

/** `ticksOf` of each `words`, in order, for the view that shows them: one array until one of them moves; null reads none.
 *  In a pane about `product`, words that name no provider take the pane's pick, and what refuses it is told to the pane. */
export function useTicksEach(product: TickProduct, item: string | null, each: TickWords[]): Ticks[] {
  const at = useContext(PaneSource);
  const pin = pinOn(at, product);
  const pinned = pin === null ? each : each.map((words) => (words.provider === undefined ? { ...words, provider: pin } : words));
  const asked = JSON.stringify(pinned);
  useEffect(() => {
    if (item === null) return;
    const stops = (JSON.parse(asked) as TickWords[]).map((words) => watchTicks(product, item, words));
    return () => stops.forEach((stop) => stop());
  }, [product, item, asked]);
  const shown = useKeyed(wakes, item === null ? "" : pinned.map((words) => keyOf(product, item, words)).join("\n"), versionOf, shownOf);
  // A chain's stream lies over its `get/chains`, which tells the pane its own refusal: rows it served stand with no stream.
  useTold(at, (product !== "chains" && shown.find((one, i) => one.refused && pinned[i] !== each[i])?.refused) || null);
  return shown;
}

/** `ticksOf` for the view that shows it; null reads none. */
export const useTicks = (product: TickProduct, item: string | null, words: TickWords = {}): Ticks => useTicksEach(product, item, [words])[0] ?? NO_TICKS;
