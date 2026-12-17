import { afterEach, expect, jest, test } from "bun:test";

import { until, turn } from "@taji/kit/test/until";
import { reopen } from "./reopen.fake";

afterEach(() => void jest.useRealTimers());

// The page's globals, as much of them as `boot()` touches.
const page = { pathname: "/app/", search: "?n=", hash: "" };
Object.assign(globalThis, {
  location: page,
  history: {
    replaceState: (_s: unknown, _t: string, url: string) => Object.assign(page, { pathname: url, search: "", hash: "" }),
  },
});
const { agentFrames, askPasskey, boot, framesAt, holdFrames, holdToken, LOOPBACK, onPhone, pluginUrl, read, Refused, verb, verbWithin } = await import("./wire");

test("boot answers false with no nonce and drops the query", async () => {
  expect(await boot()).toBe(false);
  expect(page.pathname + page.search + page.hash).toBe("/app/");
});

test("onPhone is false with no location and on each loopback host, true on another", () => {
  const held = globalThis.location;
  try {
    Object.assign(globalThis, { location: undefined });
    expect(onPhone()).toBe(false);
    Object.assign(globalThis, { location: page });
    expect(onPhone()).toBe(false);
    for (const hostname of LOOPBACK) {
      Object.assign(page, { hostname });
      expect(onPhone()).toBe(false);
    }
    Object.assign(page, { hostname: "taji.example.ts.net" });
    expect(onPhone()).toBe(true);
    expect(onPhone({ hostname: "localhost" })).toBe(false);
    expect(onPhone({ hostname: "taji.example.ts.net" })).toBe(true);
  } finally {
    Object.assign(globalThis, { location: held });
    delete (page as { hostname?: string }).hostname;
  }
});

const KEY = "0123456789abcdef".repeat(4);
test("pluginUrl is the path alone in the window; under a phone's frame key, the key first, then the query", () => {
  expect(pluginUrl("/plugin/outsider/frame")).toBe("/plugin/outsider/frame");
  expect(pluginUrl("/plugin/outsider/frame", {})).toBe("/plugin/outsider/frame");
  expect(pluginUrl("/plugin/outsider/frame", { gl: "1" })).toBe("/plugin/outsider/frame?gl=1");
  holdFrames(KEY);
  try {
    expect(pluginUrl("/plugin/outsider/mark")).toBe(`/plugin/outsider/mark?key=${KEY}`);
    expect(pluginUrl("/plugin/outsider/frame", { gl: "1" })).toBe(`/plugin/outsider/frame?key=${KEY}&gl=1`);
  } finally {
    holdFrames("");
  }
});

test("framesAt puts a plugin's frame on its own host in the window, `_` and `-` escaped as CSP hosts need, and leaves it on the phone's page", () => {
  const window = { protocol: "http:", hostname: "127.0.0.1", port: "7790" };
  expect(framesAt("/plugin/outsider/frame?gl=1", window)).toBe("http://outsider.localhost:7790/plugin/outsider/frame?gl=1");
  expect(framesAt("/plugin/gate_loop/layer/band", { ...window, hostname: "localhost" })).toBe("http://gate-0loop.localhost:7790/plugin/gate_loop/layer/band");
  expect(framesAt("/plugin/taji-orderflow/frame", window)).toBe("http://taji-1orderflow.localhost:7790/plugin/taji-orderflow/frame");
  expect(framesAt(`/plugin/outsider/frame?key=${KEY}`, { protocol: "https:", hostname: "taji.example.ts.net", port: "" })).toBe(`/plugin/outsider/frame?key=${KEY}`);
  expect(framesAt("/plugin/outsider/frame", undefined)).toBe("/plugin/outsider/frame");
});

const STEP_UP = { error: "passkey", reason: "Face ID again to do this" };
/** Each verb posted with its token; `answers` by path, each a queue whose last answer repeats. */
function kernel(answers: Record<string, { status: number; body: unknown }[]>) {
  const posted: { path: string; token: string | null; body: unknown }[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input).slice("/verb/".length);
    posted.push({ path, token: new Headers(init?.headers).get("x-taji-token"), body: init?.body ? JSON.parse(String(init.body)) : null });
    const queue = answers[path]!;
    const answer = queue.length > 1 ? queue.shift()! : queue[0]!;
    return Response.json(answer.body, { status: answer.status });
  }) as typeof fetch;
  return posted;
}

