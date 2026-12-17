// A takeaway's anchors measured in window px, kept measured by `useMeasured`. A part mounts at once and its targets may
// come later or go: a MutationObserver watches only what can move an anchor (`watched`), re-aimed on every mutation, so
// a missing target is found again; a ResizeObserver on each found target and its pane re-measures a move with no mutation.
import type { components } from "@taji/wire";
import { useEffect, useState } from "react";
import type { Box } from "./route";

export type Anchor = components["schemas"]["TakeawayAnchor"];
type Watched = { el: Element; subtree: boolean };

const paneOf = (id: number) => document.querySelector(`.fr-center .pane[data-pane-id="${id}"]:not([inert])`);

const STRIP = 22;
/** How far a ring is drawn outside its box (`ringed`). */
export const RING_OUT = 4;

/** A `[data-row]`'s box: its own, or with `display: contents` its children's together. */
function rowBox(el: Element): DOMRect {
  const own = el.getBoundingClientRect();
  if (own.width || own.height || !el.children.length) return own;
  const all = [...el.children].map((one) => one.getBoundingClientRect());
  const [l, t, r, b] = [Math.min(...all.map((a) => a.left)), Math.min(...all.map((a) => a.top)), Math.max(...all.map((a) => a.right)), Math.max(...all.map((a) => a.bottom))];
  return new DOMRect(l, t, r - l, b - t);
}

/** What of `el`'s pane shows it: the pane's box cut by each scrolling ancestor between. */
function clipOf(el: Element, pane: Element): DOMRect {
  let [l, t, r, b] = [-Infinity, -Infinity, Infinity, Infinity];
  for (let up = el.parentElement; up && up !== pane.parentElement; up = up.parentElement) {
    const { overflowX, overflowY } = getComputedStyle(up);
    if (up !== pane && overflowX === "visible" && overflowY === "visible") continue;
    const at = up.getBoundingClientRect();
    [l, t, r, b] = [Math.max(l, at.left), Math.max(t, at.top), Math.min(r, at.right), Math.min(b, at.bottom)];
  }
  return new DOMRect(l, t, r - l, b - t);
}

/** Which way a row anchor's row lies past its pane's view, by the edge its ring would cross: null when in view, or not a row, or missing. */
export function rowPast(anchor: Anchor): "up" | "down" | null {
  const el = anchor.row ? target(anchor) : null;
  if (!el) return null;
  const box = rowBox(el);
  const clip = clipOf(el, el.closest(".pane")!);
  return box.top - RING_OUT < clip.top ? "up" : box.bottom + RING_OUT > clip.bottom ? "down" : null;
}

/** Pane: `.fr-center .pane[data-pane-id="N"]:not([inert])`. Level: that pane's `[data-eid="pane.anchor"][data-price="P"]` (`String(price)`). Row: that pane's `[data-row]` of the anchor's `row`. */
export function target(anchor: Anchor): Element | null {
  const pane = paneOf(anchor.pane);
  if (anchor.row) return pane?.querySelector(`[data-row="${CSS.escape(anchor.row)}"]`) ?? null;
  if (anchor.price == null) return pane;
  return pane?.querySelector(`[data-eid="pane.anchor"][data-price="${String(anchor.price)}"]`) ?? null;
}

const rounded = ({ left, top, width, height }: DOMRect): Box => [Math.round(left), Math.round(top), Math.round(width), Math.round(height)];

/** Pane: its box. Row: its box cut at the sides by its pane's view drawn in by a ring's outset, or where its ring would cross the view's top or bottom a 22 px strip 8 px in from that edge. Level: the box of a `[data-eid="pane.layer.tag"]` in the same pane whose centre lies within 6 px of the mark's centre, else the mark's box. */
export function measure(anchor: Anchor): Box | null {
  const el = target(anchor);
  if (!el) return null;
  if (anchor.row) {
    const past = rowPast(anchor);
    const clip = clipOf(el, el.closest(".pane")!);
    if (!past) {
      const box = rowBox(el);
      const [l, r] = [Math.max(box.left, clip.left + RING_OUT), Math.min(box.right, clip.right - RING_OUT)];
      return rounded(new DOMRect(l, box.top, r - l, box.height));
    }
    return rounded(new DOMRect(clip.left + 8, past === "up" ? clip.top + 4 : clip.bottom - 4 - STRIP, clip.width - 16, STRIP));
  }
  const mark = el.getBoundingClientRect();
  if (anchor.price == null) return rounded(mark);
  const centre = mark.top + mark.height / 2;
  const tags = [...el.closest(".pane")!.querySelectorAll('[data-eid="pane.layer.tag"]')].map((tag) => tag.getBoundingClientRect());
  return rounded(tags.find((tag) => Math.abs(tag.top + tag.height / 2 - centre) <= 6) ?? mark);
}

