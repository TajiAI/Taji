import { expect, test } from "bun:test";
import { movable, move, order, orderList, tradeList } from "./trades";

test("an order of ours reads its status, prices and exits off its intent", () => {
  const row = {
    intent_id: "a",
    at_utc: 100,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "10", entry: { Limit: "180.00" }, exits: [{ qty: "10", take: "190", stop: { price: "175" } }], tif: "Day" } } },
    state: "Acked",
    line_state: "WORKING",
    limit_now: "180.00",
  };
  expect(order(row)).toMatchObject({ key: "a", symbol: "AAPL", side: "Buy", type: "Limit", qty: "10", limit: "180.00", stop: null, take: "190", loss: "175", status: "working", word: "Working", cancelable: true });
  expect(order({ ...row, limit_now: null, price_now: "181.00" }).limit).toBe("181.00");
  const done = (state: string) => order({ ...row, state, line_state: null }).word;
  expect([done("Filled"), done("Canceled"), done("Expired"), done("Rejected"), done("Unknown")]).toEqual(["Filled", "Cancelled", "Expired", "Rejected", "Unknown"]);
});

test("an order whose answer was lost reads Unconfirmed until the book says which", () => {
  const row = (state: string, line_state: string | null, answer: string) => ({
    intent_id: "a",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "10", entry: { Limit: "180.00" }, tif: "Day" } } },
    state,
    line_state,
    answer,
  });
  expect(order(row("PendingIntent", "PENDING", "UNCONFIRMED · network: operation timed out"))).toMatchObject({ status: "working", word: "Unconfirmed", cancelable: false });
  expect(order(row("Acked", "WORKING", "CONFIRMED")).word).toBe("Working");
  expect(order(row("Rejected", null, "not placed: alpaca has no such order")).word).toBe("Rejected");
  expect(order(row("Unknown", null, "LOST · network: operation timed out")).word).toBe("Unknown");
});

test("an exit pair is an OCO at the prices the venue holds now", () => {
  const row = {
    intent_id: "a",
    item: "equity:SPY",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "SPY" } }, side: "Sell", qty: "10", exits: [{ qty: "10", take: "143.90", stop: { price: "142.90" } }], tif: "Day" } } },
    state: "Acked",
    line_state: "WORKING",
  };
  expect(order(row)).toMatchObject({ symbol: "SPY", side: "Sell", type: "OCO", limit: "143.90", stop: "142.90" });
  const held = [
    { leg: "take", price: "144.10" },
    { leg: "stop", price: "143.00" },
  ];
  expect(order({ ...row, held })).toMatchObject({ limit: "144.10", stop: "143.00", take: "144.10", loss: "143.00" });
});

test("a spread is named by its legs, bought for a debit and sold for a credit", () => {
  const spread = (net: unknown) =>
    order({
      intent_id: "a",
      item: "spread:buy:1:SPY261023P00490000,sell:1:SPY261023P00495000",
      intent: { kind: { Spread: { legs: [], qty: "2", net, tif: "Day" } } },
      state: "Acked",
      line_state: "WORKING",
    });
  expect(spread({ Credit: "1.85" })).toMatchObject({ symbol: "SPY 490/495 P", side: "Sell", type: "Spread", qty: "2", limit: "1.85", cancelable: true });
  expect(spread({ Debit: "2.15" })).toMatchObject({ side: "Buy", limit: "2.15" });
  expect(spread("Even")).toMatchObject({ side: "Buy", limit: "0" });
  expect(move(spread({ Debit: "2.15" }), "2.00")).toBeNull();
});

test("an order's resting quantity is what is unfilled; a venue's order rests whole", () => {
  const row = {
    intent_id: "a",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "100", entry: { Limit: "180.00" }, tif: "Day" } } },
    state: "PartiallyFilled",
    line_state: "WORKING",
    filled_qty: "60",
    resting_qty: "40",
  };
  expect(order(row)).toMatchObject({ qty: "100", resting: "40" });
  expect(order({ venue_held: true, order_id: "v1", symbol: "MSFT", side: "sell", exec: "LMT", price: "400", limit: "400", stop: null, qty: "5", cancelable: true }).resting).toBe("5");
});

test("a venue's order is working while cancelable, else its own word", () => {
  const row = { venue_held: true, order_id: "v1", symbol: "MSFT", side: "sell", exec: "STP", price: "400", limit: null, stop: "400", qty: "5", state: "new", cancelable: true };
  expect(order(row)).toMatchObject({ key: "v1", side: "Sell", type: "Stop", stop: "400", status: "working", venueHeld: true });
  expect(order({ ...row, cancelable: false, state: "canceled" }).word).toBe("Cancelled");
});

test("a venue's order reads its glyph and both legs: a stop limit keeps its limit and stop, a market neither", () => {
  const row = { venue_held: true, order_id: "v1", symbol: "MSFT", side: "buy", qty: "5", state: "new", cancelable: true };
  expect(order({ ...row, exec: "LMT", price: "400", limit: "400", stop: null })).toMatchObject({ type: "Limit", limit: "400", stop: null });
  expect(order({ ...row, exec: "STP LMT", price: "399", limit: "400", stop: "399" })).toMatchObject({ type: "Stop limit", limit: "400", stop: "399" });
  expect(order({ ...row, exec: "MKT", price: null, limit: null, stop: null })).toMatchObject({ type: "Market", limit: null, stop: null });
  expect(order({ ...row, exec: "TRAIL", price: null, limit: null, stop: null }).type).toBe("TRAIL");
});

test("an adopted working limit does not move; the same order not adopted does", () => {
  const row = {
    intent_id: "a",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "10", entry: { Limit: "180.00" }, tif: "Day" } } },
    state: "Acked",
    line_state: "WORKING",
    limit_now: "180.00",
    adopted: false,
  };
  expect(move(order(row), "181")).toMatchObject({ replaces: "a", price: "181" });
  expect(move(order({ ...row, adopted: true }), "181")).toBeNull();
});

