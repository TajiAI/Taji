// The test fixture holds no product rows, so these check the no-row end of the script.
import type { T } from "@taji/indicators";

export default {
  "the ratio is NaN on every bar while no row is knowable"(t: T) {
    const r = t.run();
    t.assert(r.ratio.length === r.time.length && r.ratio.length > 0, "one row per bar");
    t.assert(r.ratio.every((x) => Number.isNaN(x)), "no ratio before a row");
  },
  "each basis is accepted"(t: T) {
    for (const basis of ["volume", "open_interest"]) {
      const r = t.run({ basis });
      t.assert(r.ratio.length === r.time.length, `one row per bar on ${basis}`);
    }
  },
};
