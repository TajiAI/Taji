import { expect, test } from "bun:test";
import { closesAt, countdown, sessionDay, timeLeft } from "./countdown";

const T = 1_772_458_200;

test("the time left in the forming bar: mm:ss under an hour, hh:mm:ss from one, 00:00 past the end", () => {
  expect(countdown(T, "1m", T + 18)).toBe("00:42");
  expect(countdown(T, "1h", T + 1)).toBe("59:59");
  expect(countdown(T, "4h", T + 3600)).toBe("03:00:00");
  expect(countdown(T, "5m", T + 400)).toBe("00:00");
});

test("a daily or longer bar has no bar-length countdown", () => {
  for (const timeframe of ["D", "W", "M", "Y", null]) expect(countdown(T, timeframe, T + 18)).toBeNull();
});

test("a daily bar counts to its session's close, the 03:15:31", () => {
  const close = Date.UTC(2026, 9, 12, 20) / 1000;
  expect(timeLeft(close, close - (3 * 3600 + 15 * 60 + 31))).toBe("03:15:31");
});

test("a daily bar's session day holds whether the vendor stamps it at UTC midnight, New York midnight or the open", () => {
  for (const hour of [0, 4, 13.5]) expect(sessionDay(Date.UTC(2026, 8, 30) / 1000 + hour * 3600)).toBe("2026-09-30");
});

test("the tag counts down only a feed that streams: live, delayed late by its lag; a historical or stale bar does not form", () => {
  const forming = { t: T, closed: false };
  expect(closesAt(forming, "5m", null, "live", null)).toBe(T + 300);
  expect(closesAt(forming, "5m", null, "delayed", 900)).toBe(T + 1200);
  expect(closesAt(forming, "D", T + 3600, "live", null)).toBe(T + 3600);
  for (const liveness of ["historical", "stale", "disconnected", null]) expect(closesAt(forming, "5m", null, liveness, null)).toBeNull();
  expect(closesAt({ t: T, closed: true }, "5m", null, "live", null)).toBeNull();
});
