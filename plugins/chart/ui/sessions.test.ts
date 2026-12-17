import { expect, test } from "bun:test";
import type { Cls } from "@taji/kit/chart/instrument";
import type { Row } from "@taji/plugin";
import { aheadPath, calendarPath, closePath, dayLine, extendedAt, extendedTagged, hoursOf, marketAt, nowPath, oneSession, sessionBands, sessionBreaks, tradingHours, type CalendarNode } from "./sessions";

/** Bars `step` seconds apart (5m) from `from` to `to` inclusive, ISO UTC. */
const grid = (from: string, to: string, step = 300): Row[] => {
  const rows: Row[] = [];
  for (let t = Date.parse(from) / 1000; t <= Date.parse(to) / 1000; t += step) rows.push({ t, o: 1, h: 1, l: 1, c: 1, v: 1 });
  return rows;
};

const at = (iso: string | undefined) => (iso ? Date.parse(iso) / 1000 : null);

/** A calendar answer: each day its date, its open and close, and its extended open and close if it has them, ISO UTC. */
const calendar = (...days: [string, string, string, string?, string?][]): CalendarNode => ({
  calendar: "us-equities",
  sessions: days.map(([date, open, close, extOpen, extClose]) => ({
    date,
    open_utc: at(open)!,
    close_utc: at(close)!,
    ext_open_utc: at(extOpen),
    ext_close_utc: at(extClose),
    early: false,
  })),
});

const JUNE_15 = calendar(["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:00Z", "2026-06-15T08:00Z", "2026-06-16T00:00Z"]);
const NOV_29 = calendar(["2024-11-29", "2024-11-29T14:30Z", "2024-11-29T18:00Z", "2024-11-29T09:00Z", "2024-11-29T22:00Z"]);

/** Each band as its kind and its first and last bars' UTC instants. */
const read = (rows: Row[], cal: CalendarNode, cls: Cls = "equity") =>
  sessionBands(rows, cls, cal).map((b) => [
    b.kind,
    new Date(rows[b.i0]!.t * 1000).toISOString().slice(0, 16),
    new Date(rows[b.i1]!.t * 1000).toISOString().slice(0, 16),
  ]);

test("a summer day: before the open is pre, from the close to 20:00 ET post, the session bare", () => {
  expect(read(grid("2026-06-15T08:00Z", "2026-06-16T00:30Z"), JUNE_15)).toEqual([
    ["pre", "2026-06-15T08:00", "2026-06-15T13:25"],
    ["post", "2026-06-15T20:00", "2026-06-15T23:55"],
  ]);
});

test("a half day's post-market starts at its 13:00 close", () => {
  expect(read(grid("2024-11-29T14:00Z", "2024-11-29T20:00Z"), NOV_29)).toEqual([
    ["pre", "2024-11-29T14:00", "2024-11-29T14:25"],
    ["post", "2024-11-29T18:00", "2024-11-29T20:00"],
  ]);
});

test("a half day's bars after its 17:00 ET extended close are bare; Thanksgiving night's are overnight", () => {
  const rows = ["2024-11-29T08:00Z", "2024-11-29T10:00Z", "2024-11-29T19:00Z", "2024-11-29T23:00Z"].flatMap((t) => grid(t, t));
  expect(read(rows, NOV_29)).toEqual([
    ["overnight", "2024-11-29T08:00", "2024-11-29T08:00"],
    ["pre", "2024-11-29T10:00", "2024-11-29T10:00"],
    ["post", "2024-11-29T19:00", "2024-11-29T19:00"],
  ]);
});

test("an equity's overnight runs 20:00 to the next 04:00 ET: pre, the session bare, post, overnight, pre", () => {
  const cal = calendar(
    ["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:00Z", "2026-06-15T08:00Z", "2026-06-16T00:00Z"],
    ["2026-06-16", "2026-06-16T13:30Z", "2026-06-16T20:00Z", "2026-06-16T08:00Z", "2026-06-17T00:00Z"],
  );
  expect(read(grid("2026-06-15T08:00Z", "2026-06-16T13:55Z"), cal)).toEqual([
    ["pre", "2026-06-15T08:00", "2026-06-15T13:25"],
    ["post", "2026-06-15T20:00", "2026-06-15T23:55"],
    ["overnight", "2026-06-16T00:00", "2026-06-16T07:55"],
    ["pre", "2026-06-16T08:00", "2026-06-16T13:25"],
  ]);
});

