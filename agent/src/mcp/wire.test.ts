import { afterAll, expect, test } from "bun:test";
import { createServer } from "node:net";
import { phase } from "./tools";
import { ANSWER_MS, answerMs, Interrupted, LONG_MS, Mismatched, NotTaji, wire } from "./wire";

const heard: string[] = [];
const kernel = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  fetch: async (request) => {
    const path = new URL(request.url).pathname;
    heard.push(`${request.method} ${path}`);
    if (path === "/read/slow") await Bun.sleep(1000);
    return Response.json({}, { headers: { "x-taji-version": "0.0.0" } });
  },
});
afterAll(() => void kernel.stop(true));

test("a kernel of another version refuses every call but `ui/quit`, which reaches it: the window must be able to stop it", async () => {
  heard.length = 0;
  const taji = wire(kernel.port!, () => "token");
  expect(await taji.read("busy").catch((err) => err)).toBeInstanceOf(Mismatched);
  expect(heard).toEqual(["GET /read/busy"]);
  expect((await taji.verb("ui", "quit", {})).status).toBe(200);
  expect(heard).toEqual(["GET /read/busy", "POST /verb/ui/quit"]);
});

test("a write, check, draft, Keep, new desk or run is bound long, a link's ceremony and a capture not at all, any other answer short", () => {
  for (const long of ["/verb/plugins/mine/write", "/verb/plugins/mine/provisional", "/verb/desk/d/layout/keep", "/verb/desks/new", "/verb/desk/d/studies/run", "/verb/desk/d/playbooks/run", "/verb/desk/d/playbooks/mine/run", "/get/bars?from=0"]) {
    expect(answerMs(long)).toBe(LONG_MS);
  }
  for (const none of ["/verb/link/venue/start", "/read/ui/capture?id=1"]) expect(answerMs(none)).toBeUndefined();
  for (const short of ["/read/desks", "/verb/desks/order", "/verb/desk/d/layout/keeper", "/verb/plugins/mine/writer", "/verb/desk/d/playbooks/write"]) expect(answerMs(short)).toBe(ANSWER_MS);
});

test("a call bound long says what it is doing, its route written with or without the slash", () => {
  const doing = (route: string, body = {}) => phase("commit", { route, body });
  expect(["verb/desks/new", "/verb/desks/new", "verb/desk/d/layout/keep", "verb/plugins/mine/edit"].map((route) => doing(route))).toEqual(Array(4).fill("Checking"));
  expect(["verb/desk/d/studies/run", "verb/desk/d/playbooks/run", "verb/desk/d/playbooks/mine/run"].map((route) => doing(route))).toEqual(Array(3).fill("Reading data"));
  expect(doing("verb/plugins/mine/provisional", { packages: {} })).toBe("Bundling");
  expect(doing("verb/plugins/mine/provisional", { packages: { d3: "^7" } })).toBe("Installing packages, then bundling");
  expect(doing("verb/desks/order")).toBeUndefined();
  expect(phase("read", { route: "get/bars" })).toBeUndefined();
});

test("an answer past its bound is an interruption, its outcome unknown, and so is the caller's hang-up", async () => {
  const taji = wire(kernel.port!, () => "token", undefined, undefined, () => 50);
  const late = await taji.read("slow").catch((err) => err);
  expect(late).toBeInstanceOf(Interrupted);
  expect(String(late.message)).toContain("did not answer GET /read/slow within 0.05 s");
  const hangUp = new AbortController();
  hangUp.abort();
  const unbounded = wire(kernel.port!, () => "token", undefined, undefined, () => undefined);
  expect(await unbounded.post("/read/slow", {}, hangUp.signal).catch((err) => err)).toBeInstanceOf(Interrupted);
});

test("a listener that drops the nonce's request has proved nothing: it is not this Taji, not a request lost", async () => {
  const server = createServer((socket) => socket.on("data", () => socket.destroy()));
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as { port: number };
  try {
    const refused = await wire(port, () => "token").prove().catch((err) => err);
    expect(refused).toBeInstanceOf(NotTaji);
    expect(refused.message).toContain(`127.0.0.1:${port} is not this Taji`);
  } finally {
    server.close();
  }
});
