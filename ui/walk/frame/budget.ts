// `pane_gate.sh`'s mount budget, in Taji's own window (`window/`) over a kernel that holds `stopwatchpk` (the fixture
// `written/stopwatch/`, packed under `TAJI_PLUGINS`): the same source is written as `stopwatch`. Each pane writes
// `performance.now()` at its first layout effect into its text, the time from its frame's navigation to its first commit.
// Mount: the packed pane and the written one are added and closed in turn, 21 times each, the first of each dropped.
// Remount: 21 versions of the written plugin (one constant changed) are seated under a mounted pane, each read from the
// frame made again, the first dropped. The row passes when the written mount p50 and the written remount p50 are at
// most the packed mount p50 times `MOUNT` and `REMOUNT` respectively; all three are printed. Closing the window quits Taji.
//
//   bun walk/frame/budget.ts <base url> <desk>   (env GATE_TOKEN)
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type Page } from "playwright-core";
import { within } from "../within";

const [base, desk] = process.argv.slice(2) as [string, string];
const { GATE_TOKEN: TOKEN = "" } = process.env;
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 30_000;
const WRITE_MS = 600_000;
const RUNS = 21;
// Two p50s of 20 samples near 45 ms drift ±15% run to run on Linux (3 runs, 2026-12-14); a remount rides its write's tail
// (it fires on the seat), x1.34 there. Each still fails a pane twice as slow.
const MOUNT = 1.25;
const REMOUNT = 1.5;
const SOURCE = join(import.meta.dir, "written/stopwatch");

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};

async function call(path: string, body?: unknown) {
  const r = await fetch(`${base}${path}`, {
    method: body === undefined ? "GET" : "POST",
    headers: { "x-taji-token": TOKEN, "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return { status: r.status, body: (await r.json().catch(() => null)) as Record<string, unknown> | null };
}

/** The fixture's two files, `VERSION` set to `version`. */
const files = (version: number) => [
  { path: "taji-plugin.toml", text: readFileSync(join(SOURCE, "taji-plugin.toml"), "utf8") },
  { path: "ui/plugin.tsx", text: readFileSync(join(SOURCE, "ui/plugin.tsx"), "utf8").replace("const VERSION: number = 1;", `const VERSION: number = ${version};`) },
];

async function write(version: number, head: number | null) {
  const answer = await within(call("/verb/plugins/stopwatch/write", { base: head, files: files(version), note: `version ${version}` }), WRITE_MS, `stopwatch's write ${version}`);
  return answer.status === 200 && answer.body?.seated === version;
}

const frameOf = (id: string) => `.pane[data-kind="${id}.board"] iframe.framed[src*="/plugin/${id}/frame"]`;

/** The first-commit time `id`'s pane draws once its frame shows `version` (or any, when null), else null at `WAIT`. */
async function stamp(page: Page, id: string, version: number | null) {
  for (const end = Date.now() + WAIT; Date.now() < end; ) {
    const left = Math.max(end - Date.now(), 1);
    // The frame is looked up afresh each try: a version's seat swaps the iframe, and a frame held across that is the old one.
    const frame = await (await page.waitForSelector(frameOf(id), { timeout: left }).catch(() => null))?.contentFrame();
    const stamped = await frame
      ?.waitForFunction(
        ([id, version]) => {
          const at = document.querySelector(`[data-eid="${id}.at"]`)?.textContent;
          return at && (version === null || document.querySelector(`[data-eid="${id}.version"]`)?.textContent === String(version)) ? Number(at) : false;
        },
        [id, version] as const,
        { timeout: left },
      )
      .then((handle) => handle.jsonValue() as Promise<number>)
      .catch(() => null);
    if (stamped) return stamped;
  }
  return null;
}

const p50 = (ms: number[]) => [...ms].sort((a, b) => a - b)[Math.floor(ms.length / 2)]!;
const fixed = (ms: number) => ms.toFixed(1);

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  await page.waitForSelector('[data-eid="toolbar.layouts"]', { timeout: WAIT });

  // The written plugin starts at version 1 on a fresh Taji home: its write lays the checkers.
  const wrote = await write(1, null);
  const plugins = ((await call("/read/plugins")).body ?? []) as unknown as { id: string; enabled: boolean }[];
  const packed = plugins.find((row) => row.id === "stopwatchpk")?.enabled === true;
  line(wrote && packed, `the written stopwatch@1 seated: ${wrote}, the packed stopwatchpk enabled: ${packed}`);
  if (!wrote || !packed) throw new Error("no twins to time");

  /** One add, a read and a close of `id`'s pane; the stamp. */
  async function mount(id: string) {
    const added = await call(`/verb/desk/${desk}/layout/add_pane`, { kind: `${id}.board` });
    const paneId = (added.body?.pane_ids as number[] | undefined)?.[0];
    const at = added.status === 200 ? await stamp(page, id, null) : null;
    const closed = paneId === undefined ? null : await call(`/verb/desk/${desk}/layout/close_pane`, { pane_id: paneId });
    const gone = await page.waitForSelector(frameOf(id), { state: "detached", timeout: WAIT }).then(() => true, () => false);
    if (at === null || closed?.status !== 200 || !gone) throw new Error(`${id}: add ${added.status}, stamp ${at}, close ${closed?.status}, frame ${gone ? "gone" : "still there"}`);
    return at;
  }
  const packedMs: number[] = [];
  const writtenMs: number[] = [];
  for (let i = 0; i < RUNS; i++) {
    for (const [id, into] of [["stopwatchpk", packedMs], ["stopwatch", writtenMs]] as const) {
      const at = await mount(id);
      if (i > 0) into.push(at);
    }
  }

  const added = await call(`/verb/desk/${desk}/layout/add_pane`, { kind: "stopwatch.board" });
  const remountMs: number[] = [];
  for (let version = 2; version < 2 + RUNS; version++) {
    if (!(await write(version, version - 1))) throw new Error(`the write of stopwatch@${version} did not seat`);
    const at = await stamp(page, "stopwatch", version);
    if (at === null) throw new Error(`stopwatch@${version}'s remounted pane drew no stamp`);
    if (version > 2) remountMs.push(at);
  }

  const [mountP, remountP, packedP] = [p50(writtenMs), p50(remountMs), p50(packedMs)];
  const ratio = (ms: number) => (ms / packedP).toFixed(2);
  console.log(`packed mount p50 ${fixed(packedP)} ms, written mount p50 ${fixed(mountP)} ms (x${ratio(mountP)}), written remount p50 ${fixed(remountP)} ms (x${ratio(remountP)}); ${packedMs.length} samples each; panes ${added.status}`);
  console.log(`packed ${packedMs.map(fixed).join(" ")}\nwritten ${writtenMs.map(fixed).join(" ")}\nremount ${remountMs.map(fixed).join(" ")}`);
  line(mountP <= packedP * MOUNT && remountP <= packedP * REMOUNT, `the written pane's mount p50 ${fixed(mountP)} ms is at most x${MOUNT} and its remount p50 ${fixed(remountP)} ms at most x${REMOUNT} the packed pane's mount p50 ${fixed(packedP)} ms`);
} catch (e) {
  line(false, `the budget rows threw: ${String(e)}`);
} finally {
  await within(app.close(), 30_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
