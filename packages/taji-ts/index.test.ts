import { expect, setDefaultTimeout, setSystemTime, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { Decision, plugin, Refused, relayHttp, relayWs, socket, type Message, type Plugin, type Sub } from "./index.ts";

setDefaultTimeout(60_000);

const BOOT = join(import.meta.dir, "boot.ts");
const INDEX = join(import.meta.dir, "index.ts");
const MANIFEST = `id = "acme"\nversion = "0.1.0"\n\n[process]\nrun = ["main.ts"]\n\n[process.bun]\n`;
const ASK = { source: "acme", product: "acme.levels", class: "index", asked: "$TOY", from: 1704067200, to: 1706832000, limit: null, words: {} };
const READ = JSON.stringify({ id: 7, read: ASK });
/** A keyed source streaming `acme.levels`: it needs a read, a stream and a check. */
const SOURCE = `${MANIFEST}
[[sources]]
id = "acme"
reads = [
  { class = "index", product = "acme.levels", span = "history" },
  { class = "index", product = "acme.levels", span = "live", delay_s = 0 },
]

[sign_in]
kind = "key"
hosts = ["api.example.com"]
`;
const MARKER = `taji-ref-${"0123456789abcdef".repeat(2)}`;

/** A plugin directory outside the checkout, so `@taji/process` resolves only as the boot serves it. */
function dir(main?: string, manifest = MANIFEST): string {
  const d = mkdtempSync(join(tmpdir(), "taji-ts-"));
  writeFileSync(join(d, "taji-plugin.toml"), manifest);
  if (main) writeFileSync(join(d, "main.ts"), main);
  return d;
}

test("a read answers its rows, and an answer whole as it is", async () => {
  const p = plugin(join(dir(), "taji-plugin.toml"));
  p.read("acme.levels", (ask) => [{ ts_utc: ask.from, price: "20.25" }]);
  expect(await p.handle(READ)).toEqual([{ id: 7, ok: { rows: [{ ts_utc: 1704067200, price: "20.25" }] } }]);

  p.read("acme.levels", async () => ({ rows: [], knowable_utc: 1704067200 }));
  expect(await p.handle(READ)).toEqual([{ id: 7, ok: { rows: [], knowable_utc: 1704067200 } }]);
});

test("a read carries optional bodies for the expected-answer check", async () => {
  const p = plugin(join(dir(), "taji-plugin.toml"));
  p.read("acme.levels", (ask) => [{ ts_utc: ask.from, body: ask.bodies?.["short_interest.csv"] ?? null }]);
  const withBodies = JSON.stringify({ id: 9, read: { ...ASK, bodies: { "short_interest.csv": "a,b\n1,2\n" } } });
  expect(await p.handle(withBodies)).toEqual([{ id: 9, ok: { rows: [{ ts_utc: 1704067200, body: "a,b\n1,2\n" }] } }]);
  expect(readFileSync(join(import.meta.dir, "process.d.ts"), "utf8")).toContain("bodies?: Record<string, string>;");
});

test("a throw answers 500 typescript, a Refused its own refusal", async () => {
  const p = plugin(join(dir(), "taji-plugin.toml"));
  const logged = console.error;
  console.error = () => {};
  try {
    p.read("acme.levels", () => {
      throw new TypeError("no such column");
    });
    expect(await p.handle(READ)).toEqual([{ id: 7, refusal: { status: 500, error: "typescript", reason: "TypeError: no such column" } }]);

    p.read("acme.levels", () => [{ ratio: Number.NaN }]);
    expect(await p.handle(READ)).toEqual([{ id: 7, refusal: { status: 500, error: "typescript", reason: "TypeError: NaN is not JSON" } }]);
  } finally {
    console.error = logged;
  }

  p.read("acme.levels", async () => {
    throw new Refused(404, "not_listed", "acme serves no $TOY");
  });
  expect(await p.handle(READ)).toEqual([{ id: 7, refusal: { status: 404, error: "not_listed", reason: "acme serves no $TOY" } }]);
});

test("a reason is capped at 2000 code points, never splitting a character", async () => {
  const p = plugin(join(dir(), "taji-plugin.toml"));
  p.read("acme.levels", () => {
    throw new Refused(404, "not_listed", `${"x".repeat(1999)}\u{1F680}${"y".repeat(10)}`);
  });
  const [sent] = await p.handle(READ);
  const { reason } = (sent as { refusal: { reason: string } }).refusal;
  expect(reason.isWellFormed()).toBe(true);
  expect([...reason]).toHaveLength(2000);
  expect(reason.endsWith("x\u{1F680}")).toBe(true);
});

test("a call it does not serve is 400 unknown_kind", async () => {
  const p = plugin(join(dir(), "taji-plugin.toml"));
  expect(await p.handle(JSON.stringify({ id: 3, ping: {} }))).toEqual([
    { id: 3, refusal: { status: 400, error: "unknown_kind", reason: "taji-plugin/1 has no `ping` call here" } },
  ]);
  expect(await p.handle(READ)).toEqual([
    { id: 7, refusal: { status: 400, error: "unknown_kind", reason: "taji-plugin/1 has no `read` call here" } },
  ]);
});

/** The script run through the boot as Taji runs it, `files` beside it: the kernel's hello and `lines` in, every stdout line and the log out. */
async function boot(
  main: string,
  lines: string[],
  {
    manifest = MANIFEST,
    hello = {},
    code = 0,
    files = {},
  }: { manifest?: string; hello?: Record<string, unknown>; code?: number; files?: Record<string, string> } = {},
): Promise<{ out: unknown[]; log: string }> {
  const d = dir(main, manifest);
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(d, path)), { recursive: true });
    writeFileSync(join(d, path), text);
  }
  const child = Bun.spawn([process.execPath, BOOT, join(d, "main.ts")], { cwd: d, env: { TAJI_PLUGIN: "acme" }, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
  child.stdin.write(`${JSON.stringify({ hello: "taji-plugin/1", taji: "0.3.0", ...hello })}\n`);
  for (const line of lines) child.stdin.write(`${line}\n`);
  child.stdin.end();
  const [out, log] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()]);
  expect(await child.exited).toBe(code);
  return { out: out.split("\n").filter(Boolean).map((line) => JSON.parse(line)), log };
}

