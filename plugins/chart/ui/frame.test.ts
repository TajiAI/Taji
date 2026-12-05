import { expect, test } from "bun:test";
import { ASK_MS, askedFor, asking, carryOf, covers, echoOf, heldAt, indexOf, keyedIndex, keyedOf, rangeOf, rangePost, timeAt } from "./frame";
import type { Row } from "@taji/plugin";

/** `n` daily bars, prices nobody reads. */
const series = (n: number): Row[] =>
  Array.from({ length: n }, (_, i) => ({ t: 1_764_547_200 + i * 86_400, o: 10, h: 11, l: 9, c: 10, v: 1 }));

const rows = series(500);
const last = rows.length - 1;

test("a committed end past the last bar is the last bar, the kernel's extent", () => {
  const { start, end } = rangeOf(rows, last - 3, last + 10, false)!;
  expect(start).toBe(rows[last - 3]!.t);
  expect(end).toBe(rows[last]!.t);
  expect(rangeOf(rows, -5, last + 10, true)!.end).toBe(rows[last]!.t);
});

test("a committed start before the first bar names both edges in time", () => {
  const { start, end } = rangeOf(rows, -5, 20.5, true)!;
  expect(start).toBe(rows[0]!.t - 5 * 86_400);
  expect(end).toBe(rows[20]!.t + 43_200);
});

test("a zoom posts no fetch: no start before the first bar, and no pan", () => {
  const post = rangePost(rows, -5, 20.5, { older: true, pan: false })!;
  expect(post.from).toBe(rows[0]!.t);
  expect(post.pan).toBe(false);
});

test("a pan posts what it shows, for the kernel to read on near the oldest bar", () => {
  expect(rangePost(rows, 30, 180, { older: false, pan: true })).toEqual({ from: rows[30]!.t, to: rows[180]!.t, pan: true });
  expect(rangePost(rows, -5, 20.5, { older: true, pan: true })!.from).toBe(rows[0]!.t - 5 * 86_400);
});

test("an index in time maps back to the same index", () => {
  for (const i of [-7.25, 0, 3.5, last, last + 4.75]) expect(indexOf(rows, timeAt(rows, i))).toBeCloseTo(i, 9);
});

test("a held window keeps its width in bars when history lands before it across a closed market", () => {
  // 5m bars Friday to 22:00, then Sunday from 23:00: the weekend holds none.
  const fri = Date.UTC(2025, 0, 31, 20, 0) / 1000;
  const sun = Date.UTC(2025, 1, 2, 23, 0) / 1000;
  const bars = (from: number, n: number) => Array.from({ length: n }, (_, i) => ({ t: from + i * 300, o: 1, h: 1, l: 1, c: 1, v: 1 }));
  const loaded = bars(sun, 600);
  // Panned 40 bars before the first: its start is named off the mean spacing, inside the weekend.
  const [t0, t1] = [timeAt(loaded, -40), timeAt(loaded, 10)];
  expect(t0).toBeGreaterThan(fri + 2 * 3600);
  const merged = [...bars(fri, 24), ...loaded];
  const [i0, i1] = heldAt(merged, t1, 50);
  expect(i1 - i0).toBe(50);
  expect(i1).toBeCloseTo(24 + 10, 9);
  // Mapping the start back by time held only the bars between the weekend and the end.
  expect(i1 - indexOf(merged, t0)).toBeLessThan(12);
});

test("the kernel's window inside the page's own ask is its answer; one outside is someone else's", () => {
  const asked = { start: 1000, end: 5000 };
  expect(askedFor({ start_utc: 1300, end_utc: 4700 }, asked)).toBe(true);
  expect(askedFor({ start_utc: 900, end_utc: 4700 }, asked)).toBe(false);
  expect(askedFor({ start_utc: 1300, end_utc: 4700 }, null)).toBe(false);
});

test("a drag's nested asks answered by one merged echo leave none to swallow a later outside range", () => {
  let asks = asking([], { start: 1000, end: 2000 }, "SPY|D", 0);
  asks = asking(asks, { start: 1200, end: 2000 }, "SPY|D", 10);
  asks = asking(asks, { start: 1500, end: 2000 }, "SPY|D", 20);
  const left = echoOf(asks, { start_utc: 1500, end_utc: 2000 }, "SPY|D", 30);
  expect(left).toEqual([]);
  expect(echoOf(left!, { start_utc: 1700, end_utc: 1900 }, "SPY|D", 40)).toBeNull();
});

test("echoes landing one by one are each the page's own, oldest first", () => {
  let asks = asking([], { start: 1000, end: 2000 }, "SPY|D", 0);
  asks = asking(asks, { start: 1200, end: 2000 }, "SPY|D", 10);
  asks = asking(asks, { start: 1500, end: 2000 }, "SPY|D", 20);
  for (const start_utc of [1000, 1200, 1500]) {
    asks = echoOf(asks, { start_utc, end_utc: 2000 }, "SPY|D", 30)!;
    expect(asks).not.toBeNull();
  }
  expect(asks).toEqual([]);
});

