import { expect, test } from "bun:test";
import { tableFromIPC } from "apache-arrow";
import { fixtureRows, type Fixture } from "@taji/kit/test/fixture";
import { ROW_ARROWS, fixture } from "@taji/plugin/test";
import { rowsBodyOf } from "@taji/plugin";
import { QUERY, READ } from "./query";
import { amountOf, compactOf, rowsOf, screenWords } from "@taji/kit/screener/rows";
const screenerFixture = fixture<Fixture>("wire/data-screener.json");

test("the kernel's movers map to rows in its order, each symbol once: `last` the price, `change_pct` the Chg %, `volume`", () => {
  const answer = rowsBodyOf(tableFromIPC(ROW_ARROWS["get/screener"]({ rows: fixtureRows(screenerFixture) })));
  expect(rowsOf(answer)).toEqual([
    { symbol: "ABCD", item: "equity:ABCD", name: null, values: { price: 4.12, chg: 49.82 } },
    { symbol: "WXYZ", item: "equity:WXYZ", name: null, values: { price: 11.5, chg: 33.72 } },
    { symbol: "QRST", item: "equity:QRST", name: null, values: { price: 2.05, chg: -34.92 } },
    { symbol: "SPY", item: "equity:SPY", name: null, values: { vol: 31_250_000 } },
  ]);
});

test("an item on two lists is its first row; a named row keeps its name", () => {
  const row = (symbol: string, list: string, more: object) => ({ rank: 1, symbol, item: `equity:${symbol}`, knowable_utc: 0, name: null, last: null, change: null, change_pct: null, volume: null, list, ...more });
  const answer = { rows: [row("ABC", "gainers", { last: "12.5", change_pct: "25", name: "Abc Inc" }), row("ABC", "most_actives", { volume: "9000000" })] };
  expect(rowsOf(answer)).toEqual([{ symbol: "ABC", item: "equity:ABC", name: "Abc Inc", values: { price: 12.5, chg: 25 } }]);
});

test("a refusal, an empty answer or an unknown shape is no rows, never invented ones", () => {
  for (const answer of [undefined, null, { error: "not_served" }, { rows: [] }, { rows: [{ what: 1 }] }]) expect(rowsOf(answer)).toBeNull();
});

test("the applied pills and the sort are the kernel's words, each figure its column; a sort on a field no row serves asks none", () => {
  const sort = { field: "perf3m", dir: "desc" } as const;
  expect(screenWords([{ field: "price", op: ">", value: null }], sort)).toBe("");
  const words = new URLSearchParams(screenWords([{ field: "price", op: ">", value: 3 }, { field: "chg", op: "<", value: -2.5 }, { field: "vol", op: ">", value: null }], { field: "vol", dir: "asc" }));
  expect([...words]).toEqual([["where", "last.gt.3,change_pct.lt.-2.5"], ["sort_by", "volume.asc"]]);
  expect(screenWords([], { field: "symbol", dir: "desc" })).toBe("&sort_by=symbol.desc");
  expect(new URLSearchParams(screenWords([{ field: "mktcap", op: ">", value: 5e10 }], sort)).get("where")).toBe("mktcap.gt.50000000000");
});

test("figures read in compact words", () => {
  expect(compactOf(13_430_000_000)).toBe("13.43 B");
  expect(compactOf(50_900_000)).toBe("50.9 M");
  expect(compactOf(-2_000_000)).toBe("−2 M");
  expect(amountOf("50M")).toBe(50e6);
  expect(amountOf(" -2.5 ")).toBe(-2.5);
  expect(amountOf("abc")).toBeNull();
});

test("a pill's amount reads a long run of whitespace in linear time", () => {
  // A backtracking read never returns on this input: the test's own timeout is the deadline.
  expect([amountOf(`0${"\t".repeat(200_000)}x`), amountOf(`0${"\t".repeat(200_000)}`), amountOf(`${" ".repeat(200_000)}5 k${" ".repeat(200_000)}`)]).toEqual([null, 0, 5e3]);
});

test("the first query names a list, which the kernel requires of a read with no scan", () => {
  expect(new URLSearchParams(QUERY).get("list")).toBe("percent_change_gainers");
  expect(READ).toBe(`get/screener?${QUERY}`);
});
