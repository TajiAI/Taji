// The kernel's pane topology and the helpers the shell derives from it.
// Shapes: engine/crates/taji-pane-layout/src/{tree,persist}.rs.
import { act, invalidate, keep, setting, verb } from "@taji/plugin";
import type { Post } from "@taji/plugin/window";
import { textOf } from "@taji/kit/state/item";
import { wordsOf } from "@taji/plugin/layer";
import { panes } from "@taji/plugin/host";
import { refusalLine, said } from "@taji/kit/trade/refusal";
import type { Dir, Link, LayoutNode, LayoutRow, Node, PaneKind, Rect, Tree } from "@taji/kit/shell/layout";
import type { Size } from "@taji/kit/ui/Corner";
import type { CSSProperties, PointerEvent as ReactPointerEvent } from "react";
import type { components } from "@taji/wire";

export const LINES = 24;
export const MIN = 3;

/** Taji's own kinds, in the gallery's order. */
export const KINDS: { kind: PaneKind; word: string }[] = [
  { kind: "chart", word: "Chart" },
  { kind: "watchlist", word: "Watchlist" },
  { kind: "details", word: "Details and news" },
  { kind: "alerts", word: "Alerts" },
  { kind: "notes", word: "Notes" },
  { kind: "ladder", word: "Ladder" },
  { kind: "book", word: "Positions and orders" },
  { kind: "chain", word: "Option chain" },
  { kind: "ticket", word: "Order ticket" },
  { kind: "table", word: "Data table" },
  { kind: "news", word: "News" },
  { kind: "financials", word: "Financials" },
  { kind: "filings", word: "Filings" },
  { kind: "calendar", word: "Calendar" },
  { kind: "screener", word: "Screener" },
];

/** A kind's word: Taji's own, else a registered pane's label, else the kind. */
export const wordOf = (kind: PaneKind): string => KINDS.find((one) => one.kind === kind)?.word ?? panes().find((pane) => pane.kind === kind)?.label ?? kind;

type Preset =
  | "single"
  | "two_col"
  | "two_row"
  | "three_col"
  | "left_major_right_stacked"
  | "quad_grid";

/** The stack holding `paneId` (the popup is in none). */
export function stackOf(layout: LayoutNode["layout"], paneId: number): { panes: number[]; active: number } | null {
  if (layout.kind !== "tree") return null;
  const find = (node: Node): { panes: number[]; active: number } | null =>
    "stack" in node ? (node.stack.panes.includes(paneId) ? node.stack : null) : find(node.split.a) ?? find(node.split.b);
  return find(layout.value.root);
}

/** A chart pane's item and interval as the head words them, else null. */
export function chartWord(node: LayoutNode, paneId: number): string | null {
  const pane = node.panes.find((one) => one.paneId === paneId);
  if (pane?.kind !== "chart" || !pane.symbol) return null;
  return pane.timeframe ? `${textOf(pane.symbol)} · ${pane.timeframe}` : textOf(pane.symbol);
}

/** A tab's words: a chart's item and interval, a stock pane's served title, else its kind's word. */
export const tabWord = (node: LayoutNode, paneId: number): string => {
  const own = node.panes.find((one) => one.paneId === paneId);
  return chartWord(node, paneId) ?? own?.title ?? wordOf(own?.kind ?? "chart");
};

/** Panes in depth-first slot order (`Tree::panes`). */
export function panesOf(node: Node): number[] {
  return "stack" in node ? [...node.stack.panes] : [...panesOf(node.split.a), ...panesOf(node.split.b)];
}

const cut = (r: Rect, dir: Dir, at: number): [Rect, Rect] =>
  dir === "row"
    ? [{ ...r, w: at - r.x }, { ...r, x: at, w: r.x + r.w - at }]
    : [{ ...r, h: at - r.y }, { ...r, y: at, h: r.y + r.h - at }];

/** Every pane's rectangle (a stack's tabs share it) and every split's, in canvas lines. */
export function rects(tree: Tree): { panes: Map<number, Rect>; splits: Map<number, Rect> } {
  const paneRects = new Map<number, Rect>();
  const splitRects = new Map<number, Rect>();
  const walk = (node: Node, r: Rect) => {
    if ("stack" in node) {
      for (const pane of node.stack.panes) paneRects.set(pane, r);
      return;
    }
    const { id, dir, at, a, b } = node.split;
    splitRects.set(id, r);
    const [ra, rb] = cut(r, dir, at);
    walk(a, ra);
    walk(b, rb);
  };
  walk(tree.root, { x: 0, y: 0, w: LINES, h: LINES });
  return { panes: paneRects, splits: splitRects };
}

