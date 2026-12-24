// The catalog tools against a fake kernel over the real wire and its `/ws/live`: the catalog listed, searched and
// described, a `GET` read with its Arrow decoded, a refusal relayed verbatim, the 24 KB cut, and `call`, `commit`,
// `stage`, `order` and `wait` through `tajiTools`.
import { afterAll, describe, expect, test } from "bun:test";
import type { ServerWebSocket } from "bun";
import { tableFromArrays, tableToIPC } from "apache-arrow";
import routes from "../../../engine/crates/taji/tests/fixtures/wire/routes.json";
import wireDoc from "../../../schema/wire.json";
import { ANSWER_BYTES } from "./budget";
import type { Row as Served } from "./catalog";
import { unauthorized } from "./stub";
import { tajiTools, type ToolAnswer } from "./tools";
import { type Tool, tools, wire } from "./wire";

const TOKEN = "agent-test";

/** A served row with its input schema written out: the wire type of `schema` (`Schema`, Rust `routes.rs`) admits no keys. */
type Row = Omit<Served, "schema" | "refusals"> & { schema?: Record<string, unknown>; refusals?: Served["refusals"] };

const ROWS: Row[] = [
  { method: "GET", route: "/read/desks", scopes: ["local", "agent"], effect: "read", summary: "200 one row per Desk", doc: "200 one row per Desk, `{id, name}`" },
  { method: "GET", route: "/read/desk/<id>", scopes: ["local", "agent"], effect: "read", summary: "200 the capped summary", doc: "200 the capped summary of a desk" },
  { method: "GET", route: "/get/<product>", scopes: ["local", "agent"], effect: "read", summary: "one read per `DataProduct`", doc: "one read per `DataProduct`: bars, quotes" },
  { method: "GET", route: "/read/big", scopes: ["local", "agent"], effect: "read", summary: "200 a big node", doc: "200 a big node" },
  { method: "GET", route: "/read/catalog", scopes: ["local", "agent"], effect: "read", summary: "200 `CatalogRows`", doc: "200 `CatalogRows`, `{rows}`" },
  { method: "GET", route: "/read/many", scopes: ["local", "agent"], effect: "read", summary: "200 many rows", doc: "200 many rows" },
  { method: "GET", route: "/read/ui/capture", scopes: ["local", "agent", "page"], effect: "read", summary: "200 `image/png`", doc: "200 `image/png`" },
  { method: "GET", route: "/ws/live", scopes: ["local", "agent"], summary: "a socket", doc: "a socket" },
  {
    method: "POST",
    route: "/verb/desk/<id>/layout/set_layout",
    scopes: ["local", "agent", "page"],
    effect: "write",
    summary: "200 the layout set",
    doc: "200 the layout set",
    schema: { type: "object" },
  },
  {
    method: "POST",
    route: "/verb/echo/<who>/say",
    scopes: ["local", "agent", "page"],
    effect: "asks",
    summary: "Tell the echo plugin some text",
    doc: "Tell the echo plugin some text.",
    schema: { type: "object", required: ["text"] },
    plugin: "echo",
  },
  ...(
    [
      ["/fetch", ["local", "agent", "page"], "asks"],
      ["/verb/desk/<id>/delete", ["local", "agent", "page"], "asks"],
      ["/verb/desk/<id>/notes/add", ["local", "agent", "page"], "write"],
      ["/verb/desk/<id>/big", ["local", "agent", "page"], "write"],
      ["/verb/trading/<account>/draft/clear", ["local", "agent", "page"], "stage"],
      ["/verb/trading/<account>/draft/place", ["local", "agent", "page"], "order"],
      ["/verb/trading/<account>/orders/<id>/cancel", ["local", "agent", "page"], "order"],
      ["/verb/trading/<account>/orders/<id>/reprice", ["local", "agent", "page"], "order"],
      ["/verb/trading/<account>/positions/<symbol>/close", ["local", "agent", "page"], "order"],
      ["/verb/vault/mint", ["local"], "write"],
    ] as const
  ).map(([route, scopes, effect]): Row => ({ method: "POST", route, scopes: [...scopes], effect, summary: "200", doc: "200" })),
];

/** The fake's every-route refusals. */
const EVERY_ROUTE = [
  { status: 400, code: "bad_ask" },
  { status: 429, code: "rate_limited" },
];

/** A catalog past 24 KB, for `describe`'s cut. */
let rows: Row[] = ROWS;
const OPENAPI = { components: { schemas: { Desk: { type: "object", required: ["id"] } } } };
let openapi: unknown = OPENAPI;
const asked: string[] = [];
/** Every `POST` the fake heard: its path and parsed body. */
const posted: { path: string; body: unknown }[] = [];
/** What a `POST` path answers, else 200 `{posted: <path>}`. */
/** The kernel's refusal of the agent's `vault/mint`. */
const MINT_REFUSED = "`vault/mint` answers local, not agent: the user does it in Taji's window";
const ANSWERS: Record<string, { status: number; body: unknown }> = {
  "/verb/desk/d1/delete": { status: 409, body: { error: "conflict", reason: "the desk is open" } },
  "/verb/trading/taji_sim/positions/AAPL/close": {
    status: 202,
    body: { approval: "ap1", expires_at: "2026-11-16T15:00:00Z", window: "approvals" },
  },
  "/verb/desk/d1/notes/add": { status: 202, body: { node: "desk/d1/notes" } },
  "/verb/desk/d1/big": { status: 200, body: { text: "x".repeat(40_000) } },
  "/verb/vault/mint": { status: 403, body: { error: "scope", reason: MINT_REFUSED } },
};
/** The frames each `POST` path makes, sent just after its answer: a path, or a `failed` one with its words. */
const FRAMES: Record<string, (string | { failed: string; err: string })[]> = {
  "/verb/desk/d1/notes/add": ["desk/d2/notes", "desk/d1/notes"],
};
/** The order rows `GET /read/trading/<acct>/orders/<id>` answers, by `<acct>/<id>`. */
const ORDERS: Record<string, unknown> = {};
/** What happens once an `ORDERS` row has been read: run by that read, which answers the row as it was. */
const ONCE_READ: Record<string, () => void> = {};

