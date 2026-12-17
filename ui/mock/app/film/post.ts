// The film's camera in post, as the storyboard (taji.is `demo.js`) moves its stage: a settle at each chapter's mark, scale 1.04
// to 1 about the centre over 2.6 s, and between a `zoom-in` cue and `zoom-out` the cued box's centre carried to (720, 427.5)
// at 2.2×, easing there and back over 1.4 s. The camera is one `perspective` filter, a crop of the recording moving by the
// subpixel (`crop` and `zoompan` step by whole pixels, which shimmers text), clamped to the frame, then scaled to the output.
//
//   bun run mock/app/film/post.ts <in.mp4> <out-stem>     reads <in>.json and <in>.cues.json; writes <out-stem>.mp4
//      (H.264), .hevc.mp4, .av1.mp4, .json (the marks) and .jpg, the poster: chapter 3's last frame. Each keyframes every 2 s
//      and HEVC and AV1 are capped near 1.6 Mb/s, H.264 (the fallback, which smears a fast zoom at that rate) near 4 Mb/s; at 1920×1200 and 120 fps it needs level 5.2.
import { spawnSync } from "node:child_process";
import { copyFileSync, readFileSync, rmSync, writeFileSync } from "node:fs";

/** The window the recorder films, in CSS px; the recording is it at device scale 2. */
const [VW, VH] = [1440, 900];
const [OUT_W, OUT_H] = [1920, 1200];
const FPS = 120;
const SETTLE = { s: 1.04, dur: 2.6, ease: [0.2, 0.8, 0.2, 1] };
/** The storyboard's 1280×800 stage frames a zoom about (640, 380): the same point of this window. */
const ZOOM = { z: 2.2, at: [VW / 2, (380 / 800) * VH], dur: 1.4, ease: [0.65, 0, 0.2, 1] };

/** The camera as CSS transforms it: a window point p shows at s·p + (tx, ty). */
type Cam = { s: number; tx: number; ty: number };
type Move = { t: number; dur: number; ease: number[]; from: Cam; to: Cam };
const REST: Cam = { s: 1, tx: 0, ty: 0 };

const [input, stem] = process.argv.slice(2);
if (!input?.endsWith(".mp4") || !stem) throw new Error("usage: post.ts <in.mp4> <out-stem>");
const inStem = input.slice(0, -".mp4".length);
const marks: ({ name: string; at: number } | null)[] = JSON.parse(readFileSync(`${inStem}.json`, "utf8"));
const cues: { t: number; name: string; box: { x: number; y: number; width: number; height: number } | null }[] = JSON.parse(readFileSync(`${inStem}.cues.json`, "utf8"));

const bezier = (u: number, a: number, b: number) => 3 * (1 - u) ** 2 * u * a + 3 * (1 - u) * u ** 2 * b + u ** 3;
function eased([x1, y1, x2, y2]: number[], p: number) {
  let [lo, hi] = [0, 1];
  for (let i = 0; i < 40; i++) {
    const u = (lo + hi) / 2;
    if (bezier(u, x1!, x2!) < p) lo = u;
    else hi = u;
  }
  return bezier((lo + hi) / 2, y1!, y2!);
}
const mix = (a: Cam, b: Cam, e: number): Cam => ({ s: a.s + (b.s - a.s) * e, tx: a.tx + (b.tx - a.tx) * e, ty: a.ty + (b.ty - a.ty) * e });

const moves: Move[] = [];
/** The camera at `t`: the latest move begun, its end held until the next. */
const camAt = (t: number) => {
  const move = moves.findLast((m) => m.t <= t);
  return move ? mix(move.from, move.to, eased(move.ease, Math.min(1, (t - move.t) / move.dur))) : REST;
};
const settle = (s: number): Cam => ({ s, tx: ((1 - s) * VW) / 2, ty: ((1 - s) * VH) / 2 });
const events = [
  ...marks.flatMap((m) => (m ? [{ t: m.at, name: "mark", box: null }] : [])),
  ...cues.filter((c) => c.name === "zoom-in" || c.name === "zoom-out"),
].sort((a, b) => a.t - b.t);
for (const { t, name, box } of events) {
  if (name === "mark") moves.push({ t, dur: SETTLE.dur, ease: SETTLE.ease, from: settle(SETTLE.s), to: REST });
  else {
    const to = name === "zoom-in" && box ? { s: ZOOM.z, tx: ZOOM.at[0]! - ZOOM.z * (box.x + box.width / 2), ty: ZOOM.at[1]! - ZOOM.z * (box.y + box.height / 2) } : REST;
    moves.push({ t, dur: ZOOM.dur, ease: ZOOM.ease, from: camAt(t), to });
  }
}

