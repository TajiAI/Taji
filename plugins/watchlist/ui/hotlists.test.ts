import { expect, test } from "bun:test";
import { tableFromIPC } from "apache-arrow";
import { fixtureRows, type Fixture } from "@taji/kit/test/fixture";
import { ROW_ARROWS, fixture } from "@taji/plugin/test";
import { rowsBodyOf } from "@taji/plugin";
import { LISTS, REGIONS, ALL_OFF, UNLINKED, UNSERVED, countryOf, hotRows, listId, queryOf, unservedLine } from "./hotlists";
const screenerFixture = fixture<Fixture>("wire/data-screener.json");

const PILLS = REGIONS.flatMap(([, countries]) => countries.flatMap(([, pills]) => pills));

test("each list asks the kernel by its id for the 20, a pill past US Exchanges as its market; no vendor's scan words", () => {
  expect(LISTS.map(listId)).toEqual([
    "volume_gainers",
    "percent_change_gainers",
    "percent_change_losers",
    "percent_range_gainers",
    "percent_range_losers",
    "gap_gainers",
    "gap_losers",
    "percent_gap_gainers",
    "percent_gap_losers",
  ]);
  expect(queryOf("Percent Change Gainers", "US Exchanges")).toBe("class=equity&list=percent_change_gainers&limit=20");
  expect(queryOf("Volume Gainers", "NASDAQ")).toBe("class=equity&list=volume_gainers&limit=20&market=NASDAQ");
  expect(queryOf("Percent Gap Losers", "TSX")).toBe("class=equity&list=percent_gap_losers&limit=20&market=TSX");
  for (const list of LISTS) for (const pill of PILLS) expect(queryOf(list, pill)).not.toMatch(/scan=|sort=|provider=/);
});

test("rows keep the provider's rank and state only what it answered; an answer holding both sides gives the list's", () => {
  const answer = rowsBodyOf(tableFromIPC(ROW_ARROWS["get/screener"]({ rows: fixtureRows(screenerFixture) })));
  expect(hotRows(answer, "Percent Change Gainers")!.map((row) => [row.symbol, row.last, row.change, row.change_pct, row.volume])).toEqual([
    ["equity:ABCD", 4.12, 1.37, 49.82, null],
    ["equity:WXYZ", 11.5, 2.9, 33.72, null],
  ]);
  expect(hotRows(answer, "Percent Change Losers")!.map((row) => [row.symbol, row.change_pct])).toEqual([["equity:QRST", -34.92]]);
  const scan = { rows: [{ rank: 0, symbol: "HOT", item: "equity:HOT", knowable_utc: 0, name: "Hot Co", last: null, change: null, change_pct: null, volume: null }] };
  expect(hotRows(scan, "Volume Gainers")!.map((row) => [row.symbol, row.last, row.change_pct])).toEqual([["equity:HOT", null, null]]);
});

test("an answer whose rows name the gainers list and hold no losers shows no losers, never the gainers", () => {
  const row = (symbol: string, list: string) => ({ rank: 1, symbol, item: `equity:${symbol}`, knowable_utc: 0, name: null, last: "1", change: "0.1", change_pct: "10", volume: null, list });
  expect(hotRows({ rows: [row("UPP", "percent_change_gainers"), row("BIG", "percent_change_gainers")] }, "Percent Change Losers")).toBeNull();
  expect(hotRows({ rows: [row("UPP", "percent_change_gainers")] }, "Percent Change Gainers")!.map((one) => one.symbol)).toEqual(["equity:UPP"]);
});

test("a refusal or an empty answer is no rows", () => {
  for (const answer of [undefined, null, { error: "not_served" }, { rows: [] }, { rows: [{ what: 1 }] }]) expect(hotRows(answer, "Percent Gap Gainers")).toBeNull();
  expect(hotRows({ rows: [{ symbol: "GAPU", item: "equity:GAPU", rank: 0 }] }, "Percent Gap Gainers")!.map((row) => row.symbol)).toEqual(["equity:GAPU"]);
});

test("a row's class is its item's, never the ask's: a coin and a continuous future in an equity ask", () => {
  const rows = hotRows({ rows: [{ symbol: "BTC/USD", item: "crypto:BTC/USD", rank: 1 }, { symbol: "@ES", item: "continuous:@ES", rank: 2 }] }, "Volume Gainers")!;
  expect(rows.map((row) => [row.symbol, row.class])).toEqual([
    ["crypto:BTC/USD", "crypto"],
    ["continuous:@ES", "future"],
  ]);
});

test("a pill names its country: Canada's exchanges, USA's US Exchanges, an unknown pill USA's", () => {
  expect(countryOf("TSX")).toEqual(["Canada", ["CSE", "NEO", "TSX", "TSXV"]]);
  expect(countryOf("US Exchanges")[0]).toBe("USA");
  expect(countryOf("NOPE")[0]).toBe("USA");
  expect(new Set(PILLS).size).toBe(PILLS.length);
});

test("a hotlist holds the 20 rows", () => {
  const rows = hotRows({ rows: Array.from({ length: 30 }, (_, i) => ({ symbol: `S${i}`, item: `equity:S${i}`, rank: i })) }, "Volume Gainers")!;
  expect(rows.map((row) => row.symbol)).toEqual(Array.from({ length: 20 }, (_, i) => `equity:S${i}`));
});

test("a list no linked provider ranks says so; with nothing linked at all, where to link one", () => {
  const link = (venues: object, data: object) => ({ venues, data }) as Parameters<typeof unservedLine>[0];
  expect(unservedLine(link({}, { databento: null, massive: null }))).toBe(UNLINKED);
  expect(unservedLine(link({ alpaca: { provider: "alpaca" } }, { databento: null, massive: null }))).toBe(UNSERVED);
  expect(unservedLine(link({}, { databento: { tier: "plan", live: true }, massive: null }))).toBe(UNSERVED);
  // A provider switched off (`enabled:false`) serves nothing; one still on keeps the plain line.
  const off = { enabled: false };
  expect(unservedLine(link({}, { databento: null, massive: null, yahoo: off }))).toBe(ALL_OFF);
  expect(unservedLine(link({ alpaca: { provider: "alpaca" } }, { alpaca: off, databento: null, massive: null }))).toBe(ALL_OFF);
  expect(unservedLine(link({ alpaca: { provider: "alpaca" } }, { yahoo: off, databento: null, massive: null }))).toBe(UNSERVED);
  // The link read not yet answered: never claim nothing is linked.
  expect(unservedLine(undefined)).toBe(UNSERVED);
});
