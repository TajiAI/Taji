// A film anchor measured in window px, kept measured by the product's `useMeasured` with the whole body watched, since a
// film anchor may be any element.
import { useMeasured } from "../../../../src/agent/takeaway/anchor";
import type { Box } from "../../../../src/agent/takeaway/route";
import type { Anchor } from "./state";

const pane = (id: number) => document.querySelector(`.fr-center .pane[data-pane-id="${id}"]:not([inert])`);

/** The element an anchor is measured from, or null while it is not drawn. */
const target = (anchor: Anchor): Element | null =>
  "pane" in anchor ? pane(anchor.pane) : document.querySelector(`[data-eid="${CSS.escape(anchor.eid)}"]`);

const rounded = (x: number, y: number, w: number, h: number): Box => [Math.round(x), Math.round(y), Math.round(w), Math.round(h)];

/** What a ring goes round, window px: the target's box, or the 0×0 spot `at` across it. */
function measure(anchor: Anchor): Box | null {
  const el = target(anchor);
  if (!el) return null;
  const b = el.getBoundingClientRect();
  if (anchor.at) return rounded(b.left + anchor.at[0] * b.width, b.top + anchor.at[1] * b.height, 0, 0);
  return rounded(b.left, b.top, b.width, b.height);
}

const body = () => [{ el: document.body, subtree: true }];

/** Each anchor `measure`d; a re-render only when one changes. */
const useBoxes = (anchors: Anchor[]) => useMeasured(anchors, target, measure, body);

/** Each anchor's point (its box's centre). */
export function useAnchors(anchors: Anchor[]): ([number, number] | null)[] {
  return useBoxes(anchors).map((b) => b && [Math.round(b[0] + b[2] / 2), Math.round(b[1] + b[3] / 2)]);
}
