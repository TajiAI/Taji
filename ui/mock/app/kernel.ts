// A fake kernel behind `fetch` and `WebSocket`, for the routes `packages/plugin/state/wire.ts` uses: the
// token, reads from the scene's tree, `/ws/market` whose bar subscriptions answer the
// scene's `chart/series` entry for the pair as history and status, then hear `__bar`, whose indicators streams frame each binding of the scene's `chart/series` entry as the kernel does, whose positions streams push each
// account node's `positions` and `day` as the kernel's view does, again on each change framed for it, whose `depth` and `trades` streams frame the scene's read, then hear `__ticks`, whose plugin-product streams hear `__product`, `/ws/live` that hears `__push`, `/ws/agent` whose subscription opens on a desk's chat's frames and replays the scene's frames on a prompt, a steer framed and a `next` queued; the window's settings; and the window's preload, `window.taji`, whose
// update is the scene's `update` and which, but in a `browser` scene, holds the link sheet and installed plugins' frames, and in a `popout` one the Agent's own window. The voice session is the scene's `voice` script, then what `__voice` says, seated at `openVoice`'s
// signature (`voiceState.ts` `seat`), never a socket or a microphone; the scene's `microphones` are the devices the page lists. Anything
// else is 404 and a console error. Nothing leaves the page.
import { DataType, Float64, Table, tableFromIPC, tableFromJSON, tableToIPC, Utf8, vectorFromArray } from "apache-arrow";
import { book, orderListed } from "./book";
import { bookRead } from "./tradingBook";
import { watchMessage, type Watch } from "@taji/kit/chart/alerts";
import type { BarsReply, Indicator } from "../../../plugins/chart/ui/marks";
import type { Row, LinkNode, BarFrame, BarsNode as Bars } from "@taji/plugin";
import type { CatalogRow } from "../../../plugins/chart/ui/Catalog";
import type { DeskRow, Dir, Link, LayoutNode, LayoutRow, Node, PaneKind, Tree } from "@taji/kit/shell/layout";
import { clampAt, MIN, panesOf, rects } from "../../src/shell/layout";
import type { DraftNode, TicketNode, TicketRead } from "@taji/kit/trade/ticket";
import type { StudyRun } from "@taji/kit/state/study";
import type { DrawingRead, ProfileRead, VolumeProfile } from "../../../plugins/chart/ui/figures";
import { specOf, type WireSpec } from "@taji/kit/chart/instrument";
import { ARROW, chainPath, dataAnswer, dayQuotesArrow, plain, type DayJson } from "@taji/plugin/test/data";
import { anchoredVwap, brickBox, profileOf, regression, styledRows, type Brick, type StyleAsk } from "./figures";
import { barRows, brickRows, indicatorRows } from "@taji/plugin/test/rows";
import type { Scene, VoiceSay } from "./scenes";
import { seat as seatVoice, type Open } from "../../src/agent/voiceState";
import { exitPrice, type Funds, priced, shares } from "./ticket";
import { tradesAs } from "./items";
import { check as checkAsk, compare, micro, route as routed, sessions, type Account, type IdeaAsk, type IdeaCompare, type Order, type Route } from "./compare";
import { equityLanes } from "./coverage";
import type { components } from "@taji/wire";
import linkForms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import WIRE_CATALOG from "../../../engine/crates/taji/tests/fixtures/wire/catalog.json";
import { statsRow } from "./optstats";
import { clockOf, fold, foldDepth, GLOBEX, type Hours, hoursOf, prevCloseOf, RTH, stepOf } from "./fold";
import { heatDepth, heatPrints, type HeatSpec } from "./heat";
import { cleared, legsAsked, seatLegs } from "./legs";
import { layerCsp, layerDocument } from "./layerDoc";
import type { Coverage } from "../../src/data/model";

/** A scene's bars entry: the window's node, with the indicators the fake kernel streams off it. */
type BarsNode = Bars & BarsReply;

type Mock = Window & {
  /** Sends one change to every open `/ws/live`: `__push("changed", { path })`. */
  __push: (event: string, data: unknown) => void;
  /** Sends one bar to every `/ws/market` subscription on its wire and appends it to its pane's bars, so a reread holds it. */
  __bar: (frame: BarFrame) => void;
  /** Patches a symbol's day (`quotes/<symbol>` in the tree) and frames it to every `/ws/market` quotes stream asking the symbol: a tick. */
  __quote: (symbol: string, patch: Partial<DayJson>) => void;
  /** Writes `rows` into the scene's `get/<product>` (a `depth` book whole, `trades` prints appended) and frames them to every `/ws/market` stream of the product on `symbol`: a book or a print; resolves once they are framed. */
  __ticks: (product: "depth" | "trades", symbol: string, rows: Record<string, unknown>[]) => Promise<void>;
  /** Frames `rows` of a plugin's `product` (`<plugin>.<name>`) to every `/ws/market` stream of it as a pushed batch: folded as the stream's `every` asks, its newest slice `forming`. */
  __product: (product: string, rows: Record<string, unknown>[]) => void;
  /** Plays one say of the scene's voice script on the open session, as the session hears it: a level a frame, as a voice moves it. */
  __voice: (say: VoiceSay) => void;
  /** Set before the page loads (`film.ts`): a prompt's answer comes a frame this many ms apart, a message's text a few words a
   *  frame, as an agent streams it; unset, the answer is one batch. */
  __agentPace?: number;
  /** Frames `frames` on `session`'s chat at once, kept for a later subscription; a `prompt` sets the session's hand
   *  `working`, a `done` sets it `done`. The caller times the frames. */
  __agent: (session: string, frames: [string, unknown][]) => void;
  /** The scene's tree, for a check that changes a node the page then rereads on a `__push`. */
  __tree: Record<string, unknown>;
  /** Every GET read the page made, `path?query`, in order (what a details pane reads). */
  __reads: string[];
};

const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
const encode = new TextEncoder();

type PanePosition = "left" | "right" | "above" | "below" | "tab";

const stackNode = (pane: number): Node => ({ stack: { panes: [pane], active: pane } });

/** A new desk's Trading layout, as the kernel lays it: the chart (`chart`, pane 1) over the book (6), beside the
 *  watchlist (2), alerts (4) and notes (5) in one stack; splits 3 and 7. */
const tradingLayout = (chart: LayoutNode["panes"][number], sync: LayoutNode["sync"]): LayoutNode => ({
  layout: {
    kind: "tree",
    value: {
      root: { split: { id: 3, dir: "row", at: 19, a: { split: { id: 7, dir: "col", at: 14, a: stackNode(1), b: stackNode(6) } }, b: { stack: { panes: [2, 4, 5], active: 2 } } } },
      focused: 1,
    },
  },
  popup: null,
  chart_pane_id: 1,
  sync,
  panes: [{ ...chart, paneId: 1 }, { paneId: 2, kind: "watchlist" }, { paneId: 4, kind: "alerts" }, { paneId: 5, kind: "notes" }, { paneId: 6, kind: "book" }],
});

function containsPane(node: Node, pane: number): boolean {
  return "stack" in node ? node.stack.panes.includes(pane) : containsPane(node.split.a, pane) || containsPane(node.split.b, pane);
}

function firstActive(node: Node): number {
  return "stack" in node ? node.stack.active : firstActive(node.split.a);
}

function stackOf(node: Node, pane: number): number[] | null {
  if ("stack" in node) return node.stack.panes.includes(pane) ? node.stack.panes : null;
  return stackOf(node.split.a, pane) ?? stackOf(node.split.b, pane);
}

function mapStack(node: Node, pane: number, fn: (stack: Extract<Node, { stack: unknown }>["stack"]) => Node): Node {
  if ("stack" in node) return node.stack.panes.includes(pane) ? fn(node.stack) : node;
  const a = mapStack(node.split.a, pane, fn);
  const b = mapStack(node.split.b, pane, fn);
  return a === node.split.a && b === node.split.b ? node : { split: { ...node.split, a, b } };
}

function splitTree(
  tree: Tree,
  anchor: number,
  pane: number,
  position: PanePosition,
  mint: () => number,
): { ok: true; tree: Tree } | { ok: false; status: number; body: { error: string; reason: string } } {
  const rect = rects(tree).panes.get(anchor);
  if (!rect) return { ok: false, status: 404, body: { error: "unknown_pane", reason: `no pane ${anchor}` } };
  if (position === "tab") {
    const root = mapStack(tree.root, anchor, (stack) => ({ stack: { panes: [...stack.panes, pane], active: pane } }));
    return { ok: true, tree: { root, focused: pane } };
  }
  const dir: Dir = position === "left" || position === "right" ? "row" : "col";
  const [start, extent] = dir === "row" ? [rect.x, rect.w] : [rect.y, rect.h];
  if (extent < 2 * MIN) return { ok: false, status: 409, body: { error: "no_room", reason: "a pane there would be too small to use" } };
  const newFirst = position === "left" || position === "above";
  const at = start + Math.floor(extent / 2);
  const root = mapStack(tree.root, anchor, (stack) => {
    const old: Node = { stack };
    const fresh = stackNode(pane);
    return { split: { id: mint(), dir, at, a: newFirst ? fresh : old, b: newFirst ? old : fresh } };
  });
  return { ok: true, tree: { root, focused: pane } };
}

/** `splitTree` with no anchor named, as the kernel's default place: beside the focused pane, else in the largest stack with room. */
function placeTree(tree: Tree, pane: number, position: PanePosition, mint: () => number): ReturnType<typeof splitTree> {
  const at = splitTree(tree, tree.focused, pane, position, mint);
  if (at.ok || at.status !== 409) return at;
  const stacks = [...rects(tree).panes].filter(([id]) => stackOf(tree.root, id)![0] === id).sort(([, a], [, b]) => b.w * b.h - a.w * a.h);
  for (const [anchor] of stacks) {
    const there = splitTree(tree, anchor, pane, position, mint);
    if (there.ok) return there;
  }
  return at;
}

/** The ids of every pane `layout` holds, its popup's included, in tree order (`Layout.panes`). */
function heldPanes(layout: LayoutNode | undefined): number[] {
  if (!layout) return [];
  const grid = layout.layout.kind === "tree" ? panesOf(layout.layout.value.root) : [];
  return layout.popup === null ? grid : [...grid, layout.popup];
}

/** Desk `desk`'s layout `id` made the active one: the active layout's node kept at `<desk>/layout@<its id>`, `id`'s taken
 *  from there; false when the scene holds no node for `id`. */
function activateLayout(tree: Record<string, unknown>, desk: string, id: number, push: (path: string) => void): boolean {
  const rows = tree[`${desk}/layouts`] as LayoutRow[] | undefined;
  const active = rows?.find((row) => row.active)?.id;
  if (!rows || active === undefined) return false;
  if (active === id) return true;
  const shelf = tree[`${desk}/layout@${id}`];
  if (!shelf) return false;
  tree[`${desk}/layout@${active}`] = tree[`${desk}/layout`];
  tree[`${desk}/layout`] = shelf;
  delete tree[`${desk}/layout@${id}`];
  tree[`${desk}/layouts`] = rows.map((row) => ({ ...row, active: row.id === id }));
  push(`${desk}/layouts`);
  push(`${desk}/layout`);
  return true;
}

function removeFromNode(node: Node, pane: number): [Node | null, number | null] {
  if ("stack" in node) {
    const ix = node.stack.panes.indexOf(pane);
    const panes = node.stack.panes.filter((id) => id !== pane);
    if (!panes.length) return [null, null];
    const active = node.stack.active === pane ? panes[Math.max(0, ix - 1)]! : node.stack.active;
    return [{ stack: { panes, active } }, active];
  }
  const inA = containsPane(node.split.a, pane);
  const [holder, sibling] = inA ? [node.split.a, node.split.b] : [node.split.b, node.split.a];
  const [left, heir] = removeFromNode(holder, pane);
  if (!left) return [sibling, firstActive(sibling)];
  return [{ split: { ...node.split, a: inA ? left : sibling, b: inA ? sibling : left } }, heir];
}

function takeTree(tree: Tree, pane: number): Tree | null {
  const [root, heir] = removeFromNode(tree.root, pane);
  if (!root) return null;
  return { root, focused: tree.focused === pane ? heir! : tree.focused };
}

function focusTree(tree: Tree, pane: number): Tree | null {
  if (!containsPane(tree.root, pane)) return null;
  const root = mapStack(tree.root, pane, (stack) => (stack.active === pane ? { stack } : { stack: { ...stack, active: pane } }));
  return { root, focused: pane };
}

function resizeNode(node: Node, split: number, at: number): Node {
  if ("stack" in node) return node;
  if (node.split.id === split) return { split: { ...node.split, at } };
  const a = resizeNode(node.split.a, split, at);
  const b = resizeNode(node.split.b, split, at);
  return a === node.split.a && b === node.split.b ? node : { split: { ...node.split, a, b } };
}

function repointChart(layout: LayoutNode["layout"], panes: LayoutNode["panes"], current: number | null): number | null {
  if (layout.kind !== "tree") return null;
  const live = new Set(panesOf(layout.value.root));
  const isChart = (id: number) => panes.some((p) => p.paneId === id && p.kind === "chart");
  if (current !== null && live.has(current) && isChart(current)) return current;
  return panesOf(layout.value.root).find(isChart) ?? null;
}

function maxLayoutId(node: LayoutNode): number {
  let max = node.popup ?? 0;
  for (const p of node.panes) max = Math.max(max, p.paneId);
  const walk = (n: Node) => {
    if ("stack" in n) for (const id of n.stack.panes) max = Math.max(max, id);
    else {
      max = Math.max(max, n.split.id);
      walk(n.split.a);
      walk(n.split.b);
    }
  };
  if (node.layout.kind === "tree") walk(node.layout.value.root);
  return max;
}

/** A new chart pane `id` with no symbol given, as the kernel binds one: on the focused chart's symbol and timeframe (the
 *  focused pane when a chart, else `chart_pane_id`), that chart's nodes copied under it. */
function bornChart(tree: Scene["tree"], desk: string, was: LayoutNode, id: number): LayoutNode["panes"][number] {
  const focused = was.layout.kind === "tree" ? was.layout.value.focused : null;
  const from = was.panes.find((pane) => pane.paneId === focused && pane.kind === "chart") ?? was.panes.find((pane) => pane.paneId === was.chart_pane_id);
  if (!from) return { paneId: id, kind: "chart" };
  const at = `${desk}/chart/${from.paneId}/`;
  for (const key of Object.keys(tree).filter((one) => one.startsWith(at))) tree[`${desk}/chart/${id}/${key.slice(at.length)}`] = tree[key];
  return { paneId: id, kind: "chart", ...(from.symbol ? { symbol: from.symbol } : {}), ...(from.timeframe ? { timeframe: from.timeframe } : {}) };
}

const KINDS = ["equity", "index", "future", "option", "crypto", "future_option", "forex", "continuous", "parent", "spread", "series"];
/** A spread's legs follow its `spread:` item in a list, each `buy:` or `sell:`. */
const isLeg = (item: string) => /^(buy|sell):/.test(item);
/** The items of a `symbols` list, a spread's legs joined to it. */
const itemsOf = (symbols: string): string[] =>
  symbols.split(",").reduce<string[]>((items, one) => (isLeg(one) && items.length > 0 ? [...items.slice(0, -1), `${items.at(-1)},${one}`] : [...items, one]), []);
/** The text of an item (`index:$SPX` → `$SPX`), which the scenes name their symbols by. */
const textOfItem = (item: string) => item.slice(item.indexOf(":") + 1);
/** The class a row of an item's kind carries: a roll and a parent are futures. */
const classOfItem = (item: string) => {
  const kind = item.slice(0, item.indexOf(":"));
  return kind === "continuous" || kind === "parent" ? "future" : kind;
};
/** The kernel's edge on items: each `kind:text`; the 400 body of the first that is not. */
function badItems(items: string[]): object | null {
  for (const item of items) {
    const kind = item.slice(0, Math.max(item.indexOf(":"), 0));
    if (!KINDS.includes(kind)) return { error: "bad_ask", reason: `${item || "an empty item"} names no kind: write kind:text, as equity:AAPL (kinds: ${KINDS.join(", ")})` };
  }
  return null;
}
const CLASS_BESIDE = { error: "bad_ask", reason: "class beside symbols: each item names its own kind" };
/** A read's refusal at the edge: `class` beside `symbols`, or an item with no kind. */
function badAsk(words: URLSearchParams): object | null {
  const symbols = words.get("symbols");
  if (symbols === null) return null;
  return words.has("class") ? CLASS_BESIDE : badItems(itemsOf(symbols));
}

type Cells = Record<string, unknown>[];
const instantOf = (row: Record<string, unknown>) => Number(row.ts_ms ?? Number(row.ts_utc) * 1000);
/** The most rows a `GET /get` answer holds (`hub/get.rs` `MAX_LIMIT`). */
const MAX_ROWS = 10_000;

/** The kernel's stamps of a row folded from `rows`, each where a row states it: `knowable_utc` the max, `recorded` all, `stated` any. */
function kernelStamps(rows: Cells): Record<string, unknown> {
  const held = (name: string) => rows.some((row) => name in row);
  return {
    ...(held("knowable_utc") && { knowable_utc: Math.max(...rows.map((row) => Number(row.knowable_utc ?? 0))) }),
    ...(held("recorded") && { recorded: rows.every((row) => row.recorded !== false) }),
    ...(held("stated") && { stated: rows.some((row) => row.stated === true) }),
  };
}

/**
 * A feature product's base rows as the kernel folds them for `every` (`docs/plugins/layer.md`): the rows of a slice of `grid`
 * (a row falling in the slice its `ts_ms`, else `ts_utc` seconds, starts in, one in none dropped; a change of `step` opening one) become, by
 * `shape`, `cells`: one row, `price` the ascending union, each other list column its max per price over the rows stating it (its sum
 * where `sums` names it, a column declaring `fold = "sum"`; a scalar of `sums` summed over the rows),
 * every other scalar the last row's; `values` and `profile`: the last row; `marks`: a row per (`price`, `side`) ascending, `size`
 * summed, every other column the group's last row's. A `cells` row and a `marks` group carry their rows' `kernelStamps`. Each row is stamped at the slice start;
 * `forming` is false throughout: the caller marks or drops the newest slice. Where `figured` (`figures = "footprint"`), a `cells` slice's `volume`,
 * `delta`, `max_delta` and `min_delta` are filled as the kernel's (`taji-trading/src/fold.rs`); the mock computes no other footprint figure.
 */
function foldRows(rows: Cells, grid: Grid, shape: string, sums: ReadonlySet<string>, figured: boolean): Cells {
  const groups: Cells[] = [];
  let key = "";
  for (const row of [...rows].sort((a, b) => instantOf(a) - instantOf(b))) {
    const span = grid(instantOf(row));
    if (!span) continue;
    const slot = `${span[0]}|${row.step}`;
    if (slot !== key) groups.push([]);
    key = slot;
    groups.at(-1)!.push(row);
  }
  return groups.flatMap((members) => {
    const [start, end] = grid(instantOf(members[0]!))!;
    const last = members.at(-1)!;
    const stamp = { ts_utc: Math.floor(start / 1000), ...("ts_ms" in last || shape === "cells" ? { ts_ms: start } : {}), forming: false };
    const stated = (name: string) => members.some((row) => name in row);
    const totals = Object.fromEntries([...sums].filter((name) => stated(name) && !Array.isArray(last[name])).map((name) => [name, members.reduce((n, row) => n + Number(row[name] ?? 0), 0)]));
    if (shape === "values" || shape === "profile") return [{ ...last, ...totals, ...stamp, ...("span_ms" in last && { span_ms: end - start }) }];
    if (shape === "marks") {
      const sums = new Map<string, { rows: Cells; size: number }>();
      for (const row of members) {
        const at = JSON.stringify([row.price, row.side ?? null]);
        sums.set(at, { rows: [...(sums.get(at)?.rows ?? []), row], size: (sums.get(at)?.size ?? 0) + Number(row.size ?? 0) });
      }
      const side = (row: Record<string, unknown>) => (row.side == null ? -Infinity : Number(row.side));
      const groups = [...sums.values()].map(({ rows, size }) => ({ row: rows.at(-1)!, rows, size }));
      return groups.sort((a, b) => Number(a.row.price) - Number(b.row.price) || side(a.row) - side(b.row)).map(({ row, rows, size }) => ({ ...row, ...kernelStamps(rows), ...stamp, size }));
    }
    const price = [...new Set(members.flatMap((row) => row.price as number[]))].sort((a, b) => a - b);
    const place = new Map(price.map((one, i) => [one, i]));
    const lists = Object.fromEntries(
      Object.keys(last)
        .filter((name) => name !== "price" && Array.isArray(last[name]))
        .map((name) => {
          const column = price.map((): number | null => null);
          for (const row of members)
            (row.price as number[]).forEach((one, i) => {
              const v = (row[name] as (number | null)[])[i];
              const at = place.get(one)!;
              if (v != null) column[at] = sums.has(name) ? (column[at] ?? 0) + v : Math.max(column[at] ?? v, v);
            });
          return [name, column];
        }),
    );
    return [
      {
        ...last,
        ...lists,
        ...totals,
        ...(figured && figuresOf(members)),
        ...stamp,
        span_ms: end - start,
        price,
        ...kernelStamps(members),
      },
    ];
  });
}

/** A footprint slice's scalar figures over its base rows in time order, a null adding nothing: `volume` and `delta` null where the summed `value` is not above 0, as the kernel's; `max_delta` and `min_delta` its running delta's extremes. */
function figuresOf(members: Cells) {
  const stated = (row: Record<string, unknown>, name: string) => ((row[name] ?? []) as (number | null)[]).filter((v): v is number => v != null);
  const sum = (values: number[]) => values.reduce((a, b) => a + b, 0);
  let [now, max, min] = [0, 0, 0];
  for (const row of members) {
    const [buy, sell] = [stated(row, "buy"), stated(row, "sell")];
    now += sum(buy) - sum(sell);
    [max, min] = [Math.max(max, now), Math.min(min, now)];
  }
  const volume = sum(members.flatMap((row) => stated(row, "value")));
  return { volume: volume > 0 ? volume : null, delta: volume > 0 ? now : null, max_delta: max, min_delta: min };
}

/** A plugin product's open stream: its fold, and for a `marks` one the rows of its newest slice, held until a later row closes it. */
type ProductStream = { product: string; grid: Grid | null; shape: string | undefined; sums: ReadonlySet<string>; figured: boolean; open: Cells };

/** The rows an `every` stream frames for a pushed batch: the newest slice `forming`, but a `marks` one held in `stream.open`
 *  and framed with the batch whose later row closes it. */
function pushed(rows: Cells, grid: Grid, shape: string, stream: ProductStream): Cells {
  if (shape !== "marks") return foldRows(rows, grid, shape, stream.sums, stream.figured).map((row, i, all) => (i === all.length - 1 ? { ...row, forming: true } : row));
  const all = [...stream.open, ...rows];
  const start = (row: Record<string, unknown>) => grid(instantOf(row))?.[0];
  const newest = Math.max(...all.map((row) => start(row) ?? -Infinity));
  stream.open = all.filter((row) => start(row) === newest);
  return foldRows(all.filter((row) => start(row) !== newest), grid, shape, stream.sums, stream.figured);
}

/** `status` the stream status a plugin product's stream frames before its rows, as a bars node's `liveness` and `delay_s` state its feed's; none frames none. */
type Held = { rows?: Cells; heat?: HeatSpec; status?: { liveness: string; delay_s?: number | null } };
type Make = (spec: HeatSpec, from: number, to: number) => Cells;
/** A plugin product's rows for `[from, to)` seconds: a `heat` node's made by `make`, then its own (`__product`'s past a `heat` node's span) by `ts_utc`. */
const heldRows = (held: Held, make: Make, from: number | null, to: number | null): Cells => [
  ...(held.heat ? make(held.heat, from ?? held.heat.from, to ?? held.heat.to) : []),
  ...(held.rows ?? []).filter((row) => (from === null || Number(row.ts_utc) >= from) && (to === null || Number(row.ts_utc) < to)),
];

/** Whether a row starts at or after `ms`, scanning a `heat` node's recorded span in doubling pieces. */
function rowFrom(held: Held, make: Make, ms: number): boolean {
  if (held.rows?.some((row) => instantOf(row) >= ms)) return true;
  if (!held.heat) return false;
  for (let a = Math.floor(ms / 1000), step = 60; a < held.heat.to; a += step, step *= 2) if (make(held.heat, a, Math.min(a + step, held.heat.to)).some((row) => instantOf(row) >= ms)) return true;
  return false;
}

/**
 * Rows as the kernel's Arrow IPC stream: `tableFromJSON` dictionary-encodes a string column, which the kernel serves plain Utf8, and
 * drops one every row leaves null, served all-null Float64 as the kernel's figures are.
 */
const ipcOf = (rows: Record<string, unknown>[]) => {
  const table = tableFromJSON(rows);
  const plain = (name: string) => vectorFromArray(table.getChild(name)!.toArray() as (string | null)[], new Utf8());
  const names = [...new Set(rows.flatMap((row) => Object.keys(row)))];
  const served = (name: string) => {
    const column = table.getChild(name);
    if (!column) return vectorFromArray(rows.map(() => null), new Float64());
    return DataType.isDictionary(column.type) ? plain(name) : column;
  };
  return tableToIPC(new Table(Object.fromEntries(names.map((name) => [name, served(name)]))), "stream") as Uint8Array<ArrayBuffer>;
};
const arrowOf = (rows: Cells) => new Response(ipcOf(rows), { status: 200, headers: { "content-type": ARROW } });

type Listed = { product: string; shape?: string | null; figures?: string | null; columns?: { name: string; fold?: string }[] };
const listedOf = (tree: Scene["tree"], product: string) => (node(tree, "plugins") as { products?: Listed[] }[] | undefined)?.flatMap((plugin) => plugin.products ?? []).find((one) => one.product === product);
/** A plugin product's shape in the scene's catalogue, undefined where none is listed. */
const shapeOf = (tree: Scene["tree"], product: string) => listedOf(tree, product)?.shape ?? undefined;
/** Whether a plugin product's folded slices carry footprint figures. */
const figuredOf = (tree: Scene["tree"], product: string) => listedOf(tree, product)?.figures === "footprint";
/** The names of a plugin product's columns declaring `fold = "sum"`. */
const sumsOf = (tree: Scene["tree"], product: string): ReadonlySet<string> => new Set(listedOf(tree, product)?.columns?.filter((column) => column.fold === "sum").map((column) => column.name));

/** The slice `[start, end)`, ms, a row at `ms` falls in; null where it is in none. */
type Grid = (ms: number) => readonly [number, number] | null;
const utcGrid = (everyMs: number): Grid => (ms) => {
  const start = Math.floor(ms / everyMs) * everyMs;
  return [start, start + everyMs];
};
/** `grid=session`: a slice a session of `cls` under `session` (absent: a future's `extended`, else `regular`): a future's whole tape its Globex day, as the kernel's; any other class `hoursOf` gives none, a New York day (the kernel's crypto day is UTC's). */
function sessionGrid(cls: string, session: string | null): Grid {
  const { open, close, shift } = hoursOf(cls, session ?? (cls === "future" ? "extended" : "regular")) ?? (cls === "future" ? GLOBEX : { open: 0, close: 1440, shift: 0 });
  return (ms) => {
    const t = Math.floor(ms / 1000);
    const { minute } = clockOf(t, shift);
    if (minute < open || minute >= close) return null;
    const start = (t - (t % 60) - (minute - open) * 60) * 1000;
    return [start, start + (close - open) * 60_000];
  };
}
/** The longest `grid=range` read, seconds (`wire/data.rs` `MAX_RANGE_S`). */
const MAX_RANGE_S = 7 * 86_400;

/**
 * The slice, in ms, a stream or read's `every` (seconds) or `timeframe` word asks: NaN where it is no valid one. `timeframe` is the UTC
 * grid of its seconds: the mock has no session calendar, and its scenes are 1m.
 */
const sliceMs = (every: unknown, timeframe: unknown): number | null =>
  timeframe !== undefined && timeframe !== null ? (stepOf(String(timeframe)) ?? NaN) * 60_000 : every === undefined || every === null ? null : /^\d+(\.\d{1,3})?$/.test(String(every)) ? Math.round(Number(every) * 1000) : NaN;

/** A fold's grid as asked: `ms` a UTC slice's width, `bars` where `timeframe` asks it, else a `grid` word. */
type Fold = { ms: number; bars: boolean; grid?: undefined } | { ms?: undefined; bars?: undefined; grid: "session" | "range" };

/**
 * The fold `word` (a read's or stream's) asks of `product`, as `wire/data.rs` `step_of`: one of `every` (seconds), `timeframe` and
 * `grid` (`session` or `range`, a read's alone), null for none; a string the 400's reason.
 */