/** The right edge, in canvas lines, an answer opens against: of `tiles`, the panes drawn, the largest chart's, the rightmost of
 *  equals, so a press on another chart moves none; the canvas's with no chart. */
export function chartEdge(tiles: { chart: boolean; rect: Rect }[]): number {
  const [most] = tiles.filter((tile) => tile.chart).sort(({ rect: a }, { rect: b }) => b.w * b.h - a.w * a.h || b.x - a.x);
  return most ? most.rect.x + most.rect.w : LINES;
}

/** The pane whose foot holds the agent's orb (prompt.css), of `tiles`, the panes drawn: the bottom chart nearest the
 *  canvas's middle, whose bar has free space, else the bottom pane under the middle (a split there gives the right one),
 *  which leaves the orb a row. `aside`, the orb at the canvas's right quarter, takes the pane under it. */
export function footPane(tiles: { paneId: number; chart: boolean; rect: Rect }[], aside: boolean): number | null {
  const at = aside ? (LINES * 3) / 4 : LINES / 2;
  const off = ({ rect }: { rect: Rect }) => Math.abs(rect.x + rect.w / 2 - at);
  const foot = tiles.filter(({ rect }) => rect.y + rect.h > LINES - 1);
  const charts = aside ? [] : foot.filter((one) => one.chart).sort((a, b) => off(a) - off(b));
  return (charts[0] ?? foot.find(({ rect }) => rect.x <= at && rect.x + rect.w > at))?.paneId ?? null;
}

/** Drop zone for `point` (in canvas lines) over `rect`: `"tab"` over the top `head` lines, `"left"`/`"right"` in the outer thirds, else `"above"`/`"below"` by half. */
export function zoneAt(rect: Rect, point: { x: number; y: number }, head: number): Zone {
  if (point.y < rect.y + head) return "tab";
  if (point.x < rect.x + rect.w / 3) return "left";
  if (point.x > rect.x + (2 * rect.w) / 3) return "right";
  return point.y < rect.y + rect.h / 2 ? "above" : "below";
}

/** Removes `pane`, collapsing an empty stack into its sibling; null when the last pane leaves (`take` in `tree.rs`). */
export function take(tree: Tree, pane: number): Tree | null {
  if (!containsPane(tree.root, pane)) return tree;
  const [root, heir] = removePaneNode(tree.root, pane);
  if (!root) return null;
  return { root, focused: tree.focused === pane ? heir! : tree.focused };
}

/** Where a drop of `pane` lands: the stack under `point`, its active pane (the move's anchor), the zone and the
 *  post-take rectangle (`tab` the whole stack, sides halved by `start + floor(extent / 2)`). Null off every stack, over
 *  a lone pane's own stack, over the head of a stack it already tabs in, and when the split has under `2 * MIN` lines. */
export function dropAt(tree: Tree, point: { x: number; y: number }, head: number, pane: number): Drop | null {
  const { panes: boxes } = rects(tree);
  const find = (node: Node): { panes: number[]; active: number } | null => {
    if ("stack" in node) {
      const r = boxes.get(node.stack.active)!;
      return point.x >= r.x && point.x < r.x + r.w && point.y >= r.y && point.y < r.y + r.h ? node.stack : null;
    }
    return find(node.split.a) ?? find(node.split.b);
  };
  const stack = find(tree.root);
  if (!stack) return null;
  const own = stack.panes.includes(pane);
  if (own && stack.panes.length === 1) return null;
  const zone = zoneAt(boxes.get(stack.active)!, point, head);
  if (own && zone === "tab") return null;
  const rest = take(tree, pane);
  if (!rest) return null;
  const target = stack.active === pane ? stack.panes.find((id) => id !== pane)! : stack.active;
  const r = rects(rest).panes.get(target);
  if (!r) return null;
  if (zone === "tab") return { anchor: stack.active, zone, rect: r };
  const dir: Dir = zone === "left" || zone === "right" ? "row" : "col";
  const [start, extent] = dir === "row" ? [r.x, r.w] : [r.y, r.h];
  if (extent < 2 * MIN) return null;
  const [a, b] = cut(r, dir, start + Math.floor(extent / 2));
  return { anchor: stack.active, zone, rect: zone === "left" || zone === "above" ? a : b };
}