test("an equity's Friday night and weekend are not overnight; Sunday from 20:00 ET is", () => {
  const cal = calendar(
    ["2026-06-12", "2026-06-12T13:30Z", "2026-06-12T20:00Z", "2026-06-12T08:00Z", "2026-06-13T00:00Z"],
    ["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:00Z", "2026-06-15T08:00Z", "2026-06-16T00:00Z"],
  );
  const rows = ["2026-06-13T01:00Z", "2026-06-14T15:00Z", "2026-06-15T00:00Z", "2026-06-15T07:55Z"].flatMap((t) => grid(t, t));
  expect(read(rows, cal)).toEqual([
    ["closed", "2026-06-14T15:00", "2026-06-14T15:00"],
    ["overnight", "2026-06-15T00:00", "2026-06-15T07:55"],
  ]);
  expect(read(rows, cal, "option")).toEqual([["closed", "2026-06-14T15:00", "2026-06-15T00:00"]]);
});

test("a day the calendar does not list shades closed", () => {
  expect(read(grid("2024-11-28T15:00Z", "2024-11-28T16:00Z"), NOV_29)).toEqual([["closed", "2024-11-28T15:00", "2024-11-28T16:00"]]);
});

test("regular-hours bars shade nothing, and nothing shades before the calendar is read", () => {
  const rows = grid("2026-06-15T13:30Z", "2026-06-15T19:55Z");
  expect(sessionBands(rows, "equity", JUNE_15)).toEqual([]);
  expect(sessionBands(grid("2026-06-15T08:00Z", "2026-06-15T10:00Z"), "equity", undefined)).toEqual([]);
});

test("an option's one session shades nothing around it, and a day it does not trade closed", () => {
  const spy = calendar(["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:15Z"]);
  expect(read(grid("2026-06-15T08:00Z", "2026-06-16T00:30Z"), spy, "option")).toEqual([]);
  expect(read(grid("2026-06-14T15:00Z", "2026-06-14T15:00Z"), spy, "option")).toEqual([["closed", "2026-06-14T15:00", "2026-06-14T15:00"]]);
});

test("an option reads its root's and expiry's hours", () => {
  const rows = grid("2026-06-15T08:00Z", "2026-06-16T00:30Z");
  expect(calendarPath(rows, "option", "SPXW260615C05000000")).toBe("calendar/option?from=2026-06-01&to=2026-06-30&root=SPXW&expiry=2026-06-15");
  expect(nowPath(rows[0]!.t, "option", "SPY   260619P00600000")).toBe("calendar/option?from=2026-06-15&to=2026-06-23&root=SPY&expiry=2026-06-19");
  expect(aheadPath(rows, "option", "AAPL261218C00200000")).toContain("&root=AAPL&expiry=2026-12-18");
  expect(nowPath(rows[0]!.t, "option")).toBe("calendar/option?from=2026-06-15&to=2026-06-23");
});

test("a future shades Globex outside the cash session as one kind", () => {
  const cal = calendar(
    ["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:00Z"],
    ["2026-06-16", "2026-06-16T13:30Z", "2026-06-16T20:00Z"],
  );
  expect(read(grid("2026-06-15T12:00Z", "2026-06-16T14:00Z"), cal, "future")).toEqual([
    ["eth", "2026-06-15T12:00", "2026-06-15T13:25"],
    ["eth", "2026-06-15T20:00", "2026-06-16T13:25"],
  ]);
});

/** ES 30m bars on the Globex tape from 09:30 ET 2026-06-15 to 13:00 ET 2026-06-16, the 17:00 to 18:00 halt taking no bar; Globex days as the kernel answers them. */
const ES_DAYS: CalendarNode = {
  ...calendar(
    ["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:15Z", "2026-06-14T22:00Z", "2026-06-15T21:00Z"],
    ["2026-06-16", "2026-06-16T13:30Z", "2026-06-16T20:15Z", "2026-06-15T22:00Z", "2026-06-16T21:00Z"],
  ),
  calendar: "cme-equity-index-futures",
};
const tape = grid("2026-06-15T13:30Z", "2026-06-16T17:00Z").filter((row) => row.t % 1800 === 0 && !(row.t >= at("2026-06-15T21:00Z")! && row.t < at("2026-06-15T22:00Z")!));

/** The tape's RTH bars alone: 09:30 to 16:15 ET each day. */
const rth = tape.filter((row) => (row.t >= at("2026-06-15T13:30Z")! && row.t < at("2026-06-15T20:15Z")!) || row.t >= at("2026-06-16T13:30Z")!);

test("a future's electronic view shades from 16:15, the 16:30 bar to the overnight's 09:00, its 16:00 bar bare", () => {
  expect(read(tape, ES_DAYS, "future")).toEqual([["eth", "2026-06-15T20:30", "2026-06-16T13:00"]]);
});

test("a future's RTH rows lie inside the session, so they shade nothing", () => {
  expect(read(rth, ES_DAYS, "future")).toEqual([]);
});

