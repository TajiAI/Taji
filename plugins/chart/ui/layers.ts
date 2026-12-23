// A chart's plugin layers (docs/plugins/layer.md): a layer binding's `reads[0]` read over the view's window, folded by the
// kernel to its zoom's step, streamed on `/ws/market` where some source reads it live and held column-oriented,
// its stock or custom builder run again only when its rows, its style or the view's 2x LOD bucket change, its optional WGSL
// shader module fetched once per plugin version and judged against the GPU-time budget, and its shapes mapped from UTC ms to
// the fractional bar index the renderer draws on.
import { DataType, tableFromIPC, type Field, type Table } from "apache-arrow";
import { rowsFromArrow } from "@taji/plugin";
import { market } from "@taji/plugin/window";
import { buffers, cellText, judge, NO_ROW, NOT_RECORDED, OUT_OF_BOOK, pluginUrl, put, shadeInputs, styleInputs, viewOf, type Ask, type Buffers, type Builder, type Input, type Judge, type Mark, type Rows, type ShaderModule, type Shapes, type Unit } from "@taji/plugin/layer";
import type { BoxTexts, LayerShader } from "./draw";
import { intradaySeconds } from "./sync";
import type { Readiness } from "@taji/kit/connections/readiness";

/** A `/ws/market` frame, as `market` hands it. */
type Header = Parameters<Parameters<typeof market>[0]["frame"]>[0];

/** `window` a layer's windowed read's span (`WindowAsk`): its rows at or past its `to` are dropped; one before its `from` stays, the kernel's as-of row.
 *  With `refresh` the read is never streamed (the kernel streams no `grid=range`): its span is re-read every `refresh` s, or read once where null. */
export type LayerRead = { product: string; query: string; window?: { from: number; to: number | null }; refresh?: number | null };
/** A pane's loaded span, UTC s, `to` exclusive. */
export type Span = { from: number; to: number };
/** A feature product's shape (`ProductShape`): what one row is; a `marks` row is one event, the rest one instant. */
export type Shape = "values" | "profile" | "cells" | "marks";
/** What a layer's read is: its product's shape, its declared column names, whether some source streams it (its layer row's `streams`), `span` (ms) where it declares an int word `span_ms`, the narrowest columns it can be read at and its default, and `piece` its `piece_s`, the longest span one `history` call is asked (with `span`, that many columns at its default `span_ms`, whatever step is asked), and `row` whether it declares a float word `row`, the price its rows span. */
export type Kind = { shape: Shape; columns: readonly string[]; streams: boolean; span?: { min: number; default: number }; piece?: number; row?: boolean };
export type Slot = "behind" | "above" | "dock" | "main" | "foot";
/** One `[[ui.layers]]` row of `GET /read/plugins`, with what it needs on each class it reads. `future`: its rows lie past now, so its read runs to the view's right edge; `bars`: its read folds onto the chart's bars; `height`: a `foot` layer's band, CSS px; `streams`: some source reads its product live. */
export type LayerDecl = { id: string; label: string; product: string; renderer: string; shader?: string | null; slot: Slot; future?: boolean; bars?: boolean; height?: number | null; streams: boolean; style?: { name: string; default: unknown }[]; marks?: Mark[]; readiness?: Readiness };
/** A `GET /read/plugins` row, as far as a layer reads it. */
export type PluginRow = { id: string; name?: string; source?: string; version?: string; layers?: LayerDecl[]; products?: { product: string; shape?: Shape | null; model?: string | null; piece_s?: number | null; words?: { name: string; type: string; default: unknown; min?: number | null }[]; columns: { name: string; unit?: Unit; estimated?: boolean }[] }[] };
export type Style = Input<unknown>["style"];

/** Whether a product declares a float word `row`. */
export const rowOf = (words: NonNullable<NonNullable<PluginRow["products"]>[number]["words"]> | undefined): boolean => !!words?.some((each) => each.name === "row" && each.type === "float");

/** A product's `Kind.span` (ms): its int word `span_ms`'s `min` and `default`, undefined without that word. */
export function spanOf(words: NonNullable<NonNullable<PluginRow["products"]>[number]["words"]> | undefined): Kind["span"] {
  const word = words?.find((each) => each.name === "span_ms" && each.type === "int");
  return word && typeof word.min === "number" && typeof word.default === "number" ? { min: word.min, default: word.default } : undefined;
}

export const BUILD_CAP_MS = 50;
/** How long a series or a layer may hold no rows before the chart says it is loading. */
export const LOADING_MS = 100;
export const SHADER_DETAIL_MAX = 120;
export const SHADER_CAP = 4;
export const PHONE_CUSTOM_REASON = "custom layers draw in Taji's window only";

/** A layer's plugin: its definition's namespace, the catalog's and legend's badge. */
export const pluginOf = (definition: string) => definition.split(".")[0]!;
/** A layer's word within its plugin (`taji-gex.profile` → `profile`). */
export const layerWord = (definition: string) => definition.slice(pluginOf(definition).length + 1);
/** A custom builder's name from `renderer` (`ui/<name>.js` → `<name>`), null otherwise. */
export const customName = (renderer: string): string | null => {
  const m = /^ui\/([\w-]+)\.js$/.exec(renderer);
  return m && m[1] !== "index" ? m[1]! : null;
};
/** What a layer's legend row says while it waits: what the kernel's sentence (`Ready: option chains from Yahoo Finance`) says it reads. */
export const readingText = (sentence: string | undefined): string => `Reading ${/Ready: (.+)/.exec(sentence ?? "")?.[1] ?? "its data"}…`;
/** Legend `!` text for a build that took or is taking more than `BUILD_CAP_MS`. */
export const slowBuildText = (ms: number): string => `built in ${Math.round(ms)} ms; the cap is ${BUILD_CAP_MS} ms`;

// The stream: one per read however many panes draw it, its rows merged by time over the rows its reads hold across the pane's
// span (a final row replaces a `forming` one at its instant, never the reverse, and of two final rows the held one stays; a
// `marks` event is a row of its own), held in column buffers that an append or a rewrite of the last row writes in place.

/**
 * `from` the earliest span read, null before one. A `marks` read keeps `history` (the span reads) and `live` (the stream and the
 * reopen reads) apart, `echo` the reopen reads' rows the stream may yet deliver again; `rows` is what is drawn, `cols` its buffers.
 */
type Held = { id: string; read: LayerRead; readers: number; kind: Kind; rows: Record<string, unknown>[]; history: Record<string, unknown>[]; live: Record<string, unknown>[]; echo: Record<string, unknown>[]; numeric: Set<string>; lists: Set<string>; strings: Set<string>; cols: Buffers | null; epoch: number; shown: LayerData; from: number | null; said: number | null };
/**
 * A read's rows as the builders take them, null before the first; `waiting` whether its first span read is `LOADING_MS` old with no answer
 * and no row; `refused` the kernel's words for a refused read or stream;
 * `shut` whether the stream's last status said its feed is disconnected (shut or lapsed) and no row has come since;
 * `delay` the seconds the newest held row says it runs late (`delayed`, `delay_s`), else those its last status said (`liveness: "delayed"`),
 * null after any other status;
 * `tape` the provider whose prints the newest held row counts and `sampled` whether that tape is a sample, null and false where it says neither;
 * `knowable` the newest held row's `knowable_utc`, UTC s, null with no rows; `pace` the median gap between the last 8 held rows' `knowable_utc`, s, null under 3 rows;
 * `read` the UTC ms span its answered reads cover, null before one; `epoch` moves on every change but an append or a rewrite of
 * the last row, so rows under one epoch are those a build had, with rows after them.
 */
export type LayerData = { columns: Rows | null; waiting: boolean; refused: string | null; shut: boolean; delay: number | null; tape: string | null; sampled: boolean; knowable: number | null; pace: number | null; read: { from: number; to: number } | null; epoch: number };
const NONE: LayerData = { columns: null, waiting: false, refused: null, shut: false, delay: null, tape: null, sampled: false, knowable: null, pace: null, read: null, epoch: 0 };

/** The seconds `row` says it runs late, where it says it is `delayed`; else null. */
const lateOf = (row: Record<string, unknown> | undefined): number | null => (row?.delayed === true && Number.isFinite(Number(row.delay_s)) ? Number(row.delay_s) : null);

