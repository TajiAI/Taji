import { data, indicator, input, plot } from "@taji/indicators";

// Cumulative Volume Delta from 1m intrabars: an intrabar's volume is
// buying when it closes above its open, selling below; on a tie, above or below the previous intrabar's close, else that
// intrabar's side. The sum restarts with each anchor period. A candle per chart bar: open the sum before the bar, high and
// low the running sum's extremes through it, close the sum after it; a bar with no intrabars reads open the sum and high, low
// and close na, drawing nothing.
export default indicator({
  name: "Cumulative Volume Delta",
  pane: "own",
  inputs: { anchor: input.anchor("session") },
  data: { ltf: data.bars({ interval: "1m" }) },
  plots: { cvd: plot.candle() },
  setup: () => ({ sum: 0, close: NaN, up: true }),
  next(_bar, s, { inputs, data }) {
    if (inputs.anchor.starts) s.sum = 0;
    const bars = data.ltf.intrabars;
    if (bars.length === 0) return { cvd: { open: s.sum, high: NaN, low: NaN, close: NaN } };
    const open = s.sum;
    let high = open;
    let low = open;
    for (let i = 0; i < bars.length; i++) {
      const b = bars[i];
      if (b.close > b.open) s.up = true;
      else if (b.close < b.open) s.up = false;
      else if (b.close > s.close) s.up = true;
      else if (b.close < s.close) s.up = false;
      s.sum += s.up ? b.volume : -b.volume;
      if (s.sum > high) high = s.sum;
      if (s.sum < low) low = s.sum;
      s.close = b.close;
    }
    return { cvd: { open, high, low, close: s.sum } };
  },
});
