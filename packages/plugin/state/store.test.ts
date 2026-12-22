import { afterAll, afterEach, beforeAll, expect, jest, setSystemTime, test } from "bun:test";
import { onlineManager, QueryClient, QueryClientProvider, QueryObserver, type QueryFunction } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { settled } from "../../../ui/src/link/forms";
import type { LinkNode } from "./account";
import { connect, FIGURES_STALE_MS, heard, invalidate, lastHeard, lastSeq, networkMode, onFrame, queryClient, rereadAll, rereadWhere, useConnection, useLastHeard, useNode, useNodes, whenSeen } from "./store";
import { reopen } from "./reopen.fake";
import { quiet, until } from "@taji/kit/test/until";
import { read } from "./wire";

// A kernel behind `fetch`: each read answers what `served` held when it was asked, after `hold` (if set) lets it go.
let served: Record<string, unknown> = {};
let hold: Promise<void> | null = null;
const reads: string[] = [];
const signals: (AbortSignal | undefined)[] = [];
const real = globalThis.fetch;
const fake = (async (input: RequestInfo | URL, init?: RequestInit) => {
  const path = String(input).replace(/^\/read\//, "");
  reads.push(path);
  signals.push(init?.signal ?? undefined);
  const answer = served[path];
  if (hold) await hold;
  return Response.json(answer ?? null);
}) as typeof fetch;
beforeAll(() => void (globalThis.fetch = fake));
afterAll(() => void (globalThis.fetch = real));
afterEach(() => {
  jest.useRealTimers();
  queryClient.clear();
  served = {};
  hold = null;
  reads.length = 0;
  signals.length = 0;
});

/** A read held open until the returned function lets it go. */
function held(): () => void {
  let go = () => {};
  const mine = new Promise<void>((resolve) => (go = resolve));
  hold = mine;
  return () => {
    if (hold === mine) hold = null;
    go();
  };
}

/** An active read of `path` on THE page's cache, as a mounted `useNode` holds it, and every value it saw. */
function watched(path: string): { seen: unknown[]; stop: () => void } {
  const seen: unknown[] = [];
  const observer = new QueryObserver(queryClient, { queryKey: ["read", path], queryFn: ({ signal }) => read(path, signal) });
  const stop = observer.subscribe((result) => {
    if (result.data !== undefined && seen.at(-1) !== result.data) seen.push(result.data);
  });
  return { seen, stop };
}

/** Until nothing moves for three turns: what the chains need is a count of turns, never of milliseconds. */
const tick = () => quiet(() => `${reads.length} ${queryClient.isFetching()} ${JSON.stringify(queryClient.getQueryCache().getAll().map((one) => [one.queryKey, one.state.data]))}`);

test("useNode's and useNodes' reads abort on the wire when TanStack's AbortSignal does", async () => {
  const client = new QueryClient();
  const One = () => (useNode("ui"), null);
  const Many = () => (useNodes(["desks"]), null);
  renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(One), createElement(Many)));
  for (const path of ["ui", "desks"]) {
    const query = client.getQueryCache().find({ queryKey: ["read", path] })!;
    const abort = new AbortController();
    const fn = query.options.queryFn as QueryFunction;
    await fn({ client, signal: abort.signal, queryKey: ["read", path], meta: undefined });
    expect(signals.at(-1)!.aborted).toBe(false);
    abort.abort();
    expect(signals.at(-1)!.aborted).toBe(true);
  }
});

test("a frame heard mid-read lets the held read land, then rereads once, and the newer value wins", async () => {
  served.link = { n: 1 };
  const go = held();
  const { seen, stop } = watched("link");
  await tick();
  served.link = { n: 2 };
  heard("changed", { path: "link" });
  await tick();
  // Nothing is cancelled and nothing new is asked while the read is out.
  expect(reads).toEqual(["link"]);
  go();
  await tick();
  expect(reads).toEqual(["link", "link"]);
  expect(seen).toEqual([{ n: 1 }, { n: 2 }]);
  stop();
});

test("a frame heard during a reread of a node already shown does not cancel it: it lands, then one more", async () => {
  served.link = { n: 1 };
  const { seen, stop } = watched("link");
  await tick();
  served.link = { n: 2 };
  const go = held();
  heard("changed", { path: "link" });
  await tick();
  served.link = { n: 3 };
  heard("changed", { path: "link" });
  await tick();
  expect(reads).toEqual(["link", "link"]);
  go();
  await tick();
  expect(reads).toEqual(["link", "link", "link"]);
  expect(seen).toEqual([{ n: 1 }, { n: 2 }, { n: 3 }]);
  stop();
});