test("an ask of another chart, or past its time, answers nothing", () => {
  const asks = asking([], { start: 1000, end: 2000 }, "SPY|D", 0);
  expect(echoOf(asks, { start_utc: 1200, end_utc: 1800 }, "AAPL|D", 10)).toBeNull();
  expect(echoOf(asks, { start_utc: 1200, end_utc: 1800 }, "SPY|D", ASK_MS)).toBeNull();
  expect(asking(asks, { start: 5, end: 9 }, "AAPL|D", 10)).toEqual([{ start: 5, end: 9, on: "AAPL|D", at: 10 }]);
});

test("new bars of the same series carry an index by its time; another series' bars, or the same array, carry nothing", () => {
  const was = [{ t: 600 }, { t: 900 }, { t: 1200 }] as Row[];
  const rows = [{ t: 0 }, { t: 300 }, ...was] as Row[];
  expect(carryOf(was, rows, true)!(1.5)).toBeCloseTo(3.5, 9);
  expect(carryOf(was, rows, false)).toBeUndefined();
  expect(carryOf(rows, rows, true)).toBeUndefined();
  expect(carryOf([was[0]!], rows, true)).toBeUndefined();
});

test("a window held past the last bar keeps its bars past it when a reread changes the history's spacing", () => {
  // The same last bar, a Thursday, its history reread at another mean spacing: every day, then weekdays alone.
  const daily = series(298);
  const end = daily.at(-1)!.t;
  const weekdays: Row[] = [];
  for (let t = end; weekdays.length < 300; t -= 86_400) if (![0, 6].includes(new Date(t * 1000).getUTCDay())) weekdays.unshift({ ...daily[0]!, t });
  const past = 167;
  const t1 = timeAt(daily, daily.length - 1 + past);
  const [, i1] = heldAt(weekdays, t1, 100);
  expect(Math.round(i1 - (weekdays.length - 1))).toBe(past);
});

test("rows cover the kernel's range when they reach its end; a range starting before history still follows", () => {
  const range = { start_utc: rows[100]!.t, end_utc: rows[400]!.t };
  expect(covers(rows, range)).toBe(true);
  expect(covers(rows.slice(0, 300), range)).toBe(false);
  expect(covers(rows.slice(200), range)).toBe(true);
  const before = { start_utc: rows[0]!.t - 86_400, end_utc: rows[400]!.t };
  expect(covers(rows, before)).toBe(true);
});

test("a keyed crosshair holds its bar by time: bars read on before it keep that bar; its bar gone or another series clears it", () => {
  const keyed = { t: rows[10]!.t, k: 0, series: "SPY|1D" };
  expect(keyedIndex(rows, keyed, "SPY|1D")).toBe(10);
  // The kernel reads on: 40 older bars prepended.
  const older = [...series(540).slice(0, 40).map((row) => ({ ...row, t: row.t - 40 * 86_400 })), ...rows];
  expect(keyedIndex(older, keyed, "SPY|1D")).toBe(50);
  expect(keyedIndex(rows.slice(11), keyed, "SPY|1D")).toBeNull();
  expect(keyedIndex(rows, { ...keyed, t: keyed.t + 1 }, "SPY|1D")).toBeNull();
  expect(keyedIndex(rows, keyed, "QQQ|1D")).toBeNull();
  expect(keyedIndex([], keyed, "SPY|1D")).toBeNull();
});

test("a keyed crosshair in a run of bricks at one time holds its place in the run: stepping inside it, bars read on before it; a run shorter than its place clears it", () => {
  // A bar that crossed three boxes: bricks 10-12 share its time.
  const bricks = rows.slice(0, 20).map((row, i) => ({ ...row, t: i >= 10 && i <= 12 ? rows[10]!.t : row.t }));
  const at = (k: number) => ({ t: rows[10]!.t, k, series: "SPY|renko" });
  expect([10, 11, 12].map((i) => keyedOf(bricks, i, "SPY|renko"))).toEqual([at(0), at(1), at(2)]);
  expect([0, 1, 2].map((k) => keyedIndex(bricks, at(k), "SPY|renko"))).toEqual([10, 11, 12]);
  const older = [...series(5).map((row) => ({ ...row, t: row.t - 5 * 86_400 })), ...bricks];
  expect(keyedIndex(older, at(2), "SPY|renko")).toBe(17);
  const shrunk = bricks.filter((_, i) => i !== 12);
  expect(keyedIndex(shrunk, at(2), "SPY|renko")).toBeNull();
});
