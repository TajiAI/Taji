import { expect, jest, test } from "bun:test";
import { autoStep, burst, DETENT_HOLD, detent, commitBurst, gateHint, holdAtEdge, holdsLanding, holdsOld, holdsTimeframe, landOn, landing, lives, PUSH, pushed, restAt, rungRatio, seriesOf, sessionSwitch, warmRungs } from "./autozoom";
import { indexOf, timeAt } from "./frame";
import type { Row } from "@taji/plugin";
import { TimeScale } from "./timescale";

const LADDER = ["1m", "5m", "15m", "1h", "4h", "D", "W", "M"];
const bar = (t: number): Row => ({ t, o: 1, h: 1, l: 1, c: 1, v: 1 });
/** `n` bars `step` seconds apart, ending on 2026-10-28 20:00 UTC. */
const series = (n: number, step: number): Row[] => Array.from({ length: n }, (_, i) => bar(1_793_217_600 - (n - 1 - i) * step));
const three = () => 3;

test("a bar narrower than the floor steps coarser, wider than the ceiling finer, inside the band none", () => {
  expect(autoStep(2.9, "5m", LADDER, 3, 30, three)).toBe("15m");
  expect(autoStep(31, "15m", LADDER, 3, 30, three)).toBe("5m");
  expect(autoStep(3, "5m", LADDER, 3, 30, three)).toBeNull();
  expect(autoStep(30, "5m", LADDER, 3, 30, three)).toBeNull();
});

test("the ladder's ends and a timeframe off it stay", () => {
  expect(autoStep(2, "M", LADDER, 3, 30, three)).toBeNull();
  expect(autoStep(40, "1m", LADDER, 3, 30, three)).toBeNull();
  expect(autoStep(2, "30m", LADDER, 3, 30, three)).toBeNull();
});

test("a landing outside the band is refused, so a switch never flips back", () => {
  // 2.9 px a 5m bar lands 8.7 px a 15m one, past a ceiling of 8; 9 px a 15m bar lands 3 px a 5m one, under a floor of 4.
  expect(autoStep(2.9, "5m", LADDER, 3, 8, three)).toBeNull();
  expect(autoStep(9, "15m", LADDER, 4, 8, three)).toBeNull();
  expect(autoStep(9, "15m", LADDER, 3, 8, three)).toBe("5m");
});

test("the ratio counts bars by time: an equity RTH day is 2 4h bars, 5m to 15m is 3", () => {
  // Five sessions (Monday 2026-10-26 on) of 4h bars at 13:30 and 17:30 UTC (9:30 and 13:30 New York).
  const day = 1_793_021_400;
  const fours = [0, 1, 2, 3, 4].flatMap((d) => [bar(day + d * 86_400), bar(day + d * 86_400 + 14_400)]);
  expect(rungRatio(fours, 0, fours.length - 1, "4h", "D")).toBe(2);
  const fives = series(90, 300);
  expect(rungRatio(fives, 0, 89, "5m", "15m")).toBe(3);
  // Going finer there is nothing finer to count: the nominal ratio.
  expect(rungRatio(fours, 0, 9, "D", "4h")).toBe(6);
});

test("a zoom out across 3 px on 5m lands on 15m with the same span on screen, within a bar", () => {
  const fives = series(2000, 300);
  const fifteens = series(700, 900);
  const time = new TimeScale();
  time.size(1000, fives.length);
  let to: string | null = null;
  // The wheel's notch about the right edge, as Pane's bare wheel zooms.
  while (to === null) {
    time.zoom(0.9, 1000);
    const [i0, i1] = time.window();
    to = autoStep(time.spacing, "5m", LADDER, 3, 30, (next) => rungRatio(fives, i0, i1, "5m", next));
  }
  expect(to).toBe("15m");
  const [i0, i1] = time.window();
  const [t0, t1] = [timeAt(fives, i0), timeAt(fives, i1)];
  // Pane's swap: the scale sized to the new rows, then framed off the wheel's anchor, the right edge.
  const anchor = { x: 1000, i: time.index(1000), spacing: time.spacing };
  time.size(1000, fifteens.length);
  time.frame(...landing(fives, fifteens, anchor, rungRatio(fives, i0, i1, "5m", "15m"), 1000));
  const [j0, j1] = time.window();
  expect(Math.abs(timeAt(fifteens, j0) - t0)).toBeLessThanOrEqual(900);
  expect(Math.abs(timeAt(fifteens, j1) - t1)).toBeLessThanOrEqual(900);
  expect(time.spacing).toBeGreaterThanOrEqual(3);
  expect(time.spacing).toBeLessThanOrEqual(30);
});