test("RTH's session break is each 09:30 bar, off the Globex open before it", () => {
  expect(sessionBreaks(rth, "future", undefined, ES_DAYS).map((i) => rth[i]!.t)).toEqual([at("2026-06-16T13:30Z")!]);
  // The electronic tape breaks at its 18:00 open.
  expect(sessionBreaks(tape, "future", undefined, ES_DAYS).map((i) => tape[i]!.t)).toEqual([at("2026-06-15T22:00Z")!]);
});

test("the read is whole New York months, at most 400 days; a crypto pair and an index read none", () => {
  const rows = grid("2026-06-15T08:00Z", "2026-06-16T00:30Z");
  expect(calendarPath(rows, "equity")).toBe("calendar/equity?from=2026-06-01&to=2026-06-30");
  expect(calendarPath([...grid("2024-01-02T15:00Z", "2024-01-02T15:00Z"), ...rows], "future")).toBe(
    "calendar/future?from=2025-05-27&to=2026-06-30",
  );
  expect(calendarPath(rows, "future", "ZCZ26")).toBe("calendar/future?from=2026-06-01&to=2026-06-30&root=ZC");
  expect(calendarPath(rows, "future_option", "NQZ26 C30750")).toBe("calendar/future_option?from=2026-06-01&to=2026-06-30&root=NQ");
  expect(calendarPath(rows, "future", "@ES")).toBe("calendar/future?from=2026-06-01&to=2026-06-30&root=ES");
  expect(calendarPath(rows, "crypto")).toBeNull();
  expect(calendarPath(rows, "index")).toBeNull();
  expect(sessionBands(rows, "crypto", JUNE_15)).toEqual([]);
});

test("every dated or continuous future reads its root's calendar, crude's and the micros' alike", () => {
  const rows = grid("2026-06-15T08:00Z", "2026-06-16T00:30Z");
  expect(calendarPath(rows, "future", "CLZ26")).toBe("calendar/future?from=2026-06-01&to=2026-06-30&root=CL");
  expect(nowPath(rows[0]!.t, "future_option", "GCZ26 C2500")).toBe("calendar/future_option?from=2026-06-15&to=2026-06-23&root=GC");
  expect(aheadPath(rows, "future", "MCLZ26")).toContain("&root=MCL");
  expect(aheadPath(rows, "future", "MESZ26")).toBe("calendar/future?from=2026-06-17&to=2027-07-21&root=MES");
  expect(aheadPath(rows, "future", "ZCZ26")).toContain("&root=ZC");
  expect(nowPath(rows[0]!.t, "future", "@LE")).toBe("calendar/future?from=2026-06-15&to=2026-06-23&root=LE");
  expect(closePath("future", "2026-06-15", "ZC1!")).toBe("calendar/future?from=2026-06-15&to=2026-06-15&root=ZC");
  expect(calendarPath(rows, "future", "CL.c.0")).toContain("&root=CL");
  expect(aheadPath(rows, "equity")).toBe("calendar/equity?from=2026-06-17&to=2027-07-21");
});

test("a daily chart of a pair reads no calendar, which the kernel refuses; a forming day of a stock counts to its close", () => {
  const rows = grid("2026-06-15T08:00Z", "2026-06-16T00:30Z");
  for (const cls of ["forex", "crypto"] as const) {
    expect(aheadPath(rows, cls)).toBeNull();
    expect(closePath(cls, "2026-06-15")).toBeNull();
  }
  expect(closePath("equity", "2026-06-15")).toBe("calendar/equity?from=2026-06-15&to=2026-06-15");
  expect(closePath("future", "2026-06-15")).toBe("calendar/future?from=2026-06-15&to=2026-06-15");
  expect(closePath("future", "2026-06-15", "ZCZ26")).toBe("calendar/future?from=2026-06-15&to=2026-06-15&root=ZC");
  expect(closePath("option", "2026-06-15", "SPY270115C00600000")).toBe("calendar/option?from=2026-06-15&to=2026-06-15&root=SPY&expiry=2027-01-15");
});

const JUNE_15_16 = calendar(
  ["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:00Z", "2026-06-15T08:00Z", "2026-06-16T00:00Z"],
  ["2026-06-16", "2026-06-16T13:30Z", "2026-06-16T20:00Z", "2026-06-16T08:00Z", "2026-06-17T00:00Z"],
);

test("an equity's market by the hour: pre-market, open until post-market, post-market, then overnight until the next pre-market", () => {
  expect(marketAt(at("2026-06-15T09:00Z")!, "equity", JUNE_15_16)).toEqual({ market: "pre", event: "open", at: at("2026-06-15T13:30Z") });
  expect(marketAt(at("2026-06-15T15:00Z")!, "equity", JUNE_15_16)).toEqual({ market: "open", event: "post", at: at("2026-06-15T20:00Z") });
  expect(marketAt(at("2026-06-15T21:00Z")!, "equity", JUNE_15_16)).toEqual({ market: "post", event: "close", at: at("2026-06-16T00:00Z") });
  expect(marketAt(at("2026-06-16T02:00Z")!, "equity", JUNE_15_16)).toEqual({ market: "overnight", event: "pre", at: at("2026-06-16T08:00Z") });
  expect(marketAt(at("2026-06-17T02:00Z")!, "equity", JUNE_15_16)).toEqual({ market: "closed", event: null, at: null });
});

