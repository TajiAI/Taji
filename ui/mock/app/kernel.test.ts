import { afterAll, beforeAll, describe, expect, jest, setSystemTime, test } from "bun:test";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { serveProd } from "./prod";
import { heatDepth, HEAT_PLUGIN } from "./heat";
import type { Scene } from "./scenes";
import { allowConsoleError } from "@taji/kit/test/quiet";
import { turn, until } from "@taji/kit/test/until";
import WIRE_CATALOG from "../../../engine/crates/taji/tests/fixtures/wire/catalog.json";

// The stall test asks a path the fake kernel has no route for, to see it held.
allowConsoleError(/mock kernel: no GET \/held/);

// The fake kernel installs over a page's `window`; here the global stands in for it.
const page = globalThis as unknown as Record<string, unknown>;
page.window = globalThis;
page.location = new URL("http://mock/app/");
const stored = new Map<string, string>();
page.sessionStorage = { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, value: string) => void stored.set(key, value) };
const { install: installMock, refuseOfQuery, REFUSED, replayed, stallOf, stallOfQuery } = await import("./kernel");
// Each test's mock lifts the one before it, and the last is lifted with the file: a file run after this one in the same
// global meets the real `fetch` and `WebSocket`.
let uninstall = () => {};
const install = (one: Scene) => {
  uninstall();
  uninstall = installMock(one);
};
afterAll(() => uninstall());
// Every scene is built once here, off any test's timer.
const { HEAT_BASE, SCENES } = await import("./scenes");

type Mock = { fetch: typeof fetch; WebSocket: typeof WebSocket; __quote: (symbol: string, patch: Record<string, unknown>) => void; __bar: (frame: Record<string, unknown>) => void };
const mock = globalThis as unknown as Mock;
const scene = (more: Partial<Scene>): Scene => ({
  id: "stall-test",
  title: "",
  url: "",
  tree: { ui: { stage: "paper" }, "desk/d1/layout": { layout: { kind: "empty" }, popup: null, chart_pane_id: null, sync: { symbol: false, interval: false, crosshair: false }, panes: [] } },
  ...more,
});
/**
 * Whether each of `urls` has answered when asked, at half of `ms` on a fake clock, and at `ms`: a stall is held by the
 * clock the mock sets it on, not by how fast the machine runs.
 */
const staged = async (ms: number, ...urls: string[]) => {
  jest.useFakeTimers();
  try {
    const seen = urls.map(() => false);
    urls.forEach((url, i) => void mock.fetch(url).then(() => (seen[i] = true)));
    const after = async (elapsed: number) => {
      jest.advanceTimersByTime(elapsed);
      for (let turn = 0; turn < 20; turn++) await Promise.resolve();
      return [...seen];
    };
    return { asked: await after(0), half: await after(ms / 2), full: await after(ms / 2) };
  } finally {
    jest.useRealTimers();
  }
};

test("an install's uninstall puts back the fetch and WebSocket it replaced", () => {
  const { fetch, WebSocket } = globalThis;
  const lift = installMock(scene({}));
  expect([globalThis.fetch === fetch, globalThis.WebSocket === WebSocket]).toEqual([false, false]);
  lift();
  expect([globalThis.fetch === fetch, globalThis.WebSocket === WebSocket]).toEqual([true, true]);
});

test("a stalled path's read answers no sooner than its stall, another path's at once", async () => {
  install(scene({ stall: { "desk/": 500 } }));
  expect(await staged(500, "http://mock/read/desk/d1/layout", "http://mock/read/ui")).toEqual({ asked: [false, true], half: [false, true], full: [true, true] });
});

test("a product read stalls by its path as a tree read does: get/details held, get/news at once", async () => {
  install(scene({ stall: { "get/details": 500 }, tree: { ui: { stage: "paper" }, "get/details?symbols=equity:AAPL": { rows: [] }, "get/news?symbols=equity:AAPL": { rows: [] } } }));
  expect(await staged(500, "http://mock/get/details?symbols=equity:AAPL", "http://mock/get/news?symbols=equity:AAPL")).toEqual({ asked: [false, true], half: [false, true], full: [true, true] });
});

test("a product's get stalls by its path, a query's words aside", async () => {
  install(scene({ stall: { "get/fundamentals": 500 }, tree: { ui: { stage: "paper" }, "get/fundamentals?symbols=equity:SPY&kind=income": { rows: [] } } }));
  expect(await staged(500, "http://mock/get/fundamentals?symbols=equity:SPY&kind=income", "http://mock/read/ui")).toEqual({ asked: [false, true], half: [false, true], full: [true, true] });
});

test("an aborted read rejects AbortError, before and during its stall", async () => {
  install(scene({ stall: Infinity }));
  const during = new AbortController();
  const read = mock.fetch("http://mock/read/ui", { signal: during.signal });
  // A read is listed as it enters its stall.
  await until(() => (page.__reads as string[]).includes("ui"));
  during.abort();
  await expect(read).rejects.toMatchObject({ name: "AbortError" });
  const before = new AbortController();
  before.abort();
  await expect(mock.fetch("http://mock/", { signal: before.signal })).rejects.toMatchObject({ name: "AbortError" });
});

test("?stall= reads as the scene's stall, prefixes and regexes picked by path", () => {
  expect([null, "", "5000", "all", "250:all"].map(stallOfQuery)).toEqual([undefined, undefined, 5000, Infinity, 250]);
  expect(stallOfQuery("chart/1/series$")).toEqual({ "/chart/1/series$/": Infinity });
  expect(stallOfQuery("800:^desk/[^/]+/chart")).toEqual({ "/^desk/[^/]+/chart/": 800 });
  const selective = { "desk/": 100, "/chart/\\d+/series$/": 900 };
  expect(["desk/d1/chart/1", "desk/d1/chart/1/series", "ui", ""].map((at) => stallOf(selective, at))).toEqual([100, 900, 0, 0]);
  expect(stallOf(undefined, "ui")).toBe(0);
});

test("a stall holds a product read and the held read too, as it holds a tree read", async () => {
  install(scene({ stall: { "get/news": 300, held: 300 } }));
  expect(await staged(300, "http://mock/get/news?symbols=equity:AAPL", "http://mock/held", "http://mock/read/ui")).toEqual({ asked: [false, false, true], half: [false, false, true], full: [true, true, true] });
});

test("?refuse= reads as the scene's refuse, and a refused read answers the kernel's 500 io, another path its node", async () => {
  expect([null, "", "all", "^desk/"].map(refuseOfQuery)).toEqual([undefined, undefined, true, "^desk/"]);
  install(scene({ refuse: "^desk/" }));
  const desk = await mock.fetch("http://mock/read/desk/d1/layout");
  expect([desk.status, await desk.json()]).toEqual([500, REFUSED]);
  expect(REFUSED).toMatchObject({ error: "io", reason: expect.any(String) });
  expect((await mock.fetch("http://mock/read/ui")).status).toBe(200);
  install(scene({ refuse: true }));
  const [ui, news] = await Promise.all([mock.fetch("http://mock/read/ui"), mock.fetch("http://mock/get/news?symbols=equity:AAPL")]);
  expect([ui.status, news.status]).toEqual([500, 500]);
});

test("__quote frames the patched day to every quotes stream asking the symbol, and to no other", async () => {
  install(scene({ tree: { ui: { stage: "paper" }, "quotes/AAPL": { symbol: "AAPL", last: "190.00", prev_close: "188.00", change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null } } }));
  const heard: { id?: string; type?: string }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "q1", product: "quotes", symbols: ["equity:AAPL"] }));
  socket.send(JSON.stringify({ type: "stream", id: "q2", product: "quotes", symbols: ["equity:MSFT"] }));
  await Promise.resolve();
  heard.length = 0;
  mock.__quote("AAPL", { last: "191.25" });
  await Promise.resolve();
  expect(heard.map((one) => `${one.type} ${one.id}`)).toEqual(["rows q1"]);
  expect((page.__tree as Record<string, { last?: string; prev_close?: string }>)["quotes/AAPL"]).toMatchObject({ last: "191.25", prev_close: "188.00" });
  socket.close();
});

test("set_anchors moves a seated drawing's anchors, keeps its payload's other fields, frames its body and answers its node", async () => {
  const at = "desk/d1/chart/1/objects/o1";
  const primitive = { kind: "trendline", payload: { a: { time: 1, price: 2 }, b: { time: 3, price: 4 }, extend_left: true } };
  install(scene({ annotate: true, tree: { ui: { stage: "paper" }, "desk/d1/chart/1/objects": [{ id: "o1", kind: "trendline", node: at }], [at]: { label: null, primitive } } }));
  const live = await liveSocket();
  const anchors = { kind: "trendline", payload: { a: { time: 5, price: 6 }, b: { time: 7, price: 8 } } };
  const answer = await mock.fetch("http://mock/verb/desk/d1/chart/1/set_anchors", { method: "POST", body: JSON.stringify({ id: "o1", anchors }) });
  expect(answer.status).toBe(200);
  expect(await answer.json()).toMatchObject({ node: at });
  await until(() => live.heard.length >= 3);
  expect(live.heard.slice(1).flatMap((one) => (one.paths as { path: string }[]).map(({ path }) => path))).toEqual([at, "desk/d1/undo"]);
  expect((page.__tree as Record<string, unknown>)[at]).toEqual({ label: null, primitive: { kind: "trendline", payload: { ...anchors.payload, extend_left: true } } });
  const missing = await mock.fetch("http://mock/verb/desk/d1/chart/1/set_anchors", { method: "POST", body: JSON.stringify({ id: "gone", anchors }) });
  expect(missing.status).toBe(404);
  live.socket.close();
});

test("a recorded chat starts on its session and its stream opens on its agent frames, the socket's own headers dropped", async () => {
  const recorded = [
    { type: "hello" },
    { type: "agent", id: "c", event: "prompt", data: { text: "hi", mentions: [], images: [] }, seq: 0 },
    { type: "agent", id: "c", event: "update", data: { sessionId: "s1", update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "ok" } } }, seq: 1 },
    { type: "agent", id: "c", event: "done", data: { stopReason: "end_turn" }, seq: 2 },
  ];
  const at = scene({ tree: { "": { active: "d1" }, ui: { stage: "paper" } }, answers: { "agent/start": { status: 200, body: { session: "other", agent: "codex", config: [] } } } });
  replayed(at, recorded.map((one) => JSON.stringify(one)).join("\n") + "\n");
  install(at);
  const start = await mock.fetch("http://mock/verb/agent/start", { method: "POST", body: JSON.stringify({ agent: "codex", desk: "d1" }) });
  expect(await start.json()).toMatchObject({ session: "s1", agent: "codex" });
  const { heard, socket } = agentSocket();
  socket.send(JSON.stringify({ type: "subscribe", id: "w1", agent: "s1" }));
  await until(() => heard.length >= 5);
  expect(heard.map((one) => `${one.type} ${one.id ?? ""} ${one.event ?? ""}`.trim())).toEqual(["hello", "agent w1 prompt", "agent w1 update", "agent w1 done", "agent w1 replayed"]);
  socket.close();
});

test("the recorded agent chats hold no vendor id, recording UUID or time (ISO or epoch), cost, quota or rate limit", () => {
  const dir = new URL("./frames/", import.meta.url);
  const residue = /rateLimit|"quota"|"cost"|costUsdTicks": [1-9]|msg_01|msg_0a15|toolu_|rs_0a15|call_(?!000)[0-9a-f]{32}|(?!00000000-0000-)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b|T\d\d:\d\d:(?!00Z)\d\d/g;
  const epoch = /(?<![\d.])1[5-9]\d{8}(?:\d{3})?(?!\d)/g;
  const recorded = (one: string) => Number(one) % (one.length === 10 ? 60 : 60000) !== 0;
  const found = new Set(
    readdirSync(dir).flatMap((name) => {
      const text = readFileSync(new URL(name, dir), "utf8");
      return [...(text.match(residue) ?? []), ...(text.match(epoch) ?? []).filter(recorded)].map((one) => `${name}: ${one}`);
    }),
  );
  expect([...found]).toEqual([]);
});

/** A fake `/ws/live` authed with `since`, and every header it hears. */
/** A `/ws/agent` socket, authed, and every header it hears. */
function agentSocket() {
  const heard: { type: string; id?: string; event?: string; data?: Record<string, unknown> }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/agent");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  return { heard, socket };
}

async function liveSocket(since?: number) {
  const heard: Record<string, unknown>[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/live");
  // A promise, not `until`: the beat test opens it on a fake clock, where no timer turn comes.
  const hello = new Promise<void>((greeted) => {
    socket.onmessage = (event: MessageEvent) => {
      const bytes = new Uint8Array(event.data as ArrayBuffer);
      const length = new DataView(bytes.buffer).getUint32(0, true);
      heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))));
      greeted();
    };
  });
  socket.send(JSON.stringify({ type: "auth", ...(since === undefined ? {} : { since }) }));
  await hello;
  return { heard, socket };
}

test("/ws/live stamps one counter across sockets, merges a task's changes into one envelope, and answers a since with the paths after it or resync", async () => {
  install(scene({ tree: { ui: { stage: "paper" }, link: { accounts: [] } } }));
  const a = await liveSocket();
  const b = await liveSocket();
  const hello = a.heard[0] as { type: string; seq: number };
  expect(hello.type).toBe("hello");
  expect((b.heard[0] as { seq: number }).seq).toBe(hello.seq);
  const push = page.__push as (event: string, data: unknown) => void;
  push("changed", { path: "desks" });
  push("changed", { path: "ui/settings" });
  push("failed", { path: "desk/d1/chart/1/view", err: "range_unavailable" });
  push("changed", { path: "desks" });
  push("changed", { path: "link" });
  await until(() => a.heard.length >= 4 && b.heard.length >= 4);
  const s = hello.seq;
  const sent = [
    { type: "changed", seq: s + 2, paths: [{ path: "ui/settings" }] },
    { type: "failed", path: "desk/d1/chart/1/view", err: "range_unavailable", seq: s + 3 },
    // `link` moves what the book reads: the book's own frame follows it, as the kernel's `frame_book`.
    { type: "changed", seq: s + 6, paths: [{ path: "desks" }, { path: "link", node: "link", value: { accounts: [] } }, { path: "trading/book" }] },
  ];
  expect(a.heard.slice(1)).toEqual(sent);
  expect(b.heard.slice(1)).toEqual(sent);
  expect((await liveSocket(s + 2)).heard[0]).toEqual({ type: "hello", seq: s + 6, paths: ["desks", "link", "trading/book"] });
  expect((await liveSocket(s + 5)).heard[0]).toEqual({ type: "hello", seq: s + 6, paths: ["trading/book"] });
  expect((await liveSocket(s + 6)).heard[0]).toEqual({ type: "hello", seq: s + 6, paths: [] });
  expect((await liveSocket(s + 7)).heard[0]).toEqual({ type: "hello", seq: s + 6, resync: true });
  [a, b].forEach((one) => one.socket.close());
});

test("/ws/live hears an unstamped beat every 10 s, as the kernel's serve_live, so a scene left open keeps its link", async () => {
  install(scene({}));
  jest.useFakeTimers();
  try {
    const opening = liveSocket();
    jest.advanceTimersByTime(0);
    const live = await opening;
    jest.advanceTimersByTime(20_000);
    await Promise.resolve();
    expect(live.heard.slice(1)).toEqual([{ type: "beat" }, { type: "beat" }]);
    live.socket.close();
    jest.advanceTimersByTime(20_000);
    await Promise.resolve();
    expect(live.heard).toHaveLength(3);
  } finally {
    jest.useRealTimers();
  }
});

// The window posts `ui/cursor` as the pointer leaves a plot; its frame on a silent scene made the stale link fresh again.
test("a silent scene's /ws/live hears its hello and nothing after: a posted cursor is answered, kept and never framed", async () => {
  install(scene({ silent: 16 }));
  const live = await liveSocket();
  const cursor = { desk: "d1", pane: 1, time: null, price: null, selection: [] };
  const answer = await mock.fetch("http://mock/verb/ui/cursor", { method: "POST", body: JSON.stringify(cursor) });
  expect(answer.status).toBe(200);
  expect(await (await mock.fetch("http://mock/read/ui/cursor")).json()).toEqual(cursor);
  await turn();
  expect(live.heard.map((one) => one.type)).toEqual(["hello"]);
  live.socket.close();
});

