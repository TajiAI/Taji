import { describe, expect, jest, test } from "bun:test";
import { until } from "./until";

/** What `ask` gives on a fake clock moved 10 ms a turn, and how long that took. */
async function timed(ask: () => Promise<string | null>) {
  jest.useFakeTimers();
  try {
    let [answered, took] = [false, 0];
    const given = ask().finally(() => void (answered = true));
    for (; !answered; took += 10) {
      jest.advanceTimersByTime(10);
      await new Promise((turn) => setImmediate(turn));
    }
    return { given: await given, took };
  } finally {
    jest.useRealTimers();
  }
}

describe("until", () => {
  test("gives the first answer that is not null", async () => {
    let tries = 0;
    expect(await until(async () => (++tries === 3 ? "three" : null), 60_000, 10)).toBe("three");
    expect(tries).toBe(3);
  });

  test("null once the time is up", async () => {
    expect(await timed(() => until(async () => null, 200, 10))).toEqual({ given: null, took: 200 });
  });

  test("one slow try does not overrun the time", async () => {
    // A locator matching nothing waits out Playwright's 30 s; here, a try that never answers: awaiting it would hang.
    expect(await timed(() => until(() => new Promise<string>(() => {}), 200, 10))).toEqual({ given: null, took: 200 });
  });

  test("a try that throws throws", async () => {
    await expect(until(async () => Promise.reject(new Error("no page")), 200, 10)).rejects.toThrow("no page");
  });
});
