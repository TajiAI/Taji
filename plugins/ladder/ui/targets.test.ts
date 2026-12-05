// The DOM's Cancel is its own 24 px box in a 24 px row (a11y-14): no overlay grows it over the quantity or the rows beside it.
import { expect, test } from "bun:test";

const css = await Bun.file(new URL("./ladder.css", import.meta.url)).text();
const rule = (selector: string) => css.split("\n").find((line) => line.startsWith(`${selector}{`)) ?? "";

test("the Cancel is a real 24 px box in a 24 px row, with no hit-area overlay", () => {
  expect(rule(".dm-x")).toMatch(/width:24px;height:24px/);
  expect(rule(".dm-row")).toMatch(/height:24px/);
  expect(rule(".dm-chip")).toMatch(/height:24px/);
  expect(rule(".dm-x::after")).toBe("");
});
