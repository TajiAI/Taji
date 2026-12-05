// The kernel's book figures over a scene's fills where the scene states none, in the kernel's shapes: an account's round
// trips flat to flat at average cost and their analytics (`taji_trading::trades`), a fill's `basis_at_close`, an order's
// `avg_fill_price` and `fees`. Floats to 12 significant digits: the fake kernel's arithmetic, not the kernel's decimals.
import { spell, type KernelInstrument } from "@taji/kit/chart/instrument";

type Fill = {
  id: string | null;
  execution_id?: string | null;
  instrument: KernelInstrument;
  leg?: { role: string } | null;
  side: string;
  qty: string;
  price: string;
  at: number;
  fee: string | null;
  realized: string | null;
  closed?: string | null;
  basis_at_close?: string | null;
};
type Trip = {
  id: string;
  symbol: string;
  instrument: KernelInstrument;
  side: "long" | "short";
  desk_id: null;
  qty: string;
  entry_price: string | null;
  exit_price: string | null;
  opened_at: number | null;
  closed_at: number | null;
  last_at: number;
  pnl: string | null;
  fees: string | null;
  return_pct: string | null;
  fills: string[];
};

const text = (x: number) => String(Number(x.toPrecision(12)));
type Side = { qty: number; cost: number; priced: boolean };
const side = (): Side => ({ qty: 0, cost: 0, priced: true });
const add = (s: Side, qty: number, price: number | null) => {
  s.qty += qty;
  if (price === null) s.priced = false;
  else s.cost += price * qty;
};
const avg = (s: Side) => (s.priced && s.qty !== 0 ? s.cost / s.qty : null);

/** Each fill with its `basis_at_close`, and the round trips in the order each opened. A close with no lot open closes one older than the journal. */
function fold(fills: Fill[]): { fills: Fill[]; trips: Trip[] } {
  type Open = { trip: Trip; entry: Side; exit: Side; pnl: number | null; broken: boolean; shares: Map<string, number> };
  const open = new Map<string, Open>();
  const done: Open[] = [];
  const net = new Map<string, number>();
  const seed = (fill: Fill) => `seed:${spell(fill.instrument)}:${fill.at}`;
  const start = (fill: Fill, n: number, price: number | null, id = fill.execution_id ?? seed(fill)): Open => {
    const entry = side();
    add(entry, Math.abs(n), price);
    const x = fill.execution_id ?? null;
    return {
      trip: {
        id,
        symbol: spell(fill.instrument),
        instrument: fill.instrument,
        side: n < 0 ? "short" : "long",
        desk_id: null,
        qty: "0",
        entry_price: null,
        exit_price: null,
        opened_at: price === null ? null : fill.at,
        closed_at: null,
        last_at: fill.at,
        pnl: null,
        fees: null,
        return_pct: null,
        fills: x ? [x] : [],
      },
      entry,
      exit: side(),
      pnl: null,
      broken: false,
      shares: new Map(),
    };
  };
  const out = [...fills]
    .sort((a, b) => a.at - b.at)
    .map((fill) => {
      const key = JSON.stringify(fill.instrument);
      const signed = (fill.side.toLowerCase() === "buy" ? 1 : -1) * Number(fill.qty);
      const closes = fill.closed != null || fill.realized !== null;
      // A close against nothing held: the lot predates the journal.
      const before = net.get(key) || (closes ? -signed : 0);
      const after = before + signed;
      net.set(key, after);
      const x = fill.execution_id ?? null;
      const price = Number(fill.price);
      let basis: number | null = null;
      const held = open.get(key);
      if (held) {
        held.trip.last_at = fill.at;
        if (x) held.trip.fills.push(x);
      }
      const flips = before !== 0 && after !== 0 && Math.sign(before) !== Math.sign(after);
      if (before !== 0) {
        // The older lot's trade, as the kernel's seed opens it: no price, no fill of its own.
        const trade = held ?? start(fill, before, null, seed(fill));
        open.set(key, trade);
        if (!flips && Math.abs(after) > Math.abs(before)) add(trade.entry, Math.abs(after) - Math.abs(before), price);
        else {
          basis = avg(trade.entry);
          add(trade.exit, flips ? Math.abs(before) : Math.abs(before) - Math.abs(after), price);
          if (fill.realized !== null && !trade.broken) trade.pnl = (trade.pnl ?? 0) + Number(fill.realized);
          else trade.broken = true;
        }
        if (after === 0 || flips) {
          open.delete(key);
          trade.trip.closed_at = fill.at;
          if (flips && x) trade.shares.set(x, Math.abs(before) / (Math.abs(before) + Math.abs(after)));
          done.push(trade);
        }
      }
      if (after !== 0 && (before === 0 || flips)) {
        const next = start(fill, after, price);
        if (flips && x) next.shares.set(x, Math.abs(after) / (Math.abs(before) + Math.abs(after)));
        open.set(key, next);
      }
      return { ...fill, basis_at_close: fill.basis_at_close !== undefined ? fill.basis_at_close : basis === null ? null : text(basis) };
    });
  done.push(...open.values());
  const fee = new Map(out.flatMap((f) => (f.execution_id && f.fee !== null ? [[f.execution_id, Number(f.fee)] as const] : [])));
  const trips = done.map(({ trip, entry, exit, pnl, broken, shares }) => {
    const [a, b] = [avg(entry), avg(exit)];
    const fees = trip.fills.flatMap((x) => (fee.has(x) ? [fee.get(x)! * (shares.get(x) ?? 1)] : []));
    const pct = a !== null && b !== null && a !== 0 ? ((b - a) / a) * 100 * (trip.side === "short" ? -1 : 1) : null;
    return {
      ...trip,
      qty: text(entry.qty),
      entry_price: a === null ? null : text(a),
      exit_price: b === null ? null : text(b),
      // None while nothing has closed, as the kernel's `Option`.
      pnl: broken || pnl === null ? null : text(pnl),
      fees: fees.length ? text(fees.reduce((s, f) => s + f, 0)) : null,
      return_pct: pct === null ? null : text(pct),
    };
  });
  return { fills: out, trips };
}

