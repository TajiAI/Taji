import { expect, test } from "bun:test";
import type { Limit, LimitsNode } from "@taji/plugin";
import { basisWords, blocks, chipLimit, chipWords, clears, countdown, countWords, drawnLogins, providers, resetAt, spent, tightest, usage } from "./Limits";

const NOW = 1_800_000_000;
const limit = (name: string, used: number, quota: number | null, more: Partial<Limit> = {}): Limit => ({
  name,
  kind: "rate",
  draws: ["bars"],
  used,
  quota,
  window_s: 60,
  basis: "venue",
  frees_utc: null,
  clears_utc: null,
  held_until_utc: null,
  debt: 0,
  ...more,
});

test("usage is used over quota, a debt capped full, a hold full, no quota none", () => {
  expect(usage(limit("data", 24, 200))).toBe(0.12);
  expect(usage(limit("trading", 203, 200, { debt: 3 }))).toBe(1);
  expect(usage(limit("data", 3, 200, { held_until_utc: NOW + 5 }))).toBe(1);
  expect(usage(limit("data", 42, null))).toBeNull();
});

test("the chip reads the share, a full one counts down to past its hold and its clearing, no quota its rate and basis", () => {
  expect(chipWords(limit("data", 24, 200), NOW)).toEqual({ share: 0.12, words: "12%", basis: null });
  expect(chipWords(limit("data", 199, 200), NOW).words).toBe("99%");
  expect(chipWords(limit("data", 58, 200), NOW).words).toBe("29%");
  expect(chipWords(limit("data", 200, 200, { clears_utc: NOW + 42 }), NOW).words).toBe("100% · 0:42");
  expect(chipWords(limit("data", 200, 200, { clears_utc: NOW + 42, held_until_utc: NOW + 75 }), NOW).words).toBe("100% · 1:15");
  expect(chipWords(limit("bar_streams", 10, 10, { kind: "cap", window_s: null }), NOW).words).toBe("100%");
  expect(chipWords(limit("data", 42, null, { basis: "unbounded" }), NOW)).toEqual({ share: null, words: "42 req/min", basis: "no known limit" });
  expect(spent(limit("data", 5, null, { window_s: 1 }))).toBe("300 req/min");
  expect(resetAt(limit("data", 1, 2))).toBeNull();
});

test("a countdown is m:ss under an hour, h:mm:ss past one, never negative", () => {
  expect([countdown(42), countdown(605), countdown(3725), countdown(-3), countdown(0.2)]).toEqual(["0:42", "10:05", "1:02:05", "0:00", "0:01"]);
});

test("the tightest drawn scope of the provider wins; a login drawn twice is listed once; an unknown login is skipped", () => {
  const node: LimitsNode = {
    logins: [
      { provider: "alpaca", login: "0000132", limits: [limit("data", 30, 200), limit("trading", 190, 200), limit("clock", 2, 1000)] },
      { provider: "robinhood-agentic", login: "999000012", limits: [limit("data", 96, null), { ...limit("bar_streams", 10, 10), kind: "cap" }] },
    ],
  };
  const draws = [
    { provider: "alpaca", login: "0000132", limit: "data" },
    { provider: "robinhood-agentic", login: "999000012", limit: "data" },
    { provider: "robinhood-agentic", login: "999000012", limit: "bar_streams" },
    { provider: "databento", login: "process", limit: "data" },
  ];
  // Trading is Alpaca's fullest, but the chart does not spend it.
  expect(tightest("alpaca", draws, node)?.name).toBe("data");
  expect(tightest("robinhood-agentic", draws, node)?.name).toBe("bar_streams");
  expect(tightest("robinhood-agentic", draws.slice(1, 2), node)?.name).toBe("data");
  expect(tightest("databento", draws, node)).toBeNull();
  expect(drawnLogins(draws, node).map((one) => one.provider)).toEqual(["alpaca", "robinhood-agentic"]);
});

