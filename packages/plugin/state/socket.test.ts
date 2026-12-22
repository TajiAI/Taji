import { afterEach, expect, jest, spyOn, test } from "bun:test";
import { turn } from "@taji/kit/test/until";

// "connecting": no socket ever opens. "halfOpen": close() starts closing and the close is
// reported only when a test calls `reported`, as a network that went away does.
let mode: "open" | "connecting" | "halfOpen" = "open";
class Fake {
  binaryType = "blob";
  sent: unknown[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((message: { data: ArrayBuffer }) => void) | null = null;
  onclose: ((event: { code: number }) => void) | null = null;
  constructor(readonly url: string) {
    opened.push(this);
    if (mode !== "connecting") queueMicrotask(() => this.onopen?.());
  }
  send(text: string) {
    this.sent.push(JSON.parse(text));
  }
  close(code = 1000) {
    if (mode !== "halfOpen") this.reported(code);
  }
  reported(code: number) {
    this.onclose?.({ code });
  }
  frame(header: object, arrow?: Uint8Array<ArrayBuffer>) {
    this.onmessage?.({ data: framed(header, arrow) });
  }
}
const opened: Fake[] = [];
class FakeDocument extends EventTarget {
  visibilityState: "visible" | "hidden" = "visible";
}
const fakeDocument = new FakeDocument();
const fakeWindow = new EventTarget();
const WINDOW = { host: "127.0.0.1:7891", protocol: "http:" };
Object.assign(globalThis, { WebSocket: Fake, location: WINDOW, document: fakeDocument, window: fakeWindow });
/** The page as a phone's until the test ends. */
const onPhone = () => void Object.assign(globalThis, { location: { host: "taji.example.net", protocol: "https:" } });
const { decode, openSocket } = await import("./socket");
const { holdToken } = await import("./wire");

function framed(header: object, arrow: Uint8Array<ArrayBuffer> = new Uint8Array()): ArrayBuffer {
  const json = new TextEncoder().encode(JSON.stringify(header));
  const out = new Uint8Array(4 + json.length + arrow.length);
  new DataView(out.buffer).setUint32(0, json.length, true);
  out.set(json, 4);
  out.set(arrow, 4 + json.length);
  return out.buffer;
}

// Math.random pinned, `heard` defaulting it to 1: each retry waits its whole delay, so peers reopen in the order they closed; 0 halves it.
let jitter: ReturnType<typeof spyOn> | null = null;
const jittered = (value: number) => void (jitter = spyOn(Math, "random").mockReturnValue(value));
const retried = async () => {
  jest.advanceTimersByTime(1_000);
  await Promise.resolve();
};
const closers: (() => void)[] = [];
afterEach(() => {
  jest.useRealTimers();
  jitter?.mockRestore();
  jitter = null;
  mode = "open";
  fakeDocument.visibilityState = "visible";
  Object.assign(globalThis, { location: WINDOW });
  for (const close of closers.splice(0)) close();
  opened.length = 0;
});

function heard(path = "/ws/live") {
  if (!jitter) jittered(1);
  const log: string[] = [];
  const socket = openSocket(path, {
    frame: (header, arrow) => log.push(`${header.type} ${"seq" in header ? header.seq : undefined}${arrow ? ` ${arrow.length}` : ""}`),
    opened: (again) => log.push(`opened ${again}`),
    down: () => log.push("down"),
  });
  closers.push(socket.close);
  return { log, socket };
}

test("a frame is its header and its Arrow tail, none when empty", () => {
  expect(decode(framed({ type: "changed", seq: 1, paths: [] }))).toEqual({ header: { type: "changed", seq: 1, paths: [] }, arrow: null });
  expect(decode(framed({ type: "bars", seq: 2 }, new Uint8Array([1, 2, 3]))).arrow).toEqual(new Uint8Array([1, 2, 3]));
});

test("auth first, opened at hello, then frames; a send waits for hello", async () => {
  const { log, socket } = heard();
  await turn();
  const [ws] = opened;
  expect(ws!.url).toBe("ws://127.0.0.1:7891/ws/live");
  expect(ws!.binaryType).toBe("arraybuffer");
  socket.send({ type: "subscribe", id: "early" });
  expect(ws!.sent).toEqual([{ type: "auth", token: "" }]);
  ws!.frame({ type: "hello", seq: 0 });
  ws!.frame({ type: "changed", seq: 1, path: "ui" }, new Uint8Array([9]));
  socket.send({ type: "unsubscribe", id: "x" });
  expect(ws!.sent.at(-1)).toEqual({ type: "unsubscribe", id: "x" });
  expect(log).toEqual(["opened false", "changed 1 1"]);
});

test("a hang-up reconnects within a second, opened again", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 0 });
  opened[0]!.close(1006);
  expect(log).toEqual(["opened false", "down"]);
  await retried();
  expect(opened.length).toBe(2);
  opened[1]!.frame({ type: "hello", seq: 0 });
  expect(log.at(-1)).toBe("opened true");
});

