import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "Stretch",
  pane: "own",
  inputs: { length: input.int(20, { min: 2 }) },
  plots: { stretch: plot.columns({ title: "Stretch %" }) },
  setup: ({ inputs }) => ({ avg: ta.sma(inputs.length) }),
  next(bar, s) {
    return { stretch: (bar.close / s.avg.next(bar.close) - 1) * 100 };
  },
});