function foldOf(product: string, shape: string | undefined, word: (name: string) => string | null, stream: boolean): Fold | null | string {
  const asked = ["every", "timeframe", "grid"].flatMap((name) => {
    const raw = word(name);
    return raw === null ? [] : [[name, raw] as const];
  });
  if (!shape) {
    const one = asked.find(([name]) => name !== "timeframe");
    return one ? `\`${one[0]}\` folds a feature product's rows: \`${product}\` has no shape` : null;
  }
  const [first, second] = asked;
  if (!first) return null;
  if (second) return `a fold takes one of \`every\`, \`timeframe\` and \`grid\`: not \`${first[0]}\` and \`${second[0]}\``;
  const [name, raw] = first;
  if (name === "grid") {
    if (raw !== "session" && raw !== "range") return `grid is \`session\` or \`range\`: not \`${raw}\``;
    if (raw === "range" && stream) return "grid=range folds a read's from and to: a stream takes every, timeframe or grid=session";
    return { grid: raw };
  }
  const ms = name === "every" ? sliceMs(raw, null)! : sliceMs(null, raw)!;
  if (name === "every" && !(ms >= 100 && ms <= 3_600_000)) return `every is seconds to the millisecond, 0.1 to 3600: not \`${raw}\``;
  if (name === "timeframe" && !(ms > 0)) return `timeframe ${raw}: 1m to 4h and their multiples, as bars' intraday ones`;
  return { ms, bars: name === "timeframe" };
}

/**
 * `get/<product>` of a plugin's product where the scene holds a `heat` spec (its rows made for the asked `from`/`to`) or the ask carries
 * `every`, `timeframe` or `grid` (the kernel folds any feature product with a shape, `foldRows`; `foldOf`); undefined for any other ask. A `timeframe` ask
 * widens `from` and `to` to its bars' edges, and `grid=session` to its sessions', so none is read in part; `grid=range` is one slice over
 * `[from, to)`. The newest slice is `forming`
 * unless a recorded row at or past its end exists; a `marks` slice is served only closed (that, or ended by now). A `values` or `profile`
 * read starts with the slice of the newest row before `from` (`seed`). With `at`, the slices it has ended are final, the one holding it
 * and later ones left out.
 */
function cellsRead(tree: Scene["tree"], product: string, words: URLSearchParams, seed = true): Response | undefined {
  const held = node(tree, `get/${product}`) as Held | undefined;
  const shape = shapeOf(tree, product);
  const fold = foldOf(product, shape, (word) => words.get(word), false);
  if (!held || (fold === null && !held.heat)) return undefined;
  const make: Make = shape === "marks" ? heatPrints : heatDepth;
  const bad = (reason: string) => json(400, { error: "bad_ask", reason });
  if (typeof fold === "string") return bad(fold);
  const everyMs = fold?.ms ?? 0;
  const spanned = fold?.grid !== undefined;
  const [from, to, at, limit] = ["from", "to", "at", "limit"].map((word) => (words.has(word) ? Number(words.get(word)) : null));
  let grid = utcGrid(everyMs);
  if (fold?.grid === "session") grid = sessionGrid(classOfItem(words.get("symbols")?.split(",")[0] ?? ""), words.get("session"));
  let [first, end] = [from, to];
  if (fold?.grid === "range") {
    if (from === null) return bad(`get/${product} needs from`);
    const until = to ?? Math.floor(Date.now() / 1000);
    if (until - from > MAX_RANGE_S) return json(422, { error: "too_many_rows", reason: "grid=range spans 7 days at most: narrow from/to" });
    end = until;
    grid = (ms) => (ms >= from * 1000 && ms < until * 1000 ? [from * 1000, until * 1000] : null);
  } else if (fold?.bars || fold?.grid === "session") {
    // Back to the start of the slice holding `from`, on to the end of the one holding `to`'s last second.
    const [head, tail] = [from === null ? null : grid(from * 1000), to === null ? null : grid(to * 1000 - 1)];
    if (head) first = head[0] / 1000;
    if (tail) end = tail[1] / 1000;
  }
  const known = (row: Record<string, unknown>) => at === null || Number(row.knowable_utc ?? row.ts_utc) <= at;
  let rows = heldRows(held, make, first, end).filter(known);
  if (fold === null) return arrowOf(rows);
  if (seed && from !== null && (shape === "values" || shape === "profile")) {
    const before = heldRows(held, make, null, first).filter(known);
    if (before.length > 0) rows = [before.reduce((a, b) => (instantOf(b) >= instantOf(a) ? b : a)), ...rows];
  }
  const span = held.heat ? 1000 : (held.rows ?? []).reduce((max, row) => Math.max(max, Number(row.span_ms)), 0);
  if (shape === "cells" && !spanned && everyMs < span) return bad(`every is under ${product}'s column span of ${span} ms`);
  let slices = foldRows(rows, grid, shape!, sumsOf(tree, product), figuredOf(tree, product));
  const endOf = (row: Record<string, unknown>) => grid(instantOf(row))![1];
  if (at !== null) slices = slices.filter((row) => endOf(row) <= at * 1000);
  else if (slices.length > 0) {
    const newest = instantOf(slices.at(-1)!);
    const closes = endOf(slices.at(-1)!);
    const final = rowFrom(held, make, closes) || (shape === "marks" && closes <= Date.now());
    if (!final && shape === "marks") slices = slices.filter((row) => instantOf(row) !== newest);
    else if (!final) slices.at(-1)!.forming = true;
  }
  if (new Set(slices.map(instantOf)).size > MAX_ROWS && limit === null) return json(422, { error: "too_many_rows", reason: "narrow from/to or raise every" });
  if (limit !== null) slices = from === null ? slices.slice(-limit) : slices.slice(0, limit);
  return arrowOf(slices);
}

/** `layout` with pane `paneId`'s group `link`, the field dropped on null (`layout/set_link`, and `set_view {link}` on a chart). */
const relinked = (layout: LayoutNode, paneId: number, link: Link | null): LayoutNode => ({
  ...layout,
  panes: layout.panes.map((p) => {
    if (p.paneId !== paneId) return p;
    const { link: _, ...rest } = p;
    return link ? { ...rest, link } : rest;
  }),
});

/** The verbs that take an item (`symbol`, or `compare`'s list) and refuse bare text at the edge, as the kernel's `parse_symbols` does. */
const ITEM_VERBS = /\/(chart(\/\d+)?\/set_symbol|layout\/(add_pane|set_kind)|draft\/stage|watchlist\/(add|remove|flag)|watches\/add|plans\/(draft|open|arm|disarm|discard)|plans\/legs\/create|account\/market)$/;
function badVerb(at: string, body: unknown): object | null {
  if (typeof body !== "object" || body === null) return null;
  const { symbol, compare } = body as { symbol?: unknown; compare?: unknown };
  if (ITEM_VERBS.test(at) && typeof symbol === "string" && symbol !== "" && !symbol.startsWith("###")) return badItems(itemsOf(symbol));
  if (/\/chart(\/\d+)?\/set_view$/.test(at) && Array.isArray(compare)) return badItems(compare.map(String));
  return null;
}

/** The kernel's refusal of a one-click act (`wire/mod.rs` `one_click_refusal`): a `trading/` verb whose body holds
 *  `one_click` but `false`, while the served `taji.trading` holds no `one_click: true`. */
function oneClickOff(at: string, body: unknown, trading: unknown): boolean {
  const flag = typeof body === "object" && body !== null && "one_click" in body ? (body as { one_click: unknown }).one_click : false;
  return at.startsWith("trading/") && flag !== false && (trading as { one_click?: unknown } | null | undefined)?.one_click !== true;
}

/**
 * The page's `/ws/live`, `/ws/agent` or `/ws/market`: auth answered `hello`, then each header framed as the kernel frames
 * it, a batch in one task. `/ws/live`'s headers come stamped from the one counter where each change is sent (`liveSend`); the others count per socket.
 */
class LiveSocket {
  binaryType = "blob";
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  /** Its Agent subscriptions, by the client's id to the session it subscribed to. */
  readonly chats = new Map<string, string>();
  /** Its bar subscriptions, by the client's id; a styled one's `style` its words. */
  readonly wires = new Map<string, Wire>();
  /** Its positions subscriptions, by the client's id: each account and the row ids last sent for it. */
  readonly views = new Map<string, Map<string, Set<string>>>();
  /** Its indicators subscriptions, by the client's id: the scene's bars key and the bindings last sent. */
  readonly charts = new Map<string, { bars: string; sent: Set<string> | null }>();
  /** Its quotes subscriptions, by the client's id: the symbols asked. */
  readonly days = new Map<string, string[]>();
  /** Its `depth` and `trades` subscriptions, by the client's id: the product and the symbol asked, a depth's fold (`ticks`, `levels`). */
  readonly tapes = new Map<string, { product: string; symbol: string; fold: URLSearchParams }>();
  /** Its plugin-product subscriptions, by the client's id: the product and the grid its ask folds on, none for the rows as they are. */
  readonly products = new Map<string, ProductStream>();
  private seq = 0;
  private readonly live: boolean;
  private beat: ReturnType<typeof setInterval> | null = null;
  constructor(
    readonly url: string,
    private readonly authed: (socket: LiveSocket) => void,
    private readonly subscribed: (socket: LiveSocket, ask: Ask) => void,
  ) {
    this.live = new URL(url).pathname === "/ws/live";
    queueMicrotask(() => this.onopen?.(new Event("open")));
  }
  send(text: string) {
    const ask = JSON.parse(text);
    if (ask.type !== "auth") return this.subscribed(this, ask);
    this.frame([this.live ? helloSince(ask.since) : { type: "hello" }]);
    // The kernel's `beat`: without it the page counts a quiet scene's link dead after 25 s.
    if (this.live && beating) this.beat ??= setInterval(() => this.frame([{ type: "beat" }]), 10_000);
    this.authed(this);
  }
  close() {
    if (this.beat) clearInterval(this.beat);
    lives.delete(this);
    agents.delete(this);
    markets.delete(this);
    setTimeout(() => this.onclose?.(new CloseEvent("close", { code: 1000 })));
  }
  /** Each header, with its Arrow where `arrows` holds one at its index. */
  frame(headers: object[], arrows: Uint8Array[] = []) {
    const sent = headers.map((header, i) => {
      const json = encode.encode(JSON.stringify(this.live ? header : { ...header, seq: this.seq++ }));
      const arrow = arrows[i] ?? new Uint8Array();
      const bytes = new Uint8Array(4 + json.length + arrow.length);
      new DataView(bytes.buffer).setUint32(0, json.length, true);
      bytes.set(json, 4);
      bytes.set(arrow, 4 + json.length);
      return bytes.buffer;
    });
    queueMicrotask(() => {
      for (const data of sent) this.onmessage?.(new MessageEvent("message", { data }));
    });
  }
}
type Ask = { type: string; id: string; agent?: string; chart?: string; product?: string; symbols?: string[]; timeframe?: string; session?: string; provider?: string; accounts?: string[]; query?: string; ticks?: number; levels?: number; every?: number | string; grid?: string } & Partial<StyleAsk>;
/** A bar subscription; `provider` its pin; a styled one's `style` its words, `from` its series' first bar and `sent` the rows it last framed. */
type Wire = { symbol: string; timeframe: string; session?: string; provider?: string; hours?: Hours; waiting?: boolean; style?: StyleAsk; sent?: Row[]; from?: number };
const lives = new Set<LiveSocket>();
/** The kernel's `beat` on `/ws/live`; a `silent` scene holds it and every change's frame, so the page's last frame ages. */
let beating = true;
/** `/ws/live`'s one counter across the fake's sockets, as the kernel's `Stamper` stamps it where a change is sent. */
let liveSeq = 0;
/** Each `changed` path's newest stamp, the kernel's ring: a reopen's `since` is answered from it. */
const ring = new Map<string, number>();
/** The ring's depth, the kernel's `RING`; a `since` older than what it dropped is a resync. */
const RING = 4096;
let lost = 0;

/** A live hello: the current seq and, for a `since`, the paths stamped after it in stamp order, or `resync`. */
function helloSince(since: unknown): object {
  const hello = { type: "hello", seq: liveSeq };
  if (typeof since !== "number" || !Number.isSafeInteger(since)) return hello;
  if (since < lost || since > liveSeq) return { ...hello, resync: true };
  return { ...hello, paths: [...ring].filter(([, seq]) => seq > since).map(([path]) => path) };
}

/**
 * A `/ws/live` frame to send: a `changed` path (with its node's value, `node` beside it, where it is carried; never when
 * `bare`) or any whole header; `apart` heard by a later drain than the frames before it, as the kernel's may take a
 * chart node and its undo (`wire::ws` `an_object_and_its_undo_drained_apart_are_two_envelopes`).
 */
type LiveEvent = { type: string; path?: string; err?: string; node?: string; value?: unknown; bare?: boolean; apart?: boolean; logins?: unknown };

/** Whether a frame on `path` moves what the kernel's book reads (`wire/book.rs`' `moves`, `kernel.rs`' `moves_book`): a
 *  row's account, orders or fills and what hangs off them, the held exits, the link, the stage. */
export function movesBook(path: string | undefined): boolean {
  if (path === undefined) return false;
  if (path === "link" || path.startsWith("link/") || path === "ui/stage" || path === "trading/exits") return true;
  return /^trading\/(?!book(?:\/|$))[^/]+\/(?:account|orders|fills)(?:\/|$)/.test(path);
}

/** A `/ws/live` event and its stamp, minted where it is sent as the kernel's `changed()` mints it. */
type Stamped = { event: LiveEvent; seq: number };

/** `stamped` as the kernel's drains frame them: a new drain at each one sent `apart`. */
function liveOut(stamped: Stamped[]): object[] {
  const drains: Stamped[][] = [];
  for (const one of stamped) {
    if (one.event.apart || !drains.length) drains.push([]);
    drains.at(-1)!.push(one);
  }
  return drains.flatMap(drained);
}

/**
 * `stamped` as one of the kernel's drains frames them: every distinct `changed` path once per envelope at its newest
 * place, every other frame its own in order with the envelope of the changes before it flushed ahead.
 */
function drained(stamped: Stamped[]): object[] {
  const merged = ({ event }: { event: LiveEvent }) => event.type === "changed" && event.path !== undefined && !("record" in event);
  /** Each changed path's last place in the drain: the one it is sent at. */
  const newest = new Map(stamped.flatMap((one, i) => (merged(one) ? [[one.event.path!, i] as const] : [])));
  const out: object[] = [];
  let paths: { entry: object; seq: number }[] = [];
  const flush = () => {
    if (paths.length) out.push({ type: "changed", seq: paths.at(-1)!.seq, paths: paths.map(({ entry }) => entry) });
    paths = [];
  };
  stamped.forEach((one, i) => {
    const { event, seq } = one;
    if (!merged(one)) {
      flush();
      return void out.push({ ...event, seq });
    }
    ring.delete(event.path!);
    ring.set(event.path!, seq);
    while (ring.size > RING) {
      const [oldest, at] = ring.entries().next().value as [string, number];
      ring.delete(oldest);
      lost = at;
    }
    if (newest.get(event.path!) !== i) return;
    const { type: _, bare: __, apart: ___, ...entry } = event;
    paths.push({ entry, seq });
  });
  flush();
  return out;
}
const agents = new Set<LiveSocket>();
const markets = new Set<LiveSocket>();
/** The rows of one history frame on `/ws/market`, the kernel's (SPY 1m, eight frames, oldest first). */
const HISTORY_CHUNK = 4096;
/** A history's Arrow frames by its rows array, while they keep their length and last row (`__bar` writes the tail in place). */
const historyArrows = new WeakMap<Row[], { key: string; length: number; last: Row | undefined; arrows: Uint8Array[] }>();
/**
 * `rows` as the kernel frames a load, `HISTORY_CHUNK` rows an Arrow batch, oldest first. Kept, and made at install for
 * each scene pane, so a pane's first load times the window's work, not this page-thread stand-in's encoding: the
 * kernel encodes in its own process.
 */
function historyOf(rows: Row[], symbol: string, timeframe: string): Uint8Array[] {
  const key = `${symbol}|${timeframe}`;
  const held = historyArrows.get(rows);
  if (held && held.key === key && held.length === rows.length && held.last === rows.at(-1)) return held.arrows;
  const frames = rows.map((row) => ({ symbol, timeframe, ...row, closed: row.closed !== false }));
  const arrows: Uint8Array[] = [];
  for (let at = 0; at < frames.length; at += HISTORY_CHUNK) arrows.push(barRows(frames.slice(at, at + HISTORY_CHUNK)));
  historyArrows.set(rows, { key, length: rows.length, last: rows.at(-1), arrows });
  return arrows;
}


/** A pane's view picks the kernel sizes a brick box by. */
type ViewPicks = { style?: string; box?: number | null; settings?: { box_percent?: number | null }; instrument?: unknown; timeframe?: string; window?: unknown; session?: string | null; pin?: string | null };

/** `rows` as a future's regular (RTH) view: the bars starting inside 09:30-16:15 ET, folded from 09:30 into `timeframe`'s buckets. */
export const rthRows = (rows: Row[], timeframe: string): Row[] => fold(rows, timeframe, RTH);

/** `data/coverage/future`'s bars sources as the kernel serves them: both views of the Globex tape, `regular` (RTH) and `extended` (ETH). */
const futureLanes = (lanes: Coverage): Coverage => ({
  ...lanes,
  rows: lanes.rows.map((row) => (row.product === "bars" ? { ...row, sources: row.sources.map((source) => ({ ...source, sessions: ["regular", "extended"] })) } : row)),
});

/** `data/coverage/<cls>`'s `default_session` as the kernel serves it: the last session picked on a chart of the class (`chart.session.<class>` in `settings`; a future's past regular and extended, a stock's 24h carried over, is extended), else a future's `extended` and a stock's `regular`. */
const defaultSession = (cls: string, settings: Record<string, unknown>) => {
  const picked = (settings[`chart.session.${cls}`] as string | undefined) ?? (cls === "future" ? "extended" : "regular");
  return cls === "future" && picked !== "regular" ? "extended" : picked;
};

/** The view's `session` as the kernel serves it: the pick, else the class's `defaultSession`, on an intraday stock's or future's live pane (a future's pick past regular and extended serves extended); null on D, W, M, any other class and a frozen window. */
const servedSession = (view: ViewPicks, cls: string | undefined, settings: Record<string, unknown>) => {
  if ((cls !== "equity" && cls !== "future") || view.window != null || /^\d*[DWM]$/.test(view.timeframe ?? "")) return null;
  const picked = view.session ?? defaultSession(cls, settings);
  return cls === "future" && picked !== "regular" ? "extended" : picked;
};

/** The tools whose figures the kernel computes (`chart/drawings/values`), and each one's anchor count. */
const COMPUTED_TOOLS: Record<string, number> = { regression_trend: 2, anchored_vwap: 1, fixed_range_volume_profile: 2, anchored_volume_profile: 1 };

/**
 * `chart/drawings/values` off the scene's objects under `chart` and its `rows`, as the kernel answers it: each computed
 * drawing's span (the last bar at or before its earliest anchor, the first bar if none, to the last at or before its
 * latest; a one-point tool to the last bar) and its figures.
 */
/** A profile's prices as the kernel's decimal strings. */
const profileText = (p: VolumeProfile | null): ProfileRead | null =>
  p && { ...p, low: String(p.low), row_height: String(p.row_height), poc_price: String(p.poc_price), val: String(p.val), vah: String(p.vah) };
const endsText = (pair: [number, number] | undefined): [string, string] | null => (pair ? [String(pair[0]), String(pair[1])] : null);

function computedDrawings(tree: Scene["tree"], chart: string, rows: Row[]) {
  const listed = (tree[`${chart}/objects`] as { id: string }[] | undefined) ?? [];
  return listed.flatMap(({ id }): DrawingRead[] => {
    const payload = (tree[`${chart}/objects/${id}`] as { primitive?: { kind?: string; payload?: { tool?: string; points?: { time?: number }[] } } } | undefined)?.primitive;
    const tool = payload?.kind === "drawing" ? payload.payload?.tool : undefined;
    const times = (payload?.payload?.points ?? []).flatMap((p) => (p.time === undefined ? [] : [p.time]));
    if (!tool || COMPUTED_TOOLS[tool] !== times.length) return [];
    const upto = (t: number) => rows.filter((row) => row.t <= t).length;
    const from = Math.max(upto(Math.min(...times)) - 1, 0);
    const to = times.length === 1 ? rows.length - 1 : upto(Math.max(...times)) - 1;
    const span = to >= from && to >= 0 ? rows.slice(from, to + 1) : null;
    const row = { id, tool, from: span?.[0]?.t ?? null, to: span?.at(-1)?.t ?? null };
    if (tool === "regression_trend") {
      const fit = span ? regression(span) : null;
      return [{ ...row, base: endsText(fit?.base), upper: endsText(fit?.upper), lower: endsText(fit?.lower), pearson_r: fit?.pearson_r ?? null }];
    }
    if (tool === "anchored_vwap") return [{ ...row, t: span?.map((one) => one.t) ?? null, v: span ? anchoredVwap(span).map((v) => (v === null ? null : String(v))) : null }];
    return [{ ...row, profile: span ? profileText(profileOf(span)) : null }];
  });
}

type Takeaway = components["schemas"]["Takeaway"];
type Recordings = components["schemas"]["Recordings"];

const TAPED = { quotes: "Quotes", depth: "Order book", trades: "Trades" } as const;

/** `node`'s rows and days under the settings' `recorder_tape` and `recorder_tape_days`, as the kernel lists them. */
function tapeOf(node: Recordings, settings: Record<string, unknown>): Pick<Recordings, "rows" | "tape_days"> {
  const list = Array.isArray(settings.recorder_tape) ? settings.recorder_tape.map((entry) => (typeof entry === "string" ? entry : JSON.stringify(entry))) : [];
  const rows = node.rows.filter((row) => !(row.product in TAPED) || list.includes(row.symbol));
  for (const symbol of list.filter((entry) => !rows.some((row) => row.symbol === entry && row.product in TAPED))) {
    for (const [product, label] of Object.entries(TAPED)) rows.push({ product, label, symbol, provider: null, refused: null, rows: 0, since: null, words: {} });
  }
  const days = settings.recorder_tape_days;
  return { rows, tape_days: Number.isInteger(days) && (days as number) > 0 ? (days as number) : node.tape_days };
}

/** `ui/takeaway` with none posted. */
export const TAKEAWAY_UNSET = { desk: null, headline: null, tally: null, facts: [], aside: null, next: null, asks: [], chat: null, spotlight: [], at_utc: null };

/** A desk's takeaway node; the id its first group. */
export const TAKEAWAY_AT = /^desk\/([^/]+)\/takeaway$/;

/** A desk's takeaway as the kernel serves it at `desk/<id>/takeaway`: the scene's own node, else none. */
function takeawayOf(tree: Scene["tree"], desk: string): Takeaway {
  return (tree[`desk/${desk}/takeaway`] as Takeaway | undefined) ?? TAKEAWAY_UNSET;
}

/** `ui/takeaway` as the kernel derives it (`Takeaways::newest`): the newest desk's by `at_utc`, a tie the greater desk id. */
export function newestTakeaway(tree: Scene["tree"]): Takeaway {
  const held = Object.entries(tree).flatMap(([path, node]) => (TAKEAWAY_AT.test(path) && (node as Takeaway).headline !== null ? [node as Takeaway] : []));
  const order = (one: Takeaway) => [one.at_utc ?? -Infinity, one.desk ?? ""] as const;
  return held.reduce<Takeaway | null>((best, one) => {
    if (!best) return one;
    const [[at, desk], [bestAt, bestDesk]] = [order(one), order(best)];
    return at > bestAt || (at === bestAt && desk > bestDesk) ? one : best;
  }, null) ?? TAKEAWAY_UNSET;
}

/** `ui/takeaway`'s dismiss as the kernel clears (`Takeaways::clear`): `{}` every desk's; `{desk}` that desk's, with `at_utc` only while it is that one; answers the desk paths moved. */
function dismissed(tree: Scene["tree"], { desk, at_utc }: { desk?: string | null; at_utc?: number | null }): string[] {
  const held = Object.keys(tree).filter((path) => TAKEAWAY_AT.test(path) && (tree[path] as Takeaway).headline !== null);
  const cleared = desk ? held.filter((path) => path === `desk/${desk}/takeaway` && (at_utc == null || (tree[path] as Takeaway).at_utc === at_utc)) : held;
  for (const path of cleared) delete tree[path];
  return cleared;
}

/** The node at `path`: the longest tree key that prefixes it, then the rest of the path through it. */
function node(tree: Scene["tree"], path: string): unknown {
  if (path in tree) return tree[path];
  const keys = Object.keys(tree).filter((key) => key === "" || path.startsWith(`${key}/`));
  const at = keys.sort((a, b) => b.length - a.length)[0];
  if (at === undefined) return undefined;
  const rest = path.slice(at === "" ? 0 : at.length + 1).split("/");
  return rest.reduce<unknown>((value, key) => (value as Record<string, unknown> | null | undefined)?.[key], tree[at]);
}

/**
 * What a read answers where a scene states none: a build's channels, voice providers and flows, the turns Taji started, a desk's symbol notes and saved playbooks, an
 * account's orders and those awaiting approval, a symbol's statistics (none its providers hold).
 */
const EMPTY: [RegExp, unknown][] = [
  [/^channels$/, []],
  [/^voice$/, []],
  [/^agent\/wakes$/, { rows: [], unread: 0 }],
  [/^flows$/, {}],
  [/^desk\/[^/]+\/symbol_notes$/, []],
  [/^desk\/[^/]+\/playbooks$/, []],
  [/^trading\/[^/]+\/orders$/, { rows: [], rows_total: 0 }],
  [/^trading\/[^/]+\/awaiting$/, { rows: [] }],
  [/^get\/statistics$/, { rows: [], lapsed: null, lost: 0 }],
];

const HOUR_ET = new Intl.DateTimeFormat("en-US", { timeZone: "America/New_York", hour: "numeric", hourCycle: "h23" });

/** Each weekday from `from` to `to`, `yyyy-mm-dd` inclusive, as one regular session. */
/** `hh:mm` ET on `date` in UTC seconds. */
function et(date: string, hhmm: string): number {
  const behind = 16 - Number(HOUR_ET.format(new Date(`${date}T16:00:00Z`)));
  return Date.parse(`${date}T${hhmm}:00Z`) / 1000 + behind * 3600;
}

/** The weekday before `date`, Friday's for a Monday when `weekend` (CME bitcoin's), else the day before. */
function before(date: string, weekend: boolean): string {
  let t = Date.parse(date) - 86_400_000;
  while (weekend && [0, 6].includes(new Date(t).getUTCDay())) t -= 86_400_000;
  return new Date(t).toISOString().slice(0, 10);
}

/**
 * `read/calendar/<class>[?root=]`'s answer, holidays left out: a stock's weekdays 09:30–16:00 ET, extended 04:00–20:00, an index's to 16:10 alone, no `ext_*`;
 * an option's 09:30–16:00 alone, whatever its root; a future's its root's (`calendar.rs`), `ext_*` its Globex day: grains 09:30–14:20 from 20:00 the evening before,
 * bitcoin 09:30–16:15 from 17:02 the weekday before to 17:00, livestock 09:30–14:05 alone, no `ext_*`, every other root 09:30–16:15 from 18:00 to 17:00.
 */
function calendarOf(cls: string, root: string | null, from: string, to: string) {
  const futures = (root !== null && cls !== "option") || cls === "future" || cls === "future_option";
  const kind = !futures ? "us-equities" : ["ZC", "ZS", "ZW"].includes(root ?? "") ? "cme-grains" : ["BTC", "MBT"].includes(root ?? "") ? "cme-crypto" : root === "LE" ? "cme-livestock" : "cme-equity-index-futures";
  const sessions = [];
  for (let t = Date.parse(from); t <= Date.parse(to); t += 86_400_000) {
    const date = new Date(t).toISOString().slice(0, 10);
    if ([0, 6].includes(new Date(t).getUTCDay())) continue;
    const day = (open: number, close: number, extOpen: number | null, extClose: number | null) => ({ date, open_utc: open, close_utc: close, ext_open_utc: extOpen, ext_close_utc: extClose, early: false });
    if (cls === "option") sessions.push(day(et(date, "09:30"), et(date, "16:00"), null, null));
    else if (cls === "index") sessions.push(day(et(date, "09:30"), et(date, "16:10"), null, null));
    else if (kind === "us-equities") sessions.push(day(et(date, "09:30"), et(date, "16:00"), et(date, "04:00"), et(date, "20:00")));
    else if (kind === "cme-grains") sessions.push(day(et(date, "09:30"), et(date, "14:20"), et(before(date, false), "20:00"), et(date, "14:20")));
    else if (kind === "cme-livestock") sessions.push(day(et(date, "09:30"), et(date, "14:05"), null, null));
    else if (kind === "cme-crypto") sessions.push(day(et(date, "09:30"), et(date, "16:15"), et(before(date, true), "17:02"), et(date, "17:00")));
    else sessions.push(day(et(date, "09:30"), et(date, "16:15"), et(before(date, false), "18:00"), et(date, "17:00")));
  }
  return { calendar: kind, sessions };
}

/** `?stall=` as a scene's `stall`: `<ms>` every read that long, `all` every read held, `<regex>` the reads it matches held,
 *  `<ms>:all` or `<ms>:<regex>` those that long; nothing for no word. */
