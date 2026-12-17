// Reordering a list by pointer or by a menu's rows. A press that moves past `SLOP` px lifts the item: a ghost follows the
// pointer, a 2px --accent line (`.reorder-line`) marks the slot the release would take, and the release posts the whole new
// order once. Escape, a lost capture or a release on the item's own place posts nothing. The menu's Move rows are the keyboard
// and single-pointer path to the same order. With `drop`, a pointer over one of its targets marks it `data-drop` instead of
// drawing a line, and the release there hands the item to it.
import { useState, type PointerEvent as ReactPointerEvent, type ReactNode, type RefObject } from "react";
import { act as post } from "@taji/plugin";
import type { DeskRow, LayoutRow } from "@taji/kit/shell/layout";

const SLOP = 4;

/** The slot (0 to the item count) a pointer at `pos` lands in: before the first item whose middle is past it. */
export const slotAt = (mids: number[], pos: number): number => {
  const at = mids.findIndex((mid) => pos < mid);
  return at < 0 ? mids.length : at;
};

/** `ids` with `moved` taken out and put in `slot` (a gap counted before it was taken out); `null` where that is its own place. */
export function placed<T>(ids: T[], moved: T, slot: number): T[] | null {
  const from = ids.indexOf(moved);
  if (from < 0 || slot === from || slot === from + 1) return null;
  const rest = ids.filter((id) => id !== moved);
  rest.splice(slot > from ? slot - 1 : slot, 0, moved);
  return rest;
}

/** `ids` with `moved` swapped a step along; `null` at the end it cannot pass. */
export function stepped<T>(ids: T[], moved: T, step: -1 | 1): T[] | null {
  const from = ids.indexOf(moved);
  const to = from + step;
  if (from < 0 || to < 0 || to >= ids.length) return null;
  const next = [...ids];
  [next[from], next[to]] = [next[to]!, next[from]!];
  return next;
}

/** The rows `ids` names, in its order, when it names each exactly once; else `rows` as they are. */
const inOrder = <T extends { id: string | number }>(rows: T[], ids: (string | number)[]): T[] => {
  const by = new Map(rows.map((row) => [row.id, row]));
  if (ids.length !== rows.length || !ids.every((id) => by.has(id))) return rows;
  const next = ids.map((id) => by.get(id)!);
  return next.every((row, at) => row === rows[at]) ? rows : next;
};

/** `desks/order`, the new order shown before the kernel answers. */
export const orderDesks = (ids: string[]) =>
  post("desks/order", { ids }, [{ key: "desks", field: [], apply: (prior) => (Array.isArray(prior) ? inOrder(prior as DeskRow[], ids) : prior) }]);

/** `layouts/order` on a desk, the same. */
export const orderLayouts = (deskId: string, ids: number[]) =>
  post(`desk/${deskId}/layouts/order`, { ids }, [
    { key: `desk/${deskId}/layouts`, field: [], apply: (prior) => (Array.isArray(prior) ? inOrder(prior as LayoutRow[], ids) : prior) },
  ]);

type Options<T> = {
  /** The container the items sit in and the line is drawn in (`position: relative`). */
  list: RefObject<HTMLElement | null>;
  axis: "x" | "y";
  /** The items, in order, as the container holds them. */
  items: string;
  /** Inside an item, the box whose middle the pointer is judged by (an expanded desk is judged by its head, not its whole height). */
  head?: string;
  ids: T[];
  /** The ghost's words for an item. */
  label: (id: T) => string;
  onOrder: (ids: T[], moved: T) => void;
  /** Elements outside the list an item can be dropped on (`targets` a selector), and what a drop on one does. */
  drop?: { targets: string; onDrop: (id: T, target: HTMLElement) => void };
};

/** A press handler per item and the line to draw in the container while one is lifted. */
export function useReorder<T>({ list, axis, items, head, ids, label, onOrder, drop }: Options<T>): { press: (id: T) => (event: ReactPointerEvent<HTMLElement>) => void; line: ReactNode } {
  const [at, setAt] = useState<number | null>(null);

  const press = (id: T) => (event: ReactPointerEvent<HTMLElement>) => {
    const box = list.current;
    if (event.button !== 0 || !event.isPrimary || !box || (ids.length < 2 && !drop)) return;
    const pressed = event.currentTarget;
    const start = { x: event.clientX, y: event.clientY, pointer: event.pointerId };
    const along = (x: number, y: number) => (axis === "x" ? x : y);
    let ghost: HTMLElement | null = null;
    let slot: number | null = null;
    let target: HTMLElement | null = null;

    const move = (ev: PointerEvent) => {
      if (!ghost) {
        if (Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < SLOP) return;
        pressed.setPointerCapture(start.pointer);
        ghost = document.body.appendChild(document.createElement("div"));
        ghost.className = "drop-ghost";
        ghost.textContent = label(id);
      }
      ghost.style.left = `${ev.clientX + 12}px`;
      ghost.style.top = `${ev.clientY + 12}px`;
      if (drop) {
        const over = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>(drop.targets) ?? null;
        if (over !== target) {
          target?.removeAttribute("data-drop");
          over?.setAttribute("data-drop", "");
          target = over;
        }
        if (target) {
          slot = null;
          return void setAt(null);
        }
      }
      const boxes = [...box.querySelectorAll<HTMLElement>(items)];
      const mids = boxes.map((one) => {
        const r = (head ? one.querySelector<HTMLElement>(head) : one)!.getBoundingClientRect();
        return axis === "x" ? r.left + r.width / 2 : r.top + r.height / 2;
      });
      slot = slotAt(mids, along(ev.clientX, ev.clientY));
      if (placed(ids, id, slot) === null) return void setAt(null);
      const edge = slot < boxes.length ? boxes[slot]!.getBoundingClientRect() : boxes[boxes.length - 1]!.getBoundingClientRect();
      const origin = box.getBoundingClientRect();
      setAt(axis === "x" ? (slot < boxes.length ? edge.left : edge.right) - origin.left + box.scrollLeft : (slot < boxes.length ? edge.top : edge.bottom) - origin.top + box.scrollTop);
    };
    const stop = () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("pointercancel", stop);
      pressed.removeEventListener("lostpointercapture", stop);
      removeEventListener("keydown", escape, true);
      setAt(null);
      target?.removeAttribute("data-drop");
      if (!ghost) return;
      ghost.remove();
      // The release's click lands on the item that was pressed: it is not a click.
      const swallow = (click: Event) => click.stopPropagation();
      addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => removeEventListener("click", swallow, true));
      if (pressed.hasPointerCapture(start.pointer)) pressed.releasePointerCapture(start.pointer);
    };
    const up = () => {
      const [onto, to] = [ghost && target, ghost && slot !== null ? placed(ids, id, slot) : null];
      stop();
      if (onto) drop!.onDrop(id, onto);
      else if (to) onOrder(to, id);
    };
    const escape = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      ev.stopPropagation();
      stop();
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("pointercancel", stop);
    pressed.addEventListener("lostpointercapture", stop);
    addEventListener("keydown", escape, true);
  };

  const line = at === null ? null : <i className="reorder-line" data-axis={axis} data-eid="reorder.line" style={axis === "x" ? { left: at } : { top: at }} aria-hidden="true" />;
  return { press, line };
}