test("two frames mid-read reread once, never twice", async () => {
  served.link = { n: 1 };
  const go = held();
  const { seen, stop } = watched("link");
  await tick();
  served.link = { n: 2 };
  heard("changed", { path: "link" });
  heard("changed", { path: "link/venue/link" });
  await tick();
  go();
  await tick();
  expect(reads).toEqual(["link", "link"]);
  expect(seen.at(-1)).toEqual({ n: 2 });
  stop();
});

test("a frame heard during the chained reread asks once more after it, so its answer cannot predate the frame", async () => {
  served.link = { n: 1 };
  let go = held();
  const { seen, stop } = watched("link");
  await tick();
  heard("changed", { path: "link" });
  const again = held();
  go();
  await tick();
  expect(reads).toEqual(["link", "link"]);
  served.link = { n: 3 };
  heard("changed", { path: "link" });
  heard("changed", { path: "link" });
  go = again;
  go();
  await tick();
  expect(reads).toEqual(["link", "link", "link"]);
  expect(seen.at(-1)).toEqual({ n: 3 });
  stop();
});

test("a frame with nothing in flight rereads once", async () => {
  served.link = { n: 1 };
  const { seen, stop } = watched("link");
  await tick();
  served.link = { n: 2 };
  heard("changed", { path: "link" });
  await tick();
  expect(reads).toEqual(["link", "link"]);
  expect(seen).toEqual([{ n: 1 }, { n: 2 }]);
  stop();
});

test("lagged mid-read lets the held read land, then rereads once", async () => {
  served.ui = { stage: "paper" };
  const go = held();
  const { seen, stop } = watched("ui");
  await tick();
  served.ui = { stage: "live" };
  heard("lagged", {});
  await tick();
  expect(reads).toEqual(["ui"]);
  go();
  await tick();
  expect(reads).toEqual(["ui", "ui"]);
  expect(seen.at(-1)).toEqual({ stage: "live" });
  stop();
});

test("await invalidate() resolves only once the node was read again after the call, a held read included", async () => {
  served.ui = { stage: "paper" };
  const go = held();
  const { stop } = watched("ui");
  await tick();
  served.ui = { stage: "live" };
  let done = false;
  const awaited = invalidate("ui").then(() => (done = true));
  await tick();
  expect(done).toBe(false);
  go();
  await awaited;
  expect(reads).toEqual(["ui", "ui"]);
  expect(queryClient.getQueryData(["read", "ui"])).toEqual({ stage: "live" });
  stop();
});

test("the link sheet's post settles off a link frame that lands while link is being read", async () => {
  // The Sheet has no poll: its `posting` phase reads `settled()` off whatever `link` the cache holds.
  const since = 1_790_000_000_000;
  served.link = { linking: { record: "alpaca" } };
  const go = held();
  const { stop } = watched("link");
  await tick();
  served.link = { last: { record: "alpaca", ok: true, err: null, at_utc: new Date(since + 1000).toISOString() } };
  heard("changed", { path: "link" });
  go();
  await tick();
  const link = queryClient.getQueryData<LinkNode>(["read", "link"]);
  expect(settled("alpaca", link, since)).toEqual({ ok: true, err: null });
  stop();
});

test("under frames steadier than a read, await invalidate() resolves on the first read begun after it, frames still coming", async () => {
  served.ui = { n: 0 };
  const { stop } = watched("ui");
  await tick();
  // A frame's reread is out (held) and a second frame chains behind it: the steady frames.
  const first = held();
  served.ui = { n: 1 };
  heard("changed", { path: "ui" });
  await until(() => reads.length === 2);
  served.ui = { n: 2 };
  heard("changed", { path: "ui" });
  const asked = 2;
  let landed: { n: number } | undefined;
  const awaited = invalidate("ui").then(() => (landed = queryClient.getQueryData(["read", "ui"])));
  const second = held();
  first();
  await until(() => reads.length === 3);
  // A frame during the read begun after the call: the chain goes on past the landing.
  served.ui = { n: 3 };
  heard("changed", { path: "ui" });
  expect(landed).toBeUndefined();
  second();
  await awaited;
  expect(landed!.n).toBeGreaterThanOrEqual(asked);
  await until(() => reads.length === 4);
  stop();
});

