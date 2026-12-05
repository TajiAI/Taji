// The fake kernel's chart figures: the figures scenes draw off their own bars.
import { expect, test } from "bun:test";
import { figureStrokes, kagiStrokes } from "../../../plugins/chart/ui/bricks";
import type { Row } from "@taji/plugin";
import { boxOf, brickBox, MAX_BRICKS, roundBox, kagi, lineBreak, pointFigure, range, renko, styledRows } from "./figures";

const bar = (t: number, o: number, h: number, l: number, c: number, v = 1): Row => ({ t, o, h, l, c, v });

test("the box is Wilder's ATR(14) on the half-decade steps, snapped to the tick", () => {
  // Every true range is 0.333…: ATR 0.333 is 0.35 on 0.05 steps, then 0.25 on a quarter tick.
  const rows = Array.from({ length: 30 }, (_, i) => bar(i, 100, 100 + 1 / 3, 100, 100));
  expect(boxOf(rows, 0.25)).toBe(0.25);
  expect(boxOf(rows, null)).toBe(0.35);
  // The boxes the legend shows run 7, 7.5, 0.45, 0.007, 100, 2500: the ATR's leading digit, or it and a 5.
  const flat = (range: number) => Array.from({ length: 30 }, (_, i) => bar(i, 100, 100 + range, 100, 100));
  expect([6.6, 7.4, 0.43, 0.0068, 98, 2380].map((atr) => boxOf(flat(atr), 0.0001))).toEqual([6.5, 7.5, 0.45, 0.007, 100, 2500]);
  // Never below one tick.
  expect(boxOf(rows, 1)).toBe(1);
});

test("a Percentage LTP box rounds as the ATR's: the 1% of SPY at 780 is 8", () => {
  // `Renko [Percentage LTP(1%), 8]` at 780.00.
  expect(roundBox(7.8, 0.01)).toBe(8);
  expect(roundBox(2.16, 0.01)).toBe(2);
});

test("renko: a rise of 3.5 boxes makes 3 up bricks, in one bar", () => {
  const bricks = renko([bar(1, 100, 100, 100, 100), bar(2, 100, 103.5, 100, 103.5, 7)], 1)!;
  expect(bricks.map((b) => [b.o, b.c])).toEqual([
    [100, 101],
    [101, 102],
    [102, 103],
  ]);
  expect(bricks.every((b) => b.t === 2 && b.h === Math.max(b.o, b.c) && b.l === Math.min(b.o, b.c))).toBe(true);
  // The bar's volume (and the first bar's, which made none) lands on its last brick.
  expect(bricks.map((b) => b.v)).toEqual([0, 0, 8]);
});

test("renko: reversing needs two boxes from the last brick's far edge", () => {
  const up = [bar(1, 100, 100, 100, 100), bar(2, 100, 102, 100, 102)];
  // The last brick is 101–102: 100.5 is a box and a half down from its top, not enough.
  expect(renko([...up, bar(3, 102, 102, 100.5, 100.5)], 1)).toHaveLength(2);
  const down = renko([...up, bar(3, 102, 102, 100, 100)], 1)!;
  expect(down.at(-1)).toMatchObject({ o: 101, c: 100 });
});

test("renko: a bar that makes no brick carries its volume to the next", () => {
  const bricks = renko([bar(1, 100, 100, 100, 100, 1), bar(2, 100, 100.5, 100, 100.5, 2), bar(3, 100, 101, 100, 101, 4)], 1)!;
  expect(bricks).toEqual([{ t: 3, o: 100, h: 101, l: 100, c: 101, v: 7 }]);
});

test("range: a bar exactly one box wide closes one range bar, and the tail is forming", () => {
  const bars = range([bar(1, 100, 101, 100, 101)], 1)!;
  expect(bars).toHaveLength(2);
  expect(bars[0]).toEqual({ t: 1, o: 100, h: 101, l: 100, c: 101, v: 1 });
  expect(bars[1]).toMatchObject({ o: 101, c: 101, closed: false });
});

test("range: the path follows the bar's direction", () => {
  // Closing up, it walks o→l→h→c: down to 99 first.
  const up = range([bar(1, 100, 101, 99, 100.5)], 1)!;
  expect(up.slice(0, -1).map((b) => [b.o, b.c])).toEqual([
    [100, 99],
    [99, 100],
    [100, 101],
  ]);
  // The same bar closing down walks o→h→l→c: up to 101 first.
  const down = range([bar(1, 100, 101, 99, 99.5)], 1)!;
  expect(down.slice(0, -1).map((b) => [b.o, b.c])).toEqual([
    [100, 101],
    [101, 100],
    [100, 99],
  ]);
  expect(down.at(-1)!.closed).toBe(false);
});

const closes = (...cs: number[]) => cs.map((c, i) => bar(i + 1, c, c, c, c));

test("line break: a new line past the last's end, a reversal only past all three", () => {
  const lines = lineBreak([bar(1, 100, 101, 100, 101), ...closes(102, 103, 101, 99.5, 104)].map((r, i) => ({ ...r, t: i + 1 })), 3);
  // 101 is inside the last three lines (100–103), so no reversal; 99.5 breaks under them, from the last line's foot;
  // 104 breaks over the last three, from the down line's top.
  expect(lines.map((b) => [b.o, b.c, b.up])).toEqual([
    [100, 101, true],
    [101, 102, true],
    [102, 103, true],
    [102, 99.5, false],
    [102, 104, true],
  ]);
});