/** 08:00-24:00 UTC weekdays (an extended session), its last bar at `end`; `sparse` keeps one bar in three of the last hour (after-hours prints). */
function session(n: number, step: number, end: number, sparse = false): Row[] {
  const out: Row[] = [];
  for (let t = end; out.length < n; t -= step) {
    const day = new Date(t * 1000);
    if (day.getUTCHours() < 8 || [0, 6].includes(day.getUTCDay())) continue;
    if (sparse && t > end - 3600 && t !== end && (t / step) % 3 !== 0) continue;
    out.unshift(bar(t));
  }
  return out;
}
const W = 1400;
/** Thursday 2026-10-29 23:55 UTC, the 5m's last bar; the 15m's is 23:45 and the 1m's 23:59, as the kernel's buckets fall. */
const END5 = Date.UTC(2026, 9, 29, 23, 55) / 1000;

/** A 5m pane (after-hours prints sparse) framed `s` px a bar with plot x `x` on time `t`, then switched by `factor` onto `rows`: the anchor before, the scale after. */
function switched(rows: Row[], s: number, x: number, t: number, factor: number) {
  const five = session(900, 300, END5, true);
  const time = new TimeScale();
  time.size(W, five.length);
  const a = indexOf(five, t);
  time.frame(a - x / s, a + (W - x) / s);
  const anchor = { x, i: time.index(x), spacing: time.spacing };
  time.size(W, rows.length);
  time.frame(...landing(five, rows, anchor, factor, W));
  return { five, anchor, time };
}

test("a pinch's switch keeps the time under the pointer at its x, the bar the ratio's width", () => {
  const fifteen = session(400, 900, END5 - 600);
  // 2.9 px a bar, the pointer on 20:00 at 900 px, the right edge past the last bar.
  const { anchor, time } = switched(fifteen, 2.9, 900, END5 - 4 * 3600 + 300, 3);
  expect(time.spacing).toBeCloseTo(8.7, 6);
  expect(Math.abs(timeAt(fifteen, time.index(anchor.x)) - (END5 - 4 * 3600 + 300))).toBeLessThanOrEqual(900);
});

test("an unanchored zoom's switch keeps the plot's centre", () => {
  const fifteen = session(400, 900, END5 - 600);
  const at = END5 - 2 * 3600;
  const { time } = switched(fifteen, 2.9, W / 2, at, 3);
  expect(time.spacing).toBeCloseTo(8.7, 6);
  expect(Math.abs(timeAt(fifteen, time.index(W / 2)) - at)).toBeLessThanOrEqual(900);
});

test("the time axis's drag keeps its right edge: past the last bar, the same px past it", () => {
  const fifteen = session(400, 900, END5 - 600);
  // The right edge 10.5 bars past the 5m's last, 30.45 px.
  const { time } = switched(fifteen, 2.9, W, END5 + 10.5 * 300, 3);
  expect(time.spacing).toBeCloseTo(8.7, 6);
  expect((time.index(W) - (fifteen.length - 1)) * time.spacing).toBeCloseTo(30.45, 6);
});