/** The active pane of the stack whose rectangle borders `pane`'s on `dir` and overlaps it most, else null. */
export function neighbour(tree: Tree, pane: number, dir: "left" | "right" | "up" | "down"): number | null {
  const { panes: paneRects } = rects(tree);
  const r = paneRects.get(pane);
  if (!r) return null;

  const stacks: number[] = [];
  const collect = (node: Node) => {
    if ("stack" in node) {
      if (!node.stack.panes.includes(pane)) stacks.push(node.stack.active);
      return;
    }
    collect(node.split.a);
    collect(node.split.b);
  };
  collect(tree.root);

  let best: number | null = null;
  let bestOverlap = 0;
  for (const candidate of stacks) {
    const c = paneRects.get(candidate);
    if (!c) continue;
    let overlap = 0;
    if (dir === "left" && c.x + c.w === r.x) overlap = Math.min(r.y + r.h, c.y + c.h) - Math.max(r.y, c.y);
    else if (dir === "right" && c.x === r.x + r.w) overlap = Math.min(r.y + r.h, c.y + c.h) - Math.max(r.y, c.y);
    else if (dir === "up" && c.y + c.h === r.y) overlap = Math.min(r.x + r.w, c.x + c.w) - Math.max(r.x, c.x);
    else if (dir === "down" && c.y === r.y + r.h) overlap = Math.min(r.x + r.w, c.x + c.w) - Math.max(r.x, c.x);
    if (overlap > bestOverlap) {
      bestOverlap = overlap;
      best = candidate;
    }
  }
  return best;
}

/** Clamps `at` to the kernel's resize bounds for `split` (`bounds` in `tree.rs`). */
export function clampAt(tree: Tree, split: number, at: number): number {
  const rect = rects(tree).splits.get(split);
  const findSplit = (node: Node): Extract<Node, { split: unknown }>["split"] | null => {
    if ("stack" in node) return null;
    if (node.split.id === split) return node.split;
    return findSplit(node.split.a) ?? findSplit(node.split.b);
  };
  const found = findSplit(tree.root);
  const rounded = Math.round(at);
  if (!rect || !found) return rounded;

  const lines = (node: Node, along: Dir, out: number[] = []): number[] => {
    if ("split" in node) {
      if (node.split.dir === along) out.push(node.split.at);
      lines(node.split.a, along, out);
      lines(node.split.b, along, out);
    }
    return out;
  };
  const [start, extent] = found.dir === "row" ? [rect.x, rect.w] : [rect.y, rect.h];
  const inA = lines(found.a, found.dir);
  const inB = lines(found.b, found.dir);
  const lo = (inA.length ? Math.max(...inA) : start) + MIN;
  const hi = (inB.length ? Math.min(...inB) : start + extent) - MIN;
  return Math.min(Math.max(rounded, lo), hi);
}

const isLeaf = (node: Node) => "stack" in node && node.stack.panes.length === 1;
/** By shape, not lines: a dragged sash keeps the preset. */
const isSplit = (node: Node, dir: Dir): node is Extract<Node, { split: unknown }> => "split" in node && node.split.dir === dir;

/** The preset whose tree shape matches `layout`, else null. */
export function presetOf(layout: LayoutNode["layout"]): Preset | null {
  if (layout.kind !== "tree") return null;
  const { root } = layout.value;
  if (isLeaf(root)) return "single";
  if (isSplit(root, "row") && isLeaf(root.split.a) && isLeaf(root.split.b)) return "two_col";
  if (isSplit(root, "col") && isLeaf(root.split.a) && isLeaf(root.split.b)) return "two_row";
  if (
    isSplit(root, "row") &&
    isLeaf(root.split.a) &&
    isSplit(root.split.b, "row") &&
    isLeaf(root.split.b.split.a) &&
    isLeaf(root.split.b.split.b)
  )
    return "three_col";
  if (
    isSplit(root, "row") &&
    isLeaf(root.split.a) &&
    isSplit(root.split.b, "col") &&
    isLeaf(root.split.b.split.a) &&
    isLeaf(root.split.b.split.b)
  )
    return "left_major_right_stacked";
  if (
    isSplit(root, "col") &&
    isSplit(root.split.a, "row") &&
    isLeaf(root.split.a.split.a) &&
    isLeaf(root.split.a.split.b) &&
    isSplit(root.split.b, "row") &&
    isLeaf(root.split.b.split.a) &&
    isLeaf(root.split.b.split.b)
  )
    return "quad_grid";
  return null;
}