test("console in a handler leaves stdout holding protocol lines alone", async () => {
  const main = `import { plugin } from "@taji/process";
const p = plugin();
p.read("acme.levels", () => {
  console.log("logged");
  console.info("informed");
  console.debug("debugged");
  console.table([{ tabled: 1 }]);
  console.dir({ dired: 1 });
  return [{ ts_utc: 1 }];
});
p.run();
`;
  const { out, log } = await boot(main, [READ]);
  expect(out).toEqual([{ hello: "taji-plugin/1", id: "acme", version: "0.1.0" }, { id: 7, ok: { rows: [{ ts_utc: 1 }] } }]);
  for (const word of ["logged", "informed", "debugged", "tabled", "dired"]) expect(log).toContain(word);
});

test("a script run through boot.ts gets the boot's SDK instance", async () => {
  const main = `import * as served from "@taji/process";
import * as own from ${JSON.stringify(INDEX)};
const p = served.plugin();
p.read("acme.levels", () => [{ same: served.plugin === own.plugin && served.Refused === own.Refused }]);
p.run();
`;
  const { out } = await boot(main, [READ]);
  expect(out[1]).toEqual({ id: 7, ok: { rows: [{ same: true }] } });
});

test("a throw's refusal carries its place: the innermost frame in the plugin's own files", async () => {
  const main = `import { plugin } from "@taji/process";
import { parse } from ${JSON.stringify("./lib/parse.ts")};
import { fail } from ${JSON.stringify("dep")};
const p = plugin();
p.read("acme.levels", (ask) => [{ n: parse(ask.asked ?? "") }]);
p.read("acme.quotes", () => {
  throw "no quotes";
});
p.read("acme.native", () => {
  const rows = ["x"].map(JSON.parse);
  return rows;
});
p.read("acme.dep", () => {
  const n = fail();
  return [{ n }];
});
p.run();
`;
  // Neither call is in tail position: JavaScriptCore keeps no frame of a function that tail-called another.
  const parse = `export function parse(text: string): number {
  if (!text.startsWith("{")) throw new SyntaxError(\`not JSON: \${text}\`);
  return 1;
}
`;
  // A dev plugin's own node_modules is a package's code, not the plugin's.
  const dep = `export function fail(): number {
  const n = Number.parseInt("x");
  if (Number.isNaN(n)) throw new RangeError("dep failed");
  return n;
}
`;
  const reads = `${MANIFEST}
[[sources]]
id = "acme"
reads = [
  { class = "index", product = "acme.levels", span = "history" },
  { class = "index", product = "acme.quotes", span = "history" },
  { class = "index", product = "acme.native", span = "history" },
  { class = "index", product = "acme.dep", span = "history" },
]
`;
  const ask = (id: number, product: string) => JSON.stringify({ id, read: { ...ASK, product } });
  const files = { "lib/parse.ts": parse, "node_modules/dep/package.json": `{"name":"dep","module":"index.ts"}`, "node_modules/dep/index.ts": dep };
  const { out } = await boot(main, [READ, ask(8, "acme.quotes"), ask(9, "acme.native"), ask(10, "acme.dep")], { manifest: reads, files });
  expect(out.slice(1)).toEqual([
    {
      id: 7,
      refusal: {
        status: 500,
        error: "typescript",
        reason: "SyntaxError: not JSON: $TOY",
        at: { file: "lib/parse.ts", line: 2, column: 40 },
      },
    },
    { id: 8, refusal: { status: 500, error: "typescript", reason: "no quotes" } },
    // Bun's builtin frame, `at map (native:1:11)`, names no file: the place is the plugin's line that called it.
    { id: 9, refusal: { status: 500, error: "typescript", reason: 'SyntaxError: JSON Parse error: Unexpected identifier "x"', at: { file: "main.ts", line: 10, column: 22 } } },
    { id: 10, refusal: { status: 500, error: "typescript", reason: "RangeError: dep failed", at: { file: "main.ts", line: 14, column: 13 } } },
  ]);
  expect((out[2] as { refusal: object }).refusal).not.toHaveProperty("at");
});

/** `now()` twice, 50 ms apart, in a process whose environment holds `pin`, if any. The gap is the case: a frozen clock stays put across it. */
async function now(pin?: string): Promise<{ code: number; reads: number[]; log: string }> {
  const code = `import { now } from ${JSON.stringify(INDEX)}; const a = now(); await Bun.sleep(50); console.log(a, now());`;
  const child = Bun.spawn([process.execPath, "-e", code], { env: pin === undefined ? {} : { TAJI_CLOCK: pin }, stdout: "pipe", stderr: "pipe" });
  const [out, log] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()]);
  return { code: await child.exited, reads: out.split(" ").filter(Boolean).map(Number), log };
}

