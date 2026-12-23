import { expect, test } from "bun:test";
import { fixture } from "@taji/plugin/test";
import type { SpreadLeg } from "@taji/kit/trade/ticket";
import { BASE_WHAT_IFS, notSent, at, draftLegs, netOf, optionItem, payoffPath, priceOf, shiftedLeg, signedNet, sized, sizesOf, whatIfName, type PayoffAnswer } from "./legs";

const leg = (strike: string, right: "Call" | "Put", side: "Buy" | "Sell", ratio = 1): SpreadLeg => ({ instrument: optionItem({ root: "SPY", expiry: "2026-10-23", strike, right }), side, ratio });
const condor = [leg("490", "Put", "Buy"), leg("495", "Put", "Sell"), leg("505", "Call", "Sell"), leg("510", "Call", "Buy")];

test("the payoff path spells the shown legs, the draft's qty and net, the what-ifs on and the greek", () => {
  const ifs = BASE_WHAT_IFS.map((w) => ({ ...w, on: w.id !== 2 }));
  expect(payoffPath(condor.slice(0, 2), new Set(), "2", -0.5, ifs, "delta")).toBe(
    `options/payoff?symbols=${encodeURIComponent("spread:buy:1:SPY261023P00490000,sell:1:SPY261023P00495000")}&qty=2&net=-0.5&what_if=${encodeURIComponent("5:0,0:-10")}&greek=delta`,
  );
  // A hidden leg leaves the rest at their mid; none shown reads nothing.
  expect(payoffPath(condor, new Set([0]), "1", -1.2, BASE_WHAT_IFS, null)).toBe(`options/payoff?symbols=${encodeURIComponent("spread:sell:1:SPY261023P00495000,sell:1:SPY261023C00505000,buy:1:SPY261023C00510000")}&what_if=none`);
  expect(payoffPath(condor, new Set([0, 1, 2, 3]), "1", null, BASE_WHAT_IFS, null)).toBeNull();
});

test("a lone contract is a one-leg spread: item, long or short", () => {
  expect(payoffPath(condor.slice(0, 1), new Set(), null, null, [], null)).toBe(`options/payoff?symbols=${encodeURIComponent("spread:buy:1:SPY261023P00490000")}&what_if=none`);
  expect(payoffPath(condor.slice(1, 2), new Set(), null, null, [], null)).toBe(`options/payoff?symbols=${encodeURIComponent("spread:sell:1:SPY261023P00495000")}&what_if=none`);
});

test("sizes set the combos to their common divisor and the ratios to lowest terms", () => {
  expect(sizesOf([leg("500", "Call", "Buy", 2), leg("505", "Call", "Sell")], 3)).toEqual([6, 3]);
  expect(sized(condor.slice(0, 2), [4, 2])).toEqual({ legs: [{ ...condor[0]!, ratio: 2 }, { ...condor[1]!, ratio: 1 }], qty: 2 });
  expect(sized(condor.slice(0, 2), [3, 3])?.qty).toBe(3);
  expect(sized(condor.slice(0, 2), [0, 3])).toBeNull();
  expect(sized([], [])).toBeNull();
});

test("a shift moves a leg along its listed strikes", () => {
  const strikes = [490, 495, 500, 505, 510];
  expect(shiftedLeg(condor[1]!, 2, strikes)).toEqual(leg("505", "Put", "Sell"));
  expect(shiftedLeg(condor[3]!, 1, strikes)).toBeNull();
});

test("nets read signed, a credit negative", () => {
  expect([signedNet({ Debit: "1.25" }), signedNet({ Credit: "0.50" }), signedNet("Even"), signedNet(null)]).toEqual([1.25, -0.5, 0, null]);
  expect([netOf(1.256), netOf(-0.5), netOf(0)]).toEqual([{ Debit: "1.26" }, { Credit: "0.50" }, "Even"]);
});

test("Set prices reads the kernel's net quote and its net theoretical price", () => {
  const answer = fixture<PayoffAnswer>("wire/options-payoff.json");
  expect([priceOf("best", answer, null), priceOf("worst", answer, null), priceOf("mid", answer, null), priceOf("current", answer, -0.6)]).toEqual([
    Number(answer.quote.bid),
    Number(answer.quote.ask),
    Number(answer.quote.mid),
    -0.6,
  ]);
  // The fixture's rows state no theo, so the kernel's net theo is null; with one, Theo is it.
  expect(priceOf("theor", answer, null)).toBeNull();
  expect(priceOf("theor", { ...answer, quote: { ...answer.quote, theo: "-0.52" } }, null)).toBe(-0.52);
  expect(at(answer.payoff.vertices, Number(answer.payoff.breakevens[0]))).toBeCloseTo(0);
});

test("the builder edits only an option spread on its underlying", () => {
  const on = (symbol: string, legs: SpreadLeg[] | null) => ({ symbol, legs }) as Parameters<typeof draftLegs>[0];
  expect(draftLegs(on("equity:SPY", condor), "equity:SPY")).toHaveLength(4);
  expect(draftLegs(on("equity:SPY", condor), "equity:QQQ")).toEqual([]);
  expect(draftLegs(on("equity:SPY", null), "equity:SPY")).toEqual([]);
  expect(draftLegs(null, "equity:SPY")).toEqual([]);
  // The index's own roots, mixed.
  const calendar = ["SPX", "SPXW"].map((root): SpreadLeg => ({ instrument: optionItem({ root, expiry: "2026-10-23", strike: "6000", right: "Call" }), side: "Buy", ratio: 1 }));
  expect(draftLegs(on("index:$SPX", calendar), "index:$SPX")).toEqual(calendar);
  expect([whatIfName({ days: 5, iv: 0 }), whatIfName({ days: 0, iv: -10 }), whatIfName({ days: 2, iv: 5 })]).toEqual(["Time +5d", "IV −10%", "Time +2d, IV +5%"]);
});

test("a dialog's Apply refuses when the account, stage or draft moved since it opened", () => {
  const asked = { account: "alpaca_paper_0000107", stage: "paper", draft: "a" };
  expect(notSent(asked, asked, "Adjust positions")).toBeNull();
  expect(notSent(asked, { ...asked, stage: "live", account: null }, "Adjust positions")).toBe("Not sent: the account changed to no live account while Adjust positions was open");
  expect(notSent(asked, { ...asked, account: "alpaca_paper_x" }, "Add position")).toBe("Not sent: the account changed to alpaca_paper_x (paper) while Add position was open");
  expect(notSent(asked, { ...asked, draft: "b" }, "Add position")).toBe("Not sent: the draft changed while Add position was open");
});
