// The kernel's pane topology, and the shell's desk and layout rows, as the window and its plugins read them (shapes: engine/crates/taji-pane-layout/src/persist.rs).

export type Dir = "row" | "col";

/** The chart-syncing groups, the kernel's words and their system emoji. */
export const LINKS = [
  { link: "rhomb", emoji: "🔶" },
  { link: "leaf", emoji: "🍀" },
  { link: "drop", emoji: "💧" },
  { link: "heart", emoji: "❤️" },
  { link: "poo", emoji: "💩" },
] as const;
/** A link key: the name of a group of panes that follow one chart. */
export type Link = (typeof LINKS)[number]["link"];

export type Node =
  | { split: { id: number; dir: Dir; at: number; a: Node; b: Node } }
  | { stack: { panes: number[]; active: number } };

export type Tree = { root: Node; focused: number };

export type Rect = { x: number; y: number; w: number; h: number };

export type LayoutNode = {
  layout: { kind: "empty" } | { kind: "tree"; value: Tree };
  popup: number | null;
  /** This layout's popup rectangle in px, kept by the kernel; null until one is placed (a hand-built node may omit it). */
  popup_rect?: Rect | null;
  chart_pane_id: number | null;
  sync: { symbol: boolean; interval: boolean; crosshair: boolean; time?: boolean; date_range?: boolean };
  panes: { paneId: number; kind: PaneKind; /** The pane's item. */ symbol?: string; timeframe?: string; /** The pane's chart-syncing group; absent in none. */ link?: Link }[];
};

export type PaneKind = "chart" | "ladder" | "book" | "watchlist" | "details" | "alerts" | "notes" | "chain" | "ticket" | "table" | "news" | "financials" | "filings" | "calendar" | "screener" | "agent" | (string & {});

/** `symbol` is the layout's main pane's item. */
export type LayoutRow = { id: number; name: string; active: boolean; symbol: string | null; timeframe: string | null; panes: number[] };

export type DeskRow = { id: string; name: string | null; active: boolean; notes: number };
