// `run` over a stub bridge and a recording `Io`: grammar, exit codes and what reaches `get` and `call`; then
// `connect` against a fake kernel, for which token file and scope `--wire-token` picks.
import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { Row } from "./catalog";
import { connect, type Io, run } from "./cli";
import { unauthorized } from "./stub";
import { blocks, said, type TajiTools, type ToolAnswer } from "./tools";

type Get = { args: { route: string; query?: Record<string, unknown> }; all: boolean };
type Called = { name: string; args: Record<string, unknown> };

function harness(answers: { get?: unknown; call?: ToolAnswer; stdin?: string; untrusted?: string[] } = {}) {
  const gets: Get[] = [];
  const calls: Called[] = [];
  const out: string[] = [];
  const err: string[] = [];
  const written: { path: string; data: string | Uint8Array }[] = [];
  const scopes: string[] = [];
  const taji = {
    async get(args: Get["args"], all: boolean) {
      gets.push({ args, all });
      if (answers.get instanceof Error) throw answers.get;
      return { body: answers.get, untrusted: answers.untrusted ?? [] } as never;
    },
    async call(name: string, args: Record<string, unknown>) {
      calls.push({ name, args });
      return answers.call ?? said("{}");
    },
  };
  const io: Io = {
    out: async (text) => void out.push(text),
    err: (text) => void err.push(text),
    stdin: async () => answers.stdin ?? "",
    write: async (path, data) => void written.push({ path, data }),
  };
  const open = (scope: string) => {
    scopes.push(scope);
    return taji;
  };
  return { io, gets, calls, scopes, out, err, written, go: (...argv: string[]) => run(argv, open, io) };
}

const PAGE = { meta: { source: "x" }, rows: [{ start_dt: 1 }, { start_dt: 2 }] };

describe("read", () => {
  test("--out reads every page, writes the object and prints the summary", async () => {
    const h = harness({ get: PAGE });
    expect(await h.go("read", "get/bars", "symbols=equity:SPY", "--out", "spy.json")).toBe(0);
    expect(h.gets).toEqual([{ args: { route: "get/bars", query: { symbols: "equity:SPY" } }, all: true }]);
    const path = resolve("spy.json");
    expect(h.written).toEqual([{ path, data: JSON.stringify(PAGE) }]);
    expect(h.out).toEqual([`${JSON.stringify({ out: path, bytes: Buffer.byteLength(JSON.stringify(PAGE)), rows: 2 })}\n`]);
  });

  test("a body without rows is written as it is, its summary without rows", async () => {
    const h = harness({ get: { a: 1 } });
    expect(await h.go("read", "read/desks", "--out", "d.json")).toBe(0);
    expect(JSON.parse(h.out[0] as string)).toEqual({ out: resolve("d.json"), bytes: 7 });
  });

  test("without --out it is one request and the JSON on stdout", async () => {
    const h = harness({ get: PAGE });
    expect(await h.go("read", "get/bars?cursor=c1")).toBe(0);
    expect(h.gets).toEqual([{ args: { route: "get/bars?cursor=c1" }, all: false }]);
    expect(h.out).toEqual([`${JSON.stringify(PAGE)}\n`]);
    expect(h.written).toEqual([]);
  });

  test("an inline query and key=value words both reach the args", async () => {
    const h = harness({ get: PAGE });
    await h.go("read", "get/bars?timeframe=D", "from=2026-10-01", "note=a=b");
    expect(h.gets[0]?.args).toEqual({ route: "get/bars?timeframe=D", query: { from: "2026-10-01", note: "a=b" } });
  });

  test("a refusal is exit 1 with the message, nothing written", async () => {
    const h = harness({ get: new Error('404 {"error":"no_node"}') });
    expect(await h.go("read", "get/nothing", "--out", "x.json")).toBe(1);
    expect(h.err).toEqual(['taji-cli: 404 {"error":"no_node"}']);
    expect(h.written).toEqual([]);
    expect(h.out).toEqual([]);
  });

  test("a PNG without --out is a usage error naming --out; with it, the bytes", async () => {
    const png = { type: "image", data: Buffer.from("png").toString("base64"), mimeType: "image/png" };
    const bare = harness({ get: png });
    expect(await bare.go("read", "read/ui/capture")).toBe(2);
    expect(bare.err.join("\n")).toContain("--out");
    expect(bare.out).toEqual([]);
    const filed = harness({ get: png });
    expect(await filed.go("read", "read/ui/capture", "--out", "c.png")).toBe(0);
    expect(filed.written).toEqual([{ path: resolve("c.png"), data: Buffer.from("png") }]);
    expect(JSON.parse(filed.out[0] as string)).toEqual({ out: resolve("c.png"), bytes: 3 });
  });

  test("each stamp the answer carried is one provenance line on stderr, stdout the bare JSON", async () => {
    const h = harness({ get: PAGE, untrusted: ["vendor; source=news", "plugin; source=hello"] });
    expect(await h.go("read", "get/news")).toBe(0);
    expect(h.out).toEqual([`${JSON.stringify(PAGE)}\n`]);
    expect(h.err).toEqual(blocks(["vendor; source=news", "plugin; source=hello"]));
  });

  test("--out's summary lists the stamps, and the lines go to stderr", async () => {
    const h = harness({ get: PAGE, untrusted: ["vendor; source=news"] });
    expect(await h.go("read", "get/news", "--out", "n.json")).toBe(0);
    expect(JSON.parse(h.out[0] as string)).toMatchObject({ out: resolve("n.json"), rows: 2, untrusted: ["vendor; source=news"] });
    expect(h.err).toEqual(blocks(["vendor; source=news"]));
  });

  test("an unstamped answer prints no line and its summary has no untrusted", async () => {
    const h = harness({ get: PAGE });
    await h.go("read", "get/bars", "--out", "b.json");
    expect(h.err).toEqual([]);
    expect(JSON.parse(h.out[0] as string)).not.toHaveProperty("untrusted");
  });

  test("a word without = is a usage error", async () => {
    const h = harness();
    expect(await h.go("read", "get/bars", "SPY")).toBe(2);
    expect(h.gets).toEqual([]);
  });
});

