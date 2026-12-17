import { expect, test } from "bun:test";
import { byStrike, clicked, clickVerb, draftLegs, legLine, legsPost, sideWords, singleStage, spreadSpot, structureName } from "./draft";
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

test("a single leg stages at its ask (a buy) or bid (a sell), else its mid, else its last; nothing with no price at all", () => {
  const bare = row("SPY261102C00590000");
  expect(singleStage({ ...bare, ask: "2.04", last: "2.03" }, "Buy", false)).toMatchObject({ symbol: "option:SPY261102C00590000", price: "2.04", spot: "2.03", side: "buy", order_type: "limit" });
  expect(singleStage({ ...bare, bid: "2.02" }, "Sell", true)).toMatchObject({ price: "2.02", spot: "2.02", side: "sell", live: true });
  // A served bid or ask of zero is no price: the mid stands in, never 0.00.
  expect(singleStage({ ...bare, bid: "0", mid: "1.50" }, "Sell", false)).toMatchObject({ price: "1.50" });
  expect(singleStage({ ...bare, ask: "-1", last: "2.50" }, "Buy", false)).toMatchObject({ price: "2.50" });
  expect(singleStage(bare, "Buy", false)).toBeNull();
  expect(singleStage(undefined, "Buy", false)).toBeNull();
  expect(singleStage({ ...bare, ask: "2.04" }, "Buy", false, { track: "mid" })).toMatchObject({ price: "2.04", track: "mid" });
});

test("a click's legs post what clickVerb chose: a clear, one leg at its quote, the spread edited, a spread staged at the chain's spot", () => {
  const rows = [row("SPY261102P00590000", { ask: "3.10" }), row("SPY261102P00595000", { bid: "4.00" })];
  const o = { rowOf: (occ: string) => rows.find((r) => r.contract === occ), item: "equity:SPY", spot: 591.25, live: false, rev: "r1", terms: { track: "mid" as const } };
  const spread = [leg(590, "Put", "Buy"), leg(595, "Put", "Sell")];
  expect(legsPost([], "draft/clear", o)).toEqual(["draft/clear", {}]);
  expect(legsPost([leg(590, "Put", "Buy")], "single", o)).toEqual(["draft/stage", expect.objectContaining({ symbol: "option:SPY261102P00590000", price: "3.10", track: "mid" })]);
  expect(legsPost([leg(600, "Put", "Buy")], "single", o)).toBe("No quote for SPY261102P00600000");
  expect(legsPost(spread, "draft/edit", o)).toEqual(["draft/edit", { rev: "r1", legs: spread, live: false }]);
  expect(legsPost(spread, "draft/stage", o)).toEqual(["draft/stage", { symbol: "equity:SPY", spot: "591.25", legs: spread, live: false, track: "mid" }]);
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
