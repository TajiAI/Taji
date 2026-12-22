import { expect, test } from "bun:test";
import { type Box, type NotePlace, noteAt, overlap, route, stackBeside } from "./route";

/** The y of every point along `d` (one cubic), sampled. */
const ys = (d: string) => {
  const [p0, p1, p2, p3] = d.match(/-?[\d.]+/g)!.map(Number).filter((_, i) => i % 2);
  return Array.from({ length: 101 }, (_, i) => i / 100).map((t) => (1 - t) ** 3 * p0! + 3 * (1 - t) ** 2 * t * p1! + 3 * (1 - t) * t ** 2 * p2! + t ** 3 * p3!);
};

// Chapter 6's approve card and the call wall's tag as measured on site-trade-alert, and a ring just above the start's row.
test.each([
  [[779, 126, 106, 26], 126],
  [[960, 560, 60, 150], 560],
])("a connector to a ring above its start stays between its ends: ring %p", (ring, top) => {
  const row = 735.25;
  const { start, d } = route(row, [510, 618, 420, 222], ring as [number, number, number, number], []);
  expect(start).toEqual([930, row]);
  for (const y of ys(d)) expect(y >= top - 0.01 && y <= row + 0.01).toBe(true);
});

const CANVAS: Box = [0, 0, 1440, 900];
test.each([
  ["a pane: over its top edge, start-aligned", [800, 500, 600, 300], false, [], { left: 816, top: 418, edge: "bottom", caret: 24 }],
  ["a pane: over-end when over-start is taken", [800, 500, 600, 300], false, [[816, 418, 100, 70]], { left: 1084, top: 418, edge: "bottom", caret: 16 }],
  ["a pane at the top: under-start", [800, 10, 600, 300], false, [], { left: 816, top: 322, edge: "top", caret: 24 }],
  ["a level: under its line, left of its tag", [840, 80, 104, 26], true, [], { left: 528, top: 105, edge: "top", caret: 272 }],
  ["a level at the bottom: over, as under clamps onto the line", [840, 860, 104, 26], true, [], { left: 528, top: 791, edge: "bottom", caret: 272 }],
] as [string, Box, boolean, Box[], NotePlace][])("noteAt, %s", (_, ring, level, obstacles, place) => {
  expect(noteAt([300, 70], ring, level, CANVAS, obstacles)).toEqual(place);
});

test("overlap is the area two boxes share", () => {
  expect(overlap([0, 0, 20, 20], [10, 15, 30, 30])).toBe(50);
});

// The film's alert toast and the agent's proposal card as measured on site-trade-choice at 1440x900, and the canvas;
// a rejection over the ladder's Buy Mkt and Sell Mkt beside a chart, at 1600x1000.
test.each([
  ["covering the card, to the canvas's right edge", [206, 362, 380, 121], [[12, 315, 720, 525]], [6, 50, 1428, 844], 842],
  ["covering a Buy button, off it and Sell, to the left edge", [734, 129, 378, 134], [[934, 202, 243, 30], [1306, 202, 244, 30]], [252, 50, 1318, 944], -476],
  ["clear of the card, where it stands", [526, 116, 380, 121], [[12, 496, 420, 344]], [6, 50, 688, 844], 0],
  ["the right edge covering a right-docked card, to the left edge", [700, 362, 380, 121], [[1000, 315, 420, 525]], [6, 50, 1428, 844], -688],
  ["4 px off the card is covering it", [436, 300, 380, 121], [[12, 245, 420, 344]], [6, 50, 1428, 844], 612],
  ["where neither edge clears the card, where it stands", [160, 300, 380, 121], [[12, 245, 420, 344]], [6, 50, 688, 844], 0],
] as [string, Box, Box[], Box, number][])("the toast stack, %s", (_, stack, kept, canvas, dx) => {
  expect(stackBeside(stack, kept, canvas)).toBe(dx);
});
