import { expect, test } from "bun:test";
import { around, columnsOf, datesOf, seriesOf, seriesText, ticks, valueOf, volumeText } from "./surface";
import { runs, surfacePath } from "@taji/kit/options/surface";

test("volume reads in compact words", () => {
  expect([845, 2580, 95_400, 1500, 39_290, 986_860, 1_000_000].map(volumeText)).toEqual(["845", "2.58 K", "95.4 K", "1.5 K", "39.29 K", "986.86 K", "1 M"]);
  expect(volumeText(null)).toBe("—");
});

test("the smiles' expiries are asked sorted", () => {
  expect(surfacePath("equity:SPY")).toBe("options/surface?symbols=equity%3ASPY&strikes=all");
  expect(surfacePath("equity:SPY", ["2026-11-20", "2026-10-30"])).toBe("options/surface?symbols=equity%3ASPY&strikes=all&expiries=2026-10-30,2026-11-20");
});

test("strikes around spot are the kernel's count, not every strike", () => {
  expect(surfacePath("equity:SPY", [], 10)).toBe("options/surface?symbols=equity%3ASPY&strikes=20");
  expect(surfacePath("equity:SPY", [], null)).toBe("options/surface?symbols=equity%3ASPY&strikes=all");
});

test("SPX and SPXW on one date are two series, the root named only where dates meet", () => {
  const rows = [
    { expiry: "2026-11-20", root: "SPXW" },
    { expiry: "2026-11-20", root: "SPX" },
    { expiry: "2026-11-13", root: "SPXW" },
    { expiry: "2026-11-20", root: "SPX" },
  ];
  const series = seriesOf(rows);
  expect(series.map((one) => one.key)).toEqual(["2026-11-13|SPXW", "2026-11-20|SPX", "2026-11-20|SPXW"]);
  expect(series.map((one) => seriesText(one, series, (d) => d.slice(5)))).toEqual(["11-13", "11-20 SPX", "11-20 SPXW"]);
  expect(datesOf([{ expiry: "2026-11-20", dte: 29 }, { expiry: "2026-11-20", dte: 29 }, { expiry: "2026-11-13", dte: 22 }])).toEqual([
    { expiry: "2026-11-20", dte: 29 },
    { expiry: "2026-11-13", dte: 22 },
  ]);
});

test("a null tenor is a gap, not zero", () => {
  expect(runs([0.14, 0.15, null, 0.16, 0.17])).toEqual([[0, 1], [3, 4]]);
  expect(runs([null, 0.2])).toEqual([[1]]);
});

test("Sum merges a strike's calls and puts", () => {
  expect(columnsOf("sum").map((c) => c.id)).toEqual(["sum"]);
  expect(columnsOf("both").map((c) => c.id)).toEqual(["calls", "puts"]);
  expect(valueOf({ calls: 6, puts: 259 }, "sum")).toBe(265);
  expect(valueOf({ calls: null, puts: 259 }, "sum")).toBe(259);
  expect(valueOf({ calls: null, puts: null }, "sum")).toBe(null);
});

test("strikes around spot and round axis steps", () => {
  expect(around([1, 2, 3, 4, 5, 6], 3.5, 2)).toEqual([2, 3, 4, 5]);
  expect(around([1, 2, 3], 9, 1)).toEqual([3]);
  expect(ticks(0, 1.15)).toEqual([0, 0.2, 0.4, 0.6, 0.8, 1, 1.2]);
});
