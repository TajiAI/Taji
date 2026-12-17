// A chart's pane stack: the price's pane and indicator panes top to bottom,
// each a share of the plot's height. Pure: the kernel holds the
// stack (`view.panes`), the page lays it out and edits it.
import type { StackPane } from "@taji/kit/chart/view";

export type Region = { top: number; h: number };

/** A pane's least height while dragging. */
export const MIN_PANE = 30;
/** A collapsed pane's height. */
export const COLLAPSED = 33;
/** The line between two panes. */
export const SEPARATOR = 1;
/** The price pane's share against a new pane's 1. */
const MAIN_SHARE = 2;

const pane = (main: boolean, indicators: string[], share = 1): StackPane => ({ main, indicators, share, collapsed: false, maximized: false });

/**
 * The stack as drawn: the stored panes holding a bound indicator (the price's
 * always), then each bound subplot indicator no pane holds in its own pane at
 * the bottom; an unplaced overlay draws with the price. A stored pane whose
 * indicators are all gone is hidden, not forgotten: the ids coming back (an
 * undo) bring it back where it was.
 */
export function resolve(stored: readonly StackPane[], indicators: readonly { id: string; pane?: string }[]): StackPane[] {
  const bound = new Set(indicators.map((one) => one.id));
  const base = stored.some((one) => one.main) ? stored : [pane(true, [], MAIN_SHARE), ...stored];
  const kept = base.flatMap((one) => {
    const ids = one.indicators.filter((id) => bound.has(id));
    return one.main || ids.length > 0 ? [{ ...one, indicators: ids }] : [];
  });
  const placed = new Set(kept.flatMap((one) => one.indicators));
  const main = kept.findIndex((one) => one.main);
  for (const { id, pane: kind } of indicators) {
    if (placed.has(id)) continue;
    placed.add(id);
    if (kind === "subplot") kept.push(pane(false, [id]));
    else kept[main] = { ...kept[main]!, indicators: [...kept[main]!.indicators, id] };
  }
  return kept;
}

/** Each indicator's strip, the renderer's word: -1 the price's pane, else its pane's place among the others. */
export function stripsOf(stack: readonly StackPane[], indicators: readonly { id: string }[]): number[] {
  const main = stack.findIndex((one) => one.main);
  return paneOf(stack, indicators).map((k) => (k === main ? -1 : k > main ? k - 1 : k));
}

/** Each indicator's pane in `stack`; one no pane holds is the price's. */
export function paneOf(stack: readonly StackPane[], indicators: readonly { id: string }[]): number[] {
  const main = stack.findIndex((one) => one.main);
  return indicators.map(({ id }) => {
    const at = stack.findIndex((one) => one.indicators.includes(id));
    return at < 0 ? main : at;
  });
}

/**
 * Each pane's band of a plot `plotH` tall: a maximized
 * pane takes it all and the rest are 0 tall; else a separator between panes, a
 * collapsed pane the lesser of an even split and `COLLAPSED`, and the rest the
 * remainder by share.
 */
export function layoutPanes(stack: readonly StackPane[], plotH: number): Region[] {
  const max = stack.findIndex((one) => one.maximized);
  if (max >= 0) return stack.map((_, k) => (k === max ? { top: 0, h: plotH } : { top: k < max ? 0 : plotH, h: 0 }));
  const room = Math.max(plotH - SEPARATOR * (stack.length - 1), 0);
  const even = room / Math.max(stack.length, 1);
  const folded = Math.min(even, COLLAPSED);
  const open = stack.filter((one) => !one.collapsed);
  const left = room - folded * (stack.length - open.length);
  const total = open.reduce((sum, one) => sum + one.share, 0) || 1;
  const heights = stack.map((one) => (one.collapsed ? folded : (left * one.share) / total));
  // Whole pixels, the remainder on the last open pane, so the bands tile the plot.
  const rounded = heights.map(Math.round);
  const last = stack.findLastIndex((one) => !one.collapsed);
  if (last >= 0) rounded[last]! += room - rounded.reduce((sum, h) => sum + h, 0);
  let top = 0;
  return rounded.map((h) => {
    const band = { top, h };
    top += h + SEPARATOR;
    return band;
  });
}

/**
 * The separator under pane `k` dragged `dy` px: the open panes on either side
 * trade height, neither under `MIN_PANE`, as the separator does; no
 * resize when the two cannot both hold it.
 */
