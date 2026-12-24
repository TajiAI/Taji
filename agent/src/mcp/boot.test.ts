import { afterAll, expect, setSystemTime, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { boot } from "./boot";
import { stub, unauthorized, unstub } from "./stub";

// A kernel that refuses before it logs: a line on stderr, exit 1.
const dir = mkdtempSync(join(tmpdir(), "taji-boot-"));
const taji = stub(dir, "taji", 'console.error("taji: store schema 9, this kernel 14: delete it");\nconsole.error();\nprocess.exit(1);\n');
const held = { bin: process.env.TAJI_BIN, state: process.env.TAJI_STATE_DIR, wire: process.env.TAJI_WIRE };
// Any free port: the one a kernel writes to `<state>/wire-port`, and this one writes none.
process.env.TAJI_WIRE = "0";
process.env.TAJI_BIN = taji;
process.env.TAJI_STATE_DIR = dir;
afterAll(() => {
  for (const [key, value] of [["TAJI_BIN", held.bin], ["TAJI_STATE_DIR", held.state], ["TAJI_WIRE", held.wire]] as const) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  unstub(dir);
});

test("a kernel that refuses to boot reaches the caller as its last stderr line, kept in boot.log", async () => {
  const refused = await boot(() => "").then(() => null, (error: Error) => error.message);
  expect(refused).toContain("Taji exited (1)");
  expect(refused).toContain("taji: store schema 9, this kernel 14: delete it");
  expect(refused).toContain(join(dir, "boot.log"));
});

/** `boot` of `source` as `taji`, on a port whose listener answers each proof asked with `proves(started)`: whether it holds the token, `started` once the child has said so. */
async function booted(source: string, proves: (started: boolean) => boolean): Promise<string | null> {
  let started = false;
  const kernel = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    idleTimeout: 0,
    fetch: (request, server) => {
      if (new URL(request.url).pathname !== "/started") return unauthorized(request, server.port!, proves(started) ? ["t"] : []);
      started = true;
      return new Promise<Response>(() => {});
    },
  });
  writeFileSync(join(dir, "wire-port"), String(kernel.port));
  process.env.TAJI_BIN = stub(dir, "taji-booting", source);
  try {
    return await boot(() => "t").then(() => null, (error: Error) => error.message);
  } finally {
    process.env.TAJI_BIN = taji;
    await kernel.stop(true);
  }
}
const later = (ms: number) => setSystemTime(Date.now() + ms);

test("a kernel still booting after ten minutes is waited for while it runs", async () => {
  let asks = 0;
  // It runs until the listener drops this request.
  const refused = await booted('import { readFileSync } from "node:fs";\nawait fetch(`http://127.0.0.1:${readFileSync(`${process.env.TAJI_STATE_DIR}/wire-port`, "utf8")}/started`).catch(() => {});\n', (started) => {
    if (!started) return false;
    if (++asks === 1) later(600_000);
    return asks === 3;
  });
  expect(refused).toBeNull();
  expect(asks).toBe(3);
});

test("a kernel that exits 0 over another Taji's state dir leaves that one 60 s to answer", async () => {
  const refused = await booted("process.exit(0);\n", () => (later(20_000), false));
  expect(refused).toMatch(/^Taji did not answer on 127\.0\.0\.1:\d+ within 60 s$/);
});
