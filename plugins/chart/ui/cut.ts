// A raster layer's colour cut-offs: percentiles of the positive texels in view.
import type { Shapes } from "@taji/plugin/layer";
import { bucketOf, type Lod, type View } from "./layers";

const MAX_SAMPLES = 65_536;
const MIN_SAMPLES = 16;

/** The texel indices `[i0, i1]` of `n` spanning `a0..a1` that `b0..b1` covers, null where none. */
function covered(a0: number, a1: number, n: number, b0: number, b1: number): [number, number] | null {
  const per = (a1 - a0) / n;
  const [i0, i1] = [Math.max(0, Math.floor((b0 - a0) / per)), Math.min(n - 1, Math.ceil((b1 - a0) / per) - 1)];
  return i0 <= i1 ? [i0, i1] : null;
}

/** The `lowPct` and `highPct` percentiles of `raster`'s positive texels inside `visible`, at most 65,536 sampled on an even stride; under 16 samples, 0 and the largest. */
export function cutoffs(raster: NonNullable<Shapes["raster"]>, visible: View, lowPct = 30, highPct = 98): { lo: number; hi: number } {
  const cols = covered(raster.x0, raster.x1, raster.w, visible.x0, visible.x1);
  const rows = covered(raster.y0, raster.y1, raster.h, visible.y0, visible.y1);
  if (!cols || !rows) return { lo: 0, hi: 0 };
  const cw = cols[1] - cols[0] + 1;
  const total = cw * (rows[1] - rows[0] + 1);
  const stride = Math.ceil(total / MAX_SAMPLES);
  const samples: number[] = [];
  for (let k = 0; k < total; k += stride) {
    const v = raster.value[(rows[0] + Math.floor(k / cw)) * raster.w + cols[0] + (k % cw)]!;
    if (v > 0) samples.push(v);
  }
  if (samples.length < MIN_SAMPLES) return { lo: 0, hi: samples.reduce((most, v) => Math.max(most, v), 0) };
  samples.sort((a, b) => a - b);
  const at = (pct: number) => samples[Math.min(samples.length - 1, Math.floor((pct / 100) * samples.length))]!;
  return { lo: at(lowPct), hi: at(highPct) };
}

/** Whether a cut taken at `last` is due again: the visible view moved 20% of its width or height, the LOD bucket changed, or 10 s of appends. */
export function recut(last: { view: View; lod: Lod; at: number }, visible: View, lod: Lod, now: number, appended: boolean): boolean {
  const [w, h] = [last.view.x1 - last.view.x0, last.view.y1 - last.view.y0];
  const moved =
    Math.abs(visible.x0 - last.view.x0) >= 0.2 * w || Math.abs(visible.x1 - last.view.x1) >= 0.2 * w || Math.abs(visible.y0 - last.view.y0) >= 0.2 * h || Math.abs(visible.y1 - last.view.y1) >= 0.2 * h;
  return moved || bucketOf(last.lod) !== bucketOf(lod) || (appended && now - last.at >= 10_000);
}