test("a 401 passkey with no asker is the answer, asked of nobody", async () => {
  const posted = kernel({ "approvals/a/approve": [{ status: 401, body: STEP_UP }] });
  expect(await verb("approvals/a/approve", {})).toEqual({ status: 401, body: STEP_UP });
  expect(posted).toHaveLength(1);
});

test("the asker's yes sends the verb once more under the token it held; its no answers the 401", async () => {
  holdToken("old");
  let asked = 0;
  let yes = true;
  askPasskey(async () => {
    asked++;
    if (yes) holdToken("new");
    return yes;
  });
  let posted = kernel({ "approvals/a/approve": [{ status: 401, body: STEP_UP }, { status: 200, body: { ok: true } }] });
  expect(await verb("approvals/a/approve", {})).toEqual({ status: 200, body: { ok: true } });
  expect(posted).toEqual([
    { path: "approvals/a/approve", token: "old", body: {} },
    { path: "approvals/a/approve", token: "new", body: {} },
  ]);
  expect(asked).toBe(1);

  yes = false;
  posted = kernel({ "approvals/a/approve": [{ status: 401, body: STEP_UP }] });
  expect(await verb("approvals/a/approve", {})).toEqual({ status: 401, body: STEP_UP });
  expect(posted).toHaveLength(1);
  expect(asked).toBe(2);
});

test("two verbs refused together share one ask, and both are sent again", async () => {
  let asked = 0;
  let answer: (yes: boolean) => void = () => {};
  askPasskey(() => {
    asked++;
    return new Promise((settle) => (answer = settle));
  });
  const ok = { status: 200, body: {} };
  const posted = kernel({ a: [{ status: 401, body: STEP_UP }, ok], b: [{ status: 401, body: STEP_UP }, ok] });
  const both = Promise.all([verb("a", {}), verb("b", {})]);
  while (posted.length < 2) await Bun.sleep(1);
  await Bun.sleep(1);
  answer(true);
  expect(await both).toEqual([ok, ok]);
  expect(asked).toBe(1);
  expect(posted.map(({ path }) => path).sort()).toEqual(["a", "a", "b", "b"]);
});

test("a verb refused again after the step-up is answered, never asked twice", async () => {
  let asked = 0;
  askPasskey(async () => ++asked > 0);
  const posted = kernel({ a: [{ status: 401, body: STEP_UP }] });
  expect(await verb("a", {})).toEqual({ status: 401, body: STEP_UP });
  expect(asked).toBe(1);
  expect(posted).toHaveLength(2);
});

test("the ask is never under the answer budget: Face ID after the budget is resent and answered", async () => {
  holdToken("old");
  const ok = { status: 200, body: { ok: true } };
  const posted = kernel({ a: [{ status: 401, body: STEP_UP }, ok] });
  // The first post answers in microtasks, before its budget's timer can fire; the ask then outlasts that budget.
  const inner = globalThis.fetch;
  let budget: AbortSignal | undefined;
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => ((budget ??= init?.signal ?? undefined), inner(input, init))) as typeof fetch;
  askPasskey(async () => {
    if (!budget!.aborted) await new Promise((lapsed) => budget!.addEventListener("abort", lapsed, { once: true }));
    // Latency of the fake Face ID, past the lapse; no assertion rests on its length.
    await Bun.sleep(10);
    holdToken("new");
    return true;
  });
  expect(await verbWithin("a", {}, 50)).toEqual(ok);
  expect(posted.map(({ token }) => token)).toEqual(["old", "new"]);
});

test("a body built per post: the resend after a slow Face ID carries a fresh deadline", async () => {
  holdToken("old");
  askPasskey(async () => {
    holdToken("new");
    return true;
  });
  const ok = { status: 200, body: { ok: true } };
  const posted = kernel({ a: [{ status: 401, body: STEP_UP }, ok] });
  let built = 0;
  expect(await verbWithin("a", () => ({ at: ++built }), 1000)).toEqual(ok);
  expect(posted.map(({ body }) => body)).toEqual([{ at: 1 }, { at: 2 }]);
});

