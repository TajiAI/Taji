// A raster layer's colour cut-offs: percentiles of the sizes and empty cells in view.
import type { Shapes } from "@taji/plugin/layer";
import { bucketOf, type Lod, type Style, type View } from "./layers";

const MAX_SAMPLES = 65_536;
/** At most this many distinct sizes are too few for a percentile: no clip. */
const MAX_UNCLIPPED = 5;

/** The texel indices `[i0, i1]` of `n` spanning `a0..a1` that `b0..b1` covers, null where none. */
function covered(a0: number, a1: number, n: number, b0: number, b1: number): [number, number] | null {
  const per = (a1 - a0) / n;
  const [i0, i1] = [Math.max(0, Math.floor((b0 - a0) / per)), Math.min(n - 1, Math.ceil((b1 - a0) / per) - 1)];
  return i0 <= i1 ? [i0, i1] : null;
}

/** The cut-offs of `raster` inside `visible`, at most 65,536 texels sampled on an even stride, and the largest size (`top`). A texel above 0 is a size, 0 an empty cell in the book; not recorded and out of the book are no sample. `lo` is the `lowPct` percentile over sizes and empty cells together, `hi` the `highPct` percentile over sizes alone; at 5 or fewer distinct sizes, 0 and the largest. */
export function cutoffs(raster: NonNullable<Shapes["raster"]>, visible: View, lowPct = 15, highPct = 96): { lo: number; hi: number; top: number } {
  const cols = covered(raster.x0, raster.x1, raster.w, visible.x0, visible.x1);
  const rows = covered(raster.y0, raster.y1, raster.h, visible.y0, visible.y1);
  if (!cols || !rows) return { lo: 0, hi: 0, top: 0 };
  const cw = cols[1] - cols[0] + 1;
  const total = cw * (rows[1] - rows[0] + 1);
  const stride = Math.ceil(total / MAX_SAMPLES);
  const sizes: number[] = [];
  let empty = 0;
  for (let k = 0; k < total; k += stride) {
    const v = raster.value[(rows[0] + Math.floor(k / cw)) * raster.w + cols[0] + (k % cw)]!;
    if (v > 0) sizes.push(v);
    else if (v === 0) empty++;
  }
  sizes.sort((a, b) => a - b);
  const top = sizes.length ? sizes[sizes.length - 1]! : 0;
  let distinct = 0;
  for (let i = 0; i < sizes.length && distinct <= MAX_UNCLIPPED; i++) if (i === 0 || sizes[i] !== sizes[i - 1]) distinct++;
  if (distinct <= MAX_UNCLIPPED) return { lo: 0, hi: top, top };
  const k = Math.floor((lowPct / 100) * (sizes.length + empty));
  const lo = k < empty ? 0 : sizes[Math.min(sizes.length - 1, k - empty)]!;
  return { lo, hi: sizes[Math.min(sizes.length - 1, Math.floor((highPct / 100) * sizes.length))]!, top };
}

/** Whether a cut taken at `last` is due again: the visible view moved 20% of its width or height, the LOD bucket changed, or 10 s of appends. */
export function recut(last: { view: View; lod: Lod; at: number }, visible: View, lod: Lod, now: number, appended: boolean): boolean {
  const [w, h] = [last.view.x1 - last.view.x0, last.view.y1 - last.view.y0];
  const moved =
    Math.abs(visible.x0 - last.view.x0) >= 0.2 * w || Math.abs(visible.x1 - last.view.x1) >= 0.2 * w || Math.abs(visible.y0 - last.view.y0) >= 0.2 * h || Math.abs(visible.y1 - last.view.y1) >= 0.2 * h;
  return moved || bucketOf(last.lod) !== bucketOf(lod) || (appended && now - last.at >= 10_000);
}

/** `style` with `word`'s value moved by `-2 * dir` inside its `min`..`max`; null at the bound or with no `word`. */
export function stepped(style: Style, word: { name: string; default: unknown; min?: number; max?: number } | undefined, dir: 1 | -1): Style | null {
  const was = word && (style[word.name] ?? word.default);
  if (!word || typeof was !== "number") return null;
  const next = Math.min(Math.max(was - 2 * dir, word.min ?? -Infinity), word.max ?? Infinity);
  return next === was ? null : { ...style, [word.name]: next };
}
