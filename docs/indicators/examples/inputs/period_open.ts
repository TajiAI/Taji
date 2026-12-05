import { indicator, input, plot } from "@taji/indicators";

export default indicator({
  name: "Period open",
  pane: "price",
  inputs: {
    period: input.anchor("month"),
    src: input.source("open"),
  },
  plots: { start: plot.step({ title: "Period open" }) },
  setup: () => ({ start: NaN }),
  next(_bar, s, { inputs }) {
    if (inputs.period.starts) s.start = inputs.src;
    return { start: s.start };
  },
});