test("a link record frame is its own and never carries the link node, as the kernel's whole() frames it", async () => {
  install(scene({ tree: { link: { accounts: [] } } }));
  const live = await liveSocket();
  const seq = (live.heard[0] as { seq: number }).seq;
  (page.__push as (event: string, data: unknown) => void)("changed", { path: "link", record: { id: "r1" } });
  await until(() => live.heard.length >= 3);
  // A landed link moves the book: its frame follows, in an envelope of its own.
  expect(live.heard.slice(1)).toEqual([
    { type: "changed", path: "link", record: { id: "r1" }, seq: seq + 1 },
    { type: "changed", seq: seq + 2, paths: [{ path: "trading/book" }] },
  ]);
  live.socket.close();
});

test("the scene's frames go out as one drain, link and ui carried whole, a failed frame its own", async () => {
  const ui = { stage: "live", display_tz: "UTC" };
  install(
    scene({
      tree: { ui: { stage: "paper" }, link: { accounts: [] } },
      frames: [
        { event: "changed", path: "ui/stage", set: { ui } },
        { event: "failed", path: "desk/d1/chart/1/view", err: "e" },
        { event: "changed", path: "link", set: { link: { accounts: ["a"] } } },
        { event: "changed", path: "trading/a/orders" },
      ],
    }),
  );
  // They go out 600 ms after the socket opens.
  jest.useFakeTimers();
  const live = await liveSocket().finally(() => (jest.advanceTimersByTime(600), jest.useRealTimers()));
  await until(() => live.heard.length >= 4);
  const seq = (live.heard[0] as { seq: number }).seq;
  expect(live.heard.slice(1)).toEqual([
    { type: "changed", seq: seq + 1, paths: [{ path: "ui/stage", node: "ui", value: ui }] },
    // The book's frame after `ui/stage`, `link` and an account's orders, once in the drain at its newest.
    { type: "failed", path: "desk/d1/chart/1/view", err: "e", seq: seq + 3 },
    { type: "changed", seq: seq + 7, paths: [{ path: "link", node: "link", value: { accounts: ["a"] } }, { path: "trading/a/orders" }, { path: "trading/book" }] },
  ]);
  live.socket.close();
});

test("a chart tool answers {node, seq}, seq its last /ws/live frame's: the node's envelope, then desk/<id>/undo's apart, stamped before the reply", async () => {
  const chart = "desk/d1/chart/1";
  const at = `${chart}/objects/o1`;
  const primitive = { kind: "trendline", payload: { a: { time: 1, price: 2 }, b: { time: 3, price: 4 } } };
  install(scene({ annotate: true, tree: { ui: { stage: "paper" }, [`${chart}/objects`]: [{ id: "o1", kind: "trendline", node: at }], [at]: { label: null, primitive }, [`${chart}/view`]: {} } }));
  const live = await liveSocket();
  const verb = async (name: string, body: unknown) => {
    const from = live.heard.length;
    const answer = await mock.fetch(`http://mock/verb/${chart}/${name}`, { method: "POST", body: JSON.stringify(body) });
    const reply = (await answer.json()) as { node: string; seq: number };
    await until(() => live.heard.length >= from + 2);
    return { status: answer.status, reply, heard: live.heard.slice(from) };
  };
  const added = await verb("add_annotation", { primitive, style: {} });
  const id = added.reply.node.split("/").at(-1)!;
  const said = [
    added,
    await verb("update_annotation", { id, patch: { z_index: 2, label: { set: "the 63 shelf" } } }),
    await verb("set_anchors", { id, anchors: primitive }),
    await verb("set_view", { invert: true }),
    await verb("delete_object", { id: "o1" }),
  ];
  const nodes = [`${chart}/objects/${id}`, `${chart}/objects/${id}`, `${chart}/objects/${id}`, `${chart}/view`, at];
  said.forEach((one, i) => {
    expect(one.status).toBe(200);
    expect(one.reply.node).toBe(nodes[i]!);
    expect(one.heard).toEqual([
      { type: "changed", seq: one.reply.seq - 1, paths: [{ path: nodes[i]! }] },
      { type: "changed", seq: one.reply.seq, paths: [{ path: "desk/d1/undo" }] },
    ]);
  });
  expect(said.map((one) => one.reply.seq - said[0]!.reply.seq)).toEqual([0, 2, 4, 6, 8]);
  expect((page.__tree as Record<string, { label: string | null }>)[nodes[0]!]!.label).toBe("the 63 shelf");
  expect(page.__tree as Record<string, unknown>).not.toHaveProperty(at);
  expect((page.__tree as Record<string, { id: string }[]>)[`${chart}/objects`]!.map((one) => one.id)).toEqual([id]);
  live.socket.close();
});

test("a scene answering set_view gets its answer, the view unseated and unframed", async () => {
  const at = "desk/d1/chart/1/set_view";
  install(scene({ answers: { [at]: { status: 400, body: { error: "bad_ask", reason: "unknown style hollow" } } }, tree: { ui: { stage: "paper" }, "desk/d1/chart/1/view": { invert: false } } }));
  const live = await liveSocket();
  const from = live.heard.length;
  const answer = await mock.fetch(`http://mock/verb/${at}`, { method: "POST", body: JSON.stringify({ invert: true }) });
  // A frame the verb sent would come before this marker's.
  (page.__push as (event: string, data: unknown) => void)("changed", { path: "ui/settings" });
  await until(() => live.heard.length > from);
  expect(answer.status).toBe(400);
  expect(await answer.json()).toEqual({ error: "bad_ask", reason: "unknown style hollow" });
  expect((page.__tree as Record<string, unknown>)["desk/d1/chart/1/view"]).toEqual({ invert: false });
  expect(live.heard.slice(from)).toMatchObject([{ type: "changed", paths: [{ path: "ui/settings" }] }]);
  live.socket.close();
});

test("a watchlist add, flag and remove answer their seq, the one frame on the list, as the kernel's AppVerb::Watchlist does", async () => {
  const list = "desk/d1/watchlist";
  install(scene({ lists: true, tree: { ui: { stage: "paper" }, [list]: { name: "Main", lists: [{ name: "Main", symbols: 1 }], columns: ["last"], rows: [{ symbol: "equity:AAPL" }], flags: {} } } }));
  const live = await liveSocket();
  const verb = async (name: string, body: unknown) => {
    const from = live.heard.length;
    const answer = await mock.fetch(`http://mock/verb/${list}/${name}`, { method: "POST", body: JSON.stringify(body) });
    const reply = (await answer.json()) as { seq: number; node?: string; removed?: string };
    await until(() => live.heard.length > from);
    return { status: answer.status, reply, heard: live.heard.slice(from) };
  };
  const said = [
    await verb("add", { symbol: "equity:MSFT" }),
    await verb("flag", { symbol: "equity:MSFT", flag: "red" }),
    await verb("remove", { symbol: "equity:MSFT" }),
  ];
  expect(said.map((one) => one.status)).toEqual([200, 200, 200]);
  expect(said.map((one) => one.reply)).toEqual([
    { node: list, seq: said[0]!.reply.seq },
    { node: list, seq: said[0]!.reply.seq + 1 },
    { removed: "equity:MSFT", seq: said[0]!.reply.seq + 2 },
  ]);
  for (const one of said) expect(one.heard).toEqual([{ type: "changed", seq: one.reply.seq, paths: [{ path: list }] }]);
  live.socket.close();
});

test("a bars stream pinned to a provider the scene names not linked is the kernel's 422 not_linked; set_provider null clears the view's pin", async () => {
  const [view, bars] = ["desk/d1/chart/1/view", "desk/d1/chart/1/series"];
  const unlinked = { provider: "massive", serves: false, tier: "realtime", basis: "split", reason: "not_linked" };
  install(scene({ tree: { ui: { stage: "paper" }, [view]: { symbol: "equity:SPY", timeframe: "5m", pin: "massive" }, [bars]: { rows: [], draws: [], providers: [unlinked] } } }));
  const heard: Record<string, unknown>[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  expect(await (await mock.fetch(`http://mock/read/${view}`)).json()).toMatchObject({ pin: "massive" });
  socket.send(JSON.stringify({ type: "stream", id: "b1", product: "bars", symbols: ["equity:SPY"], timeframe: "5m", session: "regular", provider: "massive" }));
  await until(() => heard.some((one) => one.id === "b1"));
  expect(heard.find((one) => one.id === "b1")).toMatchObject({ type: "error", status: 422, error: { error: "not_linked" } });
  const cleared = await mock.fetch("http://mock/verb/desk/d1/chart/set_provider", { method: "POST", body: JSON.stringify({ pane_id: 1, provider: null }) });
  expect(cleared.status).toBe(200);
  expect(await (await mock.fetch(`http://mock/read/${view}`)).json()).toMatchObject({ pin: null });
  socket.close();
});

test("catalog/product/statistics a scene states none of is the kernel's row: readiness off the scene's coverage, else the fixture's; its read, no rows", async () => {
  const at = "http://mock/read/catalog/product/statistics";
  install(scene({}));
  const fixture = WIRE_CATALOG.rows.find((row) => row.kind === "product" && row.id === "statistics");
  expect(await (await mock.fetch(at)).json()).toEqual(fixture);
  const coverage = { data: [{ provider: "ibkr", class: "equity", linked: true, fills: { statistics: ["iv"] } }] };
  install(scene({ tree: { ui: { stage: "paper" }, "data/coverage": coverage } }));
  const served = (await (await mock.fetch(at)).json()) as { readiness: { class: string; sentence: string }[] };
  expect(served.readiness.find((one) => one.class === "equity")?.sentence).toBe("Ready: option statistics from Interactive Brokers");
  expect(await (await mock.fetch("http://mock/get/statistics?symbols=equity%3AAAPL")).json()).toEqual({ rows: [], lapsed: null, lost: 0 });
});

test("ui/cursor is every field null until the window posts one, then the posted cursor whole", async () => {
  install(scene({}));
  expect(await (await mock.fetch("http://mock/read/ui/cursor")).json()).toEqual({ desk: null, pane: null, time: null, price: null, selection: null, at_utc: null });
  const cursor = { desk: "d1", pane: 1, time: 1, price: 2, selection: ["o1"], at_utc: 3 };
  expect((await mock.fetch("http://mock/verb/ui/cursor", { method: "POST", body: JSON.stringify(cursor) })).status).toBe(200);
  expect(await (await mock.fetch("http://mock/read/ui/cursor")).json()).toEqual(cursor);
});

test("a future root's search row reads item null through the window's decode, a contract's and a roll's their kinds", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  const { rowsBodyOf } = await import("@taji/plugin");
  const { itemizeTree } = await import("./items");
  const row = (symbol: string, cls: string) => ({ symbol, class: cls, provider: "tradestation", name: "" });
  const tree = { ui: { stage: "paper" }, "get/search?search=ES": { provider: "tradestation", rows: [row("ES", "future"), row("@ES", "future"), row("ESZ26", "future"), row("ES", "equity")] } };
  itemizeTree(tree);
  install(scene({ tree }));
  const answer = await mock.fetch("http://mock/get/search?search=ES");
  const body = rowsBodyOf(tableFromIPC(new Uint8Array(await answer.arrayBuffer())));
  expect(body.rows.map((one) => [one.symbol, one.item])).toEqual([["ES", null], ["@ES", "continuous:@ES"], ["ESZ26", "future:ESZ26"], ["ES", "equity:ES"]]);
});

test("a scene's depth book at ticks=5 is served summed per 5-cent row, best first, `levels` cutting each side, as the kernel folds it", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  const { rowsBodyOf } = await import("@taji/plugin");
  const level = (side: string, price: string, size: string) => ({ symbol: "BTC/USD", ts_event: "1", ts_init: "1", side, level: 0, price, size, count: null });
  const rows = [level("bid", "100.04", "1"), level("bid", "100.03", "2"), level("bid", "100.02", "4"), level("bid", "99.99", "8"), level("ask", "100.05", "1"), level("ask", "100.09", "2"), level("ask", "100.10", "4")];
  install(scene({ tree: { ui: { stage: "paper" }, "get/depth": { provider: "alpaca", rows } } }));
  const read = async (words: string) => {
    const answer = await mock.fetch(`http://mock/get/depth?symbols=crypto:BTC/USD${words}`);
    return rowsBodyOf(tableFromIPC(new Uint8Array(await answer.arrayBuffer()))).rows.map((one) => [one.side, one.level, one.price, one.size, one.step]);
  };
  const fold = [["bid", 0, "100", "7", "0.05"], ["bid", 1, "99.95", "8", "0.05"], ["ask", 0, "100.05", "3", "0.05"], ["ask", 1, "100.1", "4", "0.05"]];
  expect((await read("&ticks=5")).map((one) => one.map(String))).toEqual(fold.map((one) => one.map(String)));
  expect((await read("&ticks=5&levels=1")).map((one) => one[1])).toEqual([0, 0]);
});

test("a future's depth book is folded on its instrument's tick, not a cent", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  const { rowsBodyOf } = await import("@taji/plugin");
  const level = (side: string, price: string, size: string) => ({ symbol: "NQZ26", ts_event: "1", ts_init: "1", side, level: 0, price, size, count: null });
  const rows = [level("bid", "21468.25", "3"), level("bid", "21468.00", "5"), level("ask", "21468.50", "2"), level("ask", "21468.75", "4")];
  const instrument = { item: "future:NQZ26", class: "future", price_format: "decimal", facts: { multiplier: "20", ticks: [{ from: "0", increment: "0.25" }] } };
  install(scene({ tree: { ui: { stage: "paper" }, "desk/d1/chart/1/series": { rows: [], instrument }, "get/depth": { provider: "databento", rows } } }));
  const answer = await mock.fetch("http://mock/get/depth?symbols=future:NQZ26&ticks=2");
  const body = rowsBodyOf(tableFromIPC(new Uint8Array(await answer.arrayBuffer())));
  expect(body.rows.map((one) => [one.side, String(one.price), String(one.size), String(one.step)])).toEqual([
    ["bid", "21468", "8", "0.5"],
    ["ask", "21468.5", "6", "0.5"],
  ]);
});

/** A scene holding `taji-orderflow`'s products, `depth` as `depth` (rows or a `heat` spec). */
const cellsScene = (depth: Record<string, unknown>) =>
  scene({ tree: { ui: { stage: "paper" }, plugins: [HEAT_PLUGIN], "get/taji-orderflow.depth": depth, "get/taji-orderflow.prints": { rows: [] } } });
const base = (t: number, price: number[], value: number[], more: Record<string, unknown> = {}) => ({ ts_utc: t, ts_ms: t * 1000, span_ms: 1000, step: 1, price, value, ...more });
const cellRows = async (words: string, product = "depth") => {
  const { tableFromIPC } = await import("apache-arrow");
  const answer = await mock.fetch(`http://mock/get/${product.includes(".") ? product : `taji-orderflow.${product}`}?symbols=future:ESZ26${words}`);
  if (answer.status !== 200) return { status: answer.status, body: await answer.json() };
  const rows = tableFromIPC(new Uint8Array(await answer.arrayBuffer())).toArray().map((row) => Object.fromEntries(Object.entries(row.toJSON()).map(([name, v]) => [name, v !== null && typeof v === "object" ? Array.from(v as ArrayLike<number>).map(Number) : v])));
  return { status: 200, rows };
};
const BOOK = [base(120, [10, 11], [1, 5]), base(121, [11, 12], [3, 2]), base(122, [10], [4]), base(180, [10, 11], [2, 2])];

test("every=60 on a stored cells product folds per UTC minute: max per price over the union, the newest column forming", async () => {
  install(cellsScene({ rows: BOOK }));
  const got = await cellRows("&every=60");
  expect(got.status).toBe(200);
  expect((got as { rows: Record<string, unknown>[] }).rows.map(({ ts_utc, ts_ms, span_ms, step, price, value, forming }) => ({ ts_utc, ts_ms, span_ms, step, price, value, forming: Boolean(forming) }))).toEqual([
    { ts_utc: 120, ts_ms: 120000, span_ms: 60000, step: 1, price: [10, 11, 12], value: [4, 5, 2], forming: false },
    { ts_utc: 180, ts_ms: 180000, span_ms: 60000, step: 1, price: [10, 11], value: [2, 2], forming: true },
  ]);
});

