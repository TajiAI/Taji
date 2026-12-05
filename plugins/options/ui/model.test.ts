import { expect, test } from "bun:test";
import { byStrike, clicked, clickVerb, COLUMNS, sideFit, dollars, draftLegs, figures, greek, legLine, legsPost, lines, pct, sideWords, singleStage, spotIndex, spreadSpot, structureName } from "./model";
import { percent } from "@taji/kit/book/rows";
import type { ChainRow } from "@taji/plugin";
import type { DraftNode, SpreadLeg } from "@taji/kit/trade/ticket";
import { optionItem } from "./legs";

const row = (contract: string, more: Partial<ChainRow> = {}): ChainRow => ({
  contract,
  root: "SPY",
  expiry: "2026-11-02",
  strike: String(Number(contract.slice(-8)) / 1000),
  right: contract.at(-9) === "C" ? "call" : "put",
  ...more,
});
const leg = (strike: number, right: "Call" | "Put", side: SpreadLeg["side"]): SpreadLeg => ({ instrument: optionItem({ root: "SPY", expiry: "2026-11-02", strike: String(strike), right }), side, ratio: 1 });

test("a contract's figures are its row's columns, null where the row states none", () => {
  const f = figures(row("SPY261102C00590000", { bid: "2.02", ask: "2.04", mid: "2.03", delta: "0.51", open_interest: 1200, std_dev: "0.0131" }));
  expect([f.occ, f.bid, f.ask, f.mid, f.delta, f.oi, f.std_dev, f.iv]).toEqual(["SPY261102C00590000", 2.02, 2.04, 2.03, 0.51, 1200, 0.0131, null]);
});

test("an expiry's rows are lines by strike ascending, a call and a put on each", () => {
  const drawn = lines([row("SPY261102P00595000"), row("SPY261102C00590000"), row("SPY261102P00590000")]);
  expect(drawn.map((line) => [line.strike, line.call?.occ ?? null, line.put?.occ ?? null])).toEqual([
    [590, "SPY261102C00590000", "SPY261102P00590000"],
    [595, null, "SPY261102P00595000"],
  ]);
});

test("the spot pill stands before the first strike at or above spot, past the last above them all, nowhere without a spot", () => {
  const drawn = lines([585, 590, 595].map((k) => row(`SPY261102C00${k}000`)));
  expect([spotIndex(drawn, 591.2), spotIndex(drawn, 590), spotIndex(drawn, 600), spotIndex(drawn, 500), spotIndex(drawn, null)]).toEqual([2, 1, 3, 0, -1]);
});

test("a single leg stages at its ask (a buy) or bid (a sell), else its mid, else its last; nothing with no price at all", () => {
  const bare = row("SPY261102C00590000");
  expect(singleStage({ ...bare, ask: "2.04", last: "2.03" }, "Buy", false)).toMatchObject({ symbol: "option:SPY261102C00590000", price: "2.04", spot: "2.03", side: "buy", order_type: "limit" });
  expect(singleStage({ ...bare, bid: "2.02" }, "Sell", true)).toMatchObject({ price: "2.02", spot: "2.02", side: "sell", live: true });
  // A served bid or ask of zero is no price: the mid stands in, never 0.00.
  expect(singleStage({ ...bare, bid: "0", mid: "1.50" }, "Sell", false)).toMatchObject({ price: "1.50" });
  expect(singleStage({ ...bare, ask: "-1", last: "2.50" }, "Buy", false)).toMatchObject({ price: "2.50" });
  expect(singleStage(bare, "Buy", false)).toBeNull();
  expect(singleStage(undefined, "Buy", false)).toBeNull();
});

test("a click's legs post what clickVerb chose: a clear, one leg at its quote, the spread edited, a spread staged at the chain's spot", () => {
  const rows = [row("SPY261102P00590000", { ask: "3.10" }), row("SPY261102P00595000", { bid: "4.00" })];
  const o = { rowOf: (occ: string) => rows.find((r) => r.contract === occ), item: "equity:SPY", spot: 591.25, live: false, rev: "r1" };
  const spread = [leg(590, "Put", "Buy"), leg(595, "Put", "Sell")];
  expect(legsPost([], "draft/clear", o)).toEqual(["draft/clear", {}]);
  expect(legsPost([leg(590, "Put", "Buy")], "single", o)).toEqual(["draft/stage", expect.objectContaining({ symbol: "option:SPY261102P00590000", price: "3.10" })]);
  expect(legsPost([leg(600, "Put", "Buy")], "single", o)).toBe("No quote for SPY261102P00600000");
  expect(legsPost(spread, "draft/edit", o)).toEqual(["draft/edit", { rev: "r1", legs: spread, live: false }]);
  expect(legsPost(spread, "draft/stage", o)).toEqual(["draft/stage", { symbol: "equity:SPY", spot: "591.25", legs: spread, live: false }]);
  expect(legsPost(spread, "draft/stage", { ...o, spot: null })).toBe("No spot for SPY");
});

