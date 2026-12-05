import { indicator, plot } from "@taji/indicators";

let prev = NaN;

export default indicator({
  name: "Leaky change",
  pane: "own",
  plots: { change: plot.line({ title: "Change %" }) },
  setup: () => {
    prev = NaN;
    return {};
  },
  next(bar) {
    const change = (bar.close / prev - 1) * 100;
    prev = bar.close;
    return { change };
  },
});
