import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { tableFromIPC } from "apache-arrow";
import { earningsArrow, type Quarter } from "@taji/plugin/test";
import { rowsBodyOf, type Row } from "@taji/plugin";
import type { Earning } from "@taji/kit/calendar/rows";
import type { Cls } from "@taji/kit/chart/instrument";
import { actionsBlocks, badgesOf, joinActions, barOf, colorOf, dateWords, eventsOf, nameOf, tipOf, toneOf, tradeBar, type Tone } from "./events";

const day = (date: string) => Date.parse(`${date}T00:00:00Z`) / 1000;
const bar = (t: number): Row => ({ t, o: 1, h: 1, l: 1, c: 1, v: 1 });
/** Mon 5 Jan to Fri 30 Jan '26, weekdays. */
const DAILY = Array.from({ length: 26 }, (_, k) => day("2026-01-05") + k * 86_400)
  .filter((t) => ![0, 6].includes(new Date(t * 1000).getUTCDay()))
  .map(bar);
/** Mondays from 3 Jun '24. */
const WEEKLY = Array.from({ length: 4 }, (_, k) => bar(day("2024-06-03") + k * 7 * 86_400));
/** The kernel's rows for `quarters`, decoded as the window reads them. */
const served = (...quarters: Quarter[]) => rowsBodyOf(tableFromIPC(earningsArrow(quarters)));
const earning = (date: string, epsEstimate: number | null, epsActual: number | null): Earning => ({
  date,
  session: "post",
  symbol: "AAPL",
  item: "equity:AAPL",
  name: null,
  primary: true,
  epsEstimate,
  epsActual,
  epsSurprise: epsEstimate !== null && epsActual !== null ? epsActual - epsEstimate : null,
  epsSurprisePct: null,
  knowableUtc: null,
  revenueEstimate: null,
  revenueActual: null,
  revenueSurprise: null,
  revenueSurprisePct: null,
});

test("a badge stands on its event's bar: a daily bar by its date, a weekly one by the week it opens", () => {
  expect(barOf(DAILY, "D", "2026-01-05")).toBe(0);
  expect(barOf(DAILY, "D", "2026-01-29")).toBe(18);
  // A Saturday falls on Friday's bar.
  expect(barOf(DAILY, "D", "2026-01-10")).toBe(4);
  expect(barOf(DAILY, "D", "2025-12-31")).toBeNull();
  // Past the last bar (Fri 30 Jan): Wed 4 Feb is three weekdays on.
  expect(barOf(DAILY, "D", "2026-02-04")).toBe(DAILY.length - 1 + 3);
  // The calendar's sessions on, Mon 2 Feb closed: the axis's count, two on; past them, by weekdays.
  const ahead = ["2026-02-03", "2026-02-04", "2026-02-05"];
  expect(barOf(DAILY, "D", "2026-02-04", ahead)).toBe(DAILY.length - 1 + 2);
  expect(barOf(DAILY, "D", "2026-02-10", ahead)).toBe(DAILY.length - 1 + 3 + 3);
  expect(barOf(WEEKLY, "W", "2024-06-11")).toBe(1);
  expect(barOf(WEEKLY, "W", "2024-07-08")).toBe(5);
});

test("events on one bar stack upward, split under dividend, and a later bar draws after an earlier one", () => {
  const events = eventsOf(
    "NVDA",
    {
      earnings: served({ symbol: "NVDA", date: "2024-06-05", estimate: 5.6, actual: 6.12 }),
      actions: {
        rows: [
          { caev: "DVCA", symbol: "NVDA", item: "equity:NVDA", ex_date: "2024-06-11", pay_date: "2024-06-28", amount: "0.01" },
          { caev: "SPLF", symbol: "NVDA", item: "equity:NVDA", ex_date: "2024-06-10", ratio_from: "1", ratio_to: "10" },
        ],
      },
      news: null,
    },
    { earnings: true, dividends: true, splits: true, news: true },
    "2026-09-28",
    "2026-09-30",
  );
  expect(badgesOf(WEEKLY, "W", events).map((one) => [one.kind, one.i, one.level, one.dx])).toEqual([
    ["earnings", 0, 0, 0],
    ["split", 1, 0, 0],
    ["dividend", 1, 1, 0],
  ]);
});

