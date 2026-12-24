import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { options } from "../packager";

// main.ts runs at import (it sets paths and a single-instance lock), so its AUMID is read from source.
test("the bundle id and the AppUserModelID are the owned domain's", () => {
  expect(options.appBundleId).toBe("is.taji.app");
  const main = readFileSync(join(import.meta.dirname, "../src/main.ts"), "utf8");
  expect(main).toContain('const AUMID = "is.taji.app";');
});
