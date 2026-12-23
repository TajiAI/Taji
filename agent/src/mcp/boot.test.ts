import { afterAll, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { boot } from "./boot";
import { stub, unstub } from "./stub";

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
