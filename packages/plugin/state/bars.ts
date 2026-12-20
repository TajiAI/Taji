// Live bars, off React and off the query cache: a tick writes one instance
// through `Renderer.setLast`, never a rebuild of every mark. One `/ws/market`
// subscription per wire, whatever a pane asked for and when; a bar heard twice
// replaces the same bucket. A wire's history and status go to its feeds
// (`state/chart.ts`), which hold a pane's rows; a frozen pane's rows are one `get`. A wire's `symbol` is an item,
// `kind:text` (`packages/kit/state/item.ts`), as the kernel takes it.
import type { components } from "@taji/wire";
import { Table, tableFromIPC, type Vector } from "apache-arrow";
import { type Session, sessionWord } from "@taji/kit/state/item";
import { nums } from "@taji/kit/state/arrow";
import { socketGet } from "./get";
import { market } from "./market";
import type { MarketEvent } from "./socket";

/** One bar of a `bars` stream: `closed` once its period has ended. */
export type BarFrame = {
  symbol: string;
  timeframe: string;
  t: number;
  o: number;
  h: number;
  l: number;
  c: number;
  v: number;
  closed: boolean;
};

/** The stretch of history one provider supplied, `[from_utc, to_utc)`. */
export type Segment = components["schemas"]["Segment"];

/** A rate limit a series spends: the provider's login and the scope's `name`, joined to `link/rate_limits`. */
export type Draw = components["schemas"]["Draw"];
/** One of the hub's ranked candidates for a series: `serves` false with the hub's refusal word as `reason`. */
export type Candidate = components["schemas"]["ProviderCandidate"];
/** A provider whose feed is down: its reason, and whether `link/data/reopen` starts it again. */
export type DownProvider = components["schemas"]["DownProvider"];

/** A subscription's `status` frame: where its bars come from and how fresh. */
export type BarStatus = Omit<components["schemas"]["NumberedStatus"], "type" | "id" | "symbol" | "seq" | "liveness" | "prev_close" | "code"> & {
  liveness: string | null;
  prev_close?: string | null;
  code?: string | null;
};

/** What a pane's rows hear of their wire, and the first held bar a reopened socket streams from. */
export type BarFeed = {
  /** `load` on a load's first frame, which replaces what the feed holds; its next frames and a reach's merge. */
  history(rows: BarFrame[], load: boolean): void;
  live(rows: BarFrame[]): void;
  status(status: BarStatus): void;
  from(): number | undefined;
};

type Listener = (bar: BarFrame) => void;
type Wire = { id: string; key: string; symbol: string; timeframe: string; adjustment?: string; session?: Session; provider?: string; heard: Set<Listener>; feeds: Set<BarFeed>; status: BarStatus | null };

/** Whom a `get`'s rows came from and the basis they are on, as its page says; a refusal's tag and the spans the store lacks (`fetch_first`'s `gaps`). */
export type Got = { provider: string | null; adjustment: string | null; code: string | null; gaps: [number, number][] };

/** By `<symbol>:<timeframe>:<adjustment>:<session>:<provider>`, and by the subscription id the kernel names. */
const wires = new Map<string, Wire>();
const byId = new Map<string, Wire>();
let ids = 0;
let send: ((msg: object) => void) | null = null;

function stream(wire: Wire): void {
  const reach = [...wire.feeds].map((feed) => feed.from()).filter((t): t is number => t !== undefined);
  send?.({
    type: "stream",
    id: wire.id,
    product: "bars",
    symbols: [wire.symbol],
    timeframe: wire.timeframe,
    ...(wire.adjustment ? { adjustment: wire.adjustment } : {}),
    ...sessionWord(wire.symbol, wire.session),
    ...(wire.provider ? { provider: wire.provider } : {}),
    ...(reach.length > 0 ? { from: Math.min(...reach) } : {}),
  });
}