/** The median gap between the last 8 rows' `knowable_utc`, null under 3 rows or with a row that has none. */
function paceOf(rows: Record<string, unknown>[]): number | null {
  const last = rows.slice(-8).map((r) => Number(r.knowable_utc));
  if (last.length < 3 || last.some((k) => !Number.isFinite(k))) return null;
  const gaps = last.slice(1).map((k, i) => k - last[i]!).sort((a, b) => a - b);
  const mid = gaps.length >> 1;
  return gaps.length % 2 ? gaps[mid]! : (gaps[mid - 1]! + gaps[mid]!) / 2;
}

const streams = new Map<string, Held>();
const byId = new Map<string, Held>();
/** Each held read not yet answered, by its `get` id, asked again at every open: a reopen loses it. `bound` a reopen's read's: the newest instant held when it was asked, UTC ms; `older` the pieces a pieced read asks after it, newest first. */
const reading = new Map<string, { one: Held; product: string; query: string; span: Span; bound?: number; older: Span[] }>();
const watching = new Set<() => void>();
/** Each refreshed read's timer, by its id. */
const refreshing = new Map<string, ReturnType<typeof setInterval>>();
let ids = 0;
let version = 0;
let send: ((msg: object) => void) | null = null;

const keyOf = (read: LayerRead) => `${read.product}?${read.query}${read.window ? `@${read.window.from}:${read.window.to ?? ""}` : ""}${read.refresh !== undefined ? `~${read.refresh}` : ""}`;

/** The `/ws/market` ask for `read`: its `symbols` split, every other query word beside them as the kernel's stream takes it. */
export function askOf(read: LayerRead, id: string): Record<string, unknown> {
  const { symbols = "", ...words } = Object.fromEntries(new URLSearchParams(read.query));
  return { type: "stream", id, product: read.product, symbols: symbols.split(","), ...words };
}

const isNumber = (type: DataType) => DataType.isInt(type) || DataType.isFloat(type) || DataType.isDecimal(type);
const NUMBERED = (field: Field) => isNumber(field.type) || (DataType.isList(field.type) && isNumber(field.type.children[0]!.type));
const STRUNG = (field: Field) => DataType.isUtf8(field.type) || DataType.isLargeUtf8(field.type);

const at = (row: Record<string, unknown>) => Number(row.ts_ms ?? Number(row.ts_utc) * 1000);
const forming = (row: Record<string, unknown>) => row.forming === true;

/** The index of the row at instant `t` in `rows` (oldest first), or -1. */
function indexAt(rows: Record<string, unknown>[], t: number): number {
  let [lo, hi] = [0, rows.length];
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (at(rows[mid]!) < t) lo = mid + 1;
    else hi = mid;
  }
  return lo < rows.length && at(rows[lo]!) === t ? lo : -1;
}

/** `held` with `next` merged in by `ts_utc` (`ts_ms` where served), oldest first; a row at a held time replaces it only where that one is `forming`. */
export function merged(held: Record<string, unknown>[], next: Record<string, unknown>[]): Record<string, unknown>[] {
  const byTime = new Map(held.map((row) => [at(row), row]));
  for (const row of next) {
    const was = byTime.get(at(row));
    if (!was || forming(was)) byTime.set(at(row), row);
  }
  return [...byTime.entries()].sort(([a], [b]) => a - b).map(([, row]) => row);
}

/**
 * `rows` less one for each row of `against` equal to it, so two real equal events stay two. `marks` events are equal in every
 * declared column: two reads of one event agree there, the kernel's own columns (`recorded` and the like) differing between them.
 */
function unmatched(rows: Record<string, unknown>[], against: Record<string, unknown>[], kind: Kind): Record<string, unknown>[] {
  const keyed = (row: Record<string, unknown>) => JSON.stringify(kind.columns.map((name) => row[name]), (_, v) => (typeof v === "bigint" ? `${v}n` : v));
  const standing = new Map<string, number>();
  for (const row of against) standing.set(keyed(row), (standing.get(keyed(row)) ?? 0) + 1);
  return rows.filter((row) => {
    const key = keyed(row);
    const n = standing.get(key) ?? 0;
    if (n > 0) standing.set(key, n - 1);
    return n === 0;
  });
}

/** A `marks` read's events, oldest first: every `live` row and each `history` row no live row stands for (`unmatched`). */
export const overlaid = (history: Record<string, unknown>[], live: Record<string, unknown>[], kind: Kind): Record<string, unknown>[] =>
  [...unmatched(history, live, kind), ...live].sort((a, b) => at(a) - at(b));

function wake(): void {
  version++;
  for (const hear of watching) hear();
}

/** A plugin's refusal as the kernel relays it, `<id>: <status> <code>: <the plugin's words>`. */
const RELAYED = /^[\w-]+: \d{3} \w+: /;

/** What `header` says of a stream's refusal: the words of an `error` frame or of a `status` carrying an `error` (refused or lapsed), a plugin's its own alone, null from a `status` without one, undefined from any other frame. */
export function refusedBy(header: Header): string | null | undefined {
  if (header.type !== "error" && header.type !== "status") return undefined;
  const error = header.error as { reason?: string; error?: string } | string | undefined;
  if (header.type === "status" && !error) return null;
  return (typeof error === "string" ? error : (error?.reason ?? error?.error ?? "refused")).replace(RELAYED, "");
}

function refuse(one: Held, refused: string | null, shut = one.shown.shut, said = one.said): void {
  one.said = said;
  const delay = lateOf(one.rows.at(-1)) ?? said;
  if (refused === one.shown.refused && shut === one.shown.shut && delay === one.shown.delay) return;
  one.shown = { ...one.shown, waiting: one.shown.waiting && !refused, refused, shut, delay };
  wake();
}

/** `one`'s first read has had `LOADING_MS`: it waits where nothing answered it. */
function waited(one: Held): void {
  if (one.shown.read || one.shown.columns || one.shown.refused) return;
  one.shown = { ...one.shown, waiting: true };
  wake();
}

/**
 * `table`'s rows into `one`, streamed or read over `span` (`bound` a reopen's read's): rows past the newest held append and a
 * rewrite of the newest writes in place; any other change, or a new column, rebuilds the buffers under a new epoch.
 */
function take(one: Held, table: Table | null, span: Span | null, bound?: number): void {
  if (!span && !table?.numRows) return;
  let whole = !one.cols;
  for (const field of table?.schema.fields.filter((f) => NUMBERED(f) || STRUNG(f)) ?? []) {
    const names = STRUNG(field) ? one.strings : DataType.isList(field.type) ? one.lists : one.numeric;
    if (!names.has(field.name)) (names.add(field.name), (whole = true));
  }
  const win = one.read.window;
  const rows = (table ? rowsFromArrow(table) : []).filter((row) => !win || win.to === null || at(row) < win.to * 1000);
  /** The first row written in place, past the last where none is. */
  let first = one.rows.length;
  if (one.kind.shape !== "marks") {
    const under: Record<string, unknown>[] = [];
    for (const row of rows) {
      const newest = one.rows.at(-1);
      if (!newest || at(row) > at(newest)) one.rows.push(row);
      else if (at(row) === at(newest)) {
        if (!forming(newest)) continue;
        one.rows[one.rows.length - 1] = row;
        first = Math.min(first, one.rows.length - 1);
      } else {
        const k = indexAt(one.rows, at(row));
        if (k < 0 || forming(one.rows[k]!)) under.push(row);
      }
    }
    if (under.length > 0) (one.rows = merged(one.rows, under)), (whole = true);
  } else if (span && bound === undefined) {
    // A read answers its whole span again, so it replaces the history it covers.
    one.history = [...one.history.filter((row) => at(row) < span.from * 1000 || at(row) >= span.to * 1000), ...rows];
    one.rows = overlaid(one.history, one.live, one.kind);
    whole = true;
  } else {
    // A stream takes only events after its ask, so its rows append unmatched but for a reopen's read's rows it delivers again. That
    // read's rows from its bound on count once against the rows held there: those before the ask and those streamed since.
    let fresh = rows;
    if (bound !== undefined) {
      let k = one.rows.length;
      while (k > 0 && at(one.rows[k - 1]!) >= bound) k--;
      fresh = unmatched(rows.filter((row) => at(row) >= bound), one.rows.slice(k), one.kind);
      one.echo.push(...fresh);
    } else if (one.echo.length > 0 && rows.length > 0) {
      fresh = unmatched(rows, one.echo, one.kind);
      // The stream runs in time order: an echo row before its newest is one it will never deliver.
      one.echo = unmatched(one.echo, rows, one.kind).filter((row) => at(row) >= at(rows.at(-1)!));
    }
    for (const row of fresh) {
      one.live.push(row);
      if (one.rows.length > 0 && at(row) < at(one.rows.at(-1)!)) whole = true;
      one.rows.push(row);
    }
    if (whole) one.rows = overlaid(one.history, one.live, one.kind);
  }
  const changed = whole || first < one.rows.length;
  if (whole) (one.cols = buffers(one.rows, one.numeric, one.lists, one.strings)), one.epoch++;
  else for (let k = first; k < one.rows.length; k++) put(one.cols!, k, one.rows[k]!);
  const was = one.shown.read;
  const read = span ? { from: Math.min(was?.from ?? Infinity, span.from * 1000), to: Math.max(was?.to ?? -Infinity, span.to * 1000) } : was;
  if (!changed && !span) return;
  const last = one.rows.at(-1);
  const newest = Number(last?.knowable_utc);
  one.shown = { waiting: false, columns: changed || !one.shown.columns ? viewOf(one.cols!) : one.shown.columns, refused: span ? one.shown.refused : null, shut: span ? one.shown.shut : false, delay: lateOf(last) ?? one.said, tape: typeof last?.tape === "string" ? last.tape : null, sampled: last?.sampled === true, knowable: Number.isFinite(newest) ? newest : null, pace: paceOf(one.rows), read, epoch: one.epoch };
  wake();
}

