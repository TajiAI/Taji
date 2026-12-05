import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "MA of source",
  pane: "own",
  inputs: { src: input.source("close"), length: input.int(9, { min: 1 }) },
  plots: { ma: plot.line() },
  setup: ({ inputs }) => ({ ma: ta.sma(inputs.length) }),
  next(bar, s, { inputs }) {
    return { ma: s.ma.next(inputs.src) };
  },
});
