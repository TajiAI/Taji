import { expect, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { focusOf } from "./Window";

const layout: LayoutNode = {
  layout: {
    kind: "tree",
    value: { root: { stack: { panes: [3], active: 3 } }, focused: 3 },
  },
  popup: null,
  chart_pane_id: 3,
  sync: { symbol: true, interval: true, crosshair: true },
  panes: [{ paneId: 3, kind: "chart", symbol: "SPY", timeframe: "1d" }],
};

// The agent's session lives on the active desk even before the main window shows it: agent/start refuses no desk.
test("focusOf keeps the active desk but no chart while the main window shows no desk", () => {
  expect(focusOf({ id: "main" }, layout, false)).toEqual({ deskId: "main", chart: null });
});

test("focusOf returns the active desk and its focused chart while the main window shows a desk", () => {
  expect(focusOf({ id: "main" }, layout, true)).toEqual({ deskId: "main", chart: "desk/main/chart/3" });
});