export function stallOfQuery(word: string | null): Scene["stall"] | undefined {
  if (word === null || word === "") return undefined;
  const [, timed, rest] = /^(\d+)(?::(.*))?$/s.exec(word) ?? [, undefined, word];
  const ms = timed === undefined ? Infinity : Number(timed);
  return rest === undefined || rest === "all" ? ms : { [`/${rest}/`]: ms };
}

/** The scene's `stall` for a read at `at`: a number for every read, else the longest of the keys a prefix of `at` or a `/regex/` matching it. */
export function stallOf(stall: Scene["stall"], at: string): number {
  if (typeof stall === "number") return stall;
  let ms = 0;
  for (const [key, one] of Object.entries(stall ?? {})) {
    const pattern = key.length > 1 && key.startsWith("/") && key.endsWith("/") ? new RegExp(key.slice(1, -1)) : null;
    if (pattern ? pattern.test(at) : at.startsWith(key)) ms = Math.max(ms, one);
  }
  return ms;
}

/** `?refuse=` as a scene's `refuse`: `all` every read, `<regex>` the reads whose path it matches; nothing for no word. */
export function refuseOfQuery(word: string | null): Scene["refuse"] | undefined {
  if (word === null || word === "") return undefined;
  return word === "all" ? true : word;
}

/** `frames` as an agent streams them: each text chunk (a message's or a thought's) split into chunks of three words. */
function streamed(frames: [string, unknown][]): [string, unknown][] {
  return frames.flatMap(([event, data]): [string, unknown][] => {
    const update = (data as { update?: { content?: { type: string; text: string } } }).update;
    if (update?.content?.type !== "text") return [[event, data]];
    return (update.content.text.match(/(?:\S+\s*){1,3}|\s+/g) ?? []).map((text) => [event, { ...(data as object), update: { ...update, content: { type: "text", text } } }]);
  });
}

/** A recorded `/ws/agent` (`panel_walk.py`'s jsonl, a header a line) as the active desk's chat: its start answers the
 *  recorded session and its stream opens on the recording's every frame, as the kernel's replays a chat it keeps. */
export function replayed(scene: Scene, jsonl: string): void {
  const headers = jsonl.split("\n").filter(Boolean).map((line) => JSON.parse(line) as { type: string; event: string; data: unknown });
  const frames = headers.filter((one) => one.type === "agent").map((one): [string, unknown] => [one.event, one.data]);
  const session = frames.map(([, data]) => (data as { sessionId?: string }).sessionId).find(Boolean) ?? "recorded";
  scene.chats = { ...scene.chats, [(scene.tree[""] as { active: string }).active]: { session, frames } };
  const start = scene.answers?.["agent/start"]?.body as { session?: string } | undefined;
  if (start) start.session = session;
}

/** The body a refused read answers, as the kernel's 500 `io` is shaped. */
export const REFUSED = { error: "io", reason: "The mock kernel refused this read (?refuse=)" };

const refuses = (refuse: Scene["refuse"], at: string) => refuse === true || (refuse !== undefined && new RegExp(refuse).test(at));

/** Resolves after `ms` (never, for `Infinity`), or rejects `AbortError` once the page aborts the read. */
const stalled = (ms: number, signal: AbortSignal | null) =>
  new Promise<void>((wake, refuse) => {
    const aborted = () => refuse(new DOMException("aborted", "AbortError"));
    if (signal?.aborted) return aborted();
    const timer = Number.isFinite(ms) ? setTimeout(wake, ms) : undefined;
    signal?.addEventListener("abort", () => (clearTimeout(timer), aborted()), { once: true });
  });