test("earnings and a dividend on one bar: both on the floor, the E drawn last, on top, the D behind it shifted right (AAPL 1W)", () => {
  const events = eventsOf(
    "AAPL",
    {
      earnings: served({ symbol: "AAPL", date: "2024-06-13", estimate: 1.5, actual: 1.6 }),
      actions: { rows: [{ caev: "DVCA", symbol: "AAPL", item: "equity:AAPL", ex_date: "2024-06-11", pay_date: "2024-06-28", amount: "0.25" }] },
      news: null,
    },
    { earnings: true, dividends: true, splits: true, news: true },
    "2026-09-28",
    "2026-09-30",
  );
  expect(badgesOf(WEEKLY, "W", events).map((one) => [one.kind, one.i, one.level, one.dx])).toEqual([
    ["dividend", 1, 0, 8],
    ["earnings", 1, 0, 0],
  ]);
});

test("an 8-K on an earnings day stands beside the E, clear of its box, not behind it", () => {
  const filing = { accession: "a", form: "8-K", filed: "2024-06-13", items: ["2.02"], symbols: ["AAPL"] };
  const events = eventsOf(
    "AAPL",
    { earnings: served({ symbol: "AAPL", date: "2024-06-13", estimate: 1.5, actual: 1.6 }), actions: null, news: null, filings: { rows: [filing] } as never },
    { earnings: true, dividends: true, splits: true, news: true, filings: true },
    "2026-09-28",
    "2026-09-30",
  );
  expect(badgesOf(WEEKLY, "W", events).map((one) => [one.kind, one.level, one.dx])).toEqual([
    ["filing", 0, 20],
    ["earnings", 0, 0],
  ]);
});

test("earnings beat or meet in the up colour, miss in the down, upcoming when not yet reported, neutral where nothing says", () => {
  const tone = (row: Earning) => toneOf(row, "2026-09-30", "2026-09-30");
  expect(tone(earning("2026-01-29", 2.67, 2.84))).toBe("beat");
  expect(tone(earning("2026-01-29", 2.84, 2.84))).toBe("beat");
  expect(tone(earning("2026-01-29", 2.9, 2.84))).toBe("miss");
  expect(tone(earning("2026-10-29", 1.62, null))).toBe("upcoming");
  // Reporting after today's close: not yet reported, on the last bar.
  expect(tone(earning("2026-09-30", 1.62, null))).toBe("upcoming");
  // A past quarter with no actual served: no upcoming badge on a historical bar.
  expect(tone(earning("2026-04-30", 1.62, null))).toBe("neutral");
  // An actual with no estimate: nothing says it beat.
  expect(tone(earning("2026-01-29", null, 2.84))).toBe("neutral");
  expect(tone(earning("2026-04-30", null, null))).toBe("neutral");
  const tokens = readFileSync(new URL(import.meta.resolve("@taji/kit/tokens.css")), "utf8");
  const hex = (tone: Tone) => {
    const name = /var\((--[\w-]+)\)/.exec(colorOf({ kind: "earnings", date: "2026-01-29", tone, row: earning("2026-01-29", null, null) }))![1]!;
    return new RegExp(`${name}:\\s*(#[0-9a-f]{6})`).exec(tokens)![1];
  };
  expect([hex("beat"), hex("miss"), hex("upcoming"), hex("neutral")]).toEqual(["#1fc7a0", "#ff4d5e", "#d500f9", "#8c8c8c"]);
});

test("no served answer, or a setting off, draws no badge", () => {
  const all = { earnings: true, dividends: true, splits: true, news: true };
  const refused = { error: "not_served", product: "earnings", skipped: [] };
  expect(eventsOf("AAPL", { earnings: null, actions: null, news: null }, all, "2026-01-30", "2026-01-30")).toEqual([]);
  expect(eventsOf("AAPL", { earnings: refused, actions: refused, news: refused }, all, "2026-01-30", "2026-01-30")).toEqual([]);
  expect(badgesOf(DAILY, "D", eventsOf("AAPL", { earnings: undefined, actions: undefined, news: undefined }, all, "2026-01-30", "2026-01-30"))).toEqual([]);
  const answer = served({ symbol: "AAPL", date: "2026-01-29", estimate: 2.67, actual: 2.84 });
  expect(eventsOf("AAPL", { earnings: answer, actions: null, news: null }, { ...all, earnings: false }, "2026-01-30", "2026-01-30")).toEqual([]);
  // Another symbol's rows are not this chart's.
  expect(eventsOf("MSFT", { earnings: answer, actions: null, news: null }, all, "2026-01-30", "2026-01-30")).toEqual([]);
});

