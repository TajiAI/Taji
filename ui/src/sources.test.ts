import { expect, test } from "bun:test";
import { win32 } from "node:path";
import { toPosix } from "./sources";

test("a Windows path is named with forward slashes", () => {
  expect(toPosix(win32.relative("D:\\a\\Taji", "D:\\a\\Taji\\ui\\src\\app.tsx"))).toBe("ui/src/app.tsx");
});