function frame(header: Header, arrow: Uint8Array | null): void {
  const got = reading.get(String(header.id));
  if (got) return answered(String(header.id), got, header, arrow);
  const one = byId.get(String(header.id));
  if (!one) return;
  const refused = refusedBy(header);
  if (refused !== undefined) {
    if (header.type !== "status") return refuse(one, refused, false);
    return refuse(one, refused, header.liveness === "disconnected", header.liveness === "delayed" ? Number(header.delay_s) : null);
  }
  if (header.type !== "rows" || !arrow || arrow.length === 0) return;
  take(one, tableFromIPC(arrow), null);
}

/** A held read's answer on the stream's socket: its rows beneath the streamed ones, then its next older piece asked; or its refusal on the legend row, which ends a pieced walk. */
function answered(id: string, { one, span, bound, older }: NonNullable<ReturnType<typeof reading.get>>, header: Header, arrow: Uint8Array | null): void {
  if (header.type !== "rows" && header.type !== "error") return;
  reading.delete(id);
  if (byId.get(one.id) !== one) return;
  if (header.type === "error") return refuse(one, refusedBy(header) ?? "refused");
  take(one, arrow && arrow.length > 0 ? tableFromIPC(arrow) : null, span, bound);
  if (older.length > 0) ask(one, older[0]!, undefined, older.slice(1));
}

/** The seconds one slice of `query`'s read spans: its `every` (1 s under a second), else its bars' timeframe, else 1 s. */
function stepIn(query: URLSearchParams): number {
  const every = Number(query.get("every"));
  return every > 0 ? Math.max(every, 1) : (intradaySeconds(query.get("timeframe") ?? "") ?? 1);
}

/**
 * `span` cut on the UTC grid of the smallest multiple of `query`'s step at least a piece, newest first, so no slice is split
 * between two reads (D1.3: each meets the kernel's walk of one `piece_s` piece). A piece is `piece` s, or with `kind.span` `piece`
 * columns at the step: `piece` s counted at the default `span_ms`.
 */
function piecesOf(span: Span, kind: Kind, query: URLSearchParams): Span[] {
  const step = stepIn(query);
  const seconds = kind.span ? (kind.piece! * step * 1000) / kind.span.default : kind.piece!;
  const size = Math.ceil(seconds / step) * step;
  const pieces: Span[] = [];
  for (let to = span.to; to > span.from; ) {
    const from = Math.max(span.from, Math.ceil(to / size - 1) * size);
    pieces.push({ from, to });
    to = from;
  }
  return pieces;
}

/** `one`'s read over `span` with its stream's words, a `get` on the stream's own socket as an agent's `GET /get/<product>`:
 *  an open span would skip the store. A product that declares `piece_s` is read in pieces, newest first, one at a time, a reopen's read (`bound`) whole. */
function readOver(one: Held, span: Span, bound?: number): void {
  const pieces = one.kind.piece && bound === undefined && !new URLSearchParams(one.read.query).has("grid") ? piecesOf(span, one.kind, new URLSearchParams(one.read.query)) : [span];
  ask(one, pieces[0] ?? span, bound, pieces.slice(1));
}

function ask(one: Held, span: Span, bound: number | undefined, older: Span[]): void {
  const query = new URLSearchParams(one.read.query);
  query.set("from", String(span.from));
  query.set("to", String(span.to));
  const id = `g${++ids}`;
  const got = { one, product: one.read.product, query: query.toString(), span, bound, older };
  reading.set(id, got);
  send?.({ type: "get", id, product: got.product, query: got.query });
}

/** Every stream and unanswered read asked again, and each held read from its newest `ts_utc` (what `from` selects on) to now or its window's end, for the rows the closed socket missed. */
function opened(): void {
  for (const [id, ask] of reading) send?.({ type: "get", id, product: ask.product, query: ask.query });
  for (const one of streams.values()) {
    // A history-only product, or a read re-read on its timer, is never streamed.
    if (!one.kind.streams || one.read.refresh !== undefined) continue;
    send?.(askOf(one.read, one.id));
    const newest = one.rows.at(-1);
    const to = Math.min(Math.floor(Date.now() / 1000) + 1, one.read.window?.to ?? Infinity);
    if (newest && Number(newest.ts_utc) < to) readOver(one, { from: Math.floor(Number(newest.ts_utc)), to }, at(newest));
  }
}

/** Reads `read`, a product of `kind`, over `span` (again where `span` starts before what was read) and, where `kind` streams, streams it until the returned stop
 *  is called; with `refresh` it is never streamed, and re-read from the earliest span read to now every `refresh` s where that is a number. */
export function watchLayer(read: LayerRead, span: Span | null, kind: Kind): () => void {
  const key = keyOf(read);
  let one = streams.get(key);
  if (!one) {
    const made: Held = { id: `l${++ids}`, read, readers: 0, kind, rows: [], history: [], live: [], echo: [], numeric: new Set(), lists: new Set(), strings: new Set(), cols: null, epoch: 0, shown: NONE, from: null, said: null };
    one = made;
    streams.set(key, one);
    byId.set(one.id, one);
    send ??= market({ frame, opened });
    const every = read.refresh;
    if (every === undefined) {
      if (kind.streams) send(askOf(read, one.id));
    } else if (every !== null) refreshing.set(one.id, setInterval(() => made.from !== null && readOver(made, { from: made.from, to: Math.floor(Date.now() / 1000) + 1 }), every * 1000));
  }
  if (span && (one.from === null || span.from < one.from)) {
    if (one.from === null) setTimeout(waited, LOADING_MS, one);
    one.from = span.from;
    readOver(one, span);
  }
  one.readers++;
  const held = one;
  return () => {
    held.readers--;
    queueMicrotask(() => {
      if (held.readers > 0 || streams.get(key) !== held) return;
      streams.delete(key);
      byId.delete(held.id);
      if (held.read.refresh === undefined) return void (held.kind.streams && send?.({ type: "unsubscribe", id: held.id }));
      clearInterval(refreshing.get(held.id));
      refreshing.delete(held.id);
    });
  };
}

export const layerData = (read: LayerRead): LayerData => streams.get(keyOf(read))?.shown ?? NONE;

/** Seconds without a knowable row after which a layer reading to now is stale: the hub's own stale bar. */
export const STALE_S = 120;
/** Seconds after its newest row a layer is stale: `STALE_S`, or two of its product's own row gaps (`LayerData.pace`) if longer. */
export const staleAfter = (pace: number | null): number => Math.max(STALE_S, 2 * (pace ?? 0));
/** The newest `knowable_utc` a layer's staleness is judged by: null on a `marks` product (no event is not stale),
 *  a read whose window ends in the past, a shut or refused stream, or no rows. */
