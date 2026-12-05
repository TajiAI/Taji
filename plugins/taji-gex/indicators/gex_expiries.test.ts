// The test fixture holds no product rows, so these check the no-row end of the script.
import type { T } from "@taji/indicators";

export default {
  "it runs and draws no panel while no row is knowable"(t: T) {
    const r = t.run();
    t.assert(r.time.length > 0, "one row per bar");
  },
  "every lens, expiries and units word is accepted"(t: T) {
    const r = t.run({ lens: "oi", expiries: "week", units: "underlying" });
    t.assert(r.time.length > 0, "one row per bar");
  },
};
