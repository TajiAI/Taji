// The heatmap's colour ramps: a 256-entry RGBA lookup the GPU samples, and where a size falls on it between the two cut-offs.
import type { Tokens } from "../index";

export type Ramp = "mono" | "thermal" | "slate";
export type Scale = "linear" | "sqrt" | "log";

// Positions 0–0.9 span the two cut-offs, 0.9–1 the sizes above the upper one.
const THERMAL: [at: number, rgb: number][] = [
  [0, 0x0a1128],
  [0.25, 0x10296b],
  [0.45, 0x1c52b8],
  [0.7, 0x1f93a8],
  [0.85, 0xf5701e],
  [0.9, 0xffc83c],
  [1, 0xfff1d6],
];

// A dark steel-blue floor, through mid blues and cyan to white, then yellow, orange and red at the hottest: thin size recedes, walls burn.
const SLATE: [at: number, rgb: number][] = [
  [0, 0x13293a],
  [0.2, 0x0f4260],
  [0.4, 0x0a5f8c],
  [0.55, 0x3fa3cf],
  [0.68, 0xd8f2dc],
  [0.78, 0xf0ea5a],
  [0.88, 0xf26a00],
  [1, 0xe8280a],
];
const STOPS = { thermal: THERMAL, slate: SLATE };

/** The alpha of the not-recorded hatch's lines, times `--ink-3`'s own. */
export const HATCH_ALPHA = 1;

const lerp = (a: number, b: number, t: number) => Math.round(a + (b - a) * t);

/** 256 RGBA entries, straight alpha: entry 0 is the floor at or under the lower cut-off, 230 the upper cut-off, 255 the view's largest size. */
export function lut(name: Ramp, tokens: Tokens): Uint8Array {
  const out = new Uint8Array(256 * 4);
  for (let i = 0; i < 256; i++) {
    const t = i / 255;
    let rgb: number;
    let alpha: number;
    if (name === "mono") {
      rgb = tokens.ink >>> 8;
      alpha = 0.06 + (0.92 - 0.06) * t;
    } else if (name === "thermal" || name === "slate") {
      const stops = STOPS[name];
      const k = stops.findIndex(([at]) => at >= t);
      const [[a, from], [b, to]] = [stops[Math.max(k - 1, 0)]!, stops[k]!];
      const f = b > a ? (t - a) / (b - a) : 1;
      rgb = 0;
      for (const shift of [16, 8, 0]) rgb |= lerp((from >>> shift) & 255, (to >>> shift) & 255, f) << shift;
      alpha = 1;
    } else throw new Error(`taji.heatmap has no ramp \`${name}\`: mono, thermal or slate`);
    out.set([(rgb >>> 16) & 255, (rgb >>> 8) & 255, rgb & 255, Math.round(alpha * 255)], i * 4);
  }
  return out;
}

/** A CSS `linear-gradient` of nine evenly spaced entries of `lut(name, tokens)`: the legend's key, from the table the pixels use. */
export function gradient(name: Ramp, tokens: Tokens): string {
  const table = lut(name, tokens);
  const stops = Array.from({ length: 9 }, (_, k) => {
    const i = Math.round((k * 255) / 8) * 4;
    return `#${[...table.slice(i, i + 4)].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
  });
  return `linear-gradient(to right, ${stops.join(", ")})`;
}

const SCALES: Record<Scale, (v: number) => number> = { linear: (v) => v, sqrt: Math.sqrt, log: Math.log1p };

/** The lookup entry a size `v` draws with on `scale`, given cut-offs `lo`, `hi` and the view's largest size `top`; -1 where `v` is not a positive size (NOT_RECORDED, OUT_OF_BOOK), where nothing is drawn. */
export function entry(v: number, lo: number, hi: number, top: number, scale: Scale): number {
  if (!(v > 0)) return -1;
  if (v <= lo) return 0;
  const f = SCALES[scale];
  if (v < hi) return Math.round((255 * 0.9 * (f(v) - f(lo))) / (f(hi) - f(lo)));
  if (top <= hi) return 230;
  return Math.min(255, Math.round(255 * (0.9 + (0.1 * (f(v) - f(hi))) / (f(top) - f(hi)))));
}
