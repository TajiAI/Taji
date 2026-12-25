import { onFrame, verb } from "@taji/plugin";
import { rendered, renderedOf, type Drawn, type Rendered } from "@taji/plugin/host";
import { queryClient } from "@taji/plugin/window";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { focusedPaneOf } from "./layout";

/** The kernel's `changed ui/capture` record: `pane` is a pane id, null for the focused pane; `as` the pane's pixels or its text. */
type Ask = { id: string; of: "pane" | "window"; pane: string | null; as?: "png" | "text" };
type Rect = { x: number; y: number; width: number; height: number };
type Shot = (rect: Rect | null, opts: { maxEdge: number }) => Promise<string | null>;

/** The longest edge an agent is sent. */
export const MAX_EDGE = 1568;

/**
 * The `ui/captured` body for one ask: the window's PNG of the whole page, or of a pane's rectangle. `box` is a pane's
 * rectangle by id, null when no such pane is drawn; `focused` the focused pane's id.
 */
export async function captured(ask: Ask, shot: Shot | undefined, box: (pane: string) => Rect | null | Promise<Rect | null>, focused: () => number | null) {
  if (!shot) return { id: ask.id, error: "no_window" };
  let rect: Rect | null = null;
  if (ask.of !== "window") {
    const pane = ask.pane ?? String(focused());
    rect = await box(pane);
    if (!rect) return { id: ask.id, error: "no_pane" };
  }
  const png = await shot(rect, { maxEdge: MAX_EDGE });
  return png ? { id: ask.id, png } : { id: ask.id, error: "no_window" };
}

/** How long a frame's `rendered()` is waited on: `capture.rs`'s `WAIT`, past which no read holds the ask. */
export const RENDERED_MS = 5000;

/**
 * The `ui/captured` body for a text ask, answered only in Taji's window (`frames`): every page hears the ask, and a plain
 * page or the phone holds no frame to ask. A framed pane's text is its frame's `rendered()`, any other pane's its body's
 * `renderedOf` with `drawn_by: null`. A frame silent for `wait` fails the ask, naming the pane.
 */
export async function told(
  ask: Ask,
  frames: boolean,
  paneOf: (pane: string) => Promise<HTMLElement | null>,
  focused: () => number | null,
  ofFrame: (frame: HTMLIFrameElement) => Promise<Drawn>,
  wait = RENDERED_MS,
): Promise<{ id: string; rendered: Rendered & { drawn_by: Drawn["drawn_by"] | null } } | { id: string; error: string }> {
  if (!frames) return { id: ask.id, error: "no_window" };
  const pane = ask.pane ?? String(focused());
  const el = await paneOf(pane);
  if (!el) return { id: ask.id, error: "no_pane" };
  const frame = el.querySelector<HTMLIFrameElement>("iframe.framed");
  if (!frame) return { id: ask.id, rendered: { ...renderedOf(el.querySelector<HTMLElement>(":scope > .pane-body") ?? el), drawn_by: null } };
  let timer: ReturnType<typeof setTimeout> | undefined;
  const silent = new Promise<never>((_, reject) => (timer = setTimeout(() => reject(new Error(`pane ${pane}'s frame did not answer rendered in ${wait} ms`)), wait)));
  return { id: ask.id, rendered: await Promise.race([ofFrame(frame), silent]).finally(() => clearTimeout(timer)) };
}

const frame = () => new Promise((next) => requestAnimationFrame(next));

/** The most frames `ready` waits: two seconds at 60 Hz, past the longest opening and a lazy chunk's load. */
const FRAMES = 120;
/** Frames in a row the rectangle must hold, and nothing load, before a pane is taken as drawn: its reads chain (layout, study, bars). */
const QUIET = 3;

/**
 * `measure`d until it holds for `QUIET` frames with nothing loading: an answer's frame opens out of its chip, and its
 * body loads when first shown and fades in; a crop of any of them half done is of the wrong pixels. Null at once for a pane not drawn.
 */
