import { expect, test } from "bun:test";
import { ejectViewToTsx } from "./eject";
import { filled, type ViewParam } from "./spec";

const strike = (value: number): ViewParam => ({ type: "number", default: value });

test("a strike slider sits inside an option's symbol, the word's own digits after it", () => {
  const params = { lp: strike(345), l: strike(1), lp1: strike(360) };
  expect(filled("spread:buy:1:TSLA270115P00$lp000,sell:1:TSLA270115P00$lp1000", params)).toBe("spread:buy:1:TSLA270115P00345000,sell:1:TSLA270115P00360000");
  expect(filled("index:$SPX,equity:$gone,$lpx", params)).toBe("index:$SPX,equity:$gone,$lpx");
});

test("ejected, it is the state in the same place", () => {
  const source = { product: "options/payoff", words: { symbols: "spread:buy:1:TSLA270115P00$lp000" } };
  const tsx = ejectViewToTsx({ params: { lp: strike(345) }, root: { type: "stack", children: [{ type: "slider", param: "lp" }, { type: "payoff", source }] } }, "view-condor");
  expect(tsx).toContain("`spread:buy:1:TSLA270115P00${lp}000`");
});