test("5m to 1m with the plot's right 40% past the last bar lands on the bars, the pointer's time kept", () => {
  const one = session(3000, 60, END5 + 240, true);
  // 31 px a bar; the pointer on 21:55 at 100 px, the last bar 2 h on at 844 px (18:00 and 19:55 New York).
  const x = 100;
  const { anchor, time } = switched(one, 31, x, END5 - 7200, 1 / 5);
  expect(anchor.i).toBeLessThan(899);
  expect(time.spacing).toBeCloseTo(6.2, 6);
  expect(Math.abs(timeAt(one, time.index(x)) - (END5 - 7200))).toBeLessThanOrEqual(60);
  // The 1m bars run from the left edge to the last, right of the pointer and on the plot.
  const [i0] = time.window();
  expect(i0).toBeGreaterThan(0);
  const lastX = time.x(one.length - 1);
  expect(lastX).toBeGreaterThan(x);
  expect(lastX).toBeLessThan(W);
});

test("the rungs held warm are the next two the way the zoom last went, and D, W and M; none off the ladder", () => {
  expect(warmRungs("5m", LADDER, true)).toEqual(["15m", "1h", "D", "W", "M"]);
  expect(warmRungs("5m", LADDER, false)).toEqual(["1m", "D", "W", "M"]);
  expect(warmRungs("1h", LADDER, false)).toEqual(["5m", "15m", "D", "W", "M"]);
  expect(warmRungs("D", LADDER, true)).toEqual(["W", "M"]);
  expect(warmRungs("M", LADDER, false)).toEqual(["D", "W"]);
  expect(warmRungs("30m", LADDER, true)).toEqual([]);
});

/** The nominal finer bars per coarser from `tf`, as `rungRatio` counts with no rows. */
const nominal = (tf: string) => (to: string) => rungRatio([], 0, -1, tf, to);

test("a flick past the next rung's band lands on the rung that fits (5m at 0.5 px is 1h at 6, 4h at 300 px is 15m at 18.75)", () => {
  expect(autoStep(0.5, "5m", LADDER, 3, 30, nominal("5m"))).toBe("1h");
  expect(autoStep(300, "4h", LADDER, 3, 30, nominal("4h"))).toBe("15m");
  // Past every rung's band but the last's: the ladder's end.
  expect(autoStep(0.000_01, "1m", LADDER, 3, 30, nominal("1m"))).toBeNull();
});

test("a refused rung is skipped and the next that fits is taken", () => {
  expect(autoStep(2, "5m", LADDER, 3, 30, nominal("5m"))).toBe("15m");
  expect(autoStep(2, "5m", LADDER, 3, 30, nominal("5m"), new Set(["15m"]))).toBe("1h");
  // 2.9 px on 5m past a refused 15m is 34.8 px on 1h, over a ceiling of 30.
  expect(autoStep(2.9, "5m", LADDER, 3, 30, nominal("5m"), new Set(["15m"]))).toBeNull();
});

test("a wheel burst from 1m to about 4h posts one switch, at rest, onto the rung its zoom reached past the scale's clamp", () => {
  jest.useFakeTimers();
  try {
    const ones = series(3 * 1440, 60);
    const time = new TimeScale();
    time.size(1400, ones.length);
    const posted: string[] = [];
    const wheel = burst(20, (spacing) => {
      const [i0, i1] = time.window();
      const to = autoStep(spacing, "1m", LADDER, 3, 30, (next) => rungRatio(ones, i0, i1, "1m", next));
      if (to) posted.push(to);
    });
    for (let n = 0; n < 30; n++) {
      const before = time.spacing;
      time.zoom(0.85, 1400);
      wheel.step(before, 0.85, time.spacing, 1400);
      jest.advanceTimersByTime(2);
    }
    expect(time.spacing).toBe(0.5);
    expect(posted).toEqual([]);
    jest.advanceTimersByTime(17);
    expect(posted).toEqual([]);
    jest.advanceTimersByTime(1);
    expect(posted).toEqual(["4h"]);
  } finally {
    jest.useRealTimers();
  }
});

