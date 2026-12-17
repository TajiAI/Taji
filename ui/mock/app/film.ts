// A reel filmed frame by frame, 120 a second, for the taji.is landing page, where `clip.ts` shoots settled stills for the README: transitions,
// streamed replies, drags and canvas redraws as they happen, on the prod mock (`prod.ts`). A chapter is a module under `film/`
// composed of `film/kit.ts`'s helpers.
//
//   bun run mock/app/film.ts <out.mp4> <reel> [base]   needs Chrome and ffmpeg on PATH; writes <out>.mp4 (H.264),
//                                                  <out>.json, the chapter marks: one a chapter in order, { name, at }
//                                                  in seconds where the reel films it, else null; and <out>.cues.json,
//                                                  the camera's cues, { t, name, box }. With `base`, the reel is filmed
//                                                  on the mock served there. Reel `site` films each chapter in a child
//                                                  of its own, `PARALLEL` at once, and joins their files.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ch1 } from "./film/ch1";
import { ch2 } from "./film/ch2";
import { ch3 } from "./film/ch3";
import { ch4 } from "./film/ch4";
import { ch5 } from "./film/ch5";
import { ch6 } from "./film/ch6";
import { darkpool, gex, orderflow, sectors } from "./film/plugins";
import { drag, FPS, leftEnd, load, mark, page, press, shoot, wait } from "./film/kit";
import { serveProd } from "./prod";
import { PACKED } from "./packed";

/** A reply streamed into the agent's float, then the staged bracket's take profit dragged up. */
async function probe() {
  // The asked scene unplayed: its question unsent.
  await load("agent-tool");
  await page.locator('[data-eid="agent"] textarea').focus();
  for (const key of "What's the trend on this chart?") {
    await page.keyboard.type(key);
    await wait(30);
  }
  mark(1, "reply");
  await press(page.getByRole("button", { name: "Send message", exact: true }));
  await wait(3500);
  mark(2, "drag");
  await load("chart-position-staged", undefined, undefined, true);
  await wait(400);
  const [x, y] = await leftEnd("ch.pill.tp1");
  await drag([x, y], [x, y - 120], 1200);
  await wait(1200);
}

const REELS: Record<string, () => Promise<void>> = { ch1, ch2, ch3, ch4, ch5, ch6, probe, orderflow, gex, darkpool, sectors };
const CHAPTERS = ["ch1", "ch2", "ch3", "ch4", "ch5", "ch6"];
// 6 at once filmed the site reel in 2:32, 3 in 4:34: a chapter's frame takes about as long either way.
const PARALLEL = 6;

type Mark = { name: string; at: number } | null;
type Cue = { t: number; name: string; box: unknown };

/** The six chapters filmed by children on the mock at `base`, `PARALLEL` at once, joined into `<stem>.mp4`, `.json`, `.cues.json`. */
async function site(stem: string, base: string) {
  const tmp = mkdtempSync(join(tmpdir(), "taji-site-"));
  try {
    const parts = CHAPTERS.map((ch) => join(tmp, ch));
    const children = new Set<Bun.Subprocess>();
    let k = 0;
    const filmer = async () => {
      for (let i = k++; i < CHAPTERS.length; i = k++) {
        const child = Bun.spawn(["bun", "run", import.meta.path, `${parts[i]}.mp4`, CHAPTERS[i]!, base], { stdio: ["inherit", "inherit", "inherit"] });
        children.add(child);
        const code = await child.exited;
        children.delete(child);
        if (code !== 0) throw new Error(`${CHAPTERS[i]} exited ${code}`);
      }
    };
    try {
      await Promise.all(Array.from({ length: PARALLEL }, filmer));
    } catch (e) {
      for (const child of children) child.kill();
      throw e;
    }
    const marks: Mark[] = [];
    const cues: Cue[] = [];
    let offset = 0;
    for (const [i, part] of parts.entries()) {
      const mark = (JSON.parse(readFileSync(`${part}.json`, "utf8")) as Mark[])[i]!;
      marks.push({ ...mark, at: (Math.round(mark.at * FPS) + offset) / FPS });
      for (const cue of JSON.parse(readFileSync(`${part}.cues.json`, "utf8")) as Cue[]) cues.push({ ...cue, t: (Math.round(cue.t * FPS) + offset) / FPS });
      const probe = spawnSync("ffprobe", ["-v", "error", "-count_packets", "-select_streams", "v", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", `${part}.mp4`], { encoding: "utf8" });
      if (probe.status !== 0) throw new Error(`ffprobe failed: ${part}.mp4`);
      offset += Number(probe.stdout.trim());
    }
    writeFileSync(join(tmp, "parts.txt"), parts.map((part) => `file '${part}.mp4'\n`).join(""));
    const concat = ["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", join(tmp, "parts.txt"), "-c", "copy", "-movflags", "+faststart", `${stem}.mp4`];
    if (spawnSync("ffmpeg", concat, { stdio: "inherit" }).status !== 0) throw new Error(`ffmpeg failed: ${stem}.mp4`);
    writeFileSync(`${stem}.json`, JSON.stringify(marks));
    writeFileSync(`${stem}.cues.json`, JSON.stringify(cues));
    console.log(`${stem}: ${offset} frames in ${(offset / FPS).toFixed(2)} s, marks ${JSON.stringify(marks)}`);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

const [out, reel, served] = process.argv.slice(2);
const run = REELS[reel ?? ""];
if (!out?.endsWith(".mp4") || !(run || reel === "site")) throw new Error(`usage: film.ts <out.mp4> <${[...Object.keys(REELS), "site"].join("|")}> [base]`);
const stem = out.slice(0, -".mp4".length);
const { base, close } = served ? { base: served, close: async () => {} } : await serveProd(undefined, [], { plugins: PACKED });
try {
  await (run ? shoot(stem, base, run) : site(stem, base));
} finally {
  await close();
}