const usd = (cents: number) => `$${(cents / 100).toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
const at = (cents: number) => (cents / 100).toFixed(2);

/** The bars node in `tree` whose instrument is `item` (`future:NQZ26`). */
const barsOfItem = (tree: Scene["tree"], item: string | null) =>
  Object.values(tree).find((one) => (one as BarsNode | null)?.instrument?.item === item) as BarsNode | undefined;

/**
 * `trading/<account>/draft/stage` or `draft/edit` as the kernel takes it: the
 * draft and the ticket the body leaves, written into the tree. Qty is the
 * kernel's floor(budget ÷ dollars to the stop) when a budget is set, else the
 * body's, else the draft's own, else the 100 clip. A stage's `replaces` names the working order
 * the draft will replace; an edit keeps it. Both nodes carry `rev`. A future is priced on its
 * bars' tick and multiplier; `by` is the agent's stage (its `actor` on both), an edit that leaves the side keeps the
 * agent's `actor`, any other seat is the hand's. The route is the link's row for `account`, which the verb names.
 */
export function seat(tree: Scene["tree"], account: string, verb: string, body: Record<string, unknown>, rev: string, by: AgentActor | null = null): string[] {
  const [draftPath, ticketPath] = [`trading/${account}/draft`, `trading/${account}/ticket`];
  const before = tree[draftPath] as DraftNode | null | undefined;
  if (verb === "edit" && !before) return [];
  const kept = verb === "edit" ? before! : null;
  const side = String(body.side ?? kept?.side ?? "buy").toLowerCase() === "sell" ? "Sell" : "Buy";
  const item = String(body.symbol ?? kept?.symbol);
  const price = String(body.price ?? kept?.price);
  const money = (tree[`trading/${account}/account`] as { money?: { buying_power?: string | null; equity?: string | null } } | undefined)?.money;
  const [buying, equity] = [Number(money?.buying_power ?? NaN), Number(money?.equity ?? NaN)];
  // An exit stated as a distance is priced off the anchor, as the kernel does.
  type At = string | { unit: string; value: string };
  const anchor = Number(["market", "moo", "moc"].includes(String(body.order_type ?? kept?.order_type)) ? (body.spot ?? kept?.spot) : price);
  const facts = item.startsWith("future:") ? barsOfItem(tree, item)?.instrument?.facts : undefined;
  const funds: Funds = facts
    ? { tick: Number(facts.ticks?.[0]?.increment), perPoint: Number(facts.multiplier), equity: equity > 0 ? equity : null }
    : shares(equity > 0 ? equity : null);
  const perPoint = funds.perPoint!;
  const [unit, units] = facts ? ["contract", (n: number) => `${n} contract${n === 1 ? "" : "s"}`] : ["share", (n: number) => `${n} shares`];
  const priceOf = (one: At, leg: "take" | "stop") => exitPrice(one, leg, anchor, side, Number(body.qty ?? kept?.qty ?? 100), funds);
  const sent = ((body.pairs ?? kept?.pairs ?? []) as { take?: At | null; stop: At }[]).map((pair) => ({ take: pair.take == null ? null : priceOf(pair.take, "take"), stop: priceOf(pair.stop, "stop") }));
  const budget = "risk_budget" in body ? (body.risk_budget as string | null) : (kept?.risk_budget ?? null);
  const cents = (text: string) => Math.round(Number(text) * 100);
  const [entry, stop, take] = [cents(price), cents(sent[0]?.stop ?? price), cents(sent[0]?.take ?? price)];
  const distance = Math.abs(entry - stop);
  // `funds_pct` sizes to that share of buying power at the entry, floored to a lot, as the kernel does.
  const qty =
    typeof body.funds_pct === "string" && buying > 0 && entry > 0
      ? Math.floor(((Number(body.funds_pct) / 100) * buying * 100) / entry)
      : budget && distance > 0
        ? Math.floor((Number(budget) * 100) / (distance * perPoint))
        : Number(body.qty ?? kept?.qty ?? 100);
  const spot = String(body.spot ?? kept?.spot ?? price);
  const symbol = textOfItem(item);
  // The draft's own `actor`, which the agent's stage set: an edit that leaves the side keeps it, as the ticket's.
  const actor = by ?? (verb === "edit" && body.side === undefined ? (kept as { actor?: unknown }).actor : undefined);
  const draft: DraftNode & { replaces: string | null; rev: string; actor?: unknown } = {
    rev,
    symbol: item,
    price,
    spot,
    qty: String(qty),
    side,
    order_type: String(body.order_type ?? kept?.order_type ?? "limit"),
    trail: null,
    pairs: sent.map((pair) => ({ take: pair.take ?? null, stop: pair.stop, qty: String(qty) })),
    risk_budget: budget,
    notional: null,
    tif: "DAY",
    session: "regular",
    object: verb === "edit" ? kept!.object : ((body.object as string | undefined) ?? null),
    replaces: verb === "edit" ? ((kept as { replaces?: string | null }).replaces ?? null) : ((body.replaces as string | undefined) ?? null),
    ...(actor ? { actor } : {}),
  };
  const [risk, reward] = [qty * distance * perPoint, qty * Math.abs(take - entry) * perPoint];
  const previous = tree[ticketPath] as TicketRead | undefined;
  const points = (cents: number) => `${cents / 100} points × $${perPoint}`;
  const ticket: TicketNode = {
    staged: true,
    rev,
    header: `${symbol} · ${side} ${draft.order_type}`,
    class: facts ? "Future" : "Equity",
    prices: {
      entry: price,
      ...priced(["market", "moo", "moc"].includes(draft.order_type) ? Number(spot) : Number(price), draft.pairs, qty, funds, side),
      funds_pct: buying > 0 ? ((qty * entry) / buying).toFixed(2) : null,
    },
    order_type: draft.order_type,
    trail: null,
    route: (previous?.staged && previous.route && !("rows" in previous.route) ? previous.route : undefined) ?? routeOf(tree, account, { class: facts ? "future" : "equity", micro: micro(textOfItem(item)), units: qty, pv: perPoint, exits: sent.length > 0 }),
    stats: [
      {
        label: "Quantity",
        value: facts ? units(qty) : String(qty),
        basis: budget ? `= ${usd(Number(budget) * 100)} ÷ ${facts ? usd(distance * perPoint) : at(distance)} per ${unit} to the stops` : `the clip, ${units(qty)}`,
      },
      { label: "Risk to stop", value: usd(risk), basis: facts ? `${qty} × ${points(distance)} to stop ${at(stop)}` : `${qty} × ${at(distance)} per share to stop ${at(stop)}` },
      {
        label: "Reward to take",
        value: usd(reward),
        basis: facts ? `${qty} × ${points(Math.abs(take - entry))} to take ${at(take)}` : `${qty} × ${at(Math.abs(take - entry))} per share to take ${at(take)}`,
      },
      { label: "R multiple", value: `${risk ? (reward / risk).toFixed(2) : "0.00"}R`, basis: "reward ÷ risk — re-derives while unsent" },
      ...(facts
        ? []
        : [
            { label: "Cost", value: usd(qty * entry), basis: `${qty} shares × ${at(entry)} × $1 per point` },
            { label: "Notional", value: usd(qty * cents(spot)), basis: `${qty} × the ${spot} you saw` },
          ]),
    ],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: `${units(qty)}, nothing refuses it` },
    drops: null,
    notice: null,
    send: sent.length
      ? `${draft.replaces ? "Replace" : "Send bracket"} — ${side} ${qty} ${symbol} ${draft.order_type} ${price}${sent.length > 1 ? ` · ${sent.length} exits` : `${sent[0]!.take ? ` · TP ${sent[0]!.take}` : ""} · SL ${sent[0]!.stop}`}`
      : draft.replaces
        ? `Replace — ${side} ${qty} ${symbol} ${draft.order_type.toUpperCase()}`
        : `Send — ${units(qty)} ${symbol} ${draft.order_type.toUpperCase()}`,
    can_send: true,
    actor: by ? { ...PROPOSAL, instruments: instrumented(tree, String(body.compare), item) } : verb === "edit" && body.side === undefined && previous?.staged ? (previous.actor ?? null) : null,
  };
  tree[draftPath] = draft;
  tree[ticketPath] = ticket;
  return [draftPath, ticketPath];
}

/** An agent's stage, as the draft keeps who proposed it. */
export type AgentActor = { Agent: { session_id: string; rationale: string } };
/** The ticket's face of an agent's draft (`ticket.rs` `actor_face`). */
const PROPOSAL = { chip: "PROPOSAL · agent", rationale: "", verbatim: "The agent stages through the same catalog your click uses; sending waits for you or an approval.", origin: [], pane: null };

/** The comparisons the mock kept (the newest 16), at the scene's own node. */
export const KEPT = (desk: string) => `desk/${desk}/instruments/kept`;
const keptOf = (tree: Scene["tree"]): IdeaCompare[] => Object.entries(tree).filter(([path]) => path.endsWith("/instruments/kept")).flatMap(([, list]) => list as IdeaCompare[]);

/** The kept comparison `id` as a proposal carries it, `staged` the row that trades `item`; null where none is kept. */
function instrumented(tree: Scene["tree"], id: string, item: string) {
  const found = keptOf(tree).find((one) => one.id === id);
  if (!found) return null;
  const at = found.rows.findIndex((row) => row.symbol === item);
  return { ...found, staged: at < 0 ? null : at };
}

/** The route a stage on `account` names: the link's row, as the kernel's `named` rule writes it; Alpaca's paper fee where the link holds none. */
function routeOf(tree: Scene["tree"], account: string, order: Order): TicketNode["route"] {
  const accounts = linked(tree);
  const row = accounts.find((one) => one.id === account);
  if (!row) return { account, alias: `Alpaca paper ····${account.slice(-4).toUpperCase()}`, live: false, rule: "auto", why: "lowest fee: $0 on this order, files.alpaca.markets/disclosures/library/BrokFeeSched.pdf 2026-09-17", fee: "0" };
  const { fee, rows } = routed(accounts, order, row) as Route;
  return { account, alias: row.alias, live: row.live, rule: "named", why: "account named", fee, rows } as TicketNode["route"];
}

/** The link's rows as the route reads them. */
const linked = (tree: Scene["tree"]): Account[] => ((node(tree, "link") as { accounts?: Account[] } | undefined)?.accounts ?? []).map(({ id, alias, brokerage, live, classes }) => ({ id, alias, brokerage, live, classes }));

/** `draft/place` on a draft that replaces a working order, as the kernel ends it: the order gone, the draft and ticket cleared. Any other place changes nothing. */
function replace(tree: Scene["tree"], account: string): string[] {
  const [draftPath, ticketPath, ordersPath] = [`trading/${account}/draft`, `trading/${account}/ticket`, `trading/${account}/orders`];
  const replaces = (tree[draftPath] as { replaces?: string | null } | null | undefined)?.replaces;
  const orders = tree[ordersPath] as { intent_id: string }[] | undefined;
  if (!replaces || !orders?.some((order) => order.intent_id === replaces)) return [];
  tree[ordersPath] = orders.filter((order) => order.intent_id !== replaces);
  tree[draftPath] = null;
  tree[ticketPath] = { staged: false };
  return [ordersPath, draftPath, ticketPath];
}

/** `draft/place` on a draft that replaces nothing, as a paper venue takes it: the entry one working order with its exits
 *  (a tranche per pair) and the draft's `rev`, the plan whose legs it holds, the draft and ticket cleared, and the `placed` row, the draft's
 *  author its `who` and the window's press its `sent_by`. The order's id, or null with nothing to place. */
function placeDraft(tree: Scene["tree"], account: string, at: number): string | null {
  const [draftPath, ticketPath, ordersPath, plansPath] = ["draft", "ticket", "orders", "plans"].map((one) => `trading/${account}/${one}`) as [string, string, string, string];
  const draft = tree[draftPath] as (DraftNode & { replaces?: string | null; rev?: string; actor?: AgentActor }) | null | undefined;
  const instrument = draft && !draft.replaces ? tradesAs(draft.symbol) : null;
  if (!draft || !instrument) return null;
  const id = crypto.randomUUID();
  const agent = draft.actor ? { Agent: "taji-agent" } : null;
  const back = draft.side === "Sell" ? "BUY" : "SELL";
  const limit = draft.order_type === "limit";
  const entry = limit ? { Limit: draft.price } : "Market";
  const exits = draft.pairs.map((pair) => ({ qty: pair.qty, take: pair.take, stop: { price: pair.stop } }));
  const order = {
    intent_id: id,
    at_utc: at,
    intent: { source: agent ?? "Human", kind: { Order: { instrument, side: draft.side, qty: draft.qty, entry, tif: "Day", ...(exits.length ? { exits } : {}) } } },
    state: "Acked",
    line_state: "WORKING",
    filled_qty: "0",
    limit_now: limit ? draft.price : null,
    stop_now: null,
    price_now: limit ? draft.price : null,
    resting_qty: draft.qty,
    held: draft.pairs.flatMap((pair) => [
      ...(pair.take === null ? [] : [{ adjust: null, exec: "LMT", leg: "take", price: pair.take, side: back, tranche: null }]),
      { adjust: null, exec: "STP", leg: "stop", price: pair.stop, side: back, tranche: null },
    ]),
    answer: null,
    why: null,
    account,
    live: false,
    route_why: null,
    item: draft.symbol,
    draft_rev: draft.rev ?? null,
  };
  const leg = (n: number, label: string, kind: string, price: string, qty: string) => ({ id: `${id}-${label}${n}`, label: `${label}${n}`, tranche: `tp${n}`, leg: kind, price, qty, state: "WORKING", symbol: draft.symbol });
  const legs = draft.pairs.flatMap((pair, i) => [...(pair.take === null ? [] : [leg(i + 1, "TP", "Take", pair.take, pair.qty)]), leg(i + 1, "SL", "Stop", pair.stop, pair.qty)]);
  const plans = ((tree[plansPath] as { symbol: string }[] | undefined) ?? []).filter((one) => one.symbol !== draft.symbol);
  const row = (node(tree, "link") as { accounts?: { id: string; alias: string; brokerage: string; tail: string; live: boolean }[] } | undefined)?.accounts?.find((one) => one.id === account);
  const events = (node(tree, "events") as { seq: number; rows: { seq: number }[] } | undefined) ?? { seq: 1_000, rows: [] };
  const seq = Math.max(events.seq, ...events.rows.map((one) => one.seq)) + 1;
  const title = `${draft.order_type === "limit" ? "Limit" : "Market"} order placed on ${textOfItem(draft.symbol)}`;
  const empty = { words: null, stop: null, was: null, approval: null, venue: null, agent: null, call: null, node: null, undo: null, desk: null, client: null, session: null };
  const placed = {
    seq,
    at_utc: at,
    kind: "placed",
    title,
    order: id,
    side: draft.side.toLowerCase(),
    qty: draft.qty,
    price: limit ? draft.price : null,
    instrument,
    source: agent,
    who: agent ? "agent" : "you",
    sent_by: "you",
    draft_rev: draft.rev ?? null,
    account: row ? { id: account, alias: row.alias, brokerage: row.brokerage, tail: row.tail, live: row.live } : null,
    ...empty,
  };
  tree[ordersPath] = [order, ...((tree[ordersPath] as unknown[] | undefined) ?? [])];
  tree[plansPath] = [...plans, ...(legs.length ? [{ symbol: draft.symbol, side: draft.side, basis: draft.price, armed: true, held: false, legs }] : [])];
  tree[draftPath] = null;
  tree[ticketPath] = { staged: false };
  tree.events = { seq, rows: [...events.rows, placed] };
  return id;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** `draft/place`'s refusal as the kernel's door answers it, in its order: nothing staged, no `rev`, a `rev` not the staged ticket's; null where it places. */
function stale(tree: Scene["tree"], account: string, body: unknown): [number, { error: string; reason: string }] | null {
  const ticket = tree[`trading/${account}/ticket`] as TicketRead | null | undefined;
  if (!ticket?.staged) return [409, { error: "nothing_staged", reason: "no draft is staged to place" }];
  const rev = (body as { rev?: unknown } | null)?.rev;
  if (typeof rev !== "string" || !UUID.test(rev)) return [400, { error: "bad_ask", reason: "draft/place names the draft's rev" }];
  return rev === ticket.rev ? null : [409, { error: "stale_draft", reason: "the draft changed since it was read; nothing placed" }];
}

let framed = false;

/** The standard normal's CDF (Abramowitz and Stegun 7.1.26), for the fake chain's prices. */
function cdf(x: number): number {
  const t = 1 / (1 + 0.3275911 * Math.abs(x) / Math.SQRT2);
  const erf = 1 - ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-(x * x) / 2);
  return x >= 0 ? (1 + erf) / 2 : (1 - erf) / 2;
}

/** The fresh Desk's seeded equities (`FIRST_WATCHLIST` in `kernel.rs`), each at a made-up spot. */
const SEEDED_SPOTS: Record<string, number> = { "equity:SPY": 670.25, "equity:QQQ": 601.4 };

/** A seeded equity's chain at `spot`: six expiries from 2 to 79 DTE off 2026-09-30, 41 strikes 5 apart about the money. */
function seededChain(item: string, spot: number) {
  const expiries: [string, number][] = [["2026-10-02", 2], ["2026-10-09", 9], ["2026-10-16", 16], ["2026-10-30", 30], ["2026-11-20", 51], ["2026-12-18", 79]];
  const low = 5 * Math.round(spot / 5) - 100;
  return optionsChain(item.slice(item.indexOf(":") + 1), spot, expiries, Array.from({ length: 41 }, (_, i) => low + 5 * i));
}

/**
 * The Options drawer's `get/chains` answer for `symbol` at `spot`: every expiry (`[date, dte]`) lists every
 * strike, priced by Black-Scholes off a smile, a cent-wide spread at the money widening away from it, volume and open
 * interest peaking at the money; `bid_iv`/`ask_iv` where `ivs` is set (the options kernel's columns); `smile` a contract's
 * IV by its moneyness (`(strike - spot) / spot`) and years to expiry.
 */
export function optionsChain(symbol: string, spot: number, expiries: [string, number][], strikes: number[], ivs = true, smile = (m: number, t: number) => 0.22 + 0.9 * m ** 2 + 0.02 / Math.sqrt(t * 12)) {
  const cents = (n: number) => n.toFixed(2);
  const rows = expiries.flatMap(([expiry, dte]) =>
    strikes.flatMap((strike) =>
      (["C", "P"] as const).map((right) => {
        const call = right === "C";
        const t = Math.max(dte, 0.5) / 365;
        const iv = smile((strike - spot) / spot, t);
        const d1 = (Math.log(spot / strike) + (0.04 + (iv * iv) / 2) * t) / (iv * Math.sqrt(t));
        const d2 = d1 - iv * Math.sqrt(t);
        const pdf = Math.exp(-(d1 * d1) / 2) / Math.sqrt(2 * Math.PI);
        const disc = Math.exp(-0.04 * t);
        const theo = Math.max(0.01, call ? spot * cdf(d1) - strike * disc * cdf(d2) : strike * disc * cdf(-d2) - spot * cdf(-d1));
        const half = Math.max(0.01, Math.round(theo * 0.006 * 100) / 100);
        const away = Math.abs(strike - spot) / spot;
        const volume = Math.round((call ? 48_000 : 41_000) * Math.exp(-((away * 40) ** 2)) * Math.exp(-dte / 90) + ((strike * 37) % 900));
        const oi = Math.round((call ? 2_600 : 3_100) * Math.exp(-((away * 25) ** 2)) + ((strike * 53) % 400));
        const occ = `${symbol}${expiry.slice(2, 4)}${expiry.slice(5, 7)}${expiry.slice(8, 10)}${right}${String(Math.round(strike * 1000)).padStart(8, "0")}`;
        return {
          contract: occ,
          underlying: symbol,
          root: symbol,
          expiry,
          strike: String(strike),
          right: call ? "Call" : "Put",
          facts: { multiplier: "100" },
          ts: "2026-09-30T19:44:55Z",
          bid: cents(Math.max(0, theo - half)),
          ask: cents(theo + half),
          mid: cents(theo),
          last: cents(theo),
          volume,
          open_interest: oi,
          iv: iv.toFixed(4),
          ...(ivs ? { bid_iv: (iv - half / (spot * pdf * Math.sqrt(t) + 1e-9)).toFixed(4), ask_iv: (iv + half / (spot * pdf * Math.sqrt(t) + 1e-9)).toFixed(4) } : {}),
          delta: (call ? cdf(d1) : cdf(d1) - 1).toFixed(4),
          gamma: (pdf / (spot * iv * Math.sqrt(t))).toFixed(4),
          theta: ((-(spot * pdf * iv) / (2 * Math.sqrt(t)) - (call ? 1 : -1) * 0.04 * strike * disc * cdf(call ? d2 : -d2)) / 365).toFixed(4),
          vega: ((spot * pdf * Math.sqrt(t)) / 100).toFixed(4),
          rho: (((call ? 1 : -1) * strike * t * disc * cdf(call ? d2 : -d2)) / 100).toFixed(4),
          theo: cents(theo),
          std_dev: (iv * Math.sqrt(t)).toFixed(4),
          computed: ["theo", "gamma", "theta", "vega", "rho", "std_dev"],
        };
      }),
    ),
  );
  return {
    product: "chains",
    parts: [
      {
        symbol,
        class: "option",
        provider: "alpaca",
        source: "vendor",
        fetched_at_utc: 1759261500,
        through_utc: null,
        count: rows.length,
        clamped: false,
        rows: { spot, expiries: expiries.map(([expiry, dte]) => ({ expiry, root: symbol, dte })), rows },
        error: null,
        cost_usd: null,
      },
    ],
    missing: [],
  };
}

/** The camera's capture in a fake window: a small dark chart, as base64. */
function chartPng(): string {
  const canvas = document.createElement("canvas");
  canvas.width = 640;
  canvas.height = 400;
  const draw = canvas.getContext("2d")!;
  draw.fillStyle = "#0a0a13";
  draw.fillRect(0, 0, 640, 400);
  for (let n = 0; n < 40; n++) {
    const mid = 260 - n * 4 + Math.sin(n * 0.9) * 30;
    const up = Math.sin(n * 1.7) > -0.3;
    draw.fillStyle = up ? "#1fc7a0" : "#ff4d5e";
    draw.fillRect(14 + n * 15, mid - 18, 9, 36);
    draw.fillRect(18 + n * 15, mid - 30, 1, 60);
  }
  return canvas.toDataURL("image/png").slice("data:image/png;base64,".length);
}

type Rect = { x: number; y: number; width: number; height: number };

/**
 * The window's sheet view, stood in for by a frame of `/app/sheet/` at the pane's rect (mock only), on this page's fake
 * kernel (`sheet/main.ts`); its close (`__sheetClose`) is the view's, and `__sheetPlaced` its `taji.placed`.
 */
function sheetFrame(scene: Scene) {
  let frame: HTMLIFrameElement | null = null;
  // The frame's place as last shown, null hidden, and when it last changed, as the window tells its view.
  let placed: string | null = null;
  let placedAt = performance.now();
  const heard = new Set<(open: boolean) => void>();
  const close = async () => {
    if (!frame) return;
    frame.remove();
    frame = null;
    for (const hear of heard) hear(false);
  };
  Object.assign(window, { __sheetClose: close, __sheetPlaced: () => performance.now() - placedAt });
  return {
    open: async (ask: { form: string; target?: string; again?: true }) => {
      // A failed open is the window's close, which the page hears after it has begun to listen.
      if (scene.noView) return void setTimeout(() => heard.forEach((hear) => hear(false)));
      frame?.remove();
      const q = new URLSearchParams({ scene: scene.id, n: "mock", form: ask.form });
      if (ask.target) q.set("target", ask.target);
      if (ask.again) q.set("again", "1");
      const made = document.createElement("iframe");
      made.className = "mock-sheet";
      made.title = "Link sheet";
      made.style.cssText = "position:fixed;border:0;z-index:1000;color-scheme:dark;visibility:hidden";
      made.src = `/app/sheet/?${q}`;
      made.addEventListener("load", () => made.focus());
      frame = made;
      placed = null;
      document.body.append(made);
    },
    place: async (rect: Rect | null) => {
      if (!frame) return;
      const shown = rect !== null && rect.width > 0 && rect.height > 0;
      const where = shown ? `${rect.x} ${rect.y} ${rect.width} ${rect.height}` : null;
      if (where === placed) return;
      placed = where;
      placedAt = performance.now();
      frame.style.visibility = shown ? "visible" : "hidden";
      if (shown) Object.assign(frame.style, { left: `${rect.x}px`, top: `${rect.y}px`, width: `${rect.width}px`, height: `${rect.height}px` });
    },
    close,
    on: (hear: (open: boolean) => void) => {
      heard.add(hear);
      return () => void heard.delete(hear);
    },
  };
}

/** The Agent's own window as the main page's bridge sees it: no window draws, and closing an open one is heard back as
 *  the main process's `agent.back`, docked or not; a close with none open does nothing, as there. */
function agentBridge() {
  const back = new Set<(docked: boolean) => void>();
  let open = false;
  return {
    open: async () => void (open = true),
    close: async (dock: boolean) => {
      if (!open) return;
      open = false;
      setTimeout(() => back.forEach((hear) => hear(dock)));
    },
    on: (hear: (docked: boolean) => void) => (back.add(hear), () => void back.delete(hear)),
    out: () => () => {},
    docks: async () => {},
    canDock: () => () => {},
    ask: async () => void (open = true),
    asked: () => () => {},
  };
}

/** The open scripted session's player, which `__voice` says one more on. */
let saying: ((says: VoiceSay[]) => void) | null = null;

/** The scene's voice session: its `voice` says played a microtask after the open, `ready` again on a re-bind. A close stops
 *  it, then says the page's `closed` end, which the layer drops. */
function scripted(scene: Scene): Open {
  return (desk, hears) => {
    let live = true;
    let arm = { provider: "openai", name: "OpenAI", voice: "marin" };
    const ready = (at: string) => hears.ready({ ...arm, desk: at, session: "voice-1" });
    const play = (says: VoiceSay[]) => {
      for (const say of says) {
        if (!live) return;
        if (say[0] === "ready") (arm = say[1]), ready(desk);
        else if (say[0] === "level") hears.level(say[1], say[2]);
        else if (say[0] === "speaking") hears.speaking(say[1]);
        else if (say[0] === "caption") hears.caption(say[1], say[2], say[3], say[4]);
        else if (say[0] === "audio") hears.audio(say[1], say[2]);
        else if (say[0] === "played") hears.played(say[1], say[2]);
        else if (say[0] === "cut") hears.cut();
        else if (say[0] === "status") hears.status(say[1], say[2]);
        else if (say[0] === "working") working(scene, desk, say[1]);
        else (live = false), hears.ended(say[1]);
      }
    };
    queueMicrotask(() => play(scene.voice!));
    saying = play;
    return {
      rebind: (to) => void (live && ((desk = to), ready(to))),
      mute: () => {},
      muteVoice: () => {},
      speed: () => {},
      close: () => {
        live = false;
        hears.ended({ reason: "closed", say: "Voice lost its connection to Taji." });
      },
    };
  };
}

/** `desk`'s first chat working, or no longer, as `read/agent`'s hands say it, framed: the voice never says so, the chat does. */
function working(scene: Scene, desk: string, on: boolean): void {
  const chat = (node(scene.tree, `agent/chats/${desk}`) as { session: string; agent: string }[])[0]!;
  const name = (node(scene.tree, "agent/adapters") as { id: string; name: string }[]).find((one) => one.id === chat.agent)!.name;
  scene.hands = on ? [{ session: chat.session, agent: chat.agent, name, state: "working", why: null, last: null, flow: null }] : [];
  (window as unknown as Mock).__push("changed", { path: "agent" });
}

/** The fake kernel over `window`, for `scene`; the function it returns puts back the `fetch` and `WebSocket` it replaced. */
export function install(scene: Scene): () => void {
  beating = !scene.silent;
  seatVoice(scene.voice ? scripted(scene) : null);
  if (scene.microphones)
    navigator.mediaDevices.enumerateDevices = async () => scene.microphones!.map(({ id, label }) => ({ deviceId: id, groupId: id, kind: "audioinput", label, toJSON: () => ({}) }));
  const mock = window as unknown as Mock;
  (window as unknown as { taji: unknown }).taji = {
    snapshot: { copy: async () => true, save: async () => true, png: async () => chartPng() },
    ...(!scene.browser && !scene.phone && { sheet: sheetFrame(scene), frames: true, openAtLogin: true }),
    ...(scene.popout && { agent: agentBridge() }),
  };
  mock.__reads = [];
  mock.__tree = scene.tree;
  // The kernel keeps them on disk across a reload; the fake one in this tab's session, by scene.
  const saved = `mock.settings.${scene.id}`;
  const settings: Record<string, unknown> = JSON.parse(sessionStorage.getItem(saved) ?? "null") ?? { ...scene.settings };
  /** Each pane's bars by the timeframe they were swapped out at, so switching back finds them. */
  const shelved = new Map<string, BarsNode>();
  mock.__bar = (frame) => {
    for (const market of markets)
      for (const [id, wire] of market.wires) {
        if (wire.symbol !== frame.symbol || wire.timeframe !== frame.timeframe || wire.style) continue;
        // A bar opening the next trading day moves `prev_close`: the kernel's status says so before that bar.
        const bars = barsOf(wire);
        const held = bars?.rows ?? [];
        const rolled = bars && (held.at(-1)?.t ?? -Infinity) < frame.t ? { ...bars, rows: [...held, { t: frame.t, o: frame.o, h: frame.h, l: frame.l, c: frame.c, v: frame.v }] } : undefined;
        const prev = (rows: BarsNode["rows"]) => prevCloseOf(rows ?? [], wire.timeframe, bars?.instrument?.class, wire.session ?? null);
        const status = rolled && prev(rolled.rows) !== prev(held) ? [statusOf(id, wire, rolled)] : [];
        // A wire cut to a session's hours frames the bar re-bucketed from its open, and none outside them.
        const cut = wire.hours ? fold([frame], frame.timeframe, wire.hours).map((row) => ({ ...frame, ...row })) : [frame];
        const rows = cut.length > 0 ? [{ type: "rows", id, history: false }] : [];
        if (status.length + rows.length > 0) market.frame([...status, ...rows], [...status.map(() => new Uint8Array()), ...(rows.length ? [barRows(cut)] : [])]);
      }
    for (const [path, value] of Object.entries(scene.tree)) {
      const view = /\/chart\/\d+\/series$/.test(path) ? (scene.tree[path.replace(/series$/, "view")] as { symbol?: string; timeframe?: string } | undefined) : undefined;
      const bars = value as BarsNode;
      if (textOfItem(view?.symbol ?? "") !== frame.symbol || view?.timeframe !== frame.timeframe || !bars.rows) continue;
      const last = bars.rows.at(-1)?.t ?? 0;
      const row = { t: frame.t, o: frame.o, h: frame.h, l: frame.l, c: frame.c, v: frame.v };
      if (last > frame.t) continue;
      if (last === frame.t) bars.rows[bars.rows.length - 1] = row;
      else {
        bars.rows.push(row);
        for (const one of bars.indicators ?? []) one.v.push(null);
      }
      // The kernel frames the moved binding rows on every live update, the forming bar's ticks too: the last row.
      indicated(path, "tick");
    }
    // A styled subscription's rows are the kernel's fold of the bars with this one, framed from the first row it changed.
    for (const market of markets)
      for (const [id, wire] of market.wires) {
        if (!wire.style || wire.symbol !== frame.symbol || wire.timeframe !== frame.timeframe) continue;
        const bars = barsOf(wire);
        const held = (bars?.rows ?? []).filter((row) => row.t !== frame.t && row.t >= (wire.from ?? reach.get(bars!) ?? -Infinity));
        styled(market, id, wire, [...held, { t: frame.t, o: frame.o, h: frame.h, l: frame.l, c: frame.c, v: frame.v, ...(frame.closed ? {} : { closed: false }) }].sort((a, b) => a.t - b.t), "live");
      }
  };
  /** The node a `changed` at `path` carries, as the kernel's small-node cell does: `link` and `ui` whole, under 8 KB, where its read would answer just that. */
  const carried = (path: string | undefined): { node: string; value: unknown } | null => {
    const at = path === "link" ? "link" : path === "ui/display_tz" || path === "ui/stage" ? "ui" : null;
    if (at === null || !(at in scene.tree) || scene.unread?.[at] || scene.stall !== undefined || refuses(scene.refuse, at)) return null;
    const value = scene.tree[at];
    return JSON.stringify(value).length <= 8 << 10 ? { node: at, value } : null;
  };
  /** Changes framed in this task, each stamped as it is sent, sent as one drain at its end. */
  let due: Stamped[] = [];
  /** `events` stamped and sent, each that moves what the book reads followed by `trading/book`'s, as the kernel's
   *  `frame_book` follows it; the last one's seq, which a verb's reply names. */
  const liveSend = (sent: LiveEvent[]) => {
    const events = sent.flatMap((event): LiveEvent[] => (event.type === "changed" && movesBook(event.path) ? [event, { type: "changed", path: "trading/book" }] : [event]));
    if (!due.length)
      queueMicrotask(() => {
        const frames = liveOut(due.map(({ event, seq }) => ({ event: event.type === "changed" && !event.bare && !("record" in event) ? { ...event, ...carried(event.path) } : event, seq })));
        due = [];
        // A silent scene's kernel is heard from no more after its hello: a change framed would make its stale link fresh.
        if (beating) for (const live of lives) live.frame(frames);
      });
    due.push(...events.map((event) => ({ event, seq: ++liveSeq })));
    return liveSeq;
  };
  /** `ui/takeaway` as last framed: a change of the newest frames it once. */
  let newest = JSON.stringify(newestTakeaway(scene.tree));
  const takeawayMoved = (): LiveEvent[] => {
    const now = JSON.stringify(newestTakeaway(scene.tree));
    if (now === newest) return [];
    newest = now;
    return [{ type: "changed", path: "ui/takeaway" }];
  };
  mock.__push = (event, data) => {
    const path = (data as { path?: string }).path;
    // A desk's takeaway moves `ui/takeaway` where it changes the newest, framed first as the kernel's `Takeaways` frames it.
    const moved = event === "changed" && path && TAKEAWAY_AT.test(path) ? takeawayMoved() : [];
    liveSend([...moved, { type: event, ...(data as object) }]);
    accountFramed(path);
    // A chart's bindings changed: its indicator streams resent whole, as a bind verb's change is.
    if (event === "changed" && path && /\/chart(?:\/\d+)?\/series$/.test(path)) indicated(path, "whole");
  };
  /**
   * A chart tool's change framed as the kernel's `changed()` frames it: the node, then `desk/<id>/undo` (a chart node moves
   * what undo would act on) in an envelope of its own, as a drain between them sends it; the reply is `{node, seq}`, seq
   * the undo frame's, sent before it.
   */
  const chartSent = (path: string) => {
    const desk = /^desk\/([^/]+)\/chart(?:\/|$)/.exec(path)?.[1];
    return json(200, { node: path, seq: liveSend([{ type: "changed", path }, ...(desk ? [{ type: "changed", path: `desk/${desk}/undo`, apart: true }] : [])]) });
  };
  /** A watchlist edit framed on its list, as the kernel's `AppVerb::Watchlist` frames it: its answer and the frame's `seq`. */
  const watchSent = (path: string, answer: object) => {
    const seq = liveSend([{ type: "changed", path }]);
    accountFramed(path);
    return json(200, { ...answer, seq });
  };
  /** Whether an `agent/start` is in flight: a second start while one runs is refused 409 `starting`. */
  let starting = false;
  /** The chat's queue: the scene's chats' last `queue` frame until a `next` or an unqueue changes it. */
  let held: { id: string }[] | null = null;
  const queued = () =>
    (held ??= (Object.values(scene.chats ?? {}).flatMap((chat) => chat.frames).findLast(([event]) => event === "queue")?.[1] as { queue: { id: string }[] } | undefined)?.queue.slice() ?? []);
  /** A chat's frames to every Agent subscription on `session`, as the kernel frames them. */
  const chatted = (session: string | undefined, frames: [string, unknown][]) => {
    for (const chat of agents) {
      const ids = [...chat.chats].flatMap(([id, of]) => (of === session ? [id] : []));
      if (ids.length) chat.frame(ids.flatMap((id) => frames.map(([event, data]) => ({ type: "agent", id, event, data }))));
    }
  };
  /** Each chat's frames the kernel holds, by session; copied, as scenes share their `chats` objects. */
  const kept = new Map(Object.values(scene.chats ?? {}).map((chat) => [chat.session, chat.frames.slice()]));
  /** `frames` kept on `session`'s chat and framed to its subscriptions, at once; a `prompt` sets the session's hand
   *  `working`, a `done` sets it `done`. */
  const keepAndFrame = (session: string, frames: [string, unknown][]) => {
    if (!kept.has(session)) kept.set(session, []);
    kept.get(session)!.push(...frames);
    chatted(session, frames);
    const state = frames.findLast(([event]) => event === "prompt" || event === "done")?.[0];
    if (state) handed(session, state === "prompt" ? "working" : "done");
  };
  /** A prompt's answer on `session`'s chat as the agent sends it: one batch, or with `__agentPace` a frame at a time, each
   *  kept when it is framed, so a subscription opened mid-stream hears it once. */
  const answered = (session: string, frames: [string, unknown][]) => {
    const pace = mock.__agentPace;
    if (!pace) return keepAndFrame(session, frames);
    streamed(frames).forEach((frame, k) => setTimeout(() => keepAndFrame(session, [frame]), k * pace));
  };
  mock.__agent = keepAndFrame;
  /** `session`'s hand in `state`, framed: its adapter is the scene's last used, else its first. */
  const handed = (session: string, state: "working" | "done") => {
    const adapters = node(scene.tree, "agent/adapters") as { id: string; name: string; last: boolean }[] | undefined;
    if (!adapters) throw new Error(`mock kernel: __agent on scene ${scene.id}, which has no agent/adapters`);
    const { id, name } = adapters.find((one) => one.last) ?? adapters[0]!;
    const was = scene.hands?.find((one) => one.session === session);
    const hand = { ...(was ?? { session, agent: id, name, why: null, last: null, flow: null }), state };
    scene.hands = was ? scene.hands!.map((one) => (one === was ? hand : one)) : [...(scene.hands ?? []), hand];
    mock.__push("changed", { path: "agent" });
  };
  // The scene's frames, once, as one batch after the page has drawn: each writes its nodes, then all are heard together.
  // A scene with a chart's bars has drawn once a chart has framed them (`data-i1`), else a frame would be overwritten by
  // that first framing however late a slow load makes it; a page without one, 600 ms after the socket opens.
  const authed = (live: LiveSocket) => {
    lives.add(live);
    // The rate-limit tick's first frame to a listener: every login, none sent before.
    const limits = scene.tree["link/rate_limits"] as { logins: unknown[] } | undefined;
    // Unstamped, as the kernel's: no change, so no seq.
    if (limits?.logins.length) queueMicrotask(() => live.frame([{ type: "rate_limits", logins: limits.logins }]));
    if (!scene.frames || framed) return;
    framed = true;
    const push = () => {
      for (const frame of scene.frames!) Object.assign(scene.tree, frame.set);
      liveSend(scene.frames!.map(({ event, path, err }) => ({ type: event, path, ...(err ? { err } : {}) })));
      for (const { path } of scene.frames!) accountFramed(path);
    };
    const charted = Object.keys(scene.tree).some((key) => /\/chart(?:\/\d+)?\/series$/.test(key));
    const opened = performance.now();
    const drawn = setInterval(() => {
      const waited = performance.now() - opened;
      if (waited < 600 || (charted && !document.querySelector(".chart[data-i1]") && waited < 10_000)) return;
      clearInterval(drawn);
      push();
    }, 50);
  };
  // A desk's chat opens on every frame the kernel holds of it, then `replayed`, as the kernel's subscription does.
  const agentAuthed = (agent: LiveSocket) => void agents.add(agent);
  const subscribed = (agent: LiveSocket, ask: Ask) => {
    if (ask.type === "unsubscribe") return void agent.chats.delete(ask.id);
    if (ask.agent) agent.chats.set(ask.id, ask.agent);
    agent.frame([...(kept.get(ask.agent ?? "") ?? []), ["replayed", {}] as const].map(([event, data]) => ({ type: "agent", id: ask.id, event, data })));
  };
  // A bar subscription's history and status are the scene tree's `chart/series` for the pair, as the kernel frames them
  // (no history frame for no rows); then it hears `__bar`.
  const marketAuthed = (market: LiveSocket) => void markets.add(market);
  const marketAsked = (market: LiveSocket, ask: Ask) => {
    if (ask.type === "unsubscribe") return void (market.wires.delete(ask.id), market.views.delete(ask.id), market.charts.delete(ask.id), market.days.delete(ask.id), market.tapes.delete(ask.id), market.products.delete(ask.id));
    // The kernel refuses an item with no kind, and `class` beside symbols, before any read.
    const refused = ask.type === "get" ? badAsk(new URLSearchParams(ask.query ?? "")) : ask.type === "stream" && ask.symbols ? ("class" in ask ? CLASS_BESIDE : badItems(ask.symbols)) : null;
    if (refused) return market.frame([{ type: "error", id: ask.id, status: 400, error: refused }]);
    // A socket `get` of quotes (the window's reread after `lagged`) answers the scene's day, as `get/quotes` would.
    if (ask.type === "get" && ask.product === "quotes") {
      const symbol = textOfItem(new URLSearchParams(ask.query ?? "").get("symbols") ?? "");
      return market.frame([{ type: "rows", id: ask.id, cursor: null }], [dayQuotesArrow([canonical(dayOf(symbol))])]);
    }
    // A socket `get` is the scene's read of the same words, framed as the kernel frames it: Arrow `rows`, a JSON product's `json`.
    if (ask.type === "get") {
      void window.fetch(`/get/${ask.product}?${ask.query ?? ""}`).then(async (answer) => {
        if (!answer.ok) return market.frame([{ type: "error", id: ask.id, status: answer.status, error: await answer.json().catch(() => null) }]);
        if (answer.headers.get("content-type")?.startsWith("application/json")) return market.frame([{ type: "json", id: ask.id, body: await answer.json() }]);
        market.frame([{ type: "rows", id: ask.id, cursor: null }], [new Uint8Array(await answer.arrayBuffer())]);
      });
      return;
    }
    if (ask.type !== "stream") return;
    // A plugin's product (`<plugin>.<name>`) is the scene's `get/<product>` rows, one Arrow `rows` frame; none listed is the kernel's 404.
    if (ask.product?.includes(".")) {
      const held = node(scene.tree, `get/${ask.product}`) as Held | undefined;
      if (!held?.rows) return market.frame([{ type: "error", id: ask.id, status: 404, error: { error: "not_listed", reason: `no product ${ask.product}` } }]);
      const shape = shapeOf(scene.tree, ask.product);
      const fold = foldOf(ask.product, shape, (word) => ((ask as Record<string, unknown>)[word] ?? null) === null ? null : String((ask as Record<string, unknown>)[word]), true);
      if (typeof fold === "string") return market.frame([{ type: "error", id: ask.id, status: 400, error: { error: "bad_ask", reason: fold } }]);
      const grid = fold === null ? null : fold.grid === "session" ? sessionGrid(classOfItem(ask.symbols?.[0] ?? ""), ask.session ?? null) : utcGrid(fold.ms!);
      market.products.set(ask.id, { product: ask.product, grid, shape, sums: sumsOf(scene.tree, ask.product), figured: figuredOf(scene.tree, ask.product), open: [] });
      if (held.status) market.frame([{ type: "status", id: ask.id, symbol: textOfItem(ask.symbols?.[0] ?? ""), provider: null, delay_s: null, error: null, ...held.status }]);
      // With `every` or `timeframe`, the open slice alone, seeded by the read of `[its start, now + 1)` where now is past the newest row; it stays `forming`.
      if (grid) {
        // A row in no slice (outside its session) opens none.
        const newest = held.rows.reduce((max, row) => (grid(Number(row.ts_utc) * 1000) ? Math.max(max, Number(row.ts_utc)) : max), held.heat ? held.heat.to - 1 : 0);
        const start = grid(newest * 1000)?.[0] ?? 0;
        const words = new URLSearchParams({ symbols: (ask.symbols ?? []).join(","), ...(ask.every !== undefined && { every: String(ask.every) }), ...(ask.grid !== undefined && { grid: ask.grid }), ...(ask.session !== undefined && { session: ask.session }), ...(shape && ask.timeframe !== undefined && { timeframe: ask.timeframe }), from: String(Math.floor(start / 1000)) });
        const answer = cellsRead(scene.tree, ask.product, words, false)!;
        void (async () => {
          if (!answer.ok) return market.frame([{ type: "error", id: ask.id, status: answer.status, error: await answer.json().catch(() => null) }]);
          market.frame([{ type: "rows", id: ask.id, history: true }], [new Uint8Array(await answer.arrayBuffer())]);
        })();
        return;
      }
      return market.frame([{ type: "rows", id: ask.id, history: true }], [ipcOf(held.rows)]);
    }
    // A `depth` or `trades` stream is the scene's read of the product: its refusal, else a `status` (`disconnected` where the scene's book lapsed) and its rows.
    if (ask.product === "depth" || ask.product === "trades") {
      const fold = new URLSearchParams(Object.entries({ ticks: ask.ticks, levels: ask.levels }).flatMap(([word, n]) => (n === undefined ? [] : [[word, String(n)]])));
      market.tapes.set(ask.id, { product: ask.product, symbol: textOfItem(ask.symbols?.[0] ?? ""), fold });
      const symbols = new URLSearchParams({ symbols: (ask.symbols ?? []).join(","), ...Object.fromEntries(fold) });
      void window.fetch(`/get/${ask.product}?${symbols}`).then(async (answer) => {
        if (!answer.ok) return market.frame([{ type: "error", id: ask.id, status: answer.status, error: await answer.json().catch(() => null) }]);
        const bytes = new Uint8Array(await answer.arrayBuffer());
        const meta = tableFromIPC(bytes).schema.metadata;
        const lapsed = meta.get("lapsed");
        const symbol = textOfItem(ask.symbols?.[0] ?? "");
        const status = { type: "status", id: ask.id, symbol, provider: meta.get("provider") ?? null, delay_s: null, error: lapsed ?? null };
        if (lapsed) return market.frame([{ ...status, liveness: "disconnected" }]);
        const late = ask.product === "trades" ? scene.quoteLate?.[symbol] : undefined;
        market.frame([{ ...status, ...late, liveness: late ? "delayed" : "live" }, { type: "rows", id: ask.id, history: false }], [new Uint8Array(), bytes]);
      });
      return;
    }
    if (ask.product === "indicators") {
      const bars = [`${ask.chart}/series`, `${ask.chart}/1/series`].find((key) => key in scene.tree);
      if (bars === undefined) return market.frame([{ type: "error", id: ask.id, status: 404, error: { error: "not_listed", reason: `no chart ${ask.chart}` } }]);
      market.charts.set(ask.id, { bars, sent: null });
      return indicated(bars, "whole", market, ask.id);
    }
    if (ask.product === "quotes") {
      const symbols = (ask.symbols ?? []).map(textOfItem);
      market.days.set(ask.id, symbols);
      const off = symbols.map((symbol) => scene.quoteOff?.[symbol]).find(Boolean);
      if (off) return market.frame([{ ...off, id: ask.id }]);
      const behind = symbols.filter((symbol) => scene.lagged?.[symbol]);
      if (behind.length === 0) {
        quoted(market, ask.id);
        const late = symbols.flatMap((symbol) => {
          const one = scene.quoteLate?.[symbol];
          return one ? [{ type: "status", id: ask.id, symbol, liveness: "delayed", ...one }] : [];
        });
        return late.length > 0 ? market.frame(late) : undefined;
      }
      // The stream fell behind: a stale day, then `lagged` naming the stream's symbols, as the kernel frames it.
      market.frame([{ type: "rows", id: ask.id, history: false }], [dayQuotesArrow(symbols.map((symbol) => canonical({ ...dayOf(symbol), ...scene.lagged?.[symbol] })))]);
      return market.frame([{ type: "lagged", id: ask.id, product: "quotes", symbols, lost: 12 }]);
    }
    if (ask.product === "positions") {
      const unbound = ask.accounts?.find((account) => !scene.tree[`trading/${account}/account`]);
      if (unbound !== undefined) return market.frame([{ type: "error", id: ask.id, status: 404, error: `no account ${unbound}` }]);
      const sent = new Map((ask.accounts ?? []).map((account) => [account, new Set<string>()]));
      market.views.set(ask.id, sent);
      return positioned(market, ask.id, sent, [...sent.keys()]);
    }
    // An equity's bars ask must name a session at every timeframe (`stream_session`); every other class's default applies.
    if (!ask.session && (ask.symbols ?? []).some((item) => classOfItem(item) === "equity"))
      return market.frame([{ type: "error", id: ask.id, status: 400, error: { error: "bad_ask", reason: "session: required, one of regular extended 24h pre post" } }]);
    const style = ask.style ? { style: ask.style, box: ask.box === undefined ? undefined : Number(ask.box), reversal: ask.reversal, lines: ask.lines, one_step_back: ask.one_step_back } : undefined;
    const wire: Wire = { symbol: textOfItem(ask.symbols?.[0] ?? ""), timeframe: ask.timeframe ?? "", ...(ask.session ? { session: ask.session } : {}), ...(ask.provider ? { provider: ask.provider } : {}), ...(style ? { style } : {}) };
    // A pin to a provider the scene's candidates name not linked is the kernel's 422 (`pin_of`, wire/ws.rs).
    if (barsOf(wire)?.providers?.some((one) => one.provider === ask.provider && one.reason === "not_linked")) {
      return market.frame([{ type: "error", id: ask.id, status: 422, error: { error: "not_linked", provider: ask.provider, reason: `${ask.provider} is not linked; run taji-link` } }]);
    }
    market.wires.set(ask.id, wire);
    answer(market, ask.id, wire);
  };
  /**
   * A styled subscription's rows as the kernel frames them off `rows`: the whole series (`history`) or from `n` 0 (`from`),
   * Heikin Ashi as bars and a brick style in its schema; past the cap the kernel's 422 `too_many_rows`, and it ends.
   */
  const styled = (market: LiveSocket, id: string, wire: Wire, rows: Row[], at: { history: true } | "live") => {
    const out = styledRows(rows, wire.style!);
    if (out === null) {
      market.wires.delete(id);
      return market.frame([{ type: "error", id, status: 422, error: { error: "too_many_rows", reason: "box too small for this span: over 50000 rows" } }]);
    }
    // A live bar: the rows from the first that differs from what was sent, as the kernel's fold answers (`from: n`).
    const was = wire.sent ?? [];
    const same = (a: Row | undefined, b: Row) => !!a && a.t === b.t && a.o === b.o && a.h === b.h && a.l === b.l && a.c === b.c && a.v === b.v && (a.closed !== false) === (b.closed !== false);
    const n = at === "live" ? out.findIndex((row, k) => !same(was[k], row)) : 0;
    wire.sent = out;
    if (at === "live" && n < 0 && out.length === was.length) return;
    const from = at === "live" ? (n < 0 ? out.length : n) : 0;
    const shown = out.slice(from);
    const arrow = wire.style!.style === "heikin" ? barRows(shown.map((row) => ({ ...wire, ...row, closed: row.closed !== false }))) : brickRows(wire.symbol, shown as Brick[]);
    market.frame([{ type: "rows", id, ...(at === "live" ? { from } : at) }], [arrow]);
  };
  /**
   * A symbol's day as the kernel streams it: the scene's `quotes/<symbol>`, else off a watchlist row holding
   * the symbol, as the kernel figures it (the change the regular close's once the session ended, the session change
   * after it); a symbol neither names, every figure `null`.
   */
  const dayOf = (symbol: string): DayJson => {
    const [day, book] = [dayFigures(symbol), bookOf(symbol)];
    return { ...book, ...day, last: day.last ?? book.last ?? null };
  };
  /** The scene's `get/quotes` rows for `symbol`: the book and last print a stream row carries beside the day. */
  const bookOf = (symbol: string): Partial<DayJson> => {
    for (const [key, value] of Object.entries(scene.tree)) {
      if (key !== "get/quotes" && !key.startsWith("get/quotes?")) continue;
      const part = (value as { parts?: { symbol: string; rows: { quotes?: Record<string, string | null>[]; trades?: Record<string, string>[] } }[] } | null)?.parts?.find((one) => one.symbol.toUpperCase() === symbol.toUpperCase());
      if (!part) continue;
      const [quote, trade] = [part.rows.quotes?.[0], part.rows.trades?.[0]];
      return {
        bid: quote?.bid_price,
        ask: quote?.ask_price,
        bid_size: quote?.bid_size,
        ask_size: quote?.ask_size,
        last_ts: trade ? Number(trade.ts_event) / 1e9 : null,
        last: trade?.price,
      };
    }
    return {};
  };
  /** A charted symbol's day off its bars in the scene, so every panel agrees on one price for a symbol. */
  const chartDay = (symbol: string): DayJson | null => {
    for (const [key, value] of Object.entries(scene.tree)) {
      const chart = /^(.+\/chart(?:\/\d+)?)\/series$/.exec(key)?.[1];
      if (!chart) continue;
      const view = node(scene.tree, `${chart}/view`) as { symbol?: string; timeframe?: string; session?: string | null } | undefined;
      if (!view?.symbol || textOfItem(view.symbol) !== symbol) continue;
      const bars = value as BarsNode | undefined;
      const last = bars?.rows?.at(-1);
      if (!last) continue;
      const timeframe = view.timeframe ?? "5m";
      const prev =
        prevCloseOf(bars!.rows!, timeframe, bars!.instrument?.class, view.session ?? bars!.session ?? null) ??
        (stepOf(timeframe) === null && bars!.rows!.length >= 2 ? String(bars!.rows!.at(-2)!.c) : null);
      const change = prev !== null ? String(Number((last.c - Number(prev)).toFixed(6))) : null;
      const pct = prev !== null && Number(prev) > 0 && change !== null ? ((Number(change) / Number(prev)) * 100).toFixed(4) : null;
      return {
        symbol,
        last: String(last.c),
        as_of: null,
        prev_close: prev,
        change,
        change_pct: pct,
        session: "regular",
        session_change: null,
        session_change_pct: null,
        next: null,
        ...(bars!.liveness === "delayed" ? { delayed: true } : {}),
      };
    }
    return null;
  };
  const dayFigures = (symbol: string): DayJson => {
    const stated = scene.tree[`quotes/${symbol}`] as DayJson | undefined;
    if (stated) return stated;
    const charted = chartDay(symbol);
    if (charted) return charted;
    const row = Object.entries(scene.tree)
      .filter(([key]) => /^desk\/[^/]+\/watchlist$/.test(key))
      .flatMap(([, value]) => (value as { rows?: Record<string, unknown>[] } | null)?.rows ?? [])
      .find((one) => typeof one.symbol === "string" && textOfItem(one.symbol) === symbol);
    const text = (v: unknown) => (v === null || v === undefined ? null : String(v));
    const [close, prev] = [row?.session_close, row?.prev_close].map((v) => (v === null || v === undefined ? null : Number(v)));
    const change = close !== null && close !== undefined && prev !== null && prev !== undefined ? String(Number((close - prev).toFixed(6))) : text(row?.change);
    const pct = close !== null && close !== undefined && prev ? ((Number(change) / prev) * 100).toFixed(4) : text(row?.change_pct);
    const post = row?.ext_change !== null && row?.ext_change !== undefined;
    return {
      symbol,
      last: text(row?.last),
      as_of: null,
      prev_close: text(row?.prev_close),
      change,
      change_pct: pct,
      session_close: text(row?.session_close),
      session: row ? (post ? "post" : "regular") : null,
      session_change: text(row?.ext_change),
      session_change_pct: text(row?.ext_change_pct),
      next: null,
    };
  };
  /** A streamed day's row as the kernel names it: the asked symbol's standard form (`canonical_symbol`: trimmed,
   *  uppercased, an index's `$<ROOT>.X` as `$<ROOT>`; spreads are never streamed). */
  const canonical = (day: DayJson): DayJson => {
    const symbol = day.symbol.trim().toUpperCase();
    return { ...day, symbol: symbol.startsWith("$") && symbol.endsWith(".X") ? symbol.slice(0, -2) : symbol };
  };
  const quoted = (market: LiveSocket, id: string) => market.frame([{ type: "rows", id, history: false }], [dayQuotesArrow((market.days.get(id) ?? []).map((symbol) => canonical(dayOf(symbol))))]);
  mock.__quote = (symbol, patch) => {
    scene.tree[`quotes/${symbol}`] = { ...dayOf(symbol), ...patch };
    const asked = symbol.trim().toUpperCase();
    for (const market of markets) for (const [id, symbols] of market.days) if (symbols.some((one) => one.trim().toUpperCase() === asked)) quoted(market, id);
  };
  mock.__voice = (say) => saying?.([say]);
  mock.__product = (product, rows) => {
    // Held, as the kernel's store holds what it served: a later read (a layer's window moved on) serves them too.
    (node(scene.tree, `get/${product}`) as Held | undefined)?.rows?.push(...rows);
    for (const market of markets)
      for (const [id, one] of market.products) {
        if (one.product !== product) continue;
        const sent = one.grid === null ? rows : one.shape ? pushed(rows, one.grid, one.shape, one) : [];
        if (sent.length === 0) continue;
        market.frame([{ type: "rows", id, history: false }], [ipcOf(sent)]);
      }
  };
  /** The tick the scene's bars state for `item` (`future:NQZ26`); none stated, the kernel's cent. */
  const tickOf = (item: string | null) => {
    const tick = Number(barsOfItem(scene.tree, item)?.instrument?.facts.ticks?.[0]?.increment);
    return tick > 0 ? tick : undefined;
  };
  /** `get/depth`'s answer folded as `query`'s `ticks` and `levels` ask (the kernel's `DepthFold`), on the symbol's tick, and
   *  `get/corporate_actions`' the ex-dates of its `from` and `to`; any other answer as it is. */
  const folded = (at: string, answer: { rows?: Record<string, unknown>[] }, query: URLSearchParams) => {
    const [ticks, levels, from, to] = ["ticks", "levels", "from", "to"].map((word) => query.get(word));
    if (at === "get/corporate_actions" && answer.rows && from && to) return { ...answer, rows: answer.rows.filter(({ ex_date }) => typeof ex_date !== "string" || (from <= ex_date && ex_date <= to)) };
    return at === "get/depth" && answer.rows && (ticks !== null || levels !== null)
      ? { ...answer, rows: foldDepth(answer.rows, Number(ticks ?? 1), levels === null ? undefined : Number(levels), tickOf(query.get("symbols"))) }
      : answer;
  };
  mock.__ticks = (product, symbol, rows) => {
    const at = `get/${product}`;
    const read = scene.tree[at] as { rows: Record<string, unknown>[] };
    scene.tree[at] = { ...read, rows: product === "depth" ? rows : [...read.rows, ...rows] };
    const sent: Promise<void>[] = [];
    for (const market of markets)
      for (const [id, tape] of market.tapes)
        if (tape.product === product && tape.symbol === symbol)
          sent.push(
            dataAnswer(at, folded(at, { ...read, rows }, tape.fold), new URLSearchParams({ symbols: symbol }))!
              .arrayBuffer()
              .then((bytes) => market.frame([{ type: "rows", id, history: false }], [new Uint8Array(bytes)])),
          );
    return Promise.all(sent).then(() => undefined);
  };
  /** The accounts' rows as the kernel's positions view sends them, by id, a row gone since the last `null`; the totals `<account>/*`. */
  const positioned = (market: LiveSocket, id: string, sent: Map<string, Set<string>>, accounts: string[]) => {
    const rows = accounts.flatMap((account) => {
      const node = scene.tree[`trading/${account}/account`] as { positions?: Record<string, unknown>[]; day?: { unrealized?: unknown } } | undefined;
      const held = (node?.positions ?? []).map((p) => ({
        id: `${account}/${String(p.symbol)}`,
        body: Object.fromEntries([["account", account], ...["symbol", "item", "net", "basis", "mark", "unrealized", "day_pnl", "pct", "ticks", "pnl_per_point", "tick", "as_of", "liveness", "unconfirmed"].map((field) => [field, p[field] ?? null])]),
      }));
      const now = new Set(held.map((row) => row.id));
      const gone = [...sent.get(account)!].filter((row) => !now.has(row)).map((row) => ({ id: row, body: null }));
      sent.set(account, now);
      return [...held, ...gone, { id: `${account}/*`, body: { unrealized: node?.day?.unrealized ?? null, day: node?.day ?? null } }];
    });
    market.frame([{ type: "rows", id, view: "positions", rows: rows.sort((a, b) => (a.id < b.id ? -1 : 1)) }]);
  };
  /** `node`'s bindings by id, in id order, each its outputs. */
  const boundOf = (node: BarsNode | undefined) => {
    const bound = new Map<string, Indicator[]>();
    for (const one of [...(node?.indicators ?? [])].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))) bound.set(one.id, [...(bound.get(one.id) ?? []), one]);
    return bound;
  };
  /** A binding's whole slice by its first output, kept while its outputs, its definition's row and the bars' rows hold (`__bar` writes their tail in place). */
  const wholes = new WeakMap<Indicator, { outputs: Indicator[]; row: unknown; rows: Row[]; length: number; last: Row | undefined; slice: { count: number; arrows: Uint8Array[] } }>();
  /**
   * The binding at `bars` as `indicated` frames it: its rows' count and their Arrow frames, the whole slice or the last
   * row on. A whole slice is kept, and made at install for each scene pane, so a stream's first frames time the window,
   * not this page-thread stand-in's encoding: the kernel computes and encodes in its own process.
   */
  const slice = (bars: string, binding: string, outputs: Indicator[], at: "whole" | "tick"): { count: number; arrows: Uint8Array[] } => {
    const all = (scene.tree[bars] as BarsNode | undefined)?.rows ?? [];
    const chartAt = bars.replace(/\/series$/, "");
    const row = [chartAt, chartAt.replace(/\/\d+$/, "")].map((at) => scene.tree[`${at}/indicators/${binding}`]).find(Boolean);
    const kept = wholes.get(outputs[0]!);
    if (at === "whole" && kept && kept.row === row && kept.rows === all && kept.length === all.length && kept.last === all.at(-1) && kept.outputs.length === outputs.length && kept.outputs.every((one, k) => one === outputs[k]))
      return kept.slice;
    const first = outputs[0]!;
    const source = (row as { definition?: { source?: string } } | undefined)?.definition?.source;
    const { meta } = first;
    const look: Record<string, string> = {
      name: meta?.name ?? source ?? first.name,
      definition: meta?.definition ?? "",
      pane: first.pane ?? "overlay",
      legend: JSON.stringify(meta?.legend ?? []),
      // The kernel always words a level's dash, a definition's levels dashed unless it says otherwise.
      levels: JSON.stringify((meta?.levels ?? []).map((level) => ({ line: "dashed", ...level }))),
      fills: JSON.stringify(meta?.fills ?? []),
      show: JSON.stringify(meta?.show ?? { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true }),
      ...(meta?.precision !== undefined ? { precision: String(meta.precision) } : {}),
      ...(meta?.drawings ? { drawings: JSON.stringify(meta.drawings) } : {}),
      ...(meta?.fault ? { fault: JSON.stringify(meta.fault) } : {}),
      ...(meta?.origin !== undefined ? { origin: String(meta.origin) } : {}),
      ...(meta?.provider ? { provider: JSON.stringify(meta.provider) } : {}),
      ...(meta?.reads ? { reads: JSON.stringify(meta.reads) } : {}),
      ...(meta?.shader ? { shader: meta.shader } : {}),
      ...(meta?.yours ? { yours: "true" } : {}),
    };
    const valued = outputs.filter((one) => !one.valueless);
    // Today's histogram drawing is the Columns.
    const kinds = valued.map((one) => ({ ...one.plot, ...one.plot?.glyph, ...one.plot?.mark, name: one.name, kind: one.style ?? (one.kind === "histogram" ? "columns" : "line"), color: one.color ?? one.plot?.color ?? "" }));
    const slotted = (words: (string | null)[] | undefined, palette: string[]) => (from: number, to: number) =>
      Array.from({ length: to - from }, (_, i) => {
        const at = palette.indexOf(words?.[from + i] ?? "");
        return at < 0 ? null : at;
      });
    // A computed colour's word as the kernel serves it: `0xRRGGBBAA`, 0 for none.
    const rgba = (words: (string | null)[] | undefined) => (from: number, to: number) =>
      Array.from({ length: to - from }, (_, i) => {
        const word = words?.[from + i];
        return word ? parseInt(word.slice(1, 7) + (word.slice(7) || "ff"), 16) : 0;
      });
    const slots: { of: string; at: (from: number, to: number) => (number | null)[]; rgba?: boolean }[] = [
      ...valued.flatMap((one) =>
        one.plot?.computed ? [{ of: one.name, at: rgba(one.colors), rgba: true }] : one.plot?.colors ? [{ of: one.name, at: slotted(one.colors, one.plot.colors) }] : [],
      ),
      ...(meta?.fills ?? []).flatMap((fill, k) => {
        const words = valued.find((one) => one.fillColors?.[k])?.fillColors?.[k];
        return !words ? [] : fill.computed ? [{ of: `fill:${k}`, at: rgba(words), rgba: true }] : [{ of: `fill:${k}`, at: slotted(words, fill.colors) }];
      }),
    ];
    // A faulted binding's rows are cleared; a layer's binding serves none, its rows are its read's.
    const rows = meta?.fault || meta?.reads ? [] : all;
    const start = at === "whole" ? 0 : Math.max(rows.length - 1, 0);
    const arrows: Uint8Array[] = [];
    for (let from = start; from < rows.length || (at === "whole" && from === 0); from += 4096) {
      const to = Math.min(from + 4096, rows.length);
      arrows.push(indicatorRows(look, kinds, rows.slice(from, to).map((row) => row.t), valued.map((one) => one.v.slice(from, to)), slots.map(({ of, at, rgba }) => ({ of, v: at(from, to), rgba }))));
      if (to >= rows.length) break;
    }
    const made = { count: rows.length, arrows };
    if (at === "whole") wholes.set(outputs[0]!, { outputs, row, rows: all, length: all.length, last: all.at(-1), slice: made });
    return made;
  };
  /**
   * The scene's `indicators` for the bars at `bars`, as the kernel frames them to every `/ws/market` stream on that chart (or to
   * `only`): each binding's outputs as one Arrow frame, `whole` a `dropped` for a binding gone since the last then every binding's
   * full slice in frames of at most 4,096 rows oldest first, by binding id; `tick` the rows from the last on. A binding resent from
   * its first row (any `whole` but a stream's first, a one-row tick) is `dropped` first. The schema carries the first output's `meta`
   * (`name`, `definition`, `legend`, `levels`, `fills`, `show`, `precision`, `drawings`, `fault`, `origin`) and `pane`; each field
   * its `plot`'s `title`, `width`, `line`, `priceLine`, `offset`, `visible` and `colors`, its `color` the entry's own (a pick, as the kernel resolves
   * it) else the plot's; a painted output's and fill's slots are each row's colour's place in its palette. A `valueless` entry is a
   * binding with no outputs; as the kernel's.
   */
  const indicated = (bars: string, at: "whole" | "tick", only?: LiveSocket, onlyId?: string) => {
    const node = scene.tree[bars] as BarsNode | undefined;
    const bound = boundOf(node);
    /** Each binding's slice, made once this call for every stream on the chart. */
    const sliced = new Map<string, { count: number; arrows: Uint8Array[] }>();
    for (const market of only ? [only] : markets)
      for (const [id, chart] of market.charts) {
        if (chart.bars !== bars || (onlyId !== undefined && id !== onlyId)) continue;
        const headers: object[] = [];
        const arrows: Uint8Array[] = [];
        const opening = chart.sent === null;
        if (at === "whole") {
          for (const binding of chart.sent ?? [])
            if (!bound.has(binding)) {
              headers.push({ type: "dropped", id, binding });
              arrows.push(new Uint8Array());
            }
          chart.sent = new Set(bound.keys());
        }
        for (const [binding, outputs] of bound) {
          const { count, arrows: framed } = sliced.get(binding) ?? sliced.set(binding, slice(bars, binding, outputs, at)).get(binding)!;
          const start = at === "whole" ? 0 : Math.max(count - 1, 0);
          if (start === 0 && (at === "tick" ? count > 0 : !opening)) {
            headers.push({ type: "dropped", id, binding });
            arrows.push(new Uint8Array());
          }
          for (const arrow of framed) {
            headers.push({ type: "rows", id, binding });
            arrows.push(arrow);
          }
        }
        market.frame(headers, arrows);
      }
  };
  /** A change framed for an account node pushes its rows to every positions stream on it. */
  const accountFramed = (path: string | undefined) => {
    // A watchlist framed moves the days read off it.
    if (path && /^desk\/[^/]+\/watchlist$/.test(path)) for (const market of markets) for (const id of market.days.keys()) quoted(market, id);
    const account = path && /^trading\/([^/]+)\/account$/.exec(path)?.[1];
    if (!account) return;
    for (const market of markets) for (const [id, sent] of market.views) if (sent.has(account)) positioned(market, id, sent, [account]);
  };
  /**
   * The scene's bars for a pair: the scene's `<tf>:<session>` bars where it holds them, else the first chart whose view
   * shows the pair. The window streams a timeframe or session the moment its cache switches, ahead of the `set_timeframe`
   * or `set_view` that swaps the node in: a scene keyed by session answers it from the key, any other waits (`answerWaiting`).
   */
  const barsOf = ({ symbol, timeframe, session }: { symbol: string; timeframe: string; session?: string }) => {
    let shown: BarsNode | undefined;
    for (const key of Object.keys(scene.tree)) {
      const chart = /^(.+\/chart(?:\/\d+)?)\/series$/.exec(key)?.[1];
      const view = chart ? (node(scene.tree, `${chart}/view`) as { symbol?: string; timeframe?: string } | undefined) : undefined;
      if (view?.symbol === undefined || textOfItem(view.symbol) !== symbol) continue;
      if (view.timeframe === timeframe) shown ??= scene.tree[key] as BarsNode;
    }
    return scene.timeframes?.[`${timeframe}:${session ?? "extended"}`] ?? shown;
  };
  /** Each scene bars node's first time as the scene holds it: the reach a stream with no `from` loads. */
  const reach = new Map<BarsNode, number>();
  const layoutNextId = new Map<string, number>();
  for (const [key, value] of Object.entries(scene.tree)) if (/\/chart(?:\/\d+)?\/series$/.test(key) && (value as BarsNode | null)?.rows?.length) reach.set(value as BarsNode, (value as BarsNode).rows![0]!.t);
  for (const [key, value] of Object.entries(scene.tree)) {
    const view = /\/chart(?:\/\d+)?\/series$/.test(key) ? (node(scene.tree, key.replace(/series$/, "view")) as { symbol?: string; timeframe?: string } | undefined) : undefined;
    const rows = (value as BarsNode | null)?.rows;
    if (view?.symbol && view.timeframe && rows?.length) {
      historyOf(rows, textOfItem(view.symbol), view.timeframe);
      // Its day: `prev_close` off the rows, which the status and quotes answers read.
      chartDay(textOfItem(view.symbol));
    }
  }
  for (const [key, value] of Object.entries(scene.tree))
    if (/\/chart(?:\/\d+)?\/series$/.test(key)) for (const [binding, outputs] of boundOf(value as BarsNode | undefined)) slice(key, binding, outputs, "whole");
  /** The streams asked ahead of the `set_timeframe` the window's cache outran, answered now that the swap has landed. */
  const answerWaiting = () => {
    for (const market of markets) for (const [id, wire] of market.wires) if (wire.waiting) answer(market, id, wire);
  };
  const statusOf = (id: string, wire: Wire, bars: BarsNode) => ({
    type: "status",
    id,
    symbol: wire.symbol,
    provider: wire.provider ?? bars.source ?? null,
    liveness: bars.liveness ?? null,
    delay_s: bars.delay_s ?? null,
    last_tick_utc: bars.last_tick_utc ?? null,
    session: bars.instrument?.class === "future" ? (wire.session === "regular" ? "regular" : "extended") : (bars.session ?? null),
    adjusted: bars.adjusted ?? null,
    // Off the whole tape: a future's RTH view keeps its Globex day's close.
    prev_close: prevCloseOf(bars.rows ?? [], wire.timeframe, bars.instrument?.class, wire.session ?? null),
    error: bars.error ?? null,
    code: bars.code ?? null,
    ...(bars.segments ? { segments: bars.segments } : {}),
    ...(bars.gaps ? { gaps: bars.gaps } : {}),
    ...(bars.down ? { down: bars.down } : {}),
    ...(bars.draws ? { draws: bars.draws, providers: bars.providers ?? [], pin: wire.provider ?? null } : {}),
  });
  const answer = (market: LiveSocket, id: string, wire: Wire, waited = false) => {
    const bars = barsOf(wire);
    if (!bars) return void (wire.waiting = true);
    wire.waiting = false;
    // A stock's or future's bars are cut to the asked session's hours, read off the bars answered: a stream that waited
    // for its `set_timeframe` has none at its ask.
    wire.hours = hoursOf(bars.instrument?.class, wire.session) ?? undefined;
    // A styled stream asks no `from`: its series is the pipeline's own reach, the scene's first rows.
    if (wire.style) {
      wire.from = reach.get(bars);
      return styled(market, id, wire, (bars.rows ?? []).filter((row) => row.t >= (wire.from ?? -Infinity)), { history: true });
    }
    const slow = scene.slow?.[wire.timeframe];
    if (slow !== undefined && !waited) return void setTimeout(() => answer(market, id, wire, true), slow);
    const arrows = historyOf(wire.hours ? fold(bars.rows ?? [], wire.timeframe, wire.hours) : (bars.rows ?? []), wire.symbol, wire.timeframe);
    const status = statusOf(id, wire, bars);
    if (arrows.length === 0) return market.frame([status]);
    if (arrows.length === 1) return market.frame([{ type: "rows", id, history: true }, status], arrows);
    // A longer history comes as the kernel sends it: oldest first, a frame of `HISTORY_CHUNK` rows each, then the status.
    arrows.forEach((arrow, at) => setTimeout(() => market.frame([{ type: "rows", id, history: true, ...(at === 0 ? { load: true } : {}) }], [arrow])));
    setTimeout(() => market.frame([status]));
  };
  // The kernel's view carries the symbol's `instrument`; a scene keeps it on the bars.
  for (const [key, bars] of Object.entries(scene.tree)) {
    const view = /\/chart(?:\/\d+)?\/series$/.test(key) ? key.replace(/series$/, "view") : null;
    const instrument = (bars as BarsNode | null)?.instrument;
    if (view && instrument !== undefined && scene.tree[view] && typeof scene.tree[view] === "object") scene.tree[view] = { ...(scene.tree[view] as object), instrument };
  }
  const Real = window.WebSocket;
  window.WebSocket = function (url: string | URL, protocols?: string | string[]) {
    const path = new URL(url, location.href).pathname;
    // The device unreachable: the socket never opens, so the page's link stays down.
    if (path === "/ws/live" && scene.unreachable) return { close() {}, send() {} };
    if (path === "/ws/live") return new LiveSocket(String(url), authed, () => {});
    if (path === "/ws/agent") return new LiveSocket(String(url), agentAuthed, subscribed);
    if (path === "/ws/market") return new LiveSocket(String(url), marketAuthed, marketAsked);
    return new Real(url, protocols);
  } as unknown as typeof WebSocket;
  /** One row's node as a read answers it, its query in the path, with the figures the kernel derives on a trading read. */
  const tradingRead = (path: string): unknown => {
    const [at, query = ""] = path.split("?") as [string, string?];
    const stated = path in scene.tree ? scene.tree[path] : node(scene.tree, at);
    return orderListed(at, book(at, query ? `?${query}` : "", stated, (account) => node(scene.tree, `trading/${account}/fills`)));
  };
  const Fetch = window.fetch;
  const realFetch = Fetch.bind(window);
  window.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const request = new Request(input, init);
    const url = new URL(request.url, location.href);
    const path = url.pathname;
    // The bundle's own files (a cue's `.wav`) are the build's to serve, not a kernel route.
    if (request.method === "GET" && path.startsWith("/app/assets/")) return realFetch(input, init);
    // A layer's shader module (`plugin/<id>/shader/<word>` in `scene.tree`: ShaderModule → 200 JSON, string → 422 text/plain,
    // absent → 404) and custom builder document/script (`plugin/<id>/ui/<name>.js` in `scene.tree`, matching `wire/plugin_ui.rs`).
    if (request.method === "GET" && path.startsWith("/plugin/")) {
      const noStore = { "cache-control": "no-store" };
      const shader = /^\/plugin\/([^/]+)\/shader\/([^/]+)$/.exec(path);
      if (shader) {
        const entry = scene.tree[`plugin/${shader[1]!}/shader/${shader[2]!}`];
        if (typeof entry === "string") return new Response(entry, { status: 422, headers: { ...noStore, "content-type": "text/plain" } });
        if (entry && typeof entry === "object") return new Response(JSON.stringify(entry), { status: 200, headers: { ...noStore, "content-type": "application/json" } });
        return new Response("", { status: 404, headers: noStore });
      }
      const layer = /^\/plugin\/([^/]+)\/layer\/([\w-]+)$/.exec(path);
      if (layer) {
        const [, id, name] = layer as unknown as [string, string, string];
        if (name !== "index" && typeof scene.tree[`plugin/${id}/ui/${name}.js`] === "string") {
          return new Response(layerDocument(id, name, url.search), {
            status: 200,
            headers: { ...noStore, "content-type": "text/html; charset=utf-8", "x-content-type-options": "nosniff", "content-security-policy": layerCsp(url.origin, id, name) },
          });
        }
        return new Response("", { status: 404, headers: noStore });
      }
      const script = /^\/plugin\/([^/]+)\/ui\/([\w-]+)\.js$/.exec(path);
      if (script) {
        const [, id, name] = script as unknown as [string, string, string];
        const body = scene.tree[`plugin/${id}/ui/${name}.js`];
        if (name !== "index" && typeof body === "string") {
          return new Response(body, {
            status: 200,
            headers: { ...noStore, "content-type": "text/javascript", "x-content-type-options": "nosniff", "content-security-policy": layerCsp(url.origin, id, name) },
          });
        }
        return new Response("", { status: 404, headers: noStore });
      }
      if (/^\/plugin\/[^/]+\/(?:shader|layer)(?:\/|$)/.test(path)) return new Response("", { status: 404, headers: noStore });
    }
    if (request.method === "POST" && path === "/app/token") return json(200, { token: "mock" });
    // The window's settings, a map off the scene's `settings` that outlives a reload; a set is framed as the kernel frames it.
    if (request.method === "GET" && path === "/read/ui/settings") return json(200, settings);
    // The user's own sounds: the scene's, else none, as a fresh state dir has.
    if (request.method === "GET" && path === "/read/ui/sounds") return json(200, scene.tree["ui/sounds"] ?? []);
    if (request.method === "POST" && path === "/verb/ui/settings/set") {
      const { key, value } = (await request.json()) as { key: string; value: unknown };
      if (value === null) delete settings[key];
      else settings[key] = value;
      sessionStorage.setItem(saved, JSON.stringify(settings));
      mock.__push("changed", { path: "ui/settings" });
      // A class's last session moves its served default.
      const session = /^chart\.session\.(equity|future)$/.exec(key)?.[1];
      if (session) mock.__push("changed", { path: `data/coverage/${session}` });
      // The switch and the tape are read at once, which the kernel frames `changed recorder`.
      if (key === "recorder_off" || key === "recorder_tape" || key === "recorder_tape_days") mock.__push("changed", { path: "recorder" });
      // `data.<provider>` switches its data, which the kernel answers as `link.data.<provider>.enabled: false`, absent while on.
      const provider = /^data\.(.+)$/.exec(key)?.[1];
      const link = scene.tree.link as { data?: Record<string, object | null> } | undefined;
      if (provider && link) {
        const { enabled: _, ...rest } = (link.data?.[provider] ?? {}) as Record<string, unknown>;
        const data: Record<string, object | null> = { ...link.data };
        if (value === false) data[provider] = { ...rest, enabled: false };
        else if (Object.keys(rest).length > 0) data[provider] = rest;
        else delete data[provider];
        scene.tree.link = { ...link, data };
        // Off the loop, the kernel's settings intercept frames `link` with no value (its generation guard).
        liveSend([{ type: "changed", path: "link", bare: true }]);
      }
      return json(200, { key });
    }
    if (request.method === "GET" && (path === "/" || path.startsWith("/read/") || path.startsWith("/get/") || path === "/held")) {
      const at = path.startsWith("/read/") ? path.slice("/read/".length) : path.slice(1);
      mock.__reads.push(`${at}${url.search}`);
      const bad = badAsk(url.searchParams);
      if (bad) return json(400, bad);
      const search = plain(url.search);
      // A keyed stall holds a data read by its whole ask too (`get/chains?symbols=…&expiry=…`); the longer hold wins.
      if (scene.stall !== undefined) {
        const byAsk = typeof scene.stall === "object" && path.startsWith("/get/") ? stallOf(scene.stall, `${at}${search}`) : 0;
        await stalled(Math.max(stallOf(scene.stall, at), byAsk), init?.signal ?? null);
      }
      if (refuses(scene.refuse, at)) return json(500, REFUSED);
      const refusal = scene.unread?.[at] ?? scene.unread?.[`${at}${search}`];
      if (refusal) return json(refusal.status, refusal.body);
      // `view` carries the box the kernel sizes off the pane's bars (`box_size`, `box_method`) for a brick style.
      const viewed = /^(.+\/chart(?:\/\d+)?)\/view$/.exec(at);
      const viewNode = viewed ? (node(scene.tree, at) as ViewPicks | undefined) : undefined;
      if (viewed && viewNode && typeof viewNode === "object") {
        const bars = node(scene.tree, `${viewed[1]!}/series`) as BarsNode | undefined;
        const spec = specOf((viewNode.instrument ?? bars?.instrument) as WireSpec | null | undefined);
        const tick = spec.tick;
        const sized = brickBox(bars?.rows ?? [], viewNode.style ?? "candles", viewNode.box ?? null, viewNode.settings?.box_percent ?? null, tick);
        // A chart takes its session once, on its first view read, and holds it as the kernel's does: another chart's pick moves no other.
        const session = servedSession(viewNode, spec.class, settings);
        if (session !== null && viewNode.session == null) viewNode.session = session;
        return json(200, { ...viewNode, pin: viewNode.pin ?? null, session, box_size: sized?.box_size ?? null, box_method: sized?.box_method ?? null });
      }
      // `profile` and `drawings/values` are the kernel's figures off the pane's bars.
      const figured = /^(.+\/chart(?:\/\d+)?)\/(profile|drawings\/values)$/.exec(at);
      const figuredBars = figured ? (node(scene.tree, `${figured[1]!}/series`) as BarsNode | undefined)?.rows : undefined;
      if (figured && figuredBars) {
        if (figured[2] === "profile") {
          const [from, to] = ["from", "to"].map((word) => (url.searchParams.has(word) ? Number(url.searchParams.get(word)) : null));
          const shown = figuredBars.filter((row) => (from === null || row.t >= from) && (to === null || row.t <= to));
          return json(200, { from: shown[0]?.t ?? null, to: shown.at(-1)?.t ?? null, profile: profileText(profileOf(shown)) });
        }
        return json(200, { drawings: computedDrawings(scene.tree, figured[1]!, figuredBars) });
      }
      // A pane's `indicators` is every binding node the scene holds under it.
      if (/\/chart(?:\/\d+)?\/indicators$/.test(at) && !(at in scene.tree))
        return json(200, Object.entries(scene.tree).flatMap(([key, value]) => (key.startsWith(`${at}/`) && !key.slice(at.length + 1).includes("/") ? [value] : [])));
      // `calendar/<class>` is the kernel's calendar without its holidays (`calendarOf`).
      const calendarAsk = /^calendar\/(\w+)$/.exec(at);
      if (calendarAsk && !(at in scene.tree)) {
        const [, cls] = calendarAsk;
        if ((cls === "crypto" || cls === "forex") && !url.searchParams.has("root")) return json(400, { error: "bad_ask", reason: `${cls} trades continuously` });
        return json(200, calendarOf(cls!, url.searchParams.get("root"), url.searchParams.get("from")!, url.searchParams.get("to")!));
      }
      const takeaway = TAKEAWAY_AT.exec(at)?.[1];
      if (takeaway) return json(200, takeawayOf(scene.tree, takeaway));
      // The recorder: the scene's, else holding nothing; `recorder_off` answers it off with its held rows, as the kernel does: nothing refused, a provider only where rows are held.
      // Its tape rows are those of the entries `recorder_tape` lists, an entry the scene holds nothing of waiting on each stream.
      if (at === "recorder") {
        const scened = (node(scene.tree, at) as Recordings | undefined) ?? { off: false, bytes: 0, tape_bytes: 0, flow_bytes: 0, tape_days: 30, tape_gb: 20, rows: [] };
        const held = { ...scened, ...tapeOf(scened, settings) };
        const off = { ...held, off: true, rows: held.rows.map((row) => ({ ...row, refused: null, provider: row.rows > 0 ? row.provider : null })) };
        return json(200, settings.recorder_off === true ? off : held);
      }
      if (at === "ui/takeaway") return json(200, newestTakeaway(scene.tree));
      // The window's cursor: every field null until one is posted.
      if (at === "ui/cursor" && node(scene.tree, at) === undefined) return json(200, { desk: null, pane: null, time: null, price: null, selection: null, at_utc: null });
      // The kernel's statistics row: its readiness off the scene's coverage, else the fixture's as served.
      if (at === "catalog/product/statistics" && node(scene.tree, at) === undefined) {
        const coverage = node(scene.tree, "data/coverage") as Parameters<typeof statsRow>[0] | undefined;
        return json(200, coverage ? statsRow(coverage) : WIRE_CATALOG.rows.find((row) => row.kind === "product" && row.id === "statistics"));
      }
      // Every login's rate limits: a scene that names none holds none.
      if (at === "link/rate_limits" && node(scene.tree, at) === undefined) return json(200, { logins: [] });
      // The kernel's forms, as it writes them off the plugins' `[[link]]`.
      if (at === "link/forms" && node(scene.tree, at) === undefined) return json(200, linkForms);
      // The window reads its installed plugins: a scene that names none has none.
      if (at === "plugins" && node(scene.tree, at) === undefined) return json(200, []);
      // The quit confirm reads the levels Taji holds: a scene that names none holds none.
      if (at === "trading/exits" && node(scene.tree, at) === undefined) return json(200, { rows: [], notices: [] });
      if (at === "agent" && scene.hands) return json(200, { ...(node(scene.tree, at) as object | undefined), hands: scene.hands });
      // A desk's conversations (the kernel's book): a scene that names none for a desk holds none.
      if (at.startsWith("agent/chats/") && node(scene.tree, at) === undefined) return json(200, []);
      // A desk's MCP sessions: a scene that names none for a desk holds none.
      if (at.startsWith("agent/clients/") && node(scene.tree, at) === undefined) return json(200, []);
      // The left bar's search of what was said: under two characters none; else the scene's rows stand for the kernel's answer.
      if (at.startsWith("agent/search")) return json(200, (url.searchParams.get("q") ?? "").trim().length < 2 ? [] : ((node(scene.tree, "agent/search") as unknown[] | undefined) ?? []));
      // The agent's parked acts: a scene that names none holds none.
      if (at === "approvals" && node(scene.tree, at) === undefined) return json(200, []);
      // The events the toasts page through, and the agents the bar and the chip name: a scene that names none has none.
      if (at === "events" && node(scene.tree, at) === undefined) return json(200, { seq: 0, rows: [] });
      if (at === "agent/adapters" && node(scene.tree, at) === undefined) return json(200, []);
      // A catalog's rows: a Desk's (the scene's list: the built-ins, then its customs) or the kernel's, which the toolbar's indicator
      // menus read under any chart (a scene that names none has no rows), of the `kind`s asked; one row by its kind and id, or a
      // custom by its name.
      const listing = /^((?:desk\/[^/]+\/)?catalog)(?:\/(\w+)\/(.+))?$/.exec(at);
      if (listing && (listing[2] === undefined || listing[1] !== "catalog")) {
        const rows = (scene.tree[listing[1]!] ?? node(scene.tree, "catalog") ?? []) as CatalogRow[];
        const kinds = url.searchParams.get("kind")?.split(",");
        if (listing[2] === undefined) return json(200, { rows: kinds ? rows.filter((one) => kinds.includes(one.kind)) : rows });
        const [, , kind, id] = listing;
        const row = rows.find((one) => one.kind === kind && one.id === id) ?? rows.find((one) => one.kind === kind && one.origin === "yours" && one.indicator.name === id);
        return row ? json(200, row) : json(404, { error: "no_node", reason: `no node at ${at}` });
      }
      // Every desk holds a layout: one the scene does not name is the kernel's first. Each row lists the panes its grid holds, the
      // active one's off `<desk>/layout`, a shelved one's off `<desk>/layout@<id>`, as the kernel's read does.
      const strip = /^(desk\/[^/]+)\/layouts$/.exec(at);
      if (strip) {
        const rows = (scene.tree[at] as LayoutRow[] | undefined) ?? [{ id: 1, name: "Layout 1", active: true }];
        return json(200, rows.map((row) => ({ ...row, panes: heldPanes(scene.tree[row.active ? `${strip[1]}/layout` : `${strip[1]}/layout@${row.id}`] as LayoutNode | undefined) })));
      }
      // A key with its query answers that ask alone (`get/search?class=equity&search=AA`); a search's `first=1` the same key's, unless the scene states its own.
      // A `get/chains` ask beside the scene's whole chain for the symbol is the kernel's cut of it, by the ask's words.
      const whole = at === "get/chains" ? [chainPath(url.searchParams.get("symbols") ?? ""), `get/chains?symbols=${url.searchParams.get("symbols") ?? ""}`].find((key) => key in scene.tree) : undefined;
      const keyed = [search, search.replace(/&first=1$/, "")].find((ask) => ask && `${at}${ask}` in scene.tree);
      const stated = keyed ? scene.tree[`${at}${keyed}`] : whole !== undefined ? scene.tree[whole] : node(scene.tree, at);
      if (at === "data/coverage/future" && stated) return json(200, { ...futureLanes(stated as Coverage), default_session: defaultSession("future", settings) });
      if (at === "data/coverage/equity" && stated) {
        const lanes = "data/coverage" in scene.tree ? equityLanes(stated as Coverage, scene.tree["data/coverage"] as { data: never[] }) : (stated as Coverage);
        return json(200, { ...lanes, default_session: defaultSession("equity", settings) });
      }
      // The book across accounts the kernel builds on ask, where the scene states none: off the scene's link and each row's nodes.
      const cells = at.startsWith("get/") ? cellsRead(scene.tree, at.slice(4), url.searchParams) : undefined;
      if (cells) return cells;
      const booked = stated === undefined ? bookRead(at, url.searchParams, (node(scene.tree, "ui") as { stage?: string } | undefined)?.stage ?? null, tradingRead) : undefined;
      if (booked) return json(booked.status, booked.body);
      // The figures the kernel derives on a trading read: an order's fill price and fees, a fill's basis, trades, analytics.
      const found = orderListed(at, book(at, search, stated, (account) => node(scene.tree, `trading/${account}/fills`)));
      // `get/bars`, `get/quotes`, `get/chains`, `get/search`, `get/details`, `get/instrument` and `get/fundamentals` answer Arrow off the scene's JSON.
      if (found !== undefined) return dataAnswer(at, folded(at, found as { rows?: Record<string, unknown>[] }, url.searchParams), url.searchParams) ?? json(200, found);
      const empty = EMPTY.find(([one]) => one.test(at));
      if (empty) return json(200, empty[1]);
      // Presets laid on a chain the scene holds none for: no source serves it, or it states no spot.
      if (at === "options/presets") {
        const symbols = url.searchParams.get("symbols");
        if (!symbols) return json(200, { presets: [] });
        const spot = (node(scene.tree, chainPath(symbols)) as { parts?: { rows: { spot: unknown } }[] } | undefined)?.parts?.[0]?.rows.spot;
        if (spot === null) return json(409, { error: "no_spot", reason: `${symbols}'s chain states no spot` });
        return json(501, { error: "not_served", product: "chains", class: "option", skipped: [] });
      }
      if (at === "options/payoff") return optionsPayoff(scene.tree, url.searchParams);
      // Bars the scene holds none for (the brick box's daily read): none in the range.
      if (at === "get/bars") return dataAnswer(at, { parts: [] }, url.searchParams)!;
      // Seasonals the scene holds none for: the kernel's answer over no bars.
      if (at === "seasonals") return json(200, { symbol: textOfItem(url.searchParams.get("symbols") ?? ""), years: [] });
      // A search the scene holds no answer to finds nothing, as a provider's would.
      if (at === "get/search") return dataAnswer(at, { rows: [] }, url.searchParams) ?? json(200, { rows: [] });
      const unseated = (node(scene.tree, "data/coverage") as { data?: { provider: string; unseated?: string | null }[] } | undefined)?.data?.find((row) => row.unseated);
      const unserved = (product: string) =>
        json(
          501,
          unseated
            ? { error: "not_served", product, skipped: [{ provider: unseated.provider, reason: unseated.unseated }], reason: unseated.unseated }
            : { error: "not_served", product, skipped: [] },
        );
      // A quote the scene holds none for: no linked source quotes it.
      if (at === "get/quotes") return unserved("quotes");
      // Details on a symbol the scene names none for: no linked source states it.
      if (at === "get/details") return unserved("details");
      if (at === "get/fundamentals") return unserved("fundamentals");
      if (at === "get/trades" || at === "get/depth") return unserved(at.slice(4));
      // A chain the scene holds none for: the seeded watchlist's SPY and QQQ synthetic while a source runs, else no linked source's.
      if (at === "get/chains") {
        const seeded = SEEDED_SPOTS[url.searchParams.get("symbols") ?? ""];
        return seeded && !unseated ? dataAnswer(at, seededChain(url.searchParams.get("symbols")!, seeded), url.searchParams)! : unserved("chains");
      }
      // The details' surface read (every strike, the default smile) the scene holds none for: no linked
      // source serves its chain. A drawer's read naming expiries stays unanswered.
      if (at === "options/surface" && url.searchParams.get("strikes") === "all" && !url.searchParams.has("expiries")) return json(501, { error: "not_served", product: "chains", class: "option", skipped: [] });
      // A chart's event badges, a company's calls and a fund's holdings; a scene that names no answer has no provider serving them.
      if (["get/earnings", "get/corporate_actions", "get/news", "get/transcripts", "get/constituents"].includes(at)) return unserved(at.slice(4));
    }
    if (request.method === "POST" && path.startsWith("/verb/")) {
      const at = path.slice("/verb/".length);
      const body = await request.json().catch(() => null);
      const refused = badVerb(at, body);
      if (refused) return json(400, refused);
      if (at === "ui/takeaway" && !(body as { headline?: unknown } | null)?.headline) {
        const moved = dismissed(scene.tree, (body ?? {}) as { desk?: string | null; at_utc?: number | null });
        return json(200, { node: "ui/takeaway", seq: liveSend([...takeawayMoved(), ...moved.map((path): LiveEvent => ({ type: "changed", path }))]) });
      }
      // A posted cursor replaces the node whole and is answered, as the kernel keeps it.
      if (at === "ui/cursor") {
        scene.tree[at] = body;
        mock.__push("changed", { path: at });
        return json(200, body);
      }
      if (oneClickOff(at, body, settings["taji.trading"]))
        return json(409, { error: "one_click_off", reason: "One-click trading is off: confirm the order, or turn it on in the chart's settings" });
      // A prompt is framed back and kept as the kernel does, its mentions by name, its hand `working`, then answered by the
      // scene's recorded ACP frames, as the agent streams them; a steer (`now`, sent only mid-turn) is framed `steer`, and a
      // `next` joins the queue while the chat's hand is working, else runs as a prompt (`mod.rs`'s `agent/prompt`). A card's
      // answer is framed back too.
      const prompted = body as { session: string; text: string; mentions?: { uri: string; name: string }[]; images?: unknown[]; when?: string; id?: string };
      const question = { text: prompted.text, mentions: (prompted.mentions ?? []).map(({ uri, name }) => ({ uri, name })), images: prompted.images ?? [] };
      const working = scene.hands?.some((one) => one.session === prompted.session && one.state === "working");
      if (at === "agent/prompt" && prompted.when === "next" && working) {
        queued().push({ id: `q${queued().length + 1}`, ...question });
        chatted(prompted.session, [["queue", { queue: queued() }]]);
        return json(200, { session: prompted.session, queued: true, id: queued().at(-1)!.id });
      }
      if (at === "agent/unqueue") {
        held = queued().filter((one) => one.id !== prompted.id);
        chatted(prompted.session, [["queue", { queue: held }]]);
        return json(200, { session: prompted.session });
      }
      if (at === "agent/prompt" && prompted.when === "now") answered(prompted.session, [["prompt", { ...question, steer: true }]]);
      else if (at === "agent/prompt") {
        keepAndFrame(prompted.session, [["prompt", question]]);
        if (scene.agent) answered(prompted.session, scene.agent);
      } else if (at === "agent/answer") answered(prompted.session, [["answered", body]]);
      // The instruments verb: the comparison priced over a kept study's sessions, kept (the newest 16) and logged as the agent's `acted` row.
      const comparing = scene.seat && /^desk\/([^/]+)\/instruments\/compare$/.exec(at);
      if (comparing && body) {
        const [desk, ask] = [comparing[1]!, body as IdeaAsk];
        const faulty = checkAsk(ask);
        if (faulty) return json(400, { error: "bad_ask", reason: faulty });
        const found = sessions(scene.tree[`desk/${desk}/studies/${ask.study}`] as StudyRun | undefined, ask.split);
        if (Array.isArray(found)) return json(found[0], { error: found[1], reason: found[2] });
        const list = (scene.tree[KEPT(desk)] as IdeaCompare[] | undefined) ?? [];
        const now = scene.now ?? Math.floor(Date.now() / 1000);
        const today = new Date(now * 1000).toLocaleDateString("en-CA", { timeZone: "America/New_York" }).replaceAll("-", "").slice(2);
        const made = compare(ask, `cmp-${Math.max(0, ...list.map((one) => Number(one.id.slice(4)))) + 1}`, found.symbol, found.paths, linked(scene.tree), today);
        scene.tree[KEPT(desk)] = [...list, made].slice(-16);
        const log = (node(scene.tree, "events") as { seq: number; rows: { seq: number }[] } | undefined) ?? { seq: 1_000, rows: [] };
        const seq = Math.max(log.seq, ...log.rows.map((one) => one.seq)) + 1;
        const empty = { words: null, order: null, side: null, qty: null, price: null, stop: null, was: null, instrument: null, source: null, sent_by: null, account: null, approval: null, venue: null, agent: null, call: null, node: null, undo: null, client: null, session: null };
        scene.tree.events = { seq, rows: [...log.rows, { seq, at_utc: now, kind: "acted", title: "compare instruments", who: "agent", desk, ...empty }] };
        mock.__push("changed", { path: "events" });
        return json(200, made);
      }
      const staged = scene.seat && /^trading\/([^/]+)\/draft\/(stage|edit)$/.exec(at);
      // A stage naming a comparison is the agent's; one the mock no longer keeps is refused before anything is staged.
      const cited = staged && typeof (body as { compare?: unknown } | null)?.compare === "string" ? (body as { compare: string }).compare : null;
      if (cited && !keptOf(scene.tree).some((one) => one.id === cited)) return json(400, { error: "bad_ask", reason: `no compare ${cited}: compare again` });
      // A seat answers its node and the `rev` it minted, every seat a new one (the kernel keeps it over an identical re-seat).
      let seatedAnswer: { node: string; rev: string } | null = null;
      if (staged && body) {
        const asked = body as Record<string, unknown>;
        const rev = crypto.randomUUID();
        const seated = scene.legs && legsAsked(scene.tree, staged[1]!, staged[2]!, asked) ? seatLegs(scene.tree, staged[1]!, staged[2]!, asked, rev) : seat(scene.tree, staged[1]!, staged[2]!, asked, rev, cited ? { Agent: { session_id: "", rationale: "" } } : null);
        for (const path of seated) mock.__push("changed", { path });
        if (seated.length) seatedAnswer = { node: `trading/${staged[1]!}/draft`, rev };
      }
      const clearing = scene.legs && /^trading\/([^/]+)\/draft\/clear$/.exec(at);
      if (clearing) for (const path of cleared(scene.tree, clearing[1]!)) mock.__push("changed", { path });
      // A spread draft's `exits`, set or cleared as the kernel writes them, each over the whole size.
      const exited = /^trading\/[^/]+\/draft\/edit$/.test(at) && body && "exits" in body ? at.slice(0, -"/edit".length) : null;
      const spread = exited ? (scene.tree[exited] as DraftNode | null | undefined) : null;
      if (exited && spread?.legs?.length) {
        const exits = ((body as { exits: { take?: string; stop: string }[] | null }).exits ?? []).map((e) => ({ take: e.take ?? null, stop: e.stop, qty: spread.qty }));
        scene.tree[exited] = { ...spread, exits };
        mock.__push("changed", { path: exited });
      }
      if (scene.edited && /^trading\/[^/]+\/draft\/edit$/.test(at)) {
        Object.assign(scene.tree, scene.edited);
        for (const path of Object.keys(scene.edited)) mock.__push("changed", { path });
      }
      if (scene.created && /^trading\/[^/]+\/plans\/legs\/create$/.test(at)) {
        Object.assign(scene.tree, scene.created);
        for (const path of Object.keys(scene.created)) mock.__push("changed", { path });
      }
      // `add_annotation` seats the drawing and answers its node; `update_annotation` patches its style, label and z_index; each framed and answered `{node, seq}`, as the kernel does.
      const drawn = scene.annotate && /^(.+\/chart\/\d+)\/(add|update)_annotation$/.exec(at);
      if (drawn && body) {
        const list = `${drawn[1]!}/objects`;
        if (drawn[2] === "update") {
          const { id, patch } = body as { id: string; patch: { style?: object; z_index?: number; label?: { set: string } | "clear" } };
          const path = `${list}/${id}`;
          if (patch.style) scene.tree[path] = { ...(scene.tree[path] as object), style: patch.style };
          if (patch.label) scene.tree[path] = { ...(scene.tree[path] as object), label: patch.label === "clear" ? null : patch.label.set };
          if (patch.z_index !== undefined) scene.tree[path] = { ...(scene.tree[path] as object), z_index: patch.z_index };
          return chartSent(path);
        }
        const { primitive, style, label = null, scope } = body as { primitive: { kind: string }; style: object; label?: string | null; scope?: object };
        const id = crypto.randomUUID();
        const path = `${list}/${id}`;
        scene.tree[path] = { label, primitive, style, scope };
        scene.tree[list] = [...((scene.tree[list] as object[] | undefined) ?? []), { id, kind: primitive.kind, node: path }];
        return chartSent(path);
      }
      // `set_anchors` moves a seated drawing's anchors (its payload's other fields kept), framed and answered its node as the kernel does.
      const anchored = scene.annotate && /^(.+\/chart\/\d+)\/set_anchors$/.exec(at);
      if (anchored && body) {
        const { id, anchors } = body as { id: string; anchors: { kind: string; payload: object } };
        const path = `${anchored[1]!}/objects/${id}`;
        const was = scene.tree[path] as { primitive: { kind: string; payload: object } } | undefined;
        if (!was) return json(404, { error: "not_found", reason: id });
        scene.tree[path] = { ...was, primitive: { kind: was.primitive.kind, payload: { ...was.primitive.payload, ...anchors.payload } } };
        return chartSent(path);
      }
      // `delete_object` drops a seated drawing from the chart's objects, framed and answered its node as the kernel does.
      const deleted = scene.annotate && /^(.+\/chart\/\d+)\/delete_object$/.exec(at);
      const gone = deleted && body ? `${deleted[1]!}/objects/${(body as { id: string }).id}` : null;
      if (deleted && gone && gone in scene.tree) {
        const list = `${deleted[1]!}/objects`;
        delete scene.tree[gone];
        scene.tree[list] = ((scene.tree[list] as { node: string }[] | undefined) ?? []).filter((one) => one.node !== gone);
        return chartSent(gone);
      }
      const placed = scene.seat && /^trading\/([^/]+)\/draft\/place$/.exec(at);
      if (placed) {
        const refused = stale(scene.tree, placed[1]!, body);
        if (refused) return json(refused[0], refused[1]);
        const account = placed[1]!;
        const replaced = replace(scene.tree, account);
        for (const path of replaced) mock.__push("changed", { path });
        const id = replaced.length ? null : placeDraft(scene.tree, account, Math.floor(Date.now() / 1000));
        if (id) {
          for (const one of ["orders", "plans", "draft", "ticket"]) mock.__push("changed", { path: `trading/${account}/${one}` });
          mock.__push("changed", { path: "events" });
          return json(202, { node: `trading/${account}/orders/${id}`, intent_id: id });
        }
      }
      // A watchlist `create`, and an `add` to or a `remove` from the active list, as the kernel keeps them (`watchlist.rs`), each framed and answered with its seq.
      const listed = scene.lists && /^(desk\/[^/]+\/watchlist)\/(create|add|remove)$/.exec(at);
      if (listed && body) {
        const path = listed[1]!;
        const was = node(scene.tree, path) as { name: string; lists: { name: string; symbols: number }[]; rows: { symbol: string }[]; columns: unknown[] };
        const { name, symbol, list } = body as { name?: string; symbol?: string; list?: string };
        if (listed[2] === "create") {
          if (was.lists.some((one) => one.name === name)) return json(409, { error: "duplicate", reason: "duplicate" });
          scene.tree[path] = { ...was, name, lists: [{ name, symbols: 0 }, ...was.lists], rows: [] };
        } else if (listed[2] === "remove") {
          scene.tree[path] = { ...was, rows: was.rows.filter((row) => row.symbol !== symbol) };
        } else if (symbol && (list === undefined || list === was.name)) {
          if (was.rows.some((row) => row.symbol === symbol)) return json(409, { error: "duplicate", reason: "duplicate" });
          const section = symbol.startsWith("###");
          const row = section
            ? { symbol, section: symbol.slice(3) }
            : { symbol, class: classOfItem(symbol), instrument: null, last: null, prev_close: null, change: null, change_pct: null, volume: null, session_close: null, ext_change: null, ext_change_pct: null, source: null, refused: null, added: was.columns.filter((one) => typeof one !== "string").map(() => null) };
          const lists = was.lists.map((one, i) => (i === 0 && !section ? { ...one, symbols: one.symbols + 1 } : one));
          scene.tree[path] = { ...was, lists, rows: [...was.rows, row] };
        }
        return watchSent(path, listed[2] === "remove" ? { removed: symbol } : { node: path });
      }
      // A `flag` sets or clears a listed symbol's flag, framed and answered with its seq; `focus_pane` focuses the pane, as the kernel does.
      const flagged = scene.lists && /^(desk\/[^/]+\/watchlist)\/flag$/.exec(at);
      if (flagged && body) {
        const path = flagged[1]!;
        const was = node(scene.tree, path) as { flags: Record<string, string>; rows: { symbol: string }[] };
        const { symbol, flag } = body as { symbol: string; flag: string | null };
        if (!was.rows.some((row) => row.symbol === symbol)) return json(404, { error: `${symbol} is not listed` });
        const { [symbol]: _, ...flags } = was.flags;
        scene.tree[path] = { ...was, flags: flag ? { ...flags, [symbol]: flag } : flags };
        return watchSent(path, { node: path });
      }
      const layoutVerb =
        !(scene.answers && at in scene.answers) &&
        /^(desk\/[^/]+\/layout)\/(focus_pane|add_pane|move_pane|resize|close_pane|remove_pane|popup|set_link)$/.exec(at);
      if (layoutVerb && body) {
        const [, path, verb] = layoutVerb as unknown as [string, string, string];
        const was = node(scene.tree, path) as LayoutNode | undefined;
        if (!scene.focus && verb !== "popup" && !(verb === "close_pane" && was?.popup === (body as { pane_id?: number }).pane_id)) return json(200, {});
        if (!was) return json(404, { error: "not_found", reason: `no ${path}` });
        const mint = () => {
          const next = layoutNextId.get(path) ?? maxLayoutId(was) + 1;
          layoutNextId.set(path, next + 1);
          return next;
        };
        const commit = (next: LayoutNode, pane_ids: number[] = []) => {
          scene.tree[path] = next;
          mock.__push("changed", { path });
          return json(200, { node: path, pane_ids });
        };
        const isChart = (panes: LayoutNode["panes"], id: number) => panes.some((p) => p.paneId === id && p.kind === "chart");
        if (verb === "focus_pane") {
          const id = (body as { pane_id: number }).pane_id;
          if (was.layout.kind !== "tree") return json(404, { error: "unknown_pane", reason: `no pane ${id}` });
          const nextTree = focusTree(was.layout.value, id);
          if (!nextTree) return json(404, { error: "unknown_pane", reason: `no pane ${id}` });
          return commit({
            ...was,
            chart_pane_id: isChart(was.panes, id) ? id : repointChart(was.layout, was.panes, was.chart_pane_id),
            layout: { kind: "tree", value: nextTree },
          });
        }
        if (verb === "add_pane") {
          const { kind = "chart", anchor_pane_id, position = "right", symbol, timeframe } = body as {
            kind?: PaneKind;
            anchor_pane_id?: number;
            position?: PanePosition;
            symbol?: string;
            timeframe?: string;
          };
          const born = (newId: number) =>
            kind !== "chart" ? { paneId: newId, kind } : symbol ? { paneId: newId, kind, symbol, ...(timeframe ? { timeframe } : {}) } : bornChart(scene.tree, path.slice(0, -"/layout".length), was, newId);
          if (was.layout.kind === "empty") {
            if (anchor_pane_id !== undefined) return json(404, { error: "unknown_pane", reason: `no pane ${anchor_pane_id}` });
            const newId = mint();
            const newPane = born(newId);
            const nextLayout: LayoutNode["layout"] = { kind: "tree", value: { root: stackNode(newId), focused: newId } };
            const panes = [...was.panes, newPane];
            return commit({ ...was, layout: nextLayout, panes, chart_pane_id: kind === "chart" ? newId : was.chart_pane_id }, [newId]);
          }
          const newId = mint();
          const split = anchor_pane_id === undefined ? placeTree(was.layout.value, newId, position, mint) : splitTree(was.layout.value, anchor_pane_id, newId, position, mint);
          if (!split.ok) return json(split.status, split.body);
          const newPane = born(newId);
          const nextLayout: LayoutNode["layout"] = { kind: "tree", value: split.tree };
          const panes = [...was.panes, newPane];
          return commit({ ...was, layout: nextLayout, panes, chart_pane_id: kind === "chart" ? newId : was.chart_pane_id }, [newId]);
        }
        const into = verb === "move_pane" ? (body as { layout?: number }).layout : undefined;
        if (into !== undefined) {
          // Into another layout of the desk, which becomes the active one: from the active layout or a shelved one.
          const { pane_id, anchor_pane_id, position } = body as { pane_id: number; anchor_pane_id?: number; position: PanePosition };
          const desk = path.slice(0, -"/layout".length);
          const rows = (scene.tree[`${desk}/layouts`] as LayoutRow[] | undefined) ?? [];
          const active = rows.find((row) => row.active)?.id;
          const nodes = new Map<number, LayoutNode>();
          const of = (id: number) => nodes.get(id) ?? ((id === active ? was : scene.tree[`${path}@${id}`]) as LayoutNode | undefined);
          const target = of(into);
          if (!rows.some((row) => row.id === into) || !target) return json(409, { error: "declined", reason: `layout ${into} is not a layout of the desk` });
          const holds = (one: LayoutNode | undefined) => !!one && (one.popup === pane_id || (one.layout.kind === "tree" && containsPane(one.layout.value.root, pane_id)));
          const fromId = rows.map((row) => row.id).find((id) => holds(of(id)));
          if (fromId === undefined) return json(404, { error: "unknown_pane", reason: `no pane ${pane_id}` });
          if (fromId !== into) {
            const from = of(fromId)!;
            const left = from.popup === pane_id ? from.layout : (() => {
              const taken = takeTree((from.layout as { kind: "tree"; value: Tree }).value, pane_id);
              return taken ? ({ kind: "tree", value: taken } as const) : ({ kind: "empty" } as const);
            })();
            const panes = from.panes.filter((p) => p.paneId !== pane_id);
            nodes.set(fromId, { ...from, popup: from.popup === pane_id ? null : from.popup, layout: left, panes, chart_pane_id: repointChart(left, panes, from.chart_pane_id === pane_id ? null : from.chart_pane_id) });
            let placed: LayoutNode["layout"];
            if (target.layout.kind === "empty") placed = { kind: "tree", value: { root: stackNode(pane_id), focused: pane_id } };
            else {
              if (anchor_pane_id !== undefined && !containsPane(target.layout.value.root, anchor_pane_id)) return json(404, { error: "unknown_pane", reason: `no pane ${anchor_pane_id}` });
              const split = anchor_pane_id === undefined ? placeTree(target.layout.value, pane_id, position, mint) : splitTree(target.layout.value, anchor_pane_id, pane_id, position, mint);
              if (!split.ok) return json(split.status, split.body);
              placed = { kind: "tree", value: split.tree };
            }
            const moved = from.panes.find((p) => p.paneId === pane_id)!;
            nodes.set(into, { ...target, layout: placed, panes: [...target.panes, moved], chart_pane_id: moved.kind === "chart" ? pane_id : target.chart_pane_id });
            for (const [id, one] of nodes) scene.tree[id === active ? path : `${path}@${id}`] = one;
            mock.__push("changed", { path });
            activateLayout(scene.tree, desk, into, (changed) => mock.__push("changed", { path: changed }));
            return json(200, { node: path, pane_ids: [] });
          }
          // Already in a shelved `into`, the mock only picks it; in the active one, the move below.
          if (into !== active) {
            activateLayout(scene.tree, desk, into, (changed) => mock.__push("changed", { path: changed }));
            return json(200, { node: path, pane_ids: [] });
          }
        }
        if (verb === "move_pane") {
          const { pane_id, anchor_pane_id, position } = body as { pane_id: number; anchor_pane_id?: number; position: PanePosition };
          const inTree = was.layout.kind === "tree" && containsPane(was.layout.value.root, pane_id);
          if (was.popup !== pane_id && !inTree) return json(404, { error: "unknown_pane", reason: `no pane ${pane_id}` });
          if (anchor_pane_id !== undefined && (was.layout.kind !== "tree" || !containsPane(was.layout.value.root, anchor_pane_id))) {
            return json(404, { error: "unknown_pane", reason: `no pane ${anchor_pane_id}` });
          }
          if (was.popup === pane_id) {
            if (was.layout.kind === "empty") {
              const nextLayout: LayoutNode["layout"] = { kind: "tree", value: { root: stackNode(pane_id), focused: pane_id } };
              return commit({
                ...was,
                popup: null,
                layout: nextLayout,
                chart_pane_id: isChart(was.panes, pane_id) ? pane_id : was.chart_pane_id,
              });
            }
            const anchor = anchor_pane_id ?? was.layout.value.focused;
            const split = splitTree(was.layout.value, anchor, pane_id, position, mint);
            if (!split.ok) return json(split.status, split.body);
            const nextLayout: LayoutNode["layout"] = { kind: "tree", value: split.tree };
            return commit({
              ...was,
              popup: null,
              layout: nextLayout,
              chart_pane_id: isChart(was.panes, pane_id) ? pane_id : was.chart_pane_id,
            });
          }
          const tree = (was.layout as { kind: "tree"; value: Tree }).value;
          const ownStack = stackOf(tree.root, pane_id)!;
          const target = anchor_pane_id ?? tree.focused;
          if ((position === "tab" && ownStack.includes(target)) || (target === pane_id && ownStack.length === 1)) {
            return json(200, { node: path, pane_ids: [] });
          }
          const taken = takeTree(tree, pane_id);
          if (!taken) return json(200, { node: path, pane_ids: [] });
          const anchor = target === pane_id ? ownStack.find((id) => id !== pane_id)! : target;
          const split = splitTree(taken, anchor, pane_id, position, mint);
          if (!split.ok) return json(split.status, split.body);
          const nextLayout: LayoutNode["layout"] = { kind: "tree", value: split.tree };
          return commit({
            ...was,
            layout: nextLayout,
            chart_pane_id: isChart(was.panes, pane_id) ? pane_id : repointChart(nextLayout, was.panes, was.chart_pane_id),
          });
        }
        if (verb === "set_link") {
          const { pane_id, link = null } = body as { pane_id: number; link?: Link | null };
          if (!was.panes.some((p) => p.paneId === pane_id)) return json(404, { error: "unknown_pane", reason: `no pane ${pane_id}` });
          return commit(relinked(was, pane_id, link));
        }
        if (verb === "resize") {
          const { split, at: line } = body as { split: number; at: number };
          if (was.layout.kind !== "tree" || !rects(was.layout.value).splits.has(split)) {
            return json(404, { error: "unknown_split", reason: `no split ${split}` });
          }
          const clamped = clampAt(was.layout.value, split, line);
          const root = resizeNode(was.layout.value.root, split, clamped);
          return commit({ ...was, layout: { kind: "tree", value: { ...was.layout.value, root } } });
        }
        if (verb === "close_pane" || verb === "remove_pane") {
          const id = (body as { pane_id: number }).pane_id;
          if (was.popup === id) {
            return commit({ ...was, popup: null, panes: was.panes.filter((p) => p.paneId !== id) });
          }
          if (was.layout.kind !== "tree" || !containsPane(was.layout.value.root, id)) {
            return json(404, { error: "unknown_pane", reason: `no pane ${id}` });
          }
          const taken = takeTree(was.layout.value, id);
          const nextLayout: LayoutNode["layout"] = taken ? { kind: "tree", value: taken } : { kind: "empty" };
          const panes = was.panes.filter((p) => p.paneId !== id);
          return commit({ ...was, layout: nextLayout, panes, chart_pane_id: repointChart(nextLayout, panes, was.chart_pane_id) });
        }
        if (verb === "popup") {
          const { kind, symbol, timeframe, rect } = body as { kind: PaneKind; symbol?: string; timeframe?: string; rect?: LayoutNode["popup_rect"] };
          const kept = rect ? { popup_rect: rect } : {};
          const open = was.panes.find((p) => p.paneId === was.popup);
          if (open?.kind === kind) return rect ? commit({ ...was, ...kept }, [open.paneId]) : json(200, { node: path, pane_ids: [open.paneId] });
          if (was.layout.kind === "tree") {
            const existing = panesOf(was.layout.value.root).find((id) => was.panes.find((p) => p.paneId === id)?.kind === kind);
            if (existing !== undefined) {
              const nextTree = focusTree(was.layout.value, existing)!;
              return commit(
                {
                  ...was,
                  ...kept,
                  chart_pane_id: kind === "chart" ? existing : repointChart(was.layout, was.panes, was.chart_pane_id),
                  layout: { kind: "tree", value: nextTree },
                },
                [existing],
              );
            }
          }
          if (was.popup !== null) return json(409, { error: "popup_open", reason: "a pane of another kind is the popup" });
          const newId = mint();
          const newPane = kind === "chart" ? { paneId: newId, kind, ...(symbol ? { symbol } : {}), ...(timeframe ? { timeframe } : {}) } : { paneId: newId, kind };
          return commit({ ...was, ...kept, popup: newId, panes: [...was.panes, newPane] }, [newId]);
        }
      }
      // `chart/set_provider` keeps the pin (null clears it) on a chart's view and frames it, as the kernel does; the window
      // streams the pinned pair. Any other pane's is on its layout row.
      const pinned = /^desk\/([^/]+)\/chart(?:\/\d+)?\/set_provider$/.exec(at);
      const pinning = body as { pane_id?: number; provider?: string | null } | null;
      if (pinned && pinning?.pane_id !== undefined) {
        const path = `desk/${pinned[1]!}/chart/${pinning.pane_id}/view`;
        const was = scene.tree[path] as ViewPicks | undefined;
        const layoutAt = `desk/${pinned[1]!}/layout`;
        const held = scene.tree[layoutAt] as LayoutNode | undefined;
        if (!was && held?.panes.some((pane) => pane.paneId === pinning.pane_id)) {
          scene.tree[layoutAt] = { ...held, panes: held.panes.map((pane) => (pane.paneId === pinning.pane_id ? { ...pane, provider: pinning.provider ?? undefined } : pane)) };
          mock.__push("changed", { path: layoutAt });
          return json(200, { node: layoutAt });
        }
        if (!was) return json(404, { error: "not_found", reason: `no pane ${pinning.pane_id}` });
        scene.tree[path] = { ...was, pin: pinning.provider ?? null };
        return chartSent(path);
      }
      // `set_width` is kept for the pane's next load, which the fake does not size.
      const widened = /^(.+\/chart(?:\/\d+)?)\/set_width$/.exec(at);
      if (widened) return json(200, { node: `${widened[1]!}/view` });
      // `set_view` patches the pane's view node, as the kernel keeps it, and frames it, unless the scene holds or answers it.
      const viewed = /^(.+\/chart(?:\/\d+)?)\/set_view$/.exec(at);
      if (viewed && body && !scene.held?.includes(at) && !(scene.answers && at in scene.answers)) {
        const path = `${viewed[1]!}/view`;
        const was = node(scene.tree, path) as { settings?: object; instrument?: unknown };
        const patch = body as { settings?: object; session?: string; link?: Link | null };
        const bars = node(scene.tree, `${viewed[1]!}/series`) as BarsNode | undefined;
        // A future's bars take regular or extended alone (`frozen::session_refused`); the prior pick stands.
        if (patch.session && patch.session !== "regular" && patch.session !== "extended" && specOf((was.instrument ?? bars?.instrument) as WireSpec | null | undefined).class === "future")
          return json(400, { error: "bad_ask", reason: "session: a future's bars take regular (RTH) or extended (its Globex session)" });
        scene.tree[path] = { ...was, ...patch, ...(patch.settings ? { settings: { ...was.settings, ...patch.settings } } : {}) };
        // The group the layout read serves as `panes[].link`, framed as the kernel frames it.
        const desk = /^(desk\/[^/]+)\/chart(?:\/(\d+))?$/.exec(viewed[1]!);
        const layoutPath = desk && `${desk[1]!}/layout`;
        const placed = layoutPath ? (node(scene.tree, layoutPath) as LayoutNode | undefined) : undefined;
        if (layoutPath && placed && "link" in patch) {
          scene.tree[layoutPath] = relinked(placed, desk![2] ? Number(desk![2]) : (placed.chart_pane_id ?? -1), patch.link ?? null);
          mock.__push("changed", { path: layoutPath });
        }
        // A pick is also the last session chosen on a chart of its class, which the next chart opens on.
        const picked = specOf((was.instrument ?? bars?.instrument) as WireSpec | null | undefined).class;
        if (patch.session && (picked === "equity" || picked === "future")) {
          settings[`chart.session.${picked}`] = patch.session;
          sessionStorage.setItem(saved, JSON.stringify(settings));
          mock.__push("changed", { path: "ui/settings" });
          mock.__push("changed", { path: `data/coverage/${picked}` });
        }
        // A scene holding the pane's bars in each session (`timeframes["<tf>:<session>"]`) swaps in the picked one, its indicators as computed over it.
        const swapped = patch.session ? scene.timeframes?.[`${(was as ViewPicks).timeframe}:${patch.session}`] : undefined;
        if (swapped) scene.tree[`${viewed[1]!}/series`] = swapped;
        const sent = chartSent(path);
        if (swapped) indicated(`${viewed[1]!}/series`, "whole");
        return sent;
      }
      // `set_timeframe` frames the view, then the pane's values once its rows land, as the kernel does: a stream on the new pair hears them.
      const timed = /^(.+\/chart\/\d+)\/set_timeframe$/.exec(at);
      const tf = (body as { timeframe?: string } | null)?.timeframe;
      if (timed && tf && scene.timeframes) {
        const [view, bars] = [`${timed[1]!}/view`, `${timed[1]!}/series`];
        const was = node(scene.tree, view) as { timeframe: string };
        // A scene holding each session's bars for the timeframe (`<tf>:<session>`) swaps in the pane's session's.
        const keyed = scene.timeframes?.[`${tf}:${(was as ViewPicks).session ?? "extended"}`];
        const next = keyed ?? shelved.get(tf) ?? scene.timeframes?.[tf];
        if (!next) return json(409, { error: `no ${tf} bars in the scene` });
        if (!keyed) shelved.set(was.timeframe, scene.tree[bars] as BarsNode);
        scene.tree[view] = { ...was, timeframe: tf, visible_range: null };
        mock.__push("changed", { path: view });
        scene.tree[bars] = next;
        indicated(bars, "whole");
        answerWaiting();
        return json(200, {});
      }
      // `set_visible_range` holds the bars at or before each edge, the end cut at the last, as the kernel does.
      const ranged = /^(.+\/chart\/\d+)\/set_visible_range$/.exec(at);
      const edges = body as { from?: number; to?: number } | null;
      if (ranged && edges?.from !== undefined && edges.to !== undefined) {
        const rows = (node(scene.tree, `${ranged[1]!}/series`) as BarsNode | undefined)?.rows ?? [];
        if (rows.length > 0) {
          const before = (t: number) => rows.findLast((row: Row) => row.t <= t)?.t ?? rows[0]!.t;
          const view = `${ranged[1]!}/view`;
          const range = { start_utc: before(edges.from), end_utc: before(Math.min(edges.to, rows.at(-1)!.t)) };
          scene.tree[view] = { ...(node(scene.tree, view) as object), visible_range: range };
          mock.__push("changed", { path: view });
          if (scene.nothingOlder && edges.from < rows[0]!.t) return json(202, { node: view });
        }
      }
      // `add_indicator` binds the scene's series for the definition and frames the binding; `remove_indicator` unbinds it.
      const bound = /^(.+\/chart\/\d+)\/(add|remove)_indicator$/.exec(at);
      const barsAt = bound ? `${bound[1]!}/series` : "";
      const pick = body as { definition?: string; id?: string } | null;
      if (bound && bound[2] === "add" && pick?.definition && scene.binds?.[pick.definition]) {
        const id = crypto.randomUUID();
        const bars = scene.tree[barsAt] as BarsNode;
        scene.tree[barsAt] = { ...bars, indicators: [...(bars.indicators ?? []), { id, ...scene.binds[pick.definition]!, v: [...scene.binds[pick.definition]!.v] }] };
        mock.__push("changed", { path: `${bound[1]!}/indicators/${id}` });
        indicated(barsAt, "whole");
        return json(200, { id });
      }
      if (bound && bound[2] === "remove" && pick?.id && scene.binds) {
        const bars = scene.tree[barsAt] as BarsNode;
        scene.tree[barsAt] = { ...bars, indicators: (bars.indicators ?? []).filter((one) => one.id !== pick.id) };
        mock.__push("changed", { path: `${bound[1]!}/indicators/${pick.id}` });
        indicated(barsAt, "whole");
        return json(200, {});
      }
      // `update_indicator` recomputes the binding as the scene's `recompute` draws it, or declines as the dispatch does.
      const updated = /^(.+\/chart\/\d+)\/update_indicator$/.exec(at);
      const change = body as { id?: string; params?: Record<string, unknown>; expect?: unknown } | null;
      if (updated && change?.id && change.params && scene.recompute) {
        // The window's `expect` against the binding's params, as the dispatch compares them: another edit since is `changed`.
        const sorted = (value: unknown): string =>
          JSON.stringify(value, (_, one) => (one && typeof one === "object" && !Array.isArray(one) ? Object.fromEntries(Object.entries(one).sort(([x], [y]) => (x < y ? -1 : 1))) : one));
        const held = (scene.tree[`${updated[1]!}/indicators/${change.id}`] as { definition?: { params?: unknown } } | undefined)?.definition?.params;
        if ("expect" in change && sorted(change.expect) !== sorted(held))
          return json(409, { error: "changed", command_kind: "update_indicator", violations: [{ code: "changed", pointer: "/expect", message: "the indicator's params changed elsewhere since" }] });
        const drawn = scene.recompute(change.id, change.params);
        if (typeof drawn === "string") return json(409, { error: "declined", command_kind: "update_indicator", violations: [{ message: drawn }] });
        const [bars, kept] = [`${updated[1]!}/series`, `${updated[1]!}/indicators/${change.id}`];
        const was = scene.tree[bars] as BarsNode;
        const slot = (was.indicators ?? []).findIndex((one) => one.id === change.id);
        const others = (was.indicators ?? []).filter((one) => one.id !== change.id);
        others.splice(Math.max(slot, 0), 0, ...drawn.map((one) => ({ ...one, id: change.id! })));
        scene.tree[bars] = { ...was, indicators: others };
        const node = scene.tree[kept] as { definition: object } | undefined;
        if (node) scene.tree[kept] = { ...node, definition: { ...node.definition, params: change.params } };
        mock.__push("changed", { path: kept });
        indicated(bars, "whole");
        return json(200, {});
      }
      // A desk's alerts as the kernel keeps them: an add is active, an edit re-arms, a pause stops; each frames the list.
      const watched = /^(desk\/[^/]+\/watches)\/(add|edit|pause|remove)$/.exec(at);
      if (watched && body) {
        const [, path, act] = watched as unknown as [string, string, string];
        const asked = body as Partial<Watch> & { id?: string };
        // A drawing's kind, as the kernel binds it off the annotation.
        if (asked.drawing) {
          const kept = Object.entries(scene.tree).find(([key]) => key.endsWith(`/objects/${asked.drawing}`))?.[1] as
            | { primitive?: { kind: string; payload: { tool?: string; extend_left?: boolean; extend_right?: boolean } } }
            | undefined;
          const { kind, payload } = kept?.primitive ?? { kind: "", payload: {} };
          const shape = kind === "trendline" ? (payload.extend_left && payload.extend_right ? "extended_line" : payload.extend_left || payload.extend_right ? "ray" : "trend_line")
            : kind === "horizontal" ? "horizontal_line" : kind === "vertical" ? "vertical_line" : kind === "rectangle" ? "rectangle"
            : kind === "drawing" && (payload.tool === "horizontal_ray" || payload.tool === "parallel_channel") ? payload.tool : null;
          if (!shape) return json(400, { error: `no drawing ${asked.drawing}` });
          Object.assign(asked, { shape, level: null, waiting: "reading bars" });
        }
        const rows = (node(scene.tree, path) as Watch[] | undefined) ?? [];
        const fallback = watchMessage;
        // The message the kernel serves: the body's, else the row's own unless it was the default, which follows the edit.
        const said = (row: Watch, was?: Watch): Watch => ({
          ...row,
          message: "message" in asked ? asked.message || fallback(row) : was && was.message !== fallback(was) ? was.message : fallback(row),
        });
        const id = act === "add" ? crypto.randomUUID() : asked.id!;
        if (act !== "add" && !rows.some((row) => row.id === id)) return json(404, { error: `no watch ${id}` });
        scene.tree[path] =
          act === "add"
            ? [...rows, said({ price: null, upper: null, of: null, of_value: null, value: null, bars: null, interval: null, and: [], name: null, ...asked, fires: [], fired: null, spot: null, source: "alpaca", refused: null, id, state: "active", added_utc: Math.floor(Date.now() / 1000) } as Watch)]
            : act === "remove"
              ? rows.filter((row) => row.id !== id)
              : rows.map((row) => (row.id !== id ? row : act === "pause" ? { ...row, state: "paused" } : said({ ...row, ...(asked as Watch), state: "active" }, row)));
        mock.__push("changed", { path });
        return json(200, act === "add" ? { id, node: `${path}/${id}`, source: "alpaca", refused: null } : act === "remove" ? { removed: id } : { node: `${path}/${id}` });
      }
      // A clone: a new active copy of each id, no fires.
      const cloned = /^(desk\/[^/]+\/watches)\/clone$/.exec(at);
      if (cloned && body) {
        const path = cloned[1]!;
        const { ids } = body as { ids: string[] };
        const rows = (node(scene.tree, path) as Watch[] | undefined) ?? [];
        const missing = ids.find((id) => !rows.some((row) => row.id === id));
        if (missing) return json(404, { error: `no watch ${missing}` });
        const added_utc = Math.floor(Date.now() / 1000);
        const copies = ids.map((id) => ({ ...rows.find((row) => row.id === id)!, id: crypto.randomUUID(), state: "active", fires: [], fired: null, added_utc }) as Watch);
        scene.tree[path] = [...rows, ...copies];
        mock.__push("changed", { path });
        return json(200, { ids: copies.map((row) => row.id), node: path });
      }
      // The log's reads: every fire, an alert's, or one of it by its time; a clear drops every fire, the states kept.
      const logged = /^(desk\/[^/]+\/watches)\/(read|clear_log)$/.exec(at);
      if (logged && body) {
        const [, path, act] = logged as unknown as [string, string, string];
        const { ids, at_utc } = body as { ids?: string[]; at_utc?: number };
        const rows = (node(scene.tree, path) as Watch[] | undefined) ?? [];
        const missing = ids?.find((id) => !rows.some((row) => row.id === id));
        if (missing) return json(404, { error: `no watch ${missing}` });
        const read = (fire: Watch["fires"][number]) => ({ ...fire, read: true });
        scene.tree[path] = rows.map((row) => {
          if (act === "clear_log") return { ...row, fires: [], fired: null };
          if (ids && !ids.includes(row.id)) return row;
          const fires = row.fires.map((fire) => (at_utc === undefined || fire.at_utc === at_utc ? read(fire) : fire));
          return { ...row, fires, fired: fires.at(-1) ?? null };
        });
        mock.__push("changed", { path });
        return json(200, { node: path });
      }
      // A standing preference patches `link`, as the kernel writes it, and frames it.
      const link = scene.tree.link as { vault?: Record<string, unknown>; prefer?: Record<string, Record<string, string | string[]>> } | undefined;
      const asked = (body ?? {}) as { kind?: string; class?: string; value?: string | string[] };
      // `forget` deletes every credential: the venue rows go, the sim row stays, the vault unsealed.
      if (link && at === "link/vault/forget") {
        const { accounts, vault } = link as unknown as LinkNode;
        const rows = accounts.filter((row) => row.brokerage === "sim");
        const device = vault.device && { ...vault.device, enrolled: false };
        scene.tree.link = { ...link, venues: {}, accounts: rows, data: { databento: null, massive: null }, vault: { ...vault, state: "unsealed", locks_at: null, device } };
        mock.__push("changed", { path: "link" });
        return json(200, { state: "unsealed" });
      }
      if (link?.prefer && at === "link/prefer" && asked.kind && asked.class && asked.value !== undefined) {
        const prefer = { ...link.prefer, [asked.kind]: { ...link.prefer[asked.kind], [asked.class]: asked.value } };
        scene.tree.link = { ...link, prefer };
        mock.__push("changed", { path: "link" });
        return json(200, { node: "link", prefer });
      }
      // The device budget patches `link.data_budget`, as the kernel writes `data_budget.json`, and frames `link`.
      const usd = (body as { data_budget?: unknown } | null)?.data_budget;
      if (link && at === "link/data/budget" && typeof usd === "string") {
        scene.tree.link = { ...link, data_budget: usd };
        mock.__push("changed", { path: "link" });
        return json(200, { data_budget: usd });
      }
      if (at === "link/venue/unlink" && typeof (body as { venue?: unknown } | null)?.venue !== "string") return json(400, { error: "venue" });
      if (at === "agent/start") {
        if (starting) return json(409, { error: "starting", reason: "An Agent chat is already starting." });
        if (scene.held?.includes(at)) {
          starting = true;
          return new Promise<Response>(() => {});
        }
        const answer = scene.answers?.[at];
        const chat = body as { agent?: string; desk?: string; session?: string; new?: boolean } | null;
        if (!answer) {
          const listed = ["claude", "codex", "antigravity", "grok", "cursor", "muse"];
          if (!chat?.agent || !listed.includes(chat.agent)) return json(400, { error: "bad_ask", reason: "agent is one of the listed agents" });
          if (!chat.desk) return json(400, { error: "bad_ask", reason: "desk is a desk's id" });
        }
        starting = true;
        try {
          await new Promise((wake) => setTimeout(wake, answer?.after ?? 0));
          if (answer) return json(answer.status, answer.body);
          const session = chat!.new ? `${chat!.desk}-new` : (chat!.session ?? scene.chats?.[chat!.desk!]?.session ?? `${chat!.desk}-${chat!.agent}`);
          return json(200, { session, agent: chat!.agent, edit: null, images: chat!.agent !== "antigravity", config: [] });
        } finally {
          starting = false;
        }
      }
      if (scene.held?.includes(at)) return new Promise<Response>(() => {});
      if (scene.answers && at in scene.answers) {
        const answer = scene.answers[at]!;
        if (answer.after) await new Promise((wake) => setTimeout(wake, answer.after));
        // A connect's 200 is the registration the kernel then reads back, as `GET /read/agent`.
        if (at === "agent/connect" && answer.status === 200) scene.tree.agent = answer.body;
        return json(answer.status, answer.body);
      }
      // A seal or an unlock opens the vault, as the kernel's do; a seal answers the password it minted, and enrols the
      // device's slot when it asked the device.
      if (link && (at === "link/vault/mint" || at === "link/vault/unlock" || at === "link/vault/unlock_device")) {
        const { password = "MOCK1-MOCK2-MOCK3-MOCK4", device } = (body ?? {}) as { password?: string; device?: boolean };
        const slot = (link as unknown as LinkNode).vault.device;
        const enrolled = at === "link/vault/mint" ? device === true : slot?.enrolled;
        scene.tree.link = { ...link, vault: { ...link.vault, state: "unlocked", ...(slot && { device: { ...slot, enrolled } }) } };
        mock.__push("changed", { path: "link" });
        return json(200, at === "link/vault/mint" ? { password } : { state: "unlocked" });
      }
      // A lock closes a sealed vault, as the kernel's does.
      if (link && at === "link/vault/lock" && link.vault?.state !== "unsealed") {
        scene.tree.link = { ...link, vault: { ...link.vault, state: "locked" } };
        mock.__push("changed", { path: "link" });
        return json(200, { state: "locked" });
      }
      // A desk switch moves `active` in `desks`, as the kernel does.
      const switched = /^desk\/([^/]+)\/switch$/.exec(at);
      if (switched && Array.isArray(scene.tree.desks)) {
        scene.tree.desks = (scene.tree.desks as { id: string }[]).map((row) => ({ ...row, active: row.id === switched[1] }));
        return json(200, { desk: switched[1] });
      }
      // A desk's rename, delete and creation move the `desks` rows, as the kernel's do; a new desk is the active one.
      const desks = scene.tree.desks as DeskRow[] | undefined;
      const renamed = /^desk\/([^/]+)\/rename$/.exec(at);
      const named = (body as { name?: string } | null)?.name?.trim();
      if (desks && renamed) {
        if (!named) return json(400, { error: "bad_ask", reason: "type a name for the desk" });
        scene.tree.desks = desks.map((row) => (row.id === renamed[1] ? { ...row, name: named } : row));
        return json(200, { desk: renamed[1] });
      }
      const removed = /^desk\/([^/]+)\/delete$/.exec(at);
      if (desks && removed) {
        const left = desks.filter((row) => row.id !== removed[1]);
        scene.tree.desks = left.some((row) => row.active) || left.length === 0 ? left : left.map((row, n) => ({ ...row, active: n === 0 }));
        return json(200, { desk: removed[1] });
      }
      if (scene.plan && at === "desks/new" && (body as { dry?: boolean } | null)?.dry) return json(200, scene.plan(scene.tree.link));
      if (desks?.length && at === "desks/new") {
        if (!named) return json(400, { error: "bad_ask", reason: "a desk is named or not made" });
        const id = crypto.randomUUID();
        const from = node(scene.tree, `desk/${desks.find((row) => row.active)?.id ?? desks[0]!.id}/layout`) as LayoutNode | undefined;
        if (from) scene.tree[`desk/${id}/layout`] = tradingLayout(bornChart(scene.tree, `desk/${id}`, from, 1), from.sync);
        scene.tree.desks = [...desks.map((row) => ({ ...row, active: false })), { ...desks[0]!, id, name: named, active: true }];
        return json(200, { desk: id });
      }
      // An order names each desk, or each layout of a desk, once, else it is the kernel's 400 and nothing moves.
      const ordered = (rows: { id: string | number }[], asked: unknown, what: string) => {
        const ids = (asked as { ids?: unknown } | null)?.ids;
        const held = rows.map((row) => row.id);
        if (!Array.isArray(ids) || ids.length !== held.length || new Set(ids).size !== ids.length || !ids.every((id) => held.includes(id))) {
          return json(400, { error: "bad_ask", reason: `ids must name each ${what} once` });
        }
        return ids.map((id) => rows.find((row) => row.id === id)!);
      };
      if (desks && at === "desks/order") {
        const next = ordered(desks, body, "desk");
        if (next instanceof Response) return next;
        scene.tree.desks = next;
        mock.__push("changed", { path: "desks" });
        return json(200, { node: "desks" });
      }
      // `layouts/add` opens a layout at the strip's end on one chart on the focused chart's binding, and picks it, as the kernel does.
      const layoutsAdd = scene.focus && !(scene.answers && at in scene.answers) && /^(desk\/[^/]+)\/layouts\/add$/.exec(at);
      const addRows = layoutsAdd && (scene.tree[`${layoutsAdd[1]}/layouts`] as LayoutRow[] | undefined);
      const addFrom = layoutsAdd && (node(scene.tree, `${layoutsAdd[1]}/layout`) as LayoutNode | undefined);
      if (layoutsAdd && addRows && addFrom) {
        const desk = layoutsAdd[1]!;
        const id = Math.max(0, ...addRows.map((row) => row.id)) + 1;
        const paneId = Math.max(layoutNextId.get(`${desk}/layout`) ?? 0, maxLayoutId(addFrom) + 1);
        layoutNextId.set(`${desk}/layout`, paneId + 1);
        const pane = bornChart(scene.tree, desk, addFrom, paneId);
        const name = (body as { name?: string } | null)?.name ?? `Layout ${id}`;
        scene.tree[`${desk}/layouts`] = [...addRows.map((row) => ({ ...row, active: false })), { id, name, active: true, symbol: pane.symbol ?? null, timeframe: pane.timeframe ?? null }];
        scene.tree[`${desk}/layout`] = { ...addFrom, popup: null, chart_pane_id: paneId, panes: [pane], layout: { kind: "tree", value: { root: stackNode(paneId), focused: paneId } } };
        mock.__push("changed", { path: `${desk}/layouts` });
        mock.__push("changed", { path: `${desk}/layout` });
        return json(200, { node: `${desk}/layouts`, id });
      }
      // `layouts/pick` brings a layout the scene holds at `<desk>/layout@<id>`.
      const picked = scene.focus && !(scene.answers && at in scene.answers) && /^(desk\/[^/]+)\/layouts\/pick$/.exec(at);
      if (picked && activateLayout(scene.tree, picked[1]!, (body as { id: number }).id, (path) => mock.__push("changed", { path }))) return json(200, { node: `${picked[1]}/layouts` });
      const strip = /^desk\/([^/]+)\/layouts\/order$/.exec(at);
      const layouts = strip && (scene.tree[`desk/${strip[1]}/layouts`] as { id: number }[] | undefined);
      if (strip && layouts) {
        const next = ordered(layouts, body, "layout");
        if (next instanceof Response) return next;
        scene.tree[`desk/${strip[1]}/layouts`] = next;
        mock.__push("changed", { path: `desk/${strip[1]}/layouts` });
        return json(200, { node: `desk/${strip[1]}/layouts` });
      }
      // The scene's desks' Agent chats: `agent/start` answers per the wire contract (`{session, agent, edit, images, config}`),
      // and a rename, delete, pin or move rewrites the desks' histories, as the kernel keeps them.
      const chat = body as { agent?: string; desk?: string; session?: string; new?: boolean; title?: string; id?: string; value?: unknown; rank?: number | null; to?: string } | null;
      // The turns Taji started, read: the rows named, every row when none is.
      if (at === "agent/wakes/read") {
        type Log = { rows: { id: string; read: boolean }[]; unread: number };
        const ids = (body as { ids?: string[] | null } | null)?.ids;
        const was = (scene.tree["agent/wakes"] ?? { rows: [], unread: 0 }) as Log;
        const rows = was.rows.map((row) => (!ids || ids.includes(row.id) ? { ...row, read: true } : row));
        scene.tree["agent/wakes"] = { rows, unread: rows.filter((row) => !row.read).length };
        mock.__push("changed", { path: "agent/wakes" });
        return json(200, {});
      }
      if (at === "agent/pin" || at === "agent/move") {
        type Row = { session: string; at: string | null; pinned: boolean };
        // The kernel's order: pinned first in rank order (the list's own), then newest first.
        const filed = (pins: Row[], rest: Row[]) => [...pins, ...rest.sort((x, y) => (y.at ?? "").localeCompare(x.at ?? ""))];
        if (at === "agent/move") {
          if (!chat?.desk || !chat.to) return json(400, { error: "bad_ask", reason: "desk and to are desks' ids" });
          if (chat.to === chat.desk) return json(400, { error: "bad_ask", reason: "to is another desk" });
          if (!((scene.tree.desks ?? []) as DeskRow[]).some((one) => one.id === chat.to)) return json(404, { error: "desk", reason: "no such desk" });
        }
        const from = (scene.tree[`agent/chats/${chat?.desk}`] ?? []) as Row[];
        const row = from.find((one) => one.session === chat?.session);
        if (!row) return json(404, { error: "chat", reason: "no such chat" });
        const others = from.filter((one) => one !== row);
        if (at === "agent/move") {
          const into = (scene.tree[`agent/chats/${chat!.to}`] ?? []) as Row[];
          scene.tree[`agent/chats/${chat!.desk}`] = others;
          scene.tree[`agent/chats/${chat!.to}`] = filed([...into.filter((one) => one.pinned), ...(row.pinned ? [row] : [])], [...into.filter((one) => !one.pinned), ...(row.pinned ? [] : [row])]);
          return json(200, { session: row.session, desk: chat!.to });
        }
        const pins = others.filter((one) => one.pinned);
        const rank = typeof chat!.rank === "number" ? Math.min(chat!.rank, pins.length) : null;
        if (rank !== null) pins.splice(rank, 0, { ...row, pinned: true });
        scene.tree[`agent/chats/${chat!.desk}`] = filed(pins, [...others.filter((one) => !one.pinned), ...(rank === null ? [{ ...row, pinned: false }] : [])]);
        return json(200, { session: row.session, rank });
      }
      // An option set takes effect as asked, on the options the scene's start served, and is framed `config`.
      if (at === "agent/config" && chat?.session && chat.id) {
        const started = scene.answers?.["agent/start"]?.body as { config?: { id: string }[] } | undefined;
        const config = (started?.config ?? []).map((one) => (one.id === chat.id ? { ...one, currentValue: chat.value } : one));
        if (started) started.config = config;
        chatted(chat.session, [["config", { config }]]);
        return json(200, { session: chat.session, config });
      }
      const history = chat?.desk ? `agent/chats/${chat.desk}` : "";
      const rows = scene.tree[history] as { session: string; title: string | null }[] | undefined;
      if ((at === "agent/rename" || at === "agent/delete") && rows) {
        scene.tree[history] =
          at === "agent/rename" ? rows.map((row) => (row.session === chat!.session ? { ...row, title: chat!.title || null } : row)) : rows.filter((row) => row.session !== chat!.session);
        return json(200, { session: chat!.session });
      }
      // An approve or a decline moves the pending row off `pending` and frames `approvals`, as the kernel does; a row not pending is its 409.
      // An edit declines a pending one and leaves its order in the ticket (`Scene.taken`), a held draft its 409.
      const decided = /^approvals\/([^/]+)\/(approve|decline|edit)$/.exec(at);
      if (decided) {
        const [, id, act] = decided as unknown as [string, string, string];
        const parked = (scene.tree.approvals ?? []) as { id: string; state: string; account: string }[];
        const row = parked.find((one) => one.id === id);
        if (!row) return json(404, { error: "no_approval", reason: `no approval ${id}` });
        if (act === "edit") {
          if (node(scene.tree, `trading/${row.account}/draft`)) return json(409, { error: "draft_occupied", reason: "the ticket holds a draft; send or clear it first" });
          if (row.state === "pending") row.state = "declined";
          Object.assign(scene.tree, scene.taken?.[id]);
          for (const path of ["approvals", `trading/${row.account}/draft`, `trading/${row.account}/ticket`]) mock.__push("changed", { path });
          return json(200, row);
        }
        if (row.state !== "pending") return json(409, { error: "state", reason: `approval ${id} is ${row.state}`, state: row.state });
        row.state = act === "approve" ? "done" : "declined";
        mock.__push("changed", { path: "approvals" });
        return json(200, row);
      }
      // A reverse flips the held row's net and P&L, as the kernel's close then opposite market leaves it; flat is its 409.
      const reversed = /^trading\/([^/]+)\/positions\/([^/]+)\/reverse$/.exec(at);
      if (reversed) {
        const [, acct, spelt] = reversed as unknown as [string, string, string];
        const symbol = decodeURIComponent(spelt);
        const path = `trading/${acct}/account`;
        const book = node(scene.tree, path) as { positions: { symbol: string; net: string; unrealized: string | null }[] } | undefined;
        const row = book?.positions.find((one) => one.symbol === symbol);
        if (!book || !row) return json(409, { error: "flat", reason: `nothing is held on ${symbol} on ${acct}` });
        const flip = (text: string) => (text.startsWith("-") ? text.slice(1) : `-${text}`);
        scene.tree[path] = { ...book, positions: book.positions.map((one) => (one === row ? { ...one, net: flip(one.net), unrealized: "0" } : one)) };
        mock.__push("changed", { path });
        return json(202, { node: `trading/${acct}/positions/${symbol}` });
      }
      // A chart undo takes back the desk's newest change: the MCP act it was loses its Undo, framed on the desk's sessions.
      const undone = /^desk\/([^/]+)\/chart\/undo$/.exec(at)?.[1];
      if (undone) {
        const path = `agent/clients/${undone}`;
        const sessions = scene.tree[path] as { acts: { seq: number; undo: { seq: number } | null }[] }[] | undefined;
        const newest = sessions?.flatMap((one) => one.acts.flatMap((act) => (act.undo ? [act.undo.seq] : []))).sort((a, b) => b - a)[0];
        if (sessions && newest !== undefined) {
          scene.tree[path] = sessions.map((one) => ({ ...one, acts: one.acts.map((act) => (act.undo?.seq === newest ? { ...act, undo: null } : act)) }));
          mock.__push("changed", { path });
        }
        return json(200, scene.replies?.[at] ?? { node: `desk/${undone}/chart`, act: "add indicator" });
      }
      return json(200, seatedAnswer ?? scene.replies?.[at] ?? {});
    }
    console.error(`mock kernel: no ${request.method} ${path}${url.search}`);
    return json(404, { error: "not in the mock" });
  }) as typeof fetch;
  return () => {
    window.fetch = Fetch;
    window.WebSocket = Real;
  };
}

