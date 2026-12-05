// The drawing tool and the strip's toggles: one per window, the strip drawn in
// whichever chart is focused. Window state only, never posted.
import { useSyncExternalStore } from "react";
import { isDrawingTool, pointsOf, type DrawingTool } from "./drawings";
import type { DrawnObject } from "./objects";

/**
 * A tool a drawing kind is drawn with, and the strip's acts that are modes:
 * `measure` and `zoom`. The batch-1 tools keep their short ids; every later
 * one is the kernel's `DrawingTool` name.
 */
export type ToolId =
  | Exclude<DrawingTool, (typeof DRAWING_TOOLS)[keyof typeof DRAWING_TOOLS] & string>
  | "cursor"
  | "trend"
  | "ray"
  | "info"
  | "extended"
  | "angle"
  | "hline"
  | "hray"
  | "vline"
  | "cross"
  | "channel"
  | "regression"
  | "flat"
  | "disjoint"
  | "fib"
  | "fibext"
  | "fibchannel"
  | "long"
  | "short"
  | "pricerange"
  | "daterange"
  | "dprange"
  | "rect"
  | "text"
  | "measure"
  | "zoom";

/** The batch-1 tools that post the kernel's `drawing` primitive, and the tool each names. */
export const DRAWING_TOOLS = {
  info: "info_line",
  angle: "trend_angle",
  hray: "horizontal_ray",
  cross: "cross_line",
  channel: "parallel_channel",
  regression: "regression_trend",
  flat: "flat_top_bottom",
  disjoint: "disjoint_channel",
  fibext: "trend_based_fib_extension",
  fibchannel: "fib_channel",
  pricerange: "price_range",
  daterange: "date_range",
  dprange: "date_and_price_range",
} as const satisfies Record<string, DrawingTool>;

/** The kernel's drawing tool a strip tool posts, else undefined. */
export const drawingOf = (tool: ToolId): DrawingTool | undefined =>
  (DRAWING_TOOLS as Record<string, DrawingTool>)[tool] ?? (isDrawingTool(tool) ? tool : undefined);

/** The tool a drawn object is drawn with: its name and glyph in the strip's words. */
export function toolOfObject(o: DrawnObject): ToolId {
  switch (o.kind) {
    case "horizontal":
      return "hline";
    case "vertical":
      return "vline";
    case "trendline":
      return o.extendLeft && o.extendRight ? "extended" : o.extendRight ? "ray" : "trend";
    case "rectangle":
      return "rect";
    case "fib":
      return "fib";
    case "text":
      return "text";
    case "position":
      return o.side;
    case "drawing":
      return (Object.entries(DRAWING_TOOLS).find(([, tool]) => tool === o.tool)?.[0] as ToolId | undefined) ?? (o.tool as ToolId);
  }
}

/** The batch-1 points a tool's drawing takes, clicked or dragged; one-click tools are not here. */
export const DRAWN: Partial<Record<ToolId, 2 | 3>> = {
  trend: 2,
  ray: 2,
  info: 2,
  extended: 2,
  angle: 2,
  regression: 2,
  fib: 2,
  pricerange: 2,
  daterange: 2,
  dprange: 2,
  rect: 2,
  zoom: 2,
  channel: 3,
  flat: 3,
  disjoint: 3,
  fibext: 3,
  fibchannel: 3,
};

/**
 * The points a tool's drawing is clicked or dragged through, `more` when a
 * double-click ends it; undefined for a one-click tool.
 */
export function drawnOf(tool: ToolId): { n: number; more: boolean } | undefined {
  const fixed = DRAWN[tool];
  if (fixed) return { n: fixed, more: false };
  const drawing = drawingOf(tool);
  if (!drawing) return undefined;
  const p = pointsOf(drawing);
  // A note's two points land in one click (`notePoints`), as it does.
  return (p.n === 1 && !p.more) || drawing === "note" ? undefined : p;
}

/** What the cursor is: Cross, Dot, Arrow, Demonstration, Magic and Eraser. */
export type Pointer = "cross" | "dot" | "arrow" | "demonstration" | "magic" | "eraser";
export type Magnet = "off" | "weak" | "strong";

/**
 * The strip's state: the tool, the cursor it drops back to, the magnet and
 * whether it also snaps to indicators, Keep drawing (a tool stays after one
 * use), Lock (drawings, and apart from them indicators, neither move nor
 * reshape), what Hide hides, Remove's reach to locked drawings, the long
 * press's values tooltip, the icon the Icons tool places, and the tool last
 * picked from All tools that the strip holds no button for (its slot), null until one is.
 */
export type Strip = {
  tool: ToolId;
  pointer: Pointer;
  magnet: Magnet;
  snapIndicators: boolean;
  keep: boolean;
  lock: boolean;
  lockIndicators: boolean;
  hide: { drawings: boolean; indicators: boolean; positions: boolean };
  removeLocked: boolean;
  valuesTooltip: boolean;
  mark: string;
  last: ToolId | null;
  /** How many Zoom in frames the focused chart can step back out of. */
  zoomed: number;
};

let strip: Strip = {
  tool: "cursor",
  pointer: "cross",
  magnet: "off",
  snapIndicators: false,
  keep: false,
  lock: false,
  lockIndicators: false,
  hide: { drawings: false, indicators: false, positions: false },
  removeLocked: false,
  valuesTooltip: true,
  mark: "🙂",
  last: null,
  zoomed: 0,
};
const heard = new Set<() => void>();

export function setStrip(patch: Partial<Strip>): void {
  strip = { ...strip, ...patch };
  for (const hear of heard) hear();
}

export function setTool(to: ToolId): void {
  if (to !== strip.tool) setStrip({ tool: to });
}

/** The strip's Hide drawings, and ⌃⌥H. */
export const hideDrawings = () => setStrip({ hide: { ...strip.hide, drawings: !strip.hide.drawings } });

/** The strip's Zoom out, which the focused chart answers by stepping back one Zoom in. */
export const ZOOM_OUT = "taji:zoom-out";
export const zoomOut = () => window.dispatchEvent(new Event(ZOOM_OUT));

/** A drawing is done: the tool drops back to the cursor unless Keep drawing is on. */
export function toolDone(): void {
  if (!strip.keep) setTool("cursor");
}

const subscribe = (hear: () => void) => {
  heard.add(hear);
  return () => heard.delete(hear);
};

export const useStrip = (): Strip => useSyncExternalStore(subscribe, () => strip);
export const useTool = (): [ToolId, (to: ToolId) => void] => [useSyncExternalStore(subscribe, () => strip.tool), setTool];