/** The wire for the pair, opened when absent; `fresh` when this call opened it. */
function wireOf(symbol: string, timeframe: string, adjustment?: string, session?: Session, provider?: string): { wire: Wire; fresh: boolean } {
  const key = `${symbol}:${timeframe}:${adjustment ?? ""}:${session ?? ""}:${provider ?? ""}`;
  const held = wires.get(key);
  if (held) return { wire: held, fresh: false };
  const wire: Wire = { id: `b${++ids}`, key, symbol, timeframe, adjustment, session, provider, heard: new Set(), feeds: new Set(), status: null };
  wires.set(key, wire);
  byId.set(wire.id, wire);
  // A socket still opening drops this; its `hello` streams every wire.
  send ??= market({ frame: onRows, opened, down });
  stream(wire);
  return { wire, fresh: true };
}

function release(wire: Wire): void {
  if (wire.heard.size > 0 || wire.feeds.size > 0) return;
  wires.delete(wire.key);
  byId.delete(wire.id);
  send?.({ type: "unsubscribe", id: wire.id });
}

/** Hears `symbol`'s `timeframe` on `adjustment`'s basis in `session` (absent, `sessionWord`'s) from `provider` (absent, the hub's ranking) until the returned stop is called. */
export function subscribeBars(symbol: string, timeframe: string, adjustment: string | undefined, session: Session | undefined, provider: string | undefined, onBar: Listener): () => void {
  const { wire } = wireOf(symbol, timeframe, adjustment, session, provider);
  wire.heard.add(onBar);
  return () => {
    wire.heard.delete(onBar);
    release(wire);
  };
}

/** Feeds the pair's history, live rows and status to `feed` until the returned stop is called. */
export function feedBars(symbol: string, timeframe: string, adjustment: string | undefined, session: Session | undefined, provider: string | undefined, feed: BarFeed): () => void {
  const { wire, fresh } = wireOf(symbol, timeframe, adjustment, session, provider);
  wire.feeds.add(feed);
  // A joiner hears no history already sent: streaming again resends it to every feed.
  if (!fresh) stream(wire);
  return () => {
    wire.feeds.delete(feed);
    release(wire);
  };
}

/** `symbol`'s `timeframe` as one `get/bars` read of `query`, its rows or the refusal to `done` once; the stop drops the answer. */
export function getBars(symbol: string, timeframe: string, query: string, done: (rows: BarFrame[] | null, error: string | null, got: Got) => void): () => void {
  return socketGet("bars", query, (table, refusal) => {
    if (refusal) {
      const body = refusal.body as { error?: string; gaps?: { from: number; to: number }[] } | string | null;
      const tagged = typeof body === "object" && body !== null ? body : null;
      const gaps = (tagged?.gaps ?? []).map(({ from, to }): [number, number] => [from, to]);
      return done(null, refusalOf({ error: refusal.body, status: refusal.status }), { provider: null, adjustment: null, code: tagged?.error ?? null, gaps });
    }
    const provider = table.numRows > 0 ? ((table.getChild("provider")?.get(0) as string | null | undefined) ?? null) : null;
    done(framesOf(table, symbol, timeframe), null, { provider, adjustment: table.schema.metadata.get("adjustment") ?? null, code: null, gaps: [] });
  });
}

/** A closed socket's wires are not live: each feed hears its last status, now `disconnected`, until the reopened stream's own. */
function down(): void {
  for (const wire of wires.values()) {
    const { status } = wire;
    if (status) for (const feed of wire.feeds) feed.status({ ...status, liveness: "disconnected" });
  }
}

/** Every open streams each wire afresh, from its feeds' first held bar: a reopen lost them. */
function opened(): void {
  for (const wire of wires.values()) stream(wire);
  for (const wire of styledWires.values()) streamStyled(wire);
}

// A chart style's rows, the kernel's.

/** A chart style's words as `/ws/market`'s `stream` and `get/bars` take them: `box` the view's `box_size`. */
export type StyleWords = { style: string; box?: string; reversal?: number; lines?: number; one_step_back?: boolean };

/** A styled row: a brick style's `n` (its index from the series' first), `up` and Point & figure's `back` beside the bar. */
export type StyledFrame = BarFrame & { n?: number; up?: boolean; back?: number };