test("the card's date reads as a short date", () => {
  expect(dateWords("2026-01-29")).toBe("Thu 29 Jan '26");
  expect(dateWords("2026-02-09")).toBe("Mon 09 Feb '26");
  expect(dateWords("2024-06-10")).toBe("Mon 10 Jun '24");
});

test("the actions are asked in fixed five-year blocks covering the first bar's year to the year after today's: new bars and a scroll within a block ask nothing new", () => {
  const block = (from: number) => ({ from: `${from}-01-01`, to: `${from + 4}-12-31` });
  // A 5Y chart keeps its first bars' actions (Oct 2021 on), and the year after today's.
  expect(actionsBlocks("2021-10-04", "2026-10-20")).toEqual([block(2020), block(2025)]);
  expect(actionsBlocks("2021-02-01", "2026-10-21")).toEqual(actionsBlocks("2021-10-04", "2026-10-20"));
  // A chart whose bars all predate the latest years (a frozen pane, a delisted symbol) still asks its own.
  expect(actionsBlocks("2012-03-05", "2026-10-20")).toEqual([block(2010), block(2015), block(2020), block(2025)]);
  // Past today: a declared ex-date ahead is asked for.
  expect(actionsBlocks("2029-03-01", "2029-12-31").at(-1)!.to >= "2030-12-31").toBe(true);
});

test("the blocks' answers join into one; no block with rows joins into none", () => {
  const div = (ex: string) => ({ caev: "DVCA", symbol: "AAPL", item: "equity:AAPL", ex_date: ex, pay_date: ex, amount: "0.25" });
  expect(joinActions([{ rows: [div("2021-11-05")] }, undefined, { error: "not_served" }, { rows: [div("2026-02-09")] }])).toEqual({ rows: [div("2021-11-05"), div("2026-02-09")] });
  expect(joinActions([undefined, { error: "not_served" }])).toBeNull();
});

const news = (at: string) => ({ news: { rows: [{ id: "1", symbols: ["AAPL"], headline: "h", source: "Reuters", published_utc: Date.parse(at) / 1000 }] }, earnings: null, actions: null });
const ON = { earnings: true, dividends: true, splits: true, news: true };

test("an intraday news badge stands on the bar of its time; between sessions on the next bar; after the last bar on the last", () => {
  // 5m bars from 14:30 to 15:25 UTC, 29 Jan '26 (09:30-10:25 New York).
  const rows = Array.from({ length: 12 }, (_, k) => bar(Date.parse("2026-01-29T14:30:00Z") / 1000 + k * 300));
  const at = (iso: string) => badgesOf(rows, "5m", eventsOf("AAPL", news(iso), ON, "2026-01-29", "2026-01-29"))[0]?.i;
  expect(at("2026-01-29T14:52:00Z")).toBe(4);
  expect(at("2026-01-29T18:00:00Z")).toBe(11);
  // Pre-market, the same New York day: the session's first bar.
  expect(at("2026-01-29T14:00:00Z")).toBe(0);
  // A day before the first loaded bar: none.
  expect(at("2026-01-28T20:00:00Z")).toBeUndefined();
  // Bars of two sessions: a story after the first's close, or before the second's open, on the second's first bar.
  const two = [...rows.slice(0, 2).map((one) => bar(one.t - 86_400)), ...rows];
  const on = (iso: string) => badgesOf(two, "5m", eventsOf("AAPL", news(iso), ON, "2026-01-29", "2026-01-29"))[0]?.i;
  expect(on("2026-01-29T12:00:00Z")).toBe(2);
  expect(on("2026-01-28T14:33:00Z")).toBe(0);
});