test("a switch's new rows cover its landing once they hold its first and last bars' buckets, not before", () => {
  const fives = series(600, 300);
  const fifteens = series(200, 900);
  // 2.9 px a 5m bar across 1400 px about the right edge, 10 bars past the last: the window is the last ~470 5m bars.
  const anchor = { x: 1400, i: fives.length - 1 + 10, spacing: 2.9 };
  expect(holdsLanding(fifteens, fives, anchor, 1400, "15m")).toBe(true);
  // A load's first frame, its oldest rows: they reach back but not to the last bar.
  expect(holdsLanding(fifteens.slice(0, 120), fives, anchor, 1400, "15m")).toBe(false);
  // The newest rows only, short of the window's first bar.
  expect(holdsLanding(fifteens.slice(100), fives, anchor, 1400, "15m")).toBe(false);
  expect(holdsLanding([], fives, anchor, 1400, "15m")).toBe(false);
});

test("a custom ladder steps between its own rungs, a timeframe off it stays, and the band is the settings'", () => {
  const ladder = ["1m", "15m", "4h"];
  const fifteen = () => 15;
  expect(autoStep(2, "1m", ladder, 2.5, 60, fifteen)).toBe("15m");
  expect(autoStep(61, "15m", ladder, 2.5, 60, fifteen)).toBe("1m");
  expect(autoStep(2, "5m", ladder, 2.5, 60, fifteen)).toBeNull();
  // A floor of 5 and a ceiling of 50: 4.9 px steps, 5 px holds, 51 px a 15m bar lands 17 px a 5m one.
  expect(autoStep(4.9, "5m", LADDER, 5, 50, three)).toBe("15m");
  expect(autoStep(5, "5m", LADDER, 5, 50, three)).toBeNull();
  expect(autoStep(51, "15m", LADDER, 5, 50, three)).toBe("5m");
});

test("an extended session's day is 4 4h bars, an RTH day's 2", () => {
  const fours = session(20, 14_400, Date.UTC(2026, 9, 29, 20) / 1000);
  expect(rungRatio(fours, 0, fours.length - 1, "4h", "D")).toBe(4);
});

test("zoomed out at the left edge of held history, every rung but the last still steps coarser", () => {
  const steps: Record<string, number> = { "1m": 60, "5m": 300, "15m": 900, "1h": 3600, "4h": 14_400, D: 86_400, W: 604_800, M: 2_629_746 };
  for (const [at, tf] of LADDER.entries()) {
    // A short history on each rung, the zoom about the plot's left edge, past the first bar.
    const rows = series(tf === "M" ? 4 : 30, steps[tf]!);
    const time = new TimeScale();
    time.size(W, rows.length);
    let to: string | null = null;
    for (let n = 0; n < 300 && to === null; n++) {
      time.zoom(0.9, 0);
      const [i0, i1] = time.window();
      // A short history's default frame is wider than the band: only the zoom's steps under its floor count.
      if (time.spacing < 3) to = autoStep(time.spacing, tf, LADDER, 3, 30, (next) => rungRatio(rows, i0, i1, tf, next));
    }
    expect([tf, to]).toEqual([tf, LADDER[at + 1] ?? null]);
  }
});

test("a wide pane's zoom out past the first bar still narrows the bar: the clamp moves the window, not its width", () => {
  // The bare wheel's step about the right edge, on plots 1400, 2560 and a 5K display's 4653 px wide.
  for (const w of [1400, 2560, 4653]) {
    for (const [rows, tf, to] of [
      [session(330, 14_400, Date.UTC(2026, 9, 29, 20) / 1000), "4h", "D"],
      [series(20, 86_400), "D", "W"],
    ] as const) {
      const time = new TimeScale();
      time.size(w, rows.length);
      let step: string | null = null;
      for (let n = 0; n < 300 && step === null; n++) {
        time.zoom(0.9, w);
        const [i0, i1] = time.window();
        if (time.spacing < 3) step = autoStep(time.spacing, tf, LADDER, 3, 30, (next) => rungRatio(rows, i0, i1, tf, next));
      }
      expect([w, tf, step]).toEqual([w, tf, to]);
    }
  }
});

