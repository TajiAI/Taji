export default {
  "cvd is zero on every bar while no delta row is knowable"(t) {
    const r = t.run();
    t.assert(r.cvd.length === r.time.length && r.cvd.length > 0, "one row per bar");
    t.assert(r.cvd.every((x) => x === 0), "nothing summed before a row");
  },
};