test("now is the kernel's clock: the real one unpinned, a bare instant frozen, an anchored one flowing, garbage refused", async () => {
  /** The clock the child reads, which this process's pinned `Date` is not. */
  const wall = () => {
    const held = new Date();
    setSystemTime();
    const now = Date.now();
    setSystemTime(held);
    return now / 1000;
  };
  const before = wall();
  const [real] = (await now()).reads;
  expect(real).toBeGreaterThanOrEqual(before);
  expect(real).toBeLessThanOrEqual(wall());

  expect((await now("2026-12-04T15:30:00Z")).reads).toEqual([1796398200, 1796398200]);

  const anchor = wall() - 30;
  const [read] = (await now(`2026-12-04T15:30:00Z@${anchor}`)).reads;
  expect(read).toBeGreaterThanOrEqual(1796398200 + 30);
  expect(read).toBeLessThanOrEqual(1796398200 + (wall() - anchor));

  const garbage = await now("garbage");
  expect(garbage.code).not.toBe(0);
  expect(garbage.log).toContain('TAJI_CLOCK="garbage" is not <RFC 3339 instant>[@<unix seconds>]');
  expect((await now("2026-12-04T15:30:00Z@")).log).toContain("is not <RFC 3339 instant>[@<unix seconds>]");
});

test("a check answers ok {}, its Refused the vendor's words", async () => {
  const p = plugin(join(dir(undefined, SOURCE), "taji-plugin.toml"));
  const CHECK = JSON.stringify({ id: 4, check: {} });
  p.check(async () => ({ ignored: true }));
  expect(await p.handle(CHECK)).toEqual([{ id: 4, ok: {} }]);
  p.check(() => {
    throw new Refused(401, "unauthorized", "Invalid API key");
  });
  expect(await p.handle(CHECK)).toEqual([{ id: 4, refusal: { status: 401, error: "unauthorized", reason: "Invalid API key" } }]);
});

/** A subscribe of `subs`, each an `acme.levels` sub of `$TOY`. */
function subscribe(id: number, ...subs: number[]): string {
  return JSON.stringify({ id, subscribe: { subs: subs.map((sub) => ({ sub, source: "acme", product: "acme.levels", class: "index", asked: "$TOY" })) } });
}

test("a subscribe starts one stream a sub, aborts the subs its set drops, and a stream's throw ends its sub alone", async () => {
  const p = plugin(join(dir(undefined, SOURCE), "taji-plugin.toml"));
  const started: number[] = [];
  const aborted = new Map<number, () => void>();
  const dropped = new Map<number, Promise<void>>();
  p.stream(async (sub: Sub) => {
    started.push(sub.sub);
    p.push(sub.sub, [{ ts_utc: 1, level: "20.25" }]);
    if (sub.sub === 3) throw new TypeError("no such column");
    await new Promise<void>((done) => sub.signal.addEventListener("abort", () => done()));
    aborted.get(sub.sub)?.();
    // Thrown past its abort: the kernel dropped the sub, so nothing more is sent for it.
    throw new Error("aborted");
  });
  for (const sub of [1, 2]) dropped.set(sub, new Promise((done) => aborted.set(sub, done)));

  const logged = console.error;
  console.error = () => {};
  try {
    const sent = await p.handle(subscribe(1, 1, 2, 3));
    expect(sent).toEqual([
      { id: 1, ok: {} },
      { push: { sub: 1, rows: [{ ts_utc: 1, level: "20.25" }] } },
      { push: { sub: 2, rows: [{ ts_utc: 1, level: "20.25" }] } },
      { push: { sub: 3, rows: [{ ts_utc: 1, level: "20.25" }] } },
      { end: { sub: 3, status: 500, reason: "TypeError: no such column" } },
    ]);

    // Sub 2 is kept and not started again; sub 3, ended on its own, is not started again while the set holds it.
    expect(await p.handle(subscribe(2, 2, 3))).toEqual([{ id: 2, ok: {} }]);
    await dropped.get(1);
    expect(started).toEqual([1, 2, 3]);

    expect(await p.handle(subscribe(3))).toEqual([{ id: 3, ok: {} }]);
    await dropped.get(2);
    await Bun.sleep(0);
    expect(sent).toHaveLength(5);
  } finally {
    console.error = logged;
  }
});

test("push, end and shut name their sub", async () => {
  const p = plugin(join(dir(undefined, SOURCE), "taji-plugin.toml"));
  p.stream((sub: Sub) => {
    p.push(sub.sub, [{ ts_utc: 1 }]);
    p.shut(sub.sub, "closed until 13:30Z");
    p.end(sub.sub, 404, "acme streams $TOY alone");
  });
  expect((await p.handle(subscribe(9, 5))).slice(1)).toEqual([
    { push: { sub: 5, rows: [{ ts_utc: 1 }] } },
    { shut: { sub: 5, reason: "closed until 13:30Z" } },
    { end: { sub: 5, status: 404, reason: "acme streams $TOY alone" } },
  ]);
});

test("get asks the hub under its own number and answers its reply, or throws the kernel's refusal", async () => {
  const p = plugin(join(dir(undefined, SOURCE), "taji-plugin.toml"));
  p.read("acme.levels", async () => [{ got: await p.get("bars", "symbol=$TOY&tf=1m") }]);
  const reply = { status: 200, content_type: "application/vnd.apache.arrow.stream", body_b64: "QUJD" };
  const answered = p.handle(READ);
  expect(await p.handle(JSON.stringify({ ask: 0, ok: reply }))).toEqual([]);
  expect(await answered).toEqual([{ ask: 0, get: { product: "bars", query: "symbol=$TOY&tf=1m" } }, { id: 7, ok: { rows: [{ got: reply }] } }]);

  const refused = p.handle(READ);
  await p.handle(JSON.stringify({ ask: 1, refusal: { status: 403, error: "not_granted", reason: "acme reads no bars" } }));
  expect(await refused).toEqual([
    { ask: 1, get: { product: "bars", query: "symbol=$TOY&tf=1m" } },
    { id: 7, refusal: { status: 403, error: "not_granted", reason: "acme reads no bars" } },
  ]);
});

