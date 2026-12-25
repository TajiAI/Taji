import { expect, test } from "bun:test";
import { tableFromIPC } from "apache-arrow";
import { dataAnswer, earningsArrow, economicAnswer, ROW_ARROWS, type Quarter, fixture } from "@taji/plugin/test";
import { fixtureRows, type Fixture } from "@taji/kit/test/fixture";
import { rowsBodyOf } from "@taji/plugin";
import { dividendsOf, earningsOf, economicOf, economicText, inWeek, iposOf, mondayOf, splitRow, splitsOf, stampIn } from "@taji/kit/calendar/rows";
const actionsFixture = fixture<Fixture>("wire/data-corporate_actions.json");

const MONDAY = "2026-10-12";

const served = (...quarters: Quarter[]) => rowsBodyOf(tableFromIPC(earningsArrow(quarters)));

test("the kernel's earnings map to rows: the report date, bmo and amc as before the open and after the close, the kernel's surprise", () => {
  const rows = earningsOf(
    served(
      { symbol: "FHN", date: "2026-10-15", timing: "bmo", estimate: 0.5, actual: 0.55 },
      { symbol: "AAPL", date: "2026-10-16", timing: "amc", estimate: 2, actual: 1.5 },
      { symbol: "MSFT", date: "2026-10-14", timing: null, estimate: null, actual: null },
    ),
  );
  expect(rows).toEqual([
    { date: "2026-10-15", session: "pre", symbol: "FHN", item: "equity:FHN", name: null, primary: false, fiscalYear: null, fiscalPeriod: null, epsEstimate: 0.5, epsActual: 0.55, epsSurprise: 0.05, epsSurprisePct: 10, knowableUtc: expect.any(Number), revenueEstimate: null, revenueActual: null, revenueSurprise: null, revenueSurprisePct: null },
    { date: "2026-10-16", session: "post", symbol: "AAPL", item: "equity:AAPL", name: null, primary: false, fiscalYear: null, fiscalPeriod: null, epsEstimate: 2, epsActual: 1.5, epsSurprise: -0.5, epsSurprisePct: -25, knowableUtc: expect.any(Number), revenueEstimate: null, revenueActual: null, revenueSurprise: null, revenueSurprisePct: null },
    { date: "2026-10-14", session: null, symbol: "MSFT", item: "equity:MSFT", name: null, primary: false, fiscalYear: null, fiscalPeriod: null, epsEstimate: null, epsActual: null, epsSurprise: null, epsSurprisePct: null, knowableUtc: expect.any(Number), revenueEstimate: null, revenueActual: null, revenueSurprise: null, revenueSurprisePct: null },
  ]);
});

test("an economic row's served verdict reaches the window through the kernel's Arrow", async () => {
  const answer = dataAnswer("get/economic", economicAnswer([{ event: "cpi.yoy", title: "CPI YoY", date: "2026-10-14", time_utc: 1_760_445_000, actual: "2.9", estimate: "3.1", headline: true, verdict: "beat" }], ["yahoo"]), new URLSearchParams())!;
  const rows = economicOf(rowsBodyOf(tableFromIPC(new Uint8Array(await answer.arrayBuffer()))));
  expect(rows?.map((row) => row.verdict)).toEqual(["beat"]);
});

test("a listed row carries the kernel's name and primary; a row stating neither is unnamed and not primary", () => {
  const rows = earningsOf(served({ symbol: "AAPL", name: "Apple Inc.", primary: true, date: "2026-10-29", estimate: 2.5, actual: null }, { symbol: "NSRGY", date: "2026-10-29", estimate: 1.1, actual: null }));
  expect(rows?.map(({ symbol, name, primary }) => [symbol, name, primary])).toEqual([
    ["AAPL", "Apple Inc.", true],
    ["NSRGY", null, false],
  ]);
  const dividend = { id: "D1", symbol: "KO", item: "equity:KO", knowable_utc: 0, caev: "DVCA", ex_date: "2026-10-14", amount: "0.5", name: "The Coca-Cola Company", primary: true };
  expect(dividendsOf({ rows: [dividend] })?.map(({ name, primary }) => [name, primary])).toEqual([["The Coca-Cola Company", true]]);
});