/** The pane the kernel has focused. */
export function focusedPaneOf(layout: LayoutNode["layout"]): number | null {
  return layout.kind === "tree" ? layout.value.focused : null;
}

/** Focuses `paneId` and activates its tab in the cache before the kernel hears it, or shows it where it is an answer; a
 *  refusal restores the prior focus. */
export function focusPane(deskId: string, paneId: number) {
  return act(`desk/${deskId}/layout/focus_pane`, { pane_id: paneId }, [
    {
      key: `desk/${deskId}/layout`,
      field: ["shown"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        return node?.shown !== paneId && node?.answers?.some((one) => one.pane_id === paneId) ? { ...node, shown: paneId } : prior;
      },
    },
    {
      key: `desk/${deskId}/layout`,
      field: ["layout", "value"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        if (node?.layout.kind !== "tree") return prior;
        let found = false;
        let changed = false;
        const visit = (n: Node): Node => {
          if ("stack" in n) {
            if (!n.stack.panes.includes(paneId)) return n;
            found = true;
            if (n.stack.active === paneId) return n;
            changed = true;
            return { stack: { ...n.stack, active: paneId } };
          }
          const a = visit(n.split.a);
          const b = visit(n.split.b);
          return a === n.split.a && b === n.split.b ? n : { split: { ...n.split, a, b } };
        };
        const root = visit(node.layout.value.root);
        if (!found || (!changed && node.layout.value.focused === paneId)) return prior;
        return { ...node, layout: { kind: "tree", value: { root, focused: paneId } } };
      },
    },
  ]);
}

const layoutKey = (deskId: string) => `desk/${deskId}/layout`;

/** The one of `rows` that `node` is, as a layout's read names none: the row holding most of its panes, or for an empty
 *  layout the active one where that holds none. */
export function layoutOf(rows: LayoutRow[] | undefined, node: LayoutNode): LayoutRow | undefined {
  if (node.panes.length === 0) return rows?.find((row) => row.active && row.panes.length === 0);
  const shared = (row: LayoutRow) => node.panes.filter((pane) => row.panes.includes(pane.paneId)).length;
  return rows?.filter(shared).sort((a, b) => shared(b) - shared(a))[0];
}

/** Each desk's last drawn node by its id, and each layout's by `<desk>/<layout>`. */
const held = new Map<string, LayoutNode>();
export function holdNode(deskId: string, rows: LayoutRow[] | undefined, node: LayoutNode): void {
  held.set(deskId, node);
  const row = layoutOf(rows, node);
  if (row) held.set(`${deskId}/${row.id}`, node);
}
export const heldDesk = (deskId: string) => held.get(deskId);
/** Layout `id`'s last node, unless its panes have since gone to another layout. */
export function heldLayout(deskId: string, rows: LayoutRow[] | undefined, id: number): LayoutNode | undefined {
  const node = held.get(`${deskId}/${id}`);
  return node && layoutOf(rows, node)?.id === id ? node : undefined;
}

/** What the canvas draws ahead of the kernel: the picks still out by desk, and the popup a press asked for. */
const picks = new Map<string, object>();
let asked: { deskId: string; kind: PaneKind } | null = null;
const ahead = new Set<() => void>();
const wake = () => {
  for (const hear of ahead) hear();
};
export const onAhead = (hear: () => void) => (ahead.add(hear), () => void ahead.delete(hear));
/** Whether a pick is out on `deskId`: until its answer the kernel refuses the reads of the picked layout's charts. */
export const picking = (deskId: string) => picks.has(deskId);
export const askedPopup = () => asked;
export function markPick(deskId: string, post: Promise<unknown>): void {
  const mine = {};
  picks.set(deskId, mine);
  wake();
  void post.finally(() => {
    if (picks.get(deskId) !== mine) return;
    picks.delete(deskId);
    wake();
  });
}

/** The refusal's line, or null for a 200. */
export const refusedLine = (answer: { status: number; body: unknown }): string | null => (answer.status === 200 ? null : refusalLine(answer.status, answer.body));

