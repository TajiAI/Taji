import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

test("the tabs keep their 96px floor, which FOLD_FLOOR counts on", () => {
  const css = readFileSync(join(import.meta.dir, "frame.css"), "utf8");
  expect(css).toContain("min-width:calc(var(--lt-list) + var(--frame-toolbar))");
});

test("no rule in frame.css or chip.css hides .bk-chip or .bk-stage", () => {
  const frame = readFileSync(join(import.meta.dir, "frame.css"), "utf8");
  const chip = readFileSync(join(import.meta.dir, "../../../plugins/book/ui/chip.css"), "utf8");
  for (const css of [frame, chip]) {
    expect(css).not.toMatch(/\.trade\s*\{[^}]*display\s*:\s*none/);
    expect(css).not.toMatch(/\.trade\s*>\s*\*\s*\{[^}]*display\s*:\s*none/);
    expect(css).not.toMatch(/(?:\.bk-chip|\.bk-stage)[^{}]*\{[^}]*display\s*:\s*none/);
  }
});

test("Live puts no rim on the Trade group", () => {
  const frame = readFileSync(join(import.meta.dir, "frame.css"), "utf8");
  expect(frame).not.toMatch(/\.trade\[data-stage="live"\]\s*\{[^}]*box-shadow/);
});
