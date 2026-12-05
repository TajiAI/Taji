import { expect, test } from "bun:test";
import { activity, closes, logged, ordersCut, perfTicks } from "./history";
import { order, type Fill } from "@taji/kit/book/trades";

const fill = (side: string, qty: string, price: string, at: number, realized: string | null = null, instrument: Fill["instrument"] = { Equity: { symbol: "BIL" } }): Fill => ({
  id: `i${at}`,
  at,
  instrument,
  side,
  qty,
  price,
  fee: null,
  realized,
  order_id: `v${at}`,
  closed: realized === null ? null : qty,
  multiplier: realized === null ? null : "1",
  basis_at_close: null,
});

test("a close is the Action sentence, naming the average cost the kernel says it met", () => {
  const [short, bil] = closes([fill("Buy", "1", "100.50", 1), { ...fill("Sell", "1", "100.25", 2, "-0.25"), basis_at_close: "100.50" }, { ...fill("Buy", "2", "100.00", 3, "4.00"), basis_at_close: "102" }]);
  expect(short!.action).toBe("Close short position for symbol BIL at price 100.00 for 2 units. Position AVG Price was 102.000000, currency: USD, rate: 1.000000, point value: 1.000000");
  expect(bil).toEqual({
    at: 2,
    realized: "-0.25",
    action: "Close long position for symbol BIL at price 100.25 for 1 units. Position AVG Price was 100.500000, currency: USD, rate: 1.000000, point value: 1.000000",
  });
});

test("a close prices off what the kernel closed: a flip names the lot it met, a future its point value", () => {
  const closing = (f: Fill, closed: string, multiplier: string, basis_at_close: string): Fill => ({ ...f, closed, multiplier, basis_at_close });
  const [es, flip] = closes([
    fill("Buy", "1", "100.00", 1),
    closing(fill("Sell", "3", "110.00", 2, "10"), "1", "1", "100"),
    closing(fill("Sell", "1", "5000.50", 3, "-25.00", { Future: { root: "ES", year: 2026, month: 12 } }), "1", "50", "5001"),
  ]);
  expect(flip!.action).toBe("Close long position for symbol BIL at price 110.00 for 1 units. Position AVG Price was 100.000000, currency: USD, rate: 1.000000, point value: 1.000000");
  expect(es!.action).toBe("Close long position for symbol ESZ26 at price 5000.50 for 1 units. Position AVG Price was 5001.000000, currency: USD, rate: 1.000000, point value: 50.000000");
});

test("the average is the kernel's, never re-derived from what the close booked, at exactly six places; none on an unpriced lot", () => {
  // Booked 225 on 15 at 120 backs out 105; the kernel's lot met 104.1234567.
  const [x] = closes([{ ...fill("Sell", "15", "120.00", 1, "225"), basis_at_close: "104.1234567" }]);
  expect(x!.action).toContain("Position AVG Price was 104.123457, currency");
  // Bought 1, 1 and 1 at 100, 100 and 101: the kernel's average carries 28 digits.
  const [z] = closes([{ ...fill("Sell", "3", "102.00", 1, "5"), basis_at_close: "100.3333333333333333333333333" }]);
  expect(z!.action).toContain("Position AVG Price was 100.333333, currency");
  const [y] = closes([{ ...fill("Sell", "3", "110.00", 1, "4.00"), basis_at_close: null }]);
  expect(y!.action).toBe("Close long position for symbol BIL at price 110.00 for 3 units.");
});

test("a close whose multiplier is not known names no average", () => {
  const [x] = closes([{ ...fill("Sell", "1", "5000.50", 1, "-25.00", { Future: { root: "GM", year: 2026, month: 12 } }), closed: "1", multiplier: null }]);
  expect(x!.action).toBe("Close long position for symbol GMZ26 at price 5000.50 for 1 units.");
});