test("a daily news badge is dated by its New York session: in or before the session that day, after the close the next weekday", () => {
  const date = (iso: string) => eventsOf("AAPL", news(iso), ON, "2026-02-03", "2026-02-03").find((one) => one.kind === "news")?.date;
  // 11:30 New York on Thu 29 Jan (Fri 01:30 in Tokyo): Thursday's bar.
  expect(date("2026-01-29T16:30:00Z")).toBe("2026-01-29");
  expect(date("2026-01-29T12:00:00Z")).toBe("2026-01-29");
  // 20:00 New York Thursday: Friday's session; Friday after the close and Saturday: Monday's.
  expect(date("2026-01-30T01:00:00Z")).toBe("2026-01-30");
  expect(date("2026-01-30T21:30:00Z")).toBe("2026-02-02");
  expect(date("2026-01-31T15:00:00Z")).toBe("2026-02-02");
});

test("weekly bars count by week whatever day a holiday week's bar is stamped", () => {
  // Labor Day week stamped on its first session, Tue 2 Sep '25.
  const rows = [bar(day("2025-08-25")), bar(day("2025-09-02"))];
  expect(barOf(rows, "W", "2025-09-05")).toBe(1);
  expect(barOf(rows, "W", "2025-09-08")).toBe(2);
  expect(barOf(rows, "W", "2025-09-15")).toBe(3);
  expect(barOf(rows, "W", "2025-08-29")).toBe(0);
});

test("a Sunday-dated event stands on the week it opens, the Monday after, not the week before", () => {
  // Sun 9 Jun '24 is the eve of the week of 10 Jun.
  expect(barOf(WEEKLY, "W", "2024-06-09")).toBe(1);
  expect(barOf(WEEKLY, "W", "2024-06-30")).toBe(4);
  // A week stamped on its Sunday is the week that Monday opens.
  const sundays = [bar(day("2024-06-02")), bar(day("2024-06-09"))];
  expect(barOf(sundays, "W", "2024-06-04")).toBe(0);
  expect(barOf(sundays, "W", "2024-06-12")).toBe(1);
});

test("a monthly chart draws no event badge, as the 1M", () => {
  const months = [bar(day("2026-01-01")), bar(day("2026-02-01")), bar(day("2026-03-01"))];
  const events = eventsOf("AAPL", { earnings: served({ symbol: "AAPL", date: "2026-01-29", estimate: 2.67, actual: 2.84 }), actions: null, news: null }, { earnings: true, dividends: true, splits: true, news: true }, "2026-03-01", "2026-03-15");
  expect(events).toHaveLength(1);
  expect(badgesOf(months, "M", events)).toEqual([]);
  expect(badgesOf(DAILY, "D", events)).toHaveLength(1);
});

test("a badge's dashed line stands under the badge, shifted with it behind earnings", () => {
  const source = readFileSync(new URL("./events.tsx", import.meta.url), "utf8");
  const line = source.slice(source.indexOf('className="ev-line"'), source.indexOf('className="ev-badge"'));
  expect(line).toContain("left: Math.round(cx + badge.dx)");
});

test("a day's open-market insider trades are one badge, coloured by its side; awards and other symbols draw none", () => {
  const line = (date: string, code: string, symbol = "AAPL") => ({ symbol, date, code, insider_name: code, accession: `${date}${code}`, line: 1 });
  const insiders = { rows: [line("2026-01-08", "P"), line("2026-01-08", "S"), line("2026-01-08", "A"), line("2026-01-12", "P"), line("2026-01-13", "S", "MSFT")] } as never;
  const on = { earnings: false, dividends: false, splits: false, news: false, insiders: true };
  const events = eventsOf("AAPL", { earnings: null, actions: null, news: null, insiders }, on, "2026-01-30", "2026-01-30");
  expect(events.map((one) => [one.date, one.kind === "insider" ? one.rows.map((row) => row.code) : []])).toEqual([
    ["2026-01-08", ["P", "S"]],
    ["2026-01-12", ["P"]],
  ]);
  expect(events.map(colorOf)).toEqual(["var(--ink-2)", "var(--up)"]);
  expect(badgesOf(DAILY, "D", events).map((one) => [one.i, one.level])).toEqual([
    [3, 0],
    [5, 0],
  ]);
});