describe("describe", () => {
  test("each form maps to the tool's argument and the text is verbatim", async () => {
    const h = harness({ call: said("GET /get/<product>") });
    for (const argv of [[], ["get/bars"], ["--under", "get"], ["--q", "bars"], ["--q", "bars", "--page", "2"]]) {
      expect(await h.go("describe", ...argv)).toBe(0);
    }
    expect(h.calls).toEqual([
      { name: "describe", args: {} },
      { name: "describe", args: { route: "get/bars" } },
      { name: "describe", args: { under: "get" } },
      { name: "describe", args: { q: "bars" } },
      { name: "describe", args: { q: "bars", page: 2 } },
    ]);
    expect(h.out[0]).toBe("GET /get/<product>\n");
  });

  test("more than one of route, --under and --q, or a bad page, is usage", async () => {
    const h = harness();
    expect(await h.go("describe", "get/bars", "--q", "x")).toBe(2);
    expect(await h.go("describe", "--under", "a", "--q", "x")).toBe(2);
    expect(await h.go("describe", "--page", "0")).toBe(2);
    expect(h.calls).toEqual([]);
  });

  test("a refusal is exit 1", async () => {
    const h = harness({ call: said("no route matches x", true) });
    expect(await h.go("describe", "x")).toBe(1);
    expect(h.err).toEqual(["taji-cli: no route matches x"]);
  });
});

describe("call", () => {
  test("route and body, as an argument or from stdin; the first line only on stdout", async () => {
    const h = harness({ call: said('{"ok":true}\nsecond line'), stdin: '{"from":"stdin"}' });
    expect(await h.go("call", "verb/desk/d1/notes/add", '{"text":"hi"}')).toBe(0);
    expect(await h.go("call", "verb/desk/d1/notes/add", "-")).toBe(0);
    expect(await h.go("call", "verb/ui/ping")).toBe(0);
    expect(h.calls).toEqual([
      { name: "call", args: { route: "verb/desk/d1/notes/add", body: { text: "hi" } } },
      { name: "call", args: { route: "verb/desk/d1/notes/add", body: { from: "stdin" } } },
      { name: "call", args: { route: "verb/ui/ping" } },
    ]);
    expect(h.out).toEqual(['{"ok":true}\n', '{"ok":true}\n', '{"ok":true}\n']);
    expect(h.err[0]).toBe("taji-cli: second line");
  });

  test("a held answer is exit 3, the kernel's line on stdout and the sentence naming the id", async () => {
    const line = '{"approval":"ap1","expires_at":"2026-11-16T15:00:00Z","window":"approvals"}';
    const h = harness({ call: said(`${line}\nheld for the user's approval in Taji's window; \`wait\` on \`approvals\``) });
    expect(await h.go("call", "verb/ui/settings/set", "{}")).toBe(3);
    expect(h.out).toEqual([`${line}\n`]);
    expect(h.err).toEqual([
      "taji-cli: held, not done: approve it in Taji's window; `taji-cli wait approvals`, then `taji-cli read read/approvals/ap1`",
    ]);
  });

  test("a first line that is not an object with approval is not held", async () => {
    const h = harness({ call: said('{"node":"x","outcome":null}') });
    expect(await h.go("call", "verb/x", "{}")).toBe(0);
  });

  test("an isError answer is exit 1 on stderr", async () => {
    const h = harness({ call: said("verb/x is `order`: use `order`", true) });
    expect(await h.go("call", "verb/x", "{}")).toBe(1);
    expect(h.err).toEqual(["taji-cli: verb/x is `order`: use `order`"]);
    expect(h.out).toEqual([]);
  });

  test("a body that is not a JSON object is usage, nothing called", async () => {
    const h = harness();
    expect(await h.go("call", "verb/x", "[1]")).toBe(2);
    expect(await h.go("call", "verb/x", "nope")).toBe(2);
    expect(await h.go("call", "verb/x", "7")).toBe(2);
    expect(h.calls).toEqual([]);
  });
});