/** Flips the sync toggles in the cache before the kernel hears it; a refusal restores them. */
export function setSyncAct(deskId: string, patch: Parameters<typeof setSync>[1]) {
  const post = setSync(deskId, patch);
  return act(post.path, post.body, [
    {
      key: layoutKey(deskId),
      field: ["sync"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        if (!node || (Object.keys(patch) as (keyof typeof patch)[]).every((key) => !!node.sync[key] === patch[key])) return prior;
        return { ...node, sync: { ...node.sync, ...patch } };
      },
    },
  ]);
}

const firstActive = (node: Node): number => ("stack" in node ? node.stack.active : firstActive(node.split.a));
const containsPane = (node: Node, paneId: number): boolean =>
  "stack" in node ? node.stack.panes.includes(paneId) : containsPane(node.split.a, paneId) || containsPane(node.split.b, paneId);

function removePaneNode(node: Node, paneId: number): [Node | null, number | null] {
  if ("stack" in node) {
    const ix = node.stack.panes.indexOf(paneId);
    const panes = node.stack.panes.filter((id) => id !== paneId);
    if (!panes.length) return [null, null];
    const active = node.stack.active === paneId ? panes[Math.max(0, ix - 1)]! : node.stack.active;
    return [{ stack: { panes, active } }, active];
  }
  const inA = containsPane(node.split.a, paneId);
  const [holder, sibling] = inA ? [node.split.a, node.split.b] : [node.split.b, node.split.a];
  const [left, heir] = removePaneNode(holder, paneId);
  if (!left) return [sibling, firstActive(sibling)];
  return [{ split: { ...node.split, a: inA ? left : sibling, b: inA ? sibling : left } }, heir];
}

/**
 * Drops `paneId` from the tree (or popup) and `panes`, or ends it where it is an answer, in the cache before the kernel
 * hears it: the shown answer gone, the one focused last before it is shown.
 */
export function closePaneAct(deskId: string, paneId: number) {
  const post = closePane(deskId, paneId);
  return act(post.path, post.body, [
    {
      key: layoutKey(deskId),
      field: ["layout"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        if (!node) return prior;
        if (node.popup === paneId) return { ...node, popup: null };
        if (node.layout.kind !== "tree" || !containsPane(node.layout.value.root, paneId)) return prior;
        const next = take(node.layout.value, paneId);
        return { ...node, layout: next ? { kind: "tree", value: next } : { kind: "empty" } };
      },
    },
    {
      key: layoutKey(deskId),
      field: ["panes"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        if (!node?.panes.some((pane) => pane.paneId === paneId)) return prior;
        return { ...node, panes: node.panes.filter((pane) => pane.paneId !== paneId) };
      },
    },
    {
      key: layoutKey(deskId),
      field: ["answers"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        if (!node?.answers?.some((one) => one.pane_id === paneId)) return prior;
        return { ...node, answers: node.answers.filter((one) => one.pane_id !== paneId) };
      },
    },
    {
      key: layoutKey(deskId),
      field: ["shown"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        if (!node || node.shown !== paneId) return prior;
        const next = (node.answers ?? []).filter((one) => one.pane_id !== paneId).sort((a, b) => b.last_focus_utc - a.last_focus_utc)[0];
        return { ...node, shown: next?.pane_id ?? null };
      },
    },
  ]);
}

/** Docks the answer `paneId` in the active layout, where the kernel places it, then reads the layout again; a refusal
 *  comes back as its line, as do the lease's layers it bound on no chart (`released`), each its id's words. */
export async function keepAnswer(deskId: string, paneId: number): Promise<string | null> {
  const answer = await verb(`desk/${deskId}/layout/keep`, { pane: paneId });
  if (answer.status !== 200) return refusalLine(answer.status, answer.body);
  await invalidate(layoutKey(deskId));
  const { released } = answer.body as components["schemas"]["Kept"];
  return released.length > 0 ? `Kept; not drawn on its chart: ${released.map((layer) => wordsOf(layer.slice(layer.indexOf(".") + 1))).join(", ")}` : null;
}

/** The chart pane `step` on from the focused one in `Tree::panes` order, wrapping (F6), null with one chart; off a plot
 *  (`onChart` false) the first chart, stepping back the last. */
