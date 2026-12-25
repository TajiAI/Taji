// The DOM's arithmetic: the kernel's folded `depth` rows as a size per price, the rows shown around a centre, and the
// price a row's bar places at.
import { size } from "@taji/kit/book/rows";
import { orderTick, type Spec } from "@taji/kit/chart/instrument";
import type { ArrowRow } from "@taji/kit/state/rows";
import { decimalsOf } from "@taji/kit/trade/ticks";

export type Book = { bids: Map<number, number>; asks: Map<number, number> };

/** A row's size as its narrow column holds it: `2.2K`; under one, to four decimals. */
export const sizeText = (n: number): string => (n >= 1 || n === 0 ? size(n) : n < 0.0001 ? "<0.0001" : String(Number(n.toFixed(4))));

/** A price on the tick grid, rid of float residue so it keys a Map. */
export const snap = (px: number, tick: number) => Number((Math.round(px / tick) * tick).toFixed(10));

/** The zoom: the ticks one row holds, − and + a step along it. */
export const ZOOM = [1, 2, 5, 10, 25, 50, 100] as const;

/** The step `by` from `per` along `ZOOM`, held at its ends; a `per` off the list starts from 1. */
export function zoomed(per: number, by: 1 | -1): number {
  const at = Math.max(0, ZOOM.indexOf(per as (typeof ZOOM)[number]));
  return ZOOM[Math.min(ZOOM.length - 1, Math.max(0, at + by))]!;
}

/** A pane's zoom in `taji.dom`, which keeps each DOM's own by place: its step off `ZOOM`, else 1. */
export function perOf(kept: Record<string, unknown>, place: string): number {
  const per = kept[place];
  return typeof per === "number" && (ZOOM as readonly number[]).includes(per) ? per : 1;
}

/** `taji.dom` with `place`'s zoom at `per`, every other place's kept. */
export const keptPer = (kept: Record<string, unknown>, place: string, per: number) => ({ ...kept, [place]: per });

/** A wheel's travel not yet a whole row, and when it last turned (ms). */
export type Rolled = { px: number; at: number };
/** A wheel still for this long starts a new turn: a trackpad's own events come a frame apart. */
const PAUSE_MS = 200;

/** `deltaY` more travel at `at` ms: the whole `height` rows it moves, down positive, and the remainder kept for the
 *  next turn, which a reversal or a pause drops. */
export function rolled(was: Rolled, deltaY: number, at: number, height: number): Rolled & { rows: number } {
  const kept = at - was.at > PAUSE_MS || was.px * deltaY < 0 ? 0 : was.px;
  const rows = Math.trunc((kept + deltaY) / height);
  return { px: kept + deltaY - rows * height, at, rows };
}

/** The price `k` ticks above zero, as `snap` keys it. */
const priceAt = (k: number, tick: number) => snap(k * tick, tick);

/** The row holding `px` at `per` ticks a row: its lowest price, on the grid of `per`-tick multiples. */
export const rowOf = (px: number, tick: number, per: number) => priceAt(Math.floor(Math.round(px / tick) / per) * per, tick);

/** The price a row's bar places at: the row's edge nearest the market for its side, a buy's its top, a sell's its foot. */
export const edge = (row: number, tick: number, per: number, side: "buy" | "sell") => (side === "buy" ? priceAt(Math.round(row / tick) + per - 1, tick) : row);

/**
 * The kernel's folded `depth` rows (`ticks` a row, `level` best first) as a size per price a side, each as served: one
 * row a price, none summed here. A row with no side, price or size is none.
 */
export function served(rows: ArrowRow[], tick: number): Book {
  const held: Book = { bids: new Map(), asks: new Map() };
  for (const { side, price, size } of rows) {
    const to = side === "bid" ? held.bids : side === "ask" ? held.asks : null;
    if (to === null || price == null || size == null) continue;
    const [px, n] = [Number(price), Number(size)];
    if (Number.isFinite(px) && Number.isFinite(n)) to.set(snap(px, tick), n);
  }
  return held;
}

const FEEDS = ["behind", "stale", "lost"] as const;

/**
 * The book's feed state off its rows: the worst `feed` any row carries (`lost` over `stale` over `behind`), null for a
 * live book, and `confirmed`, the newest the vendor confirmed it, in ms; null where no row says.
 */
export function bookFeed(rows: ArrowRow[]): { feed: (typeof FEEDS)[number] | null; confirmed: number | null } {
  let worst = -1;
  let confirmed: number | null = null;
  for (const { feed, confirmed: at } of rows) {
    worst = Math.max(worst, FEEDS.indexOf(feed as (typeof FEEDS)[number]));
    const ms = at == null ? NaN : Number(at) / 1e6;
    if (Number.isFinite(ms) && (confirmed === null || ms > confirmed)) confirmed = ms;
  }
  return { feed: worst < 0 ? null : FEEDS[worst]!, confirmed };
}

/**
 * The DOM's tick and decimals: the instrument's served tick; a pair with none (Alpaca prices to 1e-9 and names
 * none) steps by the cent at $1 and over, and under it at four significant figures, so a sub-dollar coin still
 * ladders on distinct rows.
 */
export function domTick(spec: Spec, digits: number, last: number | null): { tick: number; digits: number } {
  if (spec.tick !== null || spec.class !== "crypto") return { tick: orderTick(spec, digits, last ?? 0), digits };
  const tick = last !== null && last > 0 && last < 1 ? Number(`1e${Math.floor(Math.log10(last)) - 3}`) : 0.01;
  return { tick, digits: decimalsOf(tick) };
}

/** A symbol's DOM quantity until one is typed for it: an equity's 1, else the instrument's minimum. */
export const startQty = (spec: Spec) => (spec.class === "equity" ? "1" : (spec.min_qty ?? "1"));

/** The DOM's quantity on `symbol`: what was typed for it this session, else `startQty`. */
export const qtyOf = (typed: Record<string, string>, symbol: string, spec: Spec) => typed[symbol] ?? startQty(spec);

/**
 * `n` rows of `per` ticks around `center`, highest first, the centre's row in the middle; a row at or under zero is
 * none. A row past the book's deepest level is still a row: drawn empty, never invented.
 */
export function ladder(center: number, tick: number, per: number, n: number): number[] {
  const mid = Math.floor(Math.round(center / tick) / per);
  const above = Math.max(Math.floor((n - 1) / 2), n - Math.max(0, Math.min(n, mid)));
  return Array.from({ length: n }, (_, i) => priceAt((mid + above - i) * per, tick)).filter((px) => px > 0);
}
