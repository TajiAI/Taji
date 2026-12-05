import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "Typical",
  pane: "price",
  inputs: { length: input.int(3, { min: 1 }) },
  plots: { typical: plot.line({ title: "Typical", color: "#ff9800", width: 2 }) },
  setup: ({ inputs }) => ({ avg: ta.ema(inputs.length) }),
  next(bar, s) {
    return { typical: s.avg.next((bar.high + bar.low + bar.close) / 3) };
  },
});
