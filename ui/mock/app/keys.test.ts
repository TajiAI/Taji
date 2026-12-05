import { expect, test } from "bun:test";
import { checkReadingOrder, formatRow } from "./keys";

test("formatRow escapes backslashes, tabs, and newlines as TSV columns", () => {
  expect(
    formatRow({
      scene: "frame",
      check: "reach",
      status: "FAIL",
      detail: "a\\b\tc\nd",
    }),
  ).toBe("frame\treach\tFAIL\ta\\\\b\\tc\\nd");
});

test("checkReadingOrder passes top-to-bottom, left-to-right within and across regions", () => {
  expect(
    checkReadingOrder([
      { eid: "side.desk.d1", region: "side", top: 4, left: 10 },
      { eid: "toolbar.side", region: "toolbar", top: 40, left: 4 },
      { eid: "toolbar.fullscreen", region: "toolbar", top: 42, left: 800 },
      { eid: "watchlist.lists", region: "center", top: 80, left: 940 },
      { eid: "watchlist.add", region: "center", top: 84, left: 1120 },
    ]),
  ).toEqual([]);
});

test("checkReadingOrder flags backward moves within a region and out-of-order regions", () => {
  expect(
    checkReadingOrder([
      { eid: "a", region: "center", top: 759, left: 882 },
      { eid: "b", region: "center", top: 186, left: 844 },
    ]),
  ).toEqual(["b (844,186) before a (882,759) in center"]);

  expect(
    checkReadingOrder([
      { eid: "x", region: "center", top: 80, left: 173 },
      { eid: "y", region: "center", top: 82, left: 197 },
      { eid: "z", region: "center", top: 83, left: 173 },
    ]),
  ).toEqual(["z (173,83) before y (197,82) in center"]);

  expect(
    checkReadingOrder([
      { eid: "c", region: "center", top: 80, left: 1230 },
      { eid: "t", region: "toolbar", top: 40, left: 100 },
    ]),
  ).toEqual(["t (toolbar) appeared after center"]);
});