test("an anchor before the first bar keeps its time and the bar's width, and the window still holds bars", () => {
  const fours = session(300, 14_400, Date.UTC(2026, 9, 29, 20) / 1000);
  const days = fours.filter((row) => new Date(row.t * 1000).getUTCHours() === 8).map((row) => bar(row.t - 8 * 3600));
  for (const i of [-20, -2000]) {
    const time = new TimeScale();
    time.size(W, days.length);
    time.frame(...landing(fours, days, { x: 300, i, spacing: 2.9 }, 4, W));
    expect(time.spacing).toBeCloseTo(11.6, 6);
    const [i0, i1] = time.window();
    expect(i1).toBeGreaterThanOrEqual(0);
    expect(i0).toBeLessThanOrEqual(days.length - 1);
    // Twenty 4h bars before the first is five days: its time kept within a day. Two thousand is past the clamp.
    if (i === -20) expect(Math.abs(timeAt(days, time.index(300)) - timeAt(fours, i))).toBeLessThanOrEqual(86_400);
  }
});

test("a switch ends when the pane's symbol changes or the auto timeframe turns off", () => {
  const on = { from: "AAPL|5m|regular", to: "AAPL|15m|regular", auto: true };
  expect(lives(on, "AAPL|5m|regular", true)).toBe(true);
  expect(lives(on, "AAPL|15m|regular", true)).toBe(true);
  expect(lives(on, "MSFT|5m|regular", true)).toBe(false);
  expect(lives(on, "AAPL|15m|regular", false)).toBe(false);
});

test("a change of session alone holds the rows drawn, no live frame of the new session, until its rows cover the window kept", () => {
  const W = 1000;
  const regular = series(400, 300);
  const time = new TimeScale();
  time.size(W, regular.length);
  time.frame(200, 399);
  const [from, to] = [seriesOf("SPY", "5m", "regular"), seriesOf("SPY", "5m", "extended")];
  expect(sessionSwitch(from, seriesOf("QQQ", "5m", "extended"), regular, regular, time)).toBeNull();
  expect(sessionSwitch(from, seriesOf("SPY", "15m", "regular"), regular, regular, time)).toBeNull();
  const held = sessionSwitch(from, to, regular, regular, time)!;
  // Auto off does not end it; another symbol does.
  expect(lives(held, to, false)).toBe(true);
  expect(lives(held, seriesOf("QQQ", "5m", "extended"), false)).toBe(false);
  // Before the new session's first history frame the old rows draw; the pane subscribes to no live bar while it holds.
  expect(holdsOld(held, to, [], false, "5m")).toBe(true);
  const extended = series(700, 300);
  expect(holdsOld(held, to, extended.slice(600), false, "5m")).toBe(true);
  expect(holdsOld(held, to, extended, false, "5m")).toBe(false);
  expect(holdsOld(held, to, [], true, "5m")).toBe(false);
  // It lands at the same bar width with the right edge on the same time.
  const edge = timeAt(regular, time.index(W));
  time.size(W, extended.length);
  time.frame(...landing(held.was, extended, held.anchor, held.factor, W));
  expect(time.spacing).toBeCloseTo(held.anchor.spacing, 6);
  expect(timeAt(extended, time.index(W))).toBeCloseTo(edge, 0);
});

test("the detent is each band edge's last 15% in log spacing, deepest at the edge, nothing past it", () => {
  // 1.5 to 30 px: 15% of the log band (a factor of 20) is a factor of 20 ** 0.15, 2.35 px over the floor and 19.1 px under the ceiling.
  expect(detent(6, 1.5, 30)).toBe(0);
  expect(detent(1.5 * 20 ** 0.15, 1.5, 30)).toBeCloseTo(0, 9);
  expect(detent(1.5 * 20 ** 0.06, 1.5, 30)).toBeCloseTo(0.6, 9);
  expect(detent(1.5, 1.5, 30)).toBe(1);
  expect(detent(30 / 20 ** 0.09, 1.5, 30)).toBeCloseTo(0.4, 9);
  expect(detent(1.4, 1.5, 30)).toBe(0);
  expect(detent(31, 1.5, 30)).toBe(0);
});