/** `analytics` over the closed trips, as `taji_trading::trades::analytics` states it. */
function analytics(trips: Trip[]) {
  const closed = trips.filter((t) => t.closed_at !== null);
  const priced = closed.filter((t) => t.pnl !== null).sort((a, b) => a.closed_at! - b.closed_at!);
  const pnl = priced.map((t) => Number(t.pnl));
  const wins = pnl.filter((p) => p > 0);
  const losses = pnl.filter((p) => p < 0);
  const sum = (xs: number[]) => xs.reduce((s, x) => s + x, 0);
  const [gross_profit, gross_loss] = [sum(wins), sum(losses)];
  const fees = priced.filter((t) => t.fees !== null).map((t) => Number(t.fees));
  const curve: { at: number; pnl: string }[] = [];
  const drawdowns: { peak_at: number | null; trough_at: number; recovered_at: number | null; depth: string }[] = [];
  let [total, peak, peakAt, trough] = [0, 0, null as number | null, null as [number, number] | null];
  for (const t of priced) {
    total += Number(t.pnl);
    curve.push({ at: t.closed_at!, pnl: text(total) });
    if (total >= peak) {
      if (trough) drawdowns.push({ peak_at: peakAt, trough_at: trough[1], recovered_at: t.closed_at, depth: text(peak - trough[0]) });
      [trough, peak, peakAt] = [null, total, t.closed_at];
    } else if (!trough || total < trough[0]) trough = [total, t.closed_at!];
  }
  if (trough) drawdowns.push({ peak_at: peakAt, trough_at: trough[1], recovered_at: null, depth: text(peak - trough[0]) });
  const n = priced.length;
  return {
    trades: n,
    wins: wins.length,
    losses: losses.length,
    unpriced: closed.length - n,
    win_rate: n === 0 ? null : text((wins.length * 100) / n),
    gross_profit: text(gross_profit),
    gross_loss: text(gross_loss),
    net: text(gross_profit + gross_loss),
    fees: fees.length ? text(sum(fees)) : null,
    profit_factor: gross_loss === 0 ? null : text(gross_profit / -gross_loss),
    expectancy: n === 0 ? null : text((gross_profit + gross_loss) / n),
    reward_risk: wins.length && losses.length ? text(gross_profit / wins.length / (-gross_loss / losses.length)) : null,
    max_drawdown: n === 0 ? null : text(Math.max(0, ...drawdowns.map((d) => Number(d.depth)))),
    curve,
    drawdowns,
  };
}

const TRADING = /^trading\/([^/]+)\/(trades|analytics|fills|orders(?:\/[^/]+)?)$/;

/** An order of ours with the price and fees its fills state, where the scene states none. */
function priced(row: unknown, fills: Fill[]): unknown {
  const order = row as Record<string, unknown> | null;
  if (!order || typeof order.intent_id !== "string" || "avg_fill_price" in order) return row;
  const own = fills.filter((f) => f.id === order.intent_id);
  const entries = own.filter((f) => !f.leg || f.leg.role === "entry");
  const qty = entries.reduce((s, f) => s + Number(f.qty), 0);
  // A spread's legs have no one price: the kernel answers null across instruments.
  const one = entries.every((f) => JSON.stringify(f.instrument) === JSON.stringify(entries[0]!.instrument));
  const fees = own.filter((f) => f.fee !== null).map((f) => Number(f.fee));
  return {
    ...order,
    avg_fill_price: qty > 0 && one ? text(entries.reduce((s, f) => s + Number(f.qty) * Number(f.price), 0) / qty) : null,
    fees: fees.length ? text(fees.reduce((s, f) => s + f, 0)) : null,
  };
}

/** An account's `orders` list as the kernel answers it, working set or not: `{rows, rows_total}`; a scene states the bare list. */
export function orderListed(at: string, found: unknown): unknown {
  return /^trading\/[^/]+\/orders$/.test(at) && Array.isArray(found) ? { rows: found, rows_total: found.length } : found;
}

/**
 * The answer at a trading path the kernel derives: `found` as the scene holds it with the kernel's fields added, or for
 * `trades` and `analytics` the scene states none of, the fold over its fills. Anything else is `found`.
 */
export function book(at: string, query: string, found: unknown, fillsOf: (account: string) => unknown): unknown {
  const match = TRADING.exec(at);
  if (!match) return found;
  const fills = fillsOf(match[1]!);
  if (!Array.isArray(fills)) return found;
  const node = match[2]!;
  if (node === "fills") return found === undefined ? found : fold(found as Fill[]).fills;
  if (node.startsWith("orders")) {
    if (found === undefined || query.includes("working")) return Array.isArray(found) ? found.map((row) => priced(row, fills)) : found;
    if (Array.isArray(found)) return found.map((row) => priced(row, fills));
    const list = found as { rows?: unknown[] };
    return Array.isArray(list.rows) ? { ...list, rows: list.rows.map((row) => priced(row, fills)) } : priced(found, fills);
  }
  if (found !== undefined) return found;
  const trips = fold(fills as Fill[]).trips;
  if (node === "analytics") return analytics(trips);
  const rows = [...trips].sort((a, b) => b.last_at - a.last_at);
  return { rows, rows_total: rows.length };
}
