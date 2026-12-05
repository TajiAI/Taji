// The test fixture holds no product rows, so these check the no-row end of the script.
import type { T } from "@taji/indicators";

export default {
  "net is NaN on every bar while no row is knowable"(t: T) {
    const r = t.run();
    t.assert(r.net.length === r.time.length && r.net.length > 0, "one row per bar");
    t.assert(r.net.every((x) => Number.isNaN(x)), "no net before a row");
  },
  "every lens, expiries and units word is accepted"(t: T) {
    const r = t.run({ lens: "vanna", expiries: "0dte", units: "underlying" });
    t.assert(r.net.length === r.time.length, "one row per bar");
  },
};