/** Fri 9, Mon 12 and Tue 13 October 2026 (EDT), each 04:00–20:00 ET around 09:30–16:00. */
const OCT_9_13 = calendar(
  ["2026-10-09", "2026-10-09T13:30Z", "2026-10-09T20:00Z", "2026-10-09T08:00Z", "2026-10-10T00:00Z"],
  ["2026-10-12", "2026-10-12T13:30Z", "2026-10-12T20:00Z", "2026-10-12T08:00Z", "2026-10-13T00:00Z"],
  ["2026-10-13", "2026-10-13T13:30Z", "2026-10-13T20:00Z", "2026-10-13T08:00Z", "2026-10-14T00:00Z"],
);

test("an equity's overnight runs 20:00 to 04:00 ET, Sunday night through Thursday night; the weekend and a holiday's eve are closed", () => {
  const market = (iso: string, cal = OCT_9_13) => marketAt(at(iso)!, "equity", cal);
  expect(market("2026-10-13T07:59Z")).toEqual({ market: "overnight", event: "pre", at: at("2026-10-13T08:00Z") }); // Tue 03:59
  expect(market("2026-10-13T08:00Z")).toEqual({ market: "pre", event: "open", at: at("2026-10-13T13:30Z") }); // 04:00
  expect(market("2026-10-13T13:30Z")).toEqual({ market: "open", event: "post", at: at("2026-10-13T20:00Z") }); // 09:30
  expect(market("2026-10-13T20:00Z")).toEqual({ market: "post", event: "close", at: at("2026-10-14T00:00Z") }); // 16:00
  expect(market("2026-10-13T00:00Z")).toEqual({ market: "overnight", event: "pre", at: at("2026-10-13T08:00Z") }); // Mon 20:00
  expect(market("2026-10-10T00:00Z")).toEqual({ market: "closed", event: "open", at: at("2026-10-12T00:00Z") }); // Fri 20:00
  expect(market("2026-10-11T23:59Z")).toEqual({ market: "closed", event: "open", at: at("2026-10-12T00:00Z") }); // Sun 19:59
  expect(market("2026-10-12T00:00Z")).toEqual({ market: "overnight", event: "pre", at: at("2026-10-12T08:00Z") }); // Sun 20:00
  // Monday a holiday: Sunday night is closed until Monday's 20:00.
  const holiday = calendar(["2026-10-13", "2026-10-13T13:30Z", "2026-10-13T20:00Z", "2026-10-13T08:00Z", "2026-10-14T00:00Z"]);
  expect(market("2026-10-12T00:00Z", holiday)).toEqual({ market: "closed", event: "open", at: at("2026-10-13T00:00Z") });
  expect(marketAt(at("2026-10-13T00:00Z")!, "option", OCT_9_13).market).toBe("closed");
});

test("a session with no extended hours opens and closes on its own", () => {
  const cash = calendar(["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:00Z"], ["2026-06-16", "2026-06-16T13:30Z", "2026-06-16T20:00Z"]);
  expect(marketAt(at("2026-06-15T15:00Z")!, "equity", cash)).toEqual({ market: "open", event: "close", at: at("2026-06-15T20:00Z") });
  expect(marketAt(at("2026-06-15T21:00Z")!, "equity", cash)).toEqual({ market: "closed", event: "open", at: at("2026-06-16T13:30Z") });
});

test("the market's read is now's New York day and the week after, a dated or continuous future's its root's; a crypto pair and an index read none", () => {
  expect(nowPath(at("2026-06-16T02:00Z")!, "equity")).toBe("calendar/equity?from=2026-06-15&to=2026-06-23");
  expect(nowPath(at("2026-06-16T02:00Z")!, "future", "ZCZ26")).toBe("calendar/future?from=2026-06-15&to=2026-06-23&root=ZC");
  expect(nowPath(at("2026-06-16T02:00Z")!, "future", "@ES")).toBe("calendar/future?from=2026-06-15&to=2026-06-23&root=ES");
  expect(nowPath(at("2026-06-16T02:00Z")!, "crypto")).toBeNull();
  expect(nowPath(at("2026-06-16T02:00Z")!, "index")).toBeNull();
});

