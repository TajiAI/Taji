// Each account's open rows and totals as the kernel pushes them on
// `/ws/market` (`product: "positions"`): one stream per account, however many
// surfaces read it. Every figure is the kernel's decimal text, never computed here.
import type { components } from "@taji/wire";
import { useEffect } from "react";
import { keyedReaders, useKeyed } from "./keyed";
import { market } from "./market";
import type { MarketEvent } from "./socket";

/** A row `<account>/<symbol>`, the account node's `positions` row; a figure the kernel cannot state `null`. */
export type PositionRow = components["schemas"]["Position"] & { account: string };
export type Liveness = components["schemas"]["MarkState"];
/** The totals `<account>/*`: the open rows' unrealized and the account node's `day`. */
export type PositionTotals = { unrealized: string | null; day: Pick<components["schemas"]["Day"], "realized" | "unrealized" | "pnl"> };
/** The open rows of an account, with their totals. */
export type Positions = { rows: PositionRow[]; totals: PositionTotals | null };

/** How a non-live mark is shown beside its price and the P&L off it: the legend status pill's chip (`D` delayed, `!` stale,
 *  `chart/Status.tsx`) and its words. */
export type MarkNote = { liveness: "delayed" | "stale"; chip: "delay" | "problem"; letter: "D" | "!"; words: string };

/** A row's mark as shown: null where it is live or there is none, else its note. */
export function markNote(row: Pick<PositionRow, "liveness">): MarkNote | null {
  if (row.liveness === "delayed") return { liveness: "delayed", chip: "delay", letter: "D", words: "Delayed mark: this P&L is not real-time" };
  if (row.liveness === "stale") return { liveness: "stale", chip: "problem", letter: "!", words: "Stale mark: no live price, this P&L is off the last one held" };
  return null;
}

/** A sum over `rows`' marks is as live as its least live row: stale, else delayed, else null. */
export function marksNote(rows: Pick<PositionRow, "liveness">[]): MarkNote | null {
  const notes = rows.map(markNote);
  return notes.find((note) => note?.liveness === "stale") ?? notes.find((note) => note !== null) ?? null;
}

type Stream = {
  id: string;
  account: string;
  readers: number;
  rows: Map<string, PositionRow>;
  totals: PositionTotals | null;
  /** The next rows frame is every row: a fresh stream's first, so a row closed while the socket was down is gone. */
  whole: boolean;
  /** Undefined until the first rows frame. */
  shown: Positions | undefined;
  /** The kernel's refusal of the stream (its error frame's body), null while it serves or has not answered. */
  refused: unknown;
  /** Stamped from one counter at each change, so a stream unsubscribed and asked again never repeats a version. */
  version: number;
};

const streams = new Map<string, Stream>();
const byId = new Map<string, Stream>();
/** Each account's readers. */
const wakes = keyedReaders("quote");
let stamps = 0;
let ids = 0;
let send: ((msg: object) => void) | null = null;

function ask(one: Stream): void {
  one.whole = true;
  send?.({ type: "stream", id: one.id, product: "positions", accounts: [one.account] });
}

function frame(header: MarketEvent): void {
  const one = byId.get(header.id);
  if (!one) return;
  // A refused stream (an unbound account, a scope the token lacks) shows nothing rather than old figures; the next open asks again.
  if (header.type === "error") {
    one.rows = new Map();
    one.totals = null;
    one.whole = true;
    one.shown = undefined;
    one.refused = header.error ?? `${header.status ?? "refused"}`;
    changed(one);
    return;
  }
  if (header.type !== "rows" || header.view !== "positions") return;
  if (one.whole) {
    one.rows = new Map();
    one.totals = null;
    one.whole = false;
  }
  for (const { id, body } of header.rows as { id: string; body: PositionRow | PositionTotals | null }[]) {
    if (id === `${one.account}/*`) one.totals = body as PositionTotals | null;
    else if (body === null) one.rows.delete(id);
    else one.rows.set(id, body as PositionRow);
  }
  one.shown = { rows: [...one.rows.values()], totals: one.totals };
  one.refused = null;
  changed(one);
}

/** `one` moved: its readers wake once in the next frame. */
function changed(one: Stream): void {
  one.version = ++stamps;
  wakes.moved(one.account);
}

function opened(): void {
  for (const one of streams.values()) ask(one);
}

/** A closed socket's marks are not live: each row shown is stale, its figures as last pushed, until the reopened stream's first frame. */
function down(): void {
  for (const one of streams.values()) {
    if (!one.shown) continue;
    one.shown = { rows: one.shown.rows.map((row) => ({ ...row, liveness: "stale" as const })), totals: one.shown.totals };
    changed(one);
  }
}

/** Streams `account`'s positions until the returned stop is called. */
export function watchPositions(account: string): () => void {
  let one = streams.get(account);
  if (!one) {
    one = { id: `p${++ids}`, account, readers: 0, rows: new Map(), totals: null, whole: true, shown: undefined, refused: null, version: ++stamps };
    streams.set(account, one);
    byId.set(one.id, one);
    send ??= market({ frame, opened, down });
    ask(one);
  }
  one.readers++;
  const held = one;
  return () => {
    held.readers--;
    // A reader that moves to another set of accounts keeps the ones in both: its new set is watched before this runs.
    queueMicrotask(() => {
      if (held.readers > 0 || streams.get(account) !== held) return;
      streams.delete(account);
      byId.delete(held.id);
      send?.({ type: "unsubscribe", id: held.id });
    });
  };
}

/** What the kernel has pushed for `account`, undefined until its first frame. */
export const positionsOf = (account: string): Positions | undefined => streams.get(account)?.shown;

const versionOf = (account: string): number | undefined => streams.get(account)?.version;

/** The kernel's refusal of `account`'s stream (its error frame's body), null while it serves or has not answered; read
 *  beside `usePositions`, whose store wakes on it. */
export const positionsRefusalOf = (account: string): unknown => streams.get(account)?.refused ?? null;

/** Each account's positions, in the order asked, each undefined until the kernel's first frame for it. */
export function usePositions(accounts: string[]): (Positions | undefined)[] {
  const key = accounts.join("\n");
  useEffect(() => {
    const stops = key === "" ? [] : key.split("\n").map(watchPositions);
    return () => stops.forEach((stop) => stop());
  }, [key]);
  return useKeyed(wakes, key, versionOf, positionsOf);
}