test("a recorded row at or past the newest column's end finalises it, a read's own to aside", async () => {
  install(cellsScene({ rows: [...BOOK, base(240, [10], [9])] }));
  const got = (await cellRows("&every=60&to=240")) as { rows: Record<string, unknown>[] };
  expect(got.rows.map((row) => [row.ts_utc, Boolean(row.forming)])).toEqual([[120, false], [180, false]]);
});

test("with at, the columns it has ended are final and the one holding it is left out", async () => {
  install(cellsScene({ rows: BOOK }));
  const got = (await cellRows("&every=60&at=200")) as { rows: Record<string, unknown>[] };
  expect(got.rows.map((row) => [row.ts_utc, Boolean(row.forming)])).toEqual([[120, false]]);
});

test("a change of step closes the column; knowable_utc is the max, recorded all, other scalars the last row's", async () => {
  const rows = [base(120, [10], [1], { knowable_utc: 121, recorded: true, version: 1 }), base(121, [10], [3], { knowable_utc: 125, recorded: false, version: 2 }), base(122, [10], [7], { step: 2 })];
  install(cellsScene({ rows }));
  const got = (await cellRows("&every=60")) as { rows: Record<string, unknown>[] };
  expect(got.rows.map(({ step, value }) => ({ step, value }))).toEqual([{ step: 1, value: [3] }, { step: 2, value: [7] }]);
  expect(got.rows[0]).toMatchObject({ knowable_utc: 125, recorded: false, version: 2 });
});

test("a column holding a stated row is stated, though its newest row was observed", async () => {
  const rows = [base(120, [10], [9], { knowable_utc: 120, recorded: false, stated: true }), base(150, [11], [1], { knowable_utc: 150, recorded: false, stated: false }), base(180, [10], [1], { knowable_utc: 180, recorded: false, stated: false })];
  install(cellsScene({ rows }));
  const got = (await cellRows("&every=60")) as { rows: Record<string, unknown>[] };
  expect(got.rows.map(({ knowable_utc, stated }) => ({ knowable_utc, stated }))).toEqual([{ knowable_utc: 150, stated: true }, { knowable_utc: 180, stated: false }]);
});

/** A plugin holding a `values` product and a product with no shape, beside `taji-orderflow`'s. */
const FLAT_PLUGIN = {
  id: "flat",
  products: [
    { product: "flat.levels", shape: "values", columns: [] },
    { product: "flat.raw", shape: null, columns: [] },
    { product: "flat.sums", shape: "values", columns: [{ name: "span_ms" }, { name: "buy", fold: "sum" }] },
  ],
};
const flatScene = (levels: Record<string, unknown>[], prints: Record<string, unknown>[] = []) =>
  scene({ tree: { ui: { stage: "paper" }, plugins: [HEAT_PLUGIN, FLAT_PLUGIN], "get/flat.levels": { rows: levels }, "get/flat.raw": { rows: [] }, "get/taji-orderflow.prints": { rows: prints }, "get/taji-orderflow.depth": { rows: [] } } });
const print = (ts: number, price: number, size: number, side: number | null, venue = "") => ({ ts_utc: Math.floor(ts), ts_ms: Math.round(ts * 1000), price, size, side, venue });

test("every sums a values product's fold = sum columns over the slice, and its span_ms is the step", async () => {
  const rows = [{ ts_utc: 120, span_ms: 1000, buy: 2, level: 1 }, { ts_utc: 130, span_ms: 1000, buy: 5, level: 2 }, { ts_utc: 180, span_ms: 1000, buy: 1, level: 3 }];
  install(scene({ tree: { ui: { stage: "paper" }, plugins: [HEAT_PLUGIN, FLAT_PLUGIN], "get/flat.sums": { rows } } }));
  const got = (await cellRows("&every=60", "flat.sums")) as unknown as { rows: Record<string, unknown>[] };
  expect(got.rows.map(({ ts_utc, span_ms, buy, level }) => ({ ts_utc, span_ms, buy, level }))).toEqual([
    { ts_utc: 120, span_ms: 60000, buy: 7, level: 2 },
    { ts_utc: 180, span_ms: 60000, buy: 1, level: 3 },
  ]);
});

test("every folds a values product to the slice's last row stamped at its start, the newest forming, seeded with the newest row before from", async () => {
  install(flatScene([{ ts_utc: 10, level: 1 }, { ts_utc: 121, level: 2 }, { ts_utc: 150, level: 3 }, { ts_utc: 200, level: 4 }, { ts_utc: 215, level: 5 }]));
  const read = async (words: string) => ((await cellRows(`&every=60${words}`, "flat.levels")) as unknown as { rows: Record<string, unknown>[] }).rows.map((row) => [row.ts_utc, row.level, Boolean(row.forming)]);
  expect(await read("&from=180")).toEqual([[120, 3, false], [180, 5, true]]);
  expect(await read("")).toEqual([[0, 1, false], [120, 3, false], [180, 5, true]]);
});

test("a layer's string column is served plain Utf8, the type the chart's layer reads take, not dictionary-encoded", async () => {
  const { DataType, tableFromIPC } = await import("apache-arrow");
  install(flatScene([{ ts_utc: 10, level: 1, label: "25 of 34 paths" }, { ts_utc: 121, level: 2, label: null }]));
  const answer = await mock.fetch("http://mock/get/flat.levels?symbols=future:ESZ26&every=60");
  const table = tableFromIPC(new Uint8Array(await answer.arrayBuffer()));
  expect(DataType.isUtf8(table.schema.fields.find((f) => f.name === "label")!.type)).toBe(true);
  expect(table.getChild("label")!.toArray()).toEqual(["25 of 34 paths", null]);
});

test("every folds a marks product to a row per price and side, size summed, closed slices only", async () => {
  // The mock closes a marks slice by its own `Date.now()`: pinned a half minute in, the slice of `open` is never closed.
  setSystemTime(new Date("2026-06-15T13:30:30Z"));
  const open = Math.floor(Date.now() / 60_000) * 60 + 5;
  install(flatScene([], [print(121, 10, 2, 1), print(130, 11, 1, 1, "a"), print(140, 10, 3, 1), print(150, 10, 4, -1), print(155, 11, 6, 1, "b"), print(200, 10, 7, 1), print(open, 10, 9, 1)]));
  const got = (await cellRows("&every=60", "prints").finally(() => setSystemTime())) as unknown as { status: number; rows: Record<string, unknown>[] };
  expect(got.status).toBe(200);
  expect(got.rows.map((row) => [row.ts_utc, row.price, row.side, row.size, row.venue, Boolean(row.forming)])).toEqual([
    [120, 10, -1, 4, "", false],
    [120, 10, 1, 5, "", false],
    [120, 11, 1, 7, "b", false],
    [180, 10, 1, 7, "", false],
  ]);
});

test("a marks group carries its members' stamps: the newest knowable_utc, recorded if all were, stated if any was", async () => {
  const stamped = (row: Record<string, unknown>, knowable_utc: number, recorded: boolean, stated: boolean) => ({ ...row, knowable_utc, recorded, stated });
  install(flatScene([], [stamped(print(121, 10, 2, 1), 190, false, true), stamped(print(130, 10, 1, 1), 131, true, false), stamped(print(200, 10, 7, 1), 201, true, false)]));
  const got = (await cellRows("&every=60&to=240", "prints")) as unknown as { rows: Record<string, unknown>[] };
  expect(got.rows.map((row) => [row.ts_utc, row.size, row.knowable_utc, row.recorded, row.stated])).toEqual([
    [120, 3, 190, false, true],
    [180, 7, 201, true, false],
  ]);
});

test("a stream with every sends a values slice forming and a marks slice once a later row closes it, never forming", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  install(flatScene([{ ts_utc: 10, level: 1 }]));
  const heard: { id: unknown; rows: Record<string, unknown>[] }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const header = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length)));
    const arrow = bytes.subarray(4 + length);
    heard.push({ id: header.id, rows: arrow.length > 0 ? tableFromIPC(arrow).toArray().map((row) => row.toJSON()) : [] });
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "v", product: "flat.levels", symbols: ["future:ESZ26"], every: 60 }));
  socket.send(JSON.stringify({ type: "stream", id: "m", product: "taji-orderflow.prints", symbols: ["future:ESZ26"], every: 60 }));
  await until(() => heard.length >= 2);
  heard.length = 0;
  const w = globalThis as unknown as { __product: (product: string, rows: Record<string, unknown>[]) => void };
  w.__product("flat.levels", [{ ts_utc: 240, level: 7 }, { ts_utc: 250, level: 8 }, { ts_utc: 300, level: 9 }]);
  w.__product("taji-orderflow.prints", [print(240, 10, 1, 1), print(250, 10, 2, 1), print(300, 10, 4, 1)]);
  await until(() => heard.length >= 2);
  expect(heard.map((one) => [one.id, one.rows.map((row) => [Number(row.ts_utc), row.level ?? Number(row.size), Boolean(row.forming)])])).toEqual([
    ["v", [[240, 8, false], [300, 9, true]]],
    ["m", [[240, 3, false]]],
  ]);
  // The held slice goes out with the push whose later row closes it.
  heard.length = 0;
  w.__product("taji-orderflow.prints", [print(360, 10, 5, 1)]);
  await until(() => heard.length >= 1);
  expect(heard.map((one) => [one.id, one.rows.map((row) => [Number(row.ts_utc), Number(row.size)])])).toEqual([["m", [[300, 4]]]]);
  socket.close();
});

test("a stream with every over a million prints answers its open slice", async () => {
  // A spread of the rows into one call fails past 300,000 in Chrome and 1,000,000 in Bun.
  const { tableFromIPC } = await import("apache-arrow");
  install(flatScene([], Array.from({ length: 1_000_000 }, (_, i) => print(i * 0.083, 10 + (i % 7), 1, 1))));
  const heard: { id: unknown; rows: number }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const header = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length)));
    const arrow = bytes.subarray(4 + length);
    if (header.type === "rows") heard.push({ id: header.id, rows: arrow.length > 0 ? tableFromIPC(arrow).numRows : 0 });
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "m", product: "taji-orderflow.prints", symbols: ["future:ESZ26"], every: 60 }));
  await until(() => heard.length > 0);
  expect(heard.map((one) => one.id)).toEqual(["m"]);
  socket.close();
});

test("every refuses a product with no shape, a column span over a cells one and a value off the 0.1 to 3600 s range, as the kernel", async () => {
  install(flatScene([]));
  expect(await cellRows("&every=60", "flat.raw")).toEqual({ status: 400, body: { error: "bad_ask", reason: "`every` folds a feature product's rows: `flat.raw` has no shape" } });
  install(cellsScene({ rows: BOOK }));
  expect(await cellRows("&every=0.5")).toEqual({ status: 400, body: { error: "bad_ask", reason: "every is under taji-orderflow.depth's column span of 1000 ms" } });
  for (const every of ["0.05", "3601", "1.2345", "x"]) expect(((await cellRows(`&every=${every}`)) as { status: number }).status).toBe(400);
});

test("every over more than 10,000 columns is 422 too_many_rows unless limit counts them", async () => {
  const spec = { ...HEAT_BASE, half: 1, from: 1_000_000, to: 1_000_000 + 10_001 };
  install(cellsScene({ rows: [], heat: spec }));
  expect(await cellRows("&every=1")).toEqual({ status: 422, body: { error: "too_many_rows", reason: "narrow from/to or raise every" } });
  expect(((await cellRows("&every=1&limit=5")) as { rows: unknown[] }).rows).toHaveLength(5);
});

test("a day's node carrying heat is read by making its rows for from/to, then folded as a stored read", async () => {
  const spec = { ...HEAT_BASE, from: 1_000_020, to: 1_000_400, gaps: [[1_000_180, 1_000_240] as [number, number]] };
  install(cellsScene({ rows: [], heat: spec }));
  const made = heatDepth(spec, 1_000_080, 1_000_320);
  expect(((await cellRows("&from=1000080&to=1000320")) as { rows: unknown[] }).rows).toHaveLength(made.length);
  const got = (await cellRows("&every=60&from=1000080&to=1000320")) as unknown as { rows: { ts_utc: number; span_ms: number; price: number[]; value: number[]; forming: boolean }[] };
  // The recorder was down to 1000240: the column from 1000200 holds only 1000240..1000259.
  expect(got.rows.map((row) => row.ts_utc)).toEqual([1_000_080, 1_000_140, 1_000_200, 1_000_260]);
  for (const row of got.rows) {
    const inside = made.filter((one) => one.ts_utc >= row.ts_utc && one.ts_utc < row.ts_utc + 60);
    const prices = [...new Set(inside.flatMap((one) => one.price))].sort((a, b) => a - b);
    expect(row.price).toEqual(prices);
    expect(row.value).toEqual(prices.map((p) => Math.max(...inside.flatMap((one) => (one.price.includes(p) ? [one.value[one.price.indexOf(p)]!] : [])))));
    expect(row.span_ms).toBe(60000);
  }
  // Recorded rows exist past the read's `to`: the newest column is final.
  expect(got.rows.map((row) => row.forming)).toEqual([false, false, false, false]);
  const open = (await cellRows("&every=60&from=1000320")) as unknown as { rows: { ts_utc: number; forming: boolean }[] };
  expect(open.rows.map((row) => [row.ts_utc, row.forming])).toEqual([[1_000_320, false], [1_000_380, true]]);
});

/** A plugin whose `cells` product sums `n` (a list) and `gap` (a scalar) over a slice and takes the max of `peak`. */
const FOOT_PLUGIN = {
  id: "foot",
  products: [{ product: "foot.cells", shape: "cells", columns: [{ name: "n", fold: "sum" }, { name: "gap", fold: "sum" }, { name: "peak" }] }],
};
const second = (t: number, price: number[], n: number[], gap?: number) => ({ ts_utc: t, ts_ms: t * 1000, span_ms: 1000, step: 1, price, n, peak: n, ...(gap === undefined ? {} : { gap }) });
const FOOT = [second(120, [10, 11], [1, 5], 2), second(121, [11, 12], [3, 2]), second(122, [10], [4], 1), second(180, [10, 11], [2, 2], 4)];
const footScene = (rows = FOOT) => scene({ tree: { ui: { stage: "paper" }, plugins: [FOOT_PLUGIN], "get/foot.cells": { rows } } });

test("a column declaring fold sum is summed per price and a scalar over the slice; the other columns keep the shape's max", async () => {
  install(footScene());
  const got = (await cellRows("&every=60", "foot.cells")) as { rows: Record<string, unknown>[] };
  expect(got.rows.map(({ ts_utc, price, n, peak, gap }) => ({ ts_utc, price, n, peak, gap }))).toEqual([
    { ts_utc: 120, price: [10, 11, 12], n: [5, 8, 2], peak: [4, 5, 2], gap: 3 },
    { ts_utc: 180, price: [10, 11], n: [2, 2], peak: [2, 2], gap: 4 },
  ]);
});

/** A `cells` product with `figures = "footprint"`, and its base rows' figure columns unfilled. */
const PRINTED_PLUGIN = { id: "print", products: [{ product: "print.cells", shape: "cells", figures: "footprint", columns: ["value", "buy", "sell"].map((name) => ({ name, fold: "sum" })) }] };
const printed = (t: number, buy: (number | null)[], sell: (number | null)[]) => ({ ts_utc: t, ts_ms: t * 1000, span_ms: 1000, step: 1, price: buy.map((_, i) => 100 + i), value: buy.map((b, i) => (b ?? 0) + (sell[i] ?? 0)), buy, sell, volume: null, delta: null, max_delta: null, min_delta: null, delta_at: null, poc: null });
const figuresOf = (rows: Record<string, unknown>[]) => rows.map(({ volume, delta, max_delta, min_delta }) => [volume, delta, max_delta, min_delta].map((v) => (v == null ? null : Number(v))));
const figured = async (rows: ReturnType<typeof printed>[]) => {
  install(scene({ tree: { ui: { stage: "paper" }, plugins: [PRINTED_PLUGIN], "get/print.cells": { rows } } }));
  return ((await cellRows("&timeframe=1m", "print.cells")) as { rows: Record<string, unknown>[] }).rows;
};