test("wheeled out from 6 px, no gate opens before 2.4 px", () => {
  let spacing = 6;
  while (detent(spacing, 1.5, 30) === 0) spacing *= 0.9;
  expect(spacing).toBeLessThan(2.4);
  expect(spacing).toBeGreaterThan(2.1);
});

test("a burst that began outside the detents lands on the floor and the ceiling, never past them", () => {
  let spacing = 6;
  for (let n = 0; n < 100; n++) spacing *= holdAtEdge(spacing, 0.9 ** (1 - DETENT_HOLD * detent(spacing, 1.5, 30)), 1.5, 30, false);
  expect(spacing).toBeGreaterThanOrEqual(1.5);
  expect(spacing).toBeCloseTo(1.5, 9);
  spacing = 6;
  for (let n = 0; n < 100; n++) spacing *= holdAtEdge(spacing, 1.1 ** (1 - DETENT_HOLD * detent(spacing, 1.5, 30)), 1.5, 30, false);
  expect(spacing).toBeLessThanOrEqual(30);
  expect(spacing).toBeCloseTo(30, 9);
  // A big step lands on the edge too.
  expect(6 * holdAtEdge(6, 0.01, 1.5, 30, false)).toBeCloseTo(1.5, 12);
  expect(6 * holdAtEdge(6, 100, 1.5, 30, false)).toBeCloseTo(30, 12);
});

test("a burst that began in a detent is free to go past the edge", () => {
  expect(holdAtEdge(1.5, 0.9, 1.5, 30, true)).toBe(0.9);
  expect(1.5 * holdAtEdge(1.5, 0.9, 1.5, 30, true)).toBeLessThan(1.5);
  expect(30 * holdAtEdge(30, 1.1, 1.5, 30, true)).toBeGreaterThan(30);
  // The edge itself switches nothing.
  expect(autoStep(1.5, "5m", LADDER, 1.5, 30, three)).toBeNull();
  expect(autoStep(1.5 * 0.9, "5m", LADDER, 1.5, 30, three)).toBe("15m");
});

test("an edge held at rest, the burst's next step outward is held there", () => {
  expect(holdAtEdge(1.5, 0.9, 1.5, 30, false)).toBe(1);
  expect(holdAtEdge(30, 1.1, 1.5, 30, false)).toBe(1);
  expect(holdAtEdge(1.5, 1.1, 1.5, 30, false)).toBe(1.1);
});

test("a push must carry the bar past the edge by PUSH to switch, else it springs back to the edge", () => {
  expect(PUSH).toBe(0.7);
  const step = (spacing: number) => {
    const rest = restAt(spacing, 1.5, 30);
    return { rest, to: autoStep(rest, "5m", LADDER, 1.5, 30, three) };
  };
  // Floor: resting at 0.8 of it is short; at 0.65 it switches.
  expect(step(1.5 * 0.8)).toEqual({ rest: 1.5, to: null });
  expect(pushed(1.5 * 0.8, 1.5, 30)).toBe(false);
  expect(pushed(1.5 * 0.65, 1.5, 30)).toBe(true);
  expect(step(1.5 * 0.65)).toEqual({ rest: 1.5 * 0.65, to: "15m" });
  // Ceiling: 1 / 0.8 and 1 / 0.65 of it.
  expect(step(30 / 0.8)).toEqual({ rest: 30, to: null });
  expect(pushed(30 / 0.8, 1.5, 30)).toBe(false);
  expect(pushed(30 / 0.65, 1.5, 30)).toBe(true);
  expect(step(30 / 0.65).rest).toBe(30 / 0.65);
  expect(autoStep(30 / 0.65, "15m", LADDER, 1.5, 30, three)).toBe("5m");
  // Inside the band a burst stays where it rests.
  expect(restAt(6, 1.5, 30)).toBe(6);
  expect(restAt(1.5, 1.5, 30)).toBe(1.5);
});

