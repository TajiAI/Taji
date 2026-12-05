import { indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "RSI MA cross",
  pane: "own",
  inputs: { length: input.int(14), ma_length: input.int(9) },
  plots: { rsi: plot.line(), ma: plot.line(), up: plot.marker({ shape: "triangle-up", at: "below" }) },
  setup: ({ inputs }) => ({ rsi: ta.rsi(inputs.length), ma: ta.sma(inputs.ma_length), up: ta.crossUp() }),
  next(bar, s) {
    const rsi: number = s.rsi.next(bar.close);
    const ma: number = s.ma.next(rsi);
    return { rsi, ma, up: s.up.next(rsi, ma) ? rsi : NaN };
  },
});
