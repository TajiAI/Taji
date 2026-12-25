// A pane's bars and the facts of their load: its view's pair on `/ws/market`,
// held once per pair however many surfaces read it; a frozen pane's, the one
// `get` of the span its kernel pane holds.
import { useCallback, useMemo, useSyncExternalStore } from "react";
import type { Session } from "@taji/kit/state/item";
import type { WireSpec } from "@taji/kit/chart/instrument";
import { decimalNumber } from "@taji/kit/state/arrow";
import { feedBars, feedStyled, getBars, styleQuery, type BarFrame, type BarStatus, type Candidate, type DownProvider, type Draw, type Segment, type StyledFrame, type StyleWords } from "./bars";
import { schedule } from "./frame";
import { useNode } from "./store";
import type { Row } from "@taji/kit/chart/row";

/** A chart's bars node: its rows with the feed's liveness, segments and gaps. */
export type BarsNode = {
  rows?: Row[];
  count?: number;
  error?: string | null;
  /** The refusal's `ReadError` tag, null while none. */
  code?: string | null;
  source?: string | null;
  liveness?: string | null;
  /** Seconds late a `delayed` feed's bars arrive; null otherwise. */
  delay_s?: number | null;
  last_tick_utc?: number | null;
  segments?: Segment[];
  /** The finer interval the history is built from (`5m`, `D`); null where the bars are the provider's own. */
  built_from?: string | null;
  gaps?: [number, number][];
  draws?: Draw[];
  providers?: Candidate[];
  /** Each provider reading the class's bars whose feed is down. */
  down?: DownProvider[];
  /** Where older history ends, the status frame's `older`; null while it may go on. */
  older?: "none" | "refused" | null;
  older_error?: string | null;
  extent?: { first_utc: number; last_utc: number } | null;
  /** What the load DID, not what it was asked for; `null` until one stamps it. */
  session?: Session | null;
  adjusted?: boolean | null;
  /** The kernel's previous close for the view, the status frame's `prev_close`. */
  prev_close?: number | null;
  /** What the symbol is and trades by, off the pane's view. */
  instrument?: WireSpec | null;
  /** The load's status frame came, after its last history frame: its rows are all here. */
  whole?: boolean;
  /** The rows are a left series', drawn until its new load's first history frame: their last close is no price of now. */
  kept?: true;
  /** Moves on each history frame, the one change of `rows` beyond the last bar's: a derivation over the history keys on it. */
  epoch?: number;
};

/** A frozen pane's span, `[from, to)`: the span its load reads. */
type Span = { from: number; to: number };
/** `pin` the provider the pane is pinned to (`chart/set_provider`), null the hub's ranking. */
type View = { symbol?: string | null; timeframe?: string | null; adjust_dividends?: boolean; session?: Session | null; pin?: string | null; instrument?: WireSpec | null; window?: Span | null };
/** The view's fields the bars are keyed by, so the rest of the view (its held window, its instrument) neither renders nor
 *  resubscribes a reader: the read keeps this object while they hold. */
const barsOf = ({ symbol, timeframe, adjust_dividends, session, pin, window }: View): View => ({ symbol, timeframe, adjust_dividends, session, pin, window });
/** The view's instrument, the last symbol's until the kernel's frame names the new one's (`setSymbol`): that one trades as
 *  nothing meanwhile, so the rows a return draws at once take no order on it. */
const instrumentOf = ({ symbol, instrument }: View): View["instrument"] => {
  if (!instrument || instrument.item === symbol) return instrument;
  const { trades_as: _as, trades_as_why: _why, charted: _charted, ...facts } = instrument;
  return facts;
};

/** The bar fields of the view at `chart` and its instrument. */
function useBarsView(chart: string | null) {
  const path = chart === null ? null : `${chart}/view`;
  const view = useNode<View>(path, barsOf);
  const instrument = useNode<View, View["instrument"]>(path, instrumentOf).data;
  return { view: view.data, instrument, error: view.error };
}

/** The adjustment word that folds dividends in, ADJ's (`adjustment_word`, taji-brokerage). */
export const DIVIDENDS = "split-dividend-spinoff";

/** `node` is rebuilt when the bars' shape changes (history, status, a new or closed bar), never on a tick that rewrites the last row in place; `epoch` moves per history frame. */
type Pair = { rows: Row[]; status: BarStatus | null; epoch: number; kept: boolean; node: BarsNode | undefined; heard: Set<() => void>; stop: () => void };
const pairs = new Map<string, Pair>();