export function chartStepOf(node: LayoutNode, step: 1 | -1, onChart: boolean): number | null {
  if (node.layout.kind !== "tree") return null;
  const charts = panesOf(node.layout.value.root).filter((id) => node.panes.find((pane) => pane.paneId === id)?.kind === "chart");
  if (!onChart) return (step === 1 ? charts[0] : charts.at(-1)) ?? null;
  if (charts.length < 2) return null;
  const at = charts.indexOf(focusedChartOf(node) ?? charts[0]!);
  return charts[(at + step + charts.length) % charts.length]!;
}

/** The chart pane the chart keys and the ladder follows: the focused pane when a chart, else `chart_pane_id`. */
export function focusedChartOf(node: LayoutNode): number | null {
  const focused = focusedPaneOf(node.layout);
  return node.panes.find((pane) => pane.paneId === focused)?.kind === "chart" ? focused : node.chart_pane_id;
}

/** The first chart of `paneId`'s link group in `Tree::panes` order, the popup last; null with no group or none here (an idle group). */
export function groupChartOf(node: LayoutNode, paneId: number): number | null {
  const link = node.panes.find((pane) => pane.paneId === paneId)?.link;
  if (!link) return null;
  const order = node.layout.kind === "tree" ? panesOf(node.layout.value.root) : [];
  if (node.popup !== null && !order.includes(node.popup)) order.push(node.popup);
  return order.find((id) => node.panes.some((pane) => pane.paneId === id && pane.kind === "chart" && pane.link === link)) ?? null;
}

/** The chart `paneId` follows: its group's, else the focused chart's (an unlinked pane's and an idle group's). A chart
 *  follows none: it is a group's member, and the focused chart is the one the window watches. */
export const followedChartOf = (node: LayoutNode, paneId: number): number | null =>
  node.panes.find((pane) => pane.paneId === paneId)?.kind === "chart" ? focusedChartOf(node) : (groupChartOf(node, paneId) ?? focusedChartOf(node));

/** Whether a pane of `kind` is drawn on `node`'s canvas (its popup, or the active tab of its stack while not maximized on another pane; mirrors `Canvas.tsx`). */
export function shownKind(node: LayoutNode | undefined, kind: PaneKind, maximized = false): boolean {
  if (!node) return false;
  if (node.popup !== null && node.panes.find((pane) => pane.paneId === node.popup)?.kind === kind) return true;
  if (node.layout.kind !== "tree") return false;
  const active = node.layout.value.focused;
  const visit = (n: Node): boolean => {
    if ("stack" in n) {
      const id = n.stack.active;
      return (!maximized || id === active) && node.panes.find((pane) => pane.paneId === id)?.kind === kind;
    }
    return visit(n.split.a) || visit(n.split.b);
  };
  return visit(node.layout.value.root);
}

/** The desk's pane sync; a toggle absent keeps its value. */
export const setSync = (deskId: string, patch: { symbol?: boolean; interval?: boolean; crosshair?: boolean; time?: boolean; date_range?: boolean }): Post => ({
  path: `desk/${deskId}/layout/set_sync`,
  body: patch,
});

/** The pane's chart-syncing group, null leaving it (any kind; a chart's is also its `view.link`). */
export const setLink = (deskId: string, paneId: number, link: Link | null): Post => ({ path: `desk/${deskId}/layout/set_link`, body: { pane_id: paneId, link } });

/** Posts a layout act, then rereads the layout; a refusal comes back as its line (`line`, else `refusalLine`). */
export async function layoutAct(deskId: string, post: Post, line: (status: number, body: unknown) => string = refusalLine): Promise<string | null> {
  const answer = await verb(post.path, post.body);
  if (answer.status !== 200) return line(answer.status, answer.body);
  await invalidate(layoutKey(deskId));
  return null;
}

export const popup = (deskId: string, kind: PaneKind): Post => ({ path: `desk/${deskId}/layout/popup`, body: { kind } });

/** Keeps `rect` (px, rounded: the kernel keeps whole px) as this layout's popup rectangle, the popup of `kind` open, in the
 *  cache before the kernel hears it. */
export function keepPopupAct(deskId: string, kind: PaneKind, at: Rect) {
  const rect = { x: Math.round(at.x), y: Math.round(at.y), w: Math.round(at.w), h: Math.round(at.h) };
  return act(`desk/${deskId}/layout/popup`, { kind, rect }, [
    { key: layoutKey(deskId), field: ["popup_rect"], apply: (prior) => (prior ? { ...(prior as LayoutNode), popup_rect: rect } : prior) },
  ]);
}