test("revenue maps as the kernel joins it: its surprise only off one provider's pair", () => {
  const rows = earningsOf(
    served(
      { symbol: "AAPL", date: "2026-01-29", estimate: 2.5, actual: 3, revenueEstimate: { value: 100e9, by: "massive" }, revenueActual: { value: 110e9, by: "massive" } },
      { symbol: "AAPL", date: "2026-04-30", estimate: 2, actual: 2.1, revenueActual: { value: 90e9, by: "edgar" } },
      { symbol: "AAPL", date: "2026-10-29", estimate: 2.5, actual: null, revenueEstimate: { value: 120e9, by: "yahoo" } },
    ),
  );
  expect(rows?.map(({ revenueEstimate, revenueActual, revenueSurprise, revenueSurprisePct }) => [revenueEstimate, revenueActual, revenueSurprise, revenueSurprisePct])).toEqual([
    [100e9, 110e9, 10e9, 10],
    [null, 90e9, null, null],
    [120e9, null, null, null],
  ]);
});

test("a refusal, an unknown shape or no rows is no earnings", () => {
  for (const answer of [null, undefined, { error: "not_served", product: "earnings" }, { rows: [{ symbol: "X" }] }, served()]) expect(earningsOf(answer)).toBeNull();
});

test("the kernel's cash dividends (`DVCA`) map to rows; splits are left out", () => {
  const answer = {
    rows: [
      { id: "E1", symbol: "KO", item: "equity:KO", knowable_utc: 0, caev: "DVCA", ex_date: "2026-10-14", record_date: "2026-10-14", pay_date: "2026-10-28", amount: "0.5", currency: "USD", ratio_from: null, ratio_to: null },
      { id: "E2", symbol: "KO", item: "equity:KO", knowable_utc: 0, caev: "SPLF", ex_date: "2026-10-14", pay_date: null, amount: null, ratio_from: "1", ratio_to: "2" },
    ],
  };
  expect(inWeek(dividendsOf(answer), MONDAY)).toEqual([{ date: "2026-10-14", symbol: "KO", item: "equity:KO", name: null, primary: false, amount: 0.5, currency: "USD", paid: "2026-10-28", recorded: "2026-10-14", declared: null, yield: null }]);
});

test("the wire fixture's corporate actions read as dividends", () => {
  const answer = rowsBodyOf(tableFromIPC(ROW_ARROWS["get/corporate_actions"]({ rows: fixtureRows(actionsFixture) })));
  expect(dividendsOf(answer)).toEqual([
    { date: "2026-06-20", symbol: "SPY", item: "equity:SPY", name: null, primary: false, amount: 1.5, currency: "USD", paid: "2026-07-31", recorded: "2026-06-20", declared: "2026-06-19", yield: null },
    { date: "2026-09-19", symbol: "SPY", item: "equity:SPY", name: null, primary: false, amount: 1.75, currency: "USD", paid: "2026-10-30", recorded: "2026-09-19", declared: "2026-09-18", yield: null },
  ]);
});

test("forward and reverse splits (`SPLF`, `SPLR`) read `ratio_from` shares into `ratio_to`; a dividend is none", () => {
  const split = (caev: string, from: string, to: string) => ({ id: caev, symbol: "NVDA", item: "equity:NVDA", knowable_utc: 0, caev, ex_date: "2024-06-10", ratio_from: from, ratio_to: to });
  expect(splitsOf({ rows: [split("SPLF", "1", "10"), split("SPLR", "20", "1"), { ...split("DVCA", "1", "1"), amount: "0.01" }] })).toEqual([
    { date: "2024-06-10", symbol: "NVDA", item: "equity:NVDA", name: null, primary: false, from: 1, to: 10 },
    { date: "2024-06-10", symbol: "NVDA", item: "equity:NVDA", name: null, primary: false, from: 20, to: 1 },
  ]);
});

test("a split reads `Split <to>-for-<from>` on the Dividends tab", () => {
  const nvda = splitRow({ date: "2024-06-10", symbol: "NVDA", item: "equity:NVDA", name: "NVIDIA Corporation", primary: true, from: 1, to: 10 });
  expect([nvda.split, nvda.name, nvda.primary, splitRow({ date: "2024-06-10", symbol: "X", item: "equity:X", name: null, primary: false, from: 20, to: 1 }).split]).toEqual(["Split 10-for-1", "NVIDIA Corporation", true, "Split 1-for-20"]);
});

