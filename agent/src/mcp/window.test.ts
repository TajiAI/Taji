import { afterAll, afterEach, expect, jest, test } from "bun:test";
import { mkdtempSync, readdirSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { stub, unstub } from "./stub";
import { openWindow, type Wire } from "./wire";

// A first window whose `taji ui` keeps running, on a state dir of its own.
const dir = mkdtempSync(join(tmpdir(), "taji-window-"));
// It stays up until `afterAll` kills it by the pid it wrote.
const taji = stub(dir, "taji", 'await Bun.write(`${process.env.TAJI_STATE_DIR}/ui-${process.pid}.pid`, String(process.pid));\nsetInterval(() => {}, 2 ** 30);\n');
const held = { bin: process.env.TAJI_BIN, state: process.env.TAJI_STATE_DIR };
process.env.TAJI_BIN = taji;
process.env.TAJI_STATE_DIR = dir;
afterAll(() => {
  for (const file of readdirSync(dir).filter((name) => /^ui-\d+\.pid$/.test(name))) process.kill(Number(readFileSync(join(dir, file), "utf8")));
  for (const [key, value] of [["TAJI_BIN", held.bin], ["TAJI_STATE_DIR", held.state]] as const) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  unstub(dir);
});

afterEach(() => void jest.useRealTimers());

/** A kernel whose `ui/clients` reads `counts` in turn, the last one ever after, and how many reads it has answered. */
function counting(...counts: number[]) {
  const kernel = {
    reads: 0,
    wire: {
      read: async () => {
        kernel.reads++;
        return { status: 200, body: { clients: counts.length > 1 ? counts.shift() : counts[0] } };
      },
    } as unknown as Wire,
  };
  return kernel;
}

test("a window still loading after ten minutes is waited for while its `taji ui` runs, and open once the kernel counts it", async () => {
  jest.useFakeTimers();
  let clients = 1;
  let reads = 0;
  const wire = { read: async () => (reads++, { status: 200, body: { clients } }) } as unknown as Wire;
  let ended: string | undefined;
  void openWindow([], wire).then(() => (ended = "open"), (error: Error) => (ended = error.message));
  const turn = () => new Promise((settled) => setImmediate(settled));
  // The count before the launch, then the first poll of the wait.
  while (reads < 2) await turn();
  await turn();
  jest.advanceTimersByTime(600_000);
  await turn();
  expect(ended).toBeUndefined();
  clients = 2;
  while (ended === undefined) {
    jest.advanceTimersByTime(200);
    await turn();
  }
  expect(ended).toBe("open");
});

test("a window the kernel counts is open as soon as it does", async () => {
  const kernel = counting(1, 1, 1, 2);
  await openWindow([], kernel.wire);
  // The count's rise ended the wait: the stub `taji` still runs, and the polls stopped at the read that said 2.
  expect(kernel.reads).toBe(4);
});
