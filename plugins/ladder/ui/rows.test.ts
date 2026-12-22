import { expect, test } from "bun:test";
import { EQUITY } from "@taji/kit/chart/instrument";
import type { Order } from "@taji/kit/book/trades";
import { bookFeed, domTick, edge, keptPer, ladder, perOf, qtyOf, rolled, rowOf, served, sizeText, startQty, zoomed, ZOOM } from "./rows";
import { move } from "@taji/kit/book/trades";

test("a size reads short enough for its column: thousands as K, under one to four decimals", () => {
  expect([2200, 12.345, 0.002251, 0.00009676, 0].map(sizeText)).toEqual(["2.2K", "12.35", "0.0023", "<0.0001", "0"]);
});

/** One row of a folded `get/depth` book as the window decodes it: decimals as text. */
const row = (side: string, price: string | null, size: string | null) => ({ symbol: "NQZ6", side, level: 0, price, size, step: "0.05" });

test("served: the kernel's folded rows draw as given, a size a price a side, none re-added", () => {
  const b = served(
    [
      row("bid", "100.00", "30"),
      row("bid", "99.95", "0.1"),
      // Crossed rows may share a price: each side keeps its own, and an ask row may sit under the best bid's.
      row("ask", "100.00", "7"),
      row("ask", "100.05", "0.00000002"),
      row("none", "100.10", "1"),
      row("bid", null, "1"),
      row("ask", "100.15", null),
    ],
    0.05,
  );
  expect([...b.bids]).toEqual([
    [100, 30],
    [99.95, 0.1],
  ]);
  expect([...b.asks]).toEqual([
    [100, 7],
    [100.05, 0.00000002],
  ]);
  expect(served([], 0.25).bids.size).toBe(0);
});

test("ladder: n prices on the tick, highest first, the centre's row in the middle", () => {
  expect(ladder(100.1, 0.25, 1, 5)).toEqual([100.5, 100.25, 100, 99.75, 99.5]);
  expect(ladder(185.22, 0.01, 1, 4)).toEqual([185.23, 185.22, 185.21, 185.2]);
});

test("rowOf: a row of 5 ticks is its lowest price on the 1.25 grid, MNQ zoomed out once", () => {
  expect([rowOf(21480, 0.25, 5), rowOf(21481, 0.25, 5), rowOf(21481.25, 0.25, 5), rowOf(21479.75, 0.25, 5)]).toEqual([21480, 21480, 21481.25, 21478.75]);
  // A level off the tick lands in the row its nearest tick does.
  expect(rowOf(21481.2, 0.25, 5)).toBe(21481.25);
  expect(rowOf(83220.24, 0.01, 5)).toBe(83220.2);
  expect(rowOf(83220.25, 0.01, 1)).toBe(83220.25);
});

test("edge: a buy places at its row's top, a sell at its foot; one tick a row is the row's price either way", () => {
  expect([edge(21480, 0.25, 5, "buy"), edge(21480, 0.25, 5, "sell")]).toEqual([21481, 21480]);
  expect([edge(83220.2, 0.01, 5, "buy"), edge(83220.2, 0.01, 5, "sell")]).toEqual([83220.24, 83220.2]);
  expect([edge(100.25, 0.25, 1, "buy"), edge(100.25, 0.25, 1, "sell")]).toEqual([100.25, 100.25]);
});

test("ladder: zoomed out, rows step by the row on its grid; past the deepest level they are drawn empty", () => {
  const rows = ladder(21480.5, 0.25, 5, 6);
  expect(rows).toEqual([21482.5, 21481.25, 21480, 21478.75, 21477.5, 21476.25]);
  // The kernel's rows at 5 ticks fill three rows a side; the rest hold nothing.
  const b = served([row("bid", "21480", "4"), row("bid", "21478.75", "5"), row("bid", "21477.5", "1"), row("ask", "21481.25", "4"), row("ask", "21482.5", "5"), row("ask", "21483.75", "1")], 0.25);
  const deep = ladder(21481, 0.25, 5, 8);
  expect(deep.map((px) => [b.bids.get(px) ?? null, b.asks.get(px) ?? null])).toEqual([
    [null, 1],
    [null, 5],
    [null, 4],
    [4, null],
    [5, null],
    [1, null],
    [null, null],
    [null, null],
  ]);
  // Every ladder row keys the book's rows: the two grids are one.
  expect([...b.bids.keys(), ...b.asks.keys()].every((px) => deep.includes(px))).toBe(true);
});

test("perOf: each DOM keeps its own zoom by pane, two panes apart; one never zoomed, or a step off the list, is 1", () => {
  const kept = keptPer(keptPer({}, "d1/1", 5), "d1/2", 25);
  expect([perOf(kept, "d1/1"), perOf(kept, "d1/2"), perOf(kept, "d1/3")]).toEqual([5, 25, 1]);
  expect(perOf(keptPer(kept, "d1/1", 10), "d1/2")).toBe(25);
  expect(perOf({ "d1/1": 3 }, "d1/1")).toBe(1);
});

test("zoomed: − and + step along 1, 2, 5, 10, 25, 50, 100, held at the ends", () => {
  expect(ZOOM.map((per) => zoomed(per, 1))).toEqual([2, 5, 10, 25, 50, 100, 100]);
  expect(ZOOM.map((per) => zoomed(per, -1))).toEqual([1, 1, 2, 5, 10, 25, 50]);
  expect(zoomed(3, 1)).toBe(2);
});