const row = ({ t, o, h, l, c, v, closed }: BarFrame): Row => (closed ? { t, o, h, l, c, v } : { t, o, h, l, c, v, closed });

function publish(pair: Pair): void {
  const { rows, status } = pair;
  pair.node = {
    rows,
    count: rows.length,
    extent: rows.length > 0 ? { first_utc: rows[0]!.t, last_utc: rows.at(-1)!.t } : null,
    source: status?.provider ?? null,
    error: status?.error ?? null,
    code: status?.code ?? null,
    liveness: status?.liveness ?? null,
    delay_s: status?.delay_s ?? null,
    last_tick_utc: status?.last_tick_utc ?? null,
    segments: status?.segments ?? [],
    built_from: status?.built_from ?? null,
    gaps: status?.gaps ?? [],
    draws: status?.draws ?? [],
    providers: status?.providers ?? [],
    down: status?.down ?? [],
    older: status?.older === "none" || status?.older === "refused" ? status.older : null,
    older_error: status?.older_error ?? null,
    session: (status?.session as Session | null | undefined) ?? null,
    adjusted: status?.adjusted ?? null,
    prev_close: decimalNumber(status?.prev_close),
    whole: status !== null,
    epoch: pair.epoch,
    ...(pair.kept && { kept: true }),
  };
  for (const wake of pair.heard) wake();
}

/** Whether a load back to `asked.from` is over: the rows reach it, or older history ended. */
export function settled(asked: { from: number }, node: BarsNode | undefined): boolean {
  if (!node) return false;
  if (node.older) return true;
  return node.extent != null && node.extent.first_utc <= asked.from;
}

/** How many left series keep their rows. */
const KEPT = 8;
/** Each left series' last node by its key, oldest left first: a return draws it until its new load lands. */
const kept = new Map<string, BarsNode>();
const keptStyles = new Map<string, StyledNode>();

function keep<T>(held: Map<string, T>, key: string, node: T): void {
  held.set(key, node);
  if (held.size > KEPT) held.delete(held.keys().next().value!);
}

/** `key`'s kept node, no longer kept: the series is held again. */
function taken<T>(held: Map<string, T>, key: string): T | undefined {
  const node = held.get(key);
  held.delete(key);
  return node;
}

/**
 * The pair at `key` while any reader is on it, opened by `open`, whose stop the last `leave` calls. The last `leave`
 * keeps its rows, and a pair opened on kept rows holds them, claiming no liveness and marked `kept`, until its own load
 * replaces them or is refused.
 */
function join(key: string, wake: () => void, open: (pair: Pair) => () => void): { node(): BarsNode | undefined; leave(): void } {
  let pair = pairs.get(key);
  if (!pair) {
    const node = taken(kept, key);
    const held: Pair = { rows: node?.rows ?? [], status: null, epoch: 0, kept: node !== undefined, node, heard: new Set(), stop: () => {} };
    pairs.set(key, held);
    held.stop = open(held);
    pair = held;
  }
  const joined = pair;
  joined.heard.add(wake);
  return {
    node: () => joined.node,
    leave: () => {
      joined.heard.delete(wake);
      if (joined.heard.size > 0) return;
      pairs.delete(key);
      joined.stop();
      // `whole` stays: the rows are all here, so a switch lands on them at once. Epoch 0, so the next load's 1 is another.
      if (joined.node?.rows?.length) keep(kept, key, { ...joined.node, liveness: null, error: null, code: null, down: [], epoch: 0, kept: true });
    },
  };
}

const pairKey = (item: string, timeframe: string, adjustment: string | undefined, session: Session | undefined, pin: string | undefined) => `${item}|${timeframe}|${adjustment ?? ""}|${session ?? ""}|${pin ?? ""}`;
const spanKey = (item: string, timeframe: string, { from, to }: Span) => `${item}|${timeframe}|${from}-${to}`;

/**
 * `held` with a history frame's `rows` merged by bucket, as the wire says a client merges a load's later frames
 * (oldest first, each next one newer) and a reach's (older); a frame's row replaces the held one at its `t`. A new
 * array each time. A load's first frame (`load`) is not merged: it replaces.
 */
export function mergeHistory(held: Row[], rows: Row[]): Row[] {
  if (rows.length === 0) return held.slice();
  if (held.length === 0) return rows;
  if (rows.at(-1)!.t < held[0]!.t) return [...rows, ...held];
  if (rows[0]!.t > held.at(-1)!.t) return [...held, ...rows];
  const fresh = new Set(rows.map((one) => one.t));
  return held
    .filter((one) => !fresh.has(one.t))
    .concat(rows)
    .sort((a, b) => a.t - b.t);
}

