import { expect, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Answer, Wire } from "../../agent/src/mcp/wire";
import { askedQuit, quitAsk, quitVerdict, seats, stopNow, suspensions, tail } from "../src/quit";

/** A kernel answering each read from `nodes`, 404 for any other; `throws` a failed read instead. */
function kernel(nodes: Record<string, unknown>, throws = false) {
  return {
    read: async (path: string): Promise<Answer> => {
      if (throws) throw new Error("the read failed");
      return path in nodes ? { status: 200, body: nodes[path] } : { status: 404, body: { error: "no" } };
    },
  } as unknown as Wire;
}

test("seats is what busy reads; a refused or failed read is null", async () => {
  const busy = { running: ["orb on Alpaca paper"], held: ["AAPL stop 182.50 on rh-main"] };
  expect(await seats(kernel({ busy }))).toEqual(busy);
  expect(await seats(kernel({}))).toBeNull();
  expect(await seats(kernel({ busy }, true))).toBeNull();
});

test("none running or held asks the kernel at once; some of either, or unknown, asks", () => {
  expect(quitAsk({ running: [], held: [] })).toBeNull();
  expect(quitAsk({ running: ["orb on Alpaca paper"], held: [] })).toBe(
    "orb on Alpaca paper is running. It stops until Taji is open again and the vault is unlocked. It does not close positions.",
  );
  expect(quitAsk({ running: [], held: ["AAPL stop 182.50 on rh-main"] })).toContain("Taji holds 1 exit: AAPL stop 182.50 on rh-main");
  expect(quitAsk(null)).toContain("could not check");
});

test("a quit agreed to while the kernel will not answer stops its exits too; one refused asks again on them, and no is no quit", async () => {
  const held = ["AAPL stop 182.50 on rh-main"];
  /** What the quit said and posted, the kernel refusing over `refuses` until exits are stopped, the user saying `yes`. */
  const asked = async (busy: Parameters<typeof askedQuit>[0], refuses: string[] | null = null, yes = true) => {
    const said: string[] = [];
    const posted: boolean[] = [];
    await askedQuit(
      busy,
      async (one) => (said.push(one), yes),
      async (stopExits) => (posted.push(stopExits), stopExits ? null : refuses),
    );
    return { said, posted };
  };
  expect(await asked(null)).toEqual({ said: [quitAsk(null)!], posted: [true] });
  expect(await asked({ running: [], held })).toEqual({ said: [quitAsk({ running: [], held })!], posted: [true] });
  expect(await asked({ running: [], held: [] })).toEqual({ said: [], posted: [false] });
  expect(await asked({ running: [], held: [] }, held)).toEqual({ said: [quitAsk({ running: [], held })!], posted: [false, true] });
  expect((await asked(null, null, false)).posted).toEqual([]);
});

test("each suspension is told once: a level's and a held order's", () => {
  const why = "crossed 182.50 at 2026-11-03T14:31:00Z while Taji was closed";
  const rows = [
    {
      symbol: "AAPL",
      owners: [{ legs: [{ leg: "stop", level: "182.50", suspended: why }, { leg: "take", level: "199", suspended: null }] }],
      activations: [{ suspended: "NVDA crossed ge 90 at 2026-11-03T14:31:00Z while Taji was closed" }, { suspended: null }],
    },
  ];
  const told = new Set<string>();
  expect(suspensions(rows, told)).toEqual([`AAPL stop 182.50: ${why}`, "AAPL held order: NVDA crossed ge 90 at 2026-11-03T14:31:00Z while Taji was closed"]);
  expect(suspensions(rows, told)).toEqual([]);
});

test("a suspension is told again once its level was watched between, and on each account that holds it", () => {
  const held = (account: string, suspended: string | null) => ({ account, legs: [{ leg: "stop", level: "182.50", suspended }] });
  const rows = (...owners: ReturnType<typeof held>[]) => [{ symbol: "AAPL", owners }];
  const told = new Set<string>();
  const line = "AAPL stop 182.50: the venue refused it";
  const why = "the venue refused it";
  expect(suspensions(rows(held("a", why)), told)).toEqual([line]);
  expect(suspensions(rows(held("a", why), held("b", why)), told)).toEqual([line]);
  expect(suspensions(rows(held("a", null), held("b", why)), told)).toEqual([]);
  expect(suspensions(rows(held("a", why), held("b", why)), told)).toEqual([line]);
});

test("only a last exit line of ui/quit is a quit someone asked for", () => {
  const line = (what: string) => `[2026-10-09T12:00:00Z INFO  taji::exit_trace] taji pid=42 ${what}\n`;
  expect(quitVerdict(line("exiting: ui/quit")).asked).toBe(true);
  expect(quitVerdict(line("exiting: ui/quit") + line("exiting: SIGTERM")).asked).toBe(false);
  expect(quitVerdict(line(": panic on thread main: boom").replace(" :", ":")).asked).toBe(false);
  expect(quitVerdict("[x INFO taji] taji booted pid=42 (RUST_LOG=)\n").asked).toBe(false);
  expect(quitVerdict("").asked).toBe(false);
  expect(quitVerdict(line("exiting: ui/quit") + line("exiting: SIGTERM"))).toEqual({
    asked: false,
    line: "[2026-10-09T12:00:00Z INFO  taji::exit_trace] taji pid=42 exiting: SIGTERM",
  });
  expect(quitVerdict("")).toEqual({ asked: false, line: null });
});

test("tail reads the file's end, and nothing for no file", () => {
  const dir = mkdtempSync(join(tmpdir(), "quit-"));
  const path = join(dir, "taji.log");
  writeFileSync(path, `${"x".repeat(70_000)}\nend`);
  expect(tail(path).length).toBe(65536);
  expect(tail(path).endsWith("\nend")).toBe(true);
  expect(tail(join(dir, "none"))).toBe("");
});

/** A kernel in its own process (the caller blocks its thread): it exits 50 ms after a `ui/quit` under token `tok`, nonzero on any other request, unless it `stays`. */
async function listener(stays = false) {
  const script = `const s = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch(req) {
    const ok = req.method === "POST" && new URL(req.url).pathname === "/verb/ui/quit" && req.headers.get("x-taji-token") === "tok";
    if (!${stays}) setTimeout(() => process.exit(ok ? 0 : 1), 50);
    return new Response('{"quit":true}');
  } }); console.log(s.port);`;
  const child = Bun.spawn(["bun", "-e", script], { stdout: "pipe" });
  const line = await child.stdout.getReader().read();
  return { child, port: Number(new TextDecoder().decode(line.value).trim()) };
}

test("stopNow sends ui/quit under the token and returns once the listener has closed", async () => {
  const { child, port } = await listener();
  expect(stopNow(port, "tok", 60_000)).toBe(true);
  expect(await child.exited).toBe(0);
});

test("stopNow gives up at its bound on a kernel that stays up, and reports a port nothing listens on as stopped", async () => {
  const { child, port } = await listener(true);
  const began = performance.now();
  expect(stopNow(port, "tok", 600)).toBe(false);
  expect(performance.now() - began).toBeGreaterThanOrEqual(550);
  child.kill();
  await child.exited;
  expect(stopNow(port, "tok", 60_000)).toBe(true);
});
