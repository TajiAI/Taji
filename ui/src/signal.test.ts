import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { sources } from "./sources";

// A read a newer one replaced, or a pane unmounted, is aborted only if its query passes TanStack's signal on to the wire.
test("every query the window opens hands its abort signal to its read", () => {
  const deaf: string[] = [];
  for (const [root, file] of sources()) {
    if (!/\.tsx?$/.test(file) || /\.test\.tsx?$/.test(file)) continue;
    const lines = readFileSync(join(root, file), "utf8").split("\n");
    lines.forEach((line, at) => /queryFn:\s*(\(\s*\)|[\w$]+\s*[,}]|[\w$]+\s*$)/.test(line) && deaf.push(`${file}:${at + 1}`));
  }
  expect(deaf).toEqual([]);
});