/**
 * `read/options/surface` over an `optionsChain` answer, as the kernel builds it (`taji_brokerage::surface`):
 * `smiles` the out-of-the-money IV per strike of each of `expiries` (default the expiry nearest 30 days), `atm` each
 * expiry's call-put mean IV straight between the strikes around spot, `tenors` straight in total variance between the
 * expiries around each (`null` outside them), `volume` today's per strike.
 */
export function optionsSurface(chain: ReturnType<typeof optionsChain>, expiries?: string[]) {
  const { spot, expiries: listed, rows } = chain.parts[0]!.rows;
  const iv = (expiry: string, strike: number, right: "Call" | "Put") => Number(rows.find((r) => r.expiry === expiry && Number(r.strike) === strike && r.right === right)!.iv);
  const strikes = [...new Set(rows.map((r) => Number(r.strike)))].sort((a, b) => a - b);
  const near = listed.reduce((best, one) => (Math.abs(one.dte - 30) < Math.abs(best.dte - 30) ? one : best));
  const smiles = (expiries ?? [near.expiry]).map((expiry) => {
    const at = listed.find((one) => one.expiry === expiry)!;
    return { ...at, points: strikes.map((k) => [String(k), iv(expiry, k, k >= spot ? "Call" : "Put").toFixed(4)]) };
  });
  const hi = strikes.findIndex((k) => k >= spot);
  const [k0, k1] = [strikes[hi - 1]!, strikes[hi]!];
  const atm = listed.map((one) => {
    const mid = (k: number) => (iv(one.expiry, k, "Call") + iv(one.expiry, k, "Put")) / 2;
    return { ...one, iv: (mid(k0) + ((spot - k0) / (k1 - k0)) * (mid(k1) - mid(k0))).toFixed(4) };
  });
  const tenors = (
    [
      ["1W", 7],
      ["2W", 14],
      ["1M", 30],
      ["2M", 61],
      ["3M", 91],
      ["6M", 182],
      ["9M", 273],
      ["1Y", 365],
    ] as const
  ).map(([tenor, days]) => {
    const j = atm.findIndex((one) => one.dte >= days);
    if (j <= 0 && atm[0]?.dte !== days) return { tenor, days, iv: null, from: [] as string[] };
    const [a, b] = [atm[Math.max(0, j - 1)]!, atm[j]!];
    const w = (one: typeof a) => Number(one.iv) ** 2 * one.dte;
    const total = a === b ? w(a) : w(a) + ((days - a.dte) / (b.dte - a.dte)) * (w(b) - w(a));
    return { tenor, days, iv: Math.sqrt(total / days).toFixed(4), from: [a.expiry, b.expiry] };
  });
  const volume = listed.flatMap((one) =>
    strikes.map((k) => {
      const of = (right: string) => rows.find((r) => r.expiry === one.expiry && Number(r.strike) === k && r.right === right)?.volume ?? null;
      return { expiry: one.expiry, root: one.root, strike: String(k), calls: of("Call"), puts: of("Put") };
    }),
  );
  return { underlying: chain.parts[0]!.symbol, provider: "alpaca", feed: null as string | null, spot: String(spot), smiles, atm, tenors, volume };
}

