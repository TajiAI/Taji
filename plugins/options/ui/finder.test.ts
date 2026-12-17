import { expect, test } from "bun:test";
import type { SpreadLeg } from "@taji/kit/trade/ticket";
import { ASK, finderPath } from "./FinderInputs";
import { keyOf, type Candidate } from "./FinderMode";
import { optionItem } from "./legs";

test("a half-typed spread width is not asked: the route takes only both ends", () => {
  expect(finderPath("equity:SPY", { ...ASK, width: [5, null] })).not.toContain("width=");
  expect(finderPath("equity:SPY", { ...ASK, width: [null, 9] })).not.toContain("width=");
  expect(finderPath("equity:SPY", { ...ASK, width: [5, 15] })).toContain("&width=5:15");
  // Volume and spread take an open end.
  expect(finderPath("equity:SPY", { ...ASK, volume: [10000, null] })).toContain("&volume=10000:");
});

test("SPX's and SPXW's same spread on one date are two rows", () => {
  const leg = (root: string, strike: string, side: "Buy" | "Sell"): SpreadLeg => ({ instrument: optionItem({ root, expiry: "2026-11-20", strike, right: "Call" }), side, ratio: 1 });
  const of = (root: string) => ({ type: "bull_call_spread", expiry: "2026-11-20", formula: ["6000C", "−6050C"], legs: [leg(root, "6000", "Buy"), leg(root, "6050", "Sell")] }) as unknown as Candidate;
  expect(keyOf(of("SPX"))).not.toBe(keyOf(of("SPXW")));
  expect(keyOf(of("SPX"))).toBe(keyOf(of("SPX")));
});