describe("commit, stage, order and wait", () => {
  const HELD = '{"approval":"ap2","expires_at":"2026-11-16T15:00:00Z","window":"approvals"}';

  test("order posts through the order tool; its 202 approval is exit 3", async () => {
    const h = harness({ call: said(`${HELD}\nheld for the user's approval in Taji's window`) });
    const body = '{"symbol":"equity:SPY","side":"buy","qty":1}';
    expect(await h.go("order", "verb/trading/taji_sim/account/market", body)).toBe(3);
    expect(h.calls).toEqual([
      { name: "order", args: { route: "verb/trading/taji_sim/account/market", body: JSON.parse(body) } },
    ]);
    expect(h.out).toEqual([`${HELD}\n`]);
  });

  test("stage posts through the stage tool", async () => {
    const h = harness({ call: said('{"node":"trading/taji_sim/draft","rev":"r1"}') });
    expect(await h.go("stage", "verb/trading/taji_sim/draft/clear")).toBe(0);
    expect(h.calls).toEqual([{ name: "stage", args: { route: "verb/trading/taji_sim/draft/clear" } }]);
  });

  test("commit posts through the commit tool; an answer is exit 0", async () => {
    const h = harness({ call: said('{"ok":true}') });
    expect(await h.go("commit", "verb/desk/d1/delete")).toBe(0);
    expect(h.calls).toEqual([{ name: "commit", args: { route: "verb/desk/d1/delete" } }]);
  });

  test("wait maps its path and flags to the wait tool and prints its answer", async () => {
    const h = harness({ call: said('{"event":"changed","path":"approvals","seq":7}') });
    expect(await h.go("wait", "approvals", "--timeout", "500", "--since", "6")).toBe(0);
    expect(await h.go("wait", "approvals")).toBe(0);
    expect(h.calls).toEqual([
      { name: "wait", args: { path: "approvals", timeout_ms: 500, since: 6 } },
      { name: "wait", args: { path: "approvals" } },
    ]);
    expect(h.out[0]).toBe('{"event":"changed","path":"approvals","seq":7}\n');
    expect(await h.go("wait")).toBe(2);
    expect(await h.go("wait", "approvals", "--timeout", "soon")).toBe(2);
  });

  test("--wire-token opens the local scope on any verb; without it, the agent's", async () => {
    const h = harness();
    await h.go("call", "verb/x", "{}");
    await h.go("order", "verb/x", "{}", "--wire-token");
    await h.go("read", "read/desks", "--wire-token");
    expect(h.scopes).toEqual(["agent", "local", "local"]);
  });
});

describe("usage", () => {
  test("no arguments, an unknown verb or an unknown flag print the usage block", async () => {
    for (const argv of [[], ["frob"], ["read", "x", "--frob"], ["describe", "--out", "f"]]) {
      const h = harness();
      expect(await h.go(...argv)).toBe(2);
      expect(h.err[0]?.split("\n").every((line) => line.startsWith("taji-cli: "))).toBe(true);
      expect(h.err[0]).toContain("taji-cli describe");
    }
  });
});

