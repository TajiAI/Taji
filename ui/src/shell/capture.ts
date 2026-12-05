import { onFrame, verb } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { focusedPaneOf } from "./layout";

/** The kernel's `changed ui/capture` record: `pane` is a pane id, null for the focused pane. */
type Ask = { id: string; of: "pane" | "window"; pane: string | null };
type Rect = { x: number; y: number; width: number; height: number };
type Shot = (rect: Rect | null, opts: { maxEdge: number }) => Promise<string | null>;

/** The longest edge an agent is sent. */
export const MAX_EDGE = 1568;

/**
 * The `ui/captured` body for one ask: the window's PNG of the whole page, or of a pane's rectangle. `box` is a pane's
 * rectangle by id, null when no such pane is drawn; `focused` the focused pane's id.
 */
export async function captured(ask: Ask, shot: Shot | undefined, box: (pane: string) => Rect | null, focused: () => number | null) {
  if (!shot) return { id: ask.id, error: "no_window" };
  let rect: Rect | null = null;
  if (ask.of !== "window") {
    const pane = ask.pane ?? String(focused());
    rect = box(pane);
    if (!rect) return { id: ask.id, error: "no_pane" };
  }
  const png = await shot(rect, { maxEdge: MAX_EDGE });
  return png ? { id: ask.id, png } : { id: ask.id, error: "no_window" };
}

const frame = () => new Promise((next) => requestAnimationFrame(next));

/**
 * Takes a shot with the floats hidden (the Agent, the ticket, menus): the window's capture photographs what is on screen,
 * so one lying over a pane would be in the pane's picture. A conversation in a pane's slot (`data-place`) is that pane's own.
 */
export async function shooting<T>(take: () => Promise<T>): Promise<T> {
  const floats = [...document.querySelectorAll<HTMLElement>(".float:not([data-place])")].map((el) => [el, el.style.visibility] as const);
  for (const [el] of floats) el.style.visibility = "hidden";
  try {
    // Two frames: one to apply the style, one for the compositor to paint without them.
    await frame();
    await frame();
    return await take();
  } finally {
    for (const [el, was] of floats) el.style.visibility = was;
  }
}

/**
 * Runs asks one at a time. An ask that fails is answered `no_window` rather than left to reject the chain, which would
 * leave every later ask unanswered until reload; a failed `send` (the kernel's 404 for an id already timed out) is dropped.
 */
export function serial<A extends { id: string }, B>(run: (ask: A) => Promise<B>, send: (body: B | { id: string; error: string }) => unknown) {
  let queue: Promise<unknown> = Promise.resolve();
  return (ask: A) => {
    queue = queue
      .then(() => run(ask))
      .catch(() => ({ id: ask.id, error: "no_window" }))
      .then(send)
      .catch(() => undefined);
  };
}

type PaneEl = { dataset: { paneId?: string }; closest(selector: string): unknown; getBoundingClientRect(): Rect };

/**
 * A pane's rectangle, null when it is not drawn or not shown: a page in the chart card's place (Connections, Accounts)
 * leaves the desk mounted under it, inert, and its rectangle would be the page's pixels.
 */
export function paneBox(panes: Iterable<PaneEl>, pane: string): Rect | null {
  const el = [...panes].find((one) => one.dataset.paneId === pane);
  if (!el || el.closest("[inert]")) return null;
  const at = el.getBoundingClientRect();
  return { x: Math.round(at.x), y: Math.round(at.y), width: Math.round(at.width), height: Math.round(at.height) };
}

/** Answers each capture ask from the kernel. */
export function answerCaptures(): () => void {
  return onFrame((event, frame: { path?: string; record?: Ask }) => {
    if (event !== "changed" || frame.path !== "ui/capture" || !frame.record) return;
    // Only the page's own webContents is captured: the link sheet is its own view and never appears.
    const png = (window as unknown as { taji?: { snapshot?: { png?: Shot } } }).taji?.snapshot?.png;
    const shot: Shot | undefined = png && ((rect, opts) => shooting(() => png(rect, opts)));
    const box = (pane: string) => paneBox(document.querySelectorAll<HTMLElement>("[data-pane-id]"), pane);
    const focused = () => {
      const desk = queryClient.getQueryData<{ id: string; active: boolean }[]>(["read", "desks"])?.find((one) => one.active);
      const layout = desk && queryClient.getQueryData<LayoutNode>(["read", `desk/${desk.id}/layout`]);
      return layout ? focusedPaneOf(layout.layout) : null;
    };
    void captured(frame.record, shot, box, focused).then((body) => verb("ui/captured", body));
  });
}
