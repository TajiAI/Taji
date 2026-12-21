// A kernel for `main.ts`'s tests, a process of its own: `hung` takes connects and answers nothing, not even SIGTERM; `up`
// proves its token and opens the page. Each logs the boot line the kernel does.
import { createHmac } from "node:crypto";
import { appendFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.env.TAJI_STATE_DIR as string;
const port = Number(process.env.TAJI_WIRE);
const hung = process.argv[2] === "hung";
if (hung) process.on("SIGTERM", () => {});
writeFileSync(join(dir, "wire-token"), "tok");
Bun.serve({
  port,
  hostname: "127.0.0.1",
  idleTimeout: 0,
  fetch(req): Response | Promise<Response> {
    if (hung) return new Promise<Response>(() => {});
    const { pathname } = new URL(req.url);
    const nonce = req.headers.get("x-taji-nonce");
    if (nonce) return new Response(null, { status: 401, headers: { "x-taji-proof": createHmac("sha256", "tok").update(`${port}:${nonce}`).digest("hex") } });
    if (pathname === "/verb/ui/open") return Response.json({ url: `http://127.0.0.1:${port}/app/?n=1` });
    if (pathname === "/read/busy") return Response.json({ running: [], held: [] });
    return Response.json({});
  },
});
appendFileSync(join(dir, "taji.log"), `[2026-01-01T00:00:00Z INFO  taji::kernel] taji 0.0.0 test/test booted pid=${process.pid} (RUST_LOG=<unset>)\n`);
console.log("listening");