test("a figures product read on bars carries each slice's volume, delta and running-delta extremes", async () => {
  const rows = await figured([printed(120, [12, 3], [3, 2]), printed(121, [3, 2], [3, 2])]);
  expect(figuresOf(rows)).toEqual([[30, 10, 10, 0]]);
  expect(rows.map((row) => [row.delta_at ?? null, row.poc ?? null])).toEqual([[null, null]]);
});

test("a slice's max_delta and min_delta are its own running delta's extremes, the closed and the forming alike", async () => {
  expect(figuresOf(await figured([printed(120, [3], [0]), printed(121, [0], [6]), printed(180, [0], [1])]))).toEqual([[9, -3, 3, -3], [1, -1, 0, -1]]);
});

test("a null buy or sell counts 0 in a slice's delta, as the kernel's fold does", async () => {
  expect(figuresOf(await figured([printed(120, [null, 5], [2, null]), { ...printed(180, [null], [null]), value: [4] }]))).toEqual([[7, 3, 3, 0], [4, 0, 0, 0]]);
});

test("a slice with no traded size serves volume and delta null, its running-delta extremes 0, as the kernel's", async () => {
  expect(figuresOf(await figured([printed(120, [3], [1]), printed(180, [null], [null])]))).toEqual([[4, 2, 2, 0], [null, null, 0, 0]]);
});

test("a batch whose every slice has no traded size serves volume and delta as floats", async () => {
  const { tableFromIPC, DataType } = await import("apache-arrow");
  install(scene({ tree: { ui: { stage: "paper" }, plugins: [PRINTED_PLUGIN], "get/print.cells": { rows: [printed(120, [0], [0])] } } }));
  const answer = await mock.fetch("http://mock/get/print.cells?symbols=future:ESZ26&timeframe=1m");
  const table = tableFromIPC(new Uint8Array(await answer.arrayBuffer()));
  expect(["volume", "delta"].map((name) => DataType.isFloat(table.schema.fields.find((f) => f.name === name)!.type))).toEqual([true, true]);
});

test("a stream with timeframe frames a figures product's open bar with its figures, and a pushed batch too", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  install(scene({ tree: { ui: { stage: "paper" }, plugins: [PRINTED_PLUGIN], "get/print.cells": { rows: [printed(120, [4], [1])] } } }));
  const heard: Record<string, unknown>[][] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const arrow = bytes.subarray(4 + new DataView(bytes.buffer).getUint32(0, true));
    if (arrow.length > 0) heard.push(tableFromIPC(arrow).toArray().map((row) => row.toJSON()));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "f", product: "print.cells", symbols: ["future:ESZ26"], timeframe: "1m" }));
  await until(() => heard.length === 1);
  (globalThis as unknown as { __product: (product: string, rows: Record<string, unknown>[]) => void }).__product("print.cells", [printed(240, [0], [2])]);
  await until(() => heard.length === 2);
  expect(heard.map(figuresOf)).toEqual([[[5, 3, 3, 0]], [[2, -2, 0, -2]]]);
  socket.close();
});

test("timeframe=1m folds as every=60, its slices the UTC grid of the timeframe, widening from and to to whole bars", async () => {
  install(footScene());
  const every = await cellRows("&every=60", "foot.cells");
  expect(await cellRows("&timeframe=1m", "foot.cells")).toEqual(every);
  const part = (await cellRows("&timeframe=1m&from=150&to=181", "foot.cells")) as { rows: Record<string, unknown>[] };
  expect(part.rows.map((row) => [row.ts_utc, row.span_ms, row.n])).toEqual([[120, 60000, [5, 8, 2]], [180, 60000, [2, 2]]]);
  const wide = (await cellRows("&timeframe=2m", "foot.cells")) as { rows: Record<string, unknown>[] };
  expect(wide.rows.map((row) => [row.ts_utc, row.span_ms, row.n])).toEqual([[120, 120000, [7, 10, 2]]]);
});

test("timeframe refuses a daily bar and an ask holding every too", async () => {
  install(footScene());
  for (const words of ["&timeframe=D", "&timeframe=W", "&timeframe=x", "&timeframe=1m&every=60"]) expect(((await cellRows(words, "foot.cells")) as { status: number }).status).toBe(400);
});

test("a stream with timeframe frames the open bar summed and forming, and so does a pushed batch", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  install(footScene());
  const heard: { id: unknown; rows: Record<string, unknown>[] }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const arrow = bytes.subarray(4 + length);
    heard.push({ id: JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))).id, rows: arrow.length > 0 ? tableFromIPC(arrow).toArray().map((row) => row.toJSON()) : [] });
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "f", product: "foot.cells", symbols: ["future:ESZ26"], timeframe: "1m" }));
  await until(() => heard.some((one) => one.id === "f"));
  const shown = (rows: Record<string, unknown>[]) => rows.map((row) => [Number(row.ts_utc), Boolean(row.forming), Array.from(row.n as ArrayLike<number>).map(Number)]);
  expect(shown(heard.find((one) => one.id === "f")!.rows)).toEqual([[180, true, [2, 2]]]);
  heard.length = 0;
  (globalThis as unknown as { __product: (product: string, rows: Record<string, unknown>[]) => void }).__product("foot.cells", [second(240, [10], [3]), second(241, [10, 11], [4, 1])]);
  await until(() => heard.some((one) => one.id === "f"));
  expect(shown(heard.find((one) => one.id === "f")!.rows)).toEqual([[240, true, [7, 1]]]);
  socket.close();
});

test("a stream with every frames the open column forming, and refuses where the read does", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  install(scene({ tree: { ui: { stage: "paper" }, plugins: [HEAT_PLUGIN, FLAT_PLUGIN], "get/taji-orderflow.depth": { rows: BOOK }, "get/flat.raw": { rows: [] } } }));
  const heard: { header: Record<string, unknown>; rows: Record<string, unknown>[] }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const arrow = bytes.subarray(4 + length);
    heard.push({ header: JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))), rows: arrow.length > 0 ? tableFromIPC(arrow).toArray().map((row) => row.toJSON()) : [] });
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "c1", product: "taji-orderflow.depth", symbols: ["future:ESZ26"], every: 60 }));
  socket.send(JSON.stringify({ type: "stream", id: "c2", product: "flat.raw", symbols: ["future:ESZ26"], every: "60" }));
  await until(() => heard.some((one) => one.header.id === "c1") && heard.some((one) => one.header.id === "c2"));
  const open = heard.find((one) => one.header.id === "c1")!;
  expect(open.header.type).toBe("rows");
  expect(open.rows.map((row) => [Number(row.ts_utc), Boolean(row.forming)])).toEqual([[180, true]]);
  expect(heard.find((one) => one.header.id === "c2")!.header).toMatchObject({ type: "error", status: 400, error: { error: "bad_ask" } });
  socket.close();
});

test("__product frames pushed rows to every open stream of the product: folded forming for an every stream, as they are for another, to no other product", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  install(cellsScene({ rows: BOOK }));
  const heard: { id: unknown; history: unknown; rows: Record<string, unknown>[] }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const header = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length)));
    const arrow = bytes.subarray(4 + length);
    heard.push({ id: header.id, history: header.history, rows: arrow.length > 0 ? tableFromIPC(arrow).toArray().map((row) => row.toJSON()) : [] });
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "c1", product: "taji-orderflow.depth", symbols: ["future:ESZ26"], every: 60 }));
  socket.send(JSON.stringify({ type: "stream", id: "c2", product: "taji-orderflow.prints", symbols: ["future:ESZ26"] }));
  await until(() => heard.some((one) => one.id === "c1") && heard.some((one) => one.id === "c2"));
  heard.length = 0;
  const w = globalThis as unknown as { __product: (product: string, rows: Record<string, unknown>[]) => void };
  w.__product("taji-orderflow.depth", [base(240, [10], [7]), base(241, [10, 11], [9, 1])]);
  w.__product("taji-orderflow.prints", [{ ts_utc: 240, ts_ms: 240500, price: 10, size: 3, side: 1 }]);
  await until(() => heard.some((one) => one.id === "c2"));
  // Frames come in the order pushed: a c2 frame for the depth push would stand between these two.
  expect(heard.map((one) => [one.id, one.history, one.rows.map((row) => (one.id === "c1" ? [Number(row.ts_utc), Boolean(row.forming), Array.from(row.value as ArrayLike<number>).map(Number)] : Number(row.size)))])).toEqual([
    ["c1", false, [[240, true, [9, 1]]]],
    ["c2", false, [3]],
  ]);
  socket.close();
});

test("a read after __product serves the pushed rows, past a heat node's span as on a stored node", async () => {
  install(cellsScene({ rows: [], heat: { ...HEAT_BASE, half: 1, from: 1_000_000, to: 1_000_060 } }));
  const w = globalThis as unknown as { __product: (product: string, rows: Record<string, unknown>[]) => void };
  w.__product("taji-orderflow.depth", [base(1_000_060, [10], [7])]);
  w.__product("taji-orderflow.prints", [{ ts_utc: 1_000_061, ts_ms: 1_000_061_500, price: 10, size: 3, side: 1 }]);
  expect(((await cellRows("&from=1000059")) as { rows: Record<string, unknown>[] }).rows.map((row) => Number(row.ts_utc))).toEqual([1_000_059, 1_000_060]);
  const prints = (await (await mock.fetch("http://mock/get/taji-orderflow.prints?symbols=future:ESZ26")).json()) as { rows: { size: number }[] };
  expect(prints.rows.map((row) => row.size)).toEqual([3]);
});

const et = (iso: string) => Date.parse(`${iso}-04:00`) / 1000;
/** Two 2026 June sessions of `foot.cells`, and a row before the second's open. */
const DAYS = [second(et("2026-06-15T09:30:00"), [10], [1]), second(et("2026-06-15T16:14:59"), [11], [2]), second(et("2026-06-16T08:00:00"), [10], [50]), second(et("2026-06-16T09:30:00"), [10], [3]), second(et("2026-06-16T10:00:00"), [10], [4])];
const sliced = async (words: string) => ((await cellRows(words, "foot.cells")) as { rows: Record<string, unknown>[] }).rows.map((row) => [row.ts_utc, row.span_ms, row.price, row.n]);

test("grid=session folds each session's rows to one slice, reading whole sessions; a future's whole tape its Globex day", async () => {
  install(footScene(DAYS));
  const regular = [
    [et("2026-06-15T09:30:00"), 24_300_000, [10, 11], [1, 2]],
    [et("2026-06-16T09:30:00"), 24_300_000, [10], [7]],
  ];
  expect(await sliced("&grid=session&session=regular&row=1&imbalance=3&imbalance_min=1&stack=3")).toEqual(regular);
  // A span inside a session reads it from its open to its close.
  expect(await sliced(`&grid=session&session=regular&from=${et("2026-06-16T09:45:00")}&to=${et("2026-06-16T09:46:00")}`)).toEqual(regular.slice(1));
  // A future's default session is its whole tape, cut into Globex days from 18:00 ET as the kernel's.
  expect(await sliced("&grid=session")).toEqual([
    [et("2026-06-14T18:00:00"), 86_400_000, [10, 11], [1, 2]],
    [et("2026-06-15T18:00:00"), 86_400_000, [10], [57]],
  ]);
});

test("grid=range is one slice over a read's [from, to), 7 days at most", async () => {
  install(footScene());
  expect(await sliced("&grid=range&from=121&to=180")).toEqual([[121, 59_000, [10, 11, 12], [4, 3, 2]]]);
  expect(await cellRows("&grid=range&to=180", "foot.cells")).toMatchObject({ status: 400, body: { error: "bad_ask" } });
  expect(await cellRows(`&grid=range&from=0&to=${7 * 86_400 + 1}`, "foot.cells")).toEqual({ status: 422, body: { error: "too_many_rows", reason: "grid=range spans 7 days at most: narrow from/to" } });
});

test("a fold takes one of every, timeframe and grid, every seconds alone and grid session or range, refused as the kernel's (`wire/data.rs` step_of)", async () => {
  install(footScene());
  const refused = async (words: string) => ((await cellRows(words, "foot.cells")) as { body: { error?: string; reason?: string } }).body;
  expect(await refused("&every=session")).toEqual({ error: "bad_ask", reason: "every is seconds to the millisecond, 0.1 to 3600: not `session`" });
  expect(await refused("&grid=day&from=0")).toEqual({ error: "bad_ask", reason: "grid is `session` or `range`: not `day`" });
  expect(await refused("&every=60&grid=session")).toEqual({ error: "bad_ask", reason: "a fold takes one of `every`, `timeframe` and `grid`: not `every` and `grid`" });
  expect(await refused("&timeframe=1m&grid=range&from=0")).toEqual({ error: "bad_ask", reason: "a fold takes one of `every`, `timeframe` and `grid`: not `timeframe` and `grid`" });
  expect(await refused("&every=60&timeframe=1m")).toEqual({ error: "bad_ask", reason: "a fold takes one of `every`, `timeframe` and `grid`: not `every` and `timeframe`" });
});

test("a stream with grid=session frames the newest session forming, and so does a pushed batch; grid=range and every=session are refused", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  install(footScene(DAYS));
  const heard: { header: Record<string, unknown>; rows: Record<string, unknown>[] }[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const arrow = bytes.subarray(4 + length);
    heard.push({ header: JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))), rows: arrow.length > 0 ? tableFromIPC(arrow).toArray().map((row) => row.toJSON()) : [] });
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "s", product: "foot.cells", symbols: ["future:ESZ26"], grid: "session", session: "regular" }));
  socket.send(JSON.stringify({ type: "stream", id: "r", product: "foot.cells", symbols: ["future:ESZ26"], grid: "range" }));
  socket.send(JSON.stringify({ type: "stream", id: "e", product: "foot.cells", symbols: ["future:ESZ26"], every: "session" }));
  await until(() => ["s", "r", "e"].every((id) => heard.some((one) => one.header.id === id)));
  const shown = (rows: Record<string, unknown>[]) => rows.map((row) => [Number(row.ts_utc), Boolean(row.forming), Array.from(row.n as ArrayLike<number>).map(Number)]);
  expect(heard.find((one) => one.header.id === "r")!.header).toMatchObject({ type: "error", status: 400, error: { error: "bad_ask", reason: "grid=range folds a read's from and to: a stream takes every, timeframe or grid=session" } });
  expect(heard.find((one) => one.header.id === "e")!.header).toMatchObject({ type: "error", status: 400, error: { error: "bad_ask", reason: "every is seconds to the millisecond, 0.1 to 3600: not `session`" } });
  expect(shown(heard.find((one) => one.header.id === "s")!.rows)).toEqual([[et("2026-06-16T09:30:00"), true, [7]]]);
  heard.length = 0;
  (globalThis as unknown as { __product: (product: string, rows: Record<string, unknown>[]) => void }).__product("foot.cells", [second(et("2026-06-17T09:30:00"), [10], [5]), second(et("2026-06-17T09:31:00"), [10], [1])]);
  await until(() => heard.some((one) => one.header.id === "s"));
  expect(shown(heard.find((one) => one.header.id === "s")!.rows)).toEqual([[et("2026-06-17T09:30:00"), true, [6]]]);
  socket.close();
});

test("a future's calendar is its root's, `ext_*` its Globex day, an index's one session to 16:10, as the kernel's (`wire/tests.rs`)", async () => {
  install(scene({}));
  const day = async (ask: string) => {
    const body = (await (await mock.fetch(`http://mock/read/calendar/${ask}`)).json()) as { calendar: string; sessions: Record<string, unknown>[] };
    return { calendar: body.calendar, ...body.sessions[0] };
  };
  expect(await day("future?from=2024-11-25&to=2024-11-25")).toMatchObject({ calendar: "cme-equity-index-futures", ext_open_utc: 1_732_489_200, ext_close_utc: 1_732_572_000 });
  // Tue 2026-09-15 16:15 EDT, the regular close of ES and of crude.
  expect(await day("future?from=2026-09-15&to=2026-09-15&root=ES")).toMatchObject({ open_utc: 1_789_479_000, close_utc: 1_789_503_300 });
  expect(await day("future?from=2026-09-15&to=2026-09-15&root=CL")).toMatchObject({ close_utc: 1_789_503_300, ext_close_utc: 1_789_506_000 });
  expect(await day("future?from=2026-09-15&to=2026-09-15&root=ZC")).toMatchObject({ calendar: "cme-grains", close_utc: 1_789_496_400, ext_open_utc: 1_789_430_400 });
  expect(await day("future?from=2026-09-15&to=2026-09-15&root=LE")).toMatchObject({ calendar: "cme-livestock", open_utc: 1_789_479_000, close_utc: 1_789_495_500, ext_open_utc: null, ext_close_utc: null });
  expect(await day("future?from=2026-09-14&to=2026-09-14&root=BTC")).toMatchObject({ calendar: "cme-crypto", ext_open_utc: 1_789_160_520, ext_close_utc: 1_789_419_600 });
  expect(await day("equity?from=2024-11-25&to=2024-11-25")).toMatchObject({ calendar: "us-equities" });
  // An index closes 16:10 EST.
  expect(await day("index?from=2024-11-25&to=2024-11-25")).toMatchObject({ calendar: "us-equities", close_utc: 1_732_569_000, ext_open_utc: null, ext_close_utc: null });
  // An option's `root` is its own, one session, no extended hours.
  expect(await day("option?from=2024-11-25&to=2024-11-25&root=SPY&expiry=2024-12-20")).toMatchObject({ calendar: "us-equities", ext_open_utc: null, ext_close_utc: null });
});