/** What a styled subscription's rows hear: `history` a frame of the whole series, oldest first; `from` the rows from `n` on. */
export type StyledFeed = {
  rows(frames: StyledFrame[], at: { history: true } | { from: number }): void;
  /** The stream is asked again (a reopen, another reader): the kernel sends the whole series afresh, from `n` 0. */
  restart(): void;
  /** The refusal that ended the subscription (`too_many_rows`), in the kernel's words. */
  refused(reason: string): void;
};

type StyledWire = { id: string; key: string; symbol: string; timeframe: string; adjustment?: string; session?: Session; provider?: string; words: StyleWords; feeds: Set<StyledFeed> };
const styledWires = new Map<string, StyledWire>();
const styledById = new Map<string, StyledWire>();

/** The `stream` and `get/bars` words of a style, each set one. */
export const styleQuery = (words: StyleWords): Record<string, string | number | boolean> =>
  Object.fromEntries(Object.entries(words).filter(([, value]) => value !== undefined)) as Record<string, string | number | boolean>;

function streamStyled(wire: StyledWire): void {
  for (const feed of wire.feeds) feed.restart();
  send?.({
    type: "stream",
    id: wire.id,
    product: "bars",
    symbols: [wire.symbol],
    timeframe: wire.timeframe,
    ...(wire.adjustment ? { adjustment: wire.adjustment } : {}),
    ...sessionWord(wire.symbol, wire.session),
    ...(wire.provider ? { provider: wire.provider } : {}),
    ...styleQuery(wire.words),
  });
}

/** Feeds the pair's rows in `words`' style to `feed` until the returned stop is called; one subscription per pair and style. */
export function feedStyled(symbol: string, timeframe: string, adjustment: string | undefined, session: Session | undefined, provider: string | undefined, words: StyleWords, feed: StyledFeed): () => void {
  const key = `${symbol}:${timeframe}:${adjustment ?? ""}:${session ?? ""}:${provider ?? ""}:${JSON.stringify(styleQuery(words))}`;
  let wire = styledWires.get(key);
  if (!wire) {
    wire = { id: `s${++ids}`, key, symbol, timeframe, adjustment, session, provider, words, feeds: new Set() };
    styledWires.set(key, wire);
    styledById.set(wire.id, wire);
    send ??= market({ frame: onRows, opened, down });
  }
  const held = wire;
  held.feeds.add(feed);
  // Streamed for every feed, so a joiner hears the whole series again.
  streamStyled(held);
  return () => {
    held.feeds.delete(feed);
    if (held.feeds.size > 0) return;
    styledWires.delete(held.key);
    styledById.delete(held.id);
    send?.({ type: "unsubscribe", id: held.id });
  };
}

/** A refusal frame's words: its `reason`, else its `error`, else its status. */
function refusalOf(header: { [field: string]: unknown }): string {
  const body = header.error as { error?: string; reason?: string } | string | null;
  return typeof body === "string" ? body : (body?.reason ?? body?.error ?? `status ${String(header.status)}`);
}

/** A styled subscription's rows or refusal to its feeds. */
function onStyled(wire: StyledWire, header: MarketEvent, arrow: Uint8Array | null): void {
  if (header.type === "error") {
    for (const feed of wire.feeds) feed.refused(refusalOf(header));
    return;
  }
  // Its status is the pair's, which the pane's time wire carries.
  if (header.type !== "rows") return;
  const rows = arrow && arrow.length > 0 ? framesOf(arrow, wire.symbol, wire.timeframe) : [];
  const at = header.history === true ? ({ history: true } as const) : typeof header.from === "number" ? { from: header.from } : null;
  if (at) for (const feed of wire.feeds) feed.rows(rows, at);
}

/** A UTC microsecond column's every row in seconds, off each chunk's values in place: exact for a whole second, as a bar's start is. */
function seconds(column: Vector): Float64Array {
  const out = new Float64Array(column.length);
  let row = 0;
  for (const data of column.data) for (const micros of data.values as BigInt64Array) out[row++] = Number(micros) / 1e6;
  return out;
}

