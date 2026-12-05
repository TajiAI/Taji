import { expect, test } from "bun:test";
import { presetsPath } from "./Builder";
import { greekFigure, greekTick } from "./BuilderChart";

test("a Greek reads as a plain number at its own decimals, gamma's in the thousandths", () => {
  expect(greekFigure("gamma", -0.0157)).toBe("−0.0157");
  expect(greekFigure("delta", 0.5432)).toBe("0.54");
  expect(greekFigure("theta", -12.345)).toBe("−12.35");
  expect([0.0025, -0.005, 0.30000000000000004, 1200].map(greekTick)).toEqual(["0.0025", "−0.005", "0.3", "1,200"]);
});

test("no underlying asks no presets: the route refuses an empty symbol", () => {
  expect(presetsPath("")).toBe(null);
  expect(presetsPath("equity:BRK.B")).toBe("options/presets?symbols=equity%3ABRK.B");
});
