import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

test("the tooltip takes the pointer, so it can be hovered (WCAG 1.4.13)", () => {
  const css = readFileSync(join(import.meta.dir, "../../../packages/kit/base.css"), "utf8");
  const rule = css.match(/\n\.tip\{[^}]*\}/)?.[0] ?? "";
  expect(rule).not.toBe("");
  expect(rule).not.toContain("pointer-events:none");
});
