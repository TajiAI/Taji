import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "Bar range",
  pane: "own",
  inputs: { length: input.int(20, { min: 2 }) },
  plots: { range: plot.columns({ title: "Range %" }), avg: plot.line({ title: "Average", color: "#ff9800" }) },
  setup: ({ inputs }) => ({ avg: ta.sma(inputs.length) }),
  next(bar, s) {
    const range = ((bar.high - bar.low) / bar.close) * 100;
    return { range, avg: s.avg.next(range) };
  },
});
