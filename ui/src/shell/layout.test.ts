import { queryClient, type Post } from "@taji/plugin/window";
import { expect, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import { withPending } from "@taji/plugin/test";
import {
  addPane,
  chartStepOf,
  clampAt,
  closePane,
  closePaneAct,
  dropAt,
  focusPane,
  focusedChartOf,
  focusedPaneOf,
  chartEdge,
  footPane,
  LINES,
  followedChartOf,
  groupChartOf,
  neighbour,
  presetOf,
  rects,
  setLink,
  setSync,
  setSyncAct,
  shownKind,
  take,
  zoneAt,
} from "./layout";
import type { Dir, Link, LayoutNode, Node, PaneKind, Tree } from "@taji/kit/shell/layout";

const stack = (panes: number[], active = panes[0]!): Node => ({ stack: { panes, active } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
const tree = (root: Node, focused: number): LayoutNode["layout"] => ({ kind: "tree", value: { root, focused } });

const quadRoot = (): Node =>
  split(10, "col", 12, split(11, "row", 12, stack([1]), stack([2])), split(12, "row", 12, stack([3]), stack([4])));

test("rects computes pane and split rectangles in 24x24 canvas lines, sharing stack rects across tabs", () => {
  const t: Tree = {
    root: split(10, "row", 16, stack([1, 5], 1), split(11, "col", 12, stack([2]), stack([3]))),
    focused: 1,
  };
  const { panes, splits } = rects(t);
  expect(splits.get(10)).toEqual({ x: 0, y: 0, w: 24, h: 24 });
  expect(splits.get(11)).toEqual({ x: 16, y: 0, w: 8, h: 24 });
  expect(panes.get(1)).toEqual({ x: 0, y: 0, w: 16, h: 24 });
  expect(panes.get(5)).toEqual({ x: 0, y: 0, w: 16, h: 24 });
  expect(panes.get(2)).toEqual({ x: 16, y: 0, w: 8, h: 12 });
  expect(panes.get(3)).toEqual({ x: 16, y: 12, w: 8, h: 12 });
});

test("zoneAt returns tab over the head's lines, left/right in outer thirds, else above/below by half", () => {
  const r = { x: 6, y: 4, w: 12, h: 10 };
  expect(zoneAt(r, { x: 7, y: 4.5 }, 1)).toBe("tab");
  expect(zoneAt(r, { x: 17, y: 4.9 }, 1)).toBe("tab");
  expect(zoneAt(r, { x: 7, y: 5.2 }, 1)).toBe("left");
  expect(zoneAt(r, { x: 7, y: 5.2 }, 1.4)).toBe("tab");
  expect(zoneAt(r, { x: 8, y: 8 }, 1)).toBe("left");
  expect(zoneAt(r, { x: 15, y: 8 }, 1)).toBe("right");
  expect(zoneAt(r, { x: 12, y: 6 }, 1)).toBe("above");
  expect(zoneAt(r, { x: 12, y: 11 }, 1)).toBe("below");
});

test("take removes a lone stack so its sibling takes the split's rectangle, or removes one tab from a stack of two", () => {
  const twoCol: Tree = { root: split(10, "row", 12, stack([1]), stack([2])), focused: 1 };
  const afterA = take(twoCol, 1)!;
  expect(afterA).toEqual({ root: stack([2]), focused: 2 });
  expect(rects(afterA).panes.get(2)).toEqual({ x: 0, y: 0, w: 24, h: 24 });

  // Sibling is a split: lines inside it stay unchanged while it takes the parent's whole rectangle.
  const nested: Tree = {
    root: split(10, "row", 12, stack([1]), split(11, "col", 8, stack([2]), stack([3]))),
    focused: 2,
  };
  const afterNested = take(nested, 1)!;
  expect(afterNested).toEqual({ root: split(11, "col", 8, stack([2]), stack([3])), focused: 2 });
  expect(rects(afterNested).panes.get(2)).toEqual({ x: 0, y: 0, w: 24, h: 8 });
  expect(rects(afterNested).panes.get(3)).toEqual({ x: 0, y: 8, w: 24, h: 16 });

  // Tab leaving a stack of two.
  const tabbed: Tree = { root: split(10, "row", 12, stack([1]), stack([2, 3], 2)), focused: 2 };
  expect(take(tabbed, 2)).toEqual({ root: split(10, "row", 12, stack([1]), stack([3], 3)), focused: 3 });
  expect(take(tabbed, 3)).toEqual({ root: split(10, "row", 12, stack([1]), stack([2], 2)), focused: 2 });

  // Last pane leaves null.
  expect(take({ root: stack([1]), focused: 1 }, 1)).toBeNull();
});

test("dropAt computes the preview rectangle after take and returns null when the split has under 6 lines", () => {
  // Case a: A|B (0-12, 12-24). Drag A onto B's right third -> A leaves, B fills 0-24, split puts A at 12-24 (not 18-24).
  const twoCol: Tree = { root: split(10, "row", 12, stack([1]), stack([2])), focused: 1 };
  expect(dropAt(twoCol, { x: 22, y: 12 }, 1, 1)).toEqual({
    anchor: 2,
    zone: "right",
    rect: { x: 12, y: 0, w: 12, h: 24 },
  });

  // Case b: target stack under 6 lines wide -> null for left/right, allowed for tab and above/below.
  const narrow: Tree = {
    root: split(10, "row", 19, split(11, "col", 12, stack([1]), stack([2])), stack([3])),
    focused: 1,
  };
  expect(dropAt(narrow, { x: 23, y: 12 }, 1, 1)).toBeNull();
  expect(dropAt(narrow, { x: 19.5, y: 12 }, 1, 1)).toBeNull();
  expect(dropAt(narrow, { x: 21, y: 0.5 }, 1, 1)).toEqual({
    anchor: 3,
    zone: "tab",
    rect: { x: 19, y: 0, w: 5, h: 24 },
  });

  // Exact floor (6 lines) splits 3+3; odd extent (7 lines) splits by start + floor(extent / 2) -> 3+4.
  const odd: Tree = {
    root: split(10, "row", 17, split(11, "col", 12, stack([1]), stack([2])), stack([3])),
    focused: 1,
  };
  expect(dropAt(odd, { x: 23, y: 12 }, 1, 1)).toEqual({
    anchor: 3,
    zone: "right",
    rect: { x: 20, y: 0, w: 4, h: 24 },
  });
});

test("dropAt: the stack under the point and its active pane, none off the canvas, over a lone pane's own stack or a stack's own head", () => {
  const t: Tree = { root: split(10, "row", 12, stack([1]), stack([2, 3], 3)), focused: 1 };
  expect(dropAt(t, { x: 6, y: 11 }, 1, 2)).toEqual({ anchor: 1, zone: "above", rect: { x: 0, y: 0, w: 12, h: 12 } });
  expect(dropAt(t, { x: 6, y: 0.5 }, 1, 2)).toEqual({ anchor: 1, zone: "tab", rect: { x: 0, y: 0, w: 12, h: 24 } });
  expect(dropAt(t, { x: 30, y: 12 }, 1, 2)).toBeNull();
  expect(dropAt(t, { x: 6, y: 12 }, 1, 1)).toBeNull();
  expect(dropAt(t, { x: 13, y: 0.5 }, 1, 2)).toBeNull();
  expect(dropAt(t, { x: 23, y: 12 }, 1, 2)).toEqual({ anchor: 3, zone: "right", rect: { x: 18, y: 0, w: 6, h: 24 } });
});

test("neighbour finds the bordering pane with largest overlap, or null", () => {
  // Left pane 1 (0..12, 0..24) borders 2 (12..24, 0..8) and 3 (12..24, 8..24); 3 has more overlap (16 > 8).
  const t: Tree = {
    root: split(10, "row", 12, stack([1]), split(11, "col", 8, stack([2]), stack([3, 4], 4))),
    focused: 1,
  };
  expect(neighbour(t, 1, "right")).toBe(4);
  expect(neighbour(t, 1, "left")).toBeNull();
  expect(neighbour(t, 2, "down")).toBe(4);
  expect(neighbour(t, 4, "up")).toBe(2);
  expect(neighbour(t, 4, "left")).toBe(1);
});

test("clampAt mirrors kernel bounds with MIN=3 and rounds to integer canvas lines", () => {
  // Split 10 (row at 12) has split 11 (row at 6) in `a` and split 12 (row at 18) in `b`.
  // Bounds for 10: [6 + 3, 18 - 3] = [9, 15].
  // Bounds for 11: [0 + 3, 12 - 3] = [3, 9].
  const t: Tree = {
    root: split(10, "row", 12, split(11, "row", 6, stack([1]), stack([2])), split(12, "row", 18, stack([3]), stack([4]))),
    focused: 1,
  };
  expect(clampAt(t, 10, 4)).toBe(9);
  expect(clampAt(t, 10, 20)).toBe(15);
  expect(clampAt(t, 10, 11.6)).toBe(12);
  expect(clampAt(t, 11, 1)).toBe(3);
  expect(clampAt(t, 11, 11)).toBe(9);
});

test("presetOf names a preset by its tree shape, a dragged sash included, and null for custom or stacked trees", () => {
  expect(presetOf(tree(stack([1]), 1))).toBe("single");
  expect(presetOf(tree(split(10, "row", 12, stack([1]), stack([2])), 1))).toBe("two_col");
  expect(presetOf(tree(split(10, "col", 12, stack([1]), stack([2])), 1))).toBe("two_row");
  expect(presetOf(tree(split(10, "row", 8, stack([1]), split(11, "row", 16, stack([2]), stack([3]))), 1))).toBe("three_col");
  expect(presetOf(tree(split(10, "row", 16, stack([1]), split(11, "col", 12, stack([2]), stack([3]))), 1))).toBe("left_major_right_stacked");
  expect(presetOf(tree(quadRoot(), 1))).toBe("quad_grid");
  expect(presetOf(tree(split(10, "row", 10, stack([1]), stack([2])), 1))).toBe("two_col");
  expect(presetOf(tree(stack([1, 2]), 1))).toBeNull();
  expect(presetOf({ kind: "empty" })).toBeNull();
});

test("focusedPaneOf returns tree.focused, or null when empty", () => {
  expect(focusedPaneOf(tree(quadRoot(), 3))).toBe(3);
  expect(focusedPaneOf({ kind: "empty" })).toBeNull();
});

test("focusedChartOf returns focused pane when chart, else chart_pane_id", () => {
  const node = (second: "chart" | "ladder"): LayoutNode => ({
    layout: tree(split(10, "row", 12, stack([1]), stack([2])), 2),
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    panes: [
      { paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m" },
      { paneId: 2, kind: second },
    ],
  });
  expect(focusedChartOf(node("chart"))).toBe(2);
  expect(focusedChartOf(node("ladder"))).toBe(1);
});

const grouped = (root: Node, kinds: [PaneKind, Link?][], focused: number, popup: number | null = null): LayoutNode => ({
  layout: tree(root, focused),
  popup,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: kinds.map(([kind, link], n) => ({ paneId: n + 1, kind, ...(link && { link }) })),
});

test("groupChartOf is the pane's group's first chart in Tree::panes order, the popup's last; null with no group or no chart in it", () => {
  const row = split(10, "row", 12, stack([1]), split(11, "row", 18, stack([2]), stack([3])));
  const node = grouped(row, [["chart", "leaf"], ["chart", "rhomb"], ["ladder", "rhomb"]], 3);
  expect(groupChartOf(node, 3)).toBe(2);
  expect(groupChartOf(grouped(row, [["chart", "rhomb"], ["chart", "rhomb"], ["ladder", "rhomb"]], 3), 3)).toBe(1);
  expect(groupChartOf(grouped(row, [["chart"], ["chart"], ["ladder"]], 3), 3)).toBeNull();
  expect(groupChartOf(grouped(row, [["chart", "leaf"], ["chart", "leaf"], ["ladder", "drop"]], 3), 3)).toBeNull();
  const withPopup = grouped(stack([1, 2]), [["chart", "drop"], ["ladder", "drop"], ["chart", "drop"]], 1, 3);
  expect(groupChartOf(withPopup, 2)).toBe(1);
  expect(groupChartOf(grouped(stack([1]), [["ladder", "drop"], ["chart"], ["chart", "drop"]], 1, 3), 1)).toBe(3);
});

test("followedChartOf is the group's chart, else the focused chart as an unlinked pane's", () => {
  const row = split(10, "row", 12, stack([1]), split(11, "row", 18, stack([2]), stack([3])));
  const linked = grouped(row, [["chart", "rhomb"], ["chart", "leaf"], ["ladder", "leaf"]], 1);
  expect(followedChartOf(linked, 3)).toBe(2);
  // A chart follows none: its own group's first chart is not what the window watches.
  const second = grouped(row, [["chart", "rhomb"], ["chart", "rhomb"], ["ladder", "rhomb"]], 2);
  expect(followedChartOf(second, 2)).toBe(2);
  expect(followedChartOf(second, 3)).toBe(1);
  const idle = grouped(row, [["chart"], ["chart"], ["ladder", "drop"]], 2);
  expect(followedChartOf(idle, 3)).toBe(2);
  expect(followedChartOf(grouped(row, [["chart"], ["chart"], ["ladder"]], 1), 3)).toBe(1);
});

test("setLink posts the pane's group, null leaving it", () => {
  expect(setLink("d", 4, "leaf")).toEqual({ path: "desk/d/layout/set_link", body: { pane_id: 4, link: "leaf" } });
  expect(setLink("d", 4, null)).toEqual({ path: "desk/d/layout/set_link", body: { pane_id: 4, link: null } });
});

const charts = (root: Node, focused: number, ladder: number[] = []): LayoutNode => {
  const ids = [1, 2, 3];
  return {
    layout: tree(root, focused),
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    panes: ids.map((paneId) => (ladder.includes(paneId) ? { paneId, kind: "ladder" as const } : { paneId, kind: "chart" as const, symbol: "AAPL", timeframe: "5m" })),
  };
};

test("F6 steps charts in Tree::panes order, wrapping and skipping non-charts", () => {
  const three = split(10, "row", 8, stack([1]), split(11, "row", 16, stack([2]), stack([3])));
  const two = split(10, "row", 12, stack([1]), stack([2]));
  expect(chartStepOf(charts(three, 1), 1, true)).toBe(2);
  expect(chartStepOf(charts(three, 3), 1, true)).toBe(1);
  expect(chartStepOf(charts(three, 1), -1, true)).toBe(3);
  expect(chartStepOf(charts(three, 1, [2]), 1, true)).toBe(3);
  expect(chartStepOf(charts(two, 1, [2]), 1, true)).toBeNull();
  expect(chartStepOf(charts(three, 2), 1, false)).toBe(1);
  expect(chartStepOf(charts(three, 2), -1, false)).toBe(3);
  expect(chartStepOf(charts(two, 2, [1]), 1, false)).toBe(2);
  expect(chartStepOf(charts(two, 1, [2]), -1, false)).toBe(1);
});

test("focusPane focuses and activates the stack tab optimistically, restoring on refusal", async () => {
  const real = globalThis.fetch;
  const answers: ((status: number) => void)[] = [];
  globalThis.fetch = (() => new Promise<Response>((done) => answers.push((status) => done(Response.json(status === 200 ? {} : { error: "refused" }, { status }))))) as unknown as typeof fetch;
  const focused = () => focusedPaneOf((queryClient.getQueryData(["read", "desk/d/layout"]) as LayoutNode).layout);
  try {
    for (const status of [200, 409]) {
      queryClient.setQueryData(["read", "desk/d/layout"], {
        layout: tree(split(10, "row", 12, stack([1]), stack([2, 4], 2)), 1),
        popup: null,
        chart_pane_id: 1,
        sync: {},
        panes: [],
      });
      const post = focusPane("d", 4);
      expect(focused()).toBe(4);
      await until(() => answers.length > 0);
      answers.pop()!(status);
      await post;
      expect(focused()).toBe(status === 200 ? 4 : 1);
    }
  } finally {
    globalThis.fetch = real;
    queryClient.clear();
  }
});

const node = (layout: LayoutNode["layout"], kind: "chart" | "ladder" = "chart"): LayoutNode => ({
  layout,
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: [1, 2, 3, 4].map((paneId) => ({ paneId, kind: paneId === 1 ? ("chart" as const) : kind })),
});
const cached = () => queryClient.getQueryData(["read", "desk/d/layout"]) as LayoutNode;

test("setSyncAct flips the toggle optimistically and restores on refusal", async () => {
  await withPending(async (answer) => {
    for (const status of [200, 409]) {
      queryClient.setQueryData(["read", "desk/d/layout"], node(tree(split(10, "row", 12, stack([1]), stack([2])), 1)));
      const post = setSyncAct("d", { symbol: true });
      expect(cached().sync.symbol).toBe(true);
      await answer(status);
      await post;
      expect(cached().sync.symbol).toBe(status === 200);
    }
  });
});

test("closePaneAct collapses splits and updates stack active/focus optimistically, restoring on refusal", async () => {
  await withPending(async (answer) => {
    for (const status of [200, 409]) {
      queryClient.setQueryData(["read", "desk/d/layout"], node(tree(quadRoot(), 4)));
      const post = closePaneAct("d", 4);
      const now = cached();
      expect(now.panes.map((pane) => pane.paneId)).toEqual([1, 2, 3]);
      expect(focusedPaneOf(now.layout)).toBe(3);
      await answer(status);
      await post;
      expect(cached().panes).toHaveLength(status === 200 ? 3 : 4);
      if (status === 409) expect(focusedPaneOf(cached().layout)).toBe(4);
    }
  });
});

test("closePaneAct leaves layout empty when the last pane closes", async () => {
  await withPending(async (answer) => {
    queryClient.setQueryData(["read", "desk/d/layout"], node(tree(stack([1]), 1)));
    const post = closePaneAct("d", 1);
    expect(cached().layout).toEqual({ kind: "empty" });
    await answer(200);
    await post;
  });
});

const DESK = "01994f5c-8f00-7000-8000-00000000cafe";
const layoutPost = (verb: string, body: unknown): Post => ({ path: `desk/${DESK}/layout/${verb}`, body });

test("the layout acts post the layout verbs' bodies", () => {
  expect(setSync(DESK, { crosshair: false })).toEqual(layoutPost("set_sync", { crosshair: false }));
  expect(addPane(DESK, "ladder")).toEqual(layoutPost("add_pane", { kind: "ladder" }));
  expect(closePane(DESK, 2)).toEqual(layoutPost("close_pane", { pane_id: 2 }));
  expect(setSync(DESK, { time: true, date_range: false })).toEqual(layoutPost("set_sync", { time: true, date_range: false }));
});

test("shownKind mirrors Canvas: popup or active tab when not maximized on another pane", () => {
  const layout = (root: Node, focused: number, panes: { paneId: number; kind: LayoutNode["panes"][number]["kind"] }[], popup: number | null = null): LayoutNode => ({
    popup,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    layout: { kind: "tree", value: { root, focused } },
    panes,
  });
  expect(shownKind(undefined, "ticket", false)).toBe(false);
  // Active tab in split beside chart.
  const beside = layout(split(10, "row", 16, stack([1]), stack([2])), 1, [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "ticket" }]);
  expect(shownKind(beside, "ticket", false)).toBe(true);
  // Maximized on chart hides the beside ticket; maximized on the ticket keeps it shown.
  expect(shownKind(beside, "ticket", true)).toBe(false);
  expect(shownKind({ ...beside, layout: { kind: "tree", value: { root: (beside.layout as { kind: "tree"; value: Tree }).value.root, focused: 2 } } }, "ticket", true)).toBe(true);
  // Tabbed behind watchlist is not shown.
  const tabbed = layout(split(10, "row", 16, stack([1]), stack([2, 3], 2)), 1, [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "watchlist" }, { paneId: 3, kind: "ticket" }]);
  expect(shownKind(tabbed, "ticket", false)).toBe(false);
  // Popup is shown even while tree is maximized on another pane.
  const pop = layout(stack([1]), 1, [{ paneId: 1, kind: "chart" }, { paneId: 4, kind: "ticket" }], 4);
  expect(shownKind(pop, "ticket", true)).toBe(true);
});

test("the orb's foot is a bottom chart's, whose bar has room, else the bottom pane's under it", () => {
  const tile = (paneId: number, chart: boolean, x: number, w: number, y = 0, h = 24) => ({ paneId, chart, rect: { x, y, w, h } });
  expect(footPane([tile(1, true, 0, 12), tile(2, false, 12, 12)], false)).toBe(1);
  expect(footPane([tile(1, true, 0, 6), tile(2, false, 6, 12), tile(3, true, 18, 6), tile(4, true, 6, 12, 0, 12)], false)).toBe(1);
  expect(footPane([tile(1, true, 0, 12, 0, 12), tile(2, false, 0, 12, 12, 12), tile(3, false, 12, 12)], false)).toBe(3);
  expect(footPane([tile(1, true, 0, 12), tile(2, false, 12, 12)], true)).toBe(2);
  expect(footPane([], false)).toBeNull();
});

test("an answer opens against the largest chart drawn, the rightmost of equals, else the canvas's right edge", () => {
  const tile = (paneId: number, chart: boolean, x: number, w: number, y = 0, h = 24) => ({ paneId, chart, rect: { x, y, w, h } });
  // A new desk: the chart, the positions under it, the watchlist at its right.
  expect(chartEdge([tile(1, true, 0, 19, 0, 14), tile(2, false, 0, 19, 14, 10), tile(3, false, 19, 5)])).toBe(19);
  expect(chartEdge([tile(1, true, 0, 12), tile(2, true, 12, 12)])).toBe(24);
  expect(chartEdge([tile(1, true, 0, 18), tile(2, true, 18, 6)])).toBe(18);
  expect(chartEdge([tile(3, false, 0, 12)])).toBe(LINES);
});
