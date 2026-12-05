// The stock `taji.levels` builder, for a `values` product.
import { defineLayer, type Shapes, type Tokens } from "../index";

type Values = { ts_utc: number } & Record<string, number>;

// The emphasised level is `accent`; the others take these in turn, then `ink`. Never `muted`: it fails 4.5:1, so it carries no fact.
const OTHERS = ["up", "down"] as const satisfies readonly (keyof Tokens)[];
const DASH: [number, number] = [6, 4];

export const levels = defineLayer<Values>({
  build({ rows, units, view, tokens, style }) {
    const named = typeof style.columns === "string" ? style.columns.split(",").map((c) => c.trim()).filter(Boolean) : [];
    const names = Object.keys(units).filter((c) => units[c] === "price" && rows[c] !== undefined && (named.length === 0 || named.includes(c)));
    const emphasis = typeof style.emphasis === "string" ? style.emphasis : names[0];
    const ts = rows.ts_utc;
    const n = rows.length;
    const segments: NonNullable<Shapes["segments"]> = [];
    const labels: NonNullable<Shapes["labels"]> = [];

    // The emphasised column last, so it draws over the others.
    let others = 0;
    const sets = names.map((name) => {
      const col = rows[name] as Float64Array;
      const solid = name === emphasis;
      const rgba = solid ? tokens.accent : tokens[OTHERS[others++] ?? "ink"];
      const at: number[] = [];
      for (let i = 0; i < n; i++) if (!Number.isNaN(col[i]!)) at.push(i);
      if (n > 0 && !Number.isNaN(col[n - 1]!)) labels.push({ x: Float64Array.of(view.x1), y: Float64Array.of(col[n - 1]!), row: Uint32Array.of(n - 1), column: name });
      return {
        x0: Float64Array.from(at, (i) => ts[i]! * 1000),
        y0: Float64Array.from(at, (i) => col[i]!),
        x1: Float64Array.from(at, (i) => (i + 1 < n ? ts[i + 1]! * 1000 : view.x1)),
        y1: Float64Array.from(at, (i) => col[i]!),
        rgba: new Uint32Array(at.length).fill(rgba),
        row: Uint32Array.from(at),
        widthPx: solid ? (2 as const) : (1 as const),
        ...(solid ? {} : { dash: DASH }),
      };
    });
    segments.push(...sets.filter((s) => s.widthPx === 1), ...sets.filter((s) => s.widthPx === 2));
    return { segments, labels };
  },
});