const PAIR = { ...EQUITY, class: "crypto" as const, tick: null };

test("domTick: a pair with no served tick ladders sub-dollar coins on distinct rows; a served tick is the instrument's", () => {
  expect(domTick(PAIR, 2, 84_167.74)).toEqual({ tick: 0.01, digits: 2 });
  expect(domTick(PAIR, 2, 0.1534)).toEqual({ tick: 0.0001, digits: 4 });
  expect(domTick(PAIR, 2, 0.00001234)).toEqual({ tick: 1e-8, digits: 8 });
  expect(domTick({ ...PAIR, tick: 0.5 }, 1, 0.1)).toEqual({ tick: 0.5, digits: 1 });
  const rows = ladder(0.00001234, domTick(PAIR, 2, 0.00001234).tick, 1, 5);
  expect(new Set(rows).size).toBe(5);
});

test("ladder: never a price at or under zero", () => {
  expect(ladder(0.02, 0.01, 1, 6)).toEqual([0.06, 0.05, 0.04, 0.03, 0.02, 0.01]);
  expect(ladder(0.07, 0.01, 5, 4)).toEqual([0.2, 0.15, 0.1, 0.05]);
  expect(ladder(-1, 0.25, 1, 3).every((px) => px > 0)).toBe(true);
});

test("startQty: a symbol's DOM quantity starts at the instrument's default, a pair's or contract's its minimum", () => {
  expect([startQty(EQUITY), startQty({ ...PAIR, min_qty: "0.0001" }), startQty({ ...EQUITY, class: "future", min_qty: null })]).toEqual(["1", "0.0001", "1"]);
});

test("qtyOf: 500 typed on AAPL stays AAPL's; BTCUSD and MSFT start at their own", () => {
  const typed = { AAPL: "500" };
  expect([qtyOf(typed, "BTCUSD", { ...PAIR, min_qty: "0.0001" }), qtyOf(typed, "AAPL", EQUITY), qtyOf(typed, "MSFT", EQUITY)]).toEqual(["0.0001", "500", "1"]);
});

const ord = (key: string, type: string, over: Partial<Order> = {}) =>
  ({ key, symbol: "AAPL", side: "Buy", type, qty: "100", resting: "100", limit: "100", stop: null, take: null, loss: null, status: "working", word: "Working", at: null, venueHeld: false, cancelable: true, ...over }) as Order;

test("move: an order repriced at what still rests, its exits kept", () => {
  expect(move(ord("a", "Limit", { qty: "100", resting: "40" }), "101.00")).toEqual({ side: "buy", price: "101.00", order_type: "limit", qty: "40", replaces: "a" });
  expect(move(ord("b", "Limit", { qty: "5", resting: "5", loss: "95" }), "101.00")).toEqual({ side: "buy", price: "101.00", order_type: "limit", qty: "5", replaces: "b", pairs: [{ stop: "95" }] });
});

test("move: a stop stays a stop; a stop limit, a market or a venue's order is not moved at all", () => {
  expect(move(ord("s", "Stop", { limit: null, stop: "99" }), "98.00")?.order_type).toBe("stop");
  expect(move(ord("sl", "Stop limit"), "98.00")).toBe(null);
  expect(move(ord("m", "Market"), "98.00")).toBe(null);
  expect(move(ord("v", "Limit", { venueHeld: true }), "98.00")).toBe(null);
});

test("bookFeed: the worst feed any row carries and the newest confirmed instant, in ms; a live book is neither", () => {
  expect(bookFeed([])).toEqual({ feed: null, confirmed: null });
  expect(bookFeed([{ feed: null, confirmed: null }])).toEqual({ feed: null, confirmed: null });
  expect(bookFeed([{ feed: "behind", confirmed: 1_000_000_000 }, { feed: "stale", confirmed: 3_000_000_000 }, { feed: "stale", confirmed: 2_000_000_000n }])).toEqual({ feed: "stale", confirmed: 3000 });
  expect(bookFeed([{ feed: "stale", confirmed: 1_000_000 }, { feed: "lost", confirmed: null }, { feed: "behind" }]).feed).toBe("lost");
  expect(bookFeed([{ feed: "behind", confirmed: null }])).toEqual({ feed: "behind", confirmed: null });
});

/** The rows a wheel moves over `turns`, each its `deltaY` and the ms since the turn before. */
const wheeled = (turns: [number, number][]) => {
  let [held, at, rows] = [{ px: 0, at: 0 }, 1000, 0];
  for (const [deltaY, after] of turns) {
    at += after;
    const next = rolled(held, deltaY, at, 24);
    rows += next.rows;
    held = next;
  }
  return rows;
};

test("rolled: 24 turns of 1 px move one row, one of 120 px moves five, and what is short of a row is kept for the next turn", () => {
  expect(wheeled(Array.from({ length: 24 }, () => [1, 8]))).toBe(1);
  expect(wheeled([[120, 8]])).toBe(5);
  expect(wheeled([[-30, 8], [-18, 8]])).toBe(-2);
});

test("rolled: a reversal or a pause drops the remainder", () => {
  expect(wheeled([[20, 8], [-4, 8], [8, 8]])).toBe(0);
  expect(wheeled([[20, 8], [4, 8]])).toBe(1);
  expect(wheeled([[20, 8], [4, 400]])).toBe(0);
});