/** The window rect the camera shows at `t`, kept inside the window. */
function crop(t: number) {
  const { s, tx, ty } = camAt(t);
  const [w, h] = [VW / s, VH / s];
  return { x: Math.min(VW - w, Math.max(0, -tx / s)), y: Math.min(VH - h, Math.max(0, -ty / s)), w, h };
}

// Per frame, the crop's corners in the recording (2 px a CSS px). `perspective` evaluates an expression per frame but has no
// time variable, so each corner is a lookup of its frame count `in` in a binary tree of the frames the camera moves on;
// every other frame is at rest.
const probe = spawnSync("ffprobe", ["-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries", "stream=nb_read_packets,width", "-of", "csv=p=0", input], { encoding: "utf8" });
const [srcW, frameCount] = probe.stdout.trim().split(",").map(Number);
if (!srcW || !frameCount) throw new Error(`ffprobe failed on ${input}: ${probe.stderr}`);
const k = srcW / VW;
const moving = Array.from({ length: frameCount }, (_, n) => ({ n, c: crop(n / FPS) })).filter(({ c }) => c.w < VW - 1e-6);
function lookup(at: (c: ReturnType<typeof crop>) => number, rest: number, lo = 0, hi = moving.length): string {
  if (hi - lo === 1) return `if(eq(in,${moving[lo]!.n}),${(at(moving[lo]!.c) * k).toFixed(2)},${rest})`;
  if (hi === lo) return String(rest);
  const mid = (lo + hi) >> 1;
  return `if(lt(in,${moving[mid]!.n}),${lookup(at, rest, lo, mid)},${lookup(at, rest, mid, hi)})`;
}
const corners = {
  x0: lookup((c) => c.x, 0),
  y0: lookup((c) => c.y, 0),
  x1: lookup((c) => c.x + c.w, srcW),
  y1: lookup((c) => c.y, 0),
  x2: lookup((c) => c.x, 0),
  y2: lookup((c) => c.y + c.h, VH * k),
  x3: lookup((c) => c.x + c.w, srcW),
  y3: lookup((c) => c.y + c.h, VH * k),
};
const graph = `perspective=${Object.entries(corners)
  .map(([key, e]) => `${key}='${e}'`)
  .join(":")}:interpolation=cubic:eval=frame,scale=${OUT_W}:${OUT_H}:flags=lanczos,format=yuv420p,split=3[h264][hevc][av1]`;
writeFileSync(`${stem}.graph.txt`, graph);

function ffmpeg(args: string[]) {
  if (spawnSync("ffmpeg", ["-v", "error", "-y", ...args], { stdio: "inherit" }).status !== 0) throw new Error(`ffmpeg failed: ${args.at(-1)}`);
}
try {
  ffmpeg([
    "-i", input, "-/filter_complex", `${stem}.graph.txt`,
    "-map", "[h264]", "-c:v", "libx264", "-preset", "slow", "-level", "5.2", "-crf", "22", "-maxrate", "4M", "-bufsize", "8M", "-g", "240", "-movflags", "+faststart", `${stem}.mp4`,
    "-map", "[hevc]", "-c:v", "libx265", "-preset", "medium", "-tag:v", "hvc1", "-crf", "26", "-x265-params", "log-level=error:keyint=240:vbv-maxrate=1600:vbv-bufsize=3200", "-movflags", "+faststart", `${stem}.hevc.mp4`,
    "-map", "[av1]", "-c:v", "libsvtav1", "-preset", "6", "-crf", "34", "-g", "240", "-svtav1-params", "fast-decode=1:mbr=1600", "-movflags", "+faststart", `${stem}.av1.mp4`,
  ]);
} finally {
  rmSync(`${stem}.graph.txt`);
}
copyFileSync(`${inStem}.json`, `${stem}.json`);
// Chapter 3's last frame: the encode cuts on the frame nearest the next chapter's mark (or the film's end), so the one before
// it; `-ss` takes the first frame at or after its time, so half a frame early.
const end = marks.slice(3).find((m) => m)?.at ?? frameCount / FPS;
ffmpeg(["-ss", ((Math.round(end * FPS) - 1.5) / FPS).toFixed(4), "-i", `${stem}.mp4`, "-frames:v", "1", "-q:v", "3", `${stem}.jpg`]);
