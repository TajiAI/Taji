import { data, indicator, input, plot } from "@taji/indicators";

export default indicator({
  name: "toy put/call",
  pane: "own",
  inputs: {
    min_oi: input.int(0, { min: 0 }),
  },
  data: ({ inputs }) => ({
    levels: data.product("toy.levels", { min_oi: inputs.min_oi }),
  }),
  plots: {
    put_call: plot.line({ title: "Put/call", unit: "ratio" }),
    even: plot.levels([1]),
  },
  setup: () => ({}),
  next(_bar, _s, { data: feed }) {
    return { put_call: feed.levels.last.put_call };
  },
});
