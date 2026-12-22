import { beforeEach, setSystemTime } from "bun:test";

// No test runs on the real clock: each starts at noon in New York on a Wednesday every market trades, unless its file set a
// moment of its own. `Date` then stands still until a test moves it, so time a wait with `performance.now()`.
const NOON = new Date("2026-12-16T17:00:00Z");
const pin = () => {
  if (Math.abs(Date.now() - (performance.timeOrigin + performance.now())) < 3_600_000) setSystemTime(NOON);
};

pin();
beforeEach(pin);
