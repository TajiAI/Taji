export type PlotTokens = { up: number; down: number; ink: number; muted: number; surface1: number; surface2: number }; // 0xRRGGBBAA

// Opaque, so a tile's colour never depends on what lies under it and `--ink` keeps 4.5:1 on all eight (treemap.test.ts).
const UP = [0.18, 0.31, 0.44] as const;
const DOWN = [0.24, 0.42, 0.6] as const;
const NEUTRAL = 0.45;

const mix = (over: number, under: number, t: number) => {
  let out = 0xff;
  for (const shift of [8, 16, 24]) {
    const [a, b] = [(over >>> shift) & 0xff, (under >>> shift) & 0xff];
    out |= Math.round(b + (a - b) * t) << shift;
  }
  return out >>> 0;
};

/** The tile colour for a change `v`: step sign(v) * min(3, round(|v| / step)), so 0.5 is step 1 and 2.5 is step 3 on either side of 0; `NaN` (no quote) is `surface2`, not step 0. */
export function stepped(v: number, step: number, tokens: PlotTokens): number {
  if (Number.isNaN(v)) return tokens.surface2;
  const n = Math.min(3, Math.round(Math.abs(v) / step));
  if (n === 0) return mix(tokens.muted, tokens.surface1, NEUTRAL);
  return v > 0 ? mix(tokens.up, tokens.surface1, UP[n - 1]!) : mix(tokens.down, tokens.surface1, DOWN[n - 1]!);
}