test("4403, a scope refusal, reconnects within a second", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 0 });
  opened[0]!.close(4403);
  await retried();
  expect(opened.length).toBe(2);
  expect(log).toEqual(["opened false", "down"]);
});

test("4401 stops reconnecting", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.close(4401);
  await retried();
  expect(opened.length).toBe(1);
  expect(log).toEqual(["down"]);
});

test("a seq gap on /ws/market closes and reconnects", async () => {
  jest.useFakeTimers();
  const { log } = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 0 });
  opened[0]!.frame({ type: "rows", seq: 2, id: "q" });
  expect(log).toEqual(["opened false", "down"]);
  await retried();
  expect(opened.length).toBe(2);
});

test("a seq gap on /ws/live is a merged frame, heard on the open socket; a seq that falls closes it", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1_790_000_000_000_000 });
  opened[0]!.frame({ type: "changed", seq: 1_790_000_000_000_003, paths: [{ path: "ui" }] });
  opened[0]!.frame({ type: "lagged", seq: 1_790_000_000_000_007 });
  expect(log).toEqual(["opened false", "changed 1790000000000003", "lagged 1790000000000007"]);
  opened[0]!.frame({ type: "changed", seq: 1_790_000_000_000_007, paths: [{ path: "ui" }] });
  expect(log.at(-1)).toBe("down");
  expect(opened.length).toBe(1);
  await retried();
  expect(opened.length).toBe(2);
});

test("a rate_limits frame has no seq: heard, it closes nothing and moves neither the run nor the since", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 5 });
  opened[0]!.frame({ type: "rate_limits", logins: [] });
  opened[0]!.frame({ type: "changed", seq: 6, paths: [{ path: "ui" }] });
  opened[0]!.frame({ type: "rate_limits", logins: [] });
  expect(log).toEqual(["opened false", "rate_limits undefined", "changed 6", "rate_limits undefined"]);
  expect(opened.length).toBe(1);
  opened[0]!.close();
  await retried();
  expect(opened[1]!.sent).toEqual([{ type: "auth", token: "", since: 6 }]);
});

test("a capture's ask has no seq: heard, it closes nothing and moves neither the run nor the since", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 5 });
  opened[0]!.frame({ type: "changed", path: "ui/capture", record: { id: "a", of: "pane", pane: null } });
  opened[0]!.frame({ type: "changed", seq: 6, paths: [{ path: "ui" }] });
  expect(log).toEqual(["opened false", "changed undefined", "changed 6"]);
  expect(opened.length).toBe(1);
  opened[0]!.close();
  await retried();
  expect(opened[1]!.sent).toEqual([{ type: "auth", token: "", since: 6 }]);
});

test("the capture page's hidden rides every /ws/live auth, beside a reopen's since", async () => {
  jest.useFakeTimers();
  const socket = openSocket("/ws/live", { frame() {}, opened() {}, down() {} }, { hidden: true });
  closers.push(socket.close);
  await Promise.resolve();
  expect(opened[0]!.sent).toEqual([{ type: "auth", token: "", hidden: true }]);
  opened[0]!.frame({ type: "hello", seq: 7 });
  opened[0]!.close(1006);
  await retried();
  expect(opened[1]!.sent).toEqual([{ type: "auth", token: "", hidden: true, since: 7 }]);
});

test("a reopen's auth on /ws/live carries the last seq heard as since; /ws/market's never does", async () => {
  jest.useFakeTimers();
  const live = heard();
  const market = heard("/ws/market");
  await Promise.resolve();
  const [ws, mws] = opened as [Fake, Fake];
  expect(ws.sent).toEqual([{ type: "auth", token: "" }]);
  ws.frame({ type: "hello", seq: 1000 });
  ws.frame({ type: "changed", seq: 1004, paths: [{ path: "ui" }] });
  mws.frame({ type: "hello", seq: 0 });
  mws.frame({ type: "rows", seq: 1, id: "q" });
  ws.close(1006);
  mws.close(1006);
  await retried();
  expect(opened.length).toBe(4);
  expect(opened[2]!.sent).toEqual([{ type: "auth", token: "", since: 1004 }]);
  expect(opened[3]!.sent).toEqual([{ type: "auth", token: "" }]);
  opened[2]!.frame({ type: "hello", seq: 1010, paths: ["ui"] });
  opened[2]!.close(1006);
  await retried();
  expect(opened[4]!.sent).toEqual([{ type: "auth", token: "", since: 1010 }]);
  expect(live.log).toEqual(["opened false", "changed 1004", "down", "opened true", "down"]);
  expect(market.log).toEqual(["opened false", "rows 1", "down"]);
});