test("rereadAll lets a reread in flight land, unaborted, then rereads it once", async () => {
  served.link = { n: 1 };
  const { seen, stop } = watched("link");
  await tick();
  served.link = { n: 2 };
  const go = held();
  heard("changed", { path: "link" });
  await tick();
  served.link = { n: 3 };
  const all = rereadAll();
  await tick();
  expect(signals[1]?.aborted).toBe(false);
  expect(reads).toEqual(["link", "link"]);
  go();
  await all;
  expect(reads).toEqual(["link", "link", "link"]);
  expect(seen).toEqual([{ n: 1 }, { n: 2 }, { n: 3 }]);
  stop();
});

test("rereadWhere rereads the paths it takes and no ancestor a frame's invalidate would, a held one landing first", async () => {
  const chart = "desk/d/chart/1";
  for (const path of ["desk/d", `${chart}/drawings/values`, `${chart}/profile?from=1&to=2`]) served[path] = { n: 1 };
  const open = ["desk/d", `${chart}/drawings/values`, `${chart}/profile?from=1&to=2`].map(watched);
  await tick();
  reads.length = 0;
  const go = held();
  served[`${chart}/drawings/values`] = { n: 2 };
  void rereadWhere((path) => path === `${chart}/drawings/values`);
  await tick();
  // In flight: one read out, none chained on top of it yet.
  expect(reads).toEqual([`${chart}/drawings/values`]);
  served[`${chart}/drawings/values`] = { n: 3 };
  const done = rereadWhere((path) => path === `${chart}/drawings/values`);
  go();
  await done;
  expect(reads).toEqual([`${chart}/drawings/values`, `${chart}/drawings/values`]);
  expect(queryClient.getQueryData(["read", `${chart}/drawings/values`])).toEqual({ n: 3 });
  // A frame's invalidate of the same path climbs to `desk/d` too.
  reads.length = 0;
  await invalidate(`${chart}/drawings/values`);
  expect(reads).toContain("desk/d");
  open.forEach((one) => one.stop());
});

test("an envelope of three paths is heard and rereads each once, in its order", async () => {
  const paths = ["desk/d/layout", "desks", "trading/a/orders"];
  for (const path of paths) served[path] = { n: 1 };
  const open = paths.map(watched);
  await tick();
  reads.length = 0;
  const log: string[] = [];
  const unhear = onFrame((event, { path }) => void log.push(`${event} ${path}`));
  heard("changed", { seq: 7, paths: [{ path: "desk/d/layout" }, { path: "desks" }, { path: "trading/a/orders" }] });
  await tick();
  unhear();
  expect(log).toEqual(paths.map((path) => `changed ${path}`));
  expect(reads).toEqual(paths);
  open.forEach((one) => one.stop());
});

test("a link entry carrying its value sets read link with no read, and rereads data/coverage, data/freshness and the link's own reads", async () => {
  for (const path of ["link", "link/venue", "data/coverage", "data/freshness", "ui"]) served[path] = { n: 1 };
  const open = ["link", "link/venue", "data/coverage", "data/freshness", "ui"].map(watched);
  await tick();
  reads.length = 0;
  served.link = { n: 9 };
  heard("changed", { seq: 8, paths: [{ path: "link", node: "link", value: { n: 2 } }] });
  await tick();
  expect(queryClient.getQueryData(["read", "link"])).toEqual({ n: 2 });
  expect(open[0]!.seen).toEqual([{ n: 1 }, { n: 2 }]);
  expect([...reads].sort()).toEqual(["data/coverage", "data/freshness", "link/venue"]);
  open.forEach((one) => one.stop());
});

test("a ui field's entry carries the ui node, never its own path's read", async () => {
  served.ui = { stage: "paper", display_tz: "UTC" };
  const { seen, stop } = watched("ui");
  await tick();
  reads.length = 0;
  heard("changed", { seq: 9, paths: [{ path: "ui/stage", node: "ui", value: { stage: "live", display_tz: "UTC" } }] });
  await tick();
  expect(reads).toEqual([]);
  expect(seen.at(-1)).toEqual({ stage: "live", display_tz: "UTC" });
  expect(queryClient.getQueryData(["read", "ui/stage"])).toBeUndefined();
  stop();
});

