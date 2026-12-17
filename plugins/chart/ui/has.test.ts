import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

/** A `:has()` whose subject is a `.pane`, `.chart` or `.plot`: Chromium re-checks it on every insertion anywhere under the chart (OF15 D6a). */
const ROOT_HAS = /\.(?:pane|chart|plot)(?![\w-])(?:[^\s,>+~{}()]|\([^()]*\))*:has\(/;

test("no chart.css rule anchors a :has() on the chart's roots: a flag on .chart carries the state", () => {
  const lines = readFileSync(new URL("./chart.css", import.meta.url), "utf8").split("\n");
  const found = lines.flatMap((line, k) => (ROOT_HAS.test(line) ? [`${k + 1}: ${line.slice(0, 80)}`] : []));
  expect(found).toEqual([]);
});