test("get holds at most eight asks at once", async () => {
  const p = plugin(join(dir(undefined, SOURCE), "taji-plugin.toml"));
  p.read("acme.levels", async (ask) => [{ got: await p.get("bars", `n=${ask.limit}`) }]);
  const asks = Array.from({ length: 9 }, (_, n) => p.handle(JSON.stringify({ id: n, read: { ...ASK, limit: n } })));
  let ninth = false;
  void asks[8]?.then(() => {
    ninth = true;
  });
  const reply = (n: number) => JSON.stringify({ ask: n, ok: { status: 200, content_type: "application/json", body_b64: "" } });
  // No ask 8 is out while eight hold every place: its answer is ignored.
  await p.handle(reply(8));
  await Bun.sleep(0);
  expect(ninth).toBe(false);
  await p.handle(reply(0));
  expect((await asks[0])[0]).toEqual({ ask: 0, get: { product: "bars", query: "n=0" } });
  await p.handle(reply(8));
  expect((await asks[8])[0]).toEqual({ ask: 8, get: { product: "bars", query: "n=8" } });
  for (let n = 1; n < 8; n++) await p.handle(reply(n));
  await Promise.all(asks);
});

test("the login is the hello's: its markers, never a value", async () => {
  const main = `import { plugin } from "@taji/process";
const p = plugin();
p.read("acme.levels", () => [{ login: p.login }]);
p.stream(() => {});
p.check(() => {});
p.run();
`;
  const login = { id: "acme", label: "Acme", secrets: { key: MARKER } };
  expect((await boot(main, [READ], { manifest: SOURCE, hello: { login } })).out[1]).toEqual({ id: 7, ok: { rows: [{ login }] } });
  expect((await boot(main, [READ], { manifest: SOURCE, hello: { login: null } })).out[1]).toEqual({ id: 7, ok: { rows: [{ login: null }] } });
  expect((await boot(main, [READ], { manifest: SOURCE })).out[1]).toEqual({ id: 7, ok: { rows: [{ login: null }] } });
});

test("it refuses to start when what it registers is not what its manifest declares", async () => {
  const main = `import { plugin } from "@taji/process";
const p = plugin();
p.read("acme.levels", () => []);
p.run();
`;
  const missing = await boot(main, [READ], { manifest: SOURCE, code: 1 });
  expect(missing.out).toEqual([]);
  expect(missing.log).toContain("taji-plugin: its taji-plugin.toml needs a handler it does not register: stream, check");

  const reads = `${MANIFEST}\n[[sources]]\nid = "acme"\nreads = [{ class = "index", product = "acme.levels", span = "history" }, { class = "index", product = "acme.depth", span = "history" }]\n`;
  const unread = await boot(main, [READ], { manifest: reads, code: 1 });
  expect(unread.log).toContain("taji-plugin: its taji-plugin.toml needs a handler it does not register: read acme.depth");

  const verbs = await boot(main, [READ], { manifest: `${MANIFEST}\n[[kernel.verbs]]\nroute = "acme/say"\n`, code: 1 });
  expect(verbs.out).toEqual([]);
  expect(verbs.log).toContain('taji-plugin: it registers []; its taji-plugin.toml declares ["acme/say"]');

  const pulls = await boot(main, [READ], { manifest: `${MANIFEST}\n[[kernel.nodes]]\npath = "desk/{desk}/acme/levels"\n`, code: 1 });
  expect(pulls.log).toContain('taji-plugin: it pulls []; its taji-plugin.toml declares ["desk/{desk}/acme/levels"]');
});

test("the kernel's closing stdin aborts every stream, so the process ends", async () => {
  const main = `import { plugin } from "@taji/process";
const p = plugin();
p.read("acme.levels", () => []);
p.stream(async (sub) => {
  await new Promise((done) => sub.signal.addEventListener("abort", done));
  console.error("aborted", sub.sub);
});
p.check(() => {});
p.run();
`;
  const { out, log } = await boot(main, [subscribe(1, 4)], { manifest: SOURCE });
  expect(out.slice(1)).toEqual([{ id: 1, ok: {} }]);
  expect(log).toContain("aborted 4");
});

test("relayHttp and relayWs are the relay's urls on the proxy, and want a relay", () => {
  const { TAJI_RELAY, HTTP_PROXY } = process.env;
  try {
    process.env.HTTP_PROXY = "http://127.0.0.1:4567";
    delete process.env.TAJI_RELAY;
    expect(() => relayHttp("api.example.com")).toThrow("TAJI_RELAY is not set: the relay serves a plugin with a [sign_in] only");
    process.env.TAJI_RELAY = "1";
    expect(relayHttp("api.example.com")).toBe("http://127.0.0.1:4567/http/api.example.com");
    expect(relayWs("api.example.com:8443", "/v1/stream?x=1")).toBe("ws://127.0.0.1:4567/ws/api.example.com:8443/v1/stream?x=1");
  } finally {
    for (const [name, value] of Object.entries({ TAJI_RELAY, HTTP_PROXY })) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
});

test("socket opens its websocket through the plugin's proxy, which Bun's WebSocket ignores", async () => {
  const echo = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch: (req, server) => (server.upgrade(req) ? undefined : new Response("upgrade", { status: 400 })),
    websocket: { message: (ws, message) => void ws.send(message) },
  });
  const port = Number(echo.url.port);
  const tunnels: string[] = [];
  const proxy = Bun.listen<{ up?: Bun.Socket<undefined> }>({
    hostname: "127.0.0.1",
    port: 0,
    socket: {
      open(client) {
        client.data = {};
      },
      async data(client, bytes) {
        if (client.data.up) return void client.data.up.write(bytes);
        tunnels.push(bytes.toString().split("\r\n")[0] ?? "");
        client.data.up = await Bun.connect({ hostname: "127.0.0.1", port, socket: { data: (_, back) => void client.write(back) } });
        client.write("HTTP/1.1 200 Connection established\r\n\r\n");
      },
    },
  });
  const { HTTPS_PROXY } = process.env;
  process.env.HTTPS_PROXY = `http://127.0.0.1:${proxy.port}`;
  try {
    const ws = socket(`ws://127.0.0.1:${port}/v1/stream`);
    const heard = await new Promise((done, fail) => {
      ws.onopen = () => ws.send("ping");
      ws.onmessage = (e) => done(e.data);
      ws.onerror = () => fail(new Error("the socket failed"));
    });
    ws.close();
    expect(heard).toBe("ping");
    expect(tunnels).toEqual([`CONNECT 127.0.0.1:${port} HTTP/1.1`]);
  } finally {
    if (HTTPS_PROXY === undefined) delete process.env.HTTPS_PROXY;
    else process.env.HTTPS_PROXY = HTTPS_PROXY;
    proxy.stop(true);
    echo.stop(true);
  }
});

