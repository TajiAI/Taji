// A gif's frames laid out to review a reel (`clip.ts`) before it lands. To a `.png`: every `step`th frame on one sheet,
// three across at half size, each marked with its index and start time; a beat that did nothing (a press that missed, a
// drop refused) shows as two that match. To a directory: every beat, a frame held at least `step` ms, as a full-size png
// with an `index.html` that steps through them by arrow key, each captioned with its time and hold.
//
//   bun run mock/app/clipSheet.ts <in.gif> <out.png> [step]      step: every 10th frame
//   bun run mock/app/clipSheet.ts <in.gif> <out dir> [ms]         ms: beats held 300 ms or more
//                                                                  both need uv on PATH (`uv run --with pillow`)
const SHEET = String.raw`
import html, os, sys
from PIL import Image, ImageDraw, ImageSequence
src, out, step = sys.argv[1], sys.argv[2], int(sys.argv[3])
frames, at, held, t = [], [], [], 0
for frame in ImageSequence.Iterator(Image.open(src)):
    frames.append(frame.convert("RGB"))
    at.append(t)
    held.append(frame.info.get("duration", 0))
    t += held[-1]
if out.endswith(".png"):
    picks = list(range(0, len(frames), step))
    w, h = frames[0].width // 2, frames[0].height // 2
    sheet = Image.new("RGB", (w * 3, h * ((len(picks) + 2) // 3)))
    for k, i in enumerate(picks):
        one = frames[i].resize((w, h))
        ImageDraw.Draw(one).text((6, 6), f"#{i} {at[i]} ms", fill="yellow")
        sheet.paste(one, ((k % 3) * w, (k // 3) * h))
    sheet.save(out)
    print(f"{out}: {len(picks)} of {len(frames)} frames, {t} ms")
else:
    os.makedirs(out, exist_ok=True)
    beats = [i for i in range(len(frames)) if held[i] >= step]
    for n, i in enumerate(beats, 1):
        frames[i].save(f"{out}/{n:02d}.png")
    figures = "".join(f'<figure id="b{n}"><img src="{n:02d}.png" alt="beat {n}"><figcaption>{n} of {len(beats)} · {at[i] / 1000:.1f} s · held {held[i]} ms</figcaption></figure>' for n, i in enumerate(beats, 1))
    page = f"""<!doctype html><meta charset="utf-8"><title>{html.escape(os.path.basename(src))}: {len(beats)} beats</title>
<style>body{{margin:0;background:#000;color:#ccc;font:14px system-ui}}figure{{display:none;margin:0;height:100vh;place-items:center;align-content:center}}
figure:target,figure:first-of-type:not(:has(~ figure:target)){{display:grid}}img{{max-width:100vw;max-height:calc(100vh - 2em)}}</style>
{figures}<script>
const n = {len(beats)}, at = () => Number(location.hash.slice(2)) || 1;
addEventListener("keydown", (e) => {{ const d = {{ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1}}[e.key]; if (d) location.hash = "b" + Math.min(n, Math.max(1, at() + d)); }});
</script>"""
    open(f"{out}/index.html", "w").write(page)
    print(f"{out}/index.html: {len(beats)} beats of {len(frames)} frames, {t} ms")
`;

const [src, out, step] = process.argv.slice(2);
if (!src || !out) throw new Error("usage: clipSheet.ts <in.gif> <out.png> [step] | <in.gif> <out dir> [ms]");
const fallback = out.endsWith(".png") ? "10" : "300";
process.exit(Bun.spawnSync(["uv", "run", "--with", "pillow", "python", "-I", "-c", SHEET, src, out, step ?? fallback], { stdout: "inherit", stderr: "inherit" }).exitCode);
