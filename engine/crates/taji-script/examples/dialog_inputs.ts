import { indicator, input, plot } from "@taji/indicators";

// Every Inputs-dialog option and every string kind; the plot is the length of what `next` is handed.
export default indicator({
  name: "Dialog inputs",
  pane: "own",
  inputs: {
    show: input.bool(true, { title: "Show", group: "Look", tooltip: "Draws the plot." }),
    label: input.text("ab", { title: "Label", group: "Look", inline: "row", active: "show" }),
    hue: input.color("#2962ff", { group: "Look", inline: "row" }),
    hours: input.session("0930-1600", { title: "Session" }),
    frame: input.interval("1h", { title: "Timeframe" }),
    ticker: input.symbol("SPY", { title: "Symbol" }),
    mode: input.choice("fast", { options: ["fast", "slow"], title: "Mode" }),
  },
  plots: { n: plot.line() },
  setup: ({ inputs }) => ({ n: inputs.label.length + inputs.hours.length + inputs.frame.length + inputs.ticker.length }),
  next: (_bar, s) => ({ n: s.n }),
});