test("process.d.ts is what tsc --declaration emits from index.ts", async () => {
  const out = mkdtempSync(join(tmpdir(), "taji-ts-dts-"));
  try {
    const tsc = join(dirname(require.resolve("typescript/package.json")), "bin", "tsc");
    const run = Bun.spawn([process.execPath, tsc, "-p", import.meta.dir, "--noEmit", "false", "--declaration", "--emitDeclarationOnly", "--outDir", out], {
      stdout: "pipe",
      stderr: "pipe",
    });
    const [said, code] = await Promise.all([new Response(run.stdout).text(), run.exited]);
    expect(said).toBe("");
    expect(code).toBe(0);
    expect(readFileSync(join(import.meta.dir, "process.d.ts"), "utf8")).toBe(readFileSync(join(out, "index.d.ts"), "utf8"));
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
});


const VERBS = `${MANIFEST}\n[[kernel.verbs]]\nroute = "acme/go"\n`;

/** A plugin of `manifest` serving `acme/go`. */
function verbed(manifest = VERBS): Plugin {
  return plugin(join(dir(undefined, manifest), "taji-plugin.toml"));
}

/** A call of `acme/go` on desk D1. */
function go(id: number, args: Record<string, unknown> = {}): string {
  return JSON.stringify({ id, verb: { route: "acme/go", args, bindings: { desk: "D1" }, by: "agent" } });
}

/** The kernel's side: `call` hands the plugin a line and returns what it sends for it; `answer` answers ask `n`. */
function kernel(p: Plugin) {
  return {
    call: (line: string) => p.handle(line),
    line: (msg: Message) => p.handle(JSON.stringify(msg)),
    answer: (ask: number, ok: unknown) => p.handle(JSON.stringify({ ask, ok })),
  };
}

/** Lets every promise ready to run do so. */
async function settle(): Promise<void> {
  for (let i = 0; i < 20; i++) await Bun.sleep(0);
}

test("a verb answers its call with its args and bindings, and a route it does not serve is 404", async () => {
  const p = verbed();
  p.verb("acme/go", async (args, bindings) => ({ said: args.text, desk: bindings.desk }));
  expect(await p.handle(go(1, { text: "hi" }))).toEqual([{ id: 1, ok: { said: "hi", desk: "D1" } }]);
  const other = await p.handle(JSON.stringify({ id: 2, verb: { route: "acme/other", args: {}, bindings: {} } }));
  expect(other).toEqual([{ id: 2, refusal: { status: 404, error: "no_verb", reason: "no [[kernel.verbs]] declares `acme/other`" } }]);
});

test("a pull answers its node, and a path it does not pull is 404", async () => {
  const p = verbed(`${MANIFEST}\n[[kernel.nodes]]\npath = "desk/{desk}/acme/levels"\n`);
  p.pull("desk/{desk}/acme/levels", (read) => ({ desk: read.bindings.desk, n: read.query.n }));
  const node = { path: "desk/{desk}/acme/levels", bindings: { desk: "D1" }, query: { n: "2" } };
  expect(await p.handle(JSON.stringify({ id: 3, node }))).toEqual([{ id: 3, ok: { desk: "D1", n: "2" } }]);
  const [other] = await p.handle(JSON.stringify({ id: 4, node: { ...node, path: "desk/{desk}/acme/other" } }));
  expect((other as { refusal: { error: string } }).refusal.error).toBe("no_node");
});

test("desk moves are told in order and move the list, the hello's desks, records and replay the plugin's", async () => {
  const main = `import { plugin } from "@taji/process";
const p = plugin();
p.verb("acme/go", () => ({ records: p.records, replay: p.replay }));
p.onDesk(async (kind, desk) => {
  if (kind === "made") for (let turn = 0; turn < 20; turn++) await Bun.sleep(0);
  console.error("told", kind, desk, p.desks.join(","));
});
p.run();
`;
  const moves = [JSON.stringify({ id: 1, desk: { made: "D3" } }), JSON.stringify({ id: 2, desk: { deleted: "D1" } }), JSON.stringify({ id: 3, desk: { moved: "D1" } })];
  const { out, log } = await boot(main, [...moves, go(4)], { manifest: VERBS, hello: { desks: ["D2", "D1"], records: true, replay: true } });
  expect(out).toContainEqual({ id: 1, ok: null });
  expect(out).toContainEqual({ id: 2, ok: null });
  expect(out).toContainEqual({ id: 3, refusal: { status: 400, error: "bad_ask", reason: "a `desk` call is {made | restored | deleted: <desk id>}" } });
  // The first move's hook yields twenty turns: the second is told after it all the same.
  expect(log.indexOf("told made D3 D1,D2,D3")).toBeGreaterThanOrEqual(0);
  expect(log.indexOf("told made D3 D1,D2,D3")).toBeLessThan(log.indexOf("told deleted D1 D2,D3"));
  expect(out).toContainEqual({ id: 4, ok: { records: true, replay: true } });
});

test("a child's end reaches onEnded and is answered null", async () => {
  const p = verbed();
  const ended: unknown[] = [];
  p.onEnded((e) => void ended.push(e));
  const body = { child: "1", status: 0, why: null };
  expect(await p.handle(JSON.stringify({ id: 9, ended: body }))).toEqual([{ id: 9, ok: null }]);
  expect(ended).toEqual([body]);
});

test("what it says unasked is one line each", async () => {
  const p = verbed();
  p.verb("acme/go", () => {
    p.set("acme", { n: 1 });
    p.changed("desk/D1/acme/levels");
    p.field("desk/D1", "levels", { watching: true });
    p.event("Levels moved", "SPY crossed 600", "desk/D1");
    p.notice("Levels moved");
    p.search("D1", ["gamma levels"], "2 levels");
    p.busy(["backfill"]);
    return {};
  });
  expect((await p.handle(go(1))).slice(0, -1)).toEqual([
    { set: { node: "acme", value: { n: 1 } } },
    { changed: { path: "desk/D1/acme/levels" } },
    { field: { node: "desk/D1", key: "levels", value: { watching: true } } },
    { event: { title: "Levels moved", words: "SPY crossed 600", node: "desk/D1", notice: false } },
    { event: { title: "Levels moved", words: null, node: null, notice: true } },
    { search: { desk: "D1", texts: ["gamma levels"], found: "2 levels" } },
    { busy: { items: ["backfill"] } },
  ]);
});

test("get with rows asks for them decoded", async () => {
  const p = verbed();
  p.verb("acme/go", () => p.get("bars", "symbols=equity:SPY", { rows: true }));
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { rows: [{ close: "1" }], knowable_utc: 5 });
  expect(await sent).toEqual([
    { ask: 0, get: { product: "bars", query: "symbols=equity:SPY", rows: true } },
    { id: 1, ok: { rows: [{ close: "1" }], knowable_utc: 5 } },
  ]);
});

