import { expect, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { MAX_EDGE } from "../shell/capture";
import { answer, type Drawn } from "./answer";

const node: LayoutNode = {
  layout: {
    kind: "tree",
    value: { root: { stack: { panes: [1, 2], active: 2 } }, focused: 2 },
  },
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: true, interval: true, crosshair: true },
  panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "watchlist" }],
};
const layout = async () => ({ deskId: "d", node });

function rig() {
  const draws: (number | null)[] = [];
  const shots: unknown[][] = [];
  const draw = async (pane: Drawn | null) => void draws.push(pane?.paneId ?? null);
  const shot = async (...args: unknown[]) => (shots.push(args), "UE5H");
  return { draws, shots, draw, shot };
}

test("a named pane, else the focused one, is drawn alone, shot whole, then cleared", async () => {
  const { draws, shots, draw, shot } = rig();
  expect(await answer({ id: "a", of: "pane", pane: "1", as: "png" }, layout, draw, shot)).toEqual({ id: "a", png: "UE5H" });
  expect(await answer({ id: "b", of: "pane", pane: null, as: "png" }, layout, draw, shot)).toEqual({ id: "b", png: "UE5H" });
  expect(draws).toEqual([1, null, 2, null]);
  expect(shots).toEqual([
    [null, { maxEdge: MAX_EDGE }],
    [null, { maxEdge: MAX_EDGE }],
  ]);
});

test("with the window closed nothing is on screen: of=window, or no shot to take, is no_window", async () => {
  const { draws, draw, shot } = rig();
  expect(await answer({ id: "c", of: "window", pane: null, as: "png" }, layout, draw, shot)).toEqual({ id: "c", error: "no_window" });
  expect(await answer({ id: "d", of: "pane", pane: "1", as: "png" }, layout, draw, undefined)).toEqual({ id: "d", error: "no_window" });
  expect(draws).toEqual([]);
});

test("a pane the active desk does not hold, or no active desk, is no_pane and nothing is drawn", async () => {
  const { draws, draw, shot } = rig();
  expect(await answer({ id: "e", of: "pane", pane: "9", as: "png" }, layout, draw, shot)).toEqual({ id: "e", error: "no_pane" });
  expect(await answer({ id: "f", of: "pane", pane: null, as: "png" }, async () => null, draw, shot)).toEqual({ id: "f", error: "no_pane" });
  expect(draws).toEqual([]);
});

test("an as=text ask is no_window: the page has no framed pane to read, and nothing is drawn", async () => {
  const { draws, draw, shot } = rig();
  expect(await answer({ id: "g", of: "pane", pane: "1", as: "text" }, layout, draw, shot)).toEqual({ id: "g", error: "no_window" });
  expect(draws).toEqual([]);
});