test("4401 of a token a step-up has since replaced reopens under the held one and is not terminal", async () => {
  jest.useFakeTimers();
  const downs: boolean[] = [];
  holdToken("old");
  try {
    const socket = openSocket("/ws/live", { frame() {}, opened() {}, down: (terminal) => downs.push(terminal) });
    closers.push(socket.close);
    await Promise.resolve();
    expect(opened[0]!.sent).toEqual([{ type: "auth", token: "old" }]);
    holdToken("new");
    opened[0]!.close(4401);
    await retried();
    expect(downs).toEqual([false]);
    expect(opened[1]!.sent).toEqual([{ type: "auth", token: "new" }]);
  } finally {
    holdToken("");
  }
});

test("a beat keeps /ws/live open past 25 s and is not passed to on.frame", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 5 });
  jest.advanceTimersByTime(10_000);
  opened[0]!.frame({ type: "beat" });
  jest.advanceTimersByTime(10_000);
  opened[0]!.frame({ type: "beat" });
  jest.advanceTimersByTime(10_000);
  expect(opened.length).toBe(1);
  expect(log).toEqual(["opened false"]);
  opened[0]!.frame({ type: "changed", seq: 6, paths: [{ path: "ui" }] });
  expect(log).toEqual(["opened false", "changed 6"]);
});

test("25 s of silence closes and reopens /ws/live", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 5 });
  jest.advanceTimersByTime(20_000);
  expect(opened.length).toBe(1);
  expect(log).toEqual(["opened false"]);
  jest.advanceTimersByTime(5_000);
  expect(log).toEqual(["opened false", "down"]);
  jest.advanceTimersByTime(1_000);
  await Promise.resolve();
  expect(opened.length).toBe(2);
  expect(opened[1]!.sent).toEqual([{ type: "auth", token: "", since: 5 }]);
});

test("visibilitychange to visible, pageshow and online reopen a stale /ws/live at once and do nothing on a fresh one", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  jest.advanceTimersByTime(11_000);
  fakeDocument.dispatchEvent(new Event("visibilitychange"));
  fakeWindow.dispatchEvent(new Event("pageshow"));
  fakeWindow.dispatchEvent(new Event("online"));
  expect(opened.length).toBe(1);

  jest.advanceTimersByTime(1_000);
  fakeDocument.visibilityState = "hidden";
  fakeDocument.dispatchEvent(new Event("visibilitychange"));
  expect(opened.length).toBe(1);

  fakeDocument.visibilityState = "visible";
  fakeDocument.dispatchEvent(new Event("visibilitychange"));
  expect(opened.length).toBe(2);
  expect(log).toEqual(["opened false", "down"]);

  await Promise.resolve();
  opened[1]!.frame({ type: "hello", seq: 2 });
  jest.advanceTimersByTime(12_000);
  fakeWindow.dispatchEvent(new Event("pageshow"));
  expect(opened.length).toBe(3);

  await Promise.resolve();
  opened[2]!.frame({ type: "hello", seq: 3 });
  jest.advanceTimersByTime(12_000);
  fakeWindow.dispatchEvent(new Event("online"));
  expect(opened.length).toBe(4);

  // A socket waiting out its delay opens at once on wake.
  await Promise.resolve();
  opened[3]!.frame({ type: "hello", seq: 4 });
  opened[3]!.close(1006);
  expect(opened.length).toBe(4);
  fakeWindow.dispatchEvent(new Event("online"));
  expect(opened.length).toBe(5);
});