/** A dock click, a card's Open as popup and `Alt`+digit: the popup of `kind` closes, else `showKind`. */
export async function openKind(deskId: string, kind: PaneKind, node: LayoutNode | undefined): Promise<string | null> {
  const open = node?.panes.find((pane) => pane.paneId === node.popup);
  if (open?.kind === kind) return refusedLine(await closePaneAct(deskId, open.paneId));
  return showKind(deskId, kind, node);
}

/** `kind` in view: the popup of it stays; one in the canvas is focused (the kernel's `popup` answers it); else it opens as
 *  the popup, its frame drawn from the press (`askedPopup`), one of another kind closed first, so the kernel's `popup_open`
 *  is never the user's to read. */
export async function showKind(deskId: string, kind: PaneKind, node: LayoutNode | undefined): Promise<string | null> {
  const open = node?.panes.find((pane) => pane.paneId === node.popup);
  if (open?.kind === kind) return null;
  const placed = node?.layout.kind === "tree" && panesOf(node.layout.value.root).some((id) => node.panes.find((pane) => pane.paneId === id)?.kind === kind);
  if (placed) return layoutAct(deskId, popup(deskId, kind));
  const mine = { deskId, kind };
  asked = mine;
  wake();
  try {
    const line = open ? refusedLine(await closePaneAct(deskId, open.paneId)) : null;
    return line ?? (await layoutAct(deskId, popup(deskId, kind)));
  } finally {
    if (asked === mine) {
      asked = null;
      wake();
    }
  }
}

const PINS_KEY = "taji.dock.pins";
const PINS: PaneKind[] = ["chart", "watchlist", "book"];
/** The dock's pinned kinds in order (`taji.dock.pins`). */
export const pins = (): PaneKind[] => setting(PINS_KEY, PINS);
/** Pins `kind` at the dock's end, or unpins it. */
export const pin = (kind: PaneKind, on: boolean) => (on ? pinBefore(kind, null) : keep(PINS_KEY, pins().filter((one) => one !== kind)));
/** Pins `kind` before the pin `before` (null: at the end), moving it there when pinned. */
export const pinBefore = (kind: PaneKind, before: PaneKind | null) => {
  const rest = pins().filter((one) => one !== kind);
  const at = before === null ? -1 : rest.indexOf(before);
  keep(PINS_KEY, at < 0 ? [...rest, kind] : [...rest.slice(0, at), kind, ...rest.slice(at)]);
};

export const addPane = (deskId: string, kind: PaneKind, position?: Zone, anchor?: number): Post => ({
  path: `desk/${deskId}/layout/add_pane`,
  body: { kind, ...(position && { position }), ...(anchor !== undefined && { anchor_pane_id: anchor }) },
});

/** `kind` added where the kernel places it, the Gallery's card and the Catalog's Add; a refusal comes back as the kernel's sentence alone. */
export const addKind = (deskId: string, kind: PaneKind) => layoutAct(deskId, addPane(deskId, kind), (_, body) => said(body));

/** A new pane of `paneId`'s kind on its right, as VS Code's and Zed's split editor; a refusal comes back as its line. */
export const splitRightAct = (deskId: string, node: LayoutNode, paneId: number, line?: (status: number, body: unknown) => string) => {
  const kind = node.panes.find((pane) => pane.paneId === paneId)?.kind;
  return kind ? layoutAct(deskId, addPane(deskId, kind, "right", paneId), line) : Promise.resolve(null);
};

export type Side = "left" | "right" | "above" | "below";
/** Where a move lands: beside a stack, or as a tab in it. */
export type Zone = Side | "tab";
export type Drop = { anchor: number; zone: Zone; rect: Rect };

/** `paneId` to `position` of `anchor` (its own stack's other tab when `anchor` is itself; the focused pane's stack when
 *  absent), in `layout` when named: another layout of the desk, which becomes the active one (no anchor: the kernel's place there). */
export const movePane = (deskId: string, paneId: number, position: Zone, anchor?: number, layout?: number): Post => ({
  path: `desk/${deskId}/layout/move_pane`,
  body: { pane_id: paneId, position, ...(anchor === undefined ? {} : { anchor_pane_id: anchor }), ...(layout === undefined ? {} : { layout }) },
});