// `options/payoff` as the kernel answers it (`taji_brokerage::spread`), over the scene's own chain rows:
// the payoff at expiry off the strikes, `current`, the what-ifs and the greek off Black-Scholes at each row's IV, the
// probabilities lognormal at their mean IV, the chain's day 2026-09-30 its now. 409 where no chain lists a leg.
function optionsPayoff(tree: Scene["tree"], words: URLSearchParams): Response {
  type Row = { contract: string; root: string; expiry: string; strike: string; right: string; bid: string; ask: string; mid: string; iv: string; theo?: string };
  const rows = Object.entries(tree)
    .filter(([key]) => key.startsWith("get/chains?"))
    .flatMap(([, answer]) => (answer as { parts: { rows: { rows: Row[]; spot: number | null; feed?: string } }[] }).parts.map((part) => part.rows));
  const asked = words.get("symbols") ?? "";
  if (!asked.startsWith("spread:")) return json(400, { error: "bad_ask", reason: `read/options/payoff takes one spread: item, not ${asked}` });
  const legs = textOfItem(asked).split(",").map((word) => {
    const [side, ratio, contract] = word.split(":");
    const body = rows.find((body) => body.rows.some((row) => row.contract === contract));
    return { sign: side === "sell" ? -1 : 1, ratio: Number(ratio), row: body?.rows.find((row) => row.contract === contract), body };
  });
  if (legs.some((leg) => !leg.row)) return json(409, { error: "no_source", reason: "nothing quotes these legs" });
  const spot = legs[0]!.body!.spot ?? 0;
  const qty = Number(words.get("qty") ?? 1);
  const scale = qty * 100;
  const net = (pick: "bid" | "ask" | "mid") =>
    legs.reduce((sum, { sign, ratio, row }) => sum + sign * ratio * Number(pick === "mid" ? row!.mid : (sign > 0) === (pick === "ask") ? row!.ask : row!.bid), 0);
  const paid = words.has("net") ? Number(words.get("net")) : net("mid");
  const strikes = [...new Set(legs.map((leg) => Number(leg.row!.strike)))].sort((a, b) => a - b);
  const width = strikes.length > 1 ? strikes.at(-1)! - strikes[0]! : strikes[0]! / 10;
  const expiry = (x: number) => legs.reduce((sum, { sign, ratio, row }) => sum + sign * ratio * Math.max(0, row!.right === "Call" ? x - Number(row!.strike) : Number(row!.strike) - x), 0);
  const xs = [Math.max(0, strikes[0]! - width), ...strikes, strikes.at(-1)! + width];
  const vertices = xs.map((x) => [x, (expiry(x) - paid) * scale] as const);
  const breakevens = vertices.slice(1).flatMap(([x1, y1], i) => {
    const [x0, y0] = vertices[i]!;
    return (y0 < 0) !== (y1 < 0) && y1 !== y0 ? [x0 + ((x1 - x0) * -y0) / (y1 - y0)] : [];
  });
  const slope = (expiry(xs.at(-1)! + 1) - expiry(xs.at(-1)!)) * scale;
  const ys = vertices.map(([, y]) => y);
  const days = (row: Row) => Math.max(0.5, (Date.parse(row.expiry) - Date.parse("2026-09-30")) / 86_400_000);
  const bs = (row: Row, x: number, t: number, iv: number) => {
    const k = Number(row.strike);
    const call = row.right === "Call";
    if (t <= 0 || iv <= 0) return { value: Math.max(0, call ? x - k : k - x), delta: 0, gamma: 0, theta: 0, vega: 0, rho: 0 };
    const d1 = (Math.log(x / k) + (0.035 + (iv * iv) / 2) * t) / (iv * Math.sqrt(t));
    const d2 = d1 - iv * Math.sqrt(t);
    const pdf = Math.exp(-(d1 * d1) / 2) / Math.sqrt(2 * Math.PI);
    const disc = Math.exp(-0.035 * t);
    const n = call ? cdf(d2) : cdf(-d2);
    return {
      value: call ? x * cdf(d1) - k * disc * cdf(d2) : k * disc * cdf(-d2) - x * cdf(-d1),
      delta: call ? cdf(d1) : cdf(d1) - 1,
      gamma: pdf / (x * iv * Math.sqrt(t)),
      theta: (-(x * pdf * iv) / (2 * Math.sqrt(t)) - (call ? 1 : -1) * 0.035 * k * disc * n) / 365,
      vega: (x * pdf * Math.sqrt(t)) / 100,
      rho: ((call ? 1 : -1) * k * t * disc * n) / 100,
    };
  };
  const sampled = [...new Set([...Array.from({ length: 101 }, (_, i) => xs[0]! + ((xs.at(-1)! - xs[0]!) * i) / 100), ...xs])].sort((a, b) => a - b);
  const model = (x: number, shift: number, iv: number) => legs.map(({ sign, ratio, row }) => ({ sign: sign * ratio, f: bs(row!, x, (days(row!) - shift) / 365, Math.max(0, Number(row!.iv) + iv / 100)) }));
  const curve = (shift: number, iv: number) => sampled.map((x) => [x.toFixed(2), ((model(x, shift, iv).reduce((sum, one) => sum + one.sign * one.f.value, 0) - paid) * scale).toFixed(2)]);
  const sigma = legs.reduce((sum, { row }) => sum + Number(row!.iv), 0) / legs.length;
  const t = Math.min(...legs.map(({ row }) => days(row!))) / 365;
  const below = (x: number) => (x <= 0 ? 0 : cdf((Math.log(x / spot) - (0.035 - (sigma * sigma) / 2) * t) / (sigma * Math.sqrt(t))));
  const ifs = words.get("what_if") === "none" ? [] : (words.get("what_if") ?? "5:0,0:10,0:-10").split(",").map((w) => w.split(":").map(Number) as [number, number]);
  const greek = words.get("greek") as "delta" | "gamma" | "theta" | "vega" | "rho" | null;
  const sum = (x: number, g: "delta" | "gamma" | "theta" | "vega" | "rho") => model(x, 0, 0).reduce((s, one) => s + one.sign * one.f[g], 0) * scale;
  const edges = [0, ...breakevens, Infinity];
  const win = edges.slice(1).reduce((p, to, i) => {
    const from = edges[i]!;
    const probe = to === Infinity ? from * 1.5 + 1 : (from + to) / 2;
    return expiry(probe) - paid > 0 ? p + (to === Infinity ? 1 : below(to)) - below(from) : p;
  }, 0);
  const q = (pick: "bid" | "ask" | "mid") => net(pick).toFixed(2);
  const theos = legs.map(({ sign, ratio, row }) => (row!.theo ?? row!.mid) === undefined ? null : sign * ratio * Number(row!.theo ?? row!.mid));
  const theo = theos.some((one) => one === null) ? null : theos.reduce<number>((sum, one) => sum + one!, 0);
  return json(200, {
    provider: "alpaca",
    feed: legs[0]!.body!.feed ?? null,
    spot: spot.toFixed(2),
    quote: { bid: q("bid"), ask: q("ask"), mid: q("mid"), ts: "2026-09-30T19:44:55Z", theo: theo === null ? null : (Math.round(theo * 100) / 100).toFixed(2) },
    net: paid.toFixed(2),
    net_cost: (paid * scale).toFixed(2),
    qty: String(qty),
    multiplier: "100",
    legs: legs.map(({ sign, ratio, row }) => ({ instrument: { Option: { root: row!.root, expiry: row!.expiry, strike: row!.strike, right: row!.right } }, side: sign > 0 ? "Buy" : "Sell", ratio, row, spread_pct: row!.bid && row!.ask && row!.mid ? d(((Number(row!.ask) - Number(row!.bid)) / Number(row!.mid)) * 100, 10) : null })),
    payoff: {
      max_gain: slope > 0 ? null : Math.max(...ys).toFixed(2),
      max_loss: slope < 0 ? null : (-Math.min(...ys)).toFixed(2),
      breakevens: breakevens.map((b) => b.toFixed(2)),
      vertices: vertices.map(([x, y]) => [x.toFixed(2), y.toFixed(2)]),
      current: curve(0, 0),
      what_ifs: ifs.map(([d, iv]) => ({ days: d, iv_shift_pct: String(iv), curve: curve(d, iv) })),
      probability: sampled.map((x) => [x.toFixed(2), below(x).toFixed(4)]),
      probability_above: sampled.map((x) => [x.toFixed(2), (1 - Number(below(x).toFixed(4))).toFixed(4)]),
      win_rate: win.toFixed(4),
      ...(greek ? { greek: sampled.map((x) => [x.toFixed(2), sum(x, greek).toFixed(4)]) } : {}),
      greeks: Object.fromEntries((["delta", "gamma", "theta", "vega", "rho"] as const).map((g) => [g, sum(spot, g).toFixed(4)])),
    },
  });
}

