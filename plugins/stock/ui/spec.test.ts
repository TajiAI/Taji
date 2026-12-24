import { expect, test } from "bun:test";
import { ejectViewToTsx } from "./eject";
import { filled, spoken, type ViewParam } from "./spec";

const strike = (value: number): ViewParam => ({ type: "number", default: value });

test("a strike slider sits inside an option's symbol, the word's own digits after it", () => {
  const params = { lp: strike(345), l: strike(1), lp1: strike(360) };
  expect(filled("spread:buy:1:TSLA270115P00$lp000,sell:1:TSLA270115P00$lp1000", params)).toBe("spread:buy:1:TSLA270115P00345000,sell:1:TSLA270115P00360000");
  expect(filled("index:$SPX,equity:$gone,$lpx", params)).toBe("index:$SPX,equity:$gone,$lpx");
});

test("a sentence says each param as its control shows it, and leaves a figure's braces", () => {
  const params: Record<string, ViewParam> = {
    sym: { type: "symbol", default: "equity:NVDA" },
    half: strike(0.5),
    on: { type: "toggle", default: true },
    off: { type: "toggle", default: false },
    span: { type: "select", default: "D", options: [{ value: "D", label: "Daily" }] },
    bare: { type: "select", default: "W", options: [{ value: "W" }] },
  };
  for (const [written, said] of [
    ["$sym, $half, $on, $off, $span and $bare", "NVDA, 0.5, on, off, Daily and W"],
    ["$sym at {last}, {sym} and {$sym}", "NVDA at {last}, {sym} and {$sym}"],
    ["$SPX, $50, $5bn", "$SPX, $50, $5bn"],
  ])
    expect(spoken(written!, params)).toBe(said!);
});

test("ejected, it is the state in the same place", () => {
  const source = { product: "options/payoff", words: { symbols: "spread:buy:1:TSLA270115P00$lp000" } };
  const tsx = ejectViewToTsx({ params: { lp: strike(345) }, root: { type: "stack", children: [{ type: "slider", param: "lp" }, { type: "payoff", source }] } }, "view-condor");
  expect(tsx).toContain("`spread:buy:1:TSLA270115P00${lp}000`");
});
