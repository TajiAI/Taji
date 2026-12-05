import { jest } from "bun:test";

/** Runs the retry a `jest.useFakeTimers()` caught at `onclose` (a first delay is at most 1 s), then real timers again, so the reopen has settled. */
export const reopen = async () => {
  jest.advanceTimersByTime(1_000);
  jest.useRealTimers();
  await new Promise((wake) => setTimeout(wake, 0));
};