test("/ws/live found dead reopens a /ws/market socket too", async () => {
  jest.useFakeTimers();
  const live = heard("/ws/live");
  const market = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[1]!.frame({ type: "hello", seq: 0 });

  // 25 s silence closes and reopens both.
  jest.advanceTimersByTime(25_000);
  expect(live.log).toEqual(["opened false", "down"]);
  expect(market.log).toEqual(["opened false", "down"]);
  jest.advanceTimersByTime(1_000);
  await Promise.resolve();
  expect(opened.filter((ws) => ws.url.endsWith("/ws/live")).length).toBe(2);
  expect(opened.filter((ws) => ws.url.endsWith("/ws/market")).length).toBe(2);

  // A wake with stale /ws/live reopens both at once.
  opened[2]!.frame({ type: "hello", seq: 2 });
  opened[3]!.frame({ type: "hello", seq: 0 });
  jest.advanceTimersByTime(12_000);
  fakeWindow.dispatchEvent(new Event("online"));
  expect(opened.filter((ws) => ws.url.endsWith("/ws/live")).length).toBe(3);
  expect(opened.filter((ws) => ws.url.endsWith("/ws/market")).length).toBe(3);
});

test("on a phone /ws/live closed by the network reopens a /ws/market socket too", async () => {
  onPhone();
  jest.useFakeTimers();
  const live = heard("/ws/live");
  const market = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[1]!.frame({ type: "hello", seq: 0 });

  opened[0]!.close(1006);
  expect(live.log).toEqual(["opened false", "down"]);
  expect(market.log).toEqual(["opened false", "down"]);
  jest.advanceTimersByTime(1_000);
  await Promise.resolve();
  expect(opened.filter((ws) => ws.url.endsWith("/ws/live")).length).toBe(2);
  expect(opened.filter((ws) => ws.url.endsWith("/ws/market")).length).toBe(2);
});

test("a hang-up reopens within a second, jittered over its upper half, and a close code such as 4409 is no exception", async () => {
  jest.useFakeTimers();
  jittered(0);
  heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[0]!.close(1006);
  jest.advanceTimersByTime(499);
  expect(opened.length).toBe(1);
  jest.advanceTimersByTime(1);
  expect(opened.length).toBe(2);

  jitter!.mockReturnValue(1);
  await Promise.resolve();
  opened[1]!.frame({ type: "hello", seq: 2 });
  opened[1]!.close(4409);
  jest.advanceTimersByTime(999);
  expect(opened.length).toBe(2);
  jest.advanceTimersByTime(1);
  expect(opened.length).toBe(3);
});

test("retries double to a 30 s cap while no hello arrives, and a hello starts the delay over", async () => {
  jest.useFakeTimers();
  heard();
  await Promise.resolve();
  for (const wait of [1000, 2000, 4000, 8000, 16000, 30000, 30000]) {
    const before = opened.length;
    opened.at(-1)!.close(1006);
    jest.advanceTimersByTime(wait - 1);
    expect(opened.length).toBe(before);
    jest.advanceTimersByTime(1);
    expect(opened.length).toBe(before + 1);
    await Promise.resolve();
  }
  opened.at(-1)!.frame({ type: "hello", seq: 1 });
  opened.at(-1)!.close(1006);
  jest.advanceTimersByTime(1000);
  expect(opened.length).toBe(9);
});

test("an online during a capped wait opens at once", async () => {
  jest.useFakeTimers();
  heard();
  await Promise.resolve();
  for (let n = 0; n < 6; n++) {
    opened.at(-1)!.close(1006);
    jest.advanceTimersByTime(30_000);
    await Promise.resolve();
  }
  const before = opened.length;
  opened.at(-1)!.close(1006);
  jest.advanceTimersByTime(29_000);
  expect(opened.length).toBe(before);
  fakeWindow.dispatchEvent(new Event("online"));
  expect(opened.length).toBe(before + 1);
});

test("on a phone offline drops every socket at once and none retries until online", async () => {
  onPhone();
  jest.useFakeTimers();
  const live = heard("/ws/live");
  const market = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[1]!.frame({ type: "hello", seq: 0 });
  fakeWindow.dispatchEvent(new Event("offline"));
  expect(live.log).toEqual(["opened false", "down"]);
  expect(market.log).toEqual(["opened false", "down"]);
  jest.advanceTimersByTime(120_000);
  expect(opened.length).toBe(2);
  fakeWindow.dispatchEvent(new Event("online"));
  await Promise.resolve();
  expect(opened.length).toBe(4);
  expect(opened[2]!.sent).toEqual([{ type: "auth", token: "", since: 1 }]);
  opened[2]!.frame({ type: "hello", seq: 1 });
  expect(live.log).toEqual(["opened false", "down", "opened true"]);
});

test("on a phone a socket waiting out its retry when offline comes waits for online instead", async () => {
  onPhone();
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[0]!.close(1006);
  fakeWindow.dispatchEvent(new Event("offline"));
  jest.advanceTimersByTime(120_000);
  expect(opened.length).toBe(1);
  expect(log).toEqual(["opened false", "down"]);
  fakeWindow.dispatchEvent(new Event("online"));
  expect(opened.length).toBe(2);
});