test("a pair's calendar is a 400, as the kernel's (`wire/calendar.rs`), unless a root names one", async () => {
  install(scene({}));
  for (const cls of ["forex", "crypto"]) {
    const answer = await mock.fetch(`http://mock/read/calendar/${cls}?from=2024-11-25&to=2024-11-25`);
    expect(answer.status).toBe(400);
    expect(await answer.json()).toMatchObject({ error: "bad_ask", reason: `${cls} trades continuously` });
  }
  // A `root` names its own calendar whatever the class but an option.
  const rooted = await mock.fetch("http://mock/read/calendar/forex?from=2026-09-15&to=2026-09-15&root=ZC");
  expect(rooted.status).toBe(200);
  expect(await rooted.json()).toMatchObject({ calendar: "cme-grains" });
});

/** ES 30m bars on the Globex tape, 09:30 ET 2026-06-15 to 18:30 ET (the 17:00 to 18:00 halt takes none), a volume of 1 each. */
function esScene(timeframe = "30m", step = 1800) {
  const [view, bars] = ["desk/d1/chart/1/view", "desk/d1/chart/1/series"];
  const from = Date.parse("2026-06-15T13:30:00Z") / 1000;
  const rows = [];
  for (let t = from; t <= Date.parse("2026-06-15T22:30:00Z") / 1000; t += step) {
    if (t >= Date.parse("2026-06-15T21:00:00Z") / 1000 && t < Date.parse("2026-06-15T22:00:00Z") / 1000) continue;
    rows.push({ t, o: 1, h: 2, l: 0.5, c: 1.5, v: 1 });
  }
  return { rows, tree: { ui: { stage: "paper" }, [view]: { symbol: "future:ESZ26", timeframe }, [bars]: { rows, instrument: { class: "future", facts: { ticks: [] } } } } };
}

/**
 * The `start_dt` stamps (UTC seconds) of every rows frame the stream `id` is answered with, once its status or error
 * arrives. `held`: the stream is not answered until `then` has run, or ever without one; where no answer comes, a quotes
 * `get` asked after it stands for the end: its frame comes after any the stream's own ask framed.
 */
async function heardStarts(ask: Record<string, unknown>, then?: () => void | Promise<void>, held = false): Promise<number[]> {
  const { tableFromIPC } = await import("apache-arrow");
  const starts: number[] = [];
  const seen = new Set<string>();
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const header = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length)));
    seen.add(`${header.type} ${header.id}`);
    if (header.type !== "rows" || header.id !== ask.id) return;
    for (const row of tableFromIPC(bytes.subarray(4 + length))) starts.push(Number(row.start_dt) / 1000);
  };
  const answered = () => seen.has(`status ${ask.id}`) || seen.has(`error ${ask.id}`);
  const flushed = async () => {
    socket.send(JSON.stringify({ type: "get", id: "flush", product: "quotes", query: "symbols=equity:SPY" }));
    await until(() => seen.has("rows flush"));
    seen.delete("rows flush");
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", product: "bars", symbols: ["future:ESZ26"], ...ask }));
  await (held ? flushed() : until(answered));
  if (then) {
    starts.length = 0;
    seen.clear();
    await then();
    await (held ? until(answered) : flushed());
  }
  socket.close();
  return starts;
}

test("a future's regular 30m stream is cut to 09:30-16:15 ET and ends on the 16:00 bar; absent and extended hold the whole Globex tape", async () => {
  const shut = new Date("2026-06-15T20:00:00Z").getTime() / 1000;
  install(scene(esScene()));
  const regular = await heardStarts({ id: "r", timeframe: "30m", session: "regular" });
  expect([regular[0], regular.at(-1), regular.length]).toEqual([Date.parse("2026-06-15T13:30:00Z") / 1000, shut, 14]);
  const whole = await heardStarts({ id: "e", timeframe: "30m", session: "extended" });
  expect([whole.at(-1), whole.length]).toEqual([Date.parse("2026-06-15T22:30:00Z") / 1000, 17]);
  expect((await heardStarts({ id: "a", timeframe: "30m" })).length).toBe(17);
});

test("a stock's 5m stream is cut to its session: regular holds no minute before 09:30 ET, extended starts 04:00, 24h holds the whole tape", async () => {
  const [view, bars] = ["desk/d1/chart/1/view", "desk/d1/chart/1/series"];
  const at = (iso: string) => Date.parse(iso) / 1000;
  // SPY 5m, 22:00 ET the evening before to 20:00 ET on 2026-06-15.
  const rows = Array.from({ length: 264 }, (_, i) => ({ t: at("2026-06-15T02:00:00Z") + i * 300, o: 1, h: 2, l: 0.5, c: 1.5, v: 1 }));
  install(scene({ tree: { ui: { stage: "paper" }, [view]: { symbol: "equity:SPY", timeframe: "5m" }, [bars]: { rows, instrument: { class: "equity", facts: { ticks: [] } } } } }));
  const heard = (session: string) => heardStarts({ id: session, symbols: ["equity:SPY"], timeframe: "5m", session });
  const regular = await heard("regular");
  expect([regular[0], regular.at(-1), regular.length]).toEqual([at("2026-06-15T13:30:00Z"), at("2026-06-15T19:55:00Z"), 78]);
  const extended = await heard("extended");
  expect([extended[0], extended.at(-1), extended.length]).toEqual([at("2026-06-15T08:00:00Z"), at("2026-06-15T23:55:00Z"), 192]);
  expect((await heard("24h")).length).toBe(rows.length);
});

test("a future's regular view folds 5m rows from 09:30: 30m ends on a short 16:00 bar, 1h on 15:30, 4h is 09:30 and 13:30", async () => {
  const { rthRows } = await import("./kernel");
  const { rows } = esScene("5m", 300);
  const clock = (bars: { t: number }[]) => bars.map((bar) => new Date((bar.t - 4 * 3600) * 1000).toISOString().slice(11, 16));
  const half = rthRows(rows, "30m");
  expect([clock(half).slice(0, 2), clock(half).slice(-2), half.at(-1)!.v, half.length]).toEqual([["09:30", "10:00"], ["15:30", "16:00"], 3, 14]);
  const hour = rthRows(rows, "1h");
  expect([clock(hour), hour.at(-1)!.v]).toEqual([["09:30", "10:30", "11:30", "12:30", "13:30", "14:30", "15:30"], 9]);
  expect(clock(rthRows(rows, "4h"))).toEqual(["09:30", "13:30"]);
  // Daily and above are no intraday view, left whole.
  expect(rthRows(rows, "D")).toBe(rows);
});

test("the fake kernel's prev_close is the close of the trading day before the newest bar's, by the view, as the kernel's", async () => {
  const { prevCloseOf } = await import("./fold");
  // 5m rows Monday 2026-06-15 15:50 to Tuesday 10:00 ET, each closing at its UTC hour and minute (1550 for 19:50Z).
  const rows = Array.from({ length: (Date.parse("2026-06-16T14:00Z") - Date.parse("2026-06-15T19:50Z")) / 300_000 + 1 }, (_, i) => {
    const t = Date.parse("2026-06-15T19:50Z") / 1000 + i * 300;
    const c = Number(new Date(t * 1000).toISOString().slice(11, 16).replace(":", ""));
    return { t, o: c, h: c, l: c, c, v: 1 };
  });
  const upTo = (iso: string) => rows.filter((row) => row.t <= Date.parse(iso) / 1000);
  expect(prevCloseOf(rows, "5m", "equity", "regular")).toBe("1955");
  expect(prevCloseOf(upTo("2026-06-16T00:55Z"), "5m", "equity", "24h")).toBe("1955");
  expect(prevCloseOf(upTo("2026-06-16T00:55Z"), "5m", "equity", "regular")).toBeNull();
  expect(prevCloseOf(upTo("2026-06-15T23:00Z"), "5m", "future", "extended")).toBe("2155");
  expect(prevCloseOf(upTo("2026-06-16T00:00Z"), "5m", "crypto", null)).toBe("2355");
  expect(prevCloseOf(rows, "5m", "forex", null)).toBeNull();
  expect(prevCloseOf(rows, "D", "equity", "regular")).toBeNull();
});

test("a future's coverage serves regular and extended, its view reads extended until a pick and keeps one", async () => {
  const [view] = ["desk/d1/chart/1/view"];
  install(scene({ ...esScene(), tree: { ...esScene().tree, "data/coverage/future": { class: "future", rows: [{ product: "bars", granularity: "1m", from: null, sources: [{ source: "tradestation", from: null, rolling_days: null, adjustment: null, total_return: false, history: "range" }], extend: [] }] } } }));
  const lanes = (await (await mock.fetch("http://mock/read/data/coverage/future")).json()) as { rows: { sources: { sessions?: string[] }[] }[] };
  expect(lanes.rows[0]!.sources.map((one) => one.sessions)).toEqual([["regular", "extended"]]);
  expect(await (await mock.fetch(`http://mock/read/${view}`)).json()).toMatchObject({ session: "extended" });
  await mock.fetch("http://mock/verb/desk/d1/chart/1/set_view", { method: "POST", body: JSON.stringify({ session: "regular" }) });
  expect(await (await mock.fetch(`http://mock/read/${view}`)).json()).toMatchObject({ session: "regular" });
});

test("set_view refuses 24h on a future as the kernel does, keeping the prior pick; a stock takes it", async () => {
  const view = "desk/d1/chart/1/view";
  const pick = (session: string) => mock.fetch("http://mock/verb/desk/d1/chart/1/set_view", { method: "POST", body: JSON.stringify({ session }) });
  install(scene(esScene()));
  expect((await pick("regular")).status).toBe(200);
  const refused = await pick("24h");
  expect([refused.status, await refused.json()]).toEqual([400, { error: "bad_ask", reason: "session: a future's bars take regular (RTH) or extended (its Globex session)" }]);
  expect(await (await mock.fetch(`http://mock/read/${view}`)).json()).toMatchObject({ session: "regular" });
  install(scene({ tree: { ui: { stage: "paper" }, [view]: { symbol: "equity:AAPL", timeframe: "5m" }, "desk/d1/chart/1/series": { rows: [], instrument: { class: "equity", facts: { ticks: [] } } } } }));
  expect((await pick("24h")).status).toBe(200);
});

test("a chart takes its session on its first read and holds it: another chart's pick leaves it, a chart first read after opens on the pick, a future's pick leaves stocks", async () => {
  const bars = (cls: string) => ({ rows: [], instrument: { class: cls, facts: { ticks: [] } } });
  const view = (n: number) => `desk/d1/chart/${n}/view`;
  const tree: Record<string, unknown> = { ui: { stage: "paper" } };
  for (const n of [1, 2, 3]) Object.assign(tree, { [view(n)]: { symbol: "equity:AAPL", timeframe: "5m" }, [`desk/d1/chart/${n}/series`]: bars("equity") });
  Object.assign(tree, { [view(4)]: { symbol: "future:ESZ26", timeframe: "5m" }, "desk/d1/chart/4/series": bars("future") });
  install(scene({ tree }));
  const served = async (n: number) => ((await (await mock.fetch(`http://mock/read/${view(n)}`)).json()) as { session: string }).session;
  const pick = (n: number, session: string) => mock.fetch(`http://mock/verb/desk/d1/chart/${n}/set_view`, { method: "POST", body: JSON.stringify({ session }) });
  const kept = async () => (await (await mock.fetch("http://mock/read/ui/settings")).json()) as Record<string, unknown>;
  // The settings outlive an install (the tab's session storage): start with no choice, as a fresh state dir has.
  for (const key of ["chart.session.equity", "chart.session.future"]) await mock.fetch("http://mock/verb/ui/settings/set", { method: "POST", body: JSON.stringify({ key, value: null }) });
  expect([await served(1), await served(2), await served(4)]).toEqual(["regular", "regular", "extended"]);
  await pick(1, "24h");
  expect((await kept())["chart.session.equity"]).toBe("24h");
  expect([await served(1), await served(2)]).toEqual(["24h", "regular"]);
  expect(await served(3)).toBe("24h");
  await pick(4, "regular");
  expect(await served(3)).toBe("24h");
  expect([(await kept())["chart.session.future"], await served(4)]).toEqual(["regular", "regular"]);
});

test("a bars stream naming no session is the kernel's 400 for an equity and served for a future", async () => {
  const heard: Record<string, unknown>[] = [];
  install(scene(esScene()));
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + new DataView(bytes.buffer).getUint32(0, true)))));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "e", product: "bars", symbols: ["equity:SPY"], timeframe: "5m" }));
  socket.send(JSON.stringify({ type: "stream", id: "f", product: "bars", symbols: ["future:ESZ26"], timeframe: "30m" }));
  await until(() => heard.some((one) => one.id === "e") && heard.some((one) => one.id === "f"));
  expect(heard.find((one) => one.id === "e")).toMatchObject({ type: "error", status: 400, error: { error: "bad_ask", reason: expect.stringContaining("session: required") } });
  expect(heard.find((one) => one.id === "f")?.type).toBe("rows");
  socket.close();
});

test("a live frame on a future's RTH wire lands on the 09:30-anchored bucket, and one outside RTH is not framed", async () => {
  const at = (iso: string) => Date.parse(iso) / 1000;
  const frame = (iso: string) => ({ symbol: "ESZ26", timeframe: "1h", t: at(iso), o: 1, h: 2, l: 0.5, c: 1.5, v: 1, closed: false });
  install(scene(esScene("1h", 3600)));
  const heard = await heardStarts({ id: "l", timeframe: "1h", session: "regular" }, () => {
    mock.__bar(frame("2026-06-15T14:00:00Z"));
    mock.__bar(frame("2026-06-15T20:00:00Z"));
    mock.__bar(frame("2026-06-15T21:00:00Z"));
  });
  expect(heard).toEqual([at("2026-06-15T13:30:00Z"), at("2026-06-15T19:30:00Z")]);
});

test("a live bar opening the next trade date resends the status's prev_close before it, as the kernel does", async () => {
  const at = (iso: string) => Date.parse(iso) / 1000;
  const { tree } = esScene();
  const bars = "desk/d1/chart/1/series";
  // Monday 2026-06-15 09:30 to 16:30 ET, each 30m row closing at its index: the 18:00 ET bar opens Tuesday's trade date.
  const rows = Array.from({ length: 15 }, (_, i) => ({ t: at("2026-06-15T13:30:00Z") + i * 1800, o: i, h: i, l: i, c: i, v: 1 }));
  install(scene({ tree: { ...tree, [bars]: { ...(tree[bars] as object), rows } } }));
  const heard: Record<string, unknown>[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + new DataView(bytes.buffer).getUint32(0, true)))));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "l", product: "bars", symbols: ["future:ESZ26"], timeframe: "30m", session: "extended" }));
  await until(() => heard.some((one) => one.type === "status"));
  expect(heard.findLast((one) => one.type === "status")).toMatchObject({ prev_close: null });
  heard.length = 0;
  mock.__bar({ symbol: "ESZ26", timeframe: "30m", t: at("2026-06-15T22:00:00Z"), o: 20, h: 20, l: 20, c: 20, v: 1, closed: false });
  await until(() => heard.length >= 2);
  expect(heard.map((one) => [one.type, one.prev_close])).toEqual([
    ["status", "14"],
    ["rows", undefined],
  ]);
  socket.close();
});

