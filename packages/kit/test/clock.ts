import { beforeEach, jest, setSystemTime } from "bun:test";

// No test runs on the real clock: each starts at noon in New York on a Wednesday every market trades, unless its file set a
// moment of its own. `Date` and `performance.now()` then stand still until a test moves them.
const NOON = new Date("2026-12-16T17:00:00Z");
const running = performance.now.bind(performance);
const pin = () => {
  if (Math.abs(Date.now() - (performance.timeOrigin + running())) < 3_600_000) setSystemTime(NOON);
};
performance.now = () => 1_000;

pin();
beforeEach(pin);

/** The longest delay a timer takes, 24 days. */
const NEVER = 2 ** 31 - 1;

/** Holds every delayed timer and `AbortSignal.timeout` set from here on, as `Date` is held: on a slow machine one would
 * fire between a test's steps. A zero-delay turn runs as it comes; a test of what a timer does drives it with
 * `jest.useFakeTimers()`, which takes the place of these. */
export function holdTimers(): void {
  const delay = (ms?: number) => (ms! > 0 ? NEVER : ms);
  const { setTimeout: once, setInterval: every } = globalThis;
  globalThis.setTimeout = ((fn: () => void, ms?: number, ...args: unknown[]) => once(fn, delay(ms), ...args)) as typeof setTimeout;
  globalThis.setInterval = ((fn: () => void, ms?: number, ...args: unknown[]) => every(fn, delay(ms), ...args)) as typeof setInterval;
  // On the global timer, whichever clock is on: happy-dom's keeps the real one it loaded with.
  AbortSignal.timeout = (ms) => {
    const budget = new AbortController();
    setTimeout(() => budget.abort(new DOMException("The operation timed out.", "TimeoutError")), ms);
    return budget.signal;
  };
}

/** `jest.useFakeTimers()` at `now`, the held moment unless given, with animation frames left real: the streams' wakes run on one
 * (`packages/plugin/state/frame.ts`), and one a test never advances to holds every later wake. */
export function fakeTimers(now = Date.now()): void {
  jest.useFakeTimers({ now, doNotFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
}