export async function ready(measure: () => Rect | null, loading: () => boolean, next: () => Promise<unknown> = frame): Promise<Rect | null> {
  let last = measure();
  for (let i = 0, held = 0; last && i < FRAMES; i++) {
    await next();
    const now = measure();
    held = now && !loading() && now.x === last.x && now.y === last.y && now.width === last.width && now.height === last.height ? held + 1 : 0;
    if (held === QUIET) return now;
    last = now;
  }
  return last;
}

/** A body still loading (`Reloadable`'s `data-pending` fallback) or a read in flight. */
const loading = () => document.querySelector("[data-pending]") !== null || queryClient.isFetching() > 0;

/** A pane whose body is still fading in (enter.css): a shot then is of dimmed pixels, and three frames pass well inside the fade on a fast display. */
export const entering = (pane: { children: ArrayLike<{ getAnimations?: () => unknown[] }> } | null) =>
  !!pane && Array.from(pane.children).some((child) => (child.getAnimations?.().length ?? 0) > 0);

/**
 * Takes a shot with the floats hidden (the Agent, the ticket, menus): the window's capture photographs what is on screen,
 * so one lying over a pane would be in the pane's picture. A conversation in a pane's slot (`data-place`) is that pane's
 * own, and so is the glass under the popup and under an answer's frame.
 */
export async function shooting<T>(take: () => Promise<T>): Promise<T> {
  const floats = [...document.querySelectorAll<HTMLElement>(".float:not([data-place], .popup-glass, .ans-glass)")].map((el) => [el, el.style.visibility] as const);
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

/** A pane's element, null when it is not drawn or not shown (`paneBox`). */
function shownPane<E extends PaneEl>(panes: Iterable<E>, pane: string): E | null {
  const el = [...panes].find((one) => one.dataset.paneId === pane);
  return !el || el.closest("[inert]") ? null : el;
}

/**
 * A pane's rectangle, null when it is not drawn or not shown: a page in the chart card's place (Connections, Accounts)
 * leaves the desk mounted under it, inert, and its rectangle would be the page's pixels.
 */
export function paneBox(panes: Iterable<PaneEl>, pane: string): Rect | null {
  const el = shownPane(panes, pane);
  if (!el) return null;
  const at = el.getBoundingClientRect();
  return { x: Math.round(at.x), y: Math.round(at.y), width: Math.round(at.width), height: Math.round(at.height) };
}

/** Answers each capture ask from the kernel, one at a time. */
export function answerCaptures(): () => void {
  const taji = (window as unknown as { taji?: { snapshot?: { png?: Shot; awake?: (on: boolean) => Promise<void> }; frames?: unknown } }).taji;
  const panes = () => document.querySelectorAll<HTMLElement>("[data-pane-id]");
  const box = (pane: string) => ready(() => paneBox(panes(), pane), () => loading() || entering(shownPane(panes(), pane)));
  const focused = () => {
    const desk = queryClient.getQueryData<{ id: string; active: boolean }[]>(["read", "desks"])?.find((one) => one.active);
    const layout = desk && queryClient.getQueryData<LayoutNode>(["read", `desk/${desk.id}/layout`]);
    return layout ? focusedPaneOf(layout.layout) : null;
  };
  const answer = (ask: Ask): Promise<{ id: string }> => {
    if (ask.as === "text") return told(ask, taji?.frames === true, async (pane) => ((await box(pane)) ? shownPane(panes(), pane) : null), focused, rendered);
    // Only the page's own webContents is captured: the link sheet is its own view and never appears.
    const png = taji?.snapshot?.png;
    return captured(ask, png && ((rect, opts) => shooting(() => png(rect, opts))), box, focused);
  };
  // Held awake for the whole answer, hidden or not: whether the page is hidden still follows the last answer's release.
  const awake = taji?.snapshot?.awake;
  const take = serial<Ask, { id: string }>(
    async (ask) => {
      await awake?.(true);
      return answer(ask).finally(() => awake?.(false));
    },
    (body) => verb("ui/captured", body),
  );
  return onFrame((event, frame: { path?: string; record?: Ask }) => {
    if (event === "changed" && frame.path === "ui/capture" && frame.record) take(frame.record);
  });
}
