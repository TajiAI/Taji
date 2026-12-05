import { data, indicator, plot } from "@taji/indicators";

// 0 at the 52-week low of IV, 100 at the high; a daily row is held until the next session's.
export default indicator({
  name: "IV rank",
  pane: "own",
  data: { row: data.product("statistics", { stat: "iv_rank" }) },
  plots: { rank: plot.step({ title: "IV rank", color: "#2962ff", unit: "percent" }) },
  setup: () => ({}),
  next(_bar, _s, { data: feed }) {
    return { rank: feed.row.last.price };
  },
});