test("a future's view serves extended for a pick outside its two sessions, a 24h carried from a stock", async () => {
  const view = "desk/d1/chart/1/view";
  const tree = esScene().tree;
  install(scene({ tree: { ...tree, [view]: { ...(tree[view] as object), session: "24h" } } }));
  expect(await (await mock.fetch(`http://mock/read/${view}`)).json()).toMatchObject({ session: "extended" });
});

test("chart-es-sessions: ESZ26's coverage serves both views, and the pane's timeframe and session swap its folded rows and session-anchored VWAP", async () => {
  const es = SCENES.find((one) => one.id === "chart-es-sessions");
  expect(es).toBeDefined();
  install(es!);
  const lanes = (await (await mock.fetch("http://mock/read/data/coverage/future")).json()) as { rows: { product: string; granularity: string | null; sources: { sessions?: string[] }[] }[] };
  const bars1m = lanes.rows.find((row) => row.product === "bars" && row.granularity === "1m")!;
  expect(bars1m.sources.length).toBeGreaterThan(0);
  expect(bars1m.sources.flatMap((one) => one.sessions ?? [])).toEqual(["regular", "extended"]);
  const chart = Object.keys(es!.tree).find((key) => /\/chart\/1\/series$/.test(key))!.replace(/\/series$/, "");
  const post = (verb: string, body: object) => mock.fetch(`http://mock/verb/${chart}/${verb}`, { method: "POST", body: JSON.stringify(body) });
  const held = () => {
    const node = (mock as unknown as { __tree: Record<string, { rows: { t: number; h: number; l: number; c: number }[]; indicators: { name: string; v: (number | null)[] }[] }> }).__tree[`${chart}/series`]!;
    return { rows: node.rows, vwap: node.indicators.find((one) => one.name === "vwap")!.v };
  };
  const at = (iso: string) => Date.parse(iso) / 1000;
  const hlc3 = (row: { h: number; l: number; c: number }) => (row.h + row.l + row.c) / 3;
  // The Globex tape, 5m, Sun 18:00 ET to Tue 17:00 ET: the halt absent.
  expect([held().rows[0]!.t, held().rows.at(-1)!.t, held().rows.length]).toEqual([at("2026-09-27T22:00:00Z"), at("2026-09-29T20:55:00Z"), 552]);
  expect(held().rows.some((row) => row.t >= at("2026-09-28T21:00:00Z") && row.t < at("2026-09-28T22:00:00Z"))).toBe(false);
  await post("set_timeframe", { timeframe: "30m" });
  // ETH 30m ends on the 16:30 bar, and its VWAP restarts at the 18:00 open.
  expect(held().rows.at(-1)!.t).toBe(at("2026-09-29T20:30:00Z"));
  const open = held().rows.findIndex((row) => row.t === at("2026-09-28T22:00:00Z"));
  expect(held().vwap[open]).toBeCloseTo(hlc3(held().rows[open]!), 6);
  expect(held().vwap[open - 1]).not.toBeCloseTo(hlc3(held().rows[open - 1]!), 6);
  await post("set_view", { session: "regular" });
  // RTH 30m: 09:30 to the short 16:00 bar each day, VWAP restarting at each 09:30.
  const rth = held();
  expect([rth.rows[0]!.t, rth.rows.at(-1)!.t, rth.rows.length]).toEqual([at("2026-09-28T13:30:00Z"), at("2026-09-29T20:00:00Z"), 28]);
  expect(rth.vwap[14]).toBeCloseTo(hlc3(rth.rows[14]!), 6);
  expect(rth.vwap[13]).not.toBeCloseTo(hlc3(rth.rows[13]!), 6);
  // The 4h views: RTH 09:30 and 13:30, ETH from 18:00.
  await post("set_timeframe", { timeframe: "4h" });
  expect(held().rows.slice(0, 3).map((row) => row.t)).toEqual([at("2026-09-28T13:30:00Z"), at("2026-09-28T17:30:00Z"), at("2026-09-29T13:30:00Z")]);
  await post("set_view", { session: "extended" });
  expect(held().rows.slice(0, 3).map((row) => row.t)).toEqual([at("2026-09-27T22:00:00Z"), at("2026-09-28T02:00:00Z"), at("2026-09-28T06:00:00Z")]);
});

test("a bars stream for a timeframe the pane has not been switched to yet is answered from the scene's bars: the window streams it before its set_timeframe lands", async () => {
  install(SCENES.find((one) => one.id === "chart-es-sessions")!);
  const at = (iso: string) => Date.parse(iso) / 1000;
  const eth = await heardStarts({ id: "e", timeframe: "30m", session: "extended" });
  expect([eth.length > 0, eth.at(-1)]).toEqual([true, at("2026-09-29T20:30:00Z")]);
  const rth = await heardStarts({ id: "r", timeframe: "1h", session: "regular" });
  expect(rth.slice(0, 2)).toEqual([at("2026-09-28T13:30:00Z"), at("2026-09-28T14:30:00Z")]);
  expect(rth.at(-1)).toBe(at("2026-09-29T19:30:00Z"));
});

test("a bars stream asking a session the pane has not been switched back to yet is answered in that session: the window streams it before its set_view lands", async () => {
  const es = SCENES.find((one) => one.id === "chart-es-sessions")!;
  install(es);
  const chart = Object.keys(es.tree).find((key) => /\/chart\/1\/series$/.test(key))!.replace(/\/series$/, "");
  await mock.fetch(`http://mock/verb/${chart}/set_timeframe`, { method: "POST", body: JSON.stringify({ timeframe: "4h" }) });
  await mock.fetch(`http://mock/verb/${chart}/set_view`, { method: "POST", body: JSON.stringify({ session: "regular" }) });
  const rth = await heardStarts({ id: "r", timeframe: "4h", session: "regular" });
  const eth = await heardStarts({ id: "e", timeframe: "4h", session: "extended" });
  expect([rth.length, eth.length > rth.length, eth[0]]).toEqual([4, true, Date.parse("2026-09-27T22:00:00Z") / 1000]);
});

test("a bars stream for a timeframe the scene's view does not show waits for its set_timeframe, then is answered: a warm rung is not served at mount", async () => {
  const hour = esScene("1h", 3600).tree["desk/d1/chart/1/series"];
  install(scene({ ...esScene(), timeframes: { "1h": hour as never } }));
  expect(await heardStarts({ id: "w", timeframe: "1h", session: "extended" }, undefined, true)).toEqual([]);
  const heard = await heardStarts({ id: "w", timeframe: "1h", session: "extended" }, async () => void (await mock.fetch("http://mock/verb/desk/d1/chart/1/set_timeframe", { method: "POST", body: JSON.stringify({ timeframe: "1h" }) })), true);
  expect(heard.length).toBeGreaterThan(0);
  expect((await heardStarts({ id: "s", timeframe: "1h", session: "extended" })).length).toBe(heard.length);
});

test("a regular stream that waited for its set_timeframe is cut to regular hours: the hours are read off the bars it is answered from", async () => {
  const hour = esScene("1h", 3600).tree["desk/d1/chart/1/series"];
  install(scene({ ...esScene(), timeframes: { "1h": hour as never } }));
  const heard = await heardStarts({ id: "w", timeframe: "1h", session: "regular" }, async () => void (await mock.fetch("http://mock/verb/desk/d1/chart/1/set_timeframe", { method: "POST", body: JSON.stringify({ timeframe: "1h" }) })), true);
  expect([heard.length > 0, Math.max(...heard) < Date.parse("2026-06-15T20:00:00Z") / 1000]).toEqual([true, true]);
});

test("a future's extended wire reports its session extended in the status, and its regular one regular", async () => {
  install(scene(esScene()));
  const heard: Record<string, unknown>[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + new DataView(bytes.buffer).getUint32(0, true)))));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  for (const [id, session] of [["e", "extended"], ["n", undefined], ["r", "regular"]] as const)
    socket.send(JSON.stringify({ type: "stream", id, product: "bars", symbols: ["future:ESZ26"], timeframe: "30m", ...(session ? { session } : {}) }));
  await until(() => ["e", "n", "r"].every((id) => heard.some((one) => one.type === "status" && one.id === id)));
  socket.close();
  expect(["e", "n", "r"].map((id) => heard.find((one) => one.type === "status" && one.id === id)?.session)).toEqual(["extended", "extended", "regular"]);
});

test("a seat scene's place names the staged ticket's rev, as the kernel's door refuses one stale or missing", async () => {
  const post = async (path: string, body: unknown) => {
    const answer = await mock.fetch(`http://mock/verb/trading/taji_sim/${path}`, { method: "POST", body: JSON.stringify(body) });
    return [answer.status, await answer.json()] as const;
  };
  install(scene({ id: "seat-rev", seat: true }));
  const stage = { symbol: "equity:AMD", price: "10.00", spot: "10.10", side: "buy" };
  const [, first] = await post("draft/stage", { ...stage, qty: "2" });
  const [, second] = await post("draft/stage", { ...stage, qty: "3" });
  expect(first.rev).not.toBe(second.rev);
  expect(await post("draft/place", { rev: first.rev })).toEqual([409, { error: "stale_draft", reason: "the draft changed since it was read; nothing placed" }]);
  expect(await post("draft/place", {})).toEqual([400, { error: "bad_ask", reason: "draft/place names the draft's rev" }]);
  expect((await post("draft/place", { rev: second.rev }))[0]).toBe(202);
});

test("a future's seat is priced on its bars' tick and multiplier, and an edit that leaves the side keeps the agent's actor", async () => {
  const post = async (path: string, body: unknown) => {
    const answer = await mock.fetch(`http://mock/verb/trading/tt/${path}`, { method: "POST", body: JSON.stringify(body) });
    return [answer.status, await answer.json()] as const;
  };
  const actor = { chip: "PROPOSAL · agent", rationale: "", verbatim: "The agent stages through the same catalog your click uses; sending waits for you or an approval.", origin: [] };
  const pairs = [{ take: "21410.00", stop: "21495.00", qty: "1" }];
  const draft = { rev: "r0", symbol: "future:NQZ26", price: "21478.00", spot: "21472.00", qty: "1", side: "Sell", order_type: "limit", trail: null, pairs, risk_budget: null, notional: null, tif: "DAY", session: "regular", object: null, replaces: null };
  const tree = {
    ...scene({}).tree,
    "desk/d1/chart/1/series": { rows: [], instrument: { item: "future:NQZ26", class: "future", facts: { multiplier: "20", ticks: [{ from: "0", increment: "0.25" }] } } },
    "trading/tt/draft": draft,
    "trading/tt/ticket": { staged: true, rev: "r0", header: "NQZ26 · Sell limit", class: "Future", actor },
  };
  install(scene({ id: "seat-future", seat: true, tree }));
  const ticket = () => mock.fetch("http://mock/read/trading/tt/ticket").then((answer) => answer.json());
  const stat = (face: { stats: { label: string; value: string }[] }, label: string) => face.stats.find((one) => one.label === label)?.value;
  const [status] = await post("draft/edit", { pairs: [{ take: "21420.00", stop: "21495.00" }], rev: "r0" });
  expect(status).toBe(200);
  const edited = await ticket();
  expect([stat(edited, "Risk to stop"), stat(edited, "Reward to take"), edited.class, edited.actor]).toEqual(["$340.00", "$1,160.00", "Future", actor]);
  expect(edited.stats.map((one: { label: string }) => one.label)).toEqual(["Quantity", "Risk to stop", "Reward to take", "R multiple"]);
  expect([stat(edited, "Quantity"), edited.disposition.note]).toEqual(["1 contract", "1 contract, nothing refuses it"]);
  await post("draft/edit", { side: "sell", rev: edited.rev });
  expect((await ticket()).actor).toBeNull();
  await post("draft/stage", { symbol: "future:NQZ26", side: "sell", qty: 1, price: "21478.00", spot: "21472.00", order_type: "limit", pairs: [{ take: "21410.00", stop: "21495.00" }] });
  const staged = await ticket();
  expect([stat(staged, "Risk to stop"), staged.actor]).toEqual(["$340.00", null]);
});

test("the compare verb answers the idea five ways, the future the best EV per $1, and logs an acted row; a stage naming it serves actor.instruments and the route's costs", async () => {
  const { SITE_TRADE } = await import("./scenes");
  const kept = SCENES.find((one) => one.id === "site-trade-kept")!;
  const post = async (path: string, body: unknown) => {
    const answer = await mock.fetch(`http://mock/verb/${path}`, { method: "POST", body: JSON.stringify(body) });
    return [answer.status, await answer.json()] as const;
  };
  install({ ...kept, id: "trade-compare", tree: { ...kept.tree } });
  const desk = (kept.tree[""] as { active: string }).active;
  const [status, compared] = await post(`desk/${desk}/instruments/compare`, SITE_TRADE.ask);
  expect(status).toBe(200);
  expect(compared.rows.map((row: { label: string }) => row.label)).toEqual(["NQZ26 · 1 future", "MNQZ26 · 10 micros", "QQQ · short 820 shares", "QQQ 0DTE put spread ×3", "Event · NDX under 21,450 at close ×600"]);
  const evs = compared.rows.map((row: { ev_per_usd: string | null }) => row.ev_per_usd);
  expect(evs.slice(0, 4).every((ev: string | null) => ev !== null)).toBe(true);
  expect(evs[4]).toBeNull();
  expect(compared.rows[4].why).toBe("no linked provider quotes event contracts");
  expect(Math.max(...evs.slice(0, 4).map(Number))).toBe(Number(evs[0]));
  expect(compared.rows[0].costs).toBe("7.50");
  const events = await mock.fetch("http://mock/read/events").then((answer) => answer.json());
  expect(events.rows.at(-1)).toMatchObject({ kind: "acted", title: "compare instruments", who: "agent", desk });
  expect((await post(`desk/${desk}/instruments/compare`, { ...SITE_TRADE.ask, study: "nope" }))[0]).toBe(404);
  const account = SITE_TRADE.account;
  expect(await post(`trading/${account}/draft/stage`, { ...SITE_TRADE.stage, compare: "cmp-9" })).toEqual([400, { error: "bad_ask", reason: "no compare cmp-9: compare again" }]);
  expect((await post(`trading/${account}/draft/stage`, { ...SITE_TRADE.stage, compare: compared.id }))[0]).toBe(200);
  const ticket = await mock.fetch(`http://mock/read/trading/${account}/ticket`).then((answer) => answer.json());
  expect(ticket.actor.instruments).toMatchObject({ id: compared.id, staged: 0 });
  const chosen = ticket.route.rows.find((row: { verdict: string }) => row.verdict === "chosen");
  expect([ticket.route.account, chosen.cost.all_in, chosen.cost.slippage]).toEqual([account, "7.50", { points: "0.2000", usd: "4.00" }]);
  expect(ticket.route.rows.filter((row: { verdict: string }) => row.verdict === "skipped").every((row: { cost: unknown }) => row.cost === null)).toBe(true);
});

test("a one-click act is the kernel's 409 one_click_off unless the served taji.trading holds one_click: true; a confirmed send passes", async () => {
  const post = async (path: string, body: unknown) => {
    const answer = await mock.fetch(`http://mock/verb/${path}`, { method: "POST", body: JSON.stringify(body) });
    return [answer.status, await answer.json()] as const;
  };
  const refusal = [409, { error: "one_click_off", reason: "One-click trading is off: confirm the order, or turn it on in the chart's settings" }] as const;
  for (const trading of [undefined, { one_click: false }, { one_click: "true" }]) {
    install(scene({ id: `one-click-${JSON.stringify(trading)}`, settings: trading === undefined ? {} : { "taji.trading": trading } }));
    for (const verb of ["draft/place", "orders/o1/cancel", "orders/o1/reprice", "positions/AMD/close", "positions/AMD/reverse"]) expect(await post(`trading/taji_sim/${verb}`, { one_click: true })).toEqual(refusal);
    expect(await post("trading/taji_sim/draft/place", { one_click: null })).toEqual(refusal);
    for (const body of [{}, { one_click: false }]) expect((await post("trading/taji_sim/draft/place", body))[0]).toBe(200);
    expect((await post("link/prefer", { kind: "routing", value: "auto", one_click: true }))[0]).toBe(200);
  }
  install(scene({ id: "one-click-on", settings: { "taji.trading": { one_click: true } } }));
  expect((await post("trading/taji_sim/draft/place", { one_click: true }))[0]).toBe(200);
});