test("the kernel's ipos map by listing day; a row without one is none", () => {
  const answer = {
    rows: [
      { symbol: "MSGR", item: "equity:MSGR", knowable_utc: 0, company: "MSG Rangers Corp.", exchange: "NYSE", status: "expected", listing_date: "2026-10-14", price_low: "19", price_high: "21", offer_price: null, shares: "10000000", currency: "USD" },
      { symbol: "LATE", item: "equity:LATE", knowable_utc: 0, status: "expected", listing_date: null },
    ],
  };
  expect(iposOf(answer)).toEqual([{ date: "2026-10-14", symbol: "MSGR", item: "equity:MSGR", company: "MSG Rangers Corp.", exchange: "NYSE", status: "expected", offerPrice: null, priceLow: 19, priceHigh: 21, shares: 10_000_000, currency: "USD" }]);
  expect(iposOf({ error: "not_served", product: "ipos" })).toBeNull();
});

test("a refusal, an unknown shape or a week with nothing is no dividends, never invented ones", () => {
  for (const answer of [null, { error: "not_served", product: "corporate_actions" }, { rows: [{ symbol: "X" }] }, { rows: [] }]) expect(inWeek(dividendsOf(answer), MONDAY)).toEqual([]);
  const later = { rows: [{ id: "E3", symbol: "KO", item: "equity:KO", knowable_utc: 0, caev: "DVCA", ex_date: "2026-10-19", pay_date: null, amount: "0.5" }] };
  expect(inWeek(dividendsOf(later), MONDAY)).toEqual([]);
});

test("the week and the clock are the display zone's", () => {
  expect(mondayOf("2026-10-15")).toBe(MONDAY);
  expect(mondayOf("2026-10-18")).toBe(MONDAY);
  expect(mondayOf(MONDAY)).toBe(MONDAY);
  expect(stampIn(Date.UTC(2026, 9, 16, 3, 30), "America/New_York")).toBe("2026-10-15 23:30");
});

test("the kernel's economic rows map with their figures; an unlanded or undated one keeps its nulls", () => {
  const rows = economicOf({
    rows: [
      { event: "nfp.payrolls", knowable_utc: 1, release: "nfp", name: "Non-Farm Payrolls", title: "Nonfarm Payrolls", country: "US", date: "2026-10-02", time_utc: 1790942400, actual: "100", estimate: "120", prior: "110", prior_revised_from: "105", unit: "thousands", decimals: 0, headline: true, values: "fred" },
      { event: "eu.hicp_flash_yy", knowable_utc: 1, release: null, name: "HICP Flash YY*", title: "HICP Flash YY", country: "EU", date: "2026-10-02", time_utc: null, actual: null, estimate: null, prior: "2", prior_revised_from: null, unit: null, decimals: null, headline: false, values: "yahoo" },
    ],
  });
  expect(rows).toEqual([
    { event: "nfp.payrolls", release: "nfp", title: "Nonfarm Payrolls", country: "US", date: "2026-10-02", timeUtc: 1790942400, actual: 100, estimate: 120, prior: 110, revisedFrom: 105, unit: "thousands", decimals: 0, headline: true, verdict: null },
    { event: "eu.hicp_flash_yy", release: null, title: "HICP Flash YY", country: "EU", date: "2026-10-02", timeUtc: null, actual: null, estimate: null, prior: 2, revisedFrom: null, unit: null, decimals: null, headline: false, verdict: null },
  ]);
  expect(economicOf({ rows: [{ event: "x.y", date: "2026-10-02" }] })![0]!.title).toBe("x.y");
  for (const answer of [null, { error: "not_linked", provider: "fred" }, { rows: [{ event: "x" }] }, { rows: [] }]) expect(economicOf(answer)).toBeNull();
});

test("economic figures are written in their unit", () => {
  expect(economicText(0.6, "percent", 1)).toBe("0.6%");
  expect(economicText(-0.1, "percent", 1)).toBe("-0.1%");
  expect(economicText(-0.0001, "percent", 1)).toBe("0.0%");
  expect(economicText(29, "thousands", 0)).toBe("29K");
  expect(economicText(7227, "thousands", 0)).toBe("7.23M");
  expect(economicText(218000, "count", 0)).toBe("218K");
  expect(economicText(-59600, "usd_millions", 0)).toBe("-59.6B");
  expect(economicText(0.6, null, null)).toBe("0.6");
  expect(economicText(1926, null, null)).toBe("1926");
  expect(economicText(-59.6, null, null)).toBe("-59.6");
  expect(economicText(51.1, null, null)).toBe("51.1");
  expect(economicText(-60_000_000_000, null, 0)).toBe("-60B");
  expect(economicText(218_000, null, 0)).toBe("218K");
  expect(economicText(null, "percent", 1)).toBeNull();
});