export function newestKnowable(data: LayerData, kind: Kind, read: LayerRead): number | null {
  if (kind.shape === "marks" || (read.window && read.window.to !== null) || data.shut || data.refused) return null;
  return data.knowable;
}

// A layer's windowed read (docs/plugins/layer.md): the kernel folds its rows to the step the zoom needs.

/** The slice spans a layer asks, s. */
export const EVERY_S = [1, 5, 15, 60, 120, 300, 900, 3600] as const;
/** A windowed read: slices `every` s wide over UTC s `[from, to)`, `to` null where it runs to now and on, its rows `row` price wide where given. */
export type WindowAsk = { every: number; from: number; to: number | null; row?: number };

/** The least price a row spans: the smallest of 1, 2, 5 × 10^k at or over two pixels' price, undefined where the lod has none. */
export function rowFor(lod: Lod): number | undefined {
  const want = 2 * lod.pricePerPx;
  if (!(want > 0) || !Number.isFinite(want)) return undefined;
  const k = Math.floor(Math.log10(want));
  return [1, 2, 5, 10].map((m) => m * 10 ** k).find((r) => r >= want * (1 - 1e-9));
}
const MAX_HELD = 8_000;
/** The most slices the kernel folds in one read (`MAX_LIMIT`, `wire/data.rs`), counted over `from..to`. */
const MAX_SLICES = 10_000;

/** The narrowest column, ms, worth drawing: a pixel and 3/4000 of the visible span. */
const needOf = (visible: View, lod: Lod) => Math.max(lod.msPerPx, (3 * (visible.x1 - visible.x0)) / 4000);

/** The steps under 1 s a fine read takes, s. */
const FINE_S = [0.1, 0.2, 0.5] as const;

/**
 * The windowed read a layer wants for `visible` at `lod`: the smallest step at or over a pixel and 3/4000 of the visible
 * span (`step` where given), over the widened view clipped to `bounds` (the first bar to now + 1, UTC s) and on the step's grid,
 * so no slice is read in part. `was` stays while its step holds, the visible view lies inside its span and it holds at most 8,000
 * rows (`held`).
 */
export function windowAsk(was: WindowAsk | null, visible: View, lod: Lod, bounds: Span, held: number, step?: number, row?: number): WindowAsk {
  const every = step ?? EVERY_S.find((s) => s * 1000 >= needOf(visible, lod)) ?? EVERY_S.at(-1)!;
  // `from` and `to` are whole seconds: a step under 1 s keeps the 1 s grid.
  const grid = Math.max(every, 1);
  if (was && was.every === every && was.row === row && held <= MAX_HELD && visible.x0 >= was.from * 1000 && (was.to === null || visible.x1 <= was.to * 1000)) return was;
  const wide = widened(visible);
  const from = Math.floor(Math.min(Math.max(bounds.from, Math.floor(wide.x0 / 1000)), bounds.to - 1) / grid) * grid;
  const end = Math.ceil(wide.x1 / 1000 / grid) * grid;
  const top = end >= bounds.to ? bounds.to : end;
  const clipped = Math.max(from, Math.ceil((top - MAX_SLICES * every) / grid) * grid);
  const next: WindowAsk = { every, from: clipped, to: end >= bounds.to ? null : Math.max(end, clipped + grid), ...(row === undefined ? {} : { row }) };
  return was && was.every === next.every && was.row === next.row && was.from === next.from && was.to === next.to ? was : next;
}

/** A chart's bars a `main` layer's read folds onto: the timeframe word, its seconds, and the bars' session (null: the kernel's default). */
export type Bars = { timeframe: string; seconds: number; session: string | null };

/** `timeframe`'s bars under `session`, null off an intraday timeframe (D, W, M): the kernel folds onto intraday bars only. */
export function barsOf(timeframe: string, session: string | null): Bars | null {
  const seconds = intradaySeconds(timeframe);
  return seconds ? { timeframe, seconds, session } : null;
}

/** Whether `decl`'s read folds onto the chart's bars: a `main` layer, a `future` one, whose rows are the chart's own timeframe's, and one whose row says `bars`. */
export const onBars = (decl: LayerDecl): boolean => decl.slot === "main" || decl.future === true || decl.bars === true;

/** The whole foot's most, a share of the price area. */
export const FOOT_CAP = 0.4;
/** A named foot row's height, px: its text 12 px (0.75 of it). */
export const FOOT_ROW_PX = 16;
/** The foot's layers' bands, each `[base, share]` of the whole foot's 0..1; `total` the foot's share of the price area, 1 of its own strip, 0 without a foot layer. */
export type FootBands = { bands: Map<string, [base: number, share: number]>; total: number };

/**
 * The `foot` layers of `bindings` stacked bottom-up in their order, each band under its binding's id, each its `height` px, else `FOOT_ROW_PX` a named row, else `share`
 * of the `priceH` px price area (`own` px, the volume band's own strip, where it has one); the whole foot held to `FOOT_CAP` of the price area.
 */
export function footBands(bindings: { id: string; decl: Pick<LayerDecl, "slot" | "height">; rows: readonly string[] }[], priceH: number, own: number | null, share: number): FootBands {
  const bands: FootBands["bands"] = new Map();
  const unit = own ?? priceH;
  if (unit <= 0) return { bands, total: 0 };
  // In shares of the price area (of the own strip), so a lone layer with neither `height` nor rows is today's share exactly.
  const shares = bindings.flatMap(({ id, decl, rows }) => {
    if (decl.slot !== "foot") return [];
    const px = decl.height ?? (rows.length > 0 ? rows.length * FOOT_ROW_PX : null);
    return [[id, px !== null ? px / unit : own === null ? share : 1] as const];
  });
  const sum = shares.reduce((all, [, h]) => all + h, 0);
  if (sum <= 0) return { bands, total: 0 };
  let base = 0;
  for (const [id, h] of shares) bands.set(id, [base / sum, h / sum]), (base += h);
  return { bands, total: own === null ? Math.min(sum, FOOT_CAP) : 1 };
}

/** Each named row of the foot layers, top row first: its name and its top, middle and bottom in px (`footY`). */
export function footLabels(feet: { rows: readonly string[]; foot: [base: number, share: number] | null }[], footY: (v: number) => number): { name: string; top: number; y: number; bottom: number }[] {
  return feet.flatMap(({ rows, foot }) => {
    if (!foot) return [];
    const [base, share] = foot;
    const at = (k: number) => footY(base + share * (1 - k / rows.length));
    return rows.map((name, k) => ({ name, top: at(k), y: at(k + 0.5), bottom: at(k + 1) }));
  });
}

/** Whether `shapes` holds an instance of any kind. */
const drew = (shapes: Shapes | undefined): boolean =>
  !!shapes && ((shapes.rects?.x0.length ?? 0) > 0 || (shapes.circles?.x.length ?? 0) > 0 || !!shapes.segments?.some((set) => set.x0.length > 0) || !!shapes.labels?.some((set) => set.x.length > 0) || (shapes.raster?.value.length ?? 0) > 0);

/** Whether a foot layer holds its band: its last build drew, or, with no error, its first build is pending (no answered read); a `bars` layer off an intraday timeframe never. */
export function holdsFoot(one: { decl: LayerDecl; built: Pick<Built, "shapes" | "read"> | null; error: string | null }, intraday: boolean): boolean {
  const { decl, built, error } = one;
  return decl.slot === "foot" && !(onBars(decl) && !intraday) && (drew(built?.shapes) || (error === null && (built === null || built.read === null)));
}

/** The span `decl`'s reads stay inside, UTC s: the first bar to now + 1 s, to no end for a `future` layer. */
export const boundsOf = (decl: LayerDecl, first: number, now: number): Span => ({ from: first, to: decl.future ? Infinity : Math.floor(now / 1000) + 1 });

/** `base` the binding's read it windows (`product?query`, with its bars' words): another is a new read, never a pan of this one. */
type Watched = { ask: WindowAsk; base: string; read: LayerRead; stop: () => void };
/** A layer's windowed reads: `drawn` the one its builds read, `want` one asked and not yet answered, `fine` the sub-second read held beside them. */
export type Windowed = { drawn: Watched | null; want: Watched | null; fine: Watched | null };

const DAY_S = 86_400;
const HOUR_S = 3_600;