export function resize(stack: readonly StackPane[], k: number, dy: number, plotH: number): StackPane[] {
  const pair = parted(stack, k);
  if (!pair) return [...stack];
  const [above, below] = pair;
  const bands = layoutPanes(stack, plotH);
  const total = bands[above]!.h + bands[below]!.h;
  if (total <= 2 * MIN_PANE) return [...stack];
  const top = Math.min(Math.max(bands[above]!.h + dy, MIN_PANE), total - MIN_PANE);
  const shares = stack[above]!.share + stack[below]!.share;
  return stack.map((one, n) =>
    n === above ? { ...one, share: (shares * top) / total } : n === below ? { ...one, share: (shares * (total - top)) / total } : one,
  );
}

/** The open panes the separator under pane `k` parts, above and below it; null where either side has none. */
function parted(stack: readonly StackPane[], k: number): [number, number] | null {
  const above = stack.findLastIndex((one, n) => n <= k && !one.collapsed);
  const below = stack.findIndex((one, n) => n > k && !one.collapsed);
  return above < 0 || below < 0 ? null : [above, below];
}

/**
 * The separator under pane `k` as a sash sizing the open pane below it: that pane, its height, the least and most
 * `resize` lets it take, and its height at the shares a new pane is given (the price's 2, any other's 1); held at its
 * height where `resize` moves nothing.
 */
export function sashOf(stack: readonly StackPane[], k: number, plotH: number): { below: number; size: number; min: number; max: number; defaultSize: number } {
  const bands = layoutPanes(stack, plotH);
  const pair = parted(stack, k);
  const held = (below: number) => ({ below, size: bands[below]!.h, min: bands[below]!.h, max: bands[below]!.h, defaultSize: bands[below]!.h });
  if (!pair) return held(k + 1);
  const [above, below] = pair;
  const total = bands[above]!.h + bands[below]!.h;
  if (total <= 2 * MIN_PANE) return held(below);
  const shareOf = (one: StackPane) => (one.main ? MAIN_SHARE : 1);
  const defaultSize = (total * shareOf(stack[below]!)) / (shareOf(stack[above]!) + shareOf(stack[below]!));
  return { below, size: bands[below]!.h, min: MIN_PANE, max: total - MIN_PANE, defaultSize };
}

/** Pane `k` swapped with its neighbour `by` (-1 up, 1 down). */
export function move(stack: readonly StackPane[], k: number, by: -1 | 1): StackPane[] {
  const to = k + by;
  if (to < 0 || to >= stack.length) return [...stack];
  const next = [...stack];
  [next[k], next[to]] = [next[to]!, next[k]!];
  return next;
}

/** Pane `k` collapsed, or restored to the height it had. */
export function toggleCollapse(stack: readonly StackPane[], k: number): StackPane[] {
  return stack.map((one, n) => (n === k ? { ...one, collapsed: !one.collapsed } : one));
}

/** Pane `k` maximized, or every pane restored. */
export function toggleMaximize(stack: readonly StackPane[], k: number): StackPane[] {
  const on = !stack[k]?.maximized;
  return stack.map((one, n) => ({ ...one, maximized: on && n === k }));
}

/** Whether pane `k` may collapse: not the price's, open, nothing maximized, and another pane stays open. */
export const collapsible = (stack: readonly StackPane[], k: number) =>
  !stack[k]!.main &&
  !stack[k]!.collapsed && !stack.some((one) => one.maximized) && stack.filter((one) => !one.collapsed).length > 1;

/** Indicator `id` moved to a new pane above or below pane `k`, or into existing pane `k`. */
export function moveTo(stack: readonly StackPane[], id: string, where: "above" | "below" | "into", k: number): StackPane[] {
  const target = stack[k]!;
  const out = stack.map((one) => (one === target ? one : { ...one, indicators: one.indicators.filter((other) => other !== id) }));
  if (where === "into") {
    out[k] = { ...target, indicators: [...target.indicators.filter((other) => other !== id), id] };
  } else {
    out[k] = { ...target, indicators: target.indicators.filter((other) => other !== id) };
    out.splice(where === "above" ? k : k + 1, 0, pane(false, [id]));
  }
  return out.filter((one) => one.main || one.indicators.length > 0);
}