/** A Bool column's every row, null false, off each chunk's bits in place: `get` per row wraps a visitor call. */
function flags(column: Vector): Uint8Array {
  const out = new Uint8Array(column.length);
  let row = 0;
  for (const data of column.data) {
    const bits = data.values as Uint8Array;
    for (let i = 0; i < data.length; i++, row++) {
      const bit = data.offset + i;
      out[row] = (data.nullCount === 0 || data.getValid(i)) && bits[bit >> 3]! & (1 << (bit & 7)) ? 1 : 0;
    }
  }
  return out;
}

/** A bars batch's rows as numbers, prices and volume Decimal128: a stream's (with `closed`) or a `get`'s page (every row closed). */
function framesOf(arrow: Uint8Array | Table, symbol: string, timeframe: string): StyledFrame[] {
  const table = arrow instanceof Table ? arrow : tableFromIPC(arrow);
  // A bodiless answer (`new Table()`, get.ts) has no columns to read.
  if (table.numRows === 0) return [];
  const column = (name: string) => table.getChild(name);
  const [start, open, high, low, close, volume] = ["start_dt", "open", "high", "low", "close", "volume"].map((name) => column(name)!);
  const closed = column("closed");
  // A brick style's columns (`get/bars`' styled schema): absent on time bars and Heikin Ashi.
  const [n, up, back] = [column("n"), column("up"), column("back")];
  const [o, h, l, c, v] = [open, high, low, close, volume].map(nums);
  const t = seconds(start);
  const levels = back && nums(back);
  const shut = closed && flags(closed);
  const count = table.numRows;
  const rows: StyledFrame[] = new Array(count);
  for (let i = 0; i < count; i++) {
    const row: StyledFrame = {
      symbol,
      timeframe,
      t: t[i]!,
      o: o![i]!,
      h: h![i]!,
      l: l![i]!,
      c: c![i]!,
      v: Number.isNaN(v![i]) ? 0 : v![i]!,
      closed: shut ? shut[i] === 1 : true,
    };
    if (n) row.n = Number(n.get(i) as bigint | number);
    if (up) row.up = up.get(i) as boolean;
    if (levels && !Number.isNaN(levels[i])) row.back = levels[i];
    rows[i] = row;
  }
  return rows;
}

/** A subscription's frames: history and live rows, each live row to the wire's listeners, and status, to its feeds; a `get`'s answer to its asker. */
export function onRows(header: MarketEvent, arrow: Uint8Array | null): void {
  const id = header.id;
  const styledWire = styledById.get(id);
  if (styledWire) return onStyled(styledWire, header, arrow);
  const wire = byId.get(id);
  if (!wire) return;
  if (header.type === "error") {
    // A refused ask, a pin to a provider not linked among them (422 `not_linked`), is the pair's status: its words and tag.
    const body = header.error as { error?: string } | string | null;
    const code = typeof body === "string" ? body : (body?.error ?? null);
    const status: BarStatus = { provider: null, liveness: null, delay_s: null, last_tick_utc: null, session: null, adjusted: null, error: refusalOf(header), code };
    wire.status = status;
    for (const feed of wire.feeds) feed.status(status);
    return;
  }
  if (header.type === "status") {
    // Each wire streams one symbol, so its id names the pair the status's `symbol` does.
    const { type: _type, seq: _seq, id: _id, symbol: _symbol, ...status } = header;
    wire.status = status as BarStatus;
    for (const feed of wire.feeds) feed.status(wire.status);
    return;
  }
  if (header.type !== "rows" || !arrow) return;
  const rows = framesOf(arrow, wire.symbol, wire.timeframe);
  if (header.history === true) {
    for (const feed of wire.feeds) feed.history(rows, header.load === true);
    return;
  }
  for (const bar of rows) for (const hear of wire.heard) hear(bar);
  for (const feed of wire.feeds) feed.live(rows);
}
