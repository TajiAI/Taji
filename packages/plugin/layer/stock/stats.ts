// The stock `taji.stats` builder, for a `values` or `cells` product in the `foot` slot: one text row per scalar column its `columns` style names, top row first,
// each row's figure a box over `[ts, ts + span_ms)`, every row's cell filled by its size (a `signed` column `up` or `down` by sign, any other `muted`), the rows named by `footRows` and in the note (a row past `names`, by its column).
// Its layer row always says `bars`: its read folds onto the chart's bars, so each figure sits under its bar.
import { defineLayer, type Builder } from "../index";

type Stats = { ts_utc: number; span_ms: number } & Record<string, number>;

const WHOLE = [0.04, 0.96] as const; // the footprint's outer cell edges

const withAlpha = (rgba: number, opacity: number) => ((rgba & 0xffffff00) | Math.round(opacity * 255)) >>> 0;
const list = (word: unknown) => (typeof word === "string" ? word.split(",").map((c) => c.trim()).filter(Boolean) : []);

const footRows: NonNullable<Builder["footRows"]> = (style) => {
  const given = list(style.names);
  return list(style.columns).map((column, k) => given[k] ?? column);
};

const layer = defineLayer<Stats>({
  build({ rows, view, tokens, style }) {
    const named = list(style.columns);
    if (named.length === 0) return { note: "names no columns" };
    const span = rows.span_ms as Float64Array | undefined;
    if (!span) return { note: "needs span_ms" };
    const missing = named.find((name) => !(rows[name] instanceof Float64Array));
    if (missing) throw new Error(`taji.stats column \`${missing}\` is not served`);
    const given = list(style.names);
    if (given.length > named.length) throw new Error(`taji.stats names ${given.length} rows for ${named.length} columns`);
    const names = footRows(style);
    const signed = new Set(list(style.signed));
    const start = (rows.ts_ms as Float64Array | undefined) ?? Float64Array.from(rows.ts_utc, (t) => t * 1000);
    const K = named.length;
    const band = (k: number) => [1 - (k + 1) / K, 1 - k / K] as const;

    const shown: number[] = [];
    for (let i = 0; i < rows.length; i++) if (span[i]! > 0 && start[i]! + span[i]! > view.x0 && start[i]! < view.x1) shown.push(i);
    if (shown.length === 0) return {};
    const x0 = Float64Array.from(shown, (i) => start[i]!);
    const x1 = Float64Array.from(shown, (i) => start[i]! + span[i]!);
    const row = Uint32Array.from(shown);
    const fill = { x0: [] as number[], x1: [] as number[], y0: [] as number[], y1: [] as number[], rgba: [] as number[], row: [] as number[] };
    named.forEach((name, k) => {
      const [y0, y1] = band(k);
      const v = rows[name] as Float64Array;
      let max = 0;
      for (const i of shown) if (Number.isFinite(v[i]!)) max = Math.max(max, Math.abs(v[i]!));
      shown.forEach((i, j) => {
        if (!(v[i]! !== 0 && Number.isFinite(v[i]!))) return;
        const base = signed.has(name) ? (v[i]! > 0 ? tokens.up : tokens.down) : tokens.muted;
        const gap = x1[j]! - x0[j]!;
        fill.x0.push(x0[j]! + WHOLE[0] * gap), fill.x1.push(x0[j]! + WHOLE[1] * gap), fill.y0.push(y0), fill.y1.push(y1);
        fill.rgba.push(withAlpha(base, 0.15 + (0.3 * Math.abs(v[i]!)) / max)), fill.row.push(i);
      });
    });
    const figures = named.map((column, k) => {
      const [y0, y1] = band(k);
      return { x: x0, x1, y: new Float64Array(shown.length).fill(y0), y1: new Float64Array(shown.length).fill(y1), row, column };
    });
    return {
      rects: { x0: Float64Array.from(fill.x0), x1: Float64Array.from(fill.x1), y0: Float64Array.from(fill.y0), y1: Float64Array.from(fill.y1), rgba: Uint32Array.from(fill.rgba), row: Uint32Array.from(fill.row) },
      labels: figures,
      note: names.join(" · "),
    };
  },
});

export const stats = { ...layer, footRows };
