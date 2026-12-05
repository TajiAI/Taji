import { data, indicator, input, plot } from "@taji/indicators";

export default indicator({
  name: "Cumulative delta",
  pane: "own",
  inputs: {
    session: input.anchor("session"),
  },
  data: {
    flow: data.product("taji-orderflow.delta"),
  },
  plots: {
    cvd: plot.line({ title: "CVD", unit: "count" }),
  },
  setup: () => ({ sum: 0 }),
  next(_bar, s, { inputs, data: feed }) {
    if (inputs.session.starts) s.sum = 0;
    for (const row of feed.flow.rows) s.sum += row.delta;
    return { cvd: s.sum };
  },
});