test("a step-up another verb finished meanwhile is resent without asking", async () => {
  holdToken("old");
  let asked = 0;
  askPasskey(async () => ++asked > 0);
  const ok = { status: 200, body: { ok: true } };
  const posted = kernel({ a: [{ status: 401, body: STEP_UP }, ok] });
  const inner = globalThis.fetch;
  globalThis.fetch = (async (...args: Parameters<typeof fetch>) => {
    const answer = await inner(...args);
    holdToken("fresh");
    return answer;
  }) as typeof fetch;
  expect(await verbWithin("a", {}, 1000)).toEqual(ok);
  expect(asked).toBe(0);
  expect(posted.map(({ token }) => token)).toEqual(["old", "fresh"]);
});

test("a post the kernel does not answer within the budget answers no answer", async () => {
  askPasskey(async () => true);
  globalThis.fetch = ((_input: RequestInfo | URL, init?: RequestInit) =>
    new Promise((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason)))) as typeof fetch;
  expect(await verbWithin("a", {}, 20)).toEqual({ status: 0, body: { error: "no_answer", reason: "Taji did not answer" } });
});

test("a signal aborted while the ask is open answers no answer", async () => {
  let open = false;
  askPasskey(() => ((open = true), new Promise(() => {})));
  kernel({ a: [{ status: 401, body: STEP_UP }] });
  const abort = new AbortController();
  const answered = verb("a", {}, abort.signal);
  await until(() => open);
  abort.abort();
  expect(await answered).toEqual({ status: 0, body: { error: "no_answer", reason: "Taji did not answer" } });
});

test("a 401 token refusing a token a step-up has since replaced is sent again under the new, never signed out; the held token's is", async () => {
  const replaced: string[] = [];
  Object.assign(page, { hostname: "taji.example.ts.net", replace: (to: string) => replaced.push(to) });
  const REVOKED = { error: "token", reason: "the token is not this phone's" };
  try {
    holdToken("old");
    const carried: (string | null)[] = [];
    // The step-up's answer lands while the read that carried the old token is in flight.
    globalThis.fetch = (async (_input: RequestInfo | URL, init?: RequestInit) => {
      const held = new Headers(init?.headers).get("x-taji-token");
      carried.push(held);
      if (held !== "old") return Response.json([]);
      holdToken("new");
      return Response.json(REVOKED, { status: 401 });
    }) as typeof fetch;
    expect(await read("desks")).toEqual([]);
    expect(carried).toEqual(["old", "new"]);
    holdToken("old");
    expect(await verb("a", {})).toEqual({ status: 200, body: [] });
    expect(carried).toEqual(["old", "new", "old", "new"]);
    expect(replaced).toEqual([]);

    globalThis.fetch = (async (_input: RequestInfo | URL) => Response.json(REVOKED, { status: 401 })) as typeof fetch;
    await expect(read("desks")).rejects.toBeInstanceOf(Refused);
    expect(replaced).toEqual(["/app/"]);
  } finally {
    delete (page as { hostname?: string }).hostname;
    delete (page as { replace?: unknown }).replace;
  }
});

// `/ws/agent` is one socket opened at the first chat and kept, so these four tests run on it in order.
class FakeSocket {
  binaryType = "blob";
  sent: { type: string; id?: string; agent?: string }[] = [];
  seq = -1;
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: ArrayBuffer }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;
  constructor(readonly url: string) {
    sockets.push(this);
    queueMicrotask(() => this.onopen?.());
  }
  send(text: string) {
    this.sent.push(JSON.parse(text));
  }
  close(code = 1000) {
    this.onclose?.({ code });
  }
  say(header: object) {
    const json = new TextEncoder().encode(JSON.stringify({ ...header, seq: ++this.seq }));
    const out = new Uint8Array(4 + json.length);
    new DataView(out.buffer).setUint32(0, json.length, true);
    out.set(json, 4);
    this.onmessage?.({ data: out.buffer });
  }
}
const sockets: FakeSocket[] = [];
Object.assign(globalThis, { WebSocket: FakeSocket });
const subscribed = (ws: FakeSocket) => ws.sent.filter(({ type }) => type === "subscribe").map(({ id, agent }) => ({ id: id!, agent: agent! }));

const alpha: string[] = [];
const beta: string[] = [];
const abortAlpha = new AbortController();
const abortBeta = new AbortController();
const log = (into: string[]) => (event: string) => void into.push(event);
let ids: { alpha: string; beta: string };