/** `tree` with `split` at line `at`. */
export function atSplit(tree: Tree, split: number, at: number): Tree {
  const visit = (node: Node): Node => {
    if ("stack" in node) return node;
    const a = visit(node.split.a);
    const b = visit(node.split.b);
    return { split: { ...node.split, at: node.split.id === split ? at : node.split.at, a, b } };
  };
  return { ...tree, root: visit(tree.root) };
}

export const resize = (deskId: string, split: number, at: number): Post => ({ path: `desk/${deskId}/layout/resize`, body: { split, at } });

/** Moves `split` to `at` in the cache before the kernel hears it; a refusal restores the line. */
export function resizeAct(deskId: string, split: number, at: number) {
  const post = resize(deskId, split, at);
  return act(post.path, post.body, [
    {
      key: layoutKey(deskId),
      field: ["layout", "value"],
      apply: (prior) => {
        const node = prior as LayoutNode | undefined;
        if (node?.layout.kind !== "tree") return prior;
        return { ...node, layout: { kind: "tree", value: atSplit(node.layout.value, split, at) } };
      },
    },
  ]);
}

/** Closes `paneId`. */
export const closePane = (deskId: string, paneId: number): Post => ({ path: `desk/${deskId}/layout/close_pane`, body: { pane_id: paneId } });

/** `tool` in the head of `chart`'s pane (`desk/<id>/chart/<pane>`), shown or folded away. */
export const headTool = (chart: string | null, tool: string) => (chart ? document.querySelector<HTMLElement>(`[data-eid="w.${chart.split("/").at(-1)}.${tool}"]`) : null);

export type Box = Size & { x: number; y: number };
/** The least a popup's corner leaves it where its kind names none (`Pane.size.min`'s absence). */
export const POPUP_LEAST: Size = { w: 200, h: 120 };
/** The popup's first inset from the canvas's right edge, in px. */
const POPUP_INSET = 16;

/** The popup's rectangle in a `canvas`-sized canvas, in px: the kept one held to `least` and the canvas (the hold never
 *  written back), else `size` within 70% of the canvas each way, `inset` from its right edge and centred top to bottom. */
export function popupBox(kept: unknown, size: Size, canvas: Size, least: Size = POPUP_LEAST, inset = POPUP_INSET): Box {
  const held = kept as Partial<Box> | null;
  if (typeof held?.x === "number" && typeof held.y === "number" && typeof held.w === "number" && typeof held.h === "number") {
    const w = Math.min(Math.max(held.w, least.w), canvas.w);
    const h = Math.min(Math.max(held.h, least.h), canvas.h);
    return { w, h, x: Math.max(0, Math.min(held.x, canvas.w - w)), y: Math.max(0, Math.min(held.y, canvas.h - h)) };
  }
  const w = Math.round(Math.min(size.w, canvas.w * 0.7));
  const h = Math.round(Math.min(size.h, canvas.h * 0.7));
  return { w, h, x: Math.max(0, canvas.w - inset - w), y: Math.round((canvas.h - h) / 2) };
}

export const boxPx = (r: Box): CSSProperties => ({ position: "absolute", left: r.x, top: r.y, width: r.w, height: r.h });

/** A press on a floating frame's head moves `from` with the pointer, held in a `canvas`-sized canvas: `onLive` at each
 *  move, `onDone` once let go with where it was let go, null where it never moved. */
export function moveBox(start: ReactPointerEvent, from: Box, canvas: Size, onLive: (box: Box) => void, onDone: (box: Box | null) => void) {
  start.preventDefault();
  let last: Box | null = null;
  const move = (event: PointerEvent) => {
    last = { ...from, x: Math.round(Math.max(0, Math.min(from.x + event.clientX - start.clientX, canvas.w - from.w))), y: Math.round(Math.max(0, Math.min(from.y + event.clientY - start.clientY, canvas.h - from.h))) };
    onLive(last);
  };
  const end = () => {
    removeEventListener("pointermove", move);
    removeEventListener("pointerup", end);
    removeEventListener("pointercancel", end);
    onDone(last);
  };
  addEventListener("pointermove", move);
  addEventListener("pointerup", end);
  addEventListener("pointercancel", end);
}

/** A strip's tab or chip scrolled into its strip's view. */
export const intoView = (tab: HTMLElement | null) => tab?.scrollIntoView({ block: "nearest", inline: "nearest" });
