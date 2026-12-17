import { expect, test } from "bun:test";
import { authorGlyph } from "./format";

test("authors by glyph", () => {
  expect(authorGlyph("seat:orb")).toBe("▲");
  expect(authorGlyph("user")).toBe("●");
  expect(authorGlyph("claude-code")).toBe("◆");
});