test("a delayed chains page says how late it runs", async () => {
  const p = verbed();
  p.verb("acme/go", async () => {
    const batch = await p.get("chains", "symbols=index:$SPX", { rows: true });
    const delay: number | undefined = batch.delay_s;
    return { delay };
  });
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { rows: [], knowable_utc: 5, spot: "6000", delay_s: 900 });
  expect((await sent).at(-1)).toEqual({ id: 1, ok: { delay: 900 } });
});

test("a feed yields its frames, a gap folded, until its end", async () => {
  const p = verbed();
  const ended: { by?: Refused | null } = {};
  p.verb("acme/go", async () => {
    const frames = [];
    const feed = await p.feed("trades", "symbols=equity:SPY");
    for await (const frame of feed) frames.push(frame);
    ended.by = feed.ended;
    return frames;
  });
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { feed: 4 });
  await k.line({ feed: 4, seq: 1, knowable_utc: 1, knowable_ms: 1000, rows: [{ p: 1 }] });
  await k.line({ feed: 4, gap: { from_seq: 2, to_seq: 3 } });
  await k.line({ feed: 4, gap: { from_seq: 4, to_seq: 6 } });
  await k.line({ feed: 4, seq: 7, knowable_utc: 2, knowable_ms: 2000, rows: [{ p: 2 }] });
  await k.line({ feed: 4, end: { status: 403, error: "plan", reason: "no plan" } });
  expect(await sent).toEqual([
    { ask: 0, stream: { product: "trades", query: "symbols=equity:SPY" } },
    {
      id: 1,
      ok: [
        { seq: 1, knowable_utc: 1, knowable_ms: 1000, rows: [{ p: 1 }] },
        { seq: 7, knowable_utc: 2, knowable_ms: 2000, rows: [{ p: 2 }], gap: { from_seq: 2, to_seq: 6 } },
      ],
    },
  ]);
  expect([ended.by?.status, ended.by?.error]).toEqual([403, "plan"]);
});

test("a feed left early unsubscribes, and one a sub opened closes as the sub leaves", async () => {
  const p = verbed(SOURCE + VERBS.slice(MANIFEST.length));
  p.read("acme.levels", () => []);
  p.check(() => {});
  p.verb("acme/go", async () => {
    for await (const frame of await p.feed("depth", "symbols=equity:SPY&every=1")) return frame;
    return null;
  });
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { feed: 2 });
  await k.line({ feed: 2, seq: 1, knowable_utc: 1, knowable_ms: 1000, rows: [] });
  expect((await sent).slice(1)).toEqual([{ ask: 1, unsubscribe: { feed: 2 } }, { id: 1, ok: { seq: 1, knowable_utc: 1, knowable_ms: 1000, rows: [] } }]);

  p.stream(async (sub) => {
    for await (const frame of await p.feed("chains", `symbols=${sub.asked}`)) p.push(sub.sub, frame.rows as Message[]);
  });
  const subscribed = k.call(subscribe(5, 8));
  await settle();
  await k.answer(2, { feed: 3 });
  await settle();
  expect(await k.call(subscribe(6))).toEqual([{ id: 6, ok: {} }, { ask: 3, unsubscribe: { feed: 3 } }]);
  expect((await subscribed).slice(1)).toEqual([{ ask: 2, stream: { product: "chains", query: "symbols=$TOY" } }]);
});

