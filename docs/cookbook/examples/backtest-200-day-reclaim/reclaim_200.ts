import { card, indicator, input, plot, ta } from "@taji/indicators";

export default indicator({
  name: "200-day reclaim",
  pane: "own",
  inputs: { length: input.int(200, { min: 1 }), hold: input.int(20, { min: 1 }) },
  plots: {
    ret: plot.columns({ title: "Trade return %", unit: "percent", colors: ["#f23645", "#089981"] }),
    avg_return: plot.line({ title: "Average return %", unit: "percent", color: "#ff9800", width: 2 }),
    zero: plot.line({ title: "Zero", unit: "percent", color: "#787b86" }),
  },
  setup: ({ inputs }) => ({
    average: ta.sma(inputs.length),
    reclaim: ta.crossUp(),
    open: [] as { index: number; entry: number }[],
    trades: 0,
    wins: 0,
    total: 0,
  }),
  next(bar, s, { inputs, ctx }) {
    const average = s.average.next(bar.close);
    if (s.reclaim.next(bar.close, average)) s.open.push({ index: ctx.index, entry: bar.close });
    let ret = NaN;
    if (s.open.length > 0 && ctx.index - s.open[0].index === inputs.hold) {
      ret = (bar.close / s.open.shift()!.entry - 1) * 100;
      s.trades += 1;
      if (ret > 0) s.wins += 1;
      s.total += ret;
    }
    const avg_return = s.trades > 0 ? s.total / s.trades : NaN;
    if (ctx.last) {
      card("top_left", {
        caption: `buy the close above its ${inputs.length}-bar average, sell ${inputs.hold} bars later`,
        values: [
          { label: "Trades", value: s.trades, unit: "count" },
          { label: "Wins", value: s.wins, unit: "count" },
          { label: "Win rate", value: (100 * s.wins) / s.trades, unit: "percent" },
          { label: "Avg return", value: avg_return, unit: "percent", signed: true },
          { label: "Bars tested", value: ctx.index + 1, unit: "count" },
        ],
      });
    }
    return { ret, avg_return, zero: 0, colors: { ret: ret > 0 ? 1 : 0 } };
  },
});
