import { indicator, input, plot } from "@taji/indicators";

export default indicator({
  name: "Lookback",
  pane: "own",
  inputs: { length: input.int(5, { min: 1 }) },
  plots: { change: plot.line({ title: "Change %" }) },
  setup: () => ({ closes: [] as number[] }),
  next(bar, s, { inputs }) {
    s.closes.push(bar.close);
    if (s.closes.length > inputs.length + 1) s.closes.shift();
    const then = s.closes.length > inputs.length ? s.closes[0] : NaN;
    return { change: (bar.close / then - 1) * 100 };
  },
});
