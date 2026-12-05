import { data, indicator, input, plot } from "@taji/indicators";

// Input, data and plot names share one namespace, so the input `hv` leaves the HV plot `hist`.
// Statistics rows state IV and HV as fractions; the pane plots percent. A daily row is held until the next session's.
export default indicator({
  name: "Implied volatility",
  pane: "own",
  inputs: { hv: input.bool(true, { title: "Historical volatility" }) },
  data: {
    iv_row: data.product("statistics", { stat: "iv" }),
    hv_row: data.product("statistics", { stat: "hv" }),
  },
  plots: {
    iv: plot.step({ title: "IV", color: "#2962ff", unit: "percent" }),
    hist: plot.step({ title: "HV", color: "#ff9800", unit: "percent" }),
  },
  setup: () => ({}),
  next(_bar, _s, { inputs, data: feed }) {
    return { iv: feed.iv_row.last.price * 100, hist: inputs.hv ? feed.hv_row.last.price * 100 : NaN };
  },
});
