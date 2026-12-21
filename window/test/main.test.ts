// `main.ts` itself, run in a process of its own over a stand-in for Electron (`fake/window.ts`) and a kernel of the test's (`fake/kernel.ts`).
import { afterEach, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

const FAKE = join(import.meta.dirname, "fake");
const live: (() => void)[] = [];
afterEach(() => live.splice(0).forEach((stop) => stop()));

const free = () =>
  new Promise<number>((done) => {
    const probe = createServer().listen(0, "127.0.0.1", () => {
      const { port } = probe.address() as { port: number };
      probe.close(() => done(port));
    });
  });

const booted = (state: string) => [...(existsSync(join(state, "taji.log")) ? readFileSync(join(state, "taji.log"), "utf8") : "").matchAll(/booted pid=(\d+)/g)].map((line) => Number(line[1]));

/** A state dir and port of its own; `bin` starts a kernel that answers, as the window's `TAJI_BIN` does. */
async function home() {
  const state = mkdtempSync(join(tmpdir(), "window-main-"));
  mkdirSync(join(state, "electron"));
  // Past the first close, which the page asks about once.
  writeFileSync(join(state, "electron", "closed-once"), "");
  const env = { ...process.env, TAJI_STATE_DIR: state, TAJI_WIRE: String(await free()), TAJI_WINDOW: "", TAJI_SPAWNED: undefined };
  const bin = join(state, "taji.sh");
  writeFileSync(bin, `#!/bin/sh\nexec "${process.execPath}" "${join(FAKE, "kernel.ts")}" up\n`);
  chmodSync(bin, 0o755);
  live.push(() => booted(state).forEach((pid) => {
    try {
      process.kill(pid, "SIGKILL");
    } catch {
      // Gone already.
    }
  }));
  return { state, env, bin };
}

async function kernel(env: Record<string, string | undefined>, mode: "hung" | "up") {
  const child = Bun.spawn([process.execPath, join(FAKE, "kernel.ts"), mode], { env, stdout: "pipe", stderr: "inherit" });
  live.push(() => child.kill("SIGKILL"));
  await child.stdout.getReader().read();
  return child;
}

async function run<T>(scenario: string, env: Record<string, string | undefined>): Promise<T> {
  const child = Bun.spawn([process.execPath, join(FAKE, "window.ts")], { env: { ...env, SCENARIO: scenario }, stdout: "pipe", stderr: "pipe" });
  live.push(() => child.kill("SIGKILL"));
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  if (code !== 0) throw new Error(`${scenario} exited ${code}: ${err}`);
  return JSON.parse(out.trim().split("\n").at(-1)!) as T;
}

type Placed = { first: { x: number; y: number; width: number; height: number }; again: unknown; max: boolean; full: boolean };
const MAIN = { x: 0, y: 25, width: 1600, height: 1000 };
const SECOND = { x: 1600, y: 0, width: 1920, height: 1080 };

// The stand-in for `taji` is a shell script.
const unix = test.skipIf(process.platform === "win32");

unix("the main window opens again where it was closed, maximized and full screen too, and on the primary display once its own has gone", async () => {
  const { env, bin } = await home();
  const at = { x: 1700, y: 40, width: 1200, height: 800 };
  const both = { ...env, TAJI_BIN: bin, DISPLAYS: JSON.stringify([MAIN, SECOND]) };
  const moved = await run<Placed>("place", { ...both, MOVE: JSON.stringify({ bounds: at, max: true, full: false }) });
  expect(moved).toMatchObject({ again: at, max: true, full: false });
  expect(moved.first).toMatchObject({ x: 80, y: 75, width: 1440, height: 900 });
  // The next launch, on the file alone; a Mac's full-screen window says maximized too, which is not kept.
  const launched = await run<Placed>("place", { ...both, MOVE: JSON.stringify({ bounds: at, max: false, full: false }) });
  expect(launched.first).toMatchObject(at);
  const full = await run<Placed>("place", { ...both, MOVE: JSON.stringify({ bounds: at, max: true, full: true }) });
  expect(full).toMatchObject({ again: at, max: false, full: true });
  const unplugged = await run<Placed>("place", { ...both, DISPLAYS: JSON.stringify([MAIN]), MOVE: JSON.stringify({ bounds: at, max: false, full: false }) });
  expect(unplugged.first).toMatchObject({ x: 80, y: 75, width: 1440, height: 900 });
});

unix("after a failed start, Open Taji tries again in the same window, and once open only fronts it", async () => {
  const { env, bin, state } = await home();
  const said = await run<{ windows: number; pressed: string; after: number }>("retry", { ...env, TAJI_BIN: join(state, "none"), LATER_BIN: bin });
  expect(said).toMatchObject({ windows: 1, after: 1 });
  expect(said.pressed).toContain("Starting Taji…");
});

unix("a quit asks a hung kernel for a second, says it could not check, and leaves a second after the yes", async () => {
  const { env, bin } = await home();
  await kernel(env, "hung");
  const said = await run<{ box: { message: string; detail: string }; dialog: number; gone: number }>("quit", { ...env, TAJI_BIN: bin });
  expect(said.box.message).toBe("Quit Taji?");
  expect(said.box.detail).toContain("could not check");
  // Room over the second for a loaded machine; the wait it replaces was 30 s.
  expect(said.dialog).toBeLessThan(5000);
  expect(said.gone).toBeLessThan(5000);
});

unix("a kernel that listens but does not answer is offered Restart, which ends it and opens the page on a new one", async () => {
  const { env, bin, state } = await home();
  const hung = await kernel(env, "hung");
  const said = await run<{ boxes: { message: string; buttons: string[] }[] }>("silent", { ...env, TAJI_BIN: bin, TIME: "10" });
  expect(said.boxes).toEqual([{ message: "Taji is not answering.", buttons: ["Restart Taji", "Keep waiting"] }]);
  await hung.exited;
  expect(hung.signalCode).toBe("SIGKILL");
  expect(booted(state)).toHaveLength(2);
});
