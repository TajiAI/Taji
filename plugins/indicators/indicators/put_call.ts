import { data, indicator, input, plot } from "@taji/indicators";

export default indicator({
  name: "Put/call ratio",
  pane: "own",
  inputs: { basis: input.choice("volume", { options: ["volume", "open_interest"], title: "Basis" }) },
  data: ({ inputs }) => ({
    row: data.product("statistics", { stat: inputs.basis === "volume" ? "put_call_volume" : "put_call_oi" }),
  }),
  plots: { ratio: plot.step({ title: "P/C", color: "#ff9800", unit: "ratio" }), parity: plot.levels([1]) },
  setup: () => ({}),
  next(_bar, _s, { data: feed }) {
    return { ratio: feed.row.last.price };
  },
});