test("a scene with an unseated source answers 501 not_served with its reason on unread data products", async () => {
  const reason = "yahoo is not running: no Python: empty";
  install(scene({ id: "unseated-kernel", tree: { ui: { stage: "paper" }, "data/coverage": { classes: ["equity"], data: [{ provider: "yahoo", class: "equity", linked: false, unseated: reason }], execution: [] } } }));
  for (const path of ["get/quotes?symbols=equity:AAPL", "get/details?symbols=equity:AAPL", "get/earnings?symbols=equity:AAPL"]) {
    const answer = await mock.fetch(`http://mock/${path}`);
    expect(answer.status).toBe(501);
    expect(await answer.json()).toMatchObject({ error: "not_served", reason, skipped: [{ provider: "yahoo", reason }] });
  }
});

test("a chain the scene holds none for: the seeded SPY and QQQ's synthetic rows, an unseated source's 501 not_served", async () => {
  const { tableFromIPC } = await import("apache-arrow");
  const { chainFromArrow } = await import("@taji/plugin/state/data");
  install(scene({}));
  for (const symbol of ["SPY", "QQQ"]) {
    const answer = await mock.fetch(`http://mock/get/chains?symbols=equity:${symbol}&strikes=0`);
    expect(answer.status).toBe(200);
    const body = chainFromArrow(tableFromIPC(new Uint8Array(await answer.arrayBuffer())), `equity:${symbol}`);
    expect(body.expiries.length).toBeGreaterThan(0);
    expect(Number(body.spot)).toBeGreaterThan(0);
  }
  const reason = "yahoo is not running: no Python: empty";
  install(scene({ id: "unseated-chain", tree: { ui: { stage: "paper" }, "data/coverage": { classes: ["equity"], data: [{ provider: "yahoo", class: "equity", linked: false, unseated: reason }], execution: [] } } }));
  const answer = await mock.fetch("http://mock/get/chains?symbols=equity:SPY&strikes=0");
  expect(answer.status).toBe(501);
  expect(await answer.json()).toMatchObject({ error: "not_served", product: "chains", reason });
});

test("agent/start in the fake kernel answers the kernel contract", async () => {
  install(scene({ id: "agent-start-contract" }));
  const post = async (body: unknown) => {
    const answer = await mock.fetch("http://mock/verb/agent/start", { method: "POST", body: JSON.stringify(body) });
    return [answer.status, await answer.json()] as const;
  };
  expect(await post({ agent: "codex", desk: "d1" })).toEqual([200, { session: "d1-codex", agent: "codex", edit: null, images: true, config: [] }]);
  expect((await post({ agent: "antigravity", desk: "d1", new: true }))[1]).toEqual({ session: "d1-new", agent: "antigravity", edit: null, images: false, config: [] });
  expect((await post({ agent: "bogus", desk: "d1" }))[0]).toBe(400);
  expect((await post({ agent: "claude", desk: "" }))[0]).toBe(400);
});

test("frame uses one price source for AAPL so quotes agree with the chart's bars", async () => {
  install(SCENES.find((one) => one.id === "frame")!);
  const socket = new mock.WebSocket("ws://mock/ws/market");
  const arrows: Uint8Array[] = [];
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    const length = new DataView(bytes.buffer).getUint32(0, true);
    const header = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))) as { type?: string };
    if (header.type === "rows") arrows.push(bytes.subarray(4 + length));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "q1", product: "quotes", symbols: ["equity:AAPL"] }));
  await Promise.resolve();
  const { tableFromIPC } = await import("apache-arrow");
  const { decimalString } = await import("../../../packages/kit/state/arrow");
  const table = tableFromIPC(arrows[0]!);
  expect(decimalString(table.getChild("last")?.get(0))).toBe("185.22");
  socket.close();
});

test("layout verbs: focus_pane, add_pane, move_pane, resize, close_pane, popup and their refusals", async () => {
  const path = "desk/d1/layout";
  const post = async (verb: string, body: unknown) => {
    const answer = await mock.fetch(`http://mock/verb/${path}/${verb}`, { method: "POST", body: JSON.stringify(body) });
    return [answer.status, await answer.json()] as const;
  };
  const read = () => (page.__tree as Record<string, import("@taji/kit/shell/layout").LayoutNode>)[path]!;

  // Start empty; add_pane makes root, then splits right, then tabs.
  install(scene({ id: "layout-verbs", focus: true }));
  const live = await liveSocket();
  expect((await post("add_pane", { kind: "chart", symbol: "equity:AAPL", timeframe: "5m" }))[0]).toBe(200);
  expect(read().layout).toEqual({ kind: "tree", value: { root: { stack: { panes: [1], active: 1 } }, focused: 1 } });
  expect(read().chart_pane_id).toBe(1);

  expect((await post("add_pane", { kind: "ladder", anchor_pane_id: 1, position: "right" }))[0]).toBe(200);
  expect(read().layout).toEqual({
    kind: "tree",
    value: { root: { split: { id: 3, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, focused: 2 },
  });
  expect((await post("add_pane", { kind: "watchlist", anchor_pane_id: 2, position: "tab" }))[0]).toBe(200);
  expect(read().layout).toEqual({
    kind: "tree",
    value: { root: { split: { id: 3, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2, 4], active: 4 } } } }, focused: 4 },
  });

  // focus_pane updates focused + active tab, and chart_pane_id when chart.
  expect((await post("focus_pane", { pane_id: 2 }))[0]).toBe(200);
  expect(read().layout).toEqual({
    kind: "tree",
    value: { root: { split: { id: 3, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2, 4], active: 2 } } } }, focused: 2 },
  });
  expect((await post("focus_pane", { pane_id: 99 }))[0]).toBe(404);
  expect((await post("add_pane", { kind: "ladder", anchor_pane_id: 99 }))[0]).toBe(404);

  // resize clamps to MIN 3 and refuses unknown split.
  expect((await post("resize", { split: 3, at: 1 }))[0]).toBe(200);
  expect((read().layout as { kind: "tree"; value: import("@taji/kit/shell/layout").Tree }).value.root).toMatchObject({ split: { id: 3, at: 3 } });
  expect((await post("resize", { split: 99, at: 12 }))[0]).toBe(404);

  // 409 no_room on a 3-line stack.
  const [noRoomStatus, noRoomBody] = await post("add_pane", { kind: "chart", anchor_pane_id: 1, position: "left" });
  expect(noRoomStatus).toBe(409);
  expect((noRoomBody as { error: string }).error).toBe("no_room");

  // move_pane: self-tab is a no-op; moving 4 below 1 splits 1's stack; moving 2 collapses [2] and takes split 3.
  expect((await post("move_pane", { pane_id: 2, anchor_pane_id: 4, position: "tab" }))[0]).toBe(200);
  expect((await post("resize", { split: 3, at: 12 }))[0]).toBe(200);
  expect((await post("move_pane", { pane_id: 4, anchor_pane_id: 1, position: "below" }))[0]).toBe(200);
  expect((await post("move_pane", { pane_id: 99, anchor_pane_id: 1, position: "left" }))[0]).toBe(404);

  // popup: opens new, answers same kind, refuses another kind with 409 popup_open, focuses existing in tree.
  const [popOpen, popOpenBody] = await post("popup", { kind: "book" });
  expect(popOpen).toBe(200);
  const popId = (popOpenBody as { pane_ids: number[] }).pane_ids[0]!;
  expect(read().popup).toBe(popId);
  expect(await post("popup", { kind: "book" })).toEqual([200, { node: path, pane_ids: [popId] }]);
  const [popBusy, popBusyBody] = await post("popup", { kind: "options" });
  expect(popBusy).toBe(409);
  expect((popBusyBody as { error: string }).error).toBe("popup_open");
  expect(await post("popup", { kind: "watchlist" })).toEqual([200, { node: path, pane_ids: [4] }]);
  expect(read().layout).toMatchObject({ kind: "tree", value: { focused: 4 } });

  // move_pane from popup into tree clears popup.
  expect((await post("move_pane", { pane_id: popId, anchor_pane_id: 4, position: "tab" }))[0]).toBe(200);
  expect(read().popup).toBeNull();

  // close_pane repoints chart_pane_id and leaves empty when last pane closes.
  expect((await post("close_pane", { pane_id: 1 }))[0]).toBe(200);
  expect(read().chart_pane_id).toBeNull();
  for (const id of [2, 4, popId]) expect((await post("close_pane", { pane_id: id }))[0]).toBe(200);
  expect(read().layout).toEqual({ kind: "empty" });
  expect((await post("close_pane", { pane_id: 1 }))[0]).toBe(404);

  // scene.answers override wins even with focus: true.
  install(scene({ id: "layout-answers", focus: true, answers: { [`${path}/focus_pane`]: { status: 409, body: { error: "declined", reason: "no" } } } }));
  expect(await post("focus_pane", { pane_id: 1 })).toEqual([409, { error: "declined", reason: "no" }]);

  const framed = () => live.heard.slice(1).some((one) => Array.isArray(one.paths) && one.paths.some((p: { path: string }) => p.path === path));
  await until(framed);
  expect(framed()).toBe(true);
  live.socket.close();
});

test("a second start in flight is refused 409 starting", async () => {
  const start = (desk: string) => mock.fetch("http://mock/verb/agent/start", { method: "POST", body: JSON.stringify({ agent: "codex", desk }) });
  install(scene({ id: "agent-start-guard" }));
  const [first, second] = await Promise.all([start("d1"), start("d2")]);
  expect([first.status, await first.json()]).toEqual([200, { session: "d1-codex", agent: "codex", edit: null, images: true, config: [] }]);
  expect([second.status, await second.json()]).toEqual([409, { error: "starting", reason: "An Agent chat is already starting." }]);
  const third = await start("d2");
  expect([third.status, await third.json()]).toEqual([200, { session: "d2-codex", agent: "codex", edit: null, images: true, config: [] }]);
  // A scene's preset answer also overlaps across a macrotask and holds the guard.
  install(scene({ id: "agent-start-guard-preset", answers: { "agent/start": { status: 200, body: { session: "s1", agent: "claude", config: [] } } } }));
  const [a, b] = await Promise.all([start("d1"), start("d2")]);
  expect([a.status, b.status, await b.json()]).toEqual([200, 409, { error: "starting", reason: "An Agent chat is already starting." }]);
});

test("a prompt frames only its session", async () => {
  install(scene({ id: "agent-per-session", tree: { ui: { stage: "paper" }, "agent/adapters": [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }] }, agent: [["done", { stopReason: "end_turn" }]] }));
  const { heard, socket } = agentSocket();
  socket.send(JSON.stringify({ type: "subscribe", id: "w1", agent: "s1" }));
  socket.send(JSON.stringify({ type: "subscribe", id: "w2", agent: "s2" }));
  await until(() => heard.length > 0);
  heard.length = 0;
  const post = (verb: string, body: unknown) => mock.fetch(`http://mock/verb/agent/${verb}`, { method: "POST", body: JSON.stringify(body) });
  await post("prompt", { session: "s1", text: "hi" });
  await post("prompt", { session: "s1", text: "steer", when: "now" });
  const queued = (await (await post("prompt", { session: "s1", text: "later", when: "next" })).json()) as { id: string };
  await post("unqueue", { session: "s1", id: queued.id });
  await post("answer", { session: "s1", id: "c1", choice: "ok" });
  await until(() => heard.length >= 6);
  expect(heard.map((one) => `${one.id} ${one.event}`)).toEqual(["w1 prompt", "w1 done", "w1 prompt", "w1 queue", "w1 queue", "w1 answered"]);
  socket.close();
});

test("__agent frames at once, keeps each frame for a later subscription, and moves the session's hand", async () => {
  const a: [string, unknown] = ["prompt", { text: "A", mentions: [] }];
  const b: [string, unknown] = ["prompt", { text: "B", mentions: [] }];
  const done: [string, unknown] = ["done", { stopReason: "end_turn" }];
  const at = scene({
    id: "agent-kept",
    tree: { ui: { stage: "paper" }, "agent/adapters": [{ id: "codex", name: "Codex", installed: true, why: null, last: false }, { id: "claude", name: "Claude Code", installed: true, why: null, last: true }] },
    chats: { d: { session: "s", frames: [a] } },
  });
  install(at);
  const live = await liveSocket();
  const agent = page.__agent as (session: string, frames: [string, unknown][]) => void;
  const hands = async () => ((await (await mock.fetch("http://mock/read/agent")).json()) as { hands: unknown[] }).hands;
  agent("s", [b]);
  expect(await hands()).toEqual([{ session: "s", agent: "claude", name: "Claude Code", state: "working", why: null, last: null, flow: null }]);
  await until(() => live.heard.length >= 2);
  expect((live.heard[1] as { paths: { path: string }[] }).paths.map(({ path }) => path)).toEqual(["agent"]);
  agent("s", [done]);
  expect(await hands()).toEqual([{ session: "s", agent: "claude", name: "Claude Code", state: "done", why: null, last: null, flow: null }]);
  const { heard, socket } = agentSocket();
  socket.send(JSON.stringify({ type: "subscribe", id: "w1", agent: "s" }));
  await until(() => heard.length >= 5);
  expect(heard.slice(1).map((one) => `${one.event} ${one.data?.text ?? ""}`.trim())).toEqual(["prompt A", "prompt B", "done", "replayed"]);
  expect(at.chats!.d!.frames).toEqual([a]);
  socket.close();
  live.socket.close();
});

/** A scene holding chat `s` on desk `d`, framed `frames`, its hand in `state`, as the kernel answers `agent/prompt`. */
const chatScene = (id: string, state: string, more: Partial<Scene> = {}) =>
  scene({
    id,
    tree: { ui: { stage: "paper" }, "agent/adapters": [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }] },
    chats: { d: { session: "s", frames: [["prompt", { text: "A", mentions: [], images: [] }]] } },
    hands: [{ session: "s", agent: "claude", name: "Claude Code", state, why: null, last: null, flow: null }] as Scene["hands"],
    ...more,
  });
const prompt = (body: Record<string, unknown>) => mock.fetch("http://mock/verb/agent/prompt", { method: "POST", body: JSON.stringify({ session: "s", ...body }) });

test("a next prompt on an idle chat is echoed as the kernel runs it: kept, heard by a later subscription, the hand working", async () => {
  const at = chatScene("agent-next-idle", "done");
  install(at);
  expect((await prompt({ text: "B", when: "next" })).status).toBe(200);
  const { heard, socket } = agentSocket();
  socket.send(JSON.stringify({ type: "subscribe", id: "w1", agent: "s" }));
  await until(() => heard.length >= 4);
  expect(heard.slice(1).map(({ event, data }) => [event, data])).toEqual([
    ["prompt", { text: "A", mentions: [], images: [] }],
    ["prompt", { text: "B", mentions: [], images: [] }],
    ["replayed", {}],
  ]);
  const hands = ((await (await mock.fetch("http://mock/read/agent")).json()) as { hands: { session: string; state: string }[] }).hands;
  expect(hands.map(({ session, state }) => `${session} ${state}`)).toEqual(["s working"]);
  expect(at.chats!.d!.frames).toEqual([["prompt", { text: "A", mentions: [], images: [] }]]);
  socket.close();
});

test("a next prompt on a working chat is queued, not echoed", async () => {
  install(chatScene("agent-next-working", "working"));
  const { heard, socket } = agentSocket();
  socket.send(JSON.stringify({ type: "subscribe", id: "w1", agent: "s" }));
  await until(() => heard.length >= 2);
  heard.length = 0;
  expect((await prompt({ text: "C", when: "next" })).status).toBe(200);
  await until(() => heard.length >= 1);
  await turn();
  expect(heard.map(({ event }) => event)).toEqual(["queue"]);
  socket.close();
});

test("a prompt answered with a done leaves the hand done, heard as a changed agent", async () => {
  install(chatScene("agent-answer-done", "done", { agent: [["done", { stopReason: "end_turn" }]] }));
  const live = await liveSocket();
  await prompt({ text: "B" });
  const hands = ((await (await mock.fetch("http://mock/read/agent")).json()) as { hands: { session: string; state: string }[] }).hands;
  expect(hands.map(({ session, state }) => `${session} ${state}`)).toEqual(["s done"]);
  await until(() => live.heard.some((one) => (one as { paths?: { path: string }[] }).paths?.some(({ path }) => path === "agent")));
  live.socket.close();
});

