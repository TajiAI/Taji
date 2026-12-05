// The host's answers to a framed pane, over a real MessageChannel: the hello that opens every other call, the floor
// before the wire (its own verbs, the read table, its granted products), the version and manifest checks, the sockets a
// frame may open, the call bucket, `run`, the host's services (`pickSymbol`, `say`, `picked`, `pointer`), the keys it
// forwards while focused, and a refusal arriving as a `Refused`.
import { afterEach, beforeEach, expect, setSystemTime, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { bindKeys, forwardKey } from "@taji/kit/shell/keys";
import { register } from "../plugin";
import { install, live, sent } from "../state/market.fake";
import { Refused } from "../state/wire";
import { bindShell } from "../ui/shell";
import { API, connect, type Channel } from "./channel";
import { floorLive } from "./floor";
import { serve, type Grant, type Offer, type Seat } from "./host";

const CHART = "desk/d/chart/1";
const real = globalThis.fetch;
let posts: string[] = [];
let gets: string[] = [];
let chart: string | null = CHART;
let mounts = 0;
let offs: string[] = [];
let pointers = 0;
let overlays: number[] = [];
let focused = true;
type Picked = { id: string; alias: string; live: boolean } | null;
/** The book's pick the seat answers, and who follows it. */
let pick: Picked = null;
const following = new Set<(account: Picked) => unknown>();
let sockets: Set<{ close(): void }>;
let host: Channel;
let frame: Channel;

const OFFER: Offer = { id: "screener", panes: ["screener"], items: [] };
// Its verbs as `/read/plugins` lists them; `link/screener/go` and `ui/screener/go` sit under host roots a claim may enter.
const GRANT: Grant = {
  name: "Screener",
  verbs: ["link/screener/go", "screener/scan", "screener/{list}/rename", "ui/screener/go"],
  claims: ["screener", "link/screener"],
  reads: ["screener", "screener.rows"],
  offer: OFFER,
};

/** A seat, the host's side of a channel over it and the frame's side, each ending with the test. */
function open(grant = GRANT) {
  const seat: Seat = {
    plugin: "screener",
    grant,
    chart: () => chart,
    mount: () => void mounts++,
    off: (sentence) => void offs.push(sentence),
    focused: () => focused,
    key: forwardKey,
    overlay: (depth) => void overlays.push(depth),
    pointer: () => void pointers++,
    picked(on) {
      following.add(on);
      void on(pick);
      return () => void following.delete(on);
    },
  };
  sockets = new Set();
  const { port1, port2 } = new MessageChannel();
  const opened = { host: connect(port1, serve(seat, sockets)), frame: connect(port2, { slow: () => new Promise(() => {}) }) };
  channels.push(opened.host, opened.frame);
  return opened;
}
const channels: Channel[] = [];

beforeEach(async () => {
  install();
  posts = [];
  gets = [];
  chart = CHART;
  mounts = 0;
  offs = [];
  pointers = 0;
  overlays = [];
  focused = true;
  pick = null;
  following.clear();
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    const path = String(url);
    if (init?.method === "POST") posts.push(path.replace("/verb/", ""));
    else gets.push(path);
    return path === "/read/screener/missing" ? Response.json({ error: "not_found", reason: "no such node" }, { status: 404 }) : Response.json({ ok: true });
  }) as typeof fetch;
  ({ host, frame } = open());
  await frame.call("hello", { api: API, offer: OFFER });
});

afterEach(() => {
  for (const channel of channels.splice(0)) channel.close();
  globalThis.fetch = real;
});

const verb = (path: string, body: unknown = {}) => frame.call("verb", path, body) as Promise<{ status: number; body: { error?: string } }>;
const refusal = async (p: Promise<unknown>) => {
  const error = await p.then(
    () => null,
    (e: unknown) => e,
  );
  expect(error).toBeInstanceOf(Refused);
  return error as Refused;
};

test("an order's stage, place, cancel, close and reverse are refused scope, and the wire hears none of them", async () => {
  for (const path of ["trading/a/draft/stage", "trading/a/draft/place", "trading/a/orders/x/cancel", "trading/a/positions/x/close", "trading/a/positions/x/reverse"]) {
    const answer = await verb(path);
    expect(answer.status).toBe(403);
    expect(answer.body.error).toBe("scope");
  }
  expect(posts).toEqual([]);
});

