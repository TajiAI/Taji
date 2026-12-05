import { afterAll, expect, test } from "bun:test";
import { Mismatched, wire } from "./wire";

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
