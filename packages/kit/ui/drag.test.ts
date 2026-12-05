import { expect, test } from "bun:test";
import { grabbed, within } from "./drag";

const VIEW = { width: 1000, height: 800 };
// A 400x48 head at (300, 100) with the panel undragged.
const HEAD = { left: 300, top: 100, right: 700, bottom: 148 };

test("a drag inside the window moves 1:1", () => {
  expect(within({ x: 50, y: -40 }, { x: 0, y: 0 }, HEAD, VIEW)).toEqual({ x: 50, y: -40 });
});

test("the head stays in the window on every edge", () => {
  const from = { x: 0, y: 0 };
  expect(within({ x: -900, y: -900 }, from, HEAD, VIEW)).toEqual({ x: -300, y: -100 });
  expect(within({ x: 900, y: 900 }, from, HEAD, VIEW)).toEqual({ x: 300, y: 652 });
});

test("the clamp is measured from where the drag began", () => {
  // Already dragged by (100, 50): the head's rect is taken at that offset.
  const from = { x: 100, y: 50 };
  const box = { left: 400, top: 150, right: 800, bottom: 198 };
  expect(within({ x: -900, y: -900 }, from, box, VIEW)).toEqual({ x: -300, y: -100 });
  expect(within({ x: 900, y: 900 }, from, box, VIEW)).toEqual({ x: 300, y: 652 });
});

test("a head wider than the window keeps its left edge in", () => {
  const wide = { left: 0, top: 0, right: 1200, bottom: 48 };
  expect(within({ x: 200, y: 0 }, { x: 0, y: 0 }, wide, VIEW).x).toBe(0);
  expect(within({ x: -200, y: 0 }, { x: 0, y: 0 }, wide, VIEW).x).toBe(0);
});

type Node = { parent: Node | null; closest(selector: string): Node | null; contains(other: Node | null): boolean };
/** An element whose `closest` answers from the selectors it matches, up a chain of parents. */
function node(matches: string[], parent: Node | null = null): Node {
  const self: Node = {
    parent,
    closest: (selector) => (matches.some((one) => selector.split(",").some((part) => part.trim() === one)) ? self : (parent?.closest(selector) ?? null)),
    contains(other) {
      for (let at = other; at; at = at.parent) if (at === self) return true;
      return false;
    },
  };
  return self;
}
const pick = (target: Node) => grabbed(target as unknown as Element) as unknown;

test("a press on the head, or on words in it, drags", () => {
  const head = node(["[data-drag]"]);
  const title = node(["h2"], head);
  expect(pick(head)).toBe(head);
  expect(pick(title)).toBe(head);
});

test("a press on a control in the head does not drag", () => {
  const head = node(["[data-drag]"]);
  const close = node(["button"], head);
  const icon = node(["svg"], close);
  const field = node(["input"], head);
  expect(pick(close)).toBeNull();
  expect(pick(icon)).toBeNull();
  expect(pick(field)).toBeNull();
});

test("a press off the head does not drag", () => {
  expect(pick(node(["p"]))).toBeNull();
});
