// The stock `taji.columns` builder, for a `values` product in the `foot` slot: each row a column over `[ts, ts + span_ms)`,
// the `columns` style's sizes stacked bottom-up, `y` 0 to 1 up the strip, the tallest stack in view reaching 1.
import { defineLayer, type Tokens } from "../index";

type Values = { ts_utc: number; span_ms: number } & Record<string, number>;

// The stacked columns take these in turn, then `ink`. Never `muted`: it fails 4.5:1, so it carries no fact.
const INKS = ["up", "down"] as const satisfies readonly (keyof Tokens)[];

export const columns = defineLayer<Values>({
  build({ rows, view, tokens, style }) {
    const named = typeof style.columns === "string" ? style.columns.split(",").map((c) => c.trim()).filter(Boolean) : [];
    if (named.length === 0) return { note: "names no columns" };
    const span = rows.span_ms as Float64Array | undefined;
    if (!span) return { note: "needs span_ms" };
    const sizes = named.map((name) => rows[name] as Float64Array | undefined);
    const missing = named.find((_, k) => !sizes[k]);
    if (missing) throw new Error(`taji.columns column \`${missing}\` is not served`);
    const start = (rows.ts_ms as Float64Array | undefined) ?? Float64Array.from(rows.ts_utc, (t) => t * 1000);
    const n = rows.length;
    const height = (i: number) => sizes.reduce((sum, col) => sum + (col![i]! > 0 ? col![i]! : 0), 0);
    let peak = 0;
    for (let i = 0; i < n; i++) if (span[i]! > 0 && start[i]! + span[i]! > view.x0 && start[i]! < view.x1) peak = Math.max(peak, height(i));
    if (peak === 0) return {};
    const x0: number[] = [], x1: number[] = [], y0: number[] = [], y1: number[] = [], rgba: number[] = [], row: number[] = [];
    for (let i = 0; i < n; i++) {
      if (!(span[i]! > 0)) continue;
      let top = 0;
      sizes.forEach((col, k) => {
        const v = col![i]!;
        if (!(v > 0)) return;
        x0.push(start[i]!);
        x1.push(start[i]! + span[i]!);
        y0.push(top);
        y1.push((top += v / peak));
        rgba.push(tokens[INKS[k] ?? "ink"]);
        row.push(i);
      });
    }
    return { rects: { x0: Float64Array.from(x0), x1: Float64Array.from(x1), y0: Float64Array.from(y0), y1: Float64Array.from(y1), rgba: Uint32Array.from(rgba), row: Uint32Array.from(row) } };
  },
});
