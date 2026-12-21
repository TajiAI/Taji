// A pane dragged by its head or a tab. Past `SLOP` px the grid captures the pointer and a ghost follows it; the target
// zone comes from `dropAt` on the pointer's place in canvas lines, so no pane re-renders while it moves (`show` draws
// the one `.drop`). Held `HOLD_MS` over a layout tab it calls `onHold` (the canvas redraws that layout under it); release
// over a zone calls `onDrop`, `.drop` staying until what it returns settles, over a layout tab `onTab`; Escape, a lost
// capture or a release off both calls nothing.
import type { CSSProperties } from "react";
import { addPane, dropAt, layoutAct, LINES, pinBefore, type Drop } from "./layout";
import type { PaneKind, Rect, Tree } from "@taji/kit/shell/layout";

const SLOP = 4;
/** How long a pane drag rests on a layout tab before that layout is picked. */
export const HOLD_MS = 500;
/** The head's height in px: the `tab` zone's band. */
export const HEAD_PX = 28;

/** Canvas lines as a percent of the grid. */
export const pct = (lines: number) => `${(lines / LINES) * 100}%`;
/** A canvas rectangle in lines as the grid's absolute box, its gaps halved on each side. */
export const boxStyle = (r: Rect): CSSProperties => ({
  position: "absolute",
  left: `calc(${pct(r.x)} + var(--frame-gap) / 2)`,
  top: `calc(${pct(r.y)} + var(--frame-gap) / 2)`,
  width: `calc(${pct(r.w)} - var(--frame-gap))`,
  height: `calc(${pct(r.h)} - var(--frame-gap))`,
});

/** Draws the drop preview `el` (the grid's `.drop`) on `rect`, a tab zone as the head's band; null hides it. */
export function drawDrop(el: HTMLElement, at: { rect: Rect; tab: boolean } | null) {
  el.hidden = !at;
  if (!at) return el.removeAttribute("style");
  Object.assign(el.style, boxStyle(at.rect), at.tab && { height: `${HEAD_PX}px` });
}

/** Whose `.drop` is drawn, a drag or a drop still landing: one that ends later leaves a newer drag's alone. */
let drawing: object | null = null;

/** The ghost that follows a drag past its slop, `label` in it. */
function ghostOf(label: string) {
  const ghost = document.body.appendChild(document.createElement("div"));
  ghost.className = "drop-ghost";
  ghost.textContent = label;
  return ghost;
}
const follow = (ghost: HTMLElement, ev: PointerEvent) => {
  ghost.style.left = `${ev.clientX + 12}px`;
  ghost.style.top = `${ev.clientY + 12}px`;
};
/** The release's click lands on what was pressed: it is not a click. */
function swallowClick() {
  const swallow = (click: Event) => click.stopPropagation();
  addEventListener("click", swallow, { capture: true, once: true });
  setTimeout(() => removeEventListener("click", swallow, true));
}

export function dragPane({
  grid,
  start,
  label,
  tree,
  pane,
  show,
  onDrop,
  onHold,
  onTab,
}: {
  grid: HTMLElement;
  /** The press that began it. */
  start: { clientX: number; clientY: number; pointerId: number };
  label: string;
  /** The tree under the pointer now: a layout picked mid-drag brings its own. */
  tree: () => Tree | null;
  pane: number;
  show(drop: Drop | null): void;
  onDrop(drop: Drop): Promise<unknown>;
  onHold(layout: number): void;
  onTab(layout: number): void;
}) {
  let ghost: HTMLElement | null = null;
  let hit: Drop | null = null;
  let tab: HTMLElement | null = null;
  let over: HTMLElement | null = null;
  let hold: ReturnType<typeof setTimeout> | undefined;
  const mine = {};
  const overTab = (next: HTMLElement | null) => {
    if (next === over) return;
    clearTimeout(hold);
    over?.removeAttribute("data-drag-over");
    over = next;
    if (!next) return;
    next.setAttribute("data-drag-over", "");
    hold = setTimeout(() => onHold(layoutOf(next)), HOLD_MS);
  };

  const move = (ev: PointerEvent) => {
    if (!ghost) {
      if (Math.hypot(ev.clientX - start.clientX, ev.clientY - start.clientY) < SLOP) return;
      grid.setPointerCapture(start.pointerId);
      ghost = ghostOf(label);
    }
    follow(ghost, ev);
    tab = layoutTabAt(ev);
    overTab(tab);
    const now = tab ? null : tree();
    const box = grid.getBoundingClientRect();
    const line = box.height / LINES;
    hit = now && dropAt(now, { x: ((ev.clientX - box.left) / box.width) * LINES, y: (ev.clientY - box.top) / line }, HEAD_PX / line, pane);
    drawing = mine;
    show(hit);
  };
  const clear = () => {
    if (drawing === mine) show(null);
  };
  const end = () => {
    grid.removeEventListener("pointermove", move);
    grid.removeEventListener("pointerup", up);
    grid.removeEventListener("pointercancel", stop);
    grid.removeEventListener("lostpointercapture", stop);
    document.removeEventListener("keydown", escape, true);
    overTab(null);
    if (!ghost) return;
    ghost.remove();
    swallowClick();
    if (grid.hasPointerCapture(start.pointerId)) grid.releasePointerCapture(start.pointerId);
  };
  const stop = () => {
    end();
    clear();
  };
  const up = () => {
    const [drop, onto] = ghost ? [hit, tab] : [null, null];
    if (drop) {
      end();
      return void onDrop(drop).finally(clear);
    }
    stop();
    if (onto) onTab(layoutOf(onto));
  };
  const escape = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape") return;
    ev.stopPropagation();
    stop();
  };
  grid.addEventListener("pointermove", move);
  grid.addEventListener("pointerup", up);
  grid.addEventListener("pointercancel", stop);
  grid.addEventListener("lostpointercapture", stop);
  document.addEventListener("keydown", escape, true);
}

