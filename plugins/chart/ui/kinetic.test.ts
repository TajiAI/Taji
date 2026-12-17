import { expect, test } from "bun:test";
import { glider, keptOnReread, KINETIC, releaseSpeed, sampled, type Sample } from "./kinetic";

/** A drag's samples, oldest first in the call, as `sampled` keeps them (newest first), one report a move. */
const up = (timeStamp: number) => ({ type: "pointerup", timeStamp });
const drag = (moves: [number, number][]) => moves.reduce<Sample[]>((held, [t, x]) => sampled(held, { timeStamp: t, clientX: x }), []);

test("samples are kept back to the first one span older than the newest", () => {
  expect(drag([[0, 0], [40, 10], [60, 20], [100, 21]]).map((one) => one.t)).toEqual([100, 60, 40]);
  expect(drag([[0, 0], [10, 10]]).map((one) => one.t)).toEqual([10, 0]);
});

test("a move's coalesced reports are sampled each at its own time, not the handler's", () => {
  const reports = [
    { timeStamp: 8, clientX: 10 },
    { timeStamp: 16, clientX: 20 },
  ];
  const held = sampled([{ t: 0, x: 0 }], { timeStamp: 16, clientX: 20, getCoalescedEvents: () => reports });
  expect(held).toEqual([{ t: 16, x: 20 }, { t: 8, x: 10 }, { t: 0, x: 0 }]);
  // A browser that coalesces nothing hands back none: the event is its own report.
  expect(sampled([], { timeStamp: 5, clientX: 7, getCoalescedEvents: () => [] })).toEqual([{ t: 5, x: 7 }]);
});

test("the release speed is the hand's over its last samples, not the mean since the throw began", () => {
  // 20 px every 16 ms to t 160: the reference is the first sample 50 ms behind the newest, t 96 at 120 px.
  const steady = drag(Array.from({ length: 11 }, (_, k) => [16 * k, 20 * k] as [number, number]));
  expect(releaseSpeed(steady, up(165))).toBeCloseTo(80 / 64, 9);
  // Fast, then slowing over the last 50 ms: the glide is the slow end's.
  const slowing = drag([[0, 0], [16, 80], [32, 160], [48, 180], [64, 190], [80, 200], [96, 210]]);
  // The reference is t 32 at 160 px: 50 px in 64 ms, against the 2.2 px a ms the drag averaged.
  expect(releaseSpeed(slowing, up(100))).toBeCloseTo(50 / 64, 9);
  // Leftward is negative: the bars move left.
  expect(releaseSpeed(drag([[0, 300], [10, 280], [20, 260]]), up(25))).toBeCloseTo(-2, 9);
});

test("a pause before letting go stops the glide; a wiggle nets out", () => {
  const samples = drag([[0, 0], [10, 40], [20, 80]]);
  expect(releaseSpeed(samples, up(20 + KINETIC.still))).toBeCloseTo(4, 9);
  expect(releaseSpeed(samples, up(20 + KINETIC.still + 1))).toBeNull();
  // Out right and back: 5 px net in 30 ms, under the floor.
  expect(releaseSpeed(drag([[0, 0], [10, 40], [20, 20], [30, 5]]), up(30))).toBeNull();
});

test("a cancelled drag (the browser took the touch) never glides", () => {
  const samples = drag([[0, 0], [10, 40], [20, 80]]);
  expect(releaseSpeed(samples, up(20))).toBeCloseTo(4, 9);
  expect(releaseSpeed(samples, { type: "pointercancel", timeStamp: 20 })).toBeNull();
});

test("no glide off one sample or a slow release", () => {
  expect(releaseSpeed(drag([[0, 0]]), up(0))).toBeNull();
  // 25 px over 100 ms: 0.25 px a ms, under the 0.3 floor.
  expect(releaseSpeed(drag([[0, 0], [100, 25]]), up(100))).toBeNull();
});

test("a fling's speed is held at 6 px a ms", () => {
  expect(releaseSpeed(drag([[0, 0], [1, 500]]), up(1))).toBe(KINETIC.maxSpeed);
  expect(releaseSpeed(drag([[0, 500], [1, 0]]), up(1))).toBe(-KINETIC.maxSpeed);
});

test("the glide decays with time constant τ, travelling speed · τ in all", () => {
  const { tau } = KINETIC;
  const at = glider(2);
  expect(at(0).moved).toBe(0);
  // Its speed at t is the curve's slope, 2·e^(−t/τ).
  expect((at(101).moved - at(99).moved) / 2).toBeCloseTo(2 * Math.exp(-100 / tau), 4);
  // Half of it in τ·ln 2 ms, 95% in 3τ.
  expect(at(tau * Math.log(2)).moved).toBeCloseTo(tau, 9);
  expect(at(3 * tau).moved / (2 * tau)).toBeCloseTo(1 - Math.exp(-3), 9);
  expect(glider(-2)(100).moved).toBeCloseTo(-at(100).moved, 9);
});

test("the glide is over once its speed falls under endSpeed, stopping short of the whole", () => {
  const { tau, endSpeed } = KINETIC;
  const at = glider(2);
  const end = tau * Math.log(2 / endSpeed);
  expect(at(end - 5).done).toBe(false);
  expect(at(end + 5).done).toBe(true);
  expect(2 * tau - at(end).moved).toBeCloseTo(endSpeed * tau, 9);
});

test("a reread mid-glide keeps where it stopped only on the same series: another symbol or brick style keeps and commits nothing", () => {
  expect(keptOnReread(false, false)).toBe(true);
  expect(keptOnReread(true, false)).toBe(false);
  expect(keptOnReread(false, true)).toBe(false);
  expect(keptOnReread(true, true)).toBe(false);
});
