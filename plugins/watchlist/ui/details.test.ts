import { expect, test } from "bun:test";
import type { DetailsRow } from "@taji/plugin";
import { shortInterestOf } from "@taji/kit/financials/rows";
import { keyStats, quoteLine, stampIn } from "./Details";
import type { WatchRow } from "@taji/kit/desk/rows";
import { compact } from "@taji/kit/desk/figures";

const row = { symbol: "AAPL", class: "equity", instrument: {}, last: 1, prev_close: 1, change: 0, change_pct: 0, volume: null, session_close: null, ext_change: null, ext_change_pct: null, source: null, refused: null } as unknown as WatchRow;
const body = (next_earnings: string) => ({ kind: "stock", next_earnings }) as DetailsRow;
const next = (now: number, tz: string) => Object.fromEntries(keyStats(body("2026-10-29"), row, now, true, tz))["Next earnings report"];

test("Next earnings counts the viewer's calendar days, not UTC's", () => {
  // 23:30 in Los Angeles the evening before is 06:30 the day itself in UTC.
  const evening = Date.UTC(2026, 9, 29, 6, 30);
  expect(next(evening, "America/Los_Angeles")).toBe("In 1 day");
  expect(next(evening, "UTC")).toBe("Oct 29, 2026");
  expect(next(Date.UTC(2026, 9, 10, 12), "America/New_York")).toBe("In 19 days");
});

test("Next earnings reads today's date off its parts, never a locale's date string (CLDR once wrote en-CA as M/d/y)", () => {
  const was = Date.prototype.toLocaleDateString;
  Date.prototype.toLocaleDateString = function (this: Date, ...args: Parameters<Date["toLocaleDateString"]>) {
    return args[0] === "en-CA" ? was.call(this, "en-US", args[1]) : was.apply(this, args);
  };
  try {
    expect(next(Date.UTC(2026, 9, 10, 12), "America/New_York")).toBe("In 19 days");
  } finally {
    Date.prototype.toLocaleDateString = was;
  }
});

test("each price line is one session's price beside its move: the close (else the last) beside the regular change, the last beside the extended move under its session", () => {
  const at = (more: Partial<WatchRow>) => quoteLine({ ...row, ...more } as WatchRow);
  expect(at({ last: 254.63, change: 4.33, change_pct: 1.73 })).toEqual({ price: 254.63, change: 4.33, pct: 1.73, ext: null });
  expect(at({ last: 255, change: 2, change_pct: 0.81, session_close: 250, ext_change: 5, ext_change_pct: 2, session: "pre" })).toEqual({ price: 250, change: 2, pct: 0.81, ext: { price: 255, change: 5, pct: 2, session: "Pre-market" } });
  expect(at({ last: 251, change: 2, change_pct: 0.81, session_close: 250, ext_change: 1, ext_change_pct: 0.4, session: "post" })?.ext).toEqual({ price: 251, change: 1, pct: 0.4, session: "Post-market" });
  expect(at({ last: 252, change: 2, change_pct: 0.81, session_close: 250, ext_change: 2, ext_change_pct: 0.8, session: "overnight" })).toEqual({ price: 250, change: 2, pct: 0.81, ext: { price: 252, change: 2, pct: 0.8, session: "Overnight" } });
  // Past the close with nothing traded since: the close beside its change, no extended line.
  expect(at({ last: 250, change: 2, change_pct: 0.81, session_close: 250, session: "overnight" })).toEqual({ price: 250, change: 2, pct: 0.81, ext: null });
  expect(at({ last: null })).toBeNull();
});

test("Last update reads the chart's clock: the display zone at its offset, never the device's", () => {
  // 17:22 UTC on a summer day: 13:22 in New York, 10:22 in Los Angeles.
  const at = new Date(Date.UTC(2026, 9, 27, 17, 22));
  expect(stampIn("America/New_York", at)).toBe("13:22 UTC-4");
  expect(stampIn("UTC", at)).toBe("17:22 UTC");
});

/** The clock the earnings countdown reads, before the fixture's next earnings. */
const NOW = Date.parse("2026-10-20T12:00:00Z");

/** `get/fundamentals?kind=short_interest` as Yahoo's kernel rows serve it: the month's figure (its `days_to_cover` line beside it) and the one before. */
const shorts = {
  rows: [
    { symbol: "AAPL", knowable_utc: 1, kind: "short_interest", period: "snapshot", period_end_date: "2026-09-30", line: "short_interest", value: "100000000", unit: "shares" },
    { symbol: "AAPL", knowable_utc: 2, kind: "short_interest", period: "snapshot", period_end_date: "2026-10-15", line: "short_interest", value: "110000000", unit: "shares" },
    { symbol: "AAPL", knowable_utc: 2, kind: "short_interest", period: "snapshot", period_end_date: "2026-10-15", line: "days_to_cover", value: "3", unit: "ratio" },
  ],
};

test("a stock's Key stats show the latest short interest and the days to cover its `days_to_cover` line states", () => {
  const rows = Object.fromEntries(keyStats(body("2026-10-29"), row, NOW, true, "UTC", shortInterestOf(shorts)));
  expect(rows["Short interest"]).toBe(compact(110000000)!);
  expect(rows["Days to cover"]).toBe("3.00");
  expect(Object.keys(rows).indexOf("Short interest")).toBeGreaterThan(Object.keys(rows).indexOf("Shares float"));
});

test("a stock with no short interest row shows neither row; one with shares and no days shows shares alone", () => {
  for (const none of [null, undefined, { rows: [] }, { rows: [{ ...shorts.rows[0], line: "float" }] }]) {
    const rows = Object.fromEntries(keyStats(body("2026-10-29"), row, NOW, true, "UTC", shortInterestOf(none)));
    expect(rows).not.toHaveProperty("Short interest");
    expect(rows).not.toHaveProperty("Days to cover");
  }
  const rows = Object.fromEntries(keyStats(body("2026-10-29"), row, NOW, true, "UTC", shortInterestOf({ rows: [shorts.rows[0]] })));
  expect(rows["Short interest"]).toBe(compact(100000000)!);
  expect(rows).not.toHaveProperty("Days to cover");
});

test("an ETF shows no short interest even where a row is held", () => {
  const rows = Object.fromEntries(keyStats({ kind: "etf" } as DetailsRow, { ...row, symbol: "SPY" } as WatchRow, NOW, true, "UTC", shortInterestOf(shorts)));
  expect(rows).not.toHaveProperty("Short interest");
  expect(rows).not.toHaveProperty("Days to cover");
});