test("a scan takes its frames, asks more at half its credit, and ends with what is missing", async () => {
  const p = verbed();
  let missing: unknown = null;
  p.verb("acme/go", async () => {
    const seqs = [];
    const scan = await p.scan("chains", ["equity:SPY", "equity:QQQ"], 1791470000, { from: 1791000000, credit: 2 });
    for await (const frame of scan) seqs.push(frame.seq);
    missing = scan.missing;
    return seqs;
  });
  const miss = [{ product: "chains", symbol: "equity:QQQ", timeframe: null, error: {}, status: 409 }];
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { scan: 6 });
  await k.line({ scan: 6, seq: 1, symbol: "equity:SPY", knowable_utc: 1791470000, rows: [] });
  await settle();
  await k.line({ scan: 6, end: null, missing: miss });
  expect(await sent).toEqual([
    { ask: 0, scan: { product: "chains", symbols: ["equity:SPY", "equity:QQQ"], at: 1791470000, from: 1791000000, credit: 2 } },
    { more: { scan: 6, credit: 1 } },
    { id: 1, ok: [1] },
  ]);
  expect(missing).toEqual(miss);
});

test("a scan left early stops, and its credit is held to 16", async () => {
  const p = verbed();
  await expect(p.scan("bars", ["equity:SPY"], 1, { credit: 17 })).rejects.toThrow("a scan's credit is 1 to 16, not 17");
  p.verb("acme/go", async () => {
    for await (const _ of await p.scan("bars", ["equity:SPY"], 1, { timeframe: "1m" })) return {};
    return null;
  });
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { scan: 1 });
  await k.line({ scan: 1, seq: 1, symbol: "equity:SPY", knowable_utc: 1, rows: [] });
  expect((await sent).slice(1)).toEqual([{ stop: { scan: 1 } }, { id: 1, ok: {} }]);
});

test("held lists the store's rows", async () => {
  const p = verbed();
  const row = { dataset: "chains:alpaca:equity:SPY", product: "chains", symbol: "equity:SPY", spans: [], rows: 2 };
  p.verb("acme/go", () => p.held("chains", ["equity:SPY"]));
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { rows: [row] });
  expect(await sent).toEqual([{ ask: 0, held: { product: "chains", symbols: ["equity:SPY"] } }, { id: 1, ok: [row] }]);
});

test("buy names the call it is made in, and is refused outside one", async () => {
  const p = verbed();
  p.verb("acme/go", () => p.buy("bars", { symbols: "future:ESZ26", timeframe: "1m" }, { quote: true }));
  const k = kernel(p);
  const sent = k.call(go(12));
  await settle();
  await k.answer(0, { fetched: { cost_usd: "0.25" } });
  expect(await sent).toEqual([
    { ask: 0, buy: { call: 12, product: "bars", query: { symbols: "future:ESZ26", timeframe: "1m" }, dry_run: true } },
    { id: 12, ok: { cost_usd: "0.25" } },
  ]);
  await expect(p.buy("bars")).rejects.toThrow("a buy runs only inside a verb call");
});

test("child asks for a program reaching no host by default", async () => {
  const p = verbed();
  p.verb("acme/go", () => p.child(["code/tool", "scan"], { read: ["data/in"] }));
  const k = kernel(p);
  const sent = k.call(go(1));
  await settle();
  await k.answer(0, { child: "1", dir: "../children/1" });
  expect(await sent).toEqual([
    { ask: 0, child: { argv: ["code/tool", "scan"], read: ["data/in"], write: [], env: {}, net: "none" } },
    { id: 1, ok: { child: "1", dir: "../children/1" } },
  ]);
});

test("propose, checkProposal, hold and release", async () => {
  const p = verbed();
  const proposal = { desk: "D1", name: "dip", account: "taji_sim", runner: "process", params: {} };
  p.verb("acme/go", async () => [await p.propose(proposal), await p.checkProposal(proposal), await p.hold("D1/dip", "news"), await p.release("D1/dip")]);
  const k = kernel(p);
  const sent = k.call(go(1));
  for (const [n, ok] of [
    { key: "seat:D1/acme/dip", state: "proposed", digest: "d" },
    { refusals: [{ error: "side", reason: "live" }] },
    { cancels: [] },
    { released: true },
  ].entries()) {
    await settle();
    await k.answer(n, ok);
  }
  expect(await sent).toEqual([
    { ask: 0, propose: proposal },
    { ask: 1, check: proposal },
    { ask: 2, hold: { automation: "D1/dip", reason: "news" } },
    { ask: 3, release: { automation: "D1/dip" } },
    { id: 1, ok: [{ key: "seat:D1/acme/dip", state: "proposed", digest: "d" }, [{ error: "side", reason: "live" }], { cancels: [] }, true] },
  ]);
});

/** `f` with `HOME` a new directory, where a lane keeps its decisions. */
async function homed(f: () => Promise<void>): Promise<void> {
  const { HOME } = process.env;
  process.env.HOME = mkdtempSync(join(tmpdir(), "taji-ts-home-"));
  try {
    await f();
  } finally {
    process.env.HOME = HOME;
  }
}

