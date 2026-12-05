// A type test, checked by `tsc -p tsconfig.json` alone: each `@ts-expect-error` fails it if the typing falls back to open records.
import { data, indicator, plot } from "@taji/indicators";

indicator({
  name: "products type test",
  pane: "own",
  plots: { v: plot.line() },
  data: () => ({
    gex: data.product("taji-gex.levels", { lens: "vanna", rate_pct: 3 }),
    strikes: data.product("taji-gex.strikes"),
    // @ts-expect-error: `lens` has no value "bogus"
    bad: data.product("taji-gex.levels", { lens: "bogus" }),
    // @ts-expect-error: `taji-gex.levels` takes no word `nope`
    extra: data.product("taji-gex.levels", { nope: 1 }),
    // A product no file types stays open.
    trades: data.product("trades", { anything: 1 }),
  }),
  setup: () => ({}),
  next(_bar, _s, { data: feed }) {
    const net: number = feed.gex.last.net;
    const price: Float64Array | null = feed.strikes.rows[0].price;
    // @ts-expect-error: `nett` is not a column of `taji-gex.levels`
    feed.gex.last.nett;
    // @ts-expect-error: `net` is a number, not a list
    const list: Float64Array | null = feed.gex.last.net;
    const open: number | boolean | Float64Array | null = feed.trades.last.anything;
    return { v: net + (price ? 1 : 0) + (list ? 1 : 0) + (open ? 1 : 0) };
  },
});