test("the pane's own chart's set_symbol and its own plugin setting reach the wire", async () => {
  for (const [path, body] of [[`${CHART}/set_symbol`, { symbol: "AAPL" }], ["ui/settings/set", { key: "plugin.screener.k", value: 1 }]] as const) {
    expect((await verb(path, body)).status).toBe(200);
  }
  expect(posts).toEqual([`${CHART}/set_symbol`, "ui/settings/set"]);
});

test("a read that would resolve outside /read/ or to another node is refused scope, and the wire hears none of them", async () => {
  for (const path of ["../verb/x\\..\\y", "..\\verb\\ui/quit", "%2e%2e/verb/x", ".\t./verb/x", "a/.. ", "a//b", "held?x=1#y"]) {
    expect(((await refusal(frame.call("read", path))).body as { error: string }).error).toBe("scope");
  }
  expect(gets).toEqual([]);
});

test("its own verbs reach the wire, a {word} binding one segment; another plugin's, a host root's and a stray path are refused scope", async () => {
  for (const path of ["screener/scan", "screener/top/rename"]) expect((await verb(path)).status).toBe(200);
  const refused = [
    "outsider/ask", "echo/say", "screener/scan/more", "screener/rename", "screener/top/x/rename", "screener/../rename", "screener/%2e%2e/rename",
    "screener//rename", "screener/scan?x=1", "link/screener/go", "ui/screener/go", "trading/a/draft/stage", "agent/send", "plugins/screener/enable",
  ];
  for (const path of refused) expect([path, (await verb(path)).body.error]).toEqual([path, "scope"]);
  expect(posts).toEqual(["screener/scan", "screener/top/rename"]);
});

test("a read reaches the wire only as the table admits it, each row as wire.ts's read spells it", async () => {
  const rows: [string, boolean][] = [
    ["ui", true],
    ["ui/settings", true],
    ["ui/settings?x=1", false],
    ["data/coverage/equity", true],
    [CHART, true],
    [`${CHART}/view`, true],
    ["screener", true],
    ["screener/lists/top", true],
    ["desk/d/screener/lists", true],
    ["link/screener", true],
    ["", false],
    ["held?x=1", false],
    ["link", false],
    ["link/forms", false],
    ["agent", false],
    ["plugins", false],
    ["ui/layout", false],
    ["data/coverage", false],
    ["data/coverage/equity/x", false],
    ["desk/d/chart/2/view", false],
    ["desk/d/chart/10", false],
    ["get/bars?symbols=equity:SPY", false],
    ["trading/a/book", false],
    ["screeners", false],
    ["desk/d/x/screener", false],
    ["echo", false],
  ];
  for (const [path, admitted] of rows) {
    const answer = await frame.call("read", path).then(
      () => "read",
      (e: Refused) => (e.body as { error: string }).error,
    );
    expect([path, answer]).toEqual([path, admitted ? "read" : "scope"]);
  }
  expect(gets).toEqual(rows.filter(([, admitted]) => admitted).map(([path]) => `/read/${path}`));
});

test("a frame's ui/settings read is answered its own plugin's keys and taji.accent alone", async () => {
  const served = { "plugin.screener.k": 1, "plugin.other.k": 2, "taji.accent": "sky", "taji.keys": { a: 1 }, "taji.trading": { one_click: true }, "desks.active": "d" };
  globalThis.fetch = (async () => Response.json(served)) as unknown as typeof fetch;
  expect(await frame.call("read", "ui/settings")).toEqual({ "plugin.screener.k": 1, "taji.accent": "sky" });
});

/** The frame's `/ws/market`, opened through the host, and every frame it hears. */
async function market(to = frame) {
  const heard: { type: string; id?: string; status?: number; error?: unknown }[] = [];
  let socket!: { send(msg: object): Promise<unknown> };
  await new Promise<void>((done) => {
    void to.call("openSocket", "/ws/market", { frame: (header: (typeof heard)[number]) => void heard.push(header), opened: () => done(), down() {} }).then((one) => {
      socket = one as typeof socket;
    });
  });
  while (!socket) await new Promise((done) => setTimeout(done, 1));
  return { socket, heard };
}

