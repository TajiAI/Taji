// The trading panel's Balance history and Activity log off the wire's orders and
// fills, and the Performance scale, in the sentence forms.
import { priceStep } from "@taji/kit/chart/steps";
import { spell } from "@taji/kit/chart/instrument";
import { fixed, positionName, price, qty } from "@taji/kit/book/rows";
import { order, type Fill, type Order } from "@taji/kit/book/trades";

/** A price as the sentences print it: two decimals at least, never grouped. */
const plain = (text: string) => price(text).replace(/,/g, "");

/** One realised close: the Balance history row, the balance before and after it unknown to the kernel. */
export type Close = { at: number; realized: string; action: string };

/** Each fill that booked a realized P&L, newest first. */
export function closes(fills: Fill[]): Close[] {
  return fills
    .filter((fill): fill is Fill & { realized: string } => fill.realized !== null)
    .map((fill) => {
      const long = fill.side.toLowerCase() === "sell";
      const closed = fill.closed ?? fill.qty;
      let action = `Close ${long ? "long" : "short"} position for symbol ${positionName(spell(fill.instrument))} at price ${plain(fill.price)} for ${qty(closed)} units.`;
      // The average cost the close met and its point value, as the kernel states them.
      if (fill.basis_at_close != null && fill.multiplier != null)
        action += ` Position AVG Price was ${fixed(fill.basis_at_close, 6)}, currency: USD, rate: 1.000000, point value: ${fixed(fill.multiplier, 6)}`;
      return { at: fill.at, realized: fill.realized, action };
    })
    // The wire lists fills oldest first, so within one second the later one is last.
    .reverse()
    .sort((a, b) => b.at - a.at);
}

/** An order of ours as the Activity log reads it: its row, the price its call asked, and the venue's dated answers. */
export type Logged = Order & { asked: string | null; acked: number | null; replaced: number[]; ended: number | null };

export function logged(o: Order, row: Record<string, unknown>): Logged {
  // The intent's own price, before any replace moved it.
  const intent = order({ ...row, limit_now: null, stop_now: null, price_now: null });
  return {
    ...o,
    asked: intent.type === "Limit" ? intent.limit : intent.type === "Stop" ? intent.stop : null,
    acked: typeof row.acked_utc === "number" ? row.acked_utc : null,
    replaced: Array.isArray(row.replaced_utc) ? row.replaced_utc.filter((t): t is number => typeof t === "number") : [],
    ended: typeof row.ended_utc === "number" ? row.ended_utc : null,
  };
}

export type Line = { at: number; text: string };

/**
 * The account's order events, newest first: each place's call, ack, modifications, executions and cancel, and each
 * execution of an order not ours. Within one second the later event comes first, an order's lines kept together.
 */
export function activity(orders: Logged[], fills: Fill[]): Line[] {
  const lines: (Line & { n: number })[] = [];
  const add = (at: number | null, text: string) => at !== null && lines.push({ at, text, n: lines.length });
  const executed = (fill: Fill) =>
    add(fill.at, `Order ${fill.id ?? fill.order_id} for symbol ${positionName(spell(fill.instrument))} has been executed at price ${plain(fill.price)} for ${qty(fill.qty)} units`);
  const byTime = fills.toSorted((a, b) => a.at - b.at);
  // Grouped by order once, not filtered per order.
  const byOrder = Map.groupBy(byTime, (fill) => fill.id);
  // An intent id is a UUIDv7, time-ordered, so it breaks a tie in `at`'s seconds.
  const ours = orders.filter((o) => !o.venueHeld).sort((a, b) => (a.at ?? 0) - (b.at ?? 0) || (a.key < b.key ? -1 : 1));
  const keys = new Set(ours.map((o) => o.key));
  for (const o of ours) {
    if (o.symbol !== "?")
      add(o.at, `Call to place ${o.type === "OCO" ? o.type : o.type.toLowerCase()} order to ${o.side.toLowerCase()} ${qty(o.qty)} units of symbol ${positionName(o.symbol)}${o.asked ? ` at price ${plain(o.asked)}` : ""}`);
    add(o.acked, `Order ${o.key} successfully placed`);
    for (const at of o.replaced) add(at, `Order ${o.key} modification confirmed`);
    byOrder.get(o.key)?.forEach(executed);
    if (o.status === "cancelled") add(o.ended, `Order ${o.key} successfully cancelled`);
  }
  byTime.filter((fill) => fill.id === null || !keys.has(fill.id)).forEach(executed);
  return lines.sort((a, b) => b.at - a.at || b.n - a.n).map(({ at, text }) => ({ at, text }));
}

/** The orders reads' cut: the rows held against the total the kernel counted before its cap; null where nothing was cut. */
export function ordersCut(nodes: unknown[]): { shown: number; total: number } | null {
  let shown = 0;
  let total = 0;
  for (const node of nodes as ({ rows?: unknown[]; rows_total?: number } | null | undefined)[]) {
    shown += node?.rows?.length ?? 0;
    total += node?.rows_total ?? 0;
  }
  return total > shown ? { shown, total } : null;
}

/** The Performance scale's labels over `lo`–`hi` drawn `h` px tall, top first, on the price axis's step. */
export function perfTicks(lo: number, hi: number, h: number): number[] {
  const step = priceStep(lo, hi, h);
  const ticks: number[] = [];
  for (let k = Math.floor(hi / step); k * step >= lo; k--) ticks.push(Number((k * step).toPrecision(12)) || 0);
  return ticks;
}
