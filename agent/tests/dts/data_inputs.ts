import { data, indicator, input } from "@taji/indicators";

export default indicator({
  name: "data inputs",
  pane: "own",
  inputs: { src: input.source("close"), anchor: input.anchor("week"), tf: input.interval("D") },
  data: ({ inputs }) => ({
    h: data.bars({ interval: inputs.anchor === "month" ? "M" : inputs.src === "volume" ? "W" : inputs.tf }),
  }),
  plots: {},
  setup: () => ({}),
  next() {},
});