test("a rate_limits frame replaces the logins it carries on the answered read, appends a new one, and sets no read before one", async () => {
  const row = (provider: string, login: string, used: number) => ({ provider, login, limits: [{ name: "data", used }] });
  heard("rate_limits", { logins: [row("alpaca", "0000121", 1)] });
  expect(queryClient.getQueryData(["read", "link/rate_limits"])).toBeUndefined();
  served["link/rate_limits"] = { logins: [row("alpaca", "0000121", 5), row("databento", "process", 2)] };
  const { seen, stop } = watched("link/rate_limits");
  await tick();
  reads.length = 0;
  heard("rate_limits", { logins: [row("alpaca", "0000121", 9), row("massive", "0000127", 1)] });
  await tick();
  expect(reads).toEqual([]);
  expect(seen.at(-1)).toEqual({ logins: [row("alpaca", "0000121", 9), row("databento", "process", 2), row("massive", "0000127", 1)] });
  stop();
});

test("a value carried while its node's reread is out cancels the read, meets the reread owed, and resolves invalidate()", async () => {
  served.link = { n: 1 };
  const { seen, stop } = watched("link");
  await tick();
  served.link = { n: 2 };
  const go = held();
  heard("changed", { path: "link" });
  await tick();
  expect(reads).toEqual(["link", "link"]);
  // A frame meanwhile marks the chain for one more read; the value meets it.
  let done = false;
  const awaited = invalidate("link").then(() => (done = true));
  heard("changed", { seq: 10, paths: [{ path: "link", node: "link", value: { n: 3 } }] });
  await tick();
  expect(signals[1]?.aborted).toBe(true);
  expect(queryClient.getQueryData(["read", "link"])).toEqual({ n: 3 });
  await awaited;
  expect(done).toBe(true);
  go();
  await tick();
  // The cancelled read's older answer never lands over the value, and nothing more is asked.
  expect(reads).toEqual(["link", "link"]);
  expect(seen).toEqual([{ n: 1 }, { n: 3 }]);
  stop();
});

test("a value carried after a read's answer is in but before it lands is not overwritten by that older answer", async () => {
  // The cancel takes nothing once the retryer resolved; `Query.fetch`'s setData is still hops away. Every hop is tried.
  for (let hops = 0; hops < 16; hops++) {
    served.link = { n: 1 };
    const go = held();
    const { stop } = watched("link");
    await tick();
    go();
    for (let hop = 0; hop < hops; hop++) await Promise.resolve();
    heard("changed", { seq: 20 + hops, paths: [{ path: "link", node: "link", value: { n: 3 } }] });
    await tick();
    expect([hops, queryClient.getQueryData(["read", "link"])]).toEqual([hops, { n: 3 }]);
    stop();
    queryClient.clear();
  }
});

// THE socket over a fake `WebSocket`, driven frame by frame.
class Live {
  sent: unknown[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: ArrayBuffer }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;
  binaryType = "blob";
  constructor() {
    sockets.push(this);
    queueMicrotask(() => this.onopen?.());
  }
  send(text: string) {
    this.sent.push(JSON.parse(text));
  }
  close(code = 1000) {
    this.onclose?.({ code });
  }
  frame(header: object) {
    const json = new TextEncoder().encode(JSON.stringify(header));
    const out = new Uint8Array(4 + json.length);
    new DataView(out.buffer).setUint32(0, json.length, true);
    out.set(json, 4);
    this.onmessage?.({ data: out.buffer });
  }
}
const sockets: Live[] = [];

test("a reopen's hello rereads the paths it names and no other, resync rereads everything, and both are heard", async () => {
  Object.assign(globalThis, { WebSocket: Live, location: { host: "127.0.0.1:7891" } });
  const paths = ["desks", "ui", "link"];
  for (const path of paths) served[path] = { n: 1 };
  const open = paths.map(watched);
  await tick();
  connect();
  await tick();
  const log: string[] = [];
  const unhear = onFrame((event, { path }) => void log.push(`${event}${path ? ` ${path}` : ""}`));
  reads.length = 0;
  sockets[0]!.frame({ type: "hello", seq: 100, client: "c" });
  await tick();
  // The first open: every read predates the socket.
  expect([...reads].sort()).toEqual(["desks", "link", "ui"]);
  sockets[0]!.frame({ type: "changed", seq: 104, paths: [{ path: "desks" }] });
  jest.useFakeTimers();
  sockets[0]!.close(1006);
  await reopen();
  expect(sockets[1]!.sent).toEqual([{ type: "auth", token: "", since: 104 }]);
  await tick();
  reads.length = 0;
  // An order's path a reopen names reaches the listeners (Notices' per-order handler) as its own `changed`, unread here.
  sockets[1]!.frame({ type: "hello", seq: 110, client: "c", paths: ["ui", "trading/a1/orders/o1"] });
  await tick();
  expect(reads).toEqual(["ui"]);
  jest.useFakeTimers();
  sockets[1]!.close(1006);
  await reopen();
  await tick();
  reads.length = 0;
  sockets[2]!.frame({ type: "hello", seq: 3, client: "c", resync: true });
  await tick();
  expect([...reads].sort()).toEqual(["desks", "link", "ui"]);
  expect(log).toEqual(["changed desks", "changed ui", "changed trading/a1/orders/o1", "lagged"]);
  unhear();
  open.forEach((one) => one.stop());
});

