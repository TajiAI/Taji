// A plugin reel (`plugins.ts`) cut into a seamless loop for the docs home: the recording from its `start` cue (else its first
// frame) to its `loop` cue, cropped to its `frame` cue, the frames after `loop` crossfaded over its first ones (the loop's last
// frame runs on into its first), scaled to 1920 wide.
//
//   bun run mock/app/film/loop.ts <in.mp4> <out-stem>     reads <in>.cues.json; writes <out-stem>.mp4 (H.264), .hevc.mp4 and
//      .av1.mp4 (`codecs.ts`), and .jpg, the poster: the loop's first frame, at the best quality within `POSTER_MAX`.
import { spawnSync } from "node:child_process";
import { readFileSync, rmSync, statSync } from "node:fs";
import { encodes } from "./codecs";

/** The recorder's device scale (`kit.ts`): a CSS px of the cue's box is this many of the recording's. */
const SCALE = 2;
const OUT_W = 1920;
/** A loop's budget: each encode within about 2 MB over its 6 s, so H.264 is capped at 2.4 Mb/s, and the poster within 300 KB. */
const H264_MBPS = 2.4;
const POSTER_MAX = 300_000;

const [input, stem] = process.argv.slice(2);
if (!input?.endsWith(".mp4") || !stem) throw new Error("usage: loop.ts <in.mp4> <out-stem>");
type Cue = { t: number; name: string; box: { x: number; y: number; width: number; height: number } | null };
const cues: Cue[] = JSON.parse(readFileSync(`${input.slice(0, -".mp4".length)}.cues.json`, "utf8"));
const box = cues.find((one) => one.name === "frame")?.box;
const start = cues.find((one) => one.name === "start")?.t ?? 0;
const end = cues.find((one) => one.name === "loop")?.t;
if (!box || end === undefined) throw new Error(`${input}: needs a frame cue with a box and a loop cue`);
const probe = spawnSync("ffprobe", ["-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries", "stream=nb_read_packets,r_frame_rate", "-of", "csv=p=0", input], { encoding: "utf8" });
const [rate, frames] = probe.stdout.trim().split(",");
const fps = Number(rate!.split("/")[0]);
const fade = Number(frames) / fps - end;
if (!(fade > 0)) throw new Error(`${input}: nothing filmed past the loop cue at ${end} s`);

const [w, h, x, y] = [box.width, box.height, box.x, box.y].map((v) => Math.round(v * SCALE));
const graph = [
  `[0:v]crop=${w}:${h}:${x}:${y},split[a][b]`,
  `[a]trim=start=${end},setpts=PTS-STARTPTS[tail]`,
  `[b]trim=start=${start}:end=${end},setpts=PTS-STARTPTS[head]`,
  `[tail][head]xfade=transition=fade:duration=${fade}:offset=0,scale=${OUT_W}:-2:flags=lanczos,format=yuv420p,split=4[h264][hevc][av1][poster]`,
].join(";");
const args = ["-v", "error", "-y", "-i", input, "-filter_complex", graph, ...encodes(stem, H264_MBPS), "-map", "[poster]", "-frames:v", "1", `${stem}.png`];
if (spawnSync("ffmpeg", args, { stdio: "inherit" }).status !== 0) throw new Error(`ffmpeg failed: ${stem}`);
for (let q = 5; ; q++) {
  if (spawnSync("ffmpeg", ["-v", "error", "-y", "-i", `${stem}.png`, "-q:v", String(q), `${stem}.jpg`], { stdio: "inherit" }).status !== 0) throw new Error(`ffmpeg failed: ${stem}.jpg`);
  if (statSync(`${stem}.jpg`).size <= POSTER_MAX) break;
}
rmSync(`${stem}.png`);
console.log(`${stem}: ${(end - start).toFixed(2)} s at ${fps} a second, ${fade.toFixed(2)} s crossfaded, from ${w}×${h} of ${input}`);