test("a get or stream of a product its grant does not read, or carrying refresh, is answered an error frame and never sent", async () => {
  const { socket, heard } = await market();
  const before = sent.length;
  const asks = [
    { type: "get", id: "g1", product: "quotes", query: "symbols=equity:SPY" },
    { type: "stream", id: "s1", product: "positions", accounts: ["a"] },
    { type: "get", id: "g2", product: "screener", query: "refresh=1" },
    { type: "stream", id: "s2", product: "screener.rows", symbols: ["equity:SPY"], refresh: true },
    { type: "get", id: "g3", product: "screener.rows", query: "symbols=equity:SPY" },
    { type: "unsubscribe", id: "s2" },
  ];
  for (const ask of asks) await socket.send(ask);
  await new Promise((done) => setTimeout(done, 10));
  expect(heard).toEqual([
    { type: "error", id: "g1", status: 403, error: { error: "grant", reason: "Screener may not read quotes" } },
    { type: "error", id: "s1", status: 403, error: { error: "grant", reason: "Screener may not read positions" } },
    { type: "error", id: "g2", status: 403, error: { error: "scope", reason: "Screener may not refresh screener" } },
    { type: "error", id: "s2", status: 403, error: { error: "scope", reason: "Screener may not refresh screener.rows" } },
  ]);
  expect(sent.slice(before).map((ask) => ask.id)).toEqual(["g3", "s2"]);
});

test("positions, and another chart's indicators, are refused scope and never sent, even where the grant reads them", async () => {
  const fresh = open({ ...GRANT, reads: ["positions", "indicators"] });
  await fresh.frame.call("hello", { api: API, offer: OFFER });
  const { socket, heard } = await market(fresh.frame);
  const before = sent.length;
  const asks = [
    { type: "stream", id: "s1", product: "positions", accounts: ["a"] },
    { type: "get", id: "g1", product: "positions", query: "accounts=a" },
    { type: "stream", id: "s2", product: "indicators", chart: "desk/d/chart/2" },
    { type: "stream", id: "s3", product: "indicators" },
    { type: "stream", id: "s4", product: "indicators", chart: CHART },
  ];
  for (const ask of asks) await socket.send(ask);
  await new Promise((done) => setTimeout(done, 10));
  expect(heard).toEqual([
    { type: "error", id: "s1", status: 403, error: { error: "scope", reason: "A framed pane may not read positions" } },
    { type: "error", id: "g1", status: 403, error: { error: "scope", reason: "A framed pane may not read positions" } },
    { type: "error", id: "s2", status: 403, error: { error: "scope", reason: "A framed pane may read only its own chart's indicators" } },
    { type: "error", id: "s3", status: 403, error: { error: "scope", reason: "A framed pane may read only its own chart's indicators" } },
  ]);
  expect(sent.slice(before).map((ask) => ask.id)).toEqual(["s4"]);
});

test("a second socket on one path is refused scope; another path opens", async () => {
  await market();
  const again = await refusal(frame.call("openSocket", "/ws/market", { frame() {}, opened() {}, down() {} }));
  expect([again.path, again.status, (again.body as { error: string }).error]).toEqual(["/ws/market", 403, "scope"]);
  await new Promise<void>((done) => void frame.call("openSocket", "/ws/live", { frame() {}, opened: () => done(), down() {} }));
  expect(sockets.size).toBe(2);
});

/** The frame's `/ws/live`, opened through the host, and every frame it hears. */
async function changes() {
  const heard: Record<string, unknown>[] = [];
  await new Promise<void>((done) => void frame.call("openSocket", "/ws/live", { frame: (header: Record<string, unknown>) => void heard.push(header), opened: () => done(), down() {} }));
  return heard;
}