/** A seq above every one this file has heard. */
const ahead = (by = 1) => lastSeq() + 1000 + by;
/** Whether `promise` has settled after a tick. */
async function settledYet(promise: Promise<void>): Promise<boolean> {
  let done = false;
  void promise.then(() => (done = true));
  await tick();
  return done;
}

test("a rate_limits frame reaches no whenSeen and moves no lastSeq: only the change's own frame answers a verb", async () => {
  const seq = ahead();
  const before = lastSeq();
  const waiter = whenSeen(seq);
  heard("rate_limits", { logins: [] });
  await tick();
  expect(await settledYet(waiter)).toBe(false);
  expect(lastSeq()).toBe(before);
  heard("changed", { seq, path: "desks" });
  await waiter;
});

test("whenSeen resolves once the reread the frame carrying its seq began has landed, never before the frame nor at it alone", async () => {
  served.desks = { n: 1 };
  const { seen, stop } = watched("desks");
  await tick();
  const seq = ahead();
  const waiter = whenSeen(seq);
  expect(await settledYet(waiter)).toBe(false);
  served.desks = { n: 2 };
  const go = held();
  heard("changed", { seq, paths: [{ path: "desks" }] });
  expect(lastSeq()).toBe(seq);
  expect(await settledYet(waiter)).toBe(false);
  // Asked after the frame and before its reread lands, it waits on that reread too.
  const late = whenSeen(seq);
  expect(await settledYet(late)).toBe(false);
  go();
  await waiter;
  await late;
  expect(seen.at(-1)).toEqual({ n: 2 });
  // Asked once it landed: already seen.
  expect(await settledYet(whenSeen(seq))).toBe(true);
  stop();
});

test("a seq whose frame follows an earlier envelope still reading waits on that read too: a node, then its undo apart", async () => {
  served["d/objects"] = { n: 1 };
  served["d/undo"] = { n: 1 };
  const objects = watched("d/objects");
  const undo = watched("d/undo");
  await tick();
  const seq = ahead();
  const waiter = whenSeen(seq + 1);
  served["d/objects"] = { n: 2 };
  served["d/undo"] = { n: 2 };
  // The node's reread held; the undo frame's own read answers at once.
  const go = held();
  heard("changed", { seq, paths: [{ path: "d/objects" }] });
  hold = null;
  heard("changed", { seq: seq + 1, paths: [{ path: "d/undo" }] });
  expect(await settledYet(waiter)).toBe(false);
  expect(await settledYet(whenSeen(seq + 1))).toBe(false);
  go();
  await waiter;
  expect(objects.seen.at(-1)).toEqual({ n: 2 });
  objects.stop();
  undo.stop();
});

test("a merged frame's higher seq resolves a lower waiter; a lower frame does not; a frame reading nothing resolves at once", async () => {
  const seq = ahead();
  const waiter = whenSeen(seq + 3);
  heard("changed", { seq: seq + 1, paths: [{ path: "nothing/read" }] });
  expect(await settledYet(waiter)).toBe(false);
  heard("changed", { seq: seq + 5, paths: [{ path: "nothing/read" }] });
  expect(await settledYet(waiter)).toBe(true);
});

test("lagged resolves every waiter, past its seq too, once its reread of everything lands", async () => {
  served.desks = { n: 1 };
  const { stop } = watched("desks");
  await tick();
  const seq = ahead();
  const low = whenSeen(seq);
  const high = whenSeen(seq + 50);
  const go = held();
  heard("lagged", { seq });
  expect(await settledYet(low)).toBe(false);
  expect(await settledYet(high)).toBe(false);
  go();
  await low;
  await high;
  stop();
});