type Live = ServerWebSocket<{ authed: boolean }>;
const sockets = new Set<Live>();
const socketWaiters: (() => void)[] = [];
const GUARD_MS = 60_000;
function guarded<T>(promise: Promise<T>, what: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`timed out waiting for ${what} (${GUARD_MS} ms)`)), GUARD_MS);
    promise.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (err) => {
        clearTimeout(timer);
        reject(err);
      },
    );
  });
}
let liveSeq = 1_000;
/** One `changed` envelope of `path`, as the kernel's `/ws/live` frames it: a u32 LE header length, then its JSON. */
function frame(path: string, failed?: string): void {
  liveSeq++;
  const json = new TextEncoder().encode(
    JSON.stringify(failed === undefined ? { type: "changed", seq: liveSeq, paths: [{ path }] } : { type: "failed", seq: liveSeq, path, err: failed }),
  );
  const bytes = new Uint8Array(4 + json.length);
  new DataView(bytes.buffer).setUint32(0, json.length, true);
  bytes.set(json, 4);
  for (const socket of sockets) socket.send(bytes);
}

/** The eight bytes of a PNG's signature. */
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

const BARS = tableToIPC(
  tableFromArrays({ start_dt: new BigInt64Array([60n, 120n]), close: new Float64Array([1.5, 2.5]) }),
  "stream",
);

/** Rows of a catalog read, an indicator's size (about 6 KB): 110 of them are 660 KB. */
const CATALOG_ROWS = Array.from({ length: 110 }, (_, i) => ({ id: `row${i}@1`, kind: "indicator", schema: { pad: "s".repeat(6_000) } }));

const fake = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  websocket: {
    message(socket: Live, message) {
      const auth = JSON.parse(String(message)) as { token?: string };
      if (auth.token !== TOKEN) return void socket.close(4401, "unauthorized");
      socket.data.authed = true;
      sockets.add(socket);
      const json = new TextEncoder().encode(JSON.stringify({ type: "hello", seq: liveSeq }));
      const bytes = new Uint8Array(4 + json.length);
      new DataView(bytes.buffer).setUint32(0, json.length, true);
      bytes.set(json, 4);
      socket.send(bytes);
      for (const notify of socketWaiters.splice(0)) notify();
    },
    close(socket: Live) {
      sockets.delete(socket);
    },
  },
  async fetch(request, server) {
    const url = new URL(request.url);
    if (url.pathname === "/ws/live" && server.upgrade(request, { data: { authed: false } })) return undefined;
    if (request.headers.get("x-taji-token") !== TOKEN) return unauthorized(request, server.port!, [TOKEN]);
    asked.push(url.pathname + url.search);
    if (request.method === "POST") {
      posted.push({ path: url.pathname, body: await request.json() });
      setImmediate(() => {
        for (const one of FRAMES[url.pathname] ?? []) typeof one === "string" ? frame(one) : frame(one.failed, one.err);
      });
      const { status, body } = ANSWERS[url.pathname] ?? { status: 200, body: { posted: url.pathname } };
      return Response.json(body, { status });
    }
    const order = /^\/read\/trading\/(\w+)\/orders\/([\w-]+)$/.exec(url.pathname);
    if (order) {
      const key = `${order[1]}/${order[2]}`;
      const row = ORDERS[key];
      const then = ONCE_READ[key];
      delete ONCE_READ[key];
      then?.();
      return row === undefined ? Response.json({ error: "no_node" }, { status: 404 }) : Response.json(row);
    }
    switch (url.pathname) {
      case "/read/plugins":
        return Response.json([]);
      case "/read/desk/d1/notes":
        return Response.json({ notes: ["hi"] });
      case "/read/routes":
        return Response.json({ version: "0.0.0", rows: rows.map((row) => ({ refusals: [], ...row })), refusals: EVERY_ROUTE });
      case "/read/openapi":
        return Response.json(openapi);
      case "/read/desks":
        return Response.json([{ id: "d1", name: "Main" }]);
      case "/get/bars":
        if (url.searchParams.get("span") === "1") {
          const all = Array.from({ length: 5000 }, (_, i) => ({ i, pad: "x".repeat(200) }));
          const page = all.slice(0, Number(url.searchParams.get("limit") ?? 5000));
          return Response.json({ meta: page.length < all.length ? { cursor: "kernel-cursor" } : {}, rows: page });
        }
        if (url.searchParams.get("paged") === "1") {
          return Response.json({ meta: { cursor: "c1", source: "fake" }, rows: [{ start_dt: 1 }, { start_dt: 2 }] });
        }
        if (url.searchParams.get("cursor") === "c1") return Response.json({ meta: {}, rows: [{ start_dt: 3 }] });
        return new Response(new Uint8Array(BARS), { headers: { "content-type": "application/vnd.apache.arrow.stream" } });
      case "/get/economic":
        if (url.searchParams.has("limit")) {
          return Response.json({ error: "bad_ask", reason: "get/economic takes from, to; not limit" }, { status: 400 });
        }
        return Response.json({ meta: {}, rows: Array.from({ length: 400 }, (_, i) => ({ i, pad: "e".repeat(200) })) });
      case "/read/big":
        return Response.json({ text: "x".repeat(40_000) });
      case "/read/ui/capture":
        return new Response(PNG, { headers: { "content-type": "image/png" } });
      case "/read/catalog":
        return Response.json({ rows: CATALOG_ROWS });
      case "/read/many":
        return Response.json({ rows: Array.from({ length: 2000 }, (_, i) => ({ i, pad: "y".repeat(20) })) });
      default:
        return Response.json({ error: "no_node", reason: `nothing at ${url.pathname}` }, { status: 404 });
    }
  },
});

const waitResolvers: (() => void)[] = [];
const nextWait = () => new Promise<void>((resolve) => waitResolvers.push(resolve));
/** A bridge whose 202 waits `ms` for its outcome, a bound read when the bridge is made. */
function bridged(ms: number) {
  const outcomeWait = process.env.TAJI_OUTCOME_WAIT_MS;
  process.env.TAJI_OUTCOME_WAIT_MS = String(ms);
  try {
    return tajiTools({ port: fake.port as number, token: TOKEN, onWait: () => waitResolvers.shift()?.() });
  } finally {
    if (outcomeWait === undefined) delete process.env.TAJI_OUTCOME_WAIT_MS;
    else process.env.TAJI_OUTCOME_WAIT_MS = outcomeWait;
  }
}
const bridge = bridged(GUARD_MS);
/** For a 202 that hears no outcome: its bound runs out. */
const hasty = bridged(1_000);

afterAll(() => {
  bridge.close();
  hasty.close();
  fake.stop(true);
});

let taji = wire(fake.port as number, () => TOKEN);
/** The fake's catalog swapped for `next`, on a new wire: a wire keeps the catalog it read. */
function serving(next: Row[]) {
  rows = next;
  taji = wire(fake.port as number, () => TOKEN);
}
const listed = tools(async () => undefined, async () => "");
const tool = (name: string) => listed.find((one) => one.name === name) as Tool;
const call = async (name: string, args: Record<string, unknown>) => (await tool(name).answer!(taji, args)) as string;