test("an earnings badge and a flagged filing say in words what their colour says", () => {
  const earns = (tone: Tone, row: Earning): Parameters<typeof nameOf>[0] => ({ kind: "earnings", date: "2026-01-29", tone, row });
  const row = earning("2026-01-29", 2.67, 2.84);
  expect(nameOf(earns("beat", row))).toBe("Earnings beat, Thu 29 Jan '26");
  expect(nameOf(earns("miss", row))).toBe("Earnings miss, Thu 29 Jan '26");
  expect(nameOf(earns("upcoming", row))).toBe("Earnings upcoming, Thu 29 Jan '26");
  expect(nameOf(earns("neutral", row))).toBe("Earnings, Thu 29 Jan '26");
  expect(tipOf(earns("beat", row))).toBe("Earnings beat");
  expect(tipOf(earns("neutral", row))).toBeUndefined();
  const filing = (flags: string[]): Parameters<typeof nameOf>[0] => ({ kind: "filing", date: "2024-06-13", row: { accession: "a", form: "8-K", filed: "2024-06-13", items: ["5.02"], flags, symbols: ["AAPL"] } as never });
  expect(nameOf(filing(["5.02"]))).toStartWith("8-K, flagged, ");
  expect(tipOf(filing(["5.02"]))).toStartWith("8-K (flagged): ");
  expect(nameOf(filing([]))).toStartWith("8-K, ");
  expect(nameOf(filing([]))).not.toContain("flagged");
  expect(tipOf(filing([]))).toStartWith("8-K: ");
});

test("a trade is marked on the bar it was made in, a daily one by its market's own session", () => {
  const at = (iso: string) => Date.parse(iso) / 1000;
  // 5m bars from 14:30 to 14:55 UTC, Thu 29 Jan '26 (09:30-09:55 New York), then the next morning's first two.
  const five = [...Array.from({ length: 6 }, (_, k) => at("2026-01-29T14:30:00Z") + k * 300), at("2026-01-30T14:30:00Z"), at("2026-01-30T14:35:00Z")].map(bar);
  // Thu 1 to Sun 4 Jan '26, as a market open at weekends has them.
  const all = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04"].map((date) => bar(day(date)));
  const cases: [string, Row[], string, Cls, string, number | null][] = [
    ["a second before the bar's end", five, "5m", "equity", "2026-01-29T14:34:59Z", 0],
    ["its first second", five, "5m", "equity", "2026-01-29T14:35:00Z", 1],
    ["the day's last bar, once the next morning's is there", five, "5m", "equity", "2026-01-29T14:59:49Z", 5],
    ["before the open, on a chart of regular hours", five, "5m", "equity", "2026-01-30T13:00:00Z", 6],
    ["before the bars that are read", five, "5m", "equity", "2026-01-28T15:00:00Z", null],
    // DAILY[3] is Thu 8 Jan, [4] Fri 9, [5] Mon 12.
    ["a day's bar, with the next one there", DAILY, "D", "equity", "2026-01-08T19:00:00Z", 3],
    ["after the close, past midnight in UTC", DAILY, "D", "equity", "2026-01-09T00:30:00Z", 3],
    ["overnight: the next session's", DAILY, "D", "equity", "2026-01-09T01:30:00Z", 4],
    ["a future on Sunday evening: Monday's", DAILY, "D", "future", "2026-01-11T23:30:00Z", 5],
    ["today, before its bar is there: the last", DAILY, "D", "equity", "2026-02-02T14:00:00Z", DAILY.length - 1],
    ["before the first day's bar", DAILY, "D", "equity", "2026-01-02T19:00:00Z", null],
    ["a crypto pair's day turns in UTC", all, "D", "crypto", "2026-01-03T01:00:00Z", 2],
    ["a currency pair's at 17:00 in New York", all, "D", "forex", "2026-01-01T22:30:00Z", 1],
    ["a week's bar", WEEKLY, "W", "equity", "2024-06-13T15:00:00Z", 1],
  ];
  for (const [name, rows, timeframe, cls, iso, i] of cases) expect({ name, i: tradeBar(rows, timeframe, cls, at(iso)) }).toEqual({ name, i });
});
