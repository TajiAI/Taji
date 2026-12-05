import { expect, test } from "bun:test";
import { DRAWINGS } from "./art";

test("the app draws one drawing, the no-desk desk: two boards on two posts, a hover vector per part", () => {
  expect(Object.keys(DRAWINGS)).toEqual(["desk"]);
  expect(DRAWINGS.desk.parts.length).toBe(4);
  expect(DRAWINGS.desk.hover.length).toBe(4);
});
