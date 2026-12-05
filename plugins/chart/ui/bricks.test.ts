import { expect, test } from "bun:test";
import { brickAt, figureStrokes, kagiStrokes, type Column } from "./bricks";
import type { Row } from "@taji/plugin";

const bar = (t: number, o: number, h: number, l: number, c: number, v = 1): Row => ({ t, o, h, l, c, v });
const column = (t: number, o: number, c: number, up = c > o, back?: number): Column => ({ t, o, c, h: Math.max(o, c), l: Math.min(o, c), v: 1, up, ...(back === undefined ? {} : { back }) });

test("a repeated time maps to its first brick", () => {
  const bricks = [bar(1, 0, 0, 0, 0), bar(2, 0, 0, 0, 0), bar(2, 0, 0, 0, 0), bar(2, 0, 0, 0, 0), bar(3, 0, 0, 0, 0)];
  expect(brickAt(bricks, 2)).toBe(1);
  expect(brickAt(bricks, 1.5)).toBe(1);
  expect(brickAt(bricks, 3)).toBe(4);
});

test("kagi: yin until a rise passes the last shoulder, where the riser changes colour", () => {
  // The kernel's columns of 100, 110, 104, 98, 112 on a reversal of 3: 98 breaks no earlier waist, 112 passes 110.
  expect(kagiStrokes([column(2, 100, 110), column(4, 110, 98), column(5, 98, 112)]).down).toEqual([]);
  // 100, 110, 104, 107, 95, 108: down to 104 (a waist), up to 107, down to 95 breaks 104, up to 108 passes 107.
  const lines = kagiStrokes([column(2, 100, 110), column(3, 110, 104), column(4, 104, 107), column(5, 107, 95), column(6, 95, 108)]);
  expect(lines.down).toContainEqual([3, 104, 3, 95]);
  expect(lines.up).toContainEqual([4, 107, 4, 108]);
});

test("point & figure: an X a box of a rising column, an O of a falling one, and one step back's figure", () => {
  const marks = figureStrokes([column(3, 101, 103), column(6, 102, 100)], 1);
  // Three X boxes of two strokes; three O boxes of twelve.
  expect([marks.up.length, marks.down.length]).toEqual([6, 36]);
  // A one-step-back column: X 103–104 holding the O it turned on at 102.
  const back = figureStrokes([column(3, 101, 103), column(6, 103, 104, true, 102)], 1);
  expect([back.up.length, back.down.length]).toEqual([10, 12]);
});