test("a frame's /ws/live names a changed or failed path only where its floor reads it; a trading path, link's value, a record and rate_limits never cross", async () => {
  for (const path of [`${CHART}/view`, "data/coverage/equity"]) await frame.call("read", path);
  const heard = await changes();
  const ui = { path: "ui/stage", node: "ui", value: { display_tz: "UTC", stage: null } };
  live().frame({
    type: "changed",
    paths: [{ path: "trading/acct-1/orders/o-9" }, { path: "link", node: "link", value: { records: ["rec-secret"] } }, { path: `${CHART}/view` }, ui],
  });
  live().frame({ type: "failed", path: "trading/acct-1/orders/o-9", err: "order o-9 rejected by venue" });
  live().frame({ type: "failed", path: `${CHART}/view`, err: "range_unavailable" });
  live().frame({ type: "changed", path: "link", record: { name: "rec-secret" } });
  live().frame({ type: "rate_limits", logins: [{ login: "rec-secret" }] });
  await new Promise((done) => setTimeout(done, 10));
  expect(heard).toEqual([
    { type: "changed", seq: 1, paths: [{ path: "data/coverage/equity" }, { path: `${CHART}/view` }, ui] },
    { type: "changed", seq: 2, paths: [] },
    { type: "failed", seq: 3, path: `${CHART}/view`, err: "range_unavailable" },
    { type: "changed", seq: 4, paths: [{ path: "data/coverage/equity" }] },
  ]);
  const text = JSON.stringify(heard);
  for (const word of ["trading", "acct-1", "o-9", "rec-secret", "rejected"]) expect([word, text.includes(word)]).toEqual([word, false]);
});

test("a change above a held read reaches the frame as that read, and one it holds no read under as an empty changed with its seq", async () => {
  const heard = await changes();
  live().frame({ type: "changed", paths: [{ path: "desk/d" }] });
  await frame.call("read", `${CHART}/view`);
  live().frame({ type: "changed", paths: [{ path: "desk/d" }] });
  await new Promise((done) => setTimeout(done, 10));
  expect(heard).toEqual([
    { type: "changed", seq: 1, paths: [] },
    { type: "changed", seq: 2, paths: [{ path: `${CHART}/view` }] },
  ]);
});

test("a reopen's hello paths are held as a changed envelope's", () => {
  const at = { plugin: "screener", chart: CHART, grant: GRANT };
  const hello = { type: "hello", seq: 7, client: "c", paths: ["trading/acct-1/orders/o-9", "link", `${CHART}/view`, "desk/d", "ui"], extra: "x" };
  expect(floorLive(hello, new Set([`${CHART}/view`, "data/coverage/equity"]), at)).toEqual({
    type: "hello",
    seq: 7,
    client: "c",
    paths: ["data/coverage/equity", `${CHART}/view`, "ui"],
  });
  expect(floorLive({ type: "hello", seq: 8, client: "c", resync: true }, new Set(), at)).toEqual({ type: "hello", seq: 8, client: "c", resync: true });
});

test("reads, verbs and run share one bucket: the 101st call in a burst is 429 rate, and a second later 50 more pass", async () => {
  setSystemTime(new Date(1_700_000_000_000));
  try {
    const fresh = open();
    await fresh.frame.call("hello", { api: API, offer: OFFER });
    const calls = Array.from({ length: 100 }, (_, i) => (i % 3 === 0 ? fresh.frame.call("verb", "screener/scan", {}) : fresh.frame.call("read", "ui")));
    await Promise.all(calls);
    const over = await refusal(fresh.frame.call("read", "ui"));
    expect([over.path, over.status, over.body]).toEqual(["ui", 429, { error: "rate" }]);
    expect(await fresh.frame.call("verb", "screener/scan", {})).toEqual({ status: 429, body: { error: "rate" } });
    expect(((await refusal(fresh.frame.call("run", "watchlist.openNotes@1"))).body as { error: string }).error).toBe("rate");
    const heard = gets.length + posts.length;
    setSystemTime(new Date(1_700_000_001_000));
    for (let i = 0; i < 50; i++) await fresh.frame.call("read", "ui");
    expect(((await refusal(fresh.frame.call("read", "ui"))).body as { error: string }).error).toBe("rate");
    expect(gets.length + posts.length - heard).toBe(50);
  } finally {
    setSystemTime();
  }
});

