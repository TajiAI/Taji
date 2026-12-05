import { indicator, input, plot } from "@taji/indicators";

export default indicator({
  name: "Prior session levels",
  pane: "price",
  inputs: { day: input.anchor("session") },
  plots: {
    prior_high: plot.step_breaks({ title: "Prior high", color: "#26a69a" }),
    prior_low: plot.step_breaks({ title: "Prior low", color: "#ef5350" }),
    prior_close: plot.step_breaks({ title: "Prior close", color: "#ff9800" }),
  },
  setup: () => ({ high: NaN, low: NaN, close: NaN, prior_high: NaN, prior_low: NaN, prior_close: NaN }),
  next(bar, s, { inputs }) {
    const starts = inputs.day.starts;
    if (starts) {
      s.prior_high = s.high;
      s.prior_low = s.low;
      s.prior_close = s.close;
      s.high = bar.high;
      s.low = bar.low;
    } else {
      s.high = Math.max(s.high, bar.high);
      s.low = Math.min(s.low, bar.low);
    }
    s.close = bar.close;
    const draw = (level: number) => (starts ? NaN : level);
    return { prior_high: draw(s.prior_high), prior_low: draw(s.prior_low), prior_close: draw(s.prior_close) };
  },
});
