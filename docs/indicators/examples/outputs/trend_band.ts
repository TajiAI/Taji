import { fill, indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "Trend Band",
  pane: "price",
  inputs: { length: input.int(20, { min: 2 }), percent: input.float(2, { min: 0.1 }) },
  plots: {
    upper: plot.line({ title: "Upper", color: "#787b86" }),
    lower: plot.line({ title: "Lower", color: "#787b86" }),
    mid: plot.line({ title: "Mid", colors: ["#26a69a", "#ef5350"], width: 2 }),
  },
  fills: { band: fill("upper", "lower", { color: "#2962ff", alpha: 0.1 }) },
  setup: ({ inputs }) => ({ avg: ta.sma(inputs.length) }),
  next(bar, s, { inputs }) {
    const mid = s.avg.next(bar.close);
    const k = inputs.percent / 100;
    return { upper: mid * (1 + k), lower: mid * (1 - k), mid, colors: { mid: bar.close >= mid ? 0 : 1 } };
  },
});