test("key, say and overlay spend the same bucket: past a burst each is 429 rate and the host hears none of them", async () => {
  setSystemTime(new Date(1_700_000_000_000));
  const said: string[] = [];
  const unbind = bindShell({ say: (note) => void said.push(note) });
  try {
    const fresh = open();
    await fresh.frame.call("hello", { api: API, offer: OFFER });
    await Promise.all(Array.from({ length: 100 }, (_, i) => (i % 2 === 0 ? fresh.frame.call("overlay", 0) : fresh.frame.call("read", "ui"))));
    for (const [call, arg] of [["key", { key: "k" }], ["say", "hi"], ["overlay", 1]] as const) {
      const over = await refusal(fresh.frame.call(call, arg));
      expect([over.path, over.status, over.body]).toEqual([call, 429, { error: "rate" }]);
    }
    expect([said, overlays]).toEqual([[], Array(50).fill(0)]);
  } finally {
    unbind();
    setSystemTime();
  }
});

test("the chart's other verbs, the window's settings, the layout and link are refused scope", async () => {
  const refused = [`${CHART}/set_provider`, `${CHART}/undo`, `${CHART}/add_annotation`, "desk/d/layout/remove_pane", "link/vault/ttl"];
  for (const path of refused) expect((await verb(path)).body.error).toBe("scope");
  expect((await verb("ui/settings/set", { key: "taji.trading", value: {} })).body.error).toBe("scope");
  expect((await verb("ui/settings/set", { key: "plugin.other.k", value: 1 })).body.error).toBe("scope");
  expect(posts).toEqual([]);
});

test("a chart prop that changes moves the floor's prefix on the next call", async () => {
  chart = "desk/d/chart/2";
  expect((await verb(`${CHART}/set_symbol`, { symbol: "AAPL" })).body.error).toBe("scope");
  expect((await verb("desk/d/chart/2/set_symbol", { symbol: "AAPL" })).status).toBe(200);
  expect(posts).toEqual(["desk/d/chart/2/set_symbol"]);
});

test("a hello naming another API major is refused api, its sentence takes the region and it mounts nothing; this one's mounts", async () => {
  const fresh = open();
  mounts = 0;
  const refused = await refusal(fresh.frame.call("hello", { api: API + 1, offer: OFFER }));
  expect([refused.path, refused.status, (refused.body as { error: string }).error]).toEqual(["hello", 409, "api"]);
  expect([mounts, offs]).toEqual([0, [`Screener was built for Taji API ${API + 1}; this is ${API}`]]);
  await fresh.frame.call("hello", { api: API, offer: OFFER });
  expect(mounts).toBe(1);
});

test("a hello offering other than its manifest declares is refused manifest, naming the first difference, and mounts nothing", async () => {
  const offers: [Partial<Offer> | undefined, string][] = [
    [{ ...OFFER, panes: ["screener", "screener.more"] }, "panes screener.more"],
    [{ ...OFFER, panes: [] }, "panes screener"],
    [{ ...OFFER, items: ["chart.menu@1/screener.grid"] }, "items chart.menu@1/screener.grid"],
    [{ ...OFFER, items: ["composer.command@1/screener.screen"] }, "items composer.command@1/screener.screen"],
    [{ ...OFFER, panes: ["screener", "screener"] }, "panes screener"],
    [{ ...OFFER, id: "other" }, "id other"],
    [undefined, "id undefined"],
  ];
  for (const [offer, differs] of offers) {
    const fresh = open();
    [mounts, offs] = [0, []];
    const refused = await refusal(fresh.frame.call("hello", { api: API, offer }));
    const sentence = `Screener's bundle and its taji-plugin.toml disagree on ${differs}`;
    expect([refused.path, refused.status, refused.body]).toEqual(["hello", 409, { error: "manifest", reason: sentence }]);
    expect([mounts, offs]).toEqual([0, [sentence]]);
    expect(((await refusal(fresh.frame.call("read", "held"))).body as { error: string }).error).toBe("api");
  }
  expect(gets).toEqual([]);
});

test("before a hello of this major every other call is refused api, and the wire hears none of them", async () => {
  const fresh = open();
  for (const [call, args] of [["read", ["held"]], ["verb", [`${CHART}/set_symbol`, { symbol: "AAPL" }]], ["verbOnLeave", ["ui/quit"]], ["openSocket", ["/ws/market", {}]], ["run", ["watchlist.openNotes@1", null]], ["key", [{ key: "k" }]], ["overlay", [1]], ["pickSymbol", []], ["say", ["hi"]], ["picked", [() => {}]], ["pointer", []]] as const) {
    const refused = await refusal(fresh.frame.call(call, ...args));
    expect([refused.path, refused.status, (refused.body as { error: string }).error]).toEqual([call, 409, "api"]);
  }
  await refusal(fresh.frame.call("hello", { api: API + 1, offer: OFFER }));
  await refusal(fresh.frame.call("read", "held"));
  expect([gets, posts, sockets.size]).toEqual([[], [], 0]);
});