const layoutOf = (tab: HTMLElement) => Number(tab.dataset.eid!.slice("toolbar.layouts.".length));
/** The layout tab under the pointer, if any. */
const layoutTabAt = (ev: PointerEvent) =>
  [...document.querySelectorAll<HTMLElement>('[data-eid="toolbar.layouts"] [role="tab"][data-eid^="toolbar.layouts."]')].find((tab) => inside(tab.getBoundingClientRect(), ev)) ?? null;

/** Whether a kind drag is live (the dock stays shown while one is). */
let kindDragging = false;
const draggingWakes = new Set<() => void>();
const setKindDragging = (to: boolean) => {
  kindDragging = to;
  for (const wake of draggingWakes) wake();
};
export const onKindDrag = (wake: () => void) => (draggingWakes.add(wake), () => void draggingWakes.delete(wake));
export const isKindDragging = () => kindDragging;

/** Where a kind dragged from the dock or the gallery lands: among the pins before `before` (null: their end), a pane's
 *  zone, or the whole of an empty canvas. */
export type KindDrop = { pin: PaneKind | null } | { drop: Drop } | { empty: true };

/** The pins' place for pointer position `at` along the dock (y in a column, x in a row): before the first app whose
 *  middle lies past it, else their end. */
export const pinPlace = (apps: { kind: PaneKind; start: number; size: number }[], at: number): PaneKind | null => apps.find((app) => at < app.start + app.size / 2)?.kind ?? null;

/** The post `landKind` made in the release now heard, whose preview stays until it settles. */
let landing: Promise<unknown> | null = null;

const inside = (box: DOMRect, ev: PointerEvent) => ev.clientX >= box.left && ev.clientX < box.right && ev.clientY >= box.top && ev.clientY < box.bottom;

/**
 * A kind dragged from a dock app or a gallery card. The canvas's grid captures the pointer past `SLOP` (a card's gallery
 * closes then, by `onStart`, and the pointer is kept); over the dock, a line marks its place among the pins (`kind`'s
 * own left out; across a column, down a row); over the canvas, its drop zones, or the whole canvas when the layout is empty,
 * drawn until what `onDrop` lands (`landKind`) settles. Escape or a release off both lands nothing.
 */
