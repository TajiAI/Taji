import { expect, test } from "bun:test";
import { barSpan, follow, peerIndex, together } from "./sync";

const DAY = 86_400;
const OPEN = 13.5 * 3600;
/** Daily bars stamped 04:00 UTC, midnight ET, as the venue stamps them. */
const daily = [0, 1, 2, 3].map((d) => ({ t: d * DAY + 4 * 3600 }));
/** Two sessions of 5m bars from 13:30 UTC on days 1 and 2. */
const fiveMinute = [1, 2].flatMap((d) => Array.from({ length: 78 }, (_, i) => ({ t: d * DAY + OPEN + i * 300 })));

test("a coarser source lands a finer peer on its first bar inside the source bar", () => {
  const [t, end] = barSpan(daily, 2, "D")!;
  expect(fiveMinute[peerIndex(fiveMinute, t, end)!]!.t).toBe(2 * DAY + OPEN);
});

test("a finer source lands a coarser peer on the bar containing it", () => {
  const [t, end] = barSpan(fiveMinute, 80, "5m")!;
  expect(peerIndex(daily, t, end)).toBe(2);
});

test("a source after the peer's last bar takes that bar; before its first, none", () => {
  expect(peerIndex(daily, 9 * DAY, 9 * DAY + 300)).toBe(3);
  expect(peerIndex(fiveMinute, DAY, DAY + 300)).toBeNull();
  expect(peerIndex([], 0, 1)).toBeNull();
});

test("the last row's span is its timeframe's length", () => {
  expect(barSpan(daily, 3, "D")).toEqual([3 * DAY + 4 * 3600, 4 * DAY + 4 * 3600]);
  expect(barSpan(daily, 4, "D")).toBeNull();
});

const fiveIndex = (t: number) => {
  const i = fiveMinute.findLastIndex((row) => row.t <= t);
  return i < 0 ? 0 : i;
};

test("Time sync puts a daily chart's right-edge time on a 5m chart's right edge, keeping the 5m chart's width", () => {
  const t1 = daily[2]!.t + 20 * 3600;
  const span = { from: 1, t0: daily[0]!.t, t1, past: null, zoom: false };
  const [j0, j1] = follow(fiveMinute, [10, 50], span, { time: true, date_range: false }, fiveIndex)!;
  expect(fiveMinute[j1]!.t).toBe(2 * DAY + OPEN + 77 * 300);
  expect(j1 - j0).toBe(40);
  expect(follow(fiveMinute, [10, 50], span, { time: false, date_range: true }, fiveIndex)).toBeNull();
});

test("a right edge past the last bar stands as many bars past the follower's last; Date range takes a zoom's dates", () => {
  const live = { from: 1, t0: daily[1]!.t, t1: daily[3]!.t + 5 * DAY, past: 5, zoom: true };
  expect(follow(fiveMinute, [0, 100], { ...live, zoom: false }, { time: true, date_range: false }, fiveIndex)).toEqual([60, 160]);
  expect(follow(fiveMinute, [0, 100], live, { time: false, date_range: true }, fiveIndex)).toEqual([0, 160]);
});

test("a pane's last bar spans its timeframe's length, seconds and any count of minutes included", () => {
  const rows = [{ t: 100 }];
  expect(barSpan(rows, 0, "5s")).toEqual([100, 105]);
  expect(barSpan(rows, 0, "3m")).toEqual([100, 280]);
  expect(barSpan(rows, 0, "D")).toEqual([100, 100 + DAY]);
});

test("a chart kept mounted while another layout or desk shows follows no span, and none follows it", () => {
  const shown = [{ paneId: 1 }, { paneId: 2 }];
  expect([together(shown, 1, 2), together(shown, 1, 3), together(shown, 3, 1), together(undefined, 1, 2)]).toEqual([true, false, false, false]);
});
