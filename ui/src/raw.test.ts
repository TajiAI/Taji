import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { sources } from "./sources";

// A data row's `raw` is the vendor's own object: the window reads `get/details`, never a provider's keys.
test("no window source reads raw off a data row", () => {
  const reads: string[] = [];
  for (const [root, file] of sources()) {
    if (!/\.tsx?$/.test(file) || /\.test\.tsx?$/.test(file)) continue;
    readFileSync(join(root, file), "utf8")
      .split("\n")
      .forEach((line, i) => {
        if (/(?:[\w)\]]|\?)\.raw\b|\[["'`]raw["'`]\]/.test(line)) reads.push(`${file}:${i + 1}: ${line.trim()}`);
      });
  }
  expect(reads).toEqual([]);
});