export function dragKind({ start, kind, label, tree, onStart, onDrop }: { start: { clientX: number; clientY: number; pointerId: number }; kind: PaneKind; label: string; tree: Tree | null; onStart?: () => void; onDrop: (at: KindDrop) => void }) {
  const grid = document.querySelector<HTMLElement>('[data-eid="grid"]');
  if (!grid) return;
  const preview = grid.querySelector<HTMLElement>(":scope > .drop");
  let ghost: HTMLElement | null = null;
  let line: HTMLElement | null = null;
  let hit: KindDrop | null = null;
  const mine = {};

  const pinsAt = (ev: PointerEvent): KindDrop | null => {
    const dock = document.querySelector<HTMLElement>('[data-eid="dock"]');
    if (!dock || !inside(dock.getBoundingClientRect(), ev)) return null;
    const row = dock.getAttribute("aria-orientation") === "horizontal";
    const box = dock.getBoundingClientRect();
    const apps = [...dock.querySelectorAll<HTMLElement>('[data-eid="dock.pins"] .dock-app')]
      .filter((app) => app.dataset.kind !== kind)
      .map((app) => ({ kind: app.dataset.kind!, box: app.getBoundingClientRect() }));
    const start = (rect: DOMRect) => (row ? rect.left : rect.top);
    const size = (rect: DOMRect) => (row ? rect.width : rect.height);
    const before = pinPlace(apps.map((app) => ({ kind: app.kind, start: start(app.box), size: size(app.box) })), row ? ev.clientX : ev.clientY);
    const at = apps.find((app) => app.kind === before)?.box;
    const last = apps.at(-1)?.box;
    const along = at ? start(at) - 5 : last ? start(last) + size(last) + 3 : start(box) + 8;
    const length = (row ? box.height : box.width) - 12;
    line ??= Object.assign(document.body.appendChild(document.createElement("div")), { className: "pin-at" });
    Object.assign(line.style, row ? { left: `${along}px`, top: `${box.top + 6}px`, width: "2px", height: `${length}px` } : { left: `${box.left + 6}px`, top: `${along}px`, width: `${length}px`, height: "2px" });
    return { pin: before };
  };
  const canvasAt = (ev: PointerEvent): KindDrop | null => {
    const box = grid.getBoundingClientRect();
    if (!inside(box, ev)) return null;
    if (!tree) return { empty: true };
    const lines = box.height / LINES;
    const drop = dropAt(tree, { x: ((ev.clientX - box.left) / box.width) * LINES, y: (ev.clientY - box.top) / lines }, HEAD_PX / lines, -1);
    return drop && { drop };
  };
  const move = (ev: PointerEvent) => {
    if (!ghost) {
      if (Math.hypot(ev.clientX - start.clientX, ev.clientY - start.clientY) < SLOP) return;
      grid.setPointerCapture(start.pointerId);
      ghost = ghostOf(label);
      setKindDragging(true);
      onStart?.();
    }
    follow(ghost, ev);
    hit = pinsAt(ev);
    if (!hit) {
      line?.remove();
      line = null;
      hit = canvasAt(ev);
    }
    drawing = mine;
    if (preview) drawDrop(preview, hit && "drop" in hit ? { rect: hit.drop.rect, tab: hit.drop.zone === "tab" } : hit && "empty" in hit ? { rect: { x: 0, y: 0, w: LINES, h: LINES }, tab: false } : null);
  };
  const clear = () => {
    if (preview && drawing === mine) drawDrop(preview, null);
  };
  const end = () => {
    removeEventListener("pointermove", move);
    removeEventListener("pointerup", up);
    grid.removeEventListener("pointercancel", stop);
    grid.removeEventListener("lostpointercapture", stop);
    document.removeEventListener("keydown", escape, true);
    line?.remove();
    if (!ghost) return;
    ghost.remove();
    setKindDragging(false);
    swallowClick();
    if (grid.hasPointerCapture(start.pointerId)) grid.releasePointerCapture(start.pointerId);
  };
  const stop = () => {
    end();
    clear();
  };
  const up = () => {
    const at = ghost ? hit : null;
    end();
    landing = null;
    if (at) onDrop(at);
    if (landing) void (landing as Promise<unknown>).finally(clear);
    else clear();
  };
  const escape = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape") return;
    ev.stopPropagation();
    stop();
  };
  // Heard on the window: the press's own element holds the pointer until the slop, the grid after it.
  addEventListener("pointermove", move);
  addEventListener("pointerup", up);
  grid.addEventListener("pointercancel", stop);
  grid.addEventListener("lostpointercapture", stop);
  document.addEventListener("keydown", escape, true);
}

/** Lands a dragged kind: a pin, or `add_pane` at the zone (an empty canvas: the kernel's own place). */
export function landKind(deskId: string, kind: PaneKind, at: KindDrop): Promise<string | null> {
  if ("pin" in at) {
    pinBefore(kind, at.pin);
    return Promise.resolve(null);
  }
  const post = layoutAct(deskId, "empty" in at ? addPane(deskId, kind) : addPane(deskId, kind, at.drop.zone, at.drop.anchor));
  landing = post;
  return post;
}