test("a session break opens each New York day, a crypto pair's UTC day, a future's at 18:00 ET with no calendar read", () => {
  const rows = grid("2026-06-15T19:50Z", "2026-06-16T04:10Z");
  const index = (iso: string, of = rows) => of.findIndex((row) => row.t === Date.parse(iso) / 1000);
  expect(sessionBreaks(rows, "equity", "extended")).toEqual([index("2026-06-16T04:00Z")]);
  expect(sessionBreaks(rows, "crypto", undefined)).toEqual([index("2026-06-16T00:00Z")]);
  expect(sessionBreaks(rows, "future", undefined)).toEqual([index("2026-06-15T22:00Z")]);
  expect(sessionBreaks(grid("2026-06-15T13:30Z", "2026-06-15T20:00Z"), "equity", "extended")).toEqual([]);
});

test("an equity 24h view breaks at 20:00 ET each day, a holiday-eve gap at the next session's 20:00", () => {
  const days = calendar(
    ["2026-06-15", "2026-06-15T13:30Z", "2026-06-15T20:00Z", "2026-06-15T08:00Z", "2026-06-16T00:00Z"],
    ["2026-06-16", "2026-06-16T13:30Z", "2026-06-16T20:00Z", "2026-06-16T08:00Z", "2026-06-17T00:00Z"],
    ["2026-06-17", "2026-06-17T13:30Z", "2026-06-17T20:00Z", "2026-06-17T08:00Z", "2026-06-18T00:00Z"],
  );
  const rows = grid("2026-06-15T00:00Z", "2026-06-17T04:00Z", 1800);
  expect(sessionBreaks(rows, "equity", "24h", days).map((i) => rows[i]!.t)).toEqual([at("2026-06-16T00:00Z")!, at("2026-06-17T00:00Z")!]);
  // Without the calendar read: the New York day shifted 4 hours, the same instants.
  expect(sessionBreaks(rows, "equity", "24h").map((i) => rows[i]!.t)).toEqual([at("2026-06-16T00:00Z")!, at("2026-06-17T00:00Z")!]);
  // Thursday July 2, then the July 3 holiday and the weekend: Sunday 20:00 ET opens Monday's day.
  const eve = calendar(
    ["2026-07-02", "2026-07-02T13:30Z", "2026-07-02T20:00Z", "2026-07-02T08:00Z", "2026-07-03T00:00Z"],
    ["2026-07-06", "2026-07-06T13:30Z", "2026-07-06T20:00Z", "2026-07-06T08:00Z", "2026-07-07T00:00Z"],
  );
  const gap = grid("2026-07-02T22:00Z", "2026-07-06T02:00Z", 1800).filter((row) => row.t < at("2026-07-03T00:00Z")! || row.t >= at("2026-07-06T00:00Z")!);
  expect(sessionBreaks(gap, "equity", "24h", eve).map((i) => gap[i]!.t)).toEqual([at("2026-07-06T00:00Z")!]);
  expect(sessionBreaks(gap, "equity", "24h").map((i) => gap[i]!.t)).toEqual([at("2026-07-06T00:00Z")!]);
});

test("a forex day breaks at 17:00 New York, in winter and summer", () => {
  const winter = grid("2026-01-12T20:00Z", "2026-01-13T01:00Z", 3600);
  expect(sessionBreaks(winter, "forex", undefined).map((i) => winter[i]!.t)).toEqual([at("2026-01-12T22:00Z")!]);
  const summer = grid("2026-07-13T19:00Z", "2026-07-14T00:00Z", 3600);
  expect(sessionBreaks(summer, "forex", undefined).map((i) => summer[i]!.t)).toEqual([at("2026-07-13T21:00Z")!]);
  expect(calendarPath(summer, "forex")).toBeNull();
});

test("the extended price tag: pre and post on a Regular chart, never an Extended or 24h one or a future; overnight except on an intraday 24h one", () => {
  const post = marketAt(at("2026-06-15T21:00Z")!, "equity", JUNE_15).market;
  expect(post).toBe("post");
  expect(extendedTagged(post, "regular", false)).toBe(true);
  expect(extendedTagged(post, "extended", false)).toBe(false);
  expect(extendedTagged(post, "24h", false)).toBe(false);
  expect(extendedTagged(post, "extended", true)).toBe(true);
  expect(extendedTagged(post, undefined, true)).toBe(true);
  expect(extendedTagged("overnight", "24h", false)).toBe(false);
  expect(extendedTagged("overnight", "24h", true)).toBe(true);
  expect(extendedTagged("overnight", "extended", false)).toBe(true);
  expect(extendedTagged("overnight", "regular", false)).toBe(true);
  const future = marketAt(at("2026-06-15T21:00Z")!, "future", tradingHours(ES_DAYS, "future")).market;
  expect(extendedTagged(future, "regular", false)).toBe(false);
});

