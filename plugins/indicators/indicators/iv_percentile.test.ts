// The test fixture holds no product rows, so this checks the no-row end of the script.
import type { T } from "@taji/indicators";

export default {
  "percentile is NaN on every bar while no row is knowable"(t: T) {
    const r = t.run();
    t.assert(r.percentile.length === r.time.length && r.percentile.length > 0, "one row per bar");
    t.assert(r.percentile.every((x) => Number.isNaN(x)), "no percentile before a row");
  },
};