// `read/options/finder` as the kernel answers it, off `optionsChain`'s rows:
// Bull Call Spreads and Bull Put Spreads at every strike from 5 under spot, Long Calls from 5 over, of the expiries
// 16 to 51 DTE, each priced at the legs' mid as `finder.rs` prices them, the win rate and the 90%/99% losses over a
// lognormal at the legs' mean IV.
type FakeRow = ReturnType<typeof optionsChain>["parts"][number]["rows"]["rows"][number];
type FakeLeg = { row: FakeRow; side: "Buy" | "Sell"; ratio: number };
const d = (n: number, dp = 2) => String(Math.round(n * 10 ** dp) / 10 ** dp);
const legOf = ({ row, side, ratio }: FakeLeg) => ({ instrument: `option:${row.contract}`, side, ratio });
/** The legs' expiry dollars per combo at `x`, bought at the signed per-share `net`. */
const atExpiry = (legs: FakeLeg[], net: number, x: number) =>
  100 * (legs.reduce((sum, { row, side, ratio }) => sum + (side === "Buy" ? 1 : -1) * ratio * Math.max(0, row.right === "Call" ? x - Number(row.strike) : Number(row.strike) - x), 0) - net);
const signed = (legs: FakeLeg[], of: (row: FakeRow, side: "Buy" | "Sell") => number) => legs.reduce((sum, { row, side, ratio }) => sum + (side === "Buy" ? 1 : -1) * ratio * of(row, side), 0);
/** `z` across ±4 standard deviations of the lognormal at `iv`, `t` years out, each with its weight. */
const lognormal = (spot: number, iv: number, t: number) =>
  Array.from({ length: 161 }, (_, i) => {
    const z = -4 + i * 0.05;
    return { z, x: spot * Math.exp(-(iv * iv * t) / 2 + iv * Math.sqrt(t) * z), w: (Math.exp(-(z * z) / 2) / Math.sqrt(2 * Math.PI)) * 0.05 };
  });