/** A futures calendar of Globex days: each its date, its regular open and close, its Globex open and close, ISO UTC. */
const globexDays = (name: string, ...days: [string, string, string, string, string][]): CalendarNode => ({ ...calendar(...days), calendar: name });
// As `read/calendar/future?root=ZC` and `?root=BTC` answer them (`wire/tests.rs`).
const CORN = globexDays(
  "cme-grains",
  ["2026-09-14", "2026-09-14T13:30Z", "2026-09-14T18:20Z", "2026-09-14T00:00Z", "2026-09-14T18:20Z"],
  ["2026-09-15", "2026-09-15T13:30Z", "2026-09-15T18:20Z", "2026-09-15T00:00Z", "2026-09-15T18:20Z"],
);
const BITCOIN = globexDays(
  "cme-crypto",
  ["2026-09-11", "2026-09-10T21:02Z", "2026-09-11T21:00Z", "2026-09-10T21:02Z", "2026-09-11T21:00Z"],
  ["2026-09-14", "2026-09-11T21:02Z", "2026-09-14T21:00Z", "2026-09-11T21:02Z", "2026-09-14T21:00Z"],
);

test("a future's session break is its root's Globex open: corn's 20:00 ET, bitcoin's Friday 17:02 ET, through the weekend", () => {
  const corn = grid("2026-09-14T16:00Z", "2026-09-15T02:00Z").filter((row) => row.t < at("2026-09-14T18:20Z")! || row.t >= at("2026-09-15T00:00Z")!);
  expect(sessionBreaks(corn, "future", undefined, CORN).map((i) => corn[i]!.t)).toEqual([at("2026-09-15T00:00Z")!]);
  const coin = grid("2026-09-11T20:00Z", "2026-09-13T12:00Z").filter((row) => row.t < at("2026-09-11T21:00Z")! || row.t >= at("2026-09-11T21:02Z")!);
  expect(sessionBreaks(coin, "future", undefined, BITCOIN).map((i) => coin[i]!.t)).toEqual([at("2026-09-11T21:05Z")!]);
  // Bars older than the calendar's first day break at 18:00 ET.
  const older = grid("2026-09-10T20:00Z", "2026-09-11T02:00Z");
  expect(sessionBreaks(older, "future", undefined, CORN).map((i) => older[i]!.t)).toEqual([at("2026-09-10T22:00Z")!]);
});

test("a dated future's market is its root's calendar, open across its Globex day: corn from 20:00 ET, bitcoin over the weekend", () => {
  const corn = tradingHours(CORN, "future");
  expect(marketAt(at("2026-09-14T23:59Z")!, "future", corn)).toEqual({ market: "closed", event: "open", at: at("2026-09-15T00:00Z") });
  expect(marketAt(at("2026-09-15T00:00Z")!, "future", corn)).toEqual({ market: "open", event: "close", at: at("2026-09-15T18:20Z") });
  expect(marketAt(at("2026-09-13T15:00Z")!, "future", tradingHours(BITCOIN, "future"))).toEqual({ market: "open", event: "close", at: at("2026-09-14T21:00Z") });
  expect(hoursOf(at("2026-09-13T15:00Z")!, "future")).toBeNull();
  expect(tradingHours(JUNE_15, "equity")).toBe(JUNE_15);
});

test("the extended tag is the last trade made in the session the market is in: none in regular hours, none from an earlier session", () => {
  const tag = (now: string, made: string) => extendedAt(at(now)!, { price: 101.5, at: at(made)! }, "equity", OCT_9_13);
  expect(tag("2026-10-13T02:00Z", "2026-10-13T01:59Z")).toEqual({ market: "overnight", price: 101.5 }); // Mon 22:00, a 21:59 trade
  expect(tag("2026-10-13T02:00Z", "2026-10-12T23:59Z")).toBeNull(); // the last trade 19:59, post-market's
  expect(tag("2026-10-13T09:00Z", "2026-10-13T08:30Z")).toEqual({ market: "pre", price: 101.5 });
  expect(tag("2026-10-13T21:00Z", "2026-10-13T20:30Z")).toEqual({ market: "post", price: 101.5 });
  expect(tag("2026-10-13T15:00Z", "2026-10-13T14:59Z")).toBeNull(); // the session's own
  expect(tag("2026-10-12T02:00Z", "2026-10-09T07:00Z")).toBeNull(); // Sunday night, Friday's overnight trade
  expect(extendedAt(at("2026-10-13T02:00Z")!, null, "equity", OCT_9_13)).toBeNull();
});

