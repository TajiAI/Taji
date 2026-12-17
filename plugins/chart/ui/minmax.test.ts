import { expect, test } from "bun:test";
import { minMax, RASTER_ROWS, shownSpan, widened } from "./minmax";

const brute = (values: (number | null)[], from: number, to: number) => {
  const shown = values.slice(Math.max(0, Math.floor(from)), Math.ceil(to) + 1).filter((v) => v !== null);
  return shown.length ? [Math.min(...shown), Math.max(...shown)] : null;
};

test("every range reads what a full scan reads, nulls skipped", () => {
  const values = Array.from({ length: 200 }, (_, i) => (i % 17 === 3 ? null : Math.sin(i * 1.7) * 100 + i));
  for (const [from, to] of [
    [0, 199],
    [0, 29],
    [29.5, 60.2],
    [-40, 75],
    [31, 31],
    [150, 400],
    [3, 3],
  ] as const)
    expect(minMax(values, from, to, (v) => v)).toEqual(brute(values, from, to) as [number, number] | null);
});

test("a tick on the last row reads fresh", () => {
  const rows = Array.from({ length: 60 }, (_, i) => ({ l: 10 + i, h: 20 + i }));
  const read = () => minMax(rows, 0, 59, (r) => r.l, (r) => r.h);
  expect(read()).toEqual([10, 79]);
  rows[59] = { l: 1, h: 500 };
  expect(read()).toEqual([1, 500]);
});

test("a window reads only its own rows, once each per accessor", () => {
  const rows = Array.from({ length: 32_500 }, (_, i) => ({ l: 100 + Math.sin(i), h: 101 + Math.sin(i) }));
  let lows = 0, highs = 0;
  minMax(rows, 12_500, 32_499, (r) => (lows++, r.l), (r) => (highs++, r.h));
  expect([lows, highs]).toEqual([20_000, 20_000]);
});

test("the fit spans Heikin Ashi's drawn candles beside the time bars: a gap's averaged open reaches past the bar's low", () => {
  // A gap up: the bar trades 120–124, its Heikin Ashi open the last candle's average, 110, so its wick reaches 110.
  const bars = [
    { l: 100, h: 112 },
    { l: 120, h: 124 },
  ];
  const ha = [
    { l: 100, h: 112 },
    { l: 110, h: 124 },
  ];
  expect(shownSpan([bars], [], 1, 1)).toEqual([120, 124]);
  expect(shownSpan([bars, ha], [], 1, 1)).toEqual([110, 124]);
  // Lines widen a shown span, and never stand in for bars.
  expect(shownSpan([bars], [[null, 130]], 0, 1)).toEqual([100, 130]);
  expect(shownSpan([[]], [[5, 6]], 0, 1)).toBeNull();
});

test("a raster's step widens the span by 25 of its rows each side; no step leaves it", () => {
  expect(RASTER_ROWS).toBe(25);
  expect(widened([4998.5, 5003.25], 0.25)).toEqual([4992.25, 5009.5]);
  expect(widened([4998.5, 5003.25], null)).toEqual([4998.5, 5003.25]);
});