test("orders come as {rows, rows_total}, working or not", () => {
  expect(orderList({ rows: [{ a: 1 }], rows_total: 1 })).toEqual([{ a: 1 }]);
  expect(orderList(null)).toEqual([]);
});

test("an order's fill price and commission are the kernel's, as served; a venue's order states neither", () => {
  const row = { intent_id: "a", intent: { kind: { Order: { instrument: { Equity: { symbol: "AMD" } }, side: "Buy", qty: "20", entry: "Market", tif: "Day" } } }, state: "Filled", line_state: null };
  expect(order({ ...row, avg_fill_price: "105", fees: "2" })).toMatchObject({ fill: "105", fees: "2", instrument: { Equity: { symbol: "AMD" } } });
  expect(order({ ...row, avg_fill_price: null, fees: null })).toMatchObject({ fill: null, fees: null });
  expect(order({ venue_held: true, order_id: "v1", symbol: "MSFT", side: "sell", exec: "LMT", price: "400", limit: "400", stop: null, qty: "5", cancelable: true })).toMatchObject({ fill: null, fees: null });
});

test("trades are the kernel's rows, newest first as served", () => {
  const trip = { id: "e1", instrument: { Equity: { symbol: "AMD" } }, side: "long", qty: "20", entry_price: "105", exit_price: "118.75", opened_at: 1, closed_at: 3, last_at: 3, pnl: "275", fees: "4", return_pct: "13.0952380952", fills: ["e1", "e2", "e3"] };
  expect(tradeList({ rows: [trip], rows_total: 1 })).toEqual([trip as never]);
  expect(tradeList(null)).toEqual([]);
});

test("a partly filled order says so: working with fills, or ended by the venue with some executed; its filled quantity is the kernel's", () => {
  const row = {
    intent_id: "a",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "100", entry: { Limit: "180.00" }, tif: "Day" } } },
    state: "PartiallyFilled",
    line_state: "WORKING",
    filled_qty: "60",
    resting_qty: "40",
  };
  expect(order(row)).toMatchObject({ status: "working", word: "Partially filled", filled: "60", cancelable: true });
  expect(order({ ...row, state: "TerminalPartial", line_state: null, ended: null })).toMatchObject({ status: "cancelled", word: "Partially filled", filled: "60" });
  expect(order({ ...row, state: "Acked", filled_qty: "0", resting_qty: "100" })).toMatchObject({ word: "Working", filled: "0" });
  expect(order({ ...row, state: "Filled", line_state: null, filled_qty: "100", resting_qty: "0" })).toMatchObject({ word: "Filled", filled: "100" });
  const venue = { venue_held: true, order_id: "v1", symbol: "MSFT", side: "sell", exec: "LMT", price: "400", limit: "400", stop: null, qty: "5", cancelable: true };
  expect(order({ ...venue, state: "partially_filled" })).toMatchObject({ status: "working", word: "Partially filled", filled: null });
  expect(order({ ...venue, state: "new" })).toMatchObject({ word: "Working", filled: null });
});

test("an order the venue ended says its word, expired apart from cancelled, part filled or not", () => {
  const row = { intent_id: "a", intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "100", entry: { Limit: "180.00" }, tif: "Day" } } }, line_state: null };
  expect(order({ ...row, state: "TerminalPartial", ended: "Expired", filled_qty: "40" })).toMatchObject({ status: "cancelled", word: "Expired", filled: "40" });
  expect(order({ ...row, state: "TerminalPartial", ended: "Canceled", filled_qty: "40" })).toMatchObject({ status: "cancelled", word: "Cancelled", filled: "40" });
  expect(order({ ...row, state: "Expired", ended: null, filled_qty: "0" })).toMatchObject({ status: "cancelled", word: "Expired", filled: "0" });
  expect(order({ venue_held: true, order_id: "v1", symbol: "MSFT", side: "sell", exec: "LMT", price: "400", limit: "400", stop: null, qty: "5", cancelable: false, state: "expired" }).word).toBe("Expired");
});

test("a trailing stop's type says its trail, an amount, a percent or ticks", () => {
  const type = (entry: unknown) => order({ intent_id: "a", line_state: "WORKING", intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "10", entry } } } }).type;
  expect([type({ TrailingStop: { Amount: "1.5" } }), type({ TrailingStop: { Percent: "2.0" } }), type({ TrailingStop: { Ticks: "8" } })]).toEqual(["Trailing stop (1.50)", "Trailing stop (2%)", "Trailing stop (8 ticks)"]);
  expect(type({ TrailingStopLimit: { trail: { Percent: "2" }, limit_offset: "0.10" } })).toBe("Trailing stop limit (2%)");
});

test("an order Taji holds for a rule reads its own kind and can be cancelled, not moved, until it is sent", () => {
  const kind = { Order: { instrument: { Equity: { symbol: "SPY" } }, side: "Sell", qty: "3", entry: { Limit: "400" }, tif: "Day" } };
  const row = { intent_id: "h", account: "taji_sim", symbol: "SPY", kind, state: "held", held_by: "taji" };
  expect(order(row)).toMatchObject({ key: "h", symbol: "SPY", side: "Sell", type: "Limit", qty: "3", limit: "400", status: "working", word: "Held", held: true, cancelable: true });
  expect(movable(order(row))).toBe(false);
  expect(order({ ...row, state: "sending" })).toMatchObject({ status: "working", word: "Sending", held: false, cancelable: false });
  expect(order({ ...row, state: "expired" })).toMatchObject({ status: "cancelled", word: "Expired" });
});