/**
 * The span a `grid` read wants for `visible`, its edges snapped so a pan re-reads only on a real change: a session's `to` the right
 * edge up to the hour and `from` a day before it on the hour (the kernel widens it to its session's open), a range's edges out to a
 * twentieth of the view's width; `to` null where it reaches `bounds.to` (now). `every` the zoom's step, a range's re-read period.
 */
export function gridAsk(was: WindowAsk | null, grid: NonNullable<Ask["grid"]>, visible: View, lod: Lod, bounds: Span): WindowAsk {
  const every = EVERY_S.find((s) => s * 1000 >= needOf(visible, lod)) ?? EVERY_S.at(-1)!;
  const snap = grid === "range" ? Math.max(1, Math.round((visible.x1 - visible.x0) / 1000 / 20)) : HOUR_S;
  const end = Math.ceil(visible.x1 / 1000 / snap) * snap;
  const to = end >= bounds.to ? null : end;
  const from = grid === "range" ? Math.floor(visible.x0 / 1000 / snap) * snap : Math.floor(((to ?? bounds.to) - DAY_S) / HOUR_S) * HOUR_S;
  return was && was.every === every && was.from === from && was.to === to ? was : { every, from, to };
}

/** How `builder` shapes the binding's `read` at `style` and `lod`: undefined for one with no `ask` (a custom one), read as the binding says. */
export const shapedBy = (builder: Builder | undefined, style: Style, lod: Lod, read: LayerRead): Ask | undefined =>
  builder?.ask?.({ style, lod, words: Object.fromEntries(new URLSearchParams(read.query)) });

/** `query` with each of `words` in place of its value. */
export function worded(query: string, words: Ask["words"]): string {
  if (!words) return query;
  const q = new URLSearchParams(query);
  for (const [word, value] of Object.entries(words)) q.set(word, value);
  return q.toString();
}

/**
 * `w` moved to `windowAsk`'s read for this frame of `read` (the binding's), returning the read to build on, null before one has
 * answered or streamed a row: a changed ask is watched as `want`, and once it answers or is refused it replaces `drawn`, whose watch
 * stops, so the last build stays drawn until then; with none drawn, its first streamed row does. A changed `read` (a symbol switch, a word, the bars) drops both: another read's rows are never
 * drawn. With `bars` the kernel folds onto the chart's bars (`timeframe`, `session`) in place of an `every` step. `shaped`, the stock
 * builder's `ask`: its words replace the binding's, as the zoom's step does, and its `grid` folds over `gridAsk`'s span in place of
 * `every` and the bars, a range re-read each step while it reaches now and never streamed, a session's under the chart's `session`
 * (null: the kernel's default), whose change is another read.
 */
export function windowed(w: Windowed, read: LayerRead, kind: Kind, visible: View, lod: Lod, bounds: Span, bars?: Bars, shaped?: Ask, session?: string | null): LayerRead | null {
  const grid = shaped?.grid;
  const words = grid ? (grid === "session" && session ? `&session=${session}` : "") : bars ? `&timeframe=${bars.timeframe}${bars.session ? `&session=${bars.session}` : ""}` : "";
  const base = `${read.product}?${read.query}${words}`;
  const held = w.want ?? w.drawn;
  if (held && held.base !== base) unwindowed(w);
  const last = w.want ?? w.drawn;
  const query = worded(read.query, shaped?.words);
  const row = kind.row && !grid && !bars ? rowFor(lod) : undefined;
  const ask = grid ? gridAsk(last?.ask ?? null, grid, visible, lod, bounds) : windowAsk(last?.ask ?? null, visible, lod, bounds, last ? (layerData(last.read).columns?.length ?? 0) : 0, bars?.seconds, row);
  const next: LayerRead = { product: read.product, query: `${query}${grid ? `&grid=${grid}${words}` : words || `&every=${ask.every}${row === undefined ? "" : `&row=${row}`}`}`, window: { from: ask.from, to: ask.to } };
  if (grid === "range") next.refresh = ask.to === null ? ask.every : null;
  if (!last || keyOf(next) !== keyOf(last.read)) {
    w.want?.stop();
    w.want = { ask, base, read: next, stop: watchLayer(next, { from: ask.from, to: ask.to ?? bounds.to }, kind) };
  }
  const want = w.want && layerData(w.want.read);
  if (want && (want.read || want.refused || (!w.drawn && want.columns))) {
    w.drawn?.stop();
    [w.drawn, w.want] = [w.want, null];
  }
  return (bars || grid ? null : fineRead(w, { ...read, query }, kind, visible, lod, bounds, base)) ?? w.drawn?.read ?? null;
}

/**
 * Where `kind.span` is declared and the step the view needs is under its default: holds `span_ms=<min>&every=<step>`, the smallest of
 * `FINE_S` at or over that step, beside the 1 s read, and returns it once its first row is at or before the view's left edge, else null:
 * the two tiers are never drawn together. Drops it where the step is 1 s or over.
 */
function fineRead(w: Windowed, read: LayerRead, kind: Kind, visible: View, lod: Lod, bounds: Span, base: string): LayerRead | null {
  const { span } = kind;
  const need = needOf(visible, lod);
  const step = span && need < span.default ? FINE_S.find((s) => s * 1000 >= Math.max(need, span.min)) : undefined;
  if (!span || step === undefined) {
    w.fine?.stop();
    w.fine = null;
    return null;
  }
  const ask = windowAsk(w.fine?.ask ?? null, visible, lod, bounds, w.fine ? (layerData(w.fine.read).columns?.length ?? 0) : 0, step, kind.row ? rowFor(lod) : undefined);
  if (ask !== w.fine?.ask) {
    w.fine?.stop();
    const next: LayerRead = { product: read.product, query: `${read.query}&span_ms=${span.min}&every=${step}${ask.row === undefined ? "" : `&row=${ask.row}`}`, window: { from: ask.from, to: ask.to } };
    w.fine = { ask, base, read: next, stop: watchLayer(next, { from: ask.from, to: ask.to ?? bounds.to }, kind) };
  }
  const data = layerData(w.fine.read);
  const rows = data.columns as { length: number; ts_utc: Float64Array; ts_ms?: Float64Array } | null;
  if (!rows || rows.length === 0) return null;
  const ms = rows.ts_ms?.[0];
  return (ms !== undefined && !Number.isNaN(ms) ? ms : rows.ts_utc[0]! * 1000) <= visible.x0 ? w.fine.read : null;
}

/** Stops all of `w`'s watches. */
export function unwindowed(w: Windowed): void {
  w.drawn?.stop();
  w.want?.stop();
  w.fine?.stop();
  w.drawn = w.want = w.fine = null;
}
/** Every pane's layers read again: a stopped plugin revived, its layers' builds wait to run afresh. */
export const revive = (): void => wake();
export const layersVersion = () => version;
export const hearLayers = (hear: () => void) => (watching.add(hear), () => void watching.delete(hear));

// Time to bar index.

/** The bar step a pane's bar times (UTC s) imply: the smallest gap between two. */
export function stepOf(times: readonly number[]): number {
  let step = Infinity;
  for (let k = 1; k < times.length; k++) if (times[k]! > times[k - 1]!) step = Math.min(step, times[k]! - times[k - 1]!);
  return Number.isFinite(step) ? step : 60;
}

/** The index of the last bar starting at or before UTC s `t`, or -1 before the first. */
function barBefore(times: readonly number[], t: number): number {
  const n = times.length;
  if (n === 0 || t < times[0]!) return -1;
  let [lo, hi] = [0, n];
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (times[mid]! <= t) lo = mid;
    else hi = mid;
  }
  return lo;
}

/** A bar's run in seconds: to the next bar's start, or one step where the next starts two steps or more later. */
const runOf = (times: readonly number[], step: number, k: number): number => {
  const span = times[k + 1]! - times[k]!;
  return span < 2 * step ? span : step;
};

/**
 * Where UTC ms `ms` falls on the bar index: in bar k across its slot, k − ½ at its start plus its share of the bar, so its middle
 * is on its candle at k; past the last bar's start on the bar step, as the right margin's slots run; NaN before the first bar or
 * in a gap (a session break, a missing bar), where no bar holds it. A bar runs to the next bar's start, or for one step where the
 * next starts two steps or more later.
 */
