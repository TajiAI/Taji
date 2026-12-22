import { expect, test } from "bun:test";
import type { LayoutNode, Node } from "@taji/kit/shell/layout";
import { drawnAgentOf, firstLeft, floatAt } from "./place";

const stack = (panes: number[], active = panes[0]!): Node => ({ stack: { panes, active } });
const node = (root: Node | null, kinds: Record<number, string>, popup: number | null = null): LayoutNode =>
  ({
    layout: root ? { kind: "tree", value: { root, focused: 1 } } : { kind: "empty" },
    panes: Object.entries(kinds).map(([id, kind]) => ({ paneId: Number(id), kind })),
    popup,
  }) as unknown as LayoutNode;

test("the drawn agent pane is the first in the tree's stacks, in tree order, before the popup", () => {
  const root: Node = { split: { id: 10, dir: "row", at: 12, a: stack([1, 4], 1), b: { split: { id: 11, dir: "col", at: 12, a: stack([2]), b: stack([3]) } } } };
  expect(drawnAgentOf(node(root, { 1: "chart", 2: "agent", 3: "agent", 4: "watchlist", 5: "agent" }, 5))).toBe(2);
  // An inactive tab still holds it: the pane is in the layout, only not shown.
  expect(drawnAgentOf(node(root, { 1: "chart", 2: "chart", 3: "agent", 4: "agent" }))).toBe(4);
  expect(drawnAgentOf(node(root, { 1: "chart", 2: "chart", 3: "chart", 4: "chart", 5: "agent" }, 5))).toBe(5);
  expect(drawnAgentOf(node(root, { 1: "chart", 2: "chart", 3: "chart", 4: "chart", 5: "watchlist" }, 5))).toBeNull();
  expect(drawnAgentOf(node(null, { 7: "agent" }, 7))).toBe(7);
});

test("the float opens at its first place, then its kept one, either held to the window and never past its top left", () => {
  const size = { w: 420, h: 560 };
  const view = { w: 1280, h: 832 };
  expect(floatAt(null, { x: 840, y: 60 }, size, view)).toEqual({ x: 840, y: 60 });
  expect(floatAt({ x: 100, y: 120 }, { x: 840, y: 60 }, size, view)).toEqual({ x: 100, y: 120 });
  // Kept on a wider window: pulled back in, the kept place untouched.
  expect(floatAt({ x: 1500, y: 700 }, { x: 840, y: 60 }, size, view)).toEqual({ x: 860, y: 272 });
  expect(floatAt({ x: -40, y: -10 }, { x: 840, y: 60 }, size, view)).toEqual({ x: 0, y: 0 });
  // A window smaller than the float keeps its top left in.
  expect(floatAt({ x: 300, y: 300 }, { x: 0, y: 0 }, size, { w: 400, h: 500 })).toEqual({ x: 0, y: 0 });
  for (const kept of ["", { x: 1 }, { x: "1", y: 2 }, 3]) expect(floatAt(kept, { x: 840, y: 60 }, size, view)).toEqual({ x: 840, y: 60 });
});

test("the first float stands on the chart card's centre, and beside an answer it would cover, as far as the card leaves room", () => {
  const card = { left: 252, centre: 831, gap: 6 };
  expect(firstLeft(card, 420, null)).toBe(621);
  // An answer clear of it moves nothing.
  expect(firstLeft(card, 420, 1100)).toBe(621);
  // Midway between the card's left and the answer.
  expect(firstLeft(card, 420, 918)).toBe(375);
  // No room for both: against the card's left, over as little of the answer as can be.
  expect(firstLeft(card, 420, 600)).toBe(258);
});
