// The test fixture holds no product rows, so this checks the no-row end of the script.
import type { T } from "@taji/indicators";

export default {
  "rank is NaN on every bar while no row is knowable"(t: T) {
    const r = t.run();
    t.assert(r.rank.length === r.time.length && r.rank.length > 0, "one row per bar");
    t.assert(r.rank.every((x) => Number.isNaN(x)), "no rank before a row");
  },
};