const SEVEN = ["describe", "read", "call", "commit", "stage", "order", "wait"];

test("the seven come first, with their hints, in at most 6,500 bytes", async () => {
  const seven = bridge.list().slice(0, 7);
  expect(seven.map((one) => one.name)).toEqual(SEVEN);
  expect(Object.fromEntries(seven.map((one) => [one.name, one.annotations]))).toEqual({
    describe: { destructiveHint: false, readOnlyHint: true, openWorldHint: false },
    read: { destructiveHint: false, readOnlyHint: true },
    call: { destructiveHint: false, readOnlyHint: false },
    commit: { destructiveHint: true, readOnlyHint: false },
    stage: { destructiveHint: false, readOnlyHint: false },
    order: { destructiveHint: true, readOnlyHint: false, openWorldHint: true },
    wait: { destructiveHint: false, readOnlyHint: true, openWorldHint: false },
  });
  const bytes = seven.reduce(
    (sum, { name, description, inputSchema }) => sum + Buffer.byteLength(JSON.stringify({ name, description, inputSchema })),
    0,
  );
  expect(bytes).toBeLessThanOrEqual(6_500);
});

describe("describe", () => {
  test("with no arguments, the index: the agent's routes grouped by parent, then the way on", async () => {
    expect((await call("describe", {})).split("\n")).toEqual([
      "GET /read/{desks,big,catalog,many} → read",
      "GET /read/desk/<id> → read",
      "GET /get/<product> → read",
      "GET /read/ui/capture → read",
      "POST /verb/desk/<id>/layout/set_layout → call",
      "POST /verb/echo/<who>/say → commit [echo]",
      "POST /fetch → commit",
      "POST /verb/desk/<id>/{delete,big} → commit, call",
      "POST /verb/desk/<id>/notes/add → call",
      "POST /verb/trading/<account>/draft/{clear,place} → stage, order",
      "POST /verb/trading/<account>/orders/<id>/{cancel,reprice} → order",
      "POST /verb/trading/<account>/positions/<symbol>/close → order",
      "every route may also refuse: 400 bad_ask, 429 rate_limited",
      "describe {under: <a line's path before its braces>} lists them, {route} documents one, {q} searches",
    ]);
  });

  test("under lists a path's routes with each one's tool, none where no tool calls it", async () => {
    expect((await call("describe", { under: "/verb/desk/<id>" })).split("\n")).toEqual([
      "POST /verb/desk/<id>/layout/set_layout — 200 the layout set → call",
      "POST /verb/desk/<id>/delete — 200 → commit",
      "POST /verb/desk/<id>/notes/add — 200 → call",
      "POST /verb/desk/<id>/big — 200 → call",
    ]);
    expect((await call("describe", { under: "verb/vault" })).split("\n")).toEqual(["POST /verb/vault/mint — 200 → none"]);
    await expect(call("describe", { under: "/verb/nothing" })).rejects.toThrow("no argument is the index");
  });

  test("q answers the rows sharing a word, a route's word first", async () => {
    const text = await call("describe", { q: "desk summary" });
    expect(text.split("\n")).toEqual([
      "GET /read/desk/<id> — 200 the capped summary → read",
      // `desks` is `desk`'s plural.
      "GET /read/desks — 200 one row per Desk → read",
      // A tie: the route of fewer words first.
      "POST /verb/desk/<id>/delete — 200 → commit",
      "POST /verb/desk/<id>/big — 200 → call",
      "POST /verb/desk/<id>/layout/set_layout — 200 the layout set → call",
      "POST /verb/desk/<id>/notes/add — 200 → call",
    ]);
    expect(await call("describe", { q: "nothing-like-it" })).toBe("");
  });

  test("route answers its summary, schema, scopes, effect and tool, a path matching it too; prose adds its doc", async () => {
    const [set] = JSON.parse(await call("describe", { route: "verb/desk/d1/layout/set_layout" }));
    expect(set).toEqual({
      method: "POST",
      route: "/verb/desk/<id>/layout/set_layout",
      summary: "200 the layout set",
      schema: { type: "object" },
      refusals: [],
      scopes: ["local", "agent", "page"],
      effect: "write",
      tool: "call",
    });
    const [prose] = JSON.parse(await call("describe", { route: "verb/desk/d1/layout/set_layout", prose: true }));
    expect(prose.doc).toBe("200 the layout set");
    const [desk] = JSON.parse(await call("describe", { route: "/read/desk/<id>" }));
    expect([desk.tool, desk.schema]).toEqual(["read", null]);
    const [say] = JSON.parse(await call("describe", { route: "/verb/echo/x/say" }));
    expect([say.plugin, say.tool]).toEqual(["echo", "commit"]);
    const [mint] = JSON.parse(await call("describe", { route: "verb/vault/mint" }));
    expect([mint.effect, mint.tool]).toEqual(["write", "none"]);
    const [socket] = JSON.parse(await call("describe", { route: "ws/live" }));
    expect([socket.effect, socket.tool]).toEqual([null, "none"]);
    await expect(call("describe", { route: "/read/nowhere" })).rejects.toThrow("describe with `q`");
  });

  test("schema answers one component of read/openapi", async () => {
    expect(JSON.parse(await call("describe", { schema: "Desk" }))).toEqual({ type: "object", required: ["id"] });
    await expect(call("describe", { schema: "Nothing" })).rejects.toThrow("no component Nothing");
  });
});

describe("describe at scale", () => {
  const synthetic = (doc: string): Row[] => [
    ...Array.from({ length: 90 }, (_, g) =>
      ["a", "b", "c"].map((name, i): Row => ({
        method: "POST",
        route: `/verb/group${g}/${name}`,
        scopes: ["local", "agent"],
        effect: i === 0 ? "write" : i === 1 ? "asks" : "order",
        summary: "s",
        doc,
      })),
    ).flat(),
    { method: "POST", route: "/verb/local/only", scopes: ["local"], effect: "write", summary: "s", doc },
  ];

  test("a 270-row catalog's index fits one answer, holds a POST line and no row without agent", async () => {
    serving(synthetic("d"));
    try {
      const text = await call("describe", {});
      expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
      expect(text).not.toContain("[page");
      expect(text).toContain("POST /verb/group0/");
      expect(text).not.toContain("local/only");
    } finally {
      serving(ROWS);
    }
  });

  test("a 60 KB doc comes in three pages that join to the whole; page 4 is an error", async () => {
    const doc = "é".repeat(30_000);
    serving([{ ...ROWS[0]!, route: "/read/long", doc }]);
    try {
      const [first, second, third] = await Promise.all([1, 2, 3].map((page) => call("describe", { route: "read/long", page, prose: true })));
      expect(first).toEndWith("\n[page 1 of 3: describe again with page: 2]");
      expect(second).toEndWith("\n[page 2 of 3: describe again with page: 3]");
      expect(third).toEndWith("\n[page 3 of 3]");
      const bodies = [first, second, third].map((text) => (text as string).replace(/\n\[page [^\]]*\]$/, ""));
      for (const text of [first, second, third]) expect(Buffer.byteLength(text as string)).toBeLessThanOrEqual(ANSWER_BYTES);
      expect(bodies.join("")).toBe(
        JSON.stringify([
          { method: "GET", route: "/read/long", summary: ROWS[0]!.summary, schema: null, refusals: [], scopes: ["local", "agent"], effect: "read", tool: "read", doc },
        ]),
      );
      await expect(call("describe", { route: "read/long", page: 4, prose: true })).rejects.toThrow("3 pages");
    } finally {
      serving(ROWS);
    }
  });
});

