import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

test("the token is asked for at once, the settings under it next, and the address keeps the door Shell reads", async () => {
  const page = { search: "?n=nonce&view=connections", hostname: "127.0.0.1" };
  const asked: [string, unknown][] = [];
  const real = { fetch: globalThis.fetch, location: globalThis.location };
  Object.assign(globalThis, {
    location: page,
    fetch: async (url: string, init: RequestInit) => {
      asked.push([url, init.headers]);
      return Response.json(url === "/app/token" ? { token: "tok" } : { "taji.welcomed": true });
    },
  });
  try {
    const { enter } = await import("./enter");
    const entered = enter();
    expect(asked).toEqual([["/app/token", { "x-taji-nonce": "nonce" }]]);
    expect(await entered).toBe(true);
    expect(asked.slice(1)).toEqual([["/read/ui/settings", { "x-taji-token": "tok" }]]);
    expect((await import("@taji/plugin")).setting("taji.welcomed", false)).toBe(true);
    expect(page.search).toBe("?n=nonce&view=connections");
    page.search = "";
    expect(await enter()).toBe(false);
    expect(asked).toHaveLength(2);
  } finally {
    Object.assign(globalThis, real);
  }
});

test("the page enters beside the app's import, not after it, and nothing static stands before the token", () => {
  const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
  const main = read("./main.tsx");
  expect(main.indexOf("enter();")).toBeGreaterThan(-1);
  expect(main.indexOf("enter();")).toBeLessThan(main.indexOf('import("./app")'));
  expect(read("./enter.ts")).not.toMatch(/^import /m);
});