test("the card's timeline is the New York day: overnight to 04:00, pre-market, the session, post-market, overnight from 20:00; marks the edges of now's span", () => {
  const line = (iso: string, cal = OCT_9_13, cls: Cls = "equity") => dayLine(at(iso)!, cls, cal);
  const tue = line("2026-10-13T08:07Z"); // Tue 04:07
  expect(tue.day).toBe("Tue");
  expect(tue.zone).toBe("New York (UTC-4)");
  expect(tue.spans.map(({ kind, from, to, start, end }) => [kind, from * 24, to * 24, start, end])).toEqual([
    ["overnight", 0, 4, false, true],
    ["pre", 4, 9.5, true, true],
    ["open", 9.5, 16, true, true],
    ["post", 16, 20, true, true],
    ["closed", 20, 24, true, true], // Wednesday is not in the read
  ]);
  expect(tue.marks).toEqual([{ at: 4 / 24, title: "04:00" }, { at: 9.5 / 24, title: "09:30" }]);
  expect(line("2026-10-13T06:07Z").marks).toEqual([{ at: 4 / 24, title: "04:00" }]); // 02:07: midnight's cut has no mark
  expect(line("2026-10-12T20:00Z").spans.at(-1)).toEqual({ kind: "overnight", from: 20 / 24, to: 1, start: true, end: false }); // Mon
  // Friday: no overnight after its post-market; Saturday all closed, marked at its ends.
  expect(line("2026-10-09T15:00Z").spans.at(-1)).toEqual({ kind: "closed", from: 20 / 24, to: 1, start: true, end: true });
  const sat = line("2026-10-10T15:00Z");
  expect(sat.spans).toEqual([{ kind: "closed", from: 0, to: 1, start: true, end: true }]);
  expect(sat.marks.map((mark) => mark.title)).toEqual(["00:00", "24:00"]);
});

const HOUR_ET = new Intl.DateTimeFormat("en-US", { timeZone: "America/New_York", hour: "numeric", hourCycle: "h23" });
/** `hh:mm` ET on `date`, UTC seconds. */
const etAt = (date: string, hhmm: string) => Date.parse(`${date}T${hhmm}:00Z`) / 1000 + (16 - Number(HOUR_ET.format(new Date(`${date}T16:00:00Z`)))) * 3600;

/**
 * Crude's calendar as `read/calendar/future?root=CL` answers it, holidays aside, as the market reads it (`tradingHours`):
 * weekdays 09:30–16:15 ET, its Globex day from 18:00 ET the evening before to 17:00 ET.
 */
const CRUDE = (() => {
  const sessions = [];
  for (let t = Date.parse("2026-03-01"); t <= Date.parse("2026-11-10"); t += 86_400_000) {
    if ([0, 6].includes(new Date(t).getUTCDay())) continue;
    const [date, eve] = [t, t - 86_400_000].map((ms) => new Date(ms).toISOString().slice(0, 10)) as [string, string];
    sessions.push({ date, open_utc: etAt(date, "09:30"), close_utc: etAt(date, "16:15"), ext_open_utc: etAt(eve, "18:00"), ext_close_utc: etAt(date, "17:00"), early: false });
  }
  return tradingHours({ calendar: "cme-globex", sessions }, "future");
})();
/** A future's market at `iso`, off crude's Globex hours. */
const globex = (iso: string) => marketAt(at(iso)!, "future", CRUDE);

test("a future's Globex week: Sunday 17:00 CT to Friday 16:00 CT, halted 16:00 to 17:00 CT each day", () => {
  expect(globex("2026-10-11T21:59Z")).toEqual({ market: "closed", event: "open", at: at("2026-10-11T22:00Z") }); // Sun 16:59 CDT
  expect(globex("2026-10-11T22:00Z")).toEqual({ market: "open", event: "close", at: at("2026-10-12T21:00Z") }); // Sun 17:00
  expect(globex("2026-10-13T20:59Z")).toEqual({ market: "open", event: "close", at: at("2026-10-13T21:00Z") }); // Tue 15:59
  expect(globex("2026-10-13T21:00Z")).toEqual({ market: "closed", event: "open", at: at("2026-10-13T22:00Z") }); // Tue 16:00
  expect(globex("2026-10-13T22:00Z")).toEqual({ market: "open", event: "close", at: at("2026-10-14T21:00Z") }); // Tue 17:00
  expect(globex("2026-10-16T21:00Z")).toEqual({ market: "closed", event: "open", at: at("2026-10-18T22:00Z") }); // Fri 16:00
  expect(globex("2026-10-17T18:00Z").market).toBe("closed"); // Sat
  expect(marketAt(at("2026-10-13T19:30Z")!, "future_option", CRUDE).market).toBe("open");
});

