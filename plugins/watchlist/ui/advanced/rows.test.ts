import { expect, test } from "bun:test";
import { type DetailsRow, rowsBodyOf } from "@taji/plugin";
import { tableFromIPC } from "apache-arrow";
import { earningsArrow, type Quarter } from "@taji/plugin/test";
import { earningsQuery } from "./Advanced";
import type { WatchRow } from "@taji/kit/desk/rows";
import { answered, bandsOf, cellsOf, each, headlines, nameOf, slices, storyAt, storyKey, typeOf, upcomingEarnings } from "@taji/kit/advanced/rows";

const kind = (k: string | null) => ({ kind: k }) as DetailsRow;

test("a type is stated, never guessed: an equity without a served kind has none", () => {
  expect(typeOf({ class: "equity" }, null)).toBeNull();
  expect(typeOf({ class: "equity" }, kind("etf"))).toBe("Fund");
  expect(typeOf({ class: "equity" }, kind("stock"))).toBe("Stock");
  expect(typeOf({ class: "future" }, null)).toBe("Futures");
});

test("slices count the stated labels, the largest first", () => {
  expect(slices(["Stock", null, "Fund", "Stock"])).toEqual([
    { label: "Stock", count: 2 },
    { label: "Fund", count: 1 },
  ]);
});

test("earnings within the next 30 days, by date; stories once each, newest first", () => {
  // A read each: a refused symbol's is null.
  const read = (...quarters: Quarter[]) => rowsBodyOf(tableFromIPC(earningsArrow(quarters)));
  const quarter = (symbol: string, date: string): Quarter => ({ symbol, date, estimate: null, actual: null });
  const answers = [read(quarter("AAPL", "2026-11-30"), quarter("AAPL", "2026-10-29")), read(quarter("MSFT", "2026-09-29"), quarter("MSFT", "2026-10-28")), null];
  expect(upcomingEarnings(answers, "2026-09-30").map((row) => `${row.symbol} ${row.date}`)).toEqual(["MSFT 2026-10-28", "AAPL 2026-10-29"]);
  const story = (headline: string, at: string) => ({ headline, source: "Wire", published_utc: Date.parse(at) / 1000 });
  const merged = headlines([{ rows: [story("a", "2026-09-30T10:00:00Z")] }, { rows: [story("a", "2026-09-30T10:00:00Z"), story("b", "2026-09-30T11:00:00Z")] }]);
  expect(merged.map((one) => one.headline)).toEqual(["b", "a"]);
});

test("nothing draws while a read is pending; an error answers as null", () => {
  const pending = { data: undefined, error: null };
  const failed = { data: undefined, error: new Error("down") };
  expect(answered([{ data: 1, error: null }, pending])).toBeNull();
  expect(answered([{ data: 1, error: null }, failed])).toEqual([1, null]);
  expect(answered([])).toEqual([]);
});

test("each row hydrates on its own details read: a pending row keeps its symbol, its name and details cells empty, never —", () => {
  const listed = [{ symbol: "equity:AAPL", class: "equity", last: 190, change_pct: 1.2, change: 2.3, volume: 1000 }, { symbol: "equity:TSLA", class: "equity", last: 240, change_pct: -0.5, change: -1.2, volume: 2000 }] as WatchRow[];
  const reads = [{ data: undefined, error: null }, { data: { name: "Tesla, Inc.", market_cap: "1430000000000", pe: "241.2", dividend_yield: null } as DetailsRow, error: null }];
  const bodies = each(reads);
  const shown = listed.map((row, i) => ({ symbol: row.symbol, name: nameOf(bodies[i]), price: cellsOf("price", row, bodies[i]), financials: cellsOf("financials", row, bodies[i]) }));
  expect(shown.map((one) => one.symbol)).toEqual(["equity:AAPL", "equity:TSLA"]);
  // AAPL's details pend: its name, market cap, P/E and yield are "", its quote cells drawn off the list's row.
  expect(shown[0]!.name).toBe("");
  expect([shown[0]!.price[5], shown[0]!.financials[2], shown[0]!.financials[5]]).toEqual(["", "", ""]);
  expect(shown[0]!.price[0]).toEqual({ kind: "price", n: 190 });
  // Past the close the price is the session's close, the one its change is of.
  expect(cellsOf("price", { ...listed[0]!, session_close: 188 }, null)[0]).toEqual({ kind: "price", n: 188 });
  // TSLA's answered: its name and figures, a yield it does not serve null ("—").
  expect(shown[1]!.name).toBe("Tesla, Inc.");
  expect([shown[1]!.price[5], shown[1]!.financials[2], shown[1]!.financials[5]]).toEqual([{ kind: "big", n: 1430000000000 }, { kind: "ratio", n: 241.2 }, null]);
  expect(JSON.stringify(shown)).not.toContain("—");
  // A refused read answers null: the row is known unserved, its name "—".
  expect(nameOf(each([{ data: undefined, error: new Error("down") }])[0])).toBeNull();
});

test("a tab's rows band per read: an answered read's rows draw while another read pends", () => {
  const read = (...quarters: Quarter[]) => rowsBodyOf(tableFromIPC(earningsArrow(quarters)));
  const answers = each([{ data: read({ symbol: "AAPL", date: "2026-10-29", estimate: null, actual: null }), error: null }, { data: undefined, error: null }]);
  expect(answers[1]).toBeUndefined();
  expect(upcomingEarnings(answers, "2026-09-30").map((row) => `${row.symbol} ${row.date}`)).toEqual(["AAPL 2026-10-29"]);
  expect(answered([{ data: answers[0], error: null }, { data: undefined, error: null }])).toBeNull();
});

test("a row without the band's date is its own band, never today's", () => {
  const rows = [
    { s: "A", paid: "2026-10-14" },
    { s: "B", paid: null },
    { s: "C", paid: "2026-10-20" },
  ];
  expect(bandsOf(rows, (row) => row.paid, "2026-10-15").map(([band, group]) => [band, group.map((row) => row.s)])).toEqual([
    ["Today & yesterday", ["A"]],
    ["Next 30 days", ["C"]],
    ["Date not served", ["B"]],
  ]);
});

test("a symbol's earnings ask a year back through 30 days on, encoded as listed", () => {
  expect(earningsQuery("equity:AAPL", "2026-09-30")).toBe("symbols=equity%3AAAPL&from=2025-09-30&to=2026-10-30");
  expect(earningsQuery("equity:BRK.B", "2026-01-15")).toBe("symbols=equity%3ABRK.B&from=2025-01-15&to=2026-02-14");
});

test("an open story stays open on itself as more symbols' news reads answer and the list re-sorts", () => {
  const story = (headline: string, at: string) => ({ id: headline, headline, source: "Wire", published_utc: Date.parse(at) / 1000 });
  const first = headlines([{ rows: [story("a", "2026-09-30T10:00:00Z")] }, undefined]);
  const open = storyKey(first[0]!);
  // TSLA's read answers with a newer story, which sorts above the open one.
  const later = headlines([{ rows: [story("a", "2026-09-30T10:00:00Z")] }, { rows: [story("b", "2026-09-30T11:00:00Z")] }]);
  // The index the row was clicked at now holds another story; the key still finds the open one.
  expect(later[0]!.headline).toBe("b");
  expect(later[storyAt(later, open)!]!.headline).toBe("a");
  expect(storyAt(later, null)).toBeNull();
  expect(storyAt([], open)).toBeNull();
});