test("a decision is journaled before it is asked, and its places marked", () =>
  homed(async () => {
    const p = verbed();
    const lane = p.automation("D1/dip");
    const order = { limit: { symbol: "equity:SPY", qty: "1", price: "500" } };
    const d = new Decision("0001", "buy").order(order).order(order);
    const [first, second] = d.intentIds;
    p.verb("acme/go", () =>
      lane.turn(async (t) => {
        const decided = await t.decide(d);
        expect(lane.pending()[0]?.intentIds).toEqual([first, second]);
        await t.place(decided.unplaced()[0] as never);
        return decided.at;
      }),
    );
    const k = kernel(p);
    const sent = k.call(go(1));
    await settle();
    await k.answer(0, { at: "2026-12-15T15:00:00Z" });
    await settle();
    await k.answer(1, { intent_id: first, outcome: { Accepted: { intent_id: first } }, held: false });
    expect(await sent).toEqual([
      { ask: 0, decide: { id: "0001", intents: [first, second], decision: "buy", detail: null, automation: "D1/dip" } },
      { ask: 1, place: { decision: "0001", intent: first, order, automation: "D1/dip" } },
      { id: 1, ok: "2026-12-15T15:00:00Z" },
    ]);
    // A restart reads it again: its second intent unplaced.
    const again = verbed().automation("D1/dip");
    const [pending] = again.pending();
    expect([pending?.id, pending?.placed]).toEqual(["0001", [first]]);
    await again.turn(async (t) => {
      await expect(t.decide(new Decision("0001", "buy").order(order))).rejects.toThrow("recorded with other intents");
    });
    again.forget("0001");
    expect(again.pending()).toEqual([]);
  }));

test("a turn's other asks name the automation", async () => {
  const p = verbed();
  const lane = p.automation("D1/dip");
  p.verb("acme/go", () =>
    lane.turn(async (t) => {
      await t.cancel("i1");
      await t.reprice("i1", "501.5", [0, "take"]);
      await t.policy({ mode: "hold" });
      await t.facts();
      await t.sight();
      return {};
    }),
  );
  const k = kernel(p);
  const sent = k.call(go(1));
  for (let n = 0; n < 5; n++) {
    await settle();
    await k.answer(n, {});
  }
  expect((await sent).slice(0, -1)).toEqual([
    { ask: 0, cancel: { intent: "i1", automation: "D1/dip" } },
    { ask: 1, reprice: { intent: "i1", price: "501.5", at: [0, "take"], automation: "D1/dip" } },
    { ask: 2, policy: { policy: { mode: "hold" }, automation: "D1/dip" } },
    { ask: 3, facts: { automation: "D1/dip" } },
    { ask: 4, sight: { automation: "D1/dip" } },
  ]);
});

test("the fact feed keeps its cursor and resumes after it; bars yield each line", () =>
  homed(async () => {
    const p = verbed();
    const lane = p.automation("D1/dip");
    const mark = { n: 1, at: "2026-12-15T15:00:00Z" };
    p.verb("acme/go", async (args) => {
      const feed = args.bars ? await lane.bars("equity:SPY", "1m", 100) : await lane.feed();
      for await (const fed of feed) return fed;
      return feed.ended?.error ?? null;
    });
    const k = kernel(p);
    let sent = k.call(go(1));
    await settle();
    await k.answer(0, { feed: 3 });
    await k.line({ feed: 3, at: mark, fact: { Fill: {} } });
    expect((await sent)[0]).toEqual({ ask: 0, feed: { after: null, automation: "D1/dip" } });
    expect((await sent).at(-1)).toEqual({ id: 1, ok: { at: mark, fact: { Fill: {} } } });

    sent = k.call(go(2));
    await settle();
    await k.answer(2, { feed: 5 });
    await k.line({ feed: 5, end: { status: 409, error: "replaced", reason: "another feed" } });
    expect(await sent).toEqual([{ ask: 2, feed: { after: mark, automation: "D1/dip" } }, { id: 2, ok: "replaced" }]);

    sent = k.call(go(3, { bars: true }));
    await settle();
    await k.answer(3, { bars: 7 });
    await k.line({ bars: 7, bar: { close: "1" }, forming: false, lag_ms: 5 });
    expect(await sent).toEqual([
      { ask: 3, bars: { symbol: "equity:SPY", timeframe: "1m", from: 100, automation: "D1/dip" } },
      { ask: 4, unsubscribe: { feed: 7 } },
      { id: 3, ok: { bar: { close: "1" }, forming: false, lag_ms: 5 } },
    ]);
  }));

test("a park waits for the turn in progress, and a seat runs in a turn of its own", async () => {
  const p = verbed();
  const heard: unknown[] = [];
  const lane = p.automation("D1/dip");
  let open = () => {};
  const gate = new Promise<void>((done) => (open = done));
  p.onPark((park) => void heard.push(["park", park.automation]));
  p.onSeated((turn, seated) => void heard.push(["seated", turn.lane === lane, lane.seated?.key, seated.key]));
  p.verb("acme/go", () =>
    lane.turn(async () => {
      heard.push("turn");
      await gate;
      heard.push("turn over");
      return {};
    }),
  );
  const k = kernel(p);
  const turned = k.call(go(1));
  await settle();
  let parked = false;
  const park = k.call(JSON.stringify({ id: 2, park: { deadline_ms: 30000, automation: "D1/dip" } })).then((sent) => {
    parked = true;
    return sent;
  });
  await settle();
  expect(parked).toBe(false);
  open();
  await turned;
  expect(await park).toEqual([{ id: 2, ok: null }]);
  expect(await k.call(JSON.stringify({ id: 3, seated: { key: "seat:D1/acme/dip", automation: "D1/dip" } }))).toEqual([{ id: 3, ok: null }]);
  expect(heard).toEqual(["turn", "turn over", ["park", "D1/dip"], ["seated", true, "seat:D1/acme/dip", "seat:D1/acme/dip"]]);
});
