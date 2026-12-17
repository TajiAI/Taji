import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, win32 } from "node:path";
import { toPosix, walk } from "./sources";

test("a Windows path is named with forward slashes", () => {
  expect(toPosix(win32.relative("D:\\a\\Taji", "D:\\a\\Taji\\ui\\src\\app.tsx"))).toBe("ui/src/app.tsx");
});

test("a plugin's build output under target/ is not a source", () => {
  const root = mkdtempSync(join(tmpdir(), "sources-"));
  try {
    for (const dir of ["p/ui", "p/target/check/pane/ui"]) mkdirSync(join(root, dir), { recursive: true });
    writeFileSync(join(root, "p/ui/index.css"), "");
    writeFileSync(join(root, "p/target/check/pane/ui/index.css"), "");
    expect(walk(root).map(toPosix)).toEqual(["p/ui/index.css"]);
  } finally {
    rmSync(root, { recursive: true });
  }
});
