import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("./compact.css", import.meta.url), "utf8");
/** The chart's time axis (`Pane.tsx` `PAD.bottom`), at the pane's foot over the bar. */
const AXIS_TIME = 28;

test("the chip floats clear of the chart's time axis in every place it sits", () => {
  const lifts = [...css.matchAll(/[^}\n]*\.cf-float\{[^}]*?bottom:calc\((?:100% \+ )?(\d+)px/g)].map((m) => Number(m[1]));
  // Over the bar, on its side, in theatre with and without the row.
  expect(lifts.length).toBe(3);
  for (const lift of lifts) expect(lift).toBeGreaterThanOrEqual(AXIS_TIME);
});
