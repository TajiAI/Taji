import { afterAll, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { stub, unstub } from "./stub";
import { openWindow, type Wire } from "./wire";

// A first window whose `taji ui` keeps running, on a state dir of its own.
const dir = mkdtempSync(join(tmpdir(), "taji-window-"));
const taji = stub(dir, "taji", "await Bun.sleep(3000);\n");
const held = { bin: process.env.TAJI_BIN, state: process.env.TAJI_STATE_DIR };
process.env.TAJI_BIN = taji;
process.env.TAJI_STATE_DIR = dir;
afterAll(() => {
  for (const [key, value] of [["TAJI_BIN", held.bin], ["TAJI_STATE_DIR", held.state]] as const) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  unstub(dir);
});

/** A kernel whose `ui/clients` reads `counts` in turn, the last one ever after. */
const counting = (...counts: number[]): Wire => ({ read: async () => ({ status: 200, body: { clients: counts.length > 1 ? counts.shift() : counts[0] } }) }) as unknown as Wire;

test("a window the kernel never counts is not open: the wait ends in a refusal naming the log", async () => {
  const started = Date.now();
  const refused = await openWindow([], counting(1), 600).then(() => null, (error: Error) => error.message);
  expect(refused).toContain("Taji's window has not loaded after 0.6 s");
  expect(refused).toContain(join(dir, "window.log"));
  expect(Date.now() - started).toBeLessThan(2000);
});

test("a window the kernel counts is open as soon as it does", async () => {
  const started = Date.now();
  await openWindow([], counting(1, 1, 1, 2), 5000);
  expect(Date.now() - started).toBeLessThan(2000);
});
