import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { sources } from "./sources";

// Browser storage is keyed by the page's origin, which moves with the port: the window's settings are the kernel's (`state/settings.ts`).
// The phone's Home Screen card alone keeps a mark there: its origin is the phone's fixed host, and the mark is this browser's.
const HOME_HINT = "remote/HomeHint";

test("no window source names browser storage", () => {
  const named: string[] = [];
  for (const [root, file] of sources()) {
    if (!/\.tsx?$/.test(file) || file === "storage.test.ts" || file.startsWith(HOME_HINT)) continue;
    if (/localStorage|sessionStorage|indexedDB/.test(readFileSync(join(root, file), "utf8"))) named.push(file);
  }
  expect(named).toEqual([]);
});
