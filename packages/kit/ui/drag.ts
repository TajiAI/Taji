// A floating panel dragged by its head: a press on the `[data-drag]` element inside the panel
// (not on a control in it) moves the panel 1:1 by `translate`, clamped so the head stays in the window. The offset
// lives as long as the panel's element: a reopened panel is a new element and starts where it opens. A window that
// shrinks pulls the head back in. A panel floating in a pane (`inPane`) is held whole inside the pane instead, its
// positioned ancestor: dragged, and whenever it or the pane resizes.
import { useEffect, useRef } from "react";

export type Point = { x: number; y: number };
type Box = { left: number; top: number; right: number; bottom: number };

/** What a press in a head still leaves to the press: the controls a head carries (its ✕, a rename, a menu). */
const CONTROLS = "button, input, select, textarea, a, label, [role=button], [role=tab], [contenteditable]";

/** The head a press at `target` drags by, else null: one on a control inside the head is the control's. */
export function grabbed(target: Pick<Element, "closest">): Element | null {
  const head = target.closest("[data-drag]");
  if (!head) return null;
  const control = target.closest(CONTROLS);
  return control && head.contains(control) ? null : head;
}

/** The offset `to`, clamped so `box` (the head's rect at offset `from`) stays in a `view`-sized window; a head wider or
 * taller than the window keeps its left or top edge in. */
export function within(to: Point, from: Point, box: Box, view: { width: number; height: number }): Point {
  const fit = (want: number, at: number, lo: number, hi: number, span: number) => Math.max(at - lo, Math.min(want, at + span - hi));
  return { x: fit(to.x, from.x, box.left, box.right, view.width), y: fit(to.y, from.y, box.top, box.bottom, view.height) };
}

/** What a drag keeps in, and the frame it keeps it in: the head in the window, or the whole panel in its pane. */
function bounds(panel: HTMLElement, head: HTMLElement, inPane: boolean): [Box, { width: number; height: number }] {
  if (!inPane) return [head.getBoundingClientRect(), { width: innerWidth, height: innerHeight }];
  const [box, pane] = [panel.getBoundingClientRect(), panel.offsetParent!.getBoundingClientRect()];
  return [{ left: box.left - pane.left, top: box.top - pane.top, right: box.right - pane.left, bottom: box.bottom - pane.top }, pane];
}

/** `ref` goes on the panel; `at` is its current offset, `reset` puts it back where it opens. The offset is written to the
 * element, not to React state, so a drag re-renders nothing. */
export function useDrag(inPane = false) {
  const at = useRef<Point>({ x: 0, y: 0 });
  const held = useRef<HTMLElement | null>(null);
  const put = (pane: HTMLElement, to: Point) => {
    at.current = to;
    pane.style.translate = `${to.x}px ${to.y}px`;
  };
  const ref = (pane: HTMLElement | null) => {
    if (!pane || pane === held.current) return;
    held.current = pane;
    at.current = { x: 0, y: 0 };
    pane.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      const head = grabbed(event.target as Element) as HTMLElement | null;
      // The nearest draggable panel owns its heads: one nested in another moves alone.
      if (!head || head.closest("[data-drags]") !== pane) return;
      event.preventDefault();
      const from = at.current;
      const [box, view] = bounds(pane, head, inPane);
      const move = (next: PointerEvent) => put(pane, within({ x: from.x + next.clientX - event.clientX, y: from.y + next.clientY - event.clientY }, from, box, view));
      const end = () => {
        head.removeEventListener("pointermove", move);
        head.removeEventListener("lostpointercapture", end);
      };
      head.setPointerCapture(event.pointerId);
      head.addEventListener("pointermove", move);
      head.addEventListener("lostpointercapture", end);
    });
    pane.dataset.drags = "";
  };
  // A window that shrinks, or a panel that grows in its pane, leaves it where it was: bring it back in, as a drag would hold it.
  useEffect(() => {
    const settle = () => {
      const pane = held.current;
      const head = pane?.querySelector<HTMLElement>("[data-drag]");
      if (pane && head) put(pane, within(at.current, at.current, ...bounds(pane, head, inPane)));
    };
    addEventListener("resize", settle);
    const panel = held.current;
    const grown = inPane && panel ? new ResizeObserver(settle) : null;
    if (grown && panel) for (const one of [panel, panel.offsetParent!]) grown.observe(one);
    return () => {
      removeEventListener("resize", settle);
      grown?.disconnect();
    };
  }, [inPane]);
  const reset = () => held.current && put(held.current, { x: 0, y: 0 });
  return { ref, at, reset };
}
