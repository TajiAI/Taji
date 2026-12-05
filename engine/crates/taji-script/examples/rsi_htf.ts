import { data, indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "RSI of 1h",
  pane: "own",
  inputs: { length: input.int(14, { min: 2 }) },
  data: { h: data.bars({ interval: "1h" }) },
  plots: { rsi: plot.line() },
  setup: ({ inputs }) => ({ rsi: ta.rsi(inputs.length), last: NaN }),
  next(bar, s, { data }) {
    // A step on a forming bar rolls back with the state, so only a close keeps it.
    if (data.h.changed) s.last = s.rsi.next(data.h.last.close);
    return { rsi: s.last };
  },
});
