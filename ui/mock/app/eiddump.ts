// The DOM of every scene, one row per `[data-eid]` element (the fidelity check, diffed by
// `eiddiff.sh`): on a production build in Chrome, one fresh page per scene at its own width and height, DPR 1, motion
// reduced, Los Angeles time, the scene's clock held (`play.ts` `holdClock`) and every random the page draws fixed (seeded); the scene played (`play.ts`), every animation finished (an
// endless one paused at 0), then settled (`play.ts` `settledRows`): fonts ready, two frames, the same dump three times 500 ms apart.
//
// Rows `scene path tag classes children sha256` (`eidrows.ts`), after a header: `path` is the eids from the root down joined
// by `/`, a repeat of one `#k`; `classes` sorted; `children` the element children; `sha256` of every computed property, by
// name, name and value. Each such element's eid-less parent is a row too (`path^`), for the `:has(>…)` rules. The rows
// of every same-origin iframe document (the sheet's frame) follow the page's, each frame's paths starting at its own
// document; a frame with no `contentDocument` (an installed plugin's sandbox) is skipped.
// A scene adds `!aria <sha256 of body's aria snapshot>` (the text in `<out>.aria/<scene>.yml`), or `!error <first line>`
// when it throws or never settles; any `!error` exits 1. No dump is committed: px depend on the machine and the Chrome build.
// `--props` also writes `<out>.props/<scene>.json.gz`, the gzip of `{ path: { property: value } }` (every computed
// property, `@tag @classes @children`, the box `@x @y @w @h`), which `eidreport.ts` reads; the tsv never holds it.
// `--shots` writes the viewport of each settled scene to `<out>.shots/<scene>.png`.
//
// `--shard k/n` dumps every n-th matching scene from the k-th (1-based), for CI's shards.
//
//   bun run mock/app/eiddump.ts <out.tsv> [--scenes <glob>[,<glob>…]] [--shard <k>/<n>] [--pages 4] [--props] [--shots]
import { createHash } from "node:crypto";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { chromium, type Browser } from "playwright-core";
import { calmAnimations, pinHost } from "./eidrows";
import { HANG_MS, holdClock, loaded, play, screenOf, settledRows } from "./play";
import { serveProd } from "./prod";
import { NOW, SCENES, type Scene } from "./scenes";

const args = process.argv.slice(2);
const flag = (name: string) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const out = args[0];
if (!out || out.startsWith("--")) throw new Error("usage: eiddump.ts <out.tsv> [--scenes <glob>[,<glob>…]] [--shard <k>/<n>] [--pages 4] [--props] [--shots]");
const glob = flag("--scenes");
const matches = (glob?.split(",") ?? ["*"]).map((one) => new RegExp(`^${one.replace(/[.+^${}()|[\]\\]/g, "\\$&").replaceAll("*", ".*").replaceAll("?", ".")}$`));
const PROPS = args.includes("--props");
const SHOTS = args.includes("--shots");
const PAGES = Number(flag("--pages") ?? 4);
const TRIES = 20;
const GAP_MS = 500;

type Dump = { rows: string[][]; aria: string } | { error: string };

async function dump(browser: Browser, base: string, scene: Scene): Promise<Dump> {
  const page = await browser.newPage({
    ...screenOf(scene),
    deviceScaleFactor: 1,
    reducedMotion: "reduce",
    timezoneId: "America/Los_Angeles",
  });
  page.setDefaultTimeout(HANG_MS);
  try {
    await holdClock(page, scene.now ?? NOW);
    // The clock is held; so is what the page reads off its host: a Mac platform, every random (a backup password, a row id).
    await page.addInitScript(pinHost);
    await page.goto(`${base}?scene=${scene.id}`, { waitUntil: "load" });
    await loaded(page);
    await play(page, scene, { states: true });
    await page.evaluate(calmAnimations);
    const rows = await settledRows(page, page, { root: null, tries: TRIES, gap: GAP_MS, props: PROPS });
    // Written as each scene settles: a run's props are gigabytes before gzip.
    if (PROPS) writeFileSync(`${out}.props/${scene.id}.json.gz`, gzipSync(JSON.stringify(Object.fromEntries(rows.map((row) => [row[0], JSON.parse(row[5]!)])))));
    if (SHOTS) await page.screenshot({ path: `${out}.shots/${scene.id}.png` });
    return { rows: rows.map((row) => row.slice(0, 5)), aria: await page.locator("body").ariaSnapshot() };
  } catch (e) {
    return { error: String(e instanceof Error ? e.message : e).split("\n")[0]! };
  } finally {
    await page.close();
  }
}

const clean = (text: string) => text.replaceAll("\\", "\\\\").replaceAll("\t", "\\t").replaceAll("\n", "\\n");

const [shard, shards] = (flag("--shard") ?? "1/1").split("/").map(Number) as [number, number];
const scenes = SCENES.filter((scene) => matches.some((match) => match.test(scene.id))).filter((_, k) => k % shards === shard - 1);
if (!scenes.length) throw new Error(`no scene matches ${glob}`);
for (const dir of ["aria", ...(PROPS ? ["props"] : []), ...(SHOTS ? ["shots"] : [])]) {
  rmSync(`${out}.${dir}`, { recursive: true, force: true });
  mkdirSync(`${out}.${dir}`, { recursive: true });
}
const { base, close } = await serveProd();
const browser = await chromium.launch({ channel: "chrome", headless: true });
const dumps = new Map<string, Dump>();
try {
  const queue = [...scenes];
  await Promise.all(
    Array.from({ length: PAGES }, async () => {
      for (let scene = queue.shift(); scene; scene = queue.shift()) dumps.set(scene.id, await dump(browser, base, scene));
    }),
  );
} finally {
  await browser.close();
  await close();
}
const lines = ["scene\tpath\ttag\tclasses\tchildren\tsha256"];
let errors = 0;
for (const { id } of scenes) {
  const one = dumps.get(id)!;
  if ("error" in one) {
    errors++;
    lines.push(`${id}\t!error\t\t\t\t${clean(one.error)}`);
    continue;
  }
  for (const row of one.rows) lines.push([id, ...row.map(clean)].join("\t"));
  writeFileSync(`${out}.aria/${id}.yml`, one.aria);
  lines.push(`${id}\t!aria\t\t\t\t${createHash("sha256").update(one.aria).digest("hex")}`);
}
writeFileSync(out, `${lines.join("\n")}\n`);
console.log(`${scenes.length} scenes, ${lines.length - 1} rows, ${errors} errors: ${out}`);
if (errors) process.exitCode = 1;
