// The view posts a surface shares with the chart (`plugins/chart/ui/acts.ts`): a symbol, a view pick, the desk's undo, a
// search's query. A view act carries its patches, which `send` paints before the post leaves (`state/act.ts`).
import { hashKey } from "@tanstack/react-query";
import type { Session } from "@taji/kit/state/item";
import type { Style as ChartStyle } from "@taji/kit/shell/tbglyphs";
import type { ChartSettings, Mode, StackPane } from "@taji/kit/chart/view";
import type { Link } from "@taji/kit/shell/layout";
import { act, type Patch } from "../state/act";
import type { Post } from "../trade/acts";

/** A node read as a record of its members, for `fieldPatch`. */
export type Node = Record<string, unknown>;

/** `key`'s node with its `field` made `next(was)`; the node itself where unread or already so. */
export const fieldPatch = (key: string, field: string, next: (was: unknown) => unknown): Patch => ({
  key,
  field: [field],
  apply: (prior) => {
    if (prior === null || typeof prior !== "object") return prior;
    const was = (prior as Node)[field];
    const now = next(was);
    return hashKey([now]) === hashKey([was]) ? prior : { ...(prior as Node), [field]: now };
  },
});

/** A pane's props, posted whole and drawn on its layout row, or its answer's, before the kernel answers; a refusal undoes the drawing. */
export function setPaneProps(deskId: string, paneId: number, props: unknown): Promise<{ status: number; body: unknown }> {
  const key = `desk/${deskId}/layout`;
  const swap = <T,>(match: (one: T) => boolean) => (was: unknown) => (Array.isArray(was) ? was.map((one: T) => (match(one) ? { ...one, props } : one)) : was);
  return act(`desk/${deskId}/layout/set_props`, { pane: paneId, props }, [
    fieldPatch(key, "panes", swap<{ paneId: number }>((one) => one.paneId === paneId)),
    fieldPatch(key, "answers", swap<{ pane_id: number }>((one) => one.pane_id === paneId)),
  ]);
}

/** The desk's last-interacted pane, the kernel's to pick. */
export const undo = (deskId: string, redo: boolean): Post => ({ path: `desk/${deskId}/chart/${redo ? "redo" : "undo"}`, body: {} });

/** The pane's own view picks; one absent keeps its value, `box: null` is the ATR box, `compare` replaces the list. */
export type ViewPatch = {
  scale?: Mode;
  style?: ChartStyle;
  box?: number | null;
  compare?: string[];
  profile?: boolean;
  /** The chart-syncing group, `LINKS`; null leaves it. */
  link?: Link | null;
  panes?: StackPane[];
  invert?: boolean;
  ratio?: number | null;
  axis?: "right" | "left";
  settings?: Partial<ChartSettings>;
  /** The hub's, `chart/data.ts`. */
  adjust_dividends?: boolean;
  session?: Session;
};

/** One patch per field written on the view, `settings` merged into its own; what the kernel derives (`box_size`) is its frame's. */
export const setView = (chart: string, patch: ViewPatch): Post => ({
  path: `${chart}/set_view`,
  body: patch,
  patches: Object.entries(patch)
    .filter(([, value]) => value !== undefined)
    .map(([field, value]) => fieldPatch(`${chart}/view`, field, field === "settings" ? (was) => ({ ...(was as object), ...(value as object) }) : () => value)),
});

/** The view's `instrument` stays the old symbol's until the kernel's frame: the window resolves none. */
export const setSymbol = (chart: string, symbol: string): Post => ({
  path: `${chart}/set_symbol`,
  body: { symbol },
  patches: [fieldPatch(`${chart}/view`, "symbol", () => symbol)],
});

/** The `search` product's query: with no class every class the linked providers search, each row naming its `class` and `provider`; a day cached by the kernel. */
export const searchQuery = (text: string, cls?: string) => `${cls ? `class=${cls}&` : ""}search=${encodeURIComponent(text)}`;

/** Makes `id` the active desk in the cache before the kernel hears it; a refusal restores the tabs. */
export function switchDesk(id: string) {
  return act(`desk/${id}/switch`, {}, [
    {
      key: "desks",
      field: [],
      apply: (prior) => {
        const rows = prior as { id: string; active: boolean }[] | undefined;
        if (!rows?.some((row) => row.id === id && !row.active)) return prior;
        return rows.map((row) => (row.active === (row.id === id) ? row : { ...row, active: row.id === id }));
      },
    },
  ]);
}