test("a plain burst begun outside the band holds its timeframe and is not sprung back; one begun at the edge pushes", () => {
  // A ⌥ zoom left the bar at 1.0 px under a 1.5 floor.
  expect(holdsTimeframe(1.0, 1.5, 30)).toBe(true);
  expect(holdsTimeframe(35, 1.5, 30)).toBe(true);
  expect(commitBurst(1.0, 0.9, 1.5, 30)).toEqual({ rest: 0.9, switches: false });
  expect(commitBurst(1.0, 1.1, 1.5, 30)).toEqual({ rest: 1.1, switches: false });
  expect(commitBurst(35, 40, 1.5, 30)).toEqual({ rest: 40, switches: false });
  // Exactly the edge is inside: a push short of PUSH springs back, a full push switches.
  expect(holdsTimeframe(1.5, 1.5, 30)).toBe(false);
  expect(commitBurst(1.5, 1.5 * 0.8, 1.5, 30)).toEqual({ rest: 1.5, switches: true });
  expect(commitBurst(1.5, 1.5 * 0.65, 1.5, 30)).toEqual({ rest: 1.5 * 0.65, switches: true });
  expect(commitBurst(30, 30 / 0.65, 1.5, 30)).toEqual({ rest: 30 / 0.65, switches: true });
  expect(commitBurst(6, 6, 1.5, 30)).toEqual({ rest: 6, switches: true });
});

test("the hint under the gate prints its keys per platform", () => {
  expect(gateHint(true)).toBe("⌥ Scroll to zoom without switching · ⌘ Double tap or open chart settings to turn off auto timeframe");
  expect(gateHint(false)).toBe("Alt + Scroll to zoom without switching · Ctrl + Double tap or open chart settings to turn off auto timeframe");
});

/** A history `n` half-hours long, as a future's ETH and RTH views are. */
const halfHours = (n: number): Row[] => Array.from({ length: n }, (_, i) => bar(1_793_000_000 + i * 1800));

test("a session switch keeps the newest bar's x and the bar's width whatever the new history can't fill, and so back", () => {
  const [eth, rth] = [halfHours(91), halfHours(28)];
  const [ids, back] = [seriesOf("ESZ26", "30m", "extended"), seriesOf("ESZ26", "30m", "regular")];
  const time = new TimeScale();
  time.size(1010, eth.length);
  const [spacing, lastX] = [time.spacing, time.x(90)];
  const to = sessionSwitch(ids, back, rth, eth, time)!;
  time.size(1010, rth.length);
  landOn(time, to, rth);
  expect(time.spacing).toBeCloseTo(spacing, 9);
  expect(time.x(27)).toBeCloseTo(lastX, 6);
  // The room the shorter history can't fill is on the left, past bar 0, and a re-size keeps it.
  expect(time.window()[0]).toBeLessThan(-37.5);
  time.size(1010, rth.length);
  expect(time.x(27)).toBeCloseTo(lastX, 6);
  const home = sessionSwitch(back, ids, eth, rth, time)!;
  time.size(1010, eth.length);
  landOn(time, home, eth);
  expect(time.spacing).toBeCloseTo(spacing, 9);
  expect(time.x(90)).toBeCloseTo(lastX, 6);
});

/** An auto switch (`auto` true) landing with the right edge `past` bars past `rows`' end, the plot 1010 px, the bar 10 px. */
const autoSwitch = (was: Row[], past: number): Parameters<typeof landOn>[1] => ({ from: "a", to: "b", rows: was, was, anchor: { x: 1010, i: was.length - 1 + past, spacing: 10 }, w: 1010, factor: 1, auto: true });

test("a plain switch onto a short history clamps at the default frame's room, though a session switch before it left more", () => {
  const [eth, rth, short] = [halfHours(91), halfHours(28), halfHours(13)];
  const time = new TimeScale();
  time.size(1010, eth.length);
  time.size(1010, rth.length);
  landOn(time, sessionSwitch(seriesOf("ESZ26", "30m", "extended"), seriesOf("ESZ26", "30m", "regular"), rth, eth, time)!, rth);
  expect(time.window()[0]).toBeLessThan(-37.5);
  time.size(1010, short.length);
  landOn(time, autoSwitch(eth, 40), short);
  // 12 bars and the 10.5 of pad: the default frame's width, which the pan may leave empty before bar 0.
  expect(time.window()[0]).toBeGreaterThanOrEqual(-22.5 - 1e-9);
});

