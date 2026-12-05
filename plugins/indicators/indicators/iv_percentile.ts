import { data, indicator, plot } from "@taji/indicators";

// The share of the past 252 sessions whose IV closed below the day's; a daily row is held until the next session's.
export default indicator({
  name: "IV percentile",
  pane: "own",
  data: { row: data.product("statistics", { stat: "iv_percentile" }) },
  plots: { percentile: plot.step({ title: "IV percentile", color: "#2962ff", unit: "percent" }) },
  setup: () => ({}),
  next(_bar, _s, { data: feed }) {
    return { percentile: feed.row.last.price };
  },
});
