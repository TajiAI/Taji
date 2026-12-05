import { read } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import type { DeskRow, LayoutNode } from "@taji/kit/shell/layout";
import { MAX_EDGE } from "../shell/capture";
import { focusedPaneOf, panesOf } from "../shell/layout";

/** The kernel's `changed ui/capture` record: `pane` is a pane id, null for the focused pane. */
export type Ask = { id: string; of: "pane" | "window"; pane: string | null };
/** One pane of the active desk, as the page draws it. */
export type Drawn = { deskId: string; node: LayoutNode; paneId: number };
type Shot = (rect: null, opts: { maxEdge: number }) => Promise<string | null>;

/** The active desk and its layout, read now: the window that last moved them is closed. */
export async function activeLayout(): Promise<{ deskId: string; node: LayoutNode } | null> {
  const desk = ((await read("desks")) as DeskRow[]).find((one) => one.active);
  return desk ? { deskId: desk.id, node: (await read(`desk/${desk.id}/layout`)) as LayoutNode } : null;
}

/**
 * The `ui/captured` body for one ask with the window closed: the asked pane, or the focused one, drawn alone on the page and
 * shot whole. Nothing is on screen, so `of=window` is `no_window`.
 */
export async function answer(ask: Ask, layout: () => Promise<{ deskId: string; node: LayoutNode } | null>, draw: (pane: Drawn | null) => Promise<void>, shot: Shot | undefined) {
  if (ask.of === "window" || !shot) return { id: ask.id, error: "no_window" };
  const desk = await layout();
  const tree = desk?.node.layout.kind === "tree" ? desk.node.layout : null;
  const ids = tree ? panesOf(tree.value.root) : [];
  const paneId = ask.pane === null ? (tree && focusedPaneOf(tree)) : (ids.find((id) => String(id) === ask.pane) ?? null);
  if (!desk || paneId === null) return { id: ask.id, error: "no_pane" };
  await draw({ ...desk, paneId });
  const png = await shot(null, { maxEdge: MAX_EDGE });
  void draw(null);
  return png ? { id: ask.id, png } : { id: ask.id, error: "no_window" };
}

const frame = () => new Promise((next) => requestAnimationFrame(next));

/** Resolves once the pane is drawn, its body loaded (`Page.tsx` marks a loading one `data-pending`), and no read has been in flight for three frames in a row: a pane's reads chain (layout, chart, bars). */
export async function settled(): Promise<void> {
  for (let quiet = 0; quiet < 3; ) {
    await frame();
    const drawn = document.querySelector('[data-eid="pane"]') !== null && document.querySelector("[data-pending]") === null;
    quiet = drawn && queryClient.isFetching() === 0 ? quiet + 1 : 0;
  }
}