test("a frame may open /ws/market and /ws/live, whose frames cross back; /ws/agent is refused scope", async () => {
  expect(((await refusal(frame.call("openSocket", "/ws/agent", { frame() {}, opened() {}, down() {} }))).body as { error: string }).error).toBe("scope");
  expect(sockets.size).toBe(0);
  const heard: string[] = [];
  const opened = new Promise<void>((done) => {
    void frame.call("openSocket", "/ws/market", { frame: (header: { type: string }) => void heard.push(header.type), opened: () => done(), down() {} });
  });
  await opened;
  expect(sockets.size).toBe(1);
  live().frame({ type: "rows" });
  await new Promise((done) => setTimeout(done, 10));
  expect(heard).toEqual(["rows"]);
});

test("run admits exactly the six show-only ids, chart.openSettings@1 only on the frame's own chart; every other is refused scope and runs nothing", async () => {
  const ran: string[] = [];
  const ids = ["reference.showNews@1", "reference.showFilings@1", "reference.showFinancials@1", "watchlist.openNotes@1", "chart.showTable@1", "chart.openSettings@1", "chart.downloadData@1", "chart.wantAlert@1", "chart.wantSelected@1", "chart.autoTimeframe@1"];
  register([{ id: "frame-host-test", commands: Object.fromEntries(ids.map((id) => [id, (arg: unknown) => void ran.push(`${id} ${JSON.stringify(arg)}`)])) }]);
  const admitted: [string, unknown][] = [
    ["reference.showNews@1", "AAPL"],
    ["reference.showFilings@1", null],
    ["reference.showFinancials@1", { item: "equity:AAPL" }],
    ["watchlist.openNotes@1", "equity:AAPL"],
    ["chart.showTable@1", null],
    ["chart.openSettings@1", { chart: CHART, tab: "symbol" }],
  ];
  for (const [id, arg] of admitted) await frame.call("run", id, arg);
  const refused: [string, unknown][] = [
    ["chart.openSettings@1", { chart: "desk/d/chart/2" }],
    ["chart.openSettings@1", null],
    ["chart.downloadData@1", null],
    ["chart.wantAlert@1", "a"],
    ["chart.wantSelected@1", "x"],
    ["chart.autoTimeframe@1", { chart: CHART }],
    ["nobody.nothing@1", null],
    ["constructor", null],
  ];
  for (const [id, arg] of refused) expect([id, ((await refusal(frame.call("run", id, arg))).body as { error: string }).error]).toEqual([id, "scope"]);
  chart = null;
  expect(((await refusal(frame.call("run", "chart.openSettings@1", { chart: null }))).body as { error: string }).error).toBe("scope");
  expect(ran).toEqual(admitted.map(([id, arg]) => `${id} ${JSON.stringify(arg)}`));
});

test("pickSymbol answers the item picked in the host's search, and null when it is dismissed", async () => {
  const picks = ["equity:AAPL", null];
  const unbind = bindShell({ pickSymbol: async () => picks.shift() ?? null });
  try {
    expect(await frame.call("pickSymbol")).toBe("equity:AAPL");
    expect(await frame.call("pickSymbol")).toBeNull();
  } finally {
    unbind();
  }
});

test("say puts one line of at most 200 characters in the host's note, under the plugin's name", async () => {
  const said: string[] = [];
  const unbind = bindShell({ say: (note) => void said.push(note) });
  try {
    await frame.call("say", "saved");
    await frame.call("say", `two\nlines\t${"x".repeat(300)}`);
  } finally {
    unbind();
  }
  expect(said).toEqual(["Screener: saved", `Screener: two lines ${"x".repeat(190)}`]);
});

