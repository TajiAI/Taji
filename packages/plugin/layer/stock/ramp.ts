// The heatmap's colour ramps: a 256-entry RGBA lookup the GPU samples, and where a size falls on it between the two cut-offs.
import type { Tokens } from "../index";

export type Ramp = "mono" | "thermal";
export type Scale = "linear" | "sqrt" | "log";

// Cut-offs at the view's 30th and 98th percentiles put most resting sizes low on a log scale, so the hues turn early.
const THERMAL: [at: number, rgb: number][] = [
  [0, 0x1a2f6b],
  [0.15, 0x2350b0],
  [0.35, 0x1e7f96],
  [0.6, 0xa86c18],
  [1, 0xe03c1e],
];

const lerp = (a: number, b: number, t: number) => Math.round(a + (b - a) * t);

/** 256 RGBA entries, straight alpha: entry 0 is the colour just over the lower cut-off, entry 255 the upper's. */
export function lut(name: Ramp, tokens: Tokens): Uint8Array {
  const out = new Uint8Array(256 * 4);
  for (let i = 0; i < 256; i++) {
    const t = i / 255;
    let rgb: number;
    let alpha: number;
    if (name === "mono") {
      rgb = tokens.ink >>> 8;
      alpha = 0.06 + (0.92 - 0.06) * t;
    } else if (name === "thermal") {
      const k = THERMAL.findIndex(([at]) => at >= t);
      const [[a, from], [b, to]] = [THERMAL[Math.max(k - 1, 0)]!, THERMAL[k]!];
      const f = b > a ? (t - a) / (b - a) : 1;
      rgb = 0;
      for (const shift of [16, 8, 0]) rgb |= lerp((from >>> shift) & 255, (to >>> shift) & 255, f) << shift;
      alpha = 1;
    } else throw new Error(`taji.heatmap has no ramp \`${name}\`: mono or thermal`);
    out.set([(rgb >>> 16) & 255, (rgb >>> 8) & 255, rgb & 255, Math.round(alpha * 255)], i * 4);
  }
  return out;
}

const SCALES: Record<Scale, (v: number) => number> = { linear: (v) => v, sqrt: Math.sqrt, log: Math.log1p };

/** The lookup entry a size `v` draws with between cut-offs `lo` and `hi` on `scale`; -1 at or under `lo` (and for NOT_RECORDED and OUT_OF_BOOK), where nothing is drawn. */
export function entry(v: number, lo: number, hi: number, scale: Scale): number {
  if (!(v > lo)) return -1;
  if (v >= hi) return 255;
  const f = SCALES[scale];
  return Math.round((255 * (f(v) - f(lo))) / (f(hi) - f(lo)));
}
