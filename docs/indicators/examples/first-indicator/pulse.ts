import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "Pulse",
  pane: "own",
  inputs: { length: input.int(9, { min: 2 }) },
  plots: { change: plot.line({ title: "Change %" }), avg: plot.line({ title: "Average" }) },
  setup: ({ inputs }) => ({ prev: NaN, avg: ta.ema(inputs.length) }),
  next(bar, s) {
    const change = (bar.close / s.prev - 1) * 100;
    s.prev = bar.close;
    return { change, avg: s.avg.next(change) };
  },
});
