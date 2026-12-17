import { expect, test } from "bun:test";
import { book, orderListed } from "./book";

const amd = { Equity: { symbol: "AMD" } };
const fill = (x: string, side: string, qty: string, price: string, at: number, realized: string | null, closed: string | null = null) => ({
  id: x.slice(0, 2),
  execution_id: x,
  instrument: amd,
  side,
  qty,
  price,
  at,
  fee: "1",
  realized,
  closed,
});
// A scale-in at 100 and 110 closed at 120 and 115: average cost 105.
const FILLS = [fill("o1a", "Buy", "10", "100", 1, null), fill("o1b", "Buy", "10", "110", 1, null), fill("o2", "Sell", "15", "120", 2, "225", "15"), fill("o3", "Sell", "5", "115", 3, "50", "5")];
const at = (path: string, found?: unknown) => book(`trading/a/${path}`, "", found, () => FILLS);

test("the fake kernel folds a scene's fills as the kernel does: one round trip at average cost, the lot each close met", () => {
  expect((at("fills", FILLS) as { basis_at_close: string | null }[]).map((f) => f.basis_at_close)).toEqual([null, null, "105", "105"]);
  const { rows } = at("trades") as { rows: Record<string, unknown>[] };
  expect(rows).toHaveLength(1);
  expect(rows[0]).toMatchObject({ side: "long", qty: "20", entry_price: "105", exit_price: "118.75", opened_at: 1, closed_at: 3, pnl: "275", fees: "4", fills: ["o1a", "o1b", "o2", "o3"] });
  expect(at("analytics")).toMatchObject({ trades: 1, wins: 1, profit_factor: null, expectancy: "275", curve: [{ at: 3, pnl: "275" }], drawdowns: [] });
  expect(at("orders", [{ intent_id: "o1" }])).toEqual([{ intent_id: "o1", avg_fill_price: "105", fees: "2" }]);
});

test("an orders list answers {rows, rows_total} whether the scene states a bare list or the working set", () => {
  expect(orderListed("trading/a/orders", [{ intent_id: "o1" }, { intent_id: "o2" }])).toEqual({ rows: [{ intent_id: "o1" }, { intent_id: "o2" }], rows_total: 2 });
  expect(orderListed("trading/a/orders", { rows: [], rows_total: 0 })).toEqual({ rows: [], rows_total: 0 });
  expect(orderListed("trading/a/orders/o1", { intent_id: "o1" })).toEqual({ intent_id: "o1" });
});

test("a close against nothing held closes a lot older than the journal: no entry, no price", () => {
  const rows = (book("trading/a/trades", "", undefined, () => [{ ...fill("x", "Sell", "3", "121.40", 5, null, "3"), fee: null }]) as { rows: Record<string, unknown>[] }).rows;
  expect(rows).toEqual([expect.objectContaining({ id: "seed:AMD:5", side: "long", entry_price: null, opened_at: null, closed_at: 5, pnl: null, return_pct: null })]);
});

test("an open trip with no close states no pnl, and a filled spread no one fill price", () => {
  const rows = (book("trading/a/trades", "", undefined, () => [fill("o1", "Buy", "10", "100", 1, null)]) as { rows: Record<string, unknown>[] }).rows;
  expect(rows[0]).toMatchObject({ closed_at: null, pnl: null, entry_price: "100" });
  const legs = [fill("s1", "Buy", "1", "2.10", 1, null), { ...fill("s1", "Sell", "1", "1.05", 1, null), instrument: { Equity: { symbol: "AMDX" } } }];
  expect(book("trading/a/orders", "", [{ intent_id: "s1" }], () => legs)).toEqual([{ intent_id: "s1", avg_fill_price: null, fees: "2" }]);
});