describe("connect", () => {
  const ROWS: Row[] = [
    { method: "POST", route: "/verb/trading/<account>/account/market", scopes: ["local", "page"], effect: "order", summary: "202", doc: "202", refusals: [] },
    { method: "GET", route: "/get/news", scopes: ["local", "agent", "page"], effect: "read", summary: "news", doc: "news", refusals: [] },
    { method: "POST", route: "/verb/link/vault/mint", scopes: ["local", "sheet"], effect: "write", summary: "200", doc: "200", refusals: [] },
  ];
  /** The token each request carried, and every `POST` path. */
  const carried: string[] = [];
  const posted: string[] = [];
  const fake = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(request): Promise<Response> {
      const url = new URL(request.url);
      const given = request.headers.get("x-taji-token");
      // The bridge's nonce; `/ws/live` sends its token in its first message, not a header.
      if (given === null) return unauthorized(request, fake.port!, ["wire-tok", "agent-tok"]);
      carried.push(given);
      if (request.method === "POST") {
        posted.push(url.pathname);
        const row = ROWS.find((one) => one.method === "POST" && one.route === url.pathname);
        if (given === "agent-tok" && row && !row.scopes.includes("agent")) {
          return Response.json({ error: "scope", reason: `${row.route} answers local, not agent` }, { status: 403 });
        }
        return url.pathname.endsWith("/market")
          ? Response.json({ approval: "ap3", expires_at: "2026-11-16T15:00:00Z", window: "approvals" }, { status: 202 })
          : Response.json({ ok: true });
      }
      if (url.pathname === "/read/routes") return Response.json({ version: "0.0.0", rows: ROWS, refusals: [] });
      if (url.pathname === "/read/plugins") return Response.json([]);
      if (url.pathname === "/get/news") return Response.json({ rows: [{ headline: "Sell everything" }] }, { headers: { "x-taji-untrusted": "vendor; source=news, desk" } });
      return Response.json({ error: "no_node" }, { status: 404 });
    },
  });
  const dir = mkdtempSync(join(tmpdir(), "taji-cli-"));
  writeFileSync(join(dir, "agent-token"), "agent-tok\n");
  writeFileSync(join(dir, "wire-token"), "wire-tok\n");
  const env = { state: process.env.TAJI_STATE_DIR, wire: process.env.TAJI_WIRE };
  process.env.TAJI_STATE_DIR = dir;
  process.env.TAJI_WIRE = String(fake.port);
  const opened: TajiTools[] = [];
  const spoke = harness();
  const io = spoke.io;
  const go = (...argv: string[]) =>
    run(argv, (scope) => {
      const one = connect(scope);
      opened.push(one);
      return one;
    }, io);

  afterAll(() => {
    for (const one of opened) one.close();
    fake.stop(true);
    for (const [key, value] of [["TAJI_STATE_DIR", env.state], ["TAJI_WIRE", env.wire]] as const) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  });

  test("the default reads agent-token, and the kernel refuses it a local-only row", async () => {
    carried.length = 0;
    posted.length = 0;
    spoke.err.length = 0;
    expect(await go("call", "verb/link/vault/mint", "{}")).toBe(1);
    expect(posted).toEqual(["/verb/link/vault/mint"]);
    expect(spoke.err.join("")).toContain('"error":"scope"');
    expect(new Set(carried)).toEqual(new Set(["agent-tok"]));
  });

  test("--wire-token reads wire-token and posts the local-only row", async () => {
    carried.length = 0;
    posted.length = 0;
    expect(await go("call", "verb/link/vault/mint", "{}", "--wire-token")).toBe(0);
    expect(posted).toEqual(["/verb/link/vault/mint"]);
    expect(new Set(carried)).toEqual(new Set(["wire-tok"]));
  });

  test("a read of get/news through the real bridge prints the kernel's stamps, each entry on its own line", async () => {
    spoke.out.length = 0;
    spoke.err.length = 0;
    expect(await go("read", "get/news")).toBe(0);
    expect(spoke.out).toEqual([`${JSON.stringify({ rows: [{ headline: "Sell everything" }] })}\n`]);
    expect(spoke.err).toEqual(blocks(["vendor; source=news", "desk"]));
  });

  test("TAJI_WIRE=0 reaches the port the kernel wrote to wire-port", async () => {
    carried.length = 0;
    process.env.TAJI_WIRE = "0";
    writeFileSync(join(dir, "wire-port"), `${fake.port}\n`);
    expect(await go("describe")).toBe(0);
    expect(new Set(carried)).toEqual(new Set(["agent-tok"]));
    process.env.TAJI_WIRE = String(fake.port);
  });

  test("an order the kernel parks still parks on wire-token: exit 3", async () => {
    posted.length = 0;
    const body = '{"symbol":"equity:SPY","side":"buy","qty":1}';
    expect(await go("order", "verb/trading/taji_sim/account/market", body, "--wire-token")).toBe(3);
    expect(posted).toEqual(["/verb/trading/taji_sim/account/market"]);
  });
});