/**
 * Holds the pair's rows while any reader is on it: a load's first history frame replaces them, so a reload never
 * mixes two vendors' bars; its next frames and a reach's merge by bucket ([`mergeHistory`]); a live row replaces its
 * `t` or goes in order, and the rows take a new identity whenever the node is rebuilt, so a reader comparing them hears every change but a tick's.
 * A live frame wakes `wake` only when the bars' shape changes (a new bar, a bar closing): a tick rewriting the last row
 * wakes no one, and the surface that draws that row hears it off `subscribeBars`. Nothing until the first history or status frame,
 * but the rows a return finds kept ([`join`]). The last `leave` unsubscribes.
 */
export function joinPair(item: string, timeframe: string, adjustment: string | undefined, session: Session | undefined, pin: string | undefined, wake: () => void): { node(): BarsNode | undefined; leave(): void } {
  const key = pairKey(item, timeframe, adjustment, session, pin);
  return join(key, wake, (held) =>
    feedBars(item, timeframe, adjustment, session, pin, {
      history: (frames, load) => {
        held.rows = load ? frames.map(row) : mergeHistory(held.rows, frames.map(row));
        held.kept &&= !load;
        held.epoch++;
        publish(held);
      },
      live: (frames) => {
        // In place: the array is the history a pane rebuilds on, and its own tail already took the tick (`subscribeBars`).
        // A close for an earlier t (it may land after the next bar formed) replaces that row where it is;
        // a forming frame older than the tail, or for a closed row, is dropped, as the pane's `applyBar` drops it.
        const rows = held.rows;
        const was = rows.length;
        let reshaped = false;
        for (const frame of frames) {
          const at = rows.findLastIndex((one) => one.t <= frame.t);
          const stale = !frame.closed && (frame.t < (rows.at(-1)?.t ?? -Infinity) || (at >= 0 && rows[at]!.t === frame.t && rows[at]!.closed !== false));
          if (stale) continue;
          if (at >= 0 && rows[at]!.t === frame.t) {
            reshaped ||= (rows[at]!.closed === false) === frame.closed;
            rows[at] = row(frame);
          } else rows.splice(at + 1, 0, row(frame));
        }
        // A cold load's live rows come before its history: published alone they would frame a forming bar as the series.
        if (held.node === undefined || (!reshaped && rows.length === was)) return;
        held.rows = rows.slice();
        publish(held);
      },
      status: (status) => {
        held.status = status;
        if (status.error != null && held.kept) {
          held.rows = [];
          held.kept = false;
        }
        // With no bars the refusal shows in their place, which kept bricks would cover.
        if (status.error != null && held.rows.length === 0) dropStyles(key);
        publish(held);
      },
      from: () => held.rows[0]?.t,
    }),
  );
}

/** A frozen pane's rows: one `get` of `[from, to)` off the store, as the kernel pane loaded them, and no stream. */
export function joinSpan(item: string, timeframe: string, span: Span, wake: () => void): { node(): BarsNode | undefined; leave(): void } {
  return join(spanKey(item, timeframe, span), wake, (held) => {
    const query = new URLSearchParams({ symbols: item, timeframe, from: String(span.from), to: String(span.to), store_only: "1", limit: "10000" });
    return getBars(item, timeframe, query.toString(), (frames, error, got) => {
      held.rows = frames?.map(row) ?? [];
      held.kept = false;
      held.epoch++;
      // A past window off the store: no tape, and the page names no session; a hole in it is the refusal's gaps.
      const adjusted = got.adjustment ? got.adjustment !== "raw" : null;
      held.status = { provider: got.provider, liveness: frames ? "historical" : null, delay_s: null, last_tick_utc: null, session: null, adjusted, error, code: got.code, gaps: got.gaps };
      publish(held);
    });
  });
}

/** The read a view's pane takes, keyed by its item (`view.symbol`): its frozen span's `get`, else its pair's stream; null for none. */
function keyOf(view: View | undefined): string | null {
  const { symbol, timeframe, window: span } = view ?? {};
  if (!symbol || !timeframe) return null;
  if (span == null) return pairKey(symbol, timeframe, view?.adjust_dividends ? DIVIDENDS : undefined, view?.session ?? undefined, view?.pin ?? undefined);
  return spanKey(symbol, timeframe, span);
}

