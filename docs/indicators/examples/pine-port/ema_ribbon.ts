import { fill, indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "EMA Ribbon",
  pane: "price",
  inputs: {
    fast_length: input.int(8, { min: 2, title: "Fast length" }),
    mid_length: input.int(21, { min: 2, title: "Middle length" }),
    slow_length: input.int(55, { min: 2, title: "Slow length" }),
  },
  plots: {
    fast: plot.line({ title: "Fast", color: "#00bcd4" }),
    mid: plot.line({ title: "Middle", color: "#ff9800" }),
    slow: plot.line({ title: "Slow", color: "#9c27b0" }),
  },
  fills: { ribbon: fill("fast", "slow", { color: "#2962ff", alpha: 0.15 }) },
  setup: ({ inputs }) => ({
    fast: ta.ema(inputs.fast_length),
    mid: ta.ema(inputs.mid_length),
    slow: ta.ema(inputs.slow_length),
  }),
  next(bar, s) {
    return { fast: s.fast.next(bar.close), mid: s.mid.next(bar.close), slow: s.slow.next(bar.close) };
  },
});
