// The test fixture holds no product rows, so these check the no-row end of the script.
import type { T } from "@taji/indicators";

export default {
  "both lines are NaN on every bar while no row is knowable"(t: T) {
    const r = t.run();
    t.assert(r.iv.length === r.time.length && r.iv.length > 0, "one row per bar");
    t.assert(r.iv.every((x) => Number.isNaN(x)), "no IV before a row");
    t.assert(r.hist.every((x) => Number.isNaN(x)), "no HV before a row");
  },
  "the HV overlay is off by its input"(t: T) {
    const r = t.run({ hv: false });
    t.assert(r.hist.every((x) => Number.isNaN(x)), "no HV when off");
  },
};
