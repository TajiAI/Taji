import { bars, data, indicator, input, series } from "@taji/indicators";
import type { Unit } from "@taji/indicators";

const LENSES = ["gamma", "delta", "vanna", "charm", "vega", "iv_oi", "oi"] as const;
const EXPIRIES = ["all", "0dte", "week", "month", "front", "to_friday", "to_next_friday", "to_opex", "to_next_opex", "to_q_opex"] as const;

// Days since 1970-01-01 of a `yyyymmdd` date (Hinnant's days_from_civil).
function dayNumber(ymd: number): number {
  const m = Math.floor(ymd / 100) % 100;
  const y = Math.floor(ymd / 10000) - (m <= 2 ? 1 : 0);
  const era = Math.floor(y / 400);
  const yoe = y - era * 400;
  const doy = Math.floor((153 * (m > 2 ? m - 3 : m + 9) + 2) / 5) + (ymd % 100) - 1;
  return era * 146097 + yoe * 365 + Math.floor(yoe / 4) - Math.floor(yoe / 100) + doy - 719468;
}

export default indicator({
  name: "GEX by expiry",
  pane: "own",
  inputs: {
    lens: input.choice("gamma", { options: LENSES }),
    expiries: input.choice("all", { options: EXPIRIES }),
    units: input.choice("usd", { options: ["usd", "underlying"] }),
  },
  data: ({ inputs }) => ({
    gex: data.product("taji-gex.expiries", { lens: inputs.lens, expiries: inputs.expiries, units: inputs.units }),
  }),
  setup: () => ({}),
  next(bar, _s, { inputs, data: feed, ctx }) {
    const { expiry, net } = feed.gex.last;
    // The panel is the last call's, so only the last bar draws it.
    if (!ctx.last || !expiry || !net) return;
    const unit: Unit = inputs.lens === "oi" || inputs.lens === "iv_oi" ? "count" : inputs.units === "usd" ? "usd" : "shares";
    const today = dayNumber(bar.session.date);
    const categories = [];
    for (let i = 0; i < Math.min(expiry.length, 50); i++) {
      // An expiry falls 13:00 to 16:15 New York, the same date at UTC-4 and UTC-5, so -5 h reads its date.
      const at = expiry[i] - 5 * 3600;
      const days = Math.floor(at / 86400) - today;
      categories.push({
        label: series.format("{0,date,MMM d}", at * 1000),
        sub: days === 0 ? "0DTE" : `${days}d`,
        value: net[i],
      });
    }
    bars({ categories, unit, signed: true, estimate: true });
  },
});
