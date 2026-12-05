import type { T } from "@taji/indicators";

export default {
  "a flat close does not move"(t: T) {
    const r = t.run({ length: 3 }, Array(12).fill(100));
    t.assert(Number.isNaN(r.change[0]), "the first bar has no previous close");
    t.near(r.change[r.change.length - 1], 0, 1e-12, "no change");
  },
  "a 1% rise reads 1"(t: T) {
    const r = t.run({ length: 3 }, [100, 101]);
    t.near(r.change[1], 1, 1e-9, "one percent");
  },
};
