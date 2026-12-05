import { expect, test } from "bun:test";
import { offered } from "./undo";

test("the toolbar offers undo and redo only while the kernel says each would act", () => {
  expect(offered(undefined, false)).toBe(false);
  expect(offered({ undo: false, redo: true }, false)).toBe(false);
  expect(offered({ undo: false, redo: true }, true)).toBe(true);
  expect(offered({ undo: true, redo: false }, false)).toBe(true);
  expect(offered({ undo: true, redo: false }, true)).toBe(false);
});
