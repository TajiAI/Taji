import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "Volume spike",
  pane: "own",
  inputs: { multiple: input.float(2, { min: 0.1 }) },
  plots: {
    volume: plot.columns({ title: "Volume", unit: "shares", colors: ["#787b86", "#ff9800"] }),
  },
  setup: () => ({ average: ta.sma(20) }),
  next(bar, s, { inputs }) {
    const average = s.average.next(bar.volume);
    return { volume: bar.volume, colors: { volume: bar.volume > inputs.multiple * average ? 1 : 0 } };
  },
});