test("an AAPL session switch on a short history keeps its newest bar's x as a future's does", () => {
  const [ext, reg] = [halfHours(40), halfHours(25)];
  const time = new TimeScale();
  time.size(1010, ext.length);
  const lastX = time.x(39);
  landOn(time, sessionSwitch(seriesOf("AAPL", "30m", "extended"), seriesOf("AAPL", "30m", "regular"), reg, ext, time)!, reg);
  time.size(1010, reg.length);
  expect(time.x(24)).toBeCloseTo(lastX, 6);
});

/** 30m bars over Mon-Wed 2026-10-26..28 (UTC read as the exchange's clock): a day's bars run `from` to `to` hours inclusive, the 24h view's from Sunday 20:00 to Wednesday 20:00. */
const MONDAY = Date.UTC(2026, 9, 26) / 1000;
const at = (day: number, hour: number) => MONDAY + day * 86_400 + hour * 3600;
const view = (from: number, to: number, days = [0, 1, 2]): Row[] => days.flatMap((d) => Array.from({ length: Math.round((to - from) * 2) + 1 }, (_, k) => bar(at(d, from + k / 2))));
const VIEWS = {
  regular: view(9.5, 16),
  extended: view(4, 20),
  all: Array.from({ length: (at(2, 20) - at(-1, 20)) / 1800 + 1 }, (_, k) => bar(at(-1, 20) + k * 1800)),
};

/** A 30m chart on `from`'s rows scrolled so its right edge is on time `t`, switched to `to`'s rows: the time then at the landed right edge. */
function switchedAt(from: Row[], to: Row[], t: number): number {
  const time = new TimeScale();
  time.size(1010, from.length);
  const edge = indexOf(from, t);
  time.frame(edge - 20, edge);
  expect(Math.abs(timeAt(from, time.index(time.w)) - t)).toBeLessThan(1);
  const [ids, next] = [seriesOf("AAPL", "30m", "a"), seriesOf("AAPL", "30m", "b")];
  const sw = sessionSwitch(ids, next, to, from, time)!;
  time.size(1010, to.length);
  landOn(time, sw, to);
  return timeAt(to, time.index(time.w));
}

test("a right edge on a time every view holds stays on it across RTH, ETH, 24h and back", () => {
  const t = at(1, 11);
  const path = [VIEWS.regular, VIEWS.extended, VIEWS.all, VIEWS.extended, VIEWS.regular];
  for (let k = 0; k + 1 < path.length; k++) expect(Math.abs(switchedAt(path[k]!, path[k + 1]!, t) - t)).toBeLessThanOrEqual(1800);
});

test("narrowing lands a vanished time on the nearest surviving bar", () => {
  // Monday 18:00 sits 2 h after RTH's last bar and 15.5 h before Tuesday's first: the close bar.
  expect(switchedAt(VIEWS.extended, VIEWS.regular, at(0, 18))).toBe(at(0, 16));
  // Tuesday 08:00 is 1.5 h before the open and 16 h after Monday's close: the open.
  expect(switchedAt(VIEWS.extended, VIEWS.regular, at(1, 8))).toBe(at(1, 9.5));
  // Monday 23:00 is 3 h after ETH's last bar and 5 h before Tuesday's first.
  expect(switchedAt(VIEWS.all, VIEWS.extended, at(0, 23))).toBe(at(0, 20));
});

test("a seconds rung counts its seconds: 12 5 s bars to a minute, either way", () => {
  expect(rungRatio([], 0, -1, "5s", "1m")).toBe(12);
  expect(rungRatio([], 0, -1, "1m", "5s")).toBe(12);
});
