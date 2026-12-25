// The kernel's pane topology, and the shell's desk and layout rows, as the window and its plugins read them (shapes: engine/crates/taji-pane-layout/src/persist.rs).
import type { components } from "@taji/wire";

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
  panes: { paneId: number; kind: PaneKind; /** The pane's item. */ symbol?: string; timeframe?: string; /** The pane's chart-syncing group; absent in none. */ link?: Link; /** The tool it was built from; absent for none. */ from?: string; /** The provider pinned to answer it; absent on Auto. */ provider?: string; /** A stock pane's whole props value. */ props?: unknown; /** The kernel's words for what a stock pane shows; null where it has none. */ title?: string | null; /** Whether a study on the Desk ranked the stored table a `taji.table` pane shows; null for any other. */ badge?: components["schemas"]["Badge"] | null; /** The written plugin version whose product the pane shows, by `<id>@N` and the hosts it reaches; null for any other. */ origin?: components["schemas"]["Sourced"] | null; /** Whether its data is linked, as the kernel judges it; null where nothing judges the pane. */ state?: components["schemas"]["State"] | null; /** That item's sentence; null as `state` is. */ sentence?: string | null; /** The providers, by id, that would serve what a `no_data` sentence names unserved; absent when none would. */ would?: string[]; /** Why this Taji cannot read the props stored for it, which are kept; absent where it can. */ unread?: string | null }[];
  /** The panes an agent's reply opened, in no layout until kept, in the order they opened. */
  answers?: Answer[];
  /** The answer focused last, which the window shows; null with none. */
  shown?: number | null;
};

/** One answer of a layout: a stock pane in no grid, its `pane_id` (snake_case, as the kernel serves it) the id the pane verbs take. */
export type Answer = components["schemas"]["ArrangedAnswer"];

export type PaneKind = "chart" | "ladder" | "book" | "watchlist" | "details" | "alerts" | "notes" | "chain" | "ticket" | "table" | "news" | "financials" | "filings" | "calendar" | "screener" | "agent" | (string & {});

/** `symbol` is the layout's main pane's item. */
export type LayoutRow = { id: number; name: string; active: boolean; symbol: string | null; timeframe: string | null; panes: number[] };

export type DeskRow = { id: string; name: string | null; active: boolean; notes: number };
