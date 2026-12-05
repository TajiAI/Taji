import { indicator, input, plot } from "@taji/indicators";

// Anchored VWAP: one period from the bar at `start`, which the window asks the user to click when it is added.
export default indicator({
  name: "Anchored VWAP",
  pane: "price",
  inputs: {
    start: input.time(undefined, { title: "Anchor", confirm: true }),
    anchor: input.anchor("time", { at: "start" }),
  },
  plots: { vwap: plot.line({ title: "VWAP" }) },
  setup: () => ({ pv: 0, v: 0, started: false }),
  next(bar, s, { inputs }) {
    if (inputs.anchor.starts) {
      s.pv = 0;
      s.v = 0;
      s.started = true;
    }
    if (!s.started) return { vwap: NaN };
    s.pv += bar.hlc3 * bar.volume;
    s.v += bar.volume;
    return { vwap: s.pv / s.v };
  },
});
