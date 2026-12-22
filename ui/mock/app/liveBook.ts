// Four live accounts at four brokerages (IBKR, Robinhood, Schwab, Tradovate), each row's own nodes as the kernel serves
// them: the inputs the kernel's `trading-book.json` fixture was built from (`wire/book/tests.rs`'s `nodes()`), read back
// out of the kernel's book, its fills and its round trips, so a scene's book and its rows agree. The working orders are the
// scene's own: no orders fixture exists. Link rows in the kernel's order, which is its file order.
import book from "../../../engine/crates/taji/tests/fixtures/wire/trading-book.json";
import bookFills from "../../../engine/crates/taji/tests/fixtures/wire/trading-book-fills.json";
import bookTrades from "../../../engine/crates/taji/tests/fixtures/wire/trading-book-trades.json";
import capability from "../../../engine/crates/taji/tests/fixtures/wire/trading-capability.json";

type Tree = Record<string, unknown>;
export const LIVE_BOOK = book;
export const LIVE_FILLS = bookFills;
export const LIVE_TRADES = bookTrades;
export const [IBKR, ROBINHOOD, SCHWAB, TRADOVATE] = book.accounts.map((row) => row.id) as [string, string, string, string];

/** The order id of the venue stop the book holds under `account`'s `symbol` leg, so a working stop and the book's agree. */
const stopId = (account: string, symbol: string) => book.positions.find((p) => p.symbol === symbol)!.legs.find((leg) => leg.account === account)!.stops[0]!.order_id;

const LINK_KEYS = ["id", "brokerage", "live", "alias", "tail", "kind", "arm", "state", "bound", "reason", "classes", "approved", "allocated_usd"] as const;

/** The book's rows as `link.accounts` rows. */
export const liveRows = () =>
  book.accounts.map((row) => ({ ...Object.fromEntries(LINK_KEYS.map((key) => [key, structuredClone(row[key])])), record: row.brokerage, linked_at: "2026-11-01T14:00:00Z", settling: false, approvals: true, strategies: [] }));

/** A working order of ours on `account`, in the account node's shape. */
function working(account: string, id: string, at: number, instrument: unknown, side: "Buy" | "Sell", qty: string, entry: unknown, price: string, stop: boolean, source: unknown = "Human") {
  return {
    intent_id: id,
    at_utc: at,
    intent: { source, kind: { Order: { instrument, side, qty, entry, tif: "Gtc" } } },
    state: "Acked",
    line_state: "WORKING",
    filled_qty: "0",
    limit_now: stop ? null : price,
    stop_now: stop ? price : null,
    price_now: price,
    resting_qty: qty,
    held: null,
    answer: null,
    why: null,
    account,
    live: true,
    route_why: null,
  };
}

/** Each row's working orders: IBKR's AMD limit and NVDA stop, Schwab's seat stop under its AMD, Tradovate's MNQ stop. */
export function liveOrders(): Record<string, Record<string, unknown>[]> {
  const breakout = { Seat: { desk_id: "01994f5c-8f00-7000-8000-00000000cafe", name: "breakout" } };
  return {
    [IBKR]: [
      working(IBKR, "0199b7c4-0000-7000-8000-000000008820", 1793893400, { Equity: { symbol: "AMD" } }, "Sell", "200", { Limit: "215.00" }, "215.00", false),
      working(IBKR, stopId(IBKR, "NVDA"), 1793889000, { Equity: { symbol: "NVDA" } }, "Sell", "300", { Stop: "140.50" }, "140.50", true),
    ],
    [ROBINHOOD]: [],
    [SCHWAB]: [working(SCHWAB, stopId(SCHWAB, "AMD"), 1793889300, { Equity: { symbol: "AMD" } }, "Sell", "400", { Stop: "209.50" }, "209.50", true, breakout)],
    [TRADOVATE]: [working(TRADOVATE, stopId(TRADOVATE, "MNQZ26"), 1793892100, { Future: { root: "MNQ", year: 2026, month: 12 } }, "Sell", "2", { Stop: "20800.00" }, "20800.00", true)],
  };
}

/** Every row's `account`, `orders`, `fills`, `trades`, ticket, draft, plans and capability, off the kernel's book. */
export function liveNodes(): Tree {
  const tree: Tree = {};
  const orders = liveOrders();
  for (const row of book.accounts) {
    const held = book.positions.flatMap((p) =>
      p.legs
        .filter((leg) => leg.account === row.id)
        .map((leg) => ({
          symbol: p.symbol,
          item: p.item,
          net: leg.net,
          basis: leg.basis,
          venue_held: leg.venue_held,
          unconfirmed: leg.unconfirmed,
          mark: leg.mark,
          unrealized: leg.unrealized,
          day_pnl: leg.day_pnl,
          pct: leg.pct,
          ticks: null,
          pnl_per_point: p.item.startsWith("future:") ? "2" : leg.net,
          tick: p.item.startsWith("future:") ? "0.25" : "0.01",
          as_of: p.as_of,
          liveness: leg.liveness,
          desk_id: leg.desk_id,
          owner: leg.owner,
          stopped: leg.stopped,
          stops: leg.stops,
        })),
    );
    const fills = bookFills.filter((fill) => fill.account === row.id).map(({ account: _, ...fill }) => fill);
    const trips = bookTrades.rows.filter((trip) => trip.account === row.id).map(({ account: _a, item: _i, placed_by: _p, ...trip }) => trip);
    const base = `trading/${row.id}`;
    tree[`${base}/account`] = {
      account: row.id,
      arm: row.arm,
      positions: held,
      halt: false,
      halt_reason: null,
      day: { since_utc: book.since_utc, fills: fills.length, venue_fills: 0, unpriced: row.day.unpriced, realized: row.day.realized, unrealized: null, fees: "0", fee_rows: [], pnl: row.day.pnl, pct: row.day.pct },
      open_risk: row.open_risk,
      money: { cash: row.cash, equity: row.equity, buying_power: row.buying_power },
      margin: row.margin,
      clock: null,
      routes: null,
      as_of: row.as_of,
      paused_until: null,
      refresh_failed: row.refresh_failed,
    };
    tree[`${base}/orders`] = orders[row.id] ?? [];
    tree[`${base}/orders?working=1`] = orders[row.id] ?? [];
    tree[`${base}/fills`] = fills;
    tree[`${base}/trades`] = { rows: trips, rows_total: trips.length };
    tree[`${base}/ticket`] = { staged: false };
    tree[`${base}/draft`] = null;
    tree[`${base}/plans`] = [];
    tree[`${base}/awaiting`] = { rows: [] };
    tree[`${base}/capability`] = capability;
  }
  return tree;
}