/** The node at `key`: its pair's, or before a reader's effect joins one, the kept one it will open on; so a return's first render draws. */
const nodeAt = (key: string | null): BarsNode | undefined => (key === null ? undefined : (pairs.get(key)?.node ?? kept.get(key)));

/** Joins the read `view`'s pane takes ([`keyOf`]), null where it takes none. */
export function joinView(view: View | undefined, wake: () => void): { node(): BarsNode | undefined; leave(): void } | null {
  if (keyOf(view) === null) return null;
  const { timeframe, window: span, adjust_dividends, session, pin } = view as View & { symbol: string; timeframe: string };
  const item = (view as View & { symbol: string }).symbol;
  return span != null ? joinSpan(item, timeframe, span, wake) : joinPair(item, timeframe, adjust_dividends ? DIVIDENDS : undefined, session ?? undefined, pin ?? undefined, wake);
}

/**
 * Joins `view`'s read for a surface; its leave. The pair takes each frame at once, `wake` runs in the next animation
 * frame: a load's history frames, the kernel's 4,096 rows each, render the surface once, not once a frame.
 */
export function watchView(view: View | undefined, wake: () => void): () => void {
  return joinView(view, () => schedule("bars", wake))?.leave ?? (() => {});
}

/**
 * The bars of the pane at `chart` (`desk/<id>/chart[/<n>]`); null reads none. The view's `instrument` rides before the first frame.
 * A live tick rewrites the last row in place and renders no reader; the rest render when the bars' shape changes. A surface
 * that needs less takes [`useBarsPick`].
 */
export function useChartBars(chart: string | null): { data: BarsNode | undefined; error: Error | null } {
  const { view, instrument, error } = useBarsView(chart);
  const key = keyOf(view);
  const subscribe = useCallback((wake: () => void) => watchView(view, wake), [view]);
  const held = () => nodeAt(key);
  const node = useSyncExternalStore(subscribe, held, held);
  const data = useMemo(() => (node ? { ...node, instrument } : instrument === undefined ? undefined : { instrument }), [node, instrument]);
  return { data, error };
}

/**
 * What `select` reads off the bars of the pane at `chart`, and its `instrument`, rendering the caller only when that changes
 * (`Object.is`): a primitive, or a value the store keeps whole, such as `rows` (new on every change but a tick's).
 */
export function useBarsPick<S>(chart: string | null, select: (node: BarsNode | undefined, instrument: WireSpec | null | undefined) => S): S {
  const { view, instrument } = useBarsView(chart);
  const key = keyOf(view);
  const subscribe = useCallback((wake: () => void) => watchView(view, wake), [view]);
  const held = () => select(nodeAt(key), instrument);
  return useSyncExternalStore(subscribe, held, held);
}

// A pane's rows in a chart style, the kernel's.

/** A styled row as the pane draws it: a brick's direction and Point & figure's one-step-back level beside the bar. */
export type StyledRow = Row & { up?: boolean; back?: number };
/**
 * A pane's styled rows: `refused` the kernel's words when it would not style them (`too_many_rows`), the rows then
 * empty. `epoch` moves when the rows are others than an in-place change (a history frame, a shorter series, a refusal);
 * within one epoch `from` is the first row the last frame changed, which a pane writes in place.
 */
export type StyledNode = { rows: StyledRow[]; refused: string | null; epoch: number; from: number };

/** `kept` while its rows are a left series', its own load's not yet framed. */
type Styled = { node: StyledNode | undefined; kept: boolean; heard: Set<() => void>; stop: () => void };
const styles = new Map<string, Styled>();

const styledRow = ({ t, o, h, l, c, v, closed, up, back }: StyledFrame): StyledRow => ({
  t,
  o,
  h,
  l,
  c,
  v,
  ...(closed ? {} : { closed }),
  ...(up === undefined ? {} : { up }),
  ...(back === undefined ? {} : { back }),
});

/**
 * Held rows with a styled frame folded in, as the kernel's frames say: a brick history frame (its rows carry `n`) and a
 * `from` frame truncate at their first row's `n` and append; a Heikin Ashi history frame (no `n`) merges by bucket, as
 * time bars; an empty history frame empties them. A new array each time, which the pane rebuilds on.
 */
