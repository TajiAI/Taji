import { afterEach, expect, jest, test } from "bun:test";
import { turn } from "@taji/kit/test/until";

import { reopen } from "./reopen.fake";

afterEach(() => void jest.useRealTimers());

class Fake {
  binaryType = "blob";
  onopen: (() => void) | null = null;
  onmessage: unknown = null;
  onclose: ((event: { code: number }) => void) | null = null;
  constructor() {
    opened.push(this);
    queueMicrotask(() => this.onopen?.());
  }
  send() {}
  close(code = 1000) {
    this.onclose?.({ code });
  }
}
const opened: Fake[] = [];
const replaced: string[] = [];
const page = { host: "", hostname: "", replace: (to: string) => void replaced.push(to) };
Object.assign(globalThis, { WebSocket: Fake, location: page });
const { connect } = await import("./store");
const { read, verb } = await import("./wire");

const at = (hostname: string) => Object.assign(page, { hostname, host: hostname });

test("a socket closed 4401 returns a phone to /app/, and the window's loopback page stays", async () => {
  at("taji.tail-test.ts.net");
  connect();
  await turn();
  jest.useFakeTimers();
  opened[0]!.close(1006);
  await reopen();
  expect(replaced).toEqual([]);
  opened[1]!.close(4401);
  expect(replaced).toEqual(["/app/"]);

  replaced.length = 0;
  for (const host of ["localhost", "127.0.0.1", "[::1]"]) {
    at(host);
    connect();
    await turn();
    opened.at(-1)!.close(4401);
  }
  expect(replaced).toEqual([]);
});

test("a 401 token answer returns a phone to /app/; another 401, a 404 or the window's host does not", async () => {
  const real = globalThis.fetch;
  let answer: Response = Response.json({ error: "token" }, { status: 401 });
  globalThis.fetch = (async () => answer.clone()) as unknown as typeof fetch;
  try {
    at("taji.tail-test.ts.net");
    await expect(read("desks")).rejects.toMatchObject({ status: 401 });
    expect(replaced).toEqual(["/app/"]);
    replaced.length = 0;
    expect((await verb("ui/quit", {})).status).toBe(401);
    expect(replaced).toEqual(["/app/"]);

    replaced.length = 0;
    answer = Response.json({ error: "unauthorized" }, { status: 401 });
    await expect(read("desks")).rejects.toMatchObject({ status: 401 });
    answer = Response.json({ error: "token" }, { status: 404 });
    await verb("ui/quit", {});
    at("localhost");
    answer = Response.json({ error: "token" }, { status: 401 });
    await verb("ui/quit", {});
    expect(replaced).toEqual([]);
  } finally {
    globalThis.fetch = real;
  }
});
