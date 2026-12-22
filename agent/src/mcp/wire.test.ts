import { afterAll, expect, test } from "bun:test";
import { createServer } from "node:net";
import { Mismatched, NotTaji, wire } from "./wire";

const heard: string[] = [];
const kernel = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  fetch: (request) => {
    heard.push(`${request.method} ${new URL(request.url).pathname}`);
    return Response.json({}, { headers: { "x-taji-version": "0.0.0" } });
  },
});
afterAll(() => void kernel.stop(true));

test("a kernel of another version refuses every call but `ui/quit`, which reaches it: the window must be able to stop it", async () => {
  const taji = wire(kernel.port!, () => "token");
  expect(await taji.read("busy").catch((err) => err)).toBeInstanceOf(Mismatched);
  expect(heard).toEqual(["GET /read/busy"]);
  expect((await taji.verb("ui", "quit", {})).status).toBe(200);
  expect(heard).toEqual(["GET /read/busy", "POST /verb/ui/quit"]);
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
