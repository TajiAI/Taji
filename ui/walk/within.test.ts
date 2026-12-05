import { describe, expect, test } from "bun:test";
import { fetched, within } from "./within";

describe("within", () => {
  test("gives the answer when it comes in time", async () => {
    expect(await within(Promise.resolve("quit"), 1000, "w10 Quit")).toBe("quit");
  });

  test("a wait that never ends fails by name at its deadline", async () => {
    const began = Date.now();
    await expect(within(new Promise(() => {}), 100, "w10 Quit closes the window")).rejects.toThrow("w10 Quit closes the window did not answer within 100 ms");
    expect(Date.now() - began).toBeLessThan(500);
  });

  test("a rejection stays its own", async () => {
    await expect(within(Promise.reject(new Error("no page")), 1000, "w1")).rejects.toThrow("no page");
  });
});

describe("fetched", () => {
  test("a server that never answers fails by name at the deadline", async () => {
    const hung = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Promise<Response>(() => {}) });
    try {
      await expect(fetched("w9 ui/clients", `http://127.0.0.1:${hung.port}/`, {}, 100)).rejects.toThrow("w9 ui/clients did not answer within 100 ms");
    } finally {
      await hung.stop(true);
    }
  });
});
