import { expect, test } from "bun:test";
import { delayOf, type FreshRow, type FreshSource } from "./fresh";

const source = (name: string, lag_s: number): FreshSource => ({ source: name, lag_s, how: "poll", every_s: 60, symbols_at_once: "any", hours: null, why: null });
const row = (...sources: FreshSource[]): FreshRow => ({ class: "equity", product: "quotes", granularity: null, freshest: { source: sources[0]!.source, lag_s: sources[0]!.lag_s }, sources });

test("a source is delayed from a minute behind, at its smallest such lag; under a minute or unnamed, it is not", () => {
  const fresh = [row(source("yahoo", 900), source("alpaca", 0)), row(source("yahoo", 1200), source("alpaca", 59))];
  expect(delayOf(fresh, "yahoo")).toEqual({ provider: "yahoo", delay_s: 900 });
  expect(delayOf(fresh, "alpaca")).toBeNull();
  expect(delayOf([row(source("alpaca", 60))], "alpaca")).toEqual({ provider: "alpaca", delay_s: 60 });
  expect(delayOf(fresh, "databento")).toBeNull();
});
