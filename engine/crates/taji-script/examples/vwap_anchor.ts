import { indicator, input, plot } from "@taji/indicators";

export default indicator({
  name: "Anchored VWAP",
  pane: "price",
  inputs: { anchor: input.anchor("session") },
  plots: { vwap: plot.line() },
  setup: () => ({ pv: 0, v: 0, started: false }),
  next(bar, s, { inputs }) {
    if (inputs.anchor.starts) {
      s.pv = 0;
      s.v = 0;
      s.started = true;
    }
    s.pv += bar.hlc3 * bar.volume;
    s.v += bar.volume;
    return { vwap: s.started ? s.pv / s.v : NaN };
  },
});