test("picked hands the frame the book's pick at once and each pick after, until the frame stops following", async () => {
  const heard: Picked[] = [];
  pick = { id: "taji_sim", alias: "Sim", live: false };
  const stop = (await frame.call("picked", (account: Picked) => void heard.push(account))) as () => Promise<unknown>;
  await new Promise((done) => setTimeout(done, 10));
  pick = { id: "paper_1", alias: "Paper", live: false };
  for (const on of following) await on(pick);
  await stop();
  expect(following.size).toBe(0);
  expect(heard).toEqual([{ id: "taji_sim", alias: "Sim", live: false }, { id: "paper_1", alias: "Paper", live: false }]);
});

test("a pointer pressed in the frame reaches its seat", async () => {
  await frame.call("pointer");
  expect(pointers).toBe(1);
});

test("a key the frame forwards reaches the window's bindings through the keymap: the dock shown, never an undo; without focus, none", async () => {
  const g = globalThis as unknown as Record<string, unknown>;
  const saved = { window: g.window, navigator: g.navigator };
  g.window = new EventTarget();
  Object.defineProperty(globalThis, "navigator", { value: { platform: "MacIntel" }, configurable: true });
  const calls: string[] = [];
  const none = () => {};
  const unbind = bindKeys({ interval: none, symbol: none, indicators: none, voice: none, alert: none, ticket: none, undo: () => void calls.push("undo"), redo: none, fullscreen: none, dock: () => void calls.push("dock"), dockApp: none, bar: none, prompt: none, layoutStep: none, maximize: none, closePane: none, splitRight: none, newLayout: none, settings: none, shortcuts: none, newConversation: none, search: none, chartStep: () => false, autoTimeframe: none, escape: () => false });
  try {
    await frame.call("key", { key: "z", code: "KeyZ", metaKey: true });
    await frame.call("key", { key: "∫", code: "KeyB", metaKey: true, altKey: true });
    expect(calls).toEqual(["dock"]);
    focused = false;
    const refused = await refusal(frame.call("key", { key: "∫", code: "KeyB", metaKey: true, altKey: true }));
    expect([refused.path, refused.status, (refused.body as { error: string }).error]).toEqual(["key", 403, "scope"]);
    expect(calls).toEqual(["dock"]);
  } finally {
    unbind();
    g.window = saved.window;
    Object.defineProperty(globalThis, "navigator", { value: saved.navigator, configurable: true });
  }
});

test("a refused read arrives as a Refused, its path, status and body whole", async () => {
  const refused = await refusal(frame.call("read", "screener/missing"));
  expect([refused.path, refused.status, refused.body]).toEqual(["screener/missing", 404, { error: "not_found", reason: "no such node" }]);
});

test("an event handed to the other side's function crosses as undefined, so a handler prop may be given one", async () => {
  const { port1, port2 } = new MessageChannel();
  const heard: unknown[][] = [];
  const host = connect(port1, { props: () => ({ onClose: (...args: unknown[]) => void heard.push(args) }) });
  const frame = connect(port2, {});
  const { onClose } = (await frame.call("props")) as { onClose(...args: unknown[]): Promise<unknown> };
  const click = new Event("click");
  // React hands a handler its synthetic event, whose `nativeEvent` is the DOM's.
  class Synthetic {
    type = "click";
    nativeEvent = click;
  }
  await onClose(click);
  await onClose(new Synthetic(), 1);
  expect(heard).toEqual([[undefined], [undefined, 1]]);
  host.close();
  frame.close();
});

test("a call the frame never answers fails with the frame is gone once the host closes", async () => {
  const pending = host.call("slow").then(
    () => "answered",
    (e: Error) => e.message,
  );
  host.close();
  expect(await Promise.race([pending, new Promise((done) => setTimeout(() => done("still pending"), 100))])).toBe("the frame is gone");
});

test("a socket event in flight when the frame closes is dropped, raising nothing", async () => {
  const unhandled: unknown[] = [];
  const hear = (e: unknown) => void unhandled.push(e);
  process.on("unhandledRejection", hear);
  try {
    await changes();
    host.close();
    await new Promise((done) => setTimeout(done, 20));
  } finally {
    process.off("unhandledRejection", hear);
  }
  expect(unhandled).toEqual([]);
});

test("API is taji_plugin::API's major, as schema/taji.json's version names it", () => {
  const version = (JSON.parse(readFileSync(join(import.meta.dir, "../../../schema/taji.json"), "utf8")) as { version: string }).version;
  expect(API).toBe(Number(version.split(".")[0]));
});
