import { describe, expect, test } from "bun:test";
import { until } from "./until";

const nap = (ms: number) => new Promise((wake) => setTimeout(wake, ms));

describe("until", () => {
  test("gives the first answer that is not null", async () => {
    let tries = 0;
    expect(await until(async () => (++tries === 3 ? "three" : null), 2000, 10)).toBe("three");
    expect(tries).toBe(3);
  });

  test("null once the time is up", async () => {
    const began = Date.now();
    expect(await until(async () => null, 200, 10)).toBeNull();
    expect(Date.now() - began).toBeLessThan(400);
  });

  test("one slow try does not overrun the time", async () => {
    // A locator matching nothing waits out Playwright's 30 s; here, 3 s against a 200 ms poll.
    const began = Date.now();
    expect(await until(async () => (await nap(3000), "late"), 200, 10)).toBeNull();
    expect(Date.now() - began).toBeLessThan(600);
  });

  test("a try that throws throws", async () => {
    await expect(until(async () => Promise.reject(new Error("no page")), 200, 10)).rejects.toThrow("no page");
  });
});
