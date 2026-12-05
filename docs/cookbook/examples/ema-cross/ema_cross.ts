import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "EMA cross",
  pane: "price",
  inputs: { fast_length: input.int(9, { min: 1 }), slow_length: input.int(21, { min: 1 }) },
  plots: {
    fast: plot.line({ title: "Fast EMA", color: "#2962ff" }),
    slow: plot.line({ title: "Slow EMA", color: "#ff9800" }),
    up: plot.marker({ shape: "triangle-up", at: "below" }),
    down: plot.marker({ shape: "triangle-down", at: "above" }),
  },
  setup: ({ inputs }) => ({
    fast: ta.ema(inputs.fast_length),
    slow: ta.ema(inputs.slow_length),
    up: ta.crossUp(),
    down: ta.crossDown(),
  }),
  next(bar, s) {
    const fast = s.fast.next(bar.close);
    const slow = s.slow.next(bar.close);
    const up = s.up.next(fast, slow);
    const down = s.down.next(fast, slow);
    return { fast, slow, up: up ? bar.low : NaN, down: down ? bar.high : NaN };
  },
});