test("the ticket's words: legs by strike, each line and side, the structure's name", () => {
  const credit = [leg(595, "Put", "Sell"), leg(590, "Put", "Buy")];
  expect(byStrike(credit).map(legLine)).toEqual(["11/2 590 Put", "11/2 595 Put"]);
  expect([sideWords(credit[0]!), sideWords({ ...credit[1]!, effect: "Close" })]).toEqual(["Sell to open", "Buy to close"]);
  expect(structureName([leg(590, "Call", "Buy")], null)).toBe("SPY 11/2 590 Call");
  expect(structureName(credit, { Credit: "1.10" })).toBe("SPY Put Credit Spread");
  expect(structureName([leg(590, "Call", "Buy"), leg(595, "Call", "Sell")], { Debit: "2.00" })).toBe("SPY Call Debit Spread");
  expect(structureName([leg(590, "Call", "Buy"), leg(595, "Put", "Sell")], { Debit: "2.00" })).toBe("SPY 2-Leg Custom");
  expect(structureName(credit, "Even")).toBe("SPY 2-Leg Custom");
});

test("a draft's legs: a spread's own, a single option's one contract, none off an equity", () => {
  const base = { rev: "r1", price: "2.04", spot: "2.03", qty: "1", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" } as Omit<DraftNode, "symbol" | "side">;
  const spread = [leg(590, "Put", "Buy"), leg(595, "Put", "Sell")];
  expect(draftLegs({ ...base, symbol: "equity:SPY", side: "Buy", legs: spread })).toEqual(spread);
  expect(draftLegs({ ...base, symbol: "option:SPY261102P00590000", side: "Sell" })).toEqual([leg(590, "Put", "Sell")]);
  expect(draftLegs({ ...base, symbol: "equity:SPY", side: "Buy" })).toEqual([]);
  expect(draftLegs(null)).toEqual([]);
});

test("figures read signed, as money: a figure rounding to zero carries no sign", () => {
  expect([greek(-0.001), greek(-0.0004, 3), pct(-0.00001), percent(-0.004)]).toEqual(["0.00", "0.000", "0.00%", "0.00%"]);
  expect([greek(-0.21), pct(-0.0123), percent(-1.5)]).toEqual(["−0.21", "−1.23%", "−1.50%"]);
  expect([dollars(27.1), dollars(-39.65), dollars(1234.5), dollars(null)]).toEqual(["$27.10", "−$39.65", "$1,234.50", "—"]);
});

test("a new spread stages at the chain's own spot, else not at all: never an option's bid or zero", () => {
  expect(spreadSpot(190.123, "AAPL")).toEqual({ spot: "190.12" });
  expect(spreadSpot(null, "AAPL")).toBe("No spot for AAPL");
});

const C190 = "option:AAPL251017C00190000";
const C195 = "option:AAPL251017C00195000";

test("a second contract adds a leg, its other side turns it, its own cell drops it", () => {
  const one = [{ instrument: C190, side: "Buy" as const, ratio: 1 }];
  const two = clicked(one, "AAPL251017C00195000", "Sell");
  expect(two).toEqual([...one, { instrument: C195, side: "Sell", ratio: 1 }]);
  expect(clicked(two, "AAPL251017C00195000", "Buy")[1]!.side).toBe("Buy");
  const last = clicked(two, "AAPL251017C00190000", "Buy");
  expect(last).toEqual([{ instrument: C195, side: "Sell", ratio: 1 }]);
  // Down to one leg the draft is that contract's limit again, never a one-leg spread.
  expect(clickVerb(last, true)).toBe("single");
  expect(clickVerb([], true)).toBe("draft/clear");
  expect(clickVerb(two, true)).toBe("draft/edit");
  expect(clickVerb(two, false)).toBe("draft/stage");
});

test("shift-click on a staged cell's own side adds one to its ratio; elsewhere it is a plain click", () => {
  const one = [{ instrument: C190, side: "Buy" as const, ratio: 1 }];
  expect(clicked(one, "AAPL251017C00190000", "Buy", true)).toEqual([{ instrument: C190, side: "Buy", ratio: 2 }]);
  expect(clicked(clicked(one, "AAPL251017C00190000", "Buy", true), "AAPL251017C00190000", "Buy", true)[0]!.ratio).toBe(3);
  expect(clicked(one, "AAPL251017C00190000", "Sell", true)).toEqual([{ instrument: C190, side: "Sell", ratio: 1 }]);
  expect(clicked(one, "AAPL251017C00195000", "Sell", true)).toEqual([...one, { instrument: C195, side: "Sell", ratio: 1 }]);
});

test("each side holds the whole columns that fit beside the 476px centre, all of them on a wide pane, part of one on a sliver", () => {
  const all = COLUMNS.reduce((sum, one) => sum + one.width, 0);
  expect([sideFit(476 + 2 * all + 40), sideFit(1440), sideFit(900), sideFit(476 + 2 * 50)]).toEqual([all, all - 64, 71 + 66 + 66, 50]);
});