/** The elements whose mutations can move an anchor: `.grid` (childList), the anchored pane (attributes `inert`, `style`), and for a level its pane's `pane.axis` (subtree: childList, attributes `style`), or,
 *  until a pane drawn off a read mounts its axis, or for a row, the whole pane. */
export function watched(anchor: Anchor): Watched[] {
  const grid = document.querySelector(".fr-center .grid");
  const pane = document.querySelector(`.fr-center .pane[data-pane-id="${anchor.pane}"]`);
  const axis = anchor.price == null ? null : pane?.querySelector('[data-eid="pane.axis"]');
  return [grid && { el: grid, subtree: false }, pane && { el: pane, subtree: (anchor.price != null && !axis) || !!anchor.row }, axis && { el: axis, subtree: true }].filter((one): one is Watched => !!one);
}

type Observers = { mutations: MutationObserver; sizes: ResizeObserver };
/** A hook's: `aim` points the size observer at its found targets and returns what its anchors watch, `told` measures them again. */
type Entry = { aim: (sizes: ResizeObserver) => Watched[]; told: () => void };
const entries = new Set<Entry>();
let observers: Observers | null = null;

/** Every hook told to measure; the observers re-aimed at what each anchor's `watch` names and its found target. Each
 *  element is observed once, its subtree if any anchor asks it: observing a node again replaces its options. */
function relocate() {
  if (!observers) return;
  observers.mutations.disconnect();
  observers.sizes.disconnect();
  const deep = new Map<Element, boolean>();
  for (const { aim } of entries) for (const { el, subtree } of aim(observers.sizes)) deep.set(el, subtree || (deep.get(el) ?? false));
  for (const [el, subtree] of deep) observers.mutations.observe(el, { childList: true, attributes: true, attributeFilter: ["inert", "style"], characterData: subtree, subtree });
  for (const { told } of entries) told();
}

/** Each anchor measured, re-rendering only when one changes. Observers are created on first use; MutationObserver on each `watch(a)` element, ResizeObserver on each found target and its pane, `resize` on window. */
export function useMeasured<A>(anchors: A[], target: (a: A) => Element | null, measure: (a: A) => Box | null, watch: (a: A) => Watched[]): (Box | null)[] {
  const key = JSON.stringify(anchors);
  const [boxes, setBoxes] = useState<(Box | null)[]>(() => anchors.map(measure));
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for `anchors`; a new array of the same anchors is no change
  useEffect(() => {
    if (!observers) {
      // A ResizeObserver is told once on observing, so it only tells; a mutation may add a target, so it re-aims.
      observers = { mutations: new MutationObserver(relocate), sizes: new ResizeObserver(() => entries.forEach((entry) => entry.told())) };
      addEventListener("resize", relocate);
      addEventListener("scroll", () => entries.forEach((entry) => entry.told()), true);
    }
    const entry: Entry = {
      aim: (sizes) =>
        anchors.flatMap((anchor) => {
          const found = target(anchor);
          if (found) {
            sizes.observe(found);
            const pane = found.closest(".pane");
            if (pane) sizes.observe(pane);
          }
          return watch(anchor);
        }),
      told: () => {
        const next = anchors.map(measure);
        setBoxes((was) => (JSON.stringify(was) === JSON.stringify(next) ? was : next));
      },
    };
    entries.add(entry);
    relocate();
    return () => void entries.delete(entry);
  }, [key]);
  return boxes;
}
