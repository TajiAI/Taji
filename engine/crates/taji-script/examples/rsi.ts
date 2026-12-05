import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "RSI",
  pane: "own",
  inputs: { length: input.int(14, { min: 2 }) },
  plots: { rsi: plot.line(), levels: plot.levels([30, 70]) },
  setup: ({ inputs }) => ({ change: ta.change(1), up: ta.rma(inputs.length), down: ta.rma(inputs.length) }),
  next(bar, s) {
    const d: number = s.change.next(bar.close);
    // Math.max keeps NaN, so the first bar feeds neither average.
    const up: number = s.up.next(Math.max(d, 0));
    const down: number = s.down.next(Math.max(-d, 0));
    // A side saturates under 1e-10, down side first.
    const rsi = down <= 1e-10 ? 100 : up <= 1e-10 ? 0 : 100 - 100 / (1 + up / down);
    return { rsi };
  },
});