test("the activity log is each order's call, ack, modification and cancel and each execution, newest first", () => {
  const row = (id: string, entry: unknown, state: string, stamps: Record<string, unknown>) => ({
    intent_id: id,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "BIL" } }, side: "Buy", qty: "1", entry, tif: "Day" } } },
    state,
    line_state: null,
    ...stamps,
  });
  const rows = [
    row("a", { Limit: "100.00" }, "Canceled", { at_utc: 10, acked_utc: 10, replaced_utc: [12], ended_utc: 14, limit_now: "100.05" }),
    row("b", "Market", "Filled", { at_utc: 20, acked_utc: 21, replaced_utc: [], ended_utc: 21 }),
  ];
  const lines = activity(
    rows.map((r) => logged(order(r), r)),
    [{ ...fill("Buy", "1", "100.25", 21), id: "b" }],
  );
  expect(lines).toEqual([
    { at: 21, text: "Order b for symbol BIL has been executed at price 100.25 for 1 units" },
    { at: 21, text: "Order b successfully placed" },
    { at: 20, text: "Call to place market order to buy 1 units of symbol BIL" },
    { at: 14, text: "Order a successfully cancelled" },
    { at: 12, text: "Order a modification confirmed" },
    { at: 10, text: "Order a successfully placed" },
    { at: 10, text: "Call to place limit order to buy 1 units of symbol BIL at price 100.00" },
  ]);
});

test("two orders in one second keep their lines together, the later order's first", () => {
  const row = (id: string, side: string) => ({
    intent_id: id,
    intent: { kind: { Order: { instrument: { Crypto: { pair: "BTC/USD" } }, side, qty: "0.01", entry: "Market", tif: "Gtc" } } },
    state: "Filled",
    at_utc: 5,
    acked_utc: 5,
  });
  const rows = [row("a", "Buy"), row("b", "Sell")];
  const fills = ["a", "b"].map((id) => ({ ...fill(id === "a" ? "Buy" : "Sell", "0.01", "80807.66", 5, null, { Crypto: { pair: "BTC/USD" } }), id }));
  expect(activity(rows.map((r) => logged(order(r), r)), fills).map((l) => l.text)).toEqual([
    "Order b for symbol BTC/USD has been executed at price 80807.66 for 0.01 units",
    "Order b successfully placed",
    "Call to place market order to sell 0.01 units of symbol BTC/USD",
    "Order a for symbol BTC/USD has been executed at price 80807.66 for 0.01 units",
    "Order a successfully placed",
    "Call to place market order to buy 0.01 units of symbol BTC/USD",
  ]);
});

test("two closes in one second read newest first, as the Activity log does", () => {
  const list = closes([fill("Buy", "2", "100.00", 1), fill("Sell", "1", "101.00", 5, "1"), fill("Sell", "1", "102.00", 5, "2")]);
  expect(list.map((c) => c.realized)).toEqual(["2", "1"]);
});

test("the Performance scale steps over its four closes: 50.00 to −400.00 by 50", () => {
  // The 50 and −412.83 rows sit 330.5 px apart.
  expect(perfTicks(-412.83, 50, 330.5)).toEqual([50, 0, -50, -100, -150, -200, -250, -300, -350, -400]);
});

test("the activity log reads each fill a constant number of times, not once per order", () => {
  const n = 40;
  const rows = Array.from({ length: n }, (_, i) => ({
    intent_id: `o${i}`,
    intent: { kind: { Order: { instrument: { Equity: { symbol: "BIL" } }, side: "Buy", qty: "1", entry: "Market", tif: "Day" } } },
    state: "Filled",
    at_utc: i,
    acked_utc: i,
  }));
  let reads = 0;
  const fills = rows.map((r, i) => {
    const f = fill("Buy", "1", "100.25", i);
    return Object.defineProperty(f, "id", { get: () => (reads++, r.intent_id) }) as Fill;
  });
  const lines = activity(rows.map((r) => logged(order(r), r)), fills);
  expect(lines.filter((l) => l.text.includes("has been executed"))).toHaveLength(n);
  expect(reads).toBeLessThan(6 * n);
});

test("the orders read's cut is the rows held against the total the kernel counted, none when nothing was cut or nothing is read", () => {
  expect(ordersCut([{ rows: [1, 2], rows_total: 5 }, { rows: [1], rows_total: 1 }])).toEqual({ shown: 3, total: 6 });
  expect(ordersCut([{ rows: [1, 2], rows_total: 2 }])).toBeNull();
  expect(ordersCut([undefined, null])).toBeNull();
});