test("a paced answer is kept as it is framed: a subscription opened mid-stream hears each frame once", async () => {
  const text = { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "one two three four five six seven" } };
  install(chatScene("agent-paced", "done", { chats: {}, agent: [["update", { update: text }], ["done", { stopReason: "end_turn" }]] }));
  page.__agentPace = 40;
  try {
    const first = agentSocket();
    first.socket.send(JSON.stringify({ type: "subscribe", id: "w1", agent: "s" }));
    await until(() => first.heard.length >= 2);
    await prompt({ text: "B" });
    await until(() => first.heard.length >= 5);
    const second = agentSocket();
    second.socket.send(JSON.stringify({ type: "subscribe", id: "w2", agent: "s" }));
    // The last paced frame is the seventh heard: no timer is left, only what it queued.
    await until(() => first.heard.length >= 7);
    await turn();
    const frames = (one: typeof first) => one.heard.filter(({ type, event }) => type === "agent" && event !== "replayed").map(({ event, data }) => [event, data]);
    expect(frames(first)).toHaveLength(5);
    expect(frames(second)).toEqual(frames(first));
    first.socket.close();
    second.socket.close();
  } finally {
    page.__agentPace = undefined;
  }
});

test("agentBridge stubs ask and asked", async () => {
  install(scene({ id: "agent-bridge-stubs", popout: true }));
  const bridge = (page.taji as { agent: { ask: () => Promise<void>; asked: () => () => void; close: (dock: boolean) => Promise<void>; on: (hear: (docked: boolean) => void) => () => void } }).agent;
  const docked: boolean[] = [];
  const stopOn = bridge.on((value) => void docked.push(value));
  const stopAsked = bridge.asked();
  expect(typeof stopAsked).toBe("function");
  stopAsked();
  await bridge.ask();
  await bridge.close(true);
  await until(() => docked.length > 0);
  expect(docked).toEqual([true]);
  stopOn();
});

test("mock kernel serves /plugin/<id>/shader/<word>, /layer/<name> and /ui/<name>.js", async () => {
  const mod = { wrapper: "fn layer_shade() {}", module: "struct ShadeIn {}\nfn shade(in: ShadeIn) -> vec4f { return in.base; }\n", row: ["net"], style: ["opacity"] };
  const err = "line 3: loops are not allowed";
  const js = "/* packed builder */";
  install(
    scene({
      id: "plugin-layer-routes",
      tree: {
        ui: { stage: "paper" },
        "plugin/gexy/shader/walls": mod,
        "plugin/gexy/shader/looped": err,
        "plugin/gexy/ui/walls.js": js,
      },
    }),
  );

  // Shader 200 JSON, 422 text/plain, 404.
  const ok = await mock.fetch("https://mock/plugin/gexy/shader/walls");
  expect([ok.status, ok.headers.get("content-type"), ok.headers.get("cache-control"), ok.headers.get("content-security-policy")]).toEqual([200, "application/json", "no-store", null]);
  expect(await ok.json()).toEqual(mod);

  const bad = await mock.fetch("https://mock/plugin/gexy/shader/looped");
  expect([bad.status, bad.headers.get("content-type"), bad.headers.get("cache-control"), await bad.text()]).toEqual([422, "text/plain", "no-store", err]);

  for (const miss of ["/plugin/gexy/shader/plain", "/plugin/gexy/shader/", "/plugin/gexy/shader/walls/", "/plugin/nobody/shader/walls"]) {
    const r = await mock.fetch(`https://mock${miss}`);
    expect([r.status, r.headers.get("cache-control"), r.headers.get("content-security-policy")]).toEqual([404, "no-store", null]);
  }

  // Layer document and builder script under the layer CSP.
  const csp = "sandbox allow-scripts; default-src 'none'; script-src https://mock/plugin/gexy/ui/walls.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors https://mock";
  const doc = await mock.fetch("https://mock/plugin/gexy/layer/walls");
  expect([doc.status, doc.headers.get("content-type"), doc.headers.get("cache-control"), doc.headers.get("x-content-type-options"), doc.headers.get("content-security-policy")]).toEqual([
    200,
    "text/html; charset=utf-8",
    "no-store",
    "nosniff",
    csp,
  ]);
  expect(await doc.text()).toBe('<!doctype html><html lang="en"><head><meta charset="utf-8"></head><body><script src="/plugin/gexy/ui/walls.js"></script></body></html>');

  const k = "0a".repeat(32);
  const keyed = await mock.fetch(`https://mock/plugin/gexy/layer/walls?gl=1&key=${k}`);
  expect(await keyed.text()).toContain(`src="/plugin/gexy/ui/walls.js?key=${k}"`);
  expect(keyed.headers.get("content-security-policy")).not.toContain(k);
  const odd = await mock.fetch(`https://mock/plugin/gexy/layer/walls?key=${k.toUpperCase()}`);
  expect(await odd.text()).not.toContain("?key=");

  const script = await mock.fetch("https://mock/plugin/gexy/ui/walls.js");
  expect([script.status, script.headers.get("content-type"), script.headers.get("cache-control"), script.headers.get("x-content-type-options"), script.headers.get("content-security-policy"), await script.text()]).toEqual([
    200,
    "text/javascript",
    "no-store",
    "nosniff",
    csp,
    js,
  ]);

  for (const miss of ["/plugin/gexy/layer/other", "/plugin/gexy/layer/index", "/plugin/gexy/layer/walls/", "/plugin/gexy/layer/", "/plugin/gexy/ui/other.js", "/plugin/gexy/ui/index.js", "/plugin/nobody/layer/walls"]) {
    const r = await mock.fetch(`https://mock${miss}`);
    expect([r.status, r.headers.get("cache-control"), r.headers.get("content-security-policy")]).toEqual([404, "no-store", null]);
  }
});

// The cold pack and prod build run before the test, as a shared prod build does elsewhere: inside it, a loaded runner passed its 60 s.
describe("a packed stub builder", () => {
  let root: string;
  let packedJs: string;
  let served: Awaited<ReturnType<typeof serveProd>>;
  beforeAll(async () => {
    root = mkdtempSync(join(tmpdir(), "taji-stub-layer-"));
    const pluginDir = join(root, "stub");
    const packedDir = join(root, "packed");
    mkdirSync(join(pluginDir, "ui"), { recursive: true });
    mkdirSync(packedDir, { recursive: true });
    writeFileSync(
      join(pluginDir, "taji-plugin.toml"),
      'id = "stub"\nname = "Stub"\nversion = "0.1.0"\ntaji = ">=0.4, <0.5"\n[[ui.layers]]\nid = "stub.box"\nlabel = "Box"\nproduct = "stub.rows"\nrenderer = "ui/stub.js"\n',
    );
    writeFileSync(
      join(pluginDir, "ui", "stub.ts"),
      [
        'import { defineLayer } from "@taji/plugin/layer";',
        "export default defineLayer({",
        "  build: ({ view, tokens }) => ({",
        "    rects: {",
        "      x0: new Float64Array([view.x0]),",
        "      x1: new Float64Array([view.x1]),",
        "      y0: new Float64Array([view.y0]),",
        "      y1: new Float64Array([view.y1]),",
        "      rgba: new Uint32Array([tokens.accent]),",
        "      row: new Uint32Array([0]),",
        "    },",
        "  }),",
        "});",
        "",
      ].join("\n"),
    );

    const packScript = fileURLToPath(new URL("../../pack.ts", import.meta.url));
    const repoRoot = fileURLToPath(new URL("../../..", import.meta.url));
    const packed = Bun.spawnSync(["bun", "run", packScript, pluginDir, "--out", packedDir], { cwd: repoRoot });
    expect(packed.exitCode, packed.stderr.toString()).toBe(0);
    packedJs = readFileSync(join(packedDir, "stub.js"), "utf8");
    served = await serveProd(undefined, [], { plugins: { stub: packedDir } });
  });
  afterAll(async () => {
    await served?.close();
    rmSync(root, { recursive: true, force: true });
  });

  test("prod server serves a packed stub builder under the layer CSP and its rect arrives through the frame", async () => {
    const origin = new URL(served.base).origin;
    const csp = `sandbox allow-scripts; default-src 'none'; script-src ${origin}/plugin/stub/ui/stub.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors ${origin}`;
    // Bun's own fetch: the file's mock is installed over `globalThis.fetch`.
    const doc = await Bun.fetch(`${origin}/plugin/stub/layer/stub`);
    expect([doc.status, doc.headers.get("content-type"), doc.headers.get("cache-control"), doc.headers.get("x-content-type-options"), doc.headers.get("content-security-policy")]).toEqual([
      200,
      "text/html; charset=utf-8",
      "no-store",
      "nosniff",
      csp,
    ]);
    expect(await doc.text()).toBe('<!doctype html><html lang="en"><head><meta charset="utf-8"></head><body><script src="/plugin/stub/ui/stub.js"></script></body></html>');

    const js = await Bun.fetch(`${origin}/plugin/stub/ui/stub.js`);
    expect([js.status, js.headers.get("content-type"), js.headers.get("cache-control"), js.headers.get("x-content-type-options"), js.headers.get("content-security-policy")]).toEqual([
      200,
      "text/javascript",
      "no-store",
      "nosniff",
      csp,
    ]);
    expect(await js.text()).toBe(packedJs);

    for (const miss of ["/plugin/stub/layer/other", "/plugin/stub/layer/index", "/plugin/stub/ui/other.js", "/plugin/stub/ui/stub.ts", "/plugin/nobody/layer/stub"]) {
      const r = await Bun.fetch(`${origin}${miss}`);
      expect([r.status, r.headers.get("cache-control"), r.headers.get("content-security-policy")]).toEqual([404, "no-store", null]);
    }

    const browser = await chromium.launch({ channel: "chrome", headless: true });
    try {
      const p = await browser.newPage();
      p.setDefaultTimeout(60_000);
      const cspErrors: string[] = [];
      p.on("console", (m) => {
        if (/Content Security Policy/i.test(m.text())) cspErrors.push(m.text());
      });
      await p.goto(served.base, { waitUntil: "domcontentloaded" });
      const rect = await p.evaluate(
        () =>
          new Promise<{ x0: number[]; x1: number[]; y0: number[]; y1: number[]; rgba: number[]; row: number[] }>((resolve, reject) => {
            const iframe = document.createElement("iframe");
            iframe.setAttribute("sandbox", "allow-scripts");
            iframe.hidden = true;
            iframe.src = "/plugin/stub/layer/stub";
            iframe.addEventListener(
              "load",
              () => {
                const { port1, port2 } = new MessageChannel();
                port1.onmessage = ({ data }) => {
                  port1.close();
                  iframe.remove();
                  if ("error" in data) return reject(new Error(data.error));
                  const r = data.shapes.rects;
                  resolve({ x0: [...r.x0], x1: [...r.x1], y0: [...r.y0], y1: [...r.y1], rgba: [...r.rgba], row: [...r.row] });
                };
                iframe.contentWindow!.postMessage({ type: "taji.layer" }, "*", [port2]);
                port1.postMessage({
                  id: 1,
                  input: {
                    rows: { length: 1, ts_utc: new Float64Array([1000]) },
                    units: {},
                    view: { x0: 1000, x1: 2000, y0: 100, y1: 110 },
                    lod: { msPerPx: 1, pricePerPx: 1 },
                    style: {},
                    tokens: { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0x112233ff, muted: 0x888888ff },
                  },
                });
              },
              { once: true },
            );
            document.body.append(iframe);
          }),
      );
      expect(cspErrors).toEqual([]);
      expect(rect).toEqual({ x0: [1000], x1: [2000], y0: [100], y1: [110], rgba: [0x112233ff], row: [0] });
    } finally {
      await browser.close();
    }
  }, 60_000);
});

test("a chart's series framed changed resends its indicator streams whole, so a binding framed in lands on the open chart", async () => {
  const built = SCENES.find((one) => one.id === "site-tools-built")!;
  const tested = SCENES.find((one) => one.id === "site-edge-tested")!.tree;
  const series = Object.keys(tested).find((key) => /\/chart\/\d+\/series$/.test(key) && JSON.stringify(tested[key]) !== JSON.stringify(built.tree[key]))!;
  const chart = series.replace(/\/series$/, "");
  install(built);
  const heard: Record<string, unknown>[] = [];
  const socket = new mock.WebSocket("ws://mock/ws/market");
  socket.onmessage = (event: MessageEvent) => {
    const bytes = new Uint8Array(event.data as ArrayBuffer);
    heard.push(JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + new DataView(bytes.buffer).getUint32(0, true)))));
  };
  socket.send(JSON.stringify({ type: "auth" }));
  socket.send(JSON.stringify({ type: "stream", id: "i", product: "indicators", chart }));
  await until(() => heard.some((one) => one.type === "rows"));
  const bindings = (tested[series] as { indicators: { id: string }[] }).indicators.map((one) => one.id);
  const added = bindings.filter((id) => !(built.tree[series] as { indicators: { id: string }[] }).indicators.some((one) => one.id === id));
  expect(added.length).toBeGreaterThan(0);
  const tree = (mock as unknown as { __tree: Record<string, unknown> }).__tree;
  for (const key of Object.keys(tested).filter((key) => key === series || key.startsWith(`${chart}/indicators/`))) tree[key] = tested[key];
  (page.__push as (event: string, data: unknown) => void)("changed", { path: series });
  await until(() => added.every((id) => heard.some((one) => one.type === "rows" && one.binding === id)));
  socket.close();
});

test("the mock's order-flow layers carry the real manifest's ids and labels", () => {
  expect(HEAT_PLUGIN.layers.slice(0, 2).map((one) => [one.id, one.label])).toEqual([["taji-orderflow.liquidity", "Liquidity"], ["taji-orderflow.prints", "Prints"]]);
});

test("desk/<id>/takeaway serves each desk's own; a dismiss naming the desk and an at_utc clears only that one", async () => {
  const held = (desk: string, at_utc: number) => ({ desk, headline: `on ${desk}`, tally: null, facts: [], aside: null, next: null, asks: [], chat: null, spotlight: [], at_utc });
  install(scene({ tree: { ui: { stage: "paper" }, "desk/d2/takeaway": held("d2", 20), "desk/d1/takeaway": held("d1", 10) } }));
  const read = async (desk: string) => ((await (await mock.fetch(`http://mock/read/desk/${desk}/takeaway`)).json()) as { headline: string | null }).headline;
  const newest = async () => ((await (await mock.fetch("http://mock/read/ui/takeaway")).json()) as { headline: string | null }).headline;
  const dismiss = (body: object) => mock.fetch("http://mock/verb/ui/takeaway", { method: "POST", body: JSON.stringify(body) });
  expect([await read("d1"), await read("d2"), await read("d3"), await newest()]).toEqual(["on d1", "on d2", null, "on d2"]);
  await dismiss({ desk: "d1", at_utc: 9 });
  expect(await read("d1")).toBe("on d1");
  await dismiss({ desk: "d2", at_utc: 20 });
  expect([await read("d1"), await read("d2"), await newest()]).toEqual(["on d1", null, "on d1"]);
  await dismiss({});
  expect([await read("d1"), await newest()]).toEqual([null, null]);
});

test("ui/takeaway is the newest desk's: framing desk B's keeps desk A's", async () => {
  const held = (desk: string, at_utc: number) => ({ desk, headline: `on ${desk}`, tally: null, facts: [], aside: null, next: null, asks: [], chat: null, spotlight: [], at_utc });
  install(scene({ tree: { ui: { stage: "paper" }, "desk/d1/takeaway": held("d1", 10) } }));
  const read = async (path: string) => ((await (await mock.fetch(`http://mock/read/${path}`)).json()) as { headline: string | null }).headline;
  (page.__tree as Record<string, unknown>)["desk/d2/takeaway"] = held("d2", 20);
  (page.__push as (event: string, data: unknown) => void)("changed", { path: "desk/d2/takeaway" });
  expect([await read("desk/d1/takeaway"), await read("desk/d2/takeaway"), await read("ui/takeaway")]).toEqual(["on d1", "on d2", "on d2"]);
});
