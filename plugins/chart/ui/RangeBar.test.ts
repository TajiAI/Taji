import type { Post } from "@taji/plugin/window";
import { expect, test } from "bun:test";
import { setTimeframe, setVisibleRange } from "./acts";
import { allTimeframe, presetPosts, startOf } from "./RangeBar";
import type { Session } from "./sessions";

const CHART = "desk/d/chart/1";
const held = (...timeframes: string[]) => timeframes.map((timeframe) => ({ timeframe }));
const alpaca = (linked: boolean, intervals = ["1m", "D"]) => [{ provider: "alpaca", class: "equity", linked, intervals }];
const M1 = "1m";

test("All takes M where a daily series is held or a linked source serves the class daily, else 4h off a held 1m series", () => {
  expect(allTimeframe(held(M1), "equity", [])).toBe("4h");
  expect(allTimeframe(held(M1), "equity", alpaca(false))).toBe("4h");
  expect(allTimeframe(held(M1), "equity", alpaca(true, ["1m"]))).toBe("4h");
  expect(allTimeframe(held(M1, "D"), "equity", [])).toBe("M");
  expect(allTimeframe(held(M1), "equity", alpaca(true))).toBe("M");
  // Nothing held: M, whose answer names the missing link.
  expect(allTimeframe(held(), "equity", [])).toBe("M");
});

test("All on a 1m cache posts 4h, then the window from the earliest", () => {
  const wire = ({ path, body }: Post) => ({ path, body });
  expect(presetPosts(CHART, "All", 1743451200, "4h").map(wire)).toEqual([setTimeframe(CHART, "4h"), setVisibleRange(CHART, 0, 1743451200)].map(wire));
});

const utc = (iso: string) => Math.floor(Date.parse(iso) / 1000);

test("1D and 5D anchor to the instrument's session open, not UTC midnight; crypto stays on UTC", () => {
  const globex: Session[] = [
    { date: "2026-01-12", open_utc: utc("2026-01-12T14:30:00Z"), close_utc: utc("2026-01-12T21:00:00Z"), ext_open_utc: utc("2026-01-11T23:00:00Z"), ext_close_utc: utc("2026-01-12T22:00:00Z"), early: false },
    { date: "2026-01-13", open_utc: utc("2026-01-13T14:30:00Z"), close_utc: utc("2026-01-13T21:00:00Z"), ext_open_utc: utc("2026-01-12T23:00:00Z"), ext_close_utc: utc("2026-01-13T22:00:00Z"), early: false },
    { date: "2026-01-14", open_utc: utc("2026-01-14T14:30:00Z"), close_utc: utc("2026-01-14T21:00:00Z"), ext_open_utc: utc("2026-01-13T23:00:00Z"), ext_close_utc: utc("2026-01-14T22:00:00Z"), early: false },
    { date: "2026-01-15", open_utc: utc("2026-01-15T14:30:00Z"), close_utc: utc("2026-01-15T21:00:00Z"), ext_open_utc: utc("2026-01-14T23:00:00Z"), ext_close_utc: utc("2026-01-15T22:00:00Z"), early: false },
    { date: "2026-01-16", open_utc: utc("2026-01-16T14:30:00Z"), close_utc: utc("2026-01-16T21:00:00Z"), ext_open_utc: utc("2026-01-15T23:00:00Z"), ext_close_utc: utc("2026-01-16T22:00:00Z"), early: false },
  ];
  // ES at 21:00 EST (02:00Z): 1D starts at the 18:00 EST (23:00Z) Globex open, 5D at the fifth session back.
  const esEvening = utc("2026-01-16T02:00:00Z");
  expect(startOf("1D", esEvening, globex, "future")).toBe(utc("2026-01-15T23:00:00Z"));
  expect(startOf("5D", esEvening, globex, "future")).toBe(utc("2026-01-11T23:00:00Z"));

  // Extended-hours equity at 19:30 EST (00:30Z): 1D starts at 04:00 EST (09:00Z), not UTC midnight.
  const equity: Session[] = [
    { date: "2026-01-15", open_utc: utc("2026-01-15T14:30:00Z"), close_utc: utc("2026-01-15T21:00:00Z"), ext_open_utc: utc("2026-01-15T09:00:00Z"), ext_close_utc: utc("2026-01-16T01:00:00Z"), early: false },
  ];
  expect(startOf("1D", utc("2026-01-16T00:30:00Z"), equity, "equity")).toBe(utc("2026-01-15T09:00:00Z"));

  // Crypto keeps the UTC midnight day boundary.
  expect(startOf("1D", esEvening, globex, "crypto")).toBe(utc("2026-01-16T00:00:00Z"));
});
