// The stock `taji.marks` builder, for a `values` or `marks` product: the layer row's `marks`, each binding positions to served columns, one instance a row. Reads `tokens`, never `style`.
import type { Mark, Shapes } from "../contract";
import { defineLayer } from "../index";

const FILL = 0x1f; // `taji.levels`' fill: boxes over one another deepen
const DASH: [number, number] = [6, 4];
const LABEL_W_PX = 64;
const CHAR_PX = 7; // a 12 px glyph's width at most
const LABEL_H_PX = 14;
const withAlpha = (rgba: number, a: number) => ((rgba & 0xffffff00) | a) >>> 0;

export const marks = defineLayer<Record<string, number>>({
  build({ rows, view, lod, tokens, marks }) {
    if (!marks?.length) return {};
    const served = rows as unknown as Record<string, unknown>;
    const n = rows.length;
    // A column the manifest names but the rows lack reads as all null.
    const nulls = new Float64Array(n).fill(NaN);
    const num = (c: string | undefined) => (c !== undefined && served[c] instanceof Float64Array ? (served[c] as Float64Array) : nulls);
    const t = served.ts_ms instanceof Float64Array ? (served.ts_ms as Float64Array) : Float64Array.from(num("ts_utc"), (s) => s * 1000);
    const ms = (c: string | undefined) => (c === undefined ? undefined : Float64Array.from(num(c), (s) => s * 1000));
    const colour = (m: Mark, i: number) => {
      if (m.tone) return tokens[m.tone];
      if (m.side === undefined) return tokens.accent;
      const s = num(m.side)[i]!;
      return s > 0 ? tokens.up : s < 0 ? tokens.down : tokens.muted;
    };

    const rects = { x0: [] as number[], x1: [] as number[], y0: [] as number[], y1: [] as number[], rgba: [] as number[], row: [] as number[] };
    const circles = { x: [] as number[], y: [] as number[], rPx: [] as number[], rgba: [] as number[], row: [] as number[] };
    const segments: NonNullable<Shapes["segments"]> = [];
    const labels: NonNullable<Shapes["labels"]> = [];
    const pending: { m: Mark; row: number[]; at: (i: number) => number; y: Float64Array; w: number; h: number }[] = [];

    for (const m of marks) {
      const [y, y2] = [num(m.y), m.y2 === undefined ? undefined : num(m.y2)];
      const [x, x2] = [ms(m.x), ms(m.x2)];
      const at = (i: number) => (x ? x[i]! : t[i]!);
      const end = (i: number) => (x2 && !Number.isNaN(x2[i]!) ? x2[i]! : view.x1);
      const drop = (i: number) => Number.isNaN(y[i]!) || (x !== undefined && Number.isNaN(x[i]!));
      switch (m.mark) {
        case "rect":
        case "band":
          for (let i = 0; i < n; i++) {
            if (drop(i) || Number.isNaN(y2![i]!)) continue;
            rects.x0.push(m.mark === "band" ? t[i]! : at(i));
            rects.x1.push(m.mark === "band" ? (i + 1 < n ? t[i + 1]! : view.x1) : end(i));
            rects.y0.push(y[i]!);
            rects.y1.push(y2![i]!);
            rects.rgba.push(withAlpha(colour(m, i), FILL));
            rects.row.push(i);
          }
          break;
        case "segment": {
          const g = { x0: [] as number[], x1: [] as number[], y0: [] as number[], y1: [] as number[], rgba: [] as number[], row: [] as number[] };
          for (let i = 0; i < n; i++) {
            if (drop(i) || (y2 && (Number.isNaN(y2[i]!) || Number.isNaN(x2![i]!)))) continue;
            g.x0.push(at(i));
            g.x1.push(end(i));
            g.y0.push(y[i]!);
            g.y1.push(y2 ? y2[i]! : y[i]!);
            g.rgba.push(colour(m, i));
            g.row.push(i);
          }
          if (g.row.length > 0)
            segments.push({
              x0: Float64Array.from(g.x0),
              x1: Float64Array.from(g.x1),
              y0: Float64Array.from(g.y0),
              y1: Float64Array.from(g.y1),
              rgba: Uint32Array.from(g.rgba),
              row: Uint32Array.from(g.row),
              widthPx: m.width ?? 1,
              ...(m.dash && { dash: DASH }),
            });
          break;
        }
        case "circle":
          for (let i = 0; i < n; i++) {
            if (drop(i)) continue;
            circles.x.push(at(i));
            circles.y.push(y[i]!);
            circles.rPx.push(m.r ?? 4);
            circles.rgba.push(colour(m, i));
            circles.row.push(i);
          }
          break;
        case "label": {
          const text = m.text === undefined ? undefined : served[m.text];
          const strings = Array.isArray(text) ? (text as string[]) : undefined;
          const numbers = text instanceof Float64Array ? text : undefined;
          if (!strings && !numbers) break;
          const row: number[] = [];
          for (let i = 0; i < n; i++) if (!drop(i) && (strings ? strings[i] !== "" : !Number.isNaN(numbers![i]!))) row.push(i);
          if (row.length === 0) break;
          const w = Math.max(LABEL_W_PX, strings ? CHAR_PX * Math.max(...row.map((i) => strings[i]!.length)) : 0) * lod.msPerPx;
          const h = LABEL_H_PX * lod.pricePerPx;
          pending.push({ m, row, at, y, w, h });
          break;
        }
      }
    }

    // Newest first, a label stays only where its box overlaps no kept one, across every label mark: a dropped label returns on zoom.
    const order = pending.flatMap((p, k) => p.row.map((i) => ({ k, i, x: p.at(i) }))).sort((a, b) => b.x - a.x || b.i - a.i || a.k - b.k);
    const kept: { k: number; i: number; x: number }[] = [];
    for (const c of order) {
      const [x1, y0, y1] = [c.x + pending[c.k]!.w, pending[c.k]!.y[c.i]!, pending[c.k]!.y[c.i]! + pending[c.k]!.h];
      if (!kept.some((o) => c.x < o.x + pending[o.k]!.w && o.x < x1 && y0 < pending[o.k]!.y[o.i]! + pending[o.k]!.h && pending[o.k]!.y[o.i]! < y1)) kept.push(c);
    }
    pending.forEach(({ m, at, y, w, h }, k) => {
      const row = kept.filter((c) => c.k === k).map((c) => c.i).sort((a, b) => a - b);
      if (row.length === 0) return;
      labels.push({
        x: Float64Array.from(row, at),
        y: Float64Array.from(row, (i) => y[i]!),
        x1: Float64Array.from(row, (i) => at(i) + w),
        y1: Float64Array.from(row, (i) => y[i]! + h),
        row: Uint32Array.from(row),
        column: m.text!,
        align: "start",
      });
    });

    return {
      ...(rects.row.length > 0 && {
        rects: { x0: Float64Array.from(rects.x0), x1: Float64Array.from(rects.x1), y0: Float64Array.from(rects.y0), y1: Float64Array.from(rects.y1), rgba: Uint32Array.from(rects.rgba), row: Uint32Array.from(rects.row) },
      }),
      ...(circles.row.length > 0 && {
        circles: { x: Float64Array.from(circles.x), y: Float64Array.from(circles.y), rPx: Float32Array.from(circles.rPx), rgba: Uint32Array.from(circles.rgba), row: Uint32Array.from(circles.row) },
      }),
      ...(segments.length > 0 && { segments }),
      ...(labels.length > 0 && { labels }),
    };
  },
});