describe("the kernel's own catalog", () => {
  test("describe get/bars over GET /read/routes fits one answer, its words typed", async () => {
    serving((routes as { rows: Row[] }).rows);
    try {
      const text = await call("describe", { route: "get/bars" });
      expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
      expect(text).not.toContain("[page");
      const [bars] = JSON.parse(text);
      expect(bars.route).toBe("/get/bars");
      expect(bars.schema.required).toContain("timeframe");
    } finally {
      serving(ROWS);
    }
  });

  test("describe get/bars with prose fits one page, opens with bars' text and joins the shared rules", async () => {
    serving((routes as { rows: Row[] }).rows);
    openapi = wireDoc;
    try {
      const text = await call("describe", { route: "get/bars", prose: true });
      expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
      expect(text).not.toContain("[page");
      const [bars] = JSON.parse(text);
      expect(bars.summary).toStartWith("OHLCV bars");
      expect(bars.summary).not.toContain("the rules every data product shares");
      expect(bars.doc).toStartWith("OHLCV bars");
      expect(bars.doc).toContain("the rules every data product shares");
      expect(bars.doc).toContain("the next page of the clamped");
      expect(bars.doc).not.toContain("streams instead (`hold`");
      expect(bars.doc).not.toContain("`/get/<product>` row");
    } finally {
      openapi = OPENAPI;
      serving(ROWS);
    }
  });

  test("arm and resume are the agent's commit tool", async () => {
    serving((routes as { rows: Row[] }).rows);
    try {
      const lines = (await call("describe", { under: "/verb/strategies/<desk>/<id>/<name>" })).split("\n");
      const tool = (verb: string) => lines.find((line) => line.startsWith(`POST /verb/strategies/<desk>/<id>/<name>/${verb} `))?.split(" → ")[1];
      expect(["arm", "resume", "halt", "disarm"].map(tool)).toEqual(["commit", "commit", "call", "call"]);
    } finally {
      serving(ROWS);
    }
  });

  test("describe get/quotes with prose joins the `hold` rule bars do not take", async () => {
    serving((routes as { rows: Row[] }).rows);
    openapi = wireDoc;
    try {
      const text = await call("describe", { route: "get/quotes", prose: true });
      expect(text).toContain("the rules every data product shares");
      expect(text).toContain("#### `hold`: stream instead");
    } finally {
      openapi = OPENAPI;
      serving(ROWS);
    }
  });

  test("describe an order route fits one page and every $ref resolves through describe {schema}", async () => {
    const refsOf = (node: unknown, out: string[] = []): string[] => {
      if (Array.isArray(node)) node.forEach((v) => refsOf(v, out));
      else if (node && typeof node === "object") {
        const ref = (node as Record<string, unknown>).$ref;
        if (typeof ref === "string") out.push(ref);
        Object.values(node as Record<string, unknown>).forEach((v) => refsOf(v, out));
      }
      return out;
    };
    serving((routes as { rows: Row[] }).rows);
    openapi = wireDoc;
    try {
      const text = await call("describe", { route: "verb/trading/orders/equity/place" });
      expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
      expect(text).not.toContain("[page");
      const [place] = JSON.parse(text);
      expect(place.route).toBe("/verb/trading/orders/<class>/place");
      expect(place.doc).toBeUndefined();
      expect(place.refusals).toContainEqual({ status: 409, code: "no_route" });
      expect(place.refusals).toContainEqual({ status: 409, code: "not_bound" });
      expect(place.schema.required).toEqual(["kind"]);
      expect(Object.keys(place.schema.properties)).toEqual(expect.arrayContaining(["kind", "account", "ref_price", "intent_id"]));
      expect(place.schema.$defs).toBeUndefined();
      const refs = refsOf(place.schema);
      expect(refs.length).toBeGreaterThan(0);
      for (const ref of refs) {
        const name = ref.replace(/^#\/components\/schemas\//, "");
        expect(ref).toStartWith("#/components/schemas/");
        const resolved = JSON.parse(await call("describe", { schema: name }));
        expect(resolved).toBeObject();
      }
    } finally {
      openapi = OPENAPI;
      serving(ROWS);
    }
  });
});

describe("read", () => {
  test("a GET's JSON verbatim, its query spelled", async () => {
    expect(JSON.parse(await call("read", { route: "read/desks", query: { q: "main day" } }))).toEqual([{ id: "d1", name: "Main" }]);
    expect(asked.at(-1)).toBe("/read/desks?q=main%20day");
  });

  test("an Arrow answer decoded", async () => {
    const body = JSON.parse(await call("read", { route: "/get/bars", query: { symbols: "equity:AAPL" } }));
    expect(body.rows).toEqual([
      { start_dt: 60, close: 1.5 },
      { start_dt: 120, close: 2.5 },
    ]);
    expect(asked.at(-1)).toBe("/get/bars?symbols=equity%3AAAPL");
  });

  test("a PNG is MCP image content", async () => {
    const answer = await tool("read").answer!(taji, { route: "read/ui/capture", query: { of: "window" } });
    expect(answer).toEqual({ type: "image", data: Buffer.from(PNG).toString("base64"), mimeType: "image/png" });
    expect(asked.at(-1)).toBe("/read/ui/capture?of=window");
  });

  test("a refusal is an error: its status and the kernel's own words", async () => {
    await expect(call("read", { route: "read/desk/gone" })).rejects.toThrow(
      '404 {"error":"no_node","reason":"nothing at /read/desk/gone"}',
    );
  });

  test("a route the catalog lists no GET for is refused, naming describe", async () => {
    const before = asked.length;
    await expect(call("read", { route: "/read/nowhere" })).rejects.toThrow("describe lists them");
    await expect(call("read", { route: "/verb/echo/x/say" })).rejects.toThrow("is a `POST`: use `commit`");
    await expect(call("read", { route: "/verb/vault/mint" })).rejects.toThrow("no tool calls it");
    await expect(call("read", { route: "/ws/live" })).rejects.toThrow("no tool reads a socket or page asset");
    expect(asked.slice(before).every((one) => one === "/read/routes")).toBe(true);
  });
});

describe("unbudgeted", () => {
  test("all joins every page's rows and drops the cursor", async () => {
    const before = asked.length;
    const { body } = await bridge.get({ route: "get/bars", query: { paged: 1 } }, true);
    expect(body).toEqual({ meta: { source: "fake" }, rows: [{ start_dt: 1 }, { start_dt: 2 }, { start_dt: 3 }] });
    expect(asked.slice(before).filter((one) => one.startsWith("/get/"))).toEqual(["/get/bars?paged=1", "/get/bars?cursor=c1"]);
  });

  test("not all is the first page, its cursor kept", async () => {
    const { body } = await bridge.get({ route: "get/bars", query: { paged: 1 } }, false);
    expect(body).toEqual({ meta: { cursor: "c1", source: "fake" }, rows: [{ start_dt: 1 }, { start_dt: 2 }] });
  });

  test("a refused page throws with its status", async () => {
    await expect(bridge.get({ route: "read/desk/gone" }, true)).rejects.toThrow("404");
  });

  test("an Arrow answer comes back decoded", async () => {
    const body = (await bridge.get({ route: "get/bars" }, true)).body as { rows: unknown[] };
    expect(body.rows).toEqual([
      { start_dt: 60, close: 1.5 },
      { start_dt: 120, close: 2.5 },
    ]);
  });
});

describe("the 24 KB cut", () => {
  test("rows are paged under a cursor, every row kept", async () => {
    let page = JSON.parse(await call("read", { route: "read/many" }));
    const seen: number[] = [];
    for (;;) {
      seen.push(...page.rows.map((row: { i: number }) => row.i));
      if (!page.meta?.cursor) break;
      const text = await call("read", { route: "read/many", cursor: page.meta.cursor });
      expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
      page = JSON.parse(text);
    }
    expect(seen).toEqual(Array.from({ length: 2000 }, (_, i) => i));
  });

  test("a catalog read is a page of whole rows under a cursor, and the cursor's read returns the rest", async () => {
    const text = await call("read", { route: "read/catalog", query: { kind: "indicator" } });
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    const first = JSON.parse(text);
    expect(first.rows.length).toBeGreaterThan(0);
    expect(first.rows.length).toBeLessThan(CATALOG_ROWS.length);
    expect(first.rows).toEqual(CATALOG_ROWS.slice(0, first.rows.length));
    const rest: unknown[] = [];
    for (let page = first; page.meta?.cursor; ) {
      page = JSON.parse(await call("read", { route: "read/catalog", cursor: page.meta.cursor }));
      rest.push(...page.rows);
    }
    expect([...first.rows, ...rest]).toEqual(CATALOG_ROWS);
  });

  test("a span of bars is re-asked at a fitting limit, and the kernel's cursor continues it", async () => {
    const before = asked.length;
    const text = await call("read", { route: "get/bars", query: { symbols: "equity:AAPL", from: "2000-01-01", span: 1 } });
    const body = JSON.parse(text);
    const asks = asked.slice(before).filter((one) => one.startsWith("/get/bars"));
    expect(asks.length).toBe(2);
    expect(asks[1]).toMatch(/&limit=\d+$/);
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    expect(body.meta.cursor).toBe("kernel-cursor");
    expect(body.meta.fit).toBe(body.rows.length);
  });

  test("a span of a product that takes no limit is cut into pages, not re-asked", async () => {
    const before = asked.length;
    const text = await call("read", { route: "get/economic", query: { from: "2026-11-01", to: "2026-12-01" } });
    const body = JSON.parse(text);
    expect(asked.slice(before).filter((one) => one.startsWith("/get/economic")).length).toBe(1);
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    expect(typeof body.meta.cursor).toBe("string");
  });

  test("an answer with no rows is cut by its keys, a key too big for a page truncated", async () => {
    const text = await call("read", { route: "read/big" });
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    expect(JSON.parse(text).text).toMatchObject({ truncated: true, bytes: 40_002 });
  });
});

/** A tool called through the bridge: its text, and whether it is an MCP error. */
async function through(name: string, args: Record<string, unknown>, by = bridge): Promise<{ text: string; isError: boolean }> {
  const answer: ToolAnswer = await by.call(name, args);
  return { text: (answer.content[0] as { text: string }).text, isError: answer.isError === true };
}

/** The `/ws/live` socket of `bridge` and of each of `more` authed, so a frame sent now is heard. */
async function live(...more: (typeof bridge)[]): Promise<void> {
  // The first request Taji answers opens a bridge's socket.
  for (const one of [bridge, ...more]) await one.call("describe", {});
  while (sockets.size < 1 + more.length) {
    await guarded(new Promise<void>((resolve) => socketWaiters.push(resolve)), "authed /ws/live socket");
  }
}

describe("call, commit, stage and order", () => {
  test("call posts the body verbatim to the filled path and answers the 200 body; no body posts {}", async () => {
    const given = { layout: "2x1", panes: [{ kind: "chart" }] };
    expect(await through("call", { route: "verb/desk/d1/layout/set_layout", body: given })).toEqual({
      text: JSON.stringify({ posted: "/verb/desk/d1/layout/set_layout" }),
      isError: false,
    });
    expect(posted.at(-1)).toEqual({ path: "/verb/desk/d1/layout/set_layout", body: given });
    await through("call", { route: "/verb/desk/d1/layout/set_layout" });
    expect(posted.at(-1)).toEqual({ path: "/verb/desk/d1/layout/set_layout", body: {} });
  });

  test("stage posts a trading verb no venue hears", async () => {
    expect((await through("stage", { route: "verb/trading/taji_sim/draft/clear" })).isError).toBe(false);
    expect(posted.at(-1)).toEqual({ path: "/verb/trading/taji_sim/draft/clear", body: {} });
  });

  test("commit of fetch posts /fetch", async () => {
    expect((await through("commit", { route: "fetch", body: { symbols: "equity:AAPL" } })).isError).toBe(false);
    expect(posted.at(-1)).toEqual({ path: "/fetch", body: { symbols: "equity:AAPL" } });
  });

  test("a plugin row's bound segment matches a filled path through commit", async () => {
    expect((await through("commit", { route: "verb/echo/ann/say", body: { text: "hi" } })).isError).toBe(false);
    expect(posted.at(-1)).toEqual({ path: "/verb/echo/ann/say", body: { text: "hi" } });
  });

  test("each refusal names what to do instead, and nothing is posted", async () => {
    const before = posted.length;
    const refusals = [
      ["call", "verb/desk/d1/delete", "/verb/desk/<id>/delete is `asks`: use `commit`"],
      ["call", "verb/trading/taji_sim/draft/clear", "/verb/trading/<account>/draft/clear is `stage`: use `stage`"],
      ["order", "verb/trading/taji_sim/draft/clear", "/verb/trading/<account>/draft/clear is `stage`: use `stage`"],
      ["stage", "verb/trading/taji_sim/draft/place", "/verb/trading/<account>/draft/place is `order`: use `order`"],
      ["stage", "verb/trading/taji_sim/orders/o1/cancel", "/verb/trading/<account>/orders/<id>/cancel is `order`: use `order`"],
      ["commit", "verb/desk/d1/notes/add", "/verb/desk/<id>/notes/add is `write`: use `call`"],
      ["order", "verb/desk/d1/notes/add", "/verb/desk/<id>/notes/add is `write`: use `call`"],
      ["order", "fetch", "/fetch is `asks`: use `commit`"],
      ["call", "read/desks", "/read/desks is a `GET`: use `read`"],
      ["call", "verb/nowhere", "/verb/nowhere: no route of the catalog; `describe` lists them"],
      ["call", "verb/desk/d1/notes/add?text=hi", "a `POST` takes no query: put it in `body`"],
    ];
    for (const [name, route, refusal] of refusals) {
      expect(await through(name as string, { route })).toEqual({ text: refusal as string, isError: true });
    }
    expect(posted.length).toBe(before);
  });

  test("a route the token's scope does not open is the kernel's to refuse: its 403 reaches the agent as it said it", async () => {
    expect(await through("call", { route: "verb/vault/mint" })).toEqual({
      text: `403 ${JSON.stringify({ error: "scope", reason: MINT_REFUSED })}`,
      isError: true,
    });
    expect(posted.at(-1)?.path).toBe("/verb/vault/mint");
  });

  test("a 409 is an error with its status and the kernel's JSON; a park is not, and names wait and its row", async () => {
    expect(await through("commit", { route: "verb/desk/d1/delete" })).toEqual({
      text: `409 ${JSON.stringify({ error: "conflict", reason: "the desk is open" })}`,
      isError: true,
    });
    const parked = await through("order", { route: "verb/trading/taji_sim/positions/AAPL/close" });
    expect(parked.isError).toBe(false);
    const [json, note] = parked.text.split("\n");
    expect(JSON.parse(String(json)).approval).toBe("ap1");
    expect(note).toContain("`wait` on `approvals`");
    expect(note).toContain("`read/approvals/<id>`");
  });

  test("a 202 naming a node answers that node's frames, an unrelated one heard first", async () => {
    await live();
    const { text, isError } = await through("call", { route: "verb/desk/d1/notes/add", body: { text: "hi" } });
    expect(isError).toBe(false);
    expect(JSON.parse(text)).toEqual({
      node: "desk/d1/notes",
      outcome: { notes: ["hi"] },
      frames: [{ event: "changed", path: "desk/d1/notes" }],
    });
  });

  test("a 202 whose node hears nothing within the bound is pending, naming wait and read", async () => {
    await live(hasty);
    const frames = FRAMES["/verb/desk/d1/notes/add"];
    FRAMES["/verb/desk/d1/notes/add"] = ["desk/d2/notes"];
    try {
      const { text, isError } = await through("call", { route: "verb/desk/d1/notes/add" }, hasty);
      expect(isError).toBe(false);
      const [json, note] = text.split("\n");
      expect(JSON.parse(String(json))).toEqual({ node: "desk/d1/notes", outcome: "pending", frames: [] });
      expect(note).toContain("`wait`");
      expect(note).toContain("`read`");
    } finally {
      FRAMES["/verb/desk/d1/notes/add"] = frames!;
    }
  });

  test("an answer past ANSWER_BYTES is cut with the note", async () => {
    const { text } = await through("call", { route: "verb/desk/d1/big" });
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(ANSWER_BYTES);
    expect(text).toEndWith("the answer goes on: `read` what it changed]");
  });
});

describe("an order verb's 202 waits on the order's own outcome", () => {
  type Frames = (string | { failed: string; err: string })[];
  /** The two bodies an agent places by, and the node each one's 202 names. */
  const FORMS = [
    { by: "rev", body: { rev: "r1" }, node: (acct: string, _intent: string) => `trading/${acct}/draft` },
    {
      by: "draft",
      body: { draft: { symbol: "equity:AAPL", side: "buy", qty: 1, order_type: "limit", price: 41, spot: 41.2 } },
      node: (acct: string, intent: string) => `trading/${acct}/orders/${intent}`,
    },
  ];
  for (const { by, body, node } of FORMS) {
    const place = (acct: string, intent: string, frames: Frames, row?: unknown, via = bridge) => {
      const path = `/verb/trading/${acct}/draft/place`;
      ANSWERS[path] = { status: 202, body: { node: node(acct, intent), intent_id: intent } };
      FRAMES[path] = frames;
      if (row) ORDERS[`${acct}/${intent}`] = row;
      return through("order", { route: `verb/trading/${acct}/draft/place`, body }, via);
    };

    test(`by ${by}: a place the venue took answers its row, though the ticket changed first`, async () => {
      await live();
      for (const row of [
        { intent_id: "i1", state: "Acked", answer: "PLACED BUY LMT 41.00" },
        { intent_id: "i1", state: "Filled", answer: "FILLED BUY LMT 41.00" },
      ]) {
        const { text, isError } = await place("okay", "i1", ["trading/okay/draft", "trading/okay/orders/i1"], row);
        expect(isError, text).toBe(false);
        expect(JSON.parse(text)).toMatchObject({ intent_id: "i1", outcome: row });
      }
    });

    test(`by ${by}: a place refused after the 202 is an error in the kernel's words, with its intent id`, async () => {
      await live();
      const why = "REFUSED · 429 rate limited, retry after 36 s";
      const said = { text: `place refused: ${why} (intent_id r1)`, isError: true };
      const row = { intent_id: "r1", state: "Rejected", why };
      expect(await place("refused", "r1", ["trading/refused/draft", "trading/refused/orders/r1"], row)).toMatchObject(said);
      expect(await place("framed", "r1", [{ failed: node("framed", "r1"), err: why }]), "framed on the 202's node").toMatchObject(said);
    });

    test(`by ${by}: a place the venue has not answered within the bound, or whose answer it lost, is sent, never placed or refused`, async () => {
      await live(hasty);
      const lost = { intent_id: "s1", state: "PendingIntent", answer: "UNCONFIRMED · network: operation timed out" };
      for (const [acct, row] of [["silent", undefined], ["lost", lost]] as const) {
        const { text, isError } = await place(acct, "s1", [`trading/${acct}/draft`, ...(row ? [`trading/${acct}/orders/s1`] : [])], row, hasty);
        expect(isError, text).toBe(false);
        const [json, note] = text.split("\n");
        expect(JSON.parse(String(json))).toMatchObject({ intent_id: "s1", outcome: "pending" });
        expect(note).toBe(`sent; no answer from ${acct} yet (intent_id s1); \`read\` trading/${acct}/orders/s1 for its state`);
      }
    });

    test(`by ${by}: a place held for approval says so and where its result is read`, async () => {
      await live();
      const path = "/verb/trading/asks/draft/place";
      ANSWERS[path] = { status: 202, body: { approval: "ap2", expires_at: "2026-11-16T15:00:00Z", window: "taji" } };
      const { text, isError } = await through("order", { route: path.slice(1), body });
      expect(isError, text).toBe(false);
      const [json, note] = text.split("\n");
      expect(JSON.parse(String(json))).toEqual(ANSWERS[path]!.body);
      expect(note).toMatch(/^held for the user's approval.*`read\/approvals\/<id>`/);
    });
  }

  test("the user's ticket refused meanwhile is no answer to an order placed by its terms", async () => {
    await live();
    const path = "/verb/trading/both/draft/place";
    ANSWERS[path] = { status: 202, body: { node: "trading/both/orders/b1", intent_id: "b1" } };
    FRAMES[path] = [{ failed: "trading/both/draft", err: "the user's own refusal" }, "trading/both/orders/b1"];
    ORDERS["both/b1"] = { intent_id: "b1", state: "Acked", answer: "PLACED BUY LMT 41.00" };
    const { text, isError } = await through("order", { route: path.slice(1), body: FORMS[1]!.body });
    expect(isError, text).toBe(false);
    expect(JSON.parse(text)).toMatchObject({ outcome: ORDERS["both/b1"] });
  });

  test("a call the host cancelled before its post is not sent", async () => {
    await live();
    const path = "/verb/trading/held/draft/place";
    const before = posted.length;
    const cancelled = new AbortController();
    const answered = bridge.call("order", { route: "verb/trading/held/draft/place", body: { rev: "r9" } }, cancelled.signal);
    cancelled.abort();
    const answer = await answered;
    expect(answer.isError).toBe(true);
    expect(posted.slice(before).filter((one) => one.path === path)).toEqual([]);
  });

  test("a cancel the venue refused is an error in the venue's words", async () => {
    await live();
    const path = "/verb/trading/held/orders/c1/cancel";
    ANSWERS[path] = { status: 202, body: { node: "trading/held/orders/c1" } };
    FRAMES[path] = [{ failed: "trading/held/orders/c1", err: "rate limited, retry after 55 s" }];
    ORDERS["held/c1"] = { intent_id: "c1", state: "Acked", answer: "PLACED BUY LMT 41.00" };
    const { text, isError } = await through("order", { route: "verb/trading/held/orders/c1/cancel" });
    expect(isError).toBe(true);
    expect(text).toBe("cancel refused: rate limited, retry after 55 s");
  });

  test("a cancel of an order that already filled answers the kernel's words alone", async () => {
    await live();
    const path = "/verb/trading/done/orders/f1/cancel";
    const err = "f1 was ALREADY FILLED, nothing to cancel";
    ANSWERS[path] = { status: 202, body: { node: "trading/done/orders/f1" } };
    FRAMES[path] = [{ failed: "trading/done/orders/f1", err }];
    ORDERS["done/f1"] = { intent_id: "f1", state: "Filled", answer: "ALREADY FILLED" };
    const { text, isError } = await through("order", { route: "verb/trading/done/orders/f1/cancel" });
    expect(isError).toBe(true);
    expect(text).toBe(`cancel refused: ${err}`);
  });

  test("a cancel whose order ended answers the ended row", async () => {
    await live();
    const path = "/verb/trading/gone/orders/c2/cancel";
    ANSWERS[path] = { status: 202, body: { node: "trading/gone/orders/c2" } };
    FRAMES[path] = ["trading/gone/orders/c2"];
    ORDERS["gone/c2"] = { intent_id: "c2", state: "Canceled", answer: "CANCELLED" };
    const { text, isError } = await through("order", { route: "verb/trading/gone/orders/c2/cancel" });
    expect(isError).toBe(false);
    expect(JSON.parse(text).outcome.state).toBe("Canceled");
  });

  /**
   * `<acct>/r1` repriced as the kernel does it: the ask framed while the row still reads `was`, and `then`, the
   * venue's answer, once the bridge has read that row.
   */
  const reprice = (
    acct: string,
    body: Record<string, unknown>,
    was: Record<string, unknown>,
    then: () => void = () => {},
    frames: (string | { failed: string; err: string })[] = [`trading/${acct}/orders/r1`],
    by = bridge,
  ) => {
    const node = `trading/${acct}/orders/r1`;
    ANSWERS[`/verb/${node}/reprice`] = { status: 202, body: { node } };
    FRAMES[`/verb/${node}/reprice`] = frames;
    ORDERS[`${acct}/r1`] = { intent_id: "r1", item: "equity:SPY", state: "Acked", successor: null, ...was };
    ONCE_READ[`${acct}/r1`] = then;
    return through("order", { route: `verb/${node}/reprice`, body }, by);
  };
  const moved = (acct: string, to: Record<string, unknown>) => () => {
    ORDERS[`${acct}/r1`] = { ...(ORDERS[`${acct}/r1`] as object), ...to };
    frame(`trading/${acct}/orders/r1`);
  };

  test("a reprice answers the price asked for, never the old one its first frame still reads", async () => {
    await live();
    const { text, isError } = await reprice("move", { price: 689.5 }, { price_now: "690" }, moved("move", { price_now: "689.50" }));
    expect(isError).toBe(false);
    expect(JSON.parse(text).outcome).toMatchObject({ intent_id: "r1", price_now: "689.50" });
  });

  test("a reprice the venue refused is an error in its words, not the old price", async () => {
    await live();
    const refused = () => frame("trading/keep/orders/r1", "price outside the band");
    const { text, isError } = await reprice("keep", { price: 689.5 }, { price_now: "690" }, refused);
    expect(isError).toBe(true);
    expect(text).toBe("reprice refused: price outside the band");
  });

  test("a reprice not seen within the bound is sent, and states no price", async () => {
    await live(hasty);
    const { text, isError } = await reprice("slow", { price: 689.5 }, { price_now: "690" }, undefined, undefined, hasty);
    expect(isError).toBe(false);
    const [json, note] = text.split("\n");
    expect(JSON.parse(String(json))).toEqual({ node: "trading/slow/orders/r1", outcome: "pending", frames: [] });
    expect(note).toContain("sent; no answer from slow yet");
    expect(text).not.toContain("690");
  });

  test("a reprice of an order that filled first answers the filled row", async () => {
    await live();
    const filled = moved("fast", { price_now: null, state: "Filled" });
    const { text, isError } = await reprice("fast", { price: 689.5 }, { price_now: "690" }, filled);
    expect(isError).toBe(false);
    expect(JSON.parse(text).outcome.state).toBe("Filled");
  });

  test("a reprice the venue took as a new order answers that order's row", async () => {
    await live();
    ORDERS["anew/r2"] = { intent_id: "r2", state: "Acked", price_now: "689.5" };
    const placed = moved("anew", { price_now: null, state: "Canceled", successor: "r2" });
    const { text, isError } = await reprice("anew", { price: "689.5" }, { price_now: "690" }, placed);
    expect(isError).toBe(false);
    expect(JSON.parse(text).outcome).toMatchObject({ intent_id: "r2", price_now: "689.5" });
  });

  const EXITS = [
    { leg: "take", tranche: 0, price: "700" },
    { leg: "stop", tranche: 0, price: "680" },
    { leg: "stop", tranche: 1, price: "675" },
  ];
  test("a reprice of one exit waits on that exit's price, not its order's", async () => {
    await live();
    const held = [EXITS[0], EXITS[1], { ...EXITS[2], price: "690" }];
    const { text, isError } = await reprice(
      "exit",
      { price: 690, leg: "stop", tranche: 1 },
      { price_now: "690", held: EXITS },
      moved("exit", { held }),
    );
    expect(isError).toBe(false);
    expect(JSON.parse(text).outcome.held).toEqual(held);
  });

  test("an exit's reprice refused on its item's plan alone is an error; another item's refusal is not", async () => {
    await live();
    const refused = [
      { failed: "trading/bare/plans/equity:QQQ", err: "not this one" },
      { failed: "trading/bare/plans/equity:SPY", err: "720.001 is off the tick 0.01" },
    ];
    const { text, isError } = await reprice("bare", { price: 720.001, leg: "stop" }, { price_now: "690", held: EXITS }, undefined, refused);
    expect(isError).toBe(true);
    expect(text).toBe("reprice refused: 720.001 is off the tick 0.01");
  });

  const close = (acct: string, symbol: string, intent: string, frames: (string | { failed: string; err: string })[], by = bridge) => {
    const path = `/verb/trading/${acct}/positions/${symbol}/close`;
    ANSWERS[path] = { status: 202, body: { node: `trading/${acct}/positions/${decodeURIComponent(symbol)}`, intent_id: intent } };
    FRAMES[path] = frames;
    return through("order", { route: `verb/trading/${acct}/positions/${symbol}/close` }, by);
  };

  test("a close whose order the venue rejected is an error in the venue's words, not an order it withdrew", async () => {
    await live();
    ORDERS["flat/x0"] = { intent_id: "x0", item: "equity:INTC", state: "Canceled" };
    ORDERS["flat/x1"] = { intent_id: "x1", item: "equity:INTC", state: "Rejected", why: "REFUSED · 429 rate limited" };
    const { text, isError } = await close("flat", "INTC", "x1", ["trading/flat/orders/x0", "trading/flat/orders/x1"]);
    expect(isError).toBe(true);
    expect(text).toBe("close refused: REFUSED · 429 rate limited (intent_id x1)");
  });

  test("a close refused after the 202 answers that refusal, not no answer", async () => {
    await live();
    ORDERS["typed/z1"] = { intent_id: "z1", item: "equity:INTC", state: "Rejected", why: "REFUSED · market closed" };
    const { text, isError } = await close("typed", "equity%3AINTC", "z1", ["trading/typed/orders/z1"]);
    expect(isError).toBe(true);
    expect(text).toBe("close refused: REFUSED · market closed (intent_id z1)");
  });

  test("a close that sent nothing answers the refusal framed on its order", async () => {
    await live();
    const err = "close INTC: c9 not confirmed cancelled (timeout); nothing sent";
    const { text, isError } = await close("stuck", "INTC", "n1", [
      { failed: "trading/stuck/account", err },
      { failed: "trading/stuck/orders/n1", err },
    ]);
    expect(isError).toBe(true);
    expect(text).toBe(`close refused: ${err} (intent_id n1)`);
  });

  test("a close with no frame of its own order heard is sent, never closed", async () => {
    await live(hasty);
    ORDERS["quiet/q0"] = { intent_id: "q0", item: "equity:INTC", state: "Canceled" };
    const { text, isError } = await close("quiet", "INTC", "q1", ["trading/quiet/orders/q0"], hasty);
    expect(isError).toBe(false);
    expect(text.split("\n")[1]).toContain("sent; no answer from quiet yet (intent_id q1)");
  });
});

describe("wait", () => {
  test("the bound running out answers timeout", async () => {
    await live();
    expect(JSON.parse((await through("wait", { path: "desks", timeout_ms: 100 })).text)).toMatchObject({
      event: "timeout",
      path: "desks",
      timeout_ms: 100,
    });
  });

  test("a change landing between a tool's answer and the wait is heard from that answer's seq", async () => {
    await live();
    const answer = await bridge.call("read", { route: "read/desks" });
    const seq = Number(/^seq: (\d+)$/.exec((answer.content.at(-1) as { text: string }).text)?.[1]);
    expect(seq).toBeLessThanOrEqual(liveSeq);
    frame("flows");
    const changed = liveSeq;
    expect(JSON.parse((await through("wait", { path: "flows", since: seq, timeout_ms: 60_000 })).text)).toEqual({
      event: "changed",
      path: "flows",
      seq: changed,
    });
  });

  test("a change under the path answers changed with its seq", async () => {
    await live();
    const registered = nextWait();
    const waiting = through("wait", { path: "desks", timeout_ms: 60_000 });
    await registered;
    frame("desks/d9");
    expect(JSON.parse((await waiting).text)).toEqual({ event: "changed", path: "desks/d9", seq: liveSeq });
  });
});
