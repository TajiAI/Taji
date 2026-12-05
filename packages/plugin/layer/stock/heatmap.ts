// The stock `taji.heatmap` builder, for a `cells` product: one raster column a row, one texel row a price step (or `n` steps past 1,000).
// Colour is the host's: the ramp (`ramp.ts`) and its cut-offs map the raster's sizes on the GPU.
import { asOfIn } from "@taji/kit/state/time";
import { defineLayer, NO_ROW, NOT_RECORDED, OUT_OF_BOOK, type Builder, type Columns, type Input, type Shapes } from "../index";

type Cells = { ts_utc: number; ts_ms?: number; span_ms: number; step: number; price: readonly number[]; value: readonly number[]; levels?: number; venues?: string };
type Raster = NonNullable<Shapes["raster"]>;
/** The raster's grid: column `c` starts at `x0 + c * span`; texel row `r` holds price steps `k0 + r * n` .. `+ n - 1`, a price's step `round(price / step)`. */
type Grid = { x0: number; span: number; step: number; k0: number; n: number };

const MAX_COLUMNS = 4_000;
const MAX_STEPS = 1_000;

const instant = (rows: Columns<Cells>, i: number) => {
  const ms = rows.ts_ms?.[i];
  return ms !== undefined && !Number.isNaN(ms) ? ms : rows.ts_utc[i]! * 1000;
};
const column = (g: Grid, rows: Columns<Cells>, i: number) => Math.floor((instant(rows, i) - g.x0) / g.span);

/** The legend's scope note: the newest `venues` and `levels` the rows state, and the earliest instant held. */
function note(rows: Columns<Cells>, zone: string): string | undefined {
  if (rows.length === 0) return undefined;
  const venues = rows.venues?.findLast((v) => v !== "");
  const levels = rows.levels?.findLast((n) => !Number.isNaN(n));
  return [venues, levels === undefined ? undefined : `${levels} levels`, `since ${asOfIn(zone)(instant(rows, 0) / 1000)}`].filter(Boolean).join(" · ");
}

/** The price extent of rows `[a, b)` inside the view, or null where none lies in it. */
function extent(rows: Columns<Cells>, a: number, b: number, view: Input<Cells>["view"]): [number, number] | null {
  let [lo, hi] = [Infinity, -Infinity];
  for (let i = a; i < b; i++) for (const p of rows.price[i]!) if (p >= view.y0 && p <= view.y1) [lo, hi] = [Math.min(lo, p), Math.max(hi, p)];
  return lo <= hi ? [lo, hi] : null;
}

/**
 * Rewrites columns `c0..c1`: each the max of its rows' cells, OUT_OF_BOOK below the lowest or above the highest price its rows
 * list (a book of N levels says nothing there), NOT_RECORDED where it has no row but lies inside `read` and not past the newest row.
 */
function write(g: Grid, r: Raster, rows: Columns<Cells>, read: Input<Cells>["read"], c0: number, c1: number) {
  const { w, h, value, row } = r;
  // Each column's listed texel rows, `lo[c - c0]..hi[c - c0]`, past the raster's where its prices are.
  const lo = new Float64Array(c1 - c0 + 1).fill(Infinity);
  const hi = new Float64Array(c1 - c0 + 1).fill(-Infinity);
  for (let c = c0; c <= c1; c++) {
    row[c] = NO_ROW;
    for (let t = 0; t < h; t++) value[t * w + c] = 0;
  }
  for (let i = rows.length - 1; i >= 0; i--) {
    const c = column(g, rows, i);
    if (c < c0) break;
    if (c > c1) continue;
    if (row[c] === NO_ROW) row[c] = i;
    const [price, size] = [rows.price[i]!, rows.value[i]!];
    for (let j = 0; j < price.length; j++) {
      const t = Math.floor((Math.round(price[j]! / g.step) - g.k0) / g.n);
      [lo[c - c0], hi[c - c0]] = [Math.min(lo[c - c0]!, t), Math.max(hi[c - c0]!, t)];
      if (t >= 0 && t < h && size[j]! > value[t * w + c]!) value[t * w + c] = size[j]!;
    }
  }
  for (let c = c0; c <= c1; c++) if (row[c] !== NO_ROW) for (let t = 0; t < h; t++) if (t < lo[c - c0]! || t > hi[c - c0]!) value[t * w + c] = OUT_OF_BOOK;
  const newest = rows.length > 0 ? column(g, rows, rows.length - 1) : -1;
  for (let c = c0; c <= Math.min(c1, newest); c++) {
    const start = g.x0 + c * g.span;
    if (row[c] === NO_ROW && read && start >= read.from && start < read.to) for (let t = 0; t < h; t++) value[t * w + c] = NOT_RECORDED;
  }
}

const built = defineLayer<Cells>({
  build({ rows, view, read, zone }) {
    if (!(rows.step instanceof Float64Array)) throw new Error("taji.heatmap needs a `step` column: a cell's height in price");
    let f = 0;
    while (f < rows.length && instant(rows, f) + rows.span_ms[f]! <= view.x0) f++;
    const scope = note(rows, zone);
    if (f === rows.length || instant(rows, f) >= view.x1) return { note: scope };
    const g: Grid = { x0: instant(rows, f), span: rows.span_ms[f]!, step: rows.step[f]!, k0: 0, n: 1 };
    const w = Math.min(MAX_COLUMNS, Math.max(1, Math.ceil((view.x1 - g.x0) / g.span)));
    let e = f;
    while (e < rows.length && column(g, rows, e) < w) e++;
    const span = extent(rows, f, e, view);
    if (!span) return { note: scope };
    const pad = 0.1 * (span[1] - span[0]);
    g.k0 = Math.round((span[0] - pad) / g.step);
    const steps = Math.round((span[1] + pad) / g.step) - g.k0 + 1;
    g.n = Math.ceil(steps / MAX_STEPS);
    const h = Math.ceil(steps / g.n);
    const y0 = (g.k0 - 0.5) * g.step;
    const raster: Raster = { x0: g.x0, x1: g.x0 + w * g.span, y0, y1: y0 + h * g.n * g.step, w, h, value: new Float32Array(w * h), row: new Uint32Array(w) };
    write(g, raster, rows, read, 0, w - 1);
    return { raster, note: scope };
  },
});

export const heatmap: Builder = {
  build: built.build as Builder["build"],
  append(was, input, from) {
    const { rows, view, read, zone } = input as unknown as Input<Cells>;
    const r = was.raster;
    if (!r || from < 1 || from > rows.length) return null;
    const span = (r.x1 - r.x0) / r.w;
    const step = rows.step[from - 1]!;
    for (let i = from - 1; i < rows.length; i++) if (rows.step[i] !== step || rows.span_ms[i] !== span) return null;
    const k0 = Math.round(r.y0 / step + 0.5);
    const g: Grid = { x0: r.x0, span, step, k0, n: Math.round((r.y1 - r.y0) / (step * r.h)) };
    const [first, last] = [column(g, rows, from - 1), column(g, rows, rows.length - 1)];
    if (first < 0 || last >= r.w) return null;
    const fresh = extent(rows, from - 1, rows.length, view);
    if (fresh && (fresh[0] < r.y0 || fresh[1] > r.y1)) return null;
    write(g, r, rows, read, first, last);
    was.note = note(rows, zone);
    return { first, last };
  },
};
