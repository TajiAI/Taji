import { indicator, input, series, plot, ta } from "@taji/indicators";

export default indicator({
  name: "MACD colors",
  pane: "own",
  inputs: { fast_length: input.int(12, { min: 1 }), slow_length: input.int(26, { min: 1 }), signal_length: input.int(9, { min: 1 }) },
  plots: {
    hist: plot.columns({ title: "Histogram", colors: ["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"] }),
    macd: plot.line({ title: "MACD" }),
    signal: plot.line({ title: "Signal line" }),
    zero: plot.levels([0]),
  },
  setup: ({ inputs }) => ({
    fast: ta.ema(inputs.fast_length),
    slow: ta.ema(inputs.slow_length),
    signal: ta.ema(inputs.signal_length),
    prev: NaN,
  }),
  next(bar, s) {
    const macd = s.fast.next(bar.close) - s.slow.next(bar.close);
    const signal = s.signal.next(macd);
    const hist = macd - signal;
    // Above or below zero, then rising (0, 2) or not (1, 3); no prior bar is not rising.
    const rising = series.lt(s.prev, hist);
    s.prev = hist;
    const slot = hist !== hist ? NaN : (series.ge(hist, 0) ? 0 : 2) + (rising ? 0 : 1);
    return { macd, signal, hist, colors: { hist: slot } };
  },
});
