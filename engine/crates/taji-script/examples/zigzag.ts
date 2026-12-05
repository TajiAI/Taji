import { indicator, input, line, type Line } from "@taji/indicators";

// Zig Zag: a leg turns once price moves `deviation` percent against its extreme.
export default indicator({
  name: "Zig Zag",
  pane: "price",
  inputs: { deviation: input.float(5, { min: 0.01 }) },
  setup: () => ({ dir: 0, hi: NaN, hi_time: NaN, lo: NaN, lo_time: NaN, leg: null as Line | null }),
  next(bar, s, { inputs }) {
    const d = inputs.deviation / 100;
    const high = () => {
      s.hi = bar.high;
      s.hi_time = bar.time;
    };
    const low = () => {
      s.lo = bar.low;
      s.lo_time = bar.time;
    };
    // A new leg from the extreme it turned at to this bar.
    const down = () => {
      s.leg = line.new({ x1: s.hi_time, y1: s.hi, x2: bar.time, y2: bar.low, xloc: "bar_time", color: "#2962ff" });
      s.dir = -1;
      low();
    };
    const up = () => {
      s.leg = line.new({ x1: s.lo_time, y1: s.lo, x2: bar.time, y2: bar.high, xloc: "bar_time", color: "#2962ff" });
      s.dir = 1;
      high();
    };
    if (s.dir === 0) {
      if (bar.low <= s.hi * (1 - d)) down();
      else if (bar.high >= s.lo * (1 + d)) up();
      else {
        // NaN before the first bar.
        if (!(bar.high <= s.hi)) high();
        if (!(bar.low >= s.lo)) low();
      }
    } else if (s.dir === 1) {
      if (bar.high > s.hi) {
        high();
        s.leg?.set({ x2: bar.time, y2: bar.high });
      } else if (bar.low <= s.hi * (1 - d)) down();
    } else if (bar.low < s.lo) {
      low();
      s.leg?.set({ x2: bar.time, y2: bar.low });
    } else if (bar.high >= s.lo * (1 + d)) up();
  },
});
