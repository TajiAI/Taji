// The kernel's ticket figures over a draft's pairs, for the fake kernel: `taji_trading`'s `exit_by`, `reward_risk` and
// `next_pair_qty` (`prices.pairs[]` `take_by`/`stop_by`/`reward_risk`, `prices.next_pair_qty`, `prices.defaults`), so a fixture states
// what the real face would.
import type { ExitBy, PricedPair, TicketNode } from "@taji/kit/trade/ticket";

/** What an exit is measured against: the symbol's tick and dollars per point, the account's equity; null where unknown. */
export type Funds = { tick: number | null; perPoint: number | null; equity: number | null };

/** An equity on a paper account holding `equity`: a cent tick, a dollar a point. */
export const shares = (equity: number | null): Funds => ({ tick: 0.01, perPoint: 1, equity });

const two = (n: number) => n.toFixed(2);

function by(at: number, anchor: number, qty: number, funds: Funds): ExitBy {
  const ticks = funds.tick === null ? null : Math.abs(Math.round((at - anchor) / funds.tick));
  const away = ticks === null ? Math.abs(at - anchor) : ticks * funds.tick!;
  const usd = funds.perPoint === null ? null : away * qty * funds.perPoint;
  return {
    ticks: ticks === null ? null : String(ticks),
    pct: anchor === 0 ? null : two((away * 100) / anchor),
    usd: usd === null ? null : two(usd),
    balance_pct: usd === null || !funds.equity ? null : two((usd * 100) / funds.equity),
  };
}

/** An exit as `draft/edit` takes it, a price or `{unit, value}` off `anchor`, priced as the kernel's `exit_from` does: whole
 *  ticks, a take's the nearest and a stop's floored; money over `qty`. */
export function exitPrice(at: string | { unit: string; value: string }, leg: "take" | "stop", anchor: number, side: "Buy" | "Sell", qty: number, funds: Funds): string {
  if (typeof at === "string") return at;
  const tick = funds.tick!;
  const value = Number(at.value);
  const usd = at.unit === "usd" ? value : at.unit === "balance_pct" ? (value * funds.equity!) / 100 : null;
  const ticks = usd !== null ? usd / (qty * funds.perPoint! * tick) : at.unit === "pct" ? (anchor * value) / 100 / tick : value;
  const whole = leg === "stop" ? Math.floor(ticks) : Math.round(ticks);
  const up = (side === "Buy") === (leg === "take");
  return (anchor + (up ? whole : -whole) * tick).toFixed(2);
}

/** `pairs` off `anchor` with their figures, the share one more pair would take of the draft's `qty`, and the 75- and
 *  25-tick default exits on `side` with their distances over the whole `qty` (none without a tick). */
export function priced(
  anchor: number,
  pairs: { take: string | null; stop: string; qty: string }[],
  qty: number,
  funds: Funds,
  side: "Buy" | "Sell" = "Buy",
): Pick<TicketNode["prices"], "pairs" | "next_pair_qty" | "defaults"> {
  const rows: PricedPair[] = pairs.map((pair) => {
    const [take, stop] = [pair.take === null ? null : Number(pair.take), Number(pair.stop)];
    const risk = Math.abs(anchor - stop);
    return {
      ...pair,
      reward_risk: take === null || risk === 0 ? null : two(Math.abs(take - anchor) / risk),
      take_by: take === null ? null : by(take, anchor, Number(pair.qty), funds),
      stop_by: by(stop, anchor, Number(pair.qty), funds),
    };
  });
  const off = (ticks: number) => anchor + (side === "Buy" ? ticks : -ticks) * funds.tick!;
  const defaults =
    funds.tick === null
      ? null
      : { take: off(75).toFixed(2), stop: off(-25).toFixed(2), take_by: by(off(75), anchor, qty, funds), stop_by: by(off(-25), anchor, qty, funds) };
  return { pairs: rows, next_pair_qty: String(pairs.length === 0 ? qty : Math.floor(qty / (pairs.length + 1))), defaults };
}