test("a count carries its unit: the window's short words, `open` for a cap, none with no window; no quota what it spent", () => {
  expect(countWords(limit("data", 4, 10, { window_s: 1 }))).toBe("4 / 10 per sec");
  expect(countWords(limit("data", 9, 200))).toBe("9 / 200 per min");
  expect(countWords(limit("data", 3, 50, { window_s: 300 }))).toBe("3 / 50 per 5 min");
  expect(countWords(limit("data", 7, 100, { window_s: 3600 }))).toBe("7 / 100 per h");
  expect(countWords(limit("data", 7, 100, { window_s: 7200 }))).toBe("7 / 100 per 2 h");
  expect(countWords(limit("data", 2, 5, { window_s: 10 }))).toBe("2 / 5 per 10 s");
  expect(countWords(limit("bar_streams", 1, 20, { kind: "cap", window_s: null }))).toBe("1 / 20 open");
  expect(countWords(limit("data", 1, 20, { window_s: null }))).toBe("1 / 20");
  expect(countWords(limit("data", 42, null))).toBe("42 req/min");
});

test("the basis pill is hidden for a published quota and says every other basis", () => {
  expect(basisWords(limit("data", 1, 10, { basis: "published" }))).toBeNull();
  expect([basisWords(limit("data", 1, 10)), basisWords(limit("data", 1, 10, { basis: "learned" })), basisWords(limit("data", 1, null, { basis: "unbounded" })), basisWords(limit("data", 1, 10, { basis: "failed_only" }))]).toEqual(["venue's count", "learned", "no known limit", "counts refusals"]);
});

test("a stream's symbol count reads in symbols, against its quota where one is known", () => {
  const stream = (used: number, quota: number | null) => limit("stream", used, quota, { kind: "symbols", window_s: null, basis: quota === null ? "unbounded" : "published" });
  expect(spent(stream(12, null))).toBe("12 symbols");
  expect(spent(stream(1, null))).toBe("1 symbol");
  expect(countWords(stream(12, null))).toBe("12 symbols");
  expect(countWords(stream(12, 30))).toBe("12 / 30 symbols");
  expect(usage(stream(12, null))).toBeNull();
  expect(clears(stream(12, null))).toBeNull();
});

test("the clear ring counts a minute's window down at any usage; never a second's window, a cap, or an unspent scope", () => {
  expect(clears(limit("data", 24, 200, { clears_utc: NOW + 42 }))).toBe(NOW + 42);
  expect(clears(limit("data", 4, 10, { window_s: 1, clears_utc: NOW + 1 }))).toBeNull();
  expect(clears(limit("bar_streams", 3, 10, { kind: "cap", window_s: null, clears_utc: NOW + 9 }))).toBeNull();
  expect(clears(limit("data", 0, 200, { clears_utc: NOW + 42 }))).toBeNull();
  expect(clears(limit("data", 3, 200, { window_s: null, clears_utc: NOW + 42 }))).toBeNull();
});

test("the strip cuts each gap out of its segment, clipped to the chart's span, in time order", () => {
  const segments = [{ provider: "alpaca", from_utc: 0, to_utc: 10 }, { provider: "yahoo", from_utc: 10, to_utc: 20 }];
  expect(blocks(segments, [[12, 14], [18, 25]])).toEqual([
    { provider: "alpaca", from: 0, to: 10, n: 0 },
    { provider: "yahoo", from: 10, to: 12, n: 1 },
    { provider: null, from: 12, to: 14, n: -1 },
    { provider: "yahoo", from: 14, to: 18, n: 1 },
    { provider: null, from: 18, to: 20, n: -1 },
  ]);
  expect(blocks([segments[0]!], [])).toEqual([{ provider: "alpaca", from: 0, to: 10, n: 0 }]);
});

test("a block's hue is its provider's, by first appearance, so a provider serving twice keeps one", () => {
  const segments = [{ provider: "alpaca", from_utc: 0, to_utc: 10 }, { provider: "massive", from_utc: 10, to_utc: 20 }, { provider: "alpaca", from_utc: 20, to_utc: 30 }];
  expect(blocks(segments, []).map((one) => one.n)).toEqual([0, 1, 0]);
  expect(providers(segments)).toEqual(["alpaca", "massive"]);
});

test("the card renders only for a source with a drawn scope", () => {
  const node: LimitsNode = { logins: [{ provider: "alpaca", login: "0000132", limits: [limit("data", 30, 200)] }] };
  const draws = [{ provider: "alpaca", login: "0000132", limit: "data" }];
  expect(chipLimit("alpaca", draws, node)?.name).toBe("data");
  expect([chipLimit(null, draws, node), chipLimit("alpaca", [], node), chipLimit("alpaca", draws, undefined)]).toEqual([null, null, null]);
});
