import { color, fill, indicator, plot } from "@taji/indicators";

// Colours computed per bar: `pos` steps -1, 0, 1, 2, 3 by the bar's index, and `color.from_gradient` runs from red at 0 to
// half-clear blue at 2, so each five bars are below the bottom, at it, midway, at the top and above it.
const BOTTOM = color.rgb(255, 0, 0);
const TOP = color.new("#0000ff", 50);

export default indicator({
  name: "Gradient",
  pane: "own",
  plots: {
    pos: plot.line({ colors: "computed", width: 2 }),
    move: plot.columns({ colors: "computed" }),
  },
  fills: {
    under: fill("pos", -1, { colors: "computed" }),
  },
  setup: () => ({}),
  next(_bar, _s, { ctx }) {
    const pos = (ctx.index % 5) - 1;
    const c = color.from_gradient(pos, 0, 2, BOTTOM, TOP)!;
    return { pos, move: pos, colors: { pos: c, move: c, under: color.new(c, 80) } };
  },
});