test("a numbered /ws/live frame before hello closes the socket and reaches nobody", async () => {
  const { log } = heard();
  await turn();
  opened[0]!.frame({ type: "changed", seq: 5, paths: [{ path: "ui" }] });
  expect(log).toEqual(["down"]);
});

test("a half-open /ws/live found silent is replaced with its peers while the old sockets never report", async () => {
  mode = "halfOpen";
  jest.useFakeTimers();
  const live = heard("/ws/live");
  const market = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 5 });
  opened[1]!.frame({ type: "hello", seq: 0 });
  jest.advanceTimersByTime(25_000);
  expect(live.log).toEqual(["opened false", "down"]);
  expect(market.log).toEqual(["opened false", "down"]);
  jest.advanceTimersByTime(1_000);
  await Promise.resolve();
  expect(opened.length).toBe(4);
  expect(opened[2]!.url).toEndWith("/ws/live");
  expect(opened[2]!.sent).toEqual([{ type: "auth", token: "", since: 5 }]);
  expect(opened[3]!.url).toEndWith("/ws/market");

  opened[2]!.frame({ type: "hello", seq: 5 });
  opened[3]!.frame({ type: "hello", seq: 0 });
  opened[0]!.reported(1006);
  opened[1]!.reported(1006);
  expect(opened.length).toBe(4);
  expect(live.log).toEqual(["opened false", "down", "opened true"]);
  expect(market.log).toEqual(["opened false", "down", "opened true"]);
});

test("a /ws/live that never opens is dropped after 25 s and replaced", async () => {
  mode = "connecting";
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  jest.advanceTimersByTime(20_000);
  expect(log).toEqual([]);
  jest.advanceTimersByTime(5_000);
  expect(log).toEqual(["down"]);
  jest.advanceTimersByTime(999);
  expect(opened.length).toBe(1);
  jest.advanceTimersByTime(1);
  expect(opened.length).toBe(2);
});

test("in the window a network loss closes nothing, and a socket the kernel hung up on reopens while still offline", async () => {
  jest.useFakeTimers();
  const live = heard("/ws/live");
  const market = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[1]!.frame({ type: "hello", seq: 0 });
  fakeWindow.dispatchEvent(new Event("offline"));
  expect([live.log, market.log]).toEqual([["opened false"], ["opened false"]]);
  opened[1]!.close(1006);
  await retried();
  expect(opened.map((ws) => ws.url.split("/").at(-1))).toEqual(["live", "market", "market"]);
});

test("in the window a closed /ws/live leaves a good /ws/market alone", async () => {
  jest.useFakeTimers();
  heard("/ws/live");
  const market = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[1]!.frame({ type: "hello", seq: 0 });
  opened[0]!.close(1006);
  await retried();
  expect(market.log).toEqual(["opened false"]);
  expect(opened.map((ws) => ws.url.split("/").at(-1))).toEqual(["live", "market", "live"]);
});

/** Ten minutes of sleep: the clock moves and no timer runs. */
const sleep = () => jest.setSystemTime(Date.now() + 600_000);

test("a wake from sleep keeps good sockets: the late check starts the count over, a beat 8 s later is in time, silence after it is not", async () => {
  jest.useFakeTimers();
  const live = heard("/ws/live");
  const market = heard("/ws/market");
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  opened[1]!.frame({ type: "hello", seq: 0 });
  jest.advanceTimersByTime(5_000);
  sleep();
  jest.advanceTimersByTime(8_000);
  opened[0]!.frame({ type: "beat" });
  jest.advanceTimersByTime(20_000);
  expect([live.log, market.log]).toEqual([["opened false"], ["opened false"]]);
  jest.advanceTimersByTime(10_000);
  expect(live.log).toEqual(["opened false", "down"]);
});

test("the page shown on a wake before any check ran drops nothing", async () => {
  jest.useFakeTimers();
  const { log } = heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  sleep();
  fakeDocument.dispatchEvent(new Event("visibilitychange"));
  expect(log).toEqual(["opened false"]);
  expect(opened.length).toBe(1);
});

test("on a phone a wake from sleep reopens at once: its radio's socket is likely dead", async () => {
  onPhone();
  jest.useFakeTimers();
  heard();
  await Promise.resolve();
  opened[0]!.frame({ type: "hello", seq: 1 });
  sleep();
  fakeDocument.dispatchEvent(new Event("visibilitychange"));
  expect(opened.length).toBe(2);
});
