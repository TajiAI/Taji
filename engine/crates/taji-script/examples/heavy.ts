import { indicator, input, plot, ta } from "@taji/indicators";

// RSI plus about 4 KB of plain state, which every tick restores: the perf harness's heaviest script.
export default indicator({
  name: "RSI heavy",
  pane: "own",
  inputs: { length: input.int(14, { min: 2 }) },
  plots: { rsi: plot.line() },
  setup: ({ inputs }) => ({
    change: ta.change(1),
    up: ta.rma(inputs.length),
    down: ta.rma(inputs.length),
    n: 0,
    last: 0,
    tag: "rsi",
    closes: Array.from({ length: 450 }, (_, i) => i * 1.5 + 0.1),
  }),
  next(bar, s) {
    const d: number = s.change.next(bar.close);
    const up: number = s.up.next(Math.max(d, 0));
    const down: number = s.down.next(Math.max(-d, 0));
    s.closes[s.n % 450] = bar.close;
    s.n += 1;
    s.last = bar.close;
    return { rsi: down <= 1e-10 ? 100 : up <= 1e-10 ? 0 : 100 - 100 / (1 + up / down) };
  },
});