test("kagi: a column runs on with the close and turns on a move of the reversal", () => {
  const columns = kagi(closes(100, 102, 105, 104, 102, 101, 103, 106), 3);
  expect(columns.map((b) => [b.o, b.c, b.up])).toEqual([
    [100, 105, true],
    [105, 101, false],
    [101, 106, true],
  ]);
  expect(columns.map((b) => b.t)).toEqual([3, 6, 8]);
});

test("kagi: yin until a rise passes the last shoulder, where the riser changes colour", () => {
  const columns = kagi(closes(100, 110, 104, 98, 112), 3);
  // 110 up, down to 98 breaks no earlier waist (none): still yang; 98 → 112 passes the 110 shoulder, still yang.
  expect(kagiStrokes(columns).down).toEqual([]);
  const turned = kagi(closes(100, 110, 104, 107, 95, 108), 3);
  // Down to 104 (a waist), up to 107, down to 95 breaks 104: yin from 104; up to 108 passes the 107 shoulder.
  const lines = kagiStrokes(turned);
  expect(lines.down).toContainEqual([3, 104, 3, 95]);
  expect(lines.up).toContainEqual([4, 107, 4, 108]);
});

test("point & figure: X columns rise a box at a time and turn on three boxes", () => {
  const columns = pointFigure(closes(100, 101.2, 103.9, 102, 100.9, 99.5), 1, 3)!;
  expect(columns.map((b) => [b.o, b.c, b.up])).toEqual([
    [101, 103, true],
    [102, 100, false],
  ]);
  const marks = figureStrokes(columns, 1);
  // Three X boxes of two strokes; three O boxes of twelve.
  expect([marks.up.length, marks.down.length]).toEqual([6, 36]);
});

test("point & figure: the first column starts on the first grid line crossed, either way", () => {
  // From 100.5 a close of 100 crosses 100 down as 101 crosses 101 up: one box each way.
  expect(pointFigure(closes(100.5, 100), 1, 3)!.map((b) => [b.o, b.c, b.up])).toEqual([[100, 100, false]]);
  expect(pointFigure(closes(100.5, 101), 1, 3)!.map((b) => [b.o, b.c, b.up])).toEqual([[101, 101, true]]);
  // From a grid line, a box either way.
  expect(pointFigure(closes(100, 99), 1, 3)!.map((b) => [b.o, b.c, b.up])).toEqual([[99, 99, false]]);
  expect(pointFigure(closes(100, 101), 1, 3)!.map((b) => [b.o, b.c, b.up])).toEqual([[101, 101, true]]);
});

test("point & figure: one step back puts a one-box turn in the one-figure column, at a reversal of 1 only", () => {
  // Up to 101 then 103, down to 102 (a column of 102), up to 104: X 101–103, O 102, X 103–104 usually.
  const path = closes(100, 101, 103, 102, 103, 104);
  expect(pointFigure(path, 1, 1)!.map((b) => [b.o, b.c, b.up])).toEqual([
    [101, 103, true],
    [102, 102, false],
    [103, 104, true],
  ]);
  // One step back: the lone O at 102 takes the X at 103 and runs on to 104.
  const back = pointFigure(path, 1, 1, true)!;
  expect(back.map((b) => [b.o, b.c, b.up, b.back])).toEqual([
    [101, 103, true, undefined],
    [103, 104, true, 102],
  ]);
  const marks = figureStrokes(back, 1);
  // Five X figures of two strokes, the one O of twelve.
  expect([marks.up.length, marks.down.length]).toEqual([10, 12]);
  expect(pointFigure(path, 1, 3, true)).toEqual(pointFigure(path, 1, 3));
});

test("renko, range and point & figure build none past MAX_BRICKS; a box that fits builds all", () => {
  // A 0.01 box over a 1,000-point move: 100,000 bricks.
  const move = [bar(1, 100, 100, 100, 100), bar(2, 100, 1100, 100, 1100)];
  expect(renko(move, 0.01)).toBeNull();
  expect(range(move, 0.01)).toBeNull();
  expect(pointFigure(move, 0.01, 3)).toBeNull();
  expect(renko(move, 1)).toHaveLength(1000);
  expect(range(move, 1)).toHaveLength(1001);
  expect(pointFigure(move, 1, 3)).toHaveLength(1);
  expect(MAX_BRICKS).toBeLessThan(100_000);
});

test("styled rows carry each brick's n and direction; Heikin Ashi is a bar a bar; past the cap, none", () => {
  const rows = closes(100, 101, 102, 101, 99);
  const bricks = styledRows(rows, { style: "renko", box: 1 })!;
  expect(bricks.map((b) => ("n" in b ? [b.n, b.up] : null))).toEqual([
    [0, true],
    [1, true],
    [2, false],
    [3, false],
  ]);
  expect(styledRows(rows, { style: "heikin" })).toHaveLength(5);
  expect(styledRows([bar(1, 100, 100, 100, 100), bar(2, 100, 1100, 100, 1100)], { style: "renko", box: 0.01 })).toBeNull();
});

test("the box is the kernel's: a pick snapped to the tick, a percent of the last close (not on range), else the ATR", () => {
  const rows = Array.from({ length: 30 }, (_, i) => bar(i, 100, 100 + 1 / 3, 100, 100));
  expect(brickBox(rows, "renko", 0.333, null, 0.01)).toEqual({ box_size: "0.33", box_method: "traditional" });
  expect(brickBox(rows, "renko", null, 1, 0.01)).toEqual({ box_size: "1", box_method: "percent" });
  expect(brickBox(rows, "range", null, 1, 0.01)).toEqual({ box_size: "0.35", box_method: "atr" });
  expect(brickBox(rows, "line_break", null, null, 0.01)).toBeNull();
  expect(brickBox([], "renko", null, null, 0.01)).toBeNull();
});
