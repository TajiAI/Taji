// `outsider.heavy`, a custom builder under a costly shader (`heavy.wgsl`) for `frame_gate.sh`'s `shader budget` row and `outsider_gate.sh`'s `check` budget row:
// eight opaque rects over the whole view on the newest row, so every plot pixel runs the shader eight times.
import { defineLayer } from "@taji/plugin/layer";

/** Its renderer colour, 0xRRGGBBAA: `ui/walk/frame/heavy.ts` looks for it once the shader is off. */
const HEAVY = 0x2f6fd8ff;
const RECTS = 8;

export default defineLayer({
  build({ rows, view }) {
    if (rows.length === 0) return {};
    const full = (v: number) => new Float64Array(RECTS).fill(v);
    return { rects: { x0: full(view.x0), x1: full(view.x1), y0: full(view.y0), y1: full(view.y1), rgba: new Uint32Array(RECTS).fill(HEAVY), row: new Uint32Array(RECTS).fill(rows.length - 1) } };
  },
});