function fakePayoff(legs: FakeLeg[]) {
  const net = signed(legs, (row) => Number(row.mid));
  const ks = legs.map(({ row }) => Number(row.strike)).sort((a, b) => a - b);
  const span = ks.length > 1 ? ks.at(-1)! - ks[0]! : ks[0]! / 10;
  const xs = [...new Set([ks[0]! - span, ...ks, ks.at(-1)! + span])];
  const vertices = xs.map((x) => [x, atExpiry(legs, net, x)] as const);
  const ys = vertices.map(([, y]) => y);
  const rising = ys.at(-1)! > ys.at(-2)!;
  const breakevens = vertices.slice(1).flatMap(([x1, y1], i) => {
    const [x0, y0] = vertices[i]!;
    return (y0 < 0 && y1 >= 0) || (y0 >= 0 && y1 < 0) ? [x0 + ((x1 - x0) * -y0) / (y1 - y0)] : [];
  });
  return { net, vertices, max_gain: rising ? null : Math.max(...ys), max_loss: -Math.min(...ys), breakevens };
}

function fakeCandidate(type: string, name: string, legs: FakeLeg[], spot: number, dte: number, range: [number, number]) {
  const { net, vertices, max_gain, max_loss, breakevens } = fakePayoff(legs);
  const iv = legs.reduce((sum, { row }) => sum + Number(row.iv), 0) / legs.length;
  const t = dte / 365;
  const dist = lognormal(spot, iv, t);
  const [lo, hi] = [spot * (1 + range[0] / 100), spot * (1 + range[1] / 100)];
  const expected = Array.from({ length: 41 }, (_, k) => atExpiry(legs, net, lo + ((hi - lo) * k) / 40)).reduce((a, b) => a + b, 0) / 41;
  const worst = (z: number) => -Math.min(...dist.filter((one) => Math.abs(one.z) <= z).map((one) => atExpiry(legs, net, one.x)));
  const centre = legs[0]!.row;
  const k = Number(centre.strike);
  return {
    type,
    name,
    expiry: centre.expiry,
    days: dte,
    legs: legs.map(legOf),
    formula: legs.map(({ row, ratio }) => `${ratio > 1 ? `${ratio}×` : ""}${row.strike}${row.right === "Call" ? "C" : "P"}`),
    max_profit: max_gain === null ? null : d(max_gain),
    max_loss: d(max_loss),
    reward_risk: max_gain === null || max_loss <= 0 ? null : d(max_gain / max_loss),
    breakevens: breakevens.map((x) => d(x, 3)),
    theo: d(signed(legs, (row) => Number(row.theo)), 4),
    bid: d(signed(legs, (row, side) => Number(side === "Buy" ? row.bid : row.ask))),
    ask: d(signed(legs, (row, side) => Number(side === "Buy" ? row.ask : row.bid))),
    spread_pct: d(legs.reduce((sum, { row }) => sum + ((Number(row.ask) - Number(row.bid)) / Number(row.mid)) * 100, 0) / legs.length),
    expected_payoff: d(expected),
    win_rate: d(dist.filter((one) => atExpiry(legs, net, one.x) > 0).reduce((sum, one) => sum + one.w, 0), 4),
    max_loss_90: d(worst(1.645)),
    max_loss_99: d(worst(2.576)),
    vertices: vertices.map(([x, y]) => [d(x, 3), d(y)]),
    moneyness: Math.abs(k - spot) < 1.25 ? "atm" : (centre.right === "Call" ? k < spot : k > spot) ? "itm" : "otm",
  };
}

/** `read/options/finder`'s answer over `chain` (an `optionsChain`), its `limit` best by expected payoff. */
export function optionsFinder(chain: ReturnType<typeof optionsChain>, range: [number, number] = [5, 10], limit = 60) {
  const body = chain.parts[0]!.rows;
  const spot = body.spot;
  const kept = body.expiries.filter((e) => e.dte >= 16 && e.dte <= 51);
  const all = kept.flatMap(({ expiry, dte }) => {
    const rows = body.rows.filter((row) => row.expiry === expiry);
    const at = (strike: number, right: "Call" | "Put") => rows.find((row) => Number(row.strike) === strike && row.right === right);
    return rows
      .filter((row) => row.right === "Call" && Number(row.strike) >= spot - 5)
      .flatMap((call) => {
        const k = Number(call.strike);
        const [up, down] = [at(k + 5, "Call"), at(k - 2.5, "Put")];
        const put = at(k, "Put")!;
        return [
          ...(k > spot + 5 ? [fakeCandidate("long_call", "Long Call", [{ row: call, side: "Buy", ratio: 1 }], spot, dte, range)] : []),
          ...(up ? [fakeCandidate("bull_call_spread", "Bull Call Spread", [{ row: call, side: "Buy", ratio: 1 }, { row: up, side: "Sell", ratio: 1 }], spot, dte, range)] : []),
          ...(down ? [fakeCandidate("bull_put_spread", "Bull Put Spread", [{ row: put, side: "Sell", ratio: 1 }, { row: down, side: "Buy", ratio: 1 }], spot, dte, range)] : []),
        ];
      });
  });
  const candidates = all.sort((a, b) => Number(b.expected_payoff) - Number(a.expected_payoff)).slice(0, limit);
  return { underlying: body.rows[0]!.underlying, provider: "alpaca", feed: null as "opra" | "indicative" | null, spot: String(spot), from: "2026-11-01", to: "2026-11-30", range, candidates, evaluated: all.length, capped: false, cap: 20_000 };
}
