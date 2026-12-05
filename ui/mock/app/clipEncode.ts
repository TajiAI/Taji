/**
 * Pillow's encode of a clip's `shots.json` (`clip.ts`) at 896×560, a phone's laid over its desktop's (argv 3 its border colour):
 * 255 colours, index 255 the transparent pixel, no dithering. A frame keeps the palette before it unless that prints it
 * more than `DRIFT` (mean over its pixels, summed over the channels) off its own colours, when it takes a palette of its
 * own: one palette across a clip greyed the candles and turned white text tan, and a fresh palette every frame repaints
 * still pixels its rounding moved, doubling the file. A pixel whose true colour is within `LOSS` (summed over the
 * channels, a few shades) of what the viewer already sees is left transparent, so a new palette repaints only what moved;
 * a frame that moves more than `CUT` of its pixels (a cut, the phone's dim) repaints every pixel whose print differs, as a
 * dark page's dim text sits within any larger bound of the page before it and would show through. A frame with none
 * changed folds into the one before.
 */
const ENCODE = String.raw`
import json, sys
from PIL import Image, ImageChops, ImageColor, ImageDraw, ImageStat
src, out, line = sys.argv[1], sys.argv[2], ImageColor.getrgb(sys.argv[3])
size = (896, 560)
tall, corner = 502, 22
colours, clear = 255, 255
LOSS, CUT, DRIFT = 12, 0.15, 1.5
shots = json.load(open(f"{src}/shots.json"))
def load(shot):
    im = Image.open(f"{src}/{shot['file']}").convert("RGB").resize(size, Image.Resampling.LANCZOS)
    if "phone" not in shot:
        return im
    # The phone over the desktop dimmed to 45%: right of centre, rounded, the window's border colour; risen by lift.
    im = Image.blend(Image.new("RGB", size), im, 0.45)
    phone = Image.open(f"{src}/{shot['phone']}").convert("RGB")
    wide = round(tall * phone.width / phone.height)
    phone = phone.resize((wide, tall), Image.Resampling.LANCZOS)
    ImageDraw.Draw(phone).rounded_rectangle((0, 0, wide - 1, tall - 1), corner, outline=line, width=2)
    mask = Image.new("L", phone.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, wide - 1, tall - 1), corner, fill=255)
    top = (size[1] - tall) // 2
    im.paste(phone, (round(size[0] * 0.62 - wide / 2), top + round((1 - shot["lift"]) * (size[1] - top))), mask)
    return im
def total(a, b):
    r, g, b = ImageChops.difference(a, b).split()
    return ImageChops.add(ImageChops.add(r, g), b)
def drift(true, printed):
    return sum(ImageStat.Stat(ImageChops.difference(true, printed)).mean)
frames, times, shown, palette = [], [], None, None
for shot in shots:
    true = load(shot)
    now = true.quantize(palette=palette, dither=Image.Dither.NONE) if palette else None
    if now is None or drift(true, now.convert("RGB")) > DRIFT:
        now = true.quantize(colours, method=Image.Quantize.MEDIANCUT, kmeans=3, dither=Image.Dither.NONE)
        palette_colours = now.getpalette()[:3 * colours]
        palette_colours += [0] * (3 * colours - len(palette_colours))
        palette = Image.new("P", (1, 1))
        palette.putpalette(palette_colours)
    rgb = now.convert("RGB")
    frame = now
    if shown is not None:
        differs = total(rgb, shown).point(lambda v: 255 if v else 0)
        changed = ImageChops.multiply(total(true, shown).point(lambda v: 255 if v > LOSS else 0), differs)
        if changed.histogram()[255] > CUT * size[0] * size[1]:
            changed = differs
        if changed.getbbox() is None:
            times[-1] += shot["ms"]
            continue
        frame = Image.new("P", size, clear)
        frame.paste(now, mask=changed)
        rgb = Image.composite(rgb, shown, changed)
    frame.putpalette(palette_colours + [0, 0, 0])
    frames.append(frame)
    times.append(shot["ms"])
    shown = rgb
frames[0].save(out, save_all=True, append_images=frames[1:], duration=times, loop=0, disposal=1, transparency=clear, optimize=False)
`;

/** Encodes the frames `shots.json` in `dir` lists into the gif `out`; the exit code (0: written). */
export const encode = (dir: string, out: string, border: string) =>
  Bun.spawnSync(["uv", "run", "--with", "pillow", "python", "-I", "-c", ENCODE, dir, out, border], { stdout: "inherit", stderr: "inherit" }).exitCode;
