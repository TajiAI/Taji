import { beforeEach, setSystemTime } from "bun:test";

// No test runs on the real clock: each starts at noon in New York on a Wednesday every market trades, unless its file set a
// moment of its own. `Date` and `performance.now()` then stand still until a test moves them.
const NOON = new Date("2026-12-16T17:00:00Z");
const running = performance.now.bind(performance);
const pin = () => {
  if (Math.abs(Date.now() - (performance.timeOrigin + running())) < 3_600_000) setSystemTime(NOON);
};
/** Whether `jest.useFakeTimers()` is on: bun marks `setTimeout` with a `clock`, and drives `performance.now()` itself. */
const faked = () => "clock" in globalThis.setTimeout;
performance.now = () => (faked() ? running() : 1_000);

pin();
beforeEach(pin);

/** The longest delay a timer takes, 24 days. */
const NEVER = 2 ** 31 - 1;

/** Holds every delayed timer and `AbortSignal.timeout` set from here on, as `Date` is held: on a slow machine one would
 * fire between a test's steps. A zero-delay turn runs as it comes; a test of what a timer does drives it with
 * `jest.useFakeTimers()`. */
export function holdTimers(): void {
  const delay = (ms?: number) => (ms! > 0 && !faked() ? NEVER : ms);
  const { setTimeout: once, setInterval: every } = globalThis;
  const expiring = AbortSignal.timeout.bind(AbortSignal);
  globalThis.setTimeout = ((fn: () => void, ms?: number, ...args: unknown[]) => once(fn, delay(ms), ...args)) as typeof setTimeout;
  globalThis.setInterval = ((fn: () => void, ms?: number, ...args: unknown[]) => every(fn, delay(ms), ...args)) as typeof setInterval;
  AbortSignal.timeout = (ms) => expiring(delay(ms)!);
}