export function barIndex(times: readonly number[], step: number, ms: number): number {
  const t = ms / 1000;
  const lo = barBefore(times, t);
  if (lo < 0) return NaN;
  const start = times[lo]!;
  if (lo === times.length - 1) return lo - 0.5 + (t - start) / step;
  const end = runOf(times, step, lo);
  return t - start < end ? lo - 0.5 + (t - start) / end : NaN;
}

/** `ms` as the span's near end: itself where a bar holds it, else the start of the next bar (`end`: the end of the bar before). */
function snap(times: readonly number[], step: number, ms: number, end: boolean): { i: number; ms: number } | null {
  const i = barIndex(times, step, ms);
  if (!Number.isNaN(i)) return { i, ms };
  const lo = barBefore(times, ms / 1000);
  if (end) return lo < 0 ? null : { i: lo + 0.5, ms: (times[lo]! + runOf(times, step, lo)) * 1000 };
  return lo + 1 < times.length ? { i: lo + 0.5, ms: times[lo + 1]! * 1000 } : null;
}

/**
 * A span's two UTC ms ends clipped to the bars, each in the role it was given (`a` may be the later): `i` their bar indices and
 * `ms` their clipped times. The earlier end in no bar moves to the next bar's start, the later to the end of the bar before; null
 * where no bar lies between them.
 */
export function barSpan(times: readonly number[], step: number, a: number, b: number): { i: [number, number]; ms: [number, number] } | null {
  if (!Number.isFinite(a) || !Number.isFinite(b)) return null;
  const [early, late] = [snap(times, step, Math.min(a, b), false), snap(times, step, Math.max(a, b), true)];
  // Equal ends cover no bar unless the span itself is a point: an exclusive end at the next bar's start.
  if (!early || !late || early.ms > late.ms || (early.ms === late.ms && a !== b)) return null;
  return a <= b ? { i: [early.i, late.i], ms: [early.ms, late.ms] } : { i: [late.i, early.i], ms: [late.ms, early.ms] };
}

/** A raster's draw: one quad per run of consecutive bars by strip of at most 32 texture rows. x in bar index, y through `space`; u in texture columns (0..w), v in texture rows (0..h). */
export type RasterQuads = { x0: Float64Array; x1: Float64Array; y0: Float64Array; y1: Float64Array; u0: Float64Array; u1: Float64Array; v0: Float64Array; v1: Float64Array };
const STRIP_ROWS = 32;

/** `r`'s quads: each run of consecutive bars the raster reaches (time is linear on the bar index inside one; the last run goes on into the right margin) by each strip of texture rows. */
function rasterQuads(r: NonNullable<Shapes["raster"]>, bars: { times: readonly number[]; step: number } | null, space: (y: number) => number): RasterQuads {
  // A run: UTC ms [from, to) and the bar index at `from`; x is linear in ms at one bar a step.
  const runs: { from: number; to: number; i: number; perMs: number }[] = [];
  if (!bars) runs.push({ from: r.x0, to: r.x1, i: r.x0, perMs: 1 });
  else {
    const { times, step } = bars;
    for (let a = 0; a < times.length; ) {
      let b = a;
      while (b + 1 < times.length && times[b + 1]! === times[b]! + step) b++;
      runs.push({ from: times[a]! * 1000, to: b === times.length - 1 ? Infinity : (times[b]! + step) * 1000, i: a - 0.5, perMs: 1 / (step * 1000) });
      a = b + 1;
    }
  }
  const cuts: { x0: number; x1: number; u0: number; u1: number }[] = [];
  for (const run of runs) {
    const [t0, t1] = [Math.max(r.x0, run.from), Math.min(r.x1, run.to)];
    if (!(t0 < t1)) continue;
    const at = (t: number) => (bars ? run.i + (t - run.from) * run.perMs : t);
    const u = (t: number) => ((t - r.x0) / (r.x1 - r.x0)) * r.w;
    cuts.push({ x0: at(t0), x1: at(t1), u0: u(t0), u1: u(t1) });
  }
  const n = cuts.length * Math.ceil(r.h / STRIP_ROWS);
  const q: RasterQuads = Object.fromEntries(["x0", "x1", "y0", "y1", "u0", "u1", "v0", "v1"].map((key) => [key, new Float64Array(n)])) as RasterQuads;
  let k = 0;
  for (const cut of cuts) {
    for (let v0 = 0; v0 < r.h; v0 += STRIP_ROWS, k++) {
      const v1 = Math.min(v0 + STRIP_ROWS, r.h);
      const price = (row: number) => r.y0 + (row * (r.y1 - r.y0)) / r.h;
      [q.x0[k], q.x1[k], q.y0[k], q.y1[k], q.u0[k], q.u1[k], q.v0[k], q.v1[k]] = [cut.x0, cut.x1, space(price(v0)), space(price(v1)), cut.u0, cut.u1, v0, v1];
    }
  }
  return q;
}

/**
 * `shapes` in the renderer's space: x through `bars`' bar index, y through `space` (the pane's log and inverted scales). A rect
 * or segment clips to the bars (`barSpan`; a segment's y follows its line to the clip) and is dropped, counted in `dropped`, only
 * where no bar lies between its ends, and a box label (`x1`, `y1`) as a rect; a circle or point label in no bar is dropped. A raster is carried as it is and drawn as `quads`.
 * With no `bars` (a `dock` layer) x stays its 0..1.
 */
export function projected(shapes: Shapes, bars: { times: readonly number[]; step: number } | null, space: (y: number) => number): { shapes: Shapes; dropped: number; quads?: RasterQuads } {
  let dropped = 0;
  const point = (v: number) => (bars ? barIndex(bars.times, bars.step, v) : v);
  const span = (a: number, b: number) => (bars ? barSpan(bars.times, bars.step, a, b) : Number.isFinite(a) && Number.isFinite(b) ? { i: [a, b] as [number, number], ms: [a, b] as [number, number] } : null);
  /** `set` filtered to the instances `at`, its x and y columns replaced and every other typed column carried. */
  const rebuilt = <T extends Record<string, unknown>>(set: T, at: number[], columns: Record<string, Float64Array>): T => {
    const out: Record<string, unknown> = { ...set };
    for (const [key, column] of Object.entries(columns)) out[key] = Float64Array.from(at, (i) => column[i]!);
    for (const [key, value] of Object.entries(set)) {
      if (key in columns || !ArrayBuffer.isView(value)) continue;
      const column = value as Uint32Array | Float32Array;
      out[key] = (column.constructor as Uint32ArrayConstructor).from(at, (i) => column[i]!);
    }
    return out as T;
  };
  const points = <T extends Record<string, unknown>>(set: T, n: number): T => {
    const x = Float64Array.from(set.x as Float64Array, point);
    const at: number[] = [];
    for (let i = 0; i < n; i++) (Number.isFinite(x[i]) ? at.push(i) : dropped++);
    return rebuilt(set, at, { x, y: Float64Array.from(set.y as Float64Array, space) });
  };
  /** `keys` name the set's x0, x1, y0 and y1 columns: a box label's are `x`, `x1`, `y` and `y1`. */
  const spans = <T extends Record<string, unknown>>(set: T, n: number, along: boolean, keys = ["x0", "x1", "y0", "y1"]): T => {
    const [x0, x1, y0, y1] = keys.map((key) => set[key] as Float64Array) as [Float64Array, Float64Array, Float64Array, Float64Array];
    const [cx0, cx1, cy0, cy1] = [new Float64Array(n), new Float64Array(n), new Float64Array(n), new Float64Array(n)];
    const at: number[] = [];
    for (let i = 0; i < n; i++) {
      const clip = span(x0[i]!, x1[i]!);
      if (!clip) {
        dropped++;
        continue;
      }
      at.push(i);
      [cx0[i], cx1[i]] = clip.i;
      const [t0, t1] = clip.ms;
      const line = (t: number) => (along && x1[i] !== x0[i] ? y0[i]! + ((y1[i]! - y0[i]!) * (t - x0[i]!)) / (x1[i]! - x0[i]!) : undefined);
      [cy0[i], cy1[i]] = [space(line(t0) ?? y0[i]!), space(line(t1) ?? y1[i]!)];
    }
    return rebuilt(set, at, { [keys[0]!]: cx0, [keys[1]!]: cx1, [keys[2]!]: cy0, [keys[3]!]: cy1 });
  };
  return {
    shapes: {
      ...(shapes.rects ? { rects: spans(shapes.rects, shapes.rects.x0.length, false) } : {}),
      ...(shapes.circles ? { circles: points(shapes.circles, shapes.circles.x.length) } : {}),
      ...(shapes.segments ? { segments: shapes.segments.map((set) => spans(set, set.x0.length, true)) } : {}),
      ...(shapes.labels ? { labels: shapes.labels.map((set) => (set.x1 ? spans(set, set.x.length, false, ["x", "x1", "y", "y1"]) : points(set, set.x.length))) } : {}),
      ...(shapes.raster ? { raster: shapes.raster } : {}),
    },
    dropped,
    ...(shapes.raster ? { quads: rasterQuads(shapes.raster, bars, space) } : {}),
  };
}

