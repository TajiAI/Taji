// The test fixture holds no product rows, so these check the no-row end of the script.
import type { T } from "@taji/indicators";

export default {
  "put_call is NaN on every bar while no row is knowable"(t: T) {
    const r = t.run();
    t.assert(r.put_call.length === r.time.length && r.put_call.length > 0, "one row per bar");
    t.assert(r.put_call.every((x: number) => Number.isNaN(x)), "no put_call before a row");
  },
  "min_oi word is accepted"(t: T) {
    const r = t.run({ min_oi: 100 });
    t.assert(r.put_call.length === r.time.length, "one row per bar");
  },
};