test("two chats opened before the hello each subscribe after it, framed open", async () => {
  agentFrames("a", log(alpha), abortAlpha.signal);
  agentFrames("b", log(beta), abortBeta.signal);
  await turn();
  const ws = sockets[0]!;
  expect(ws.url).toEndWith("/ws/agent");
  expect(ws.sent.map(({ type }) => type)).toEqual(["auth"]);
  ws.say({ type: "hello" });
  const [one, two] = subscribed(ws);
  expect([one!.agent, two!.agent]).toEqual(["a", "b"]);
  ids = { alpha: one!.id, beta: two!.id };
  expect(ids.alpha).not.toBe(ids.beta);
  expect([alpha, beta]).toEqual([["open"], ["open"]]);
  ws.say({ type: "agent", id: ids.alpha, event: "text", data: 1 });
  ws.say({ type: "agent", id: ids.beta, event: "text", data: 2 });
  expect([alpha, beta]).toEqual([["open", "text"], ["open", "text"]]);
});

test("a close and reopen subscribes both chats again under their ids, each held until its replay begins", async () => {
  jest.useFakeTimers();
  sockets[0]!.close(1006);
  await reopen();
  expect(sockets).toHaveLength(2);
  const ws = sockets[1]!;
  expect(subscribed(ws)).toEqual([]);
  ws.say({ type: "hello" });
  expect(subscribed(ws)).toEqual([
    { id: ids.alpha, agent: "a" },
    { id: ids.beta, agent: "b" },
  ]);
  expect([alpha, beta]).toEqual([["open", "text"], ["open", "text"]]);
  ws.say({ type: "agent", id: ids.beta, event: "text", data: 1 });
  expect([alpha, beta]).toEqual([["open", "text"], ["open", "text", "open", "text"]]);
  ws.say({ type: "agent", id: ids.alpha, event: "text", data: 1 });
  ws.say({ type: "agent", id: ids.alpha, event: "text", data: 2 });
  expect(alpha).toEqual(["open", "text", "open", "text", "text"]);
});

test("a 404 for a chat frames error then closed, and the chat hears nothing more", () => {
  const ws = sockets[1]!;
  const events: [string, unknown][] = [];
  agentFrames("gone", (event, data) => events.push([event, data]), new AbortController().signal);
  const gone = subscribed(ws).at(-1)!.id;
  events.length = 0;
  ws.say({ type: "error", id: gone, status: 404 });
  expect(events).toEqual([["error", { error: "This chat has ended. Start a new one." }], ["closed", {}]]);
  ws.say({ type: "agent", id: gone, event: "text", data: 3 });
  expect(events).toHaveLength(2);
});

test("an abort unsubscribes the chat once, and no frame reaches it after", () => {
  const ws = sockets[1]!;
  abortAlpha.abort();
  abortAlpha.abort();
  expect(ws.sent.filter(({ type }) => type === "unsubscribe")).toEqual([{ type: "unsubscribe", id: ids.alpha }]);
  alpha.length = 0;
  ws.say({ type: "agent", id: ids.alpha, event: "text", data: 4 });
  expect(alpha).toEqual([]);
  ws.say({ type: "agent", id: ids.beta, event: "text", data: 5 });
  expect(beta.at(-1)).toBe("text");
  abortBeta.abort();
});

const NO_ANSWER = { status: 0, body: { error: "no_answer", reason: "Taji did not answer" } };
const dropped = (() => Promise.reject(new TypeError("fetch failed"))) as unknown as typeof fetch;

test("a verb whose request the network drops answers no answer, with or without a budget", async () => {
  globalThis.fetch = dropped;
  expect(await verb("a", {})).toEqual(NO_ANSWER);
  expect(await verbWithin("a", {}, 1000)).toEqual(NO_ANSWER);
});

test("a read the kernel never answers is refused no answer at its budget; a caller's abort stays an abort", async () => {
  globalThis.fetch = ((_input: RequestInfo | URL, init?: RequestInit) =>
    new Promise((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason)))) as typeof fetch;
  const lapsed = await read("desks", undefined, 20).catch((error) => error);
  expect(lapsed).toBeInstanceOf(Refused);
  expect(lapsed).toMatchObject({ status: 0, body: NO_ANSWER.body });
  const abort = new AbortController();
  const gone = read("desks", abort.signal, 1000).catch((error) => error);
  abort.abort();
  expect(await gone).not.toBeInstanceOf(Refused);
});