/** `labels`' box sets (`x1`, `y1`; projected) as the renderer draws them, each box's words the host's `cellText` of `rows[column][row][cell]`, `rows[column][row]` without `cell`, then the set's `suffix` after a served value, printed only when baked. */
export function boxTexts(labels: Shapes["labels"], rows: Rows, units: Record<string, Unit>, price: (v: number) => string): BoxTexts[] {
  return (labels ?? []).flatMap((set) => {
    if (!set.x1 || !set.y1) return [];
    const served = (rows as unknown as Record<string, ArrayLike<number | string | Float64Array>>)[set.column]!;
    const text = (k: number, places?: 0 | 1 | 2) => {
      const at = served[set.row[k]!]!;
      const value = set.cell ? (at as Float64Array)[set.cell[k]!]! : (at as number | string);
      const present = value != null && (typeof value === "string" ? value !== "" : !Number.isNaN(value));
      return (present ? (set.name ?? "") : "") + cellText(value, units[set.column], price, false, places) + (present ? (set.suffix ?? "") : "");
    };
    return [{ x0: set.x, x1: set.x1, y0: set.y, y1: set.y1, text, ...(set.align && { align: set.align }) }];
  });
}

// When to build.

export type View = { x0: number; x1: number; y0: number; y1: number };
export type Lod = { msPerPx: number; pricePerPx: number };
/** What a layer was last built on: its rows, its style's words, the view handed to it and its LOD; the read they came from, its `epoch` and answered span. */
export type Built = { rows: Rows; style: string; view: View; lod: Lod; shapes: Shapes; source: LayerRead | null; epoch: number; read: Span | null };

/** The 2x LOD bucket of a frame. */
export const bucketOf = (lod: Lod) => `${Math.floor(Math.log2(lod.msPerPx))}:${Math.floor(Math.log2(lod.pricePerPx))}`;

/** The view a build is handed: the visible one widened by its own size each way, so a pan at one zoom stays inside it. */
export const widened = (v: View): View => {
  const [w, h] = [v.x1 - v.x0, v.y1 - v.y0];
  return { x0: v.x0 - w, x1: v.x1 + w, y0: v.y0 - h, y1: v.y1 + h };
};

/** How many of `circles`, in data space, lie inside `view`. */
export function circlesIn(circles: NonNullable<Shapes["circles"]>, view: View): number {
  let n = 0;
  for (let i = 0; i < circles.x.length; i++) if (circles.x[i]! >= view.x0 && circles.x[i]! <= view.x1 && circles.y[i]! >= view.y0 && circles.y[i]! <= view.y1) n++;
  return n;
}

/** Whether a layer needs a build: none yet, or new rows, style words or LOD bucket, or the visible view past the one built on. */
export function stale(built: Built | null, rows: Rows, style: string, visible: View, lod: Lod): boolean {
  if (!built) return true;
  const inside = visible.x0 >= built.view.x0 && visible.x1 <= built.view.x1 && visible.y0 >= built.view.y0 && visible.y1 <= built.view.y1;
  return built.rows !== rows || built.style !== style || bucketOf(built.lod) !== bucketOf(lod) || !inside;
}

/**
 * Whether `built` takes `builder`'s `append` of `data`'s new rows: the same read, epoch and answered span, style, view and LOD
 * bucket, and new rows or, under one epoch the only other change, the last row rewritten (an append of no new rows).
 */
export function appendable(built: Built | null, data: Pick<LayerData, "epoch" | "read"> & { columns: Rows }, source: LayerRead, builder: Builder, style: string, visible: View, lod: Lod): boolean {
  if (!built || !builder.append || built.source !== source || built.epoch !== data.epoch) return false;
  if (built.read?.from !== data.read?.from || built.read?.to !== data.read?.to) return false;
  const rows = data.columns;
  return rows !== built.rows && rows.length >= built.rows.length && !stale({ ...built, rows }, rows, style, visible, lod);
}

/** A layer's style: its declared defaults under the binding's own `style` param. */
export function styleOf(decl: LayerDecl, params: Record<string, unknown> | null | undefined): Style {
  const own = (params?.style ?? {}) as Style;
  return { ...Object.fromEntries((decl.style ?? []).map((word) => [word.name, word.default as Style[string]])), ...own };
}

// What the host prints: a builder puts no number on screen.

/** An axis tag's two letters: the first two words' initials, or one word's first letter and the consonant after it (`flip` FL, `magnet` MG); a letter and its number whole (`p90` P90). */
export function codeOf(column: string): string {
  const words = column.split("_").filter(Boolean);
  if (words.length > 1) return (words[0]![0]! + words[1]![0]!).toUpperCase();
  const word = words[0] ?? "";
  if (/^[a-z]\d+$/i.test(word)) return word.toUpperCase();
  const next = /[^aeiou]/i.exec(word.slice(1))?.[0] ?? word[1] ?? "";
  return (word[0]! + next).toUpperCase();
}

/** A rectangle in the plot's px. */
export type Box = { left: number; right: number; top: number; bottom: number };

/** One entry per distinct price in `levels` (the `taji.levels` layers' labels, in layer order then each builder's): its levels in that order and its first. `print` makes two prices that print alike one. */
export function mergedLabels<T extends { price: number }>(levels: T[], print: (price: number) => string | number = (price) => price): { price: number; levels: T[]; first: T }[] {
  const byPrice = new Map<string | number, T[]>();
  for (const level of levels) byPrice.set(print(level.price), [...(byPrice.get(print(level.price)) ?? []), level]);
  return [...byPrice.values()].map((group) => ({ price: group[0]!.price, levels: group, first: group[0]! }));
}

/** A raster column's span in words: "15 s", "1 min", "1 h". */
export const spanText = (ms: number) => (ms < 60_000 ? `${ms / 1000} s` : ms < 3_600_000 ? `${ms / 60_000} min` : `${ms / 3_600_000} h`);

// Shaders: module cache per plugin version, budget judging, off reasons and draw inputs.

export type ShaderOffWhy = "budget" | "invalid" | "lost" | "cap" | "unused";
export type ShaderOff = { why: ShaderOffWhy; detail: string };

/** Cuts a shader off detail to at most 120 characters, single line. */
export function cutDetail(text: string, max = SHADER_DETAIL_MAX): string {
  const clean = text.trim().replace(/\s+/g, " ");
  return clean.length <= max ? clean : clean.slice(0, max);
}

/** Legend `!` text for a shader turned off in this window. */
export function shaderOffText(off: ShaderOff): string {
  if (off.why === "budget") return off.detail ? `shader off: over budget (${off.detail})` : "shader off: over budget";
  if (off.why === "cap") return `shader off: at most ${SHADER_CAP} shader layers a chart`;
  if (off.why === "lost") return off.detail ? `shader off: device lost (${off.detail})` : "shader off: device lost";
  if (off.why === "unused") return "shader off: it recolours rects and this layer drew none";
  return off.detail ? `shader off: ${off.detail}` : "shader off: invalid";
}

/** The cap off for each of a chart's shader layers, given in binding order, past the first `SHADER_CAP`. */
export function overShaderCap(ids: string[]): Map<string, ShaderOff> {
  return new Map(ids.slice(SHADER_CAP).map((id) => [id, { why: "cap", detail: "" }]));
}

/** Whether a layer wants its WGSL shader fetched and drawn: `meta.shader` present, not turned off in this window, and on WebGPU. */
export function wantsShader(metaShader: string | null | undefined, off: ShaderOff | null, backend: "webgpu" | "webgl2"): boolean {
  return Boolean(metaShader) && off === null && backend === "webgpu";
}

