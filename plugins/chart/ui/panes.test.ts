import { expect, test } from "bun:test";
import { collapsible, COLLAPSED, layoutPanes, MIN_PANE, move, moveTo, paneOf, resize, resolve, SEPARATOR, toggleCollapse, toggleMaximize } from "./panes";
import type { StackPane } from "@taji/kit/chart/view";

const VOL = { id: "vol", pane: "overlay" };
const RSI = { id: "rsi", pane: "subplot" };
const SMA = { id: "sma", pane: "overlay" };

/** SPY's three panes: price over Volume over RSI. */
const three = (): StackPane[] => moveTo(resolve([], [VOL, RSI]), "vol", "above", 1);

test("the default stack is the price at 2 over each subplot indicator at 1, overlays on the price", () => {
  const stack = resolve([], [SMA, RSI]);
  expect(stack.map((one) => [one.main, one.indicators, one.share])).toEqual([
    [true, ["sma"], 2],
    [false, ["rsi"], 1],
  ]);
  expect(paneOf(stack, [SMA, RSI])).toEqual([0, 1]);
});

test("three panes lay out 2:1:1 with a 1px separator between, tiling the plot", () => {
  const bands = layoutPanes(three(), 594);
  expect(bands).toEqual([
    { top: 0, h: 296 },
    { top: 297, h: 148 },
    { top: 446, h: 148 },
  ]);
  expect(bands.at(-1)!.top + bands.at(-1)!.h).toBe(594);
  expect(SEPARATOR).toBe(1);
});

test("a separator drag clamps both panes at the minimum", () => {
  const stack = three();
  const up = layoutPanes(resize(stack, 1, -500, 594), 594);
  expect(up[1]!.h).toBe(MIN_PANE);
  expect(up[2]!.h).toBe(148 + 148 - MIN_PANE);
  const down = layoutPanes(resize(stack, 1, 500, 594), 594);
  expect(down[2]!.h).toBe(MIN_PANE);
  expect(down[0]!.h).toBe(296);
  const some = layoutPanes(resize(stack, 0, 40, 594), 594);
  expect([some[0]!.h, some[1]!.h, some[2]!.h]).toEqual([336, 108, 148]);
});

test("The pane heights: 2:1, the drag's floor, a new pane at 1 and a collapsed one", () => {
  // A 594 px plot.
  const two = resolve([], [RSI]);
  const h = (stack: StackPane[]) => layoutPanes(stack, 594).map((band) => band.h);
  expect(h(two)).toEqual([395, 198]);
  expect(h(resize(two, 0, 500, 594))).toEqual([563, 30]);
  expect(h(resize(two, 0, -500, 594))).toEqual([30, 563]);
  const dragged = resize(two, 0, 358 - 395, 594);
  expect(h(dragged)).toEqual([358, 235]);
  const three = resolve(dragged, [RSI, { id: "macd", pane: "subplot" }]);
  expect(h(three)).toEqual([268, 176, 148]);
  expect(h(toggleCollapse(three, 1))).toEqual([360, COLLAPSED, 199]);
});

test("move up and down reorder the stack, the price's pane too", () => {
  const stack = three();
  const up = move(stack, 2, -1);
  expect(up.map((one) => one.indicators[0] ?? "price")).toEqual(["price", "rsi", "vol"]);
  expect(move(up, 1, 1)).toEqual(stack);
  expect(move(stack, 1, -1).map((one) => one.main)).toEqual([false, true, false]);
  expect(move(stack, 0, -1)).toEqual(stack);
});

test("collapse and maximize restore exactly", () => {
  const stack = resize(three(), 0, 40, 594);
  const folded = toggleCollapse(stack, 2);
  expect(layoutPanes(folded, 594)[2]!.h).toBe(COLLAPSED);
  expect(toggleCollapse(folded, 2)).toEqual(stack);
  expect(layoutPanes(toggleCollapse(folded, 2), 594)).toEqual(layoutPanes(stack, 594));
  const max = toggleMaximize(stack, 1);
  expect(layoutPanes(max, 594).map((band) => band.h)).toEqual([0, 594, 0]);
  expect(toggleMaximize(max, 1)).toEqual(stack);
});

test("the price pane never collapses: it offers down and maximize only", () => {
  const stack = three();
  expect(stack.map((_, k) => collapsible(stack, k))).toEqual([false, true, true]);
});

test("undo restores a deleted pane in its place and height", () => {
  const stack = resize(three(), 1, 30, 594);
  const deleted = resolve(stack, [RSI]);
  expect(deleted.map((one) => one.indicators)).toEqual([[], ["rsi"]]);
  const undone = resolve(stack, [VOL, RSI]);
  expect(undone).toEqual(stack);
  expect(layoutPanes(undone, 594)).toEqual(layoutPanes(stack, 594));
});

test("Move to puts an indicator in a new pane above or below, or an existing one, and drops the pane it empties", () => {
  const stack = three();
  expect(moveTo(stack, "rsi", "into", 1).map((one) => one.indicators)).toEqual([[], ["vol", "rsi"]]);
  expect(moveTo(stack, "vol", "into", 0).map((one) => one.indicators)).toEqual([["vol"], ["rsi"]]);
  expect(moveTo(stack, "rsi", "above", 0).map((one) => one.indicators[0] ?? "price")).toEqual(["rsi", "price", "vol"]);
});
