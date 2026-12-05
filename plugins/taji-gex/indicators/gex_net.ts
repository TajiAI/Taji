import { card, data, indicator, input, plot } from "@taji/indicators";
import type { Unit } from "@taji/indicators";

const LENSES = ["gamma", "delta", "vanna", "charm", "vega", "iv_oi", "oi"] as const;
const EXPIRIES = ["all", "0dte", "week", "month", "front", "to_friday", "to_next_friday", "to_opex", "to_next_opex", "to_q_opex"] as const;

const NAMES = { gamma: "gamma", delta: "delta", vanna: "vanna", charm: "charm", vega: "vega", iv_oi: "IV x OI", oi: "OI" };
const PER = { gamma: "per 1% move", delta: "of delta", vanna: "per unit of IV", charm: "per calendar day", vega: "per vol point", iv_oi: "IV x contracts", oi: "contracts" };

export default indicator({
  name: "GEX net",
  pane: "own",
  inputs: {
    lens: input.choice("gamma", { options: LENSES }),
    expiries: input.choice("all", { options: EXPIRIES }),
    units: input.choice("usd", { options: ["usd", "underlying"] }),
  },
  data: ({ inputs }) => ({
    gex: data.product("taji-gex.levels", { lens: inputs.lens, expiries: inputs.expiries, units: inputs.units }),
  }),
  plots: { net: plot.line({ title: "Net", unit: "usd" }), zero: plot.levels([0]) },
  setup: () => ({}),
  next(_bar, _s, { inputs, data: feed, ctx }) {
    const row = feed.gex.last;
    const net = row.net;
    if (ctx.last) {
      const lens = inputs.lens;
      const count = lens === "oi" || lens === "iv_oi";
      // `underlying` restates the spot-scaled lenses in shares; vega is not one, so it stays in dollars.
      const usd = inputs.units === "usd" || lens === "vega";
      const unit: Unit = count ? "count" : usd ? "usd" : "shares";
      // After the close the last bar can predate every held snapshot: say so rather than show bare dashes.
      const caption = Number.isNaN(net)
        ? "no chain snapshot at or before the last bar"
        : count ? PER[lens] : `${usd ? "USD" : "shares"} ${PER[lens]}`;
      const name = NAMES[lens];
      const pill =
        net > 0 ? { text: `Long ${name}`, tone: "positive" as const }
        : net < 0 ? { text: `Short ${name}`, tone: "negative" as const }
        : { text: name, tone: "neutral" as const };
      card("top_left", {
        pill,
        caption,
        estimate: true,
        values: [
          { label: "Net", value: net, unit, signed: true },
          { label: "Same-day", value: row.same_day, unit, signed: true },
          { label: "Calls", value: row.calls, unit, signed: true },
          { label: "Puts", value: row.puts, unit, signed: true },
          { label: "Magnet", value: row.magnet, unit: "price" },
          { label: "Flip", value: row.flip, unit: "price" },
          { label: "Above spot", value: row.above_spot, unit, signed: true },
          { label: "Below spot", value: row.below_spot, unit, signed: true },
        ],
      });
    }
    return { net };
  },
});