/** A shader only recolours rects: a build of other marks and no rects has nothing for it, which the legend states. */
export function shaderUnused(metaShader: string | null | undefined, shapes: Partial<Shapes> | undefined): ShaderOff | null {
  if (!metaShader || !shapes || shapes.rects) return null;
  return shapes.circles || shapes.segments || shapes.raster ? { why: "unused", detail: "" } : null;
}

/** Builds `LayerDraw.shader` for a layer's projected rects, or `null` when unshaded, off, on WebGL2, still loading or without rects. */
export function layerShader(
  metaShader: string | null | undefined,
  off: ShaderOff | null,
  module: ShaderModule | null,
  rects: Shapes["rects"],
  rows: Rows,
  style: Style,
  backend: "webgpu" | "webgl2",
): LayerShader | null {
  if (!wantsShader(metaShader, off, backend) || !module || !rects || rects.x0.length === 0) return null;
  const { attributes, t } = shadeInputs(rects, rows, module);
  return { module, attributes, t, style: styleInputs(style, module) };
}

/** Feeds one GPU pass sample into `judge` and returns the judged window's median whenever a window closes. */
export function judgeSample(j: Judge, ms: number): { next: Judge; median: number | null; off: ShaderOff | null } {
  const { next, off } = judge(j, ms);
  let median: number | null = null;
  if (next.samples.length === 0) {
    const sorted = [...j.samples, ms].sort((a, b) => a - b);
    median = (sorted[sorted.length / 2 - 1]! + sorted[sorted.length / 2]!) / 2;
  }
  return { next, median, off: off !== null ? { why: "budget", detail: off } : null };
}

/** The legend `!` reason for a layer binding: stream refusal, build/platform refusal, slow build, or shader off. */
export function layerError(parts: { refused: string | null; build: string | null; slow: string | null; shaderOff: ShaderOff | null }): string | null {
  return parts.refused ?? parts.build ?? parts.slow ?? (parts.shaderOff ? shaderOffText(parts.shaderOff) : null);
}

export type ShaderResult = { ok: true; module: ShaderModule } | { ok: false; off: ShaderOff | null };
const shaderModules = new Map<string, ShaderResult>();
const shaderFetching = new Map<string, Promise<ShaderResult>>();

export const shaderCacheKey = (plugin: string, version: string, word: string) => `${plugin}\0${version}\0${word}`;
export const cachedShader = (key: string): ShaderResult | undefined => shaderModules.get(key);

/** Fetches `GET /plugin/<id>/shader/<word>` once per plugin version; 200 caches the module, 422 caches an `invalid` off (sentence cut to 120 characters). */
export function loadShader(plugin: string, version: string, word: string, fetcher: typeof fetch = fetch): Promise<ShaderResult> {
  const key = shaderCacheKey(plugin, version, word);
  const done = shaderModules.get(key);
  if (done) return Promise.resolve(done);
  const inFlight = shaderFetching.get(key);
  if (inFlight) return inFlight;
  const run = Promise.resolve()
    .then(() => fetcher(pluginUrl(`/plugin/${plugin}/shader/${word}`)))
    .then(async (res): Promise<ShaderResult> => {
      if (res.status === 200) {
        const result: ShaderResult = { ok: true, module: (await res.json()) as ShaderModule };
        shaderModules.set(key, result);
        return result;
      }
      if (res.status === 422) {
        const result: ShaderResult = { ok: false, off: { why: "invalid", detail: cutDetail(await res.text()) } };
        shaderModules.set(key, result);
        return result;
      }
      return { ok: false, off: null };
    })
    .catch((): ShaderResult => ({ ok: false, off: null }))
    .finally(() => {
      shaderFetching.delete(key);
    });
  shaderFetching.set(key, run);
  return run;
}

// Picking.

/**
 * A drawn layer's shapes in data space and where a point of them lands in plot px; `drawn` its raster as `projected` drew it:
 * its quads and where a quad's x (a bar index, a dock's 0..1) and a price land in plot px.
 */
export type Placed = { shapes: Shapes; toPx: (x: number, y: number) => [number, number]; drawn?: { quads: RasterQuads; toPx: (x: number, y: number) => [number, number] } };

/** The topmost instance within `slop` px of (`px`, `py`), in the draw order reversed (circles, segments, rects, a raster): its layer, its served row, its data y and its `cell` where present; null over none.
 *  A circle takes at least `slop` px; a raster cell answers its column's row (maybe `NO_ROW`), the cell's centre price and `outside` where it is out of its row's book. */
export function pickAt(layers: Placed[], px: number, py: number, slop = 4): { layer: number; row: number; y: number; cell?: number; outside?: true } | null {
  for (let k = layers.length - 1; k >= 0; k--) {
    const { shapes, toPx, drawn } = layers[k]!;
    const c = shapes.circles;
    for (let i = (c?.x.length ?? 0) - 1; i >= 0; i--) {
      const [cx, cy] = toPx(c!.x[i]!, c!.y[i]!);
      if (Math.hypot(cx - px, cy - py) <= Math.max(c!.rPx[i]!, slop)) {
        const cell = c!.cell?.[i];
        return { layer: k, row: c!.row[i]!, y: c!.y[i]!, ...(cell !== undefined ? { cell } : {}) };
      }
    }
    for (const set of (shapes.segments ?? []).toReversed()) {
      for (let i = set.x0.length - 1; i >= 0; i--) {
        const [ax, ay] = toPx(set.x0[i]!, set.y0[i]!);
        const [bx, by] = toPx(set.x1[i]!, set.y1[i]!);
        const [dx, dy] = [bx - ax, by - ay];
        const along = Math.min(Math.max(((px - ax) * dx + (py - ay) * dy) / Math.max(dx * dx + dy * dy, 1e-9), 0), 1);
        if (Math.hypot(ax + along * dx - px, ay + along * dy - py) <= slop) {
          const cell = set.cell?.[i];
          return { layer: k, row: set.row[i]!, y: (set.y0[i]! + set.y1[i]!) / 2, ...(cell !== undefined ? { cell } : {}) };
        }
      }
    }
    const r = shapes.rects;
    for (let i = (r?.x0.length ?? 0) - 1; i >= 0; i--) {
      const [ax, ay] = toPx(r!.x0[i]!, r!.y0[i]!);
      const [bx, by] = toPx(r!.x1[i]!, r!.y1[i]!);
      if (px >= Math.min(ax, bx) && px <= Math.max(ax, bx) && py >= Math.min(ay, by) && py <= Math.max(ay, by)) {
        const cell = r!.cell?.[i];
        return { layer: k, row: r!.row[i]!, y: (r!.y0[i]! + r!.y1[i]!) / 2, ...(cell !== undefined ? { cell } : {}) };
      }
    }
    const m = shapes.raster;
    if (!m || !drawn) continue;
    // The quad under the pointer, its texture span interpolated across it as the renderer draws it.
    const { quads: q, toPx: at } = drawn;
    const price = (v: number) => m.y0 + (v * (m.y1 - m.y0)) / m.h;
    for (let j = q.x0.length - 1; j >= 0; j--) {
      const [ax, ay] = at(q.x0[j]!, price(q.v0[j]!));
      const [bx, by] = at(q.x1[j]!, price(q.v1[j]!));
      if (px < Math.min(ax, bx) || px > Math.max(ax, bx) || py < Math.min(ay, by) || py > Math.max(ay, by)) continue;
      const col = Math.min(Math.max(Math.floor(q.u0[j]! + ((px - ax) / (bx - ax)) * (q.u1[j]! - q.u0[j]!)), 0), m.w - 1);
      const row = Math.min(Math.max(Math.floor(q.v0[j]! + ((py - ay) / (by - ay)) * (q.v1[j]! - q.v0[j]!)), 0), m.h - 1);
      // A column with no row is drawn only where it was not recorded; elsewhere (outside the read, past the newest row) it is empty.
      const v = m.value[row * m.w + col];
      if (m.row[col] !== NO_ROW || v === NOT_RECORDED) return { layer: k, row: m.row[col]!, y: price(row + 0.5), ...(v === OUT_OF_BOOK ? { outside: true as const } : {}) };
      break;
    }
  }
  return null;
}
