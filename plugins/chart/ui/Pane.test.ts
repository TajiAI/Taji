import { expect, test } from "bun:test";
import { dockPad } from "./Pane";
import type { Drawn } from "./PluginLayers";
import { DOCK_GAP } from "./PluginLayers";

const banded = (band: [number, number] | null) => ({ band }) as Drawn;

test("the dock pad is the docks' width and their gap; the time scale keeps the newest bar's slot clear of it", () => {
  expect(dockPad([banded([0, 125]), banded(null)], 800)).toBe(125 + DOCK_GAP);
  expect(dockPad([banded([0, 125]), banded([131, 125])], 800)).toBe(256 + DOCK_GAP);
});

test("without a dock layer shown there is no pad", () => {
  expect(dockPad([], 800)).toBe(0);
  expect(dockPad([banded(null)], 800)).toBe(0);
});