test("a reopen's since paths resolve a waiter its hello's seq reaches once they are read; a resync resolves every waiter", async () => {
  served.ui = { n: 1 };
  const { stop } = watched("ui");
  await tick();
  const seq = lastSeq() + 20;
  const missed = whenSeen(seq);
  jest.useFakeTimers();
  sockets.at(-1)!.close(1006);
  await reopen();
  const go = held();
  sockets.at(-1)!.frame({ type: "hello", seq: seq + 1, client: "c", paths: ["ui"] });
  expect(await settledYet(missed)).toBe(false);
  go();
  await missed;
  expect(lastSeq()).toBe(seq + 1);
  const beyond = whenSeen(seq + 1000);
  jest.useFakeTimers();
  sockets.at(-1)!.close(1006);
  await reopen();
  sockets.at(-1)!.frame({ type: "hello", seq: 5, client: "c", resync: true });
  expect(await settledYet(beyond)).toBe(true);
  stop();
});

test("useLastHeard tracks the time of the last /ws/live frame including beat and keeps it when down", async () => {
  const show = () => renderToStaticMarkup(createElement(() => createElement("span", null, `${useConnection()}:${useLastHeard().at}`)));
  try {
    setSystemTime(new Date(1_790_000_000_000));
    sockets.at(-1)!.frame({ type: "beat" });
    expect(lastHeard()).toBe(1_790_000_000_000);
    expect(show()).toBe("<span>open:1790000000000</span>");

    setSystemTime(new Date(1_790_000_010_000));
    sockets.at(-1)!.frame({ type: "changed", seq: lastSeq() + 1, paths: [{ path: "ui" }] });
    expect(lastHeard()).toBe(1_790_000_010_000);
    expect(show()).toBe("<span>open:1790000010000</span>");

    jest.useFakeTimers();
    sockets.at(-1)!.close(1006);
    expect(lastHeard()).toBe(1_790_000_010_000);
    expect(show()).toBe("<span>down:1790000010000</span>");
  } finally {
    setSystemTime();
  }
  await reopen();
});

test("the figures read stale once the last beat is 15 s old, the socket still open", async () => {
  const show = () => renderToStaticMarkup(createElement(() => createElement("span", null, `${useConnection()}:${useLastHeard().stale}`)));
  sockets.at(-1)!.frame({ type: "hello", seq: lastSeq(), client: "c", paths: [] });
  try {
    setSystemTime(new Date(1_790_000_100_000));
    sockets.at(-1)!.frame({ type: "beat" });
    setSystemTime(new Date(1_790_000_100_000 + FIGURES_STALE_MS - 1));
    expect(show()).toBe("<span>open:false</span>");
    setSystemTime(new Date(1_790_000_100_000 + FIGURES_STALE_MS));
    expect(show()).toBe("<span>open:true</span>");
  } finally {
    setSystemTime();
  }
});

test("a reopen's hello rereads a read that failed while down, once, and none a named path already rereads", async () => {
  served.desks = { n: 1 };
  served.link = { n: 1 };
  const open = [watched("desks"), watched("link")];
  await tick();
  jest.useFakeTimers();
  sockets.at(-1)!.close(1006);
  // Both fail while down; the reopen names `desks` alone.
  globalThis.fetch = (() => Promise.reject(new TypeError("fetch failed"))) as unknown as typeof fetch;
  await queryClient.refetchQueries({ queryKey: ["read", "link"] });
  await queryClient.refetchQueries({ queryKey: ["read", "desks"] });
  expect(queryClient.getQueryState(["read", "link"])?.status).toBe("error");
  globalThis.fetch = fake;
  served.link = { n: 2 };
  await reopen();
  await tick();
  reads.length = 0;
  sockets.at(-1)!.frame({ type: "hello", seq: lastSeq() + 1, client: "c", paths: ["desks"] });
  await tick();
  expect([...reads].sort()).toEqual(["desks", "link"]);
  expect(queryClient.getQueryData(["read", "link"])).toEqual({ n: 2 });
  for (const one of open) one.stop();
});

test("in the window a read begun while the network is gone is asked: the kernel is on this machine", async () => {
  served.desks = { n: 1 };
  onlineManager.setOnline(false);
  try {
    const { seen, stop } = watched("desks");
    await tick();
    expect(reads).toEqual(["desks"]);
    expect(seen).toEqual([{ n: 1 }]);
    stop();
  } finally {
    onlineManager.setOnline(true);
  }
});

test("a phone's reads wait for the network, the window's and its plugin frames' never do", () => {
  expect(["127.0.0.1", "localhost", "[::1]", "echo.localhost", "taji.example.net"].map((hostname) => networkMode({ hostname }))).toEqual(["always", "always", "always", "always", "online"]);
});