export function foldStyled(held: StyledRow[], frames: StyledFrame[], at: { history: true } | { from: number }): StyledRow[] {
  const rows = frames.map(styledRow);
  if ("from" in at) return held.slice(0, at.from).concat(rows);
  // An empty history frame is an empty series (a fold of no bars).
  if (rows.length === 0) return [];
  const n = frames[0]!.n;
  if (n !== undefined) return held.slice(0, n).concat(rows);
  const fresh = new Set(rows.map((row) => row.t));
  return held.filter((row) => !fresh.has(row.t)).concat(rows).sort((a, b) => a.t - b.t);
}

function holdStyled(key: string, wake: () => void, open: (held: Styled, publish: (node: StyledNode) => void) => () => void): { node(): StyledNode | undefined; leave(): void } {
  let held = styles.get(key);
  if (!held) {
    const node = taken(keptStyles, key);
    const one: Styled = { node, kept: node !== undefined, heard: new Set(), stop: () => {} };
    styles.set(key, one);
    one.stop = open(one, (node) => {
      one.node = node;
      one.kept = false;
      for (const hear of one.heard) hear();
    });
    held = one;
  }
  const joined = held;
  joined.heard.add(wake);
  return {
    node: () => joined.node,
    leave: () => {
      joined.heard.delete(wake);
      if (joined.heard.size > 0) return;
      styles.delete(key);
      joined.stop();
      if (joined.node?.rows.length) keep(keptStyles, key, { ...joined.node, epoch: 0 });
    },
  };
}

/** The styled rows kept of the pair at `pair` go, its load refused: a held series' to none, a left one's altogether. */
function dropStyles(pair: string): void {
  for (const key of keptStyles.keys()) if (key.startsWith(`${pair}|`)) keptStyles.delete(key);
  for (const [key, one] of styles) {
    if (!one.kept || !key.startsWith(`${pair}|`)) continue;
    // An epoch no load has: the next one's is another.
    one.node = { rows: [], refused: null, epoch: -1, from: 0 };
    one.kept = false;
    for (const hear of one.heard) hear();
  }
}

const styledKey = (view: View, words: StyleWords) => `${keyOf(view)}|${JSON.stringify(styleQuery(words))}`;

/** The read a view's pane takes in `words`' style: its frozen span's one styled `get`, else its pair's styled stream. */
export function joinStyled(view: View, words: StyleWords, wake: () => void): { node(): StyledNode | undefined; leave(): void } | null {
  if (keyOf(view) === null) return null;
  const { timeframe, window: span, adjust_dividends, session, pin } = view as View & { symbol: string; timeframe: string };
  const item = (view as View & { symbol: string }).symbol;
  return holdStyled(styledKey(view, words), wake, (_held, publish) => {
    if (span != null) {
      const query = new URLSearchParams({ symbols: item, timeframe, from: String(span.from), to: String(span.to), store_only: "1", limit: "10000" });
      for (const [word, value] of Object.entries(styleQuery(words))) query.set(word, String(value));
      return getBars(item, timeframe, query.toString(), (frames, error) => publish({ rows: frames?.map(styledRow) ?? [], refused: error, epoch: 1, from: 0 }));
    }
    let [rows, epoch, afresh] = [[] as StyledRow[], 0, true];
    return feedStyled(item, timeframe, adjust_dividends ? DIVIDENDS : undefined, session ?? undefined, pin ?? undefined, words, {
      rows: (frames, at) => {
        // The first history frame after a (re)stream is the series afresh: nothing held is merged into it.
        const held = afresh && "history" in at ? [] : rows;
        afresh = afresh && !("history" in at);
        const next = foldStyled(held, frames, at);
        const from = "from" in at ? at.from : 0;
        if ("history" in at || next.length < rows.length) epoch += 1;
        rows = next;
        publish({ rows, refused: null, epoch, from });
      },
      restart: () => {
        afresh = true;
      },
      refused: (reason) => {
        rows = [];
        epoch += 1;
        publish({ rows, refused: reason, epoch, from: 0 });
      },
    });
  });
}

/** The styled rows of the pane at `chart` in `words`' style; null words (a time-bar style, or no box yet) read none. */
export function useStyledBars(chart: string | null, words: StyleWords | null): StyledNode | undefined {
  const { view } = useBarsView(chart);
  const key = words === null || !view || keyOf(view) === null ? null : styledKey(view, words);
  const subscribe = useCallback((wake: () => void) => (words === null || !view ? () => {} : (joinStyled(view, words, wake)?.leave ?? (() => {}))), [view, words]);
  return useSyncExternalStore(subscribe, () => (key === null ? undefined : (styles.get(key)?.node ?? keptStyles.get(key))));
}
