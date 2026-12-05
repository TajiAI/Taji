import { fill, indicator, plot } from "@taji/indicators";

// Every plot kind and two fills over the bar's own prices, all near the price so the scale stays on the bars. Each painted
// plot and the painted fill take slot 0 on a bar closing at or above its open, else 1; the breaking kinds gap every fifth bar.
const UP_DOWN = ["#26a69a", "#ef5350"] as const;

export default indicator({
  name: "Every kind",
  pane: "price",
  plots: {
    close: plot.line({ colors: UP_DOWN }),
    high_br: plot.line_breaks(),
    open_step: plot.step(),
    low_step: plot.step_breaks(),
    mid_step: plot.step_diamonds(),
    range: plot.histogram(),
    high_x: plot.cross(),
    low_area: plot.area(),
    low_area_br: plot.area_breaks(),
    body: plot.columns(),
    mid: plot.circles(),
    mark: plot.char("▲", { at: "below", colors: UP_DOWN }),
    move: plot.arrow({ colors: UP_DOWN }),
    candle: plot.candle({ colors: UP_DOWN }),
    ohlc: plot.bar(),
    bg: plot.bgcolor({ colors: ["#26a69a1a", "#ef53501a"] }),
    tint: plot.barcolor({ colors: ["#2962ff", "#ff9800"] }),
  },
  fills: {
    spread: fill("close", "open_step", { colors: UP_DOWN, alpha: 0.2 }),
    floor: fill("low_area", 0, { color: "#2962ff", alpha: 0.1 }),
  },
  setup: () => ({}),
  next(bar, _s, { ctx }) {
    const slot = bar.close >= bar.open ? 0 : 1;
    const gap = ctx.index % 5 === 4;
    const ohlc = { open: bar.open, high: bar.high, low: bar.low, close: bar.close };
    return {
      close: bar.close,
      high_br: gap ? NaN : bar.high,
      open_step: bar.open,
      low_step: gap ? NaN : bar.low,
      mid_step: bar.hl2,
      range: bar.low,
      high_x: bar.high,
      low_area: bar.low,
      low_area_br: gap ? NaN : bar.low,
      body: slot === 0 ? bar.low : NaN,
      mid: bar.hl2,
      mark: bar.low,
      move: bar.close - bar.open,
      candle: ohlc,
      ohlc,
      bg: 1,
      tint: slot === 0 ? 1 : NaN,
      colors: { close: slot, mark: slot, move: slot, candle: slot, bg: slot, tint: slot, spread: slot },
    };
  },
});