test("Globex keeps Chicago's wall clock across a DST week", () => {
  // Spring: Friday's 16:00 CST is 22:00Z, Sunday's 17:00 CDT 22:00Z too.
  expect(globex("2026-03-06T21:59Z")).toEqual({ market: "open", event: "close", at: at("2026-03-06T22:00Z") });
  expect(globex("2026-03-06T22:00Z")).toEqual({ market: "closed", event: "open", at: at("2026-03-08T22:00Z") });
  expect(globex("2026-03-09T21:00Z")).toEqual({ market: "closed", event: "open", at: at("2026-03-09T22:00Z") }); // Mon 16:00 CDT
  // Autumn: Friday's 16:00 CDT is 21:00Z, Sunday's 17:00 CST 23:00Z.
  expect(globex("2026-10-30T21:00Z")).toEqual({ market: "closed", event: "open", at: at("2026-11-01T23:00Z") });
  expect(globex("2026-11-01T23:00Z")).toEqual({ market: "open", event: "close", at: at("2026-11-02T22:00Z") });
  expect(dayLine(at("2026-11-02T18:00Z")!, "future", CRUDE).zone).toBe("Chicago (UTC-6)");
});

test("a future's card timeline is Chicago's day: open to the 16:00 halt, halted, open from 17:00; the weekend closed", () => {
  const line = (iso: string) => dayLine(at(iso)!, "future", CRUDE);
  const tue = line("2026-10-13T19:30Z"); // Tue 14:30 CDT
  expect([tue.day, tue.zone]).toEqual(["Tue", "Chicago (UTC-5)"]);
  expect(tue.spans.map(({ kind, from, to, start, end }) => [kind, from * 24, to * 24, start, end])).toEqual([
    ["open", 0, 16, false, true],
    ["closed", 16, 17, true, true],
    ["open", 17, 24, true, false],
  ]);
  expect(tue.marks.map((mark) => mark.title)).toEqual(["16:00"]);
  expect(line("2026-10-13T21:30Z").marks.map((mark) => mark.title)).toEqual(["16:00", "17:00"]); // the halt
  expect(line("2026-10-13T23:00Z").marks.map((mark) => mark.title)).toEqual(["17:00"]);
  expect(line("2026-10-17T18:00Z").spans).toEqual([{ kind: "closed", from: 0, to: 1, start: true, end: true }]); // Sat
  expect(line("2026-10-18T18:00Z").spans.map(({ kind, from, to }) => [kind, from * 24, to * 24])).toEqual([["closed", 0, 17], ["open", 17, 24]]); // Sun
  expect(line("2026-10-16T18:00Z").spans.map(({ kind, from, to }) => [kind, from * 24, to * 24])).toEqual([["open", 0, 16], ["closed", 16, 24]]); // Fri
});

test("a crypto pair trades every UTC day, 00:00 to 24:00, open all of it", () => {
  const now = at("2026-10-17T19:30Z")!; // a Saturday
  const hours = hoursOf(now, "crypto")!;
  expect(marketAt(now, "crypto", hours)).toEqual({ market: "open", event: "close", at: at("2026-10-18T00:00Z") });
  expect(marketAt(at("2026-10-18T00:00Z")!, "crypto", hours)).toEqual({ market: "open", event: "close", at: at("2026-10-19T00:00Z") });
  const day = dayLine(now, "crypto", hours);
  expect([day.day, day.zone]).toEqual(["Sat", "UTC"]);
  expect(day.spans).toEqual([{ kind: "open", from: 0, to: 1, start: true, end: true }]);
  expect(day.marks.map((mark) => mark.title)).toEqual(["00:00", "24:00"]);
  expect(hoursOf(now, "equity")).toBeNull();
  expect(hoursOf(now, "index")).toBeNull();
});

test("a NYMEX or COMEX future's card tells the same Globex hours in New York, as the CL1! and GC1!", () => {
  const now = at("2026-10-14T20:51Z")!; // Wed 16:51 EDT, 9 minutes before the halt
  for (const exchange of ["NYMEX", "COMEX"]) {
    const wed = dayLine(now, "future", CRUDE, exchange);
    expect([wed.day, wed.zone, wed.marks.map((mark) => mark.title)]).toEqual(["Wed", "New York (UTC-4)", ["17:00"]]);
    expect(wed.spans.map(({ kind, from, to }) => [kind, from * 24, to * 24])).toEqual([["open", 0, 17], ["closed", 17, 18], ["open", 18, 24]]);
  }
  expect(dayLine(now, "future", CRUDE, "CME").zone).toBe("Chicago (UTC-5)");
});

test("a future whose calendar keeps no Globex day apart from its session (LE) has one session; ES has two", () => {
  const le = { ...calendar(["2026-09-15", "2026-09-15T13:30Z", "2026-09-15T18:05Z"]), calendar: "cme-livestock" };
  const es = { ...calendar(["2026-09-15", "2026-09-15T13:30Z", "2026-09-15T20:15Z", "2026-09-14T22:00Z", "2026-09-15T21:00Z"]), calendar: "cme-equity-index-futures" };
  expect(oneSession(le)).toBe(true);
  expect(oneSession(es)).toBe(false);
  expect(oneSession({ calendar: "cme-livestock", sessions: [] })).toBe(false);
});
