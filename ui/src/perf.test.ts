import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

// The hot paths' sheets: what keeps a frame's style, layout and compositing work small.
const read = (path: string) => readFileSync(join(import.meta.dir, "../..", path), "utf8");

test("a ladder cell's layout and counters stay inside it; its paint does not (its outline, its hit area)", () => {
  expect(read("plugins/ladder/ui/ladder.css")).toMatch(/\.dm-cell\{[^}]*contain:layout style[;}]/);
});

test("the limits meter moves its fill by translate in its clipped track, never by width", () => {
  const chart = read("plugins/chart/ui/chart.css");
  expect(chart).toMatch(/\.rl-meter\{[^}]*overflow:hidden/);
  expect(chart).toContain(".rl-row>.rl-meter>i{transition:translate ");
  expect(chart).not.toMatch(/\.rl-meter>i\{[^}]*transition:width/);
});
