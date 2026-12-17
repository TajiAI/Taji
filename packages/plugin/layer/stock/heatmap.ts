// The stock `taji.heatmap` builder, for a `cells` product: one raster column a row, one texel row a price step (or `n` steps past 1,000).
// Colour is the host's: the ramp (`ramp.ts`) and its cut-offs map the raster's sizes on the GPU.
import { asOfIn } from "@taji/kit/state/time";
import { defineLayer, NO_ROW, NOT_RECORDED, OUT_OF_BOOK, type Builder, type Columns, type Input, type Shapes } from "../index";

type Cells = { ts_utc: number; ts_ms?: number; span_ms: number; step: number; price: readonly number[]; value: readonly number[]; levels?: number; venues?: string; missing?: string; feed?: string; bid?: number; ask?: number };
type Raster = NonNullable<Shapes["raster"]>;
/**
 * The raster's grid: column `c` starts at `x0 + c * span`; texel row `r` holds price steps `k0 + r * n` .. `+ n - 1`, a price's step `round(price / step)`;
 * `sigma` the smoothing's, in texel rows, 0 where rows are 15 px or taller.
 */
type Grid = { x0: number; span: number; step: number; k0: number; n: number; sigma: number };

const MAX_COLUMNS = 4_000;
const MAX_STEPS = 1_000;
/** Rows shorter than this, in plot px, are smoothed; the kernel's sigma is `SMOOTH_PX` on screen and its reach at most `MAX_TAPS` rows each way. */
const SMOOTH_UNDER_PX = 15;
const SMOOTH_PX = 5;
const MAX_TAPS = 12;

/** The smoothing's sigma, in texel rows, for rows of `n` steps of `step` at `lod`. */
const sigmaOf = (n: number, step: number, lod: Input<Cells>["lod"]) => {
  const px = (n * step) / lod.pricePerPx;
  return px < SMOOTH_UNDER_PX ? SMOOTH_PX / px : 0;
};

/** Smooths rows `r0..r1` of column `c` in place: a Gaussian of `sigma` rows along price, taps to `round(2.5 sigma)` (at most 12) each way, a tap past either end reading that end's cell. */
export function smooth(value: Float32Array, w: number, c: number, r0: number, r1: number, sigma: number): void {
  const reach = Math.min(Math.round(2.5 * sigma), MAX_TAPS);
  if (!(sigma > 0) || reach === 0 || r1 <= r0) return;
  const weight = Array.from({ length: 2 * reach + 1 }, (_, k) => Math.exp(-((k - reach) ** 2) / (2 * sigma * sigma)));
  const sum = weight.reduce((a, b) => a + b, 0);
  const src = Float64Array.from({ length: r1 - r0 + 1 }, (_, k) => value[(r0 + k) * w + c]!);
  for (let r = r0; r <= r1; r++) {
    let v = 0;
    for (let k = -reach; k <= reach; k++) v += weight[k + reach]! * src[Math.min(Math.max(r + k, r0), r1) - r0]!;
    value[r * w + c] = v / sum;
  }
}

const instant = (rows: Columns<Cells>, i: number) => {
  const ms = rows.ts_ms?.[i];
  return ms !== undefined && !Number.isNaN(ms) ? ms : rows.ts_utc[i]! * 1000;
};
const column = (g: Grid, rows: Columns<Cells>, i: number) => Math.floor((instant(rows, i) - g.x0) / g.span);

const FEED: Record<string, string> = { behind: "Feed behind", stale: "Stale", lost: "Feed lost" };

/** The legend's scope note: the newest row's `feed` where not live, the newest `venues` and `levels` the rows state, `without` the newest row's `missing` venues, and the earliest instant held. */
function note(rows: Columns<Cells>, zone: string): string | undefined {
  if (rows.length === 0) return undefined;
  const venues = rows.venues?.findLast((v) => v !== "");
  const missing = rows.missing?.at(-1);
  const levels = rows.levels?.findLast((n) => !Number.isNaN(n));
  return [FEED[rows.feed?.at(-1) ?? ""], venues, missing ? `without ${missing}` : undefined, levels === undefined ? undefined : `${levels} levels`, `since ${asOfIn(zone)(instant(rows, 0) / 1000)}`].filter(Boolean).join(" · ");
}

/** The price extent of rows `[a, b)` inside the view, or null where none lies in it. */
function extent(rows: Columns<Cells>, a: number, b: number, view: Input<Cells>["view"]): [number, number] | null {
  let [lo, hi] = [Infinity, -Infinity];
  for (let i = a; i < b; i++) for (const p of rows.price[i]!) if (p >= view.y0 && p <= view.y1) [lo, hi] = [Math.min(lo, p), Math.max(hi, p)];
  return lo <= hi ? [lo, hi] : null;
}

/**
 * Rewrites columns `c0..c1`: each the max of its rows' cells, each side of its newest row's `bid` and `ask` smoothed alone (`smooth`) where
 * `g.sigma` and that one are stated, OUT_OF_BOOK below the lowest or above the highest price its rows list (a book of N levels says nothing
 * there), NOT_RECORDED where it has no row but lies inside `read` and not past the newest row.
 */
function write(g: Grid, r: Raster, rows: Columns<Cells>, read: Input<Cells>["read"], c0: number, c1: number) {
  const { w, h, value, row } = r;
  const texel = (price: number) => Math.floor((Math.round(price / g.step) - g.k0) / g.n);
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
      const t = texel(price[j]!);
      [lo[c - c0], hi[c - c0]] = [Math.min(lo[c - c0]!, t), Math.max(hi[c - c0]!, t)];
      if (t >= 0 && t < h && size[j]! > value[t * w + c]!) value[t * w + c] = size[j]!;
    }
  }
  if (g.sigma > 0)
    for (let c = c0; c <= c1; c++) {
      if (row[c] === NO_ROW) continue;
      const [bid, ask] = [rows.bid?.[row[c]!], rows.ask?.[row[c]!]];
      const tb = bid === undefined || Number.isNaN(bid) ? null : texel(bid);
      const ta = ask === undefined || Number.isNaN(ask) ? null : texel(ask);
      const [a, b] = [Math.max(lo[c - c0]!, 0), Math.min(hi[c - c0]!, h - 1)];
      if (tb !== null) smooth(value, w, c, a, Math.min(tb, b), g.sigma);
      if (ta !== null) smooth(value, w, c, Math.max(ta, tb === null ? 0 : tb + 1, a), b, g.sigma);
    }
  for (let c = c0; c <= c1; c++) if (row[c] !== NO_ROW) for (let t = 0; t < h; t++) if (t < lo[c - c0]! || t > hi[c - c0]!) value[t * w + c] = OUT_OF_BOOK;
  const newest = rows.length > 0 ? column(g, rows, rows.length - 1) : -1;
  for (let c = c0; c <= Math.min(c1, newest); c++) {
    const start = g.x0 + c * g.span;
    if (row[c] === NO_ROW && read && start >= read.from && start < read.to) for (let t = 0; t < h; t++) value[t * w + c] = NOT_RECORDED;
  }
}

const built = defineLayer<Cells>({
  build({ rows, view, lod, read, zone }) {
    if (!(rows.step instanceof Float64Array)) throw new Error("taji.heatmap needs a `step` column: a cell's height in price");
    let f = 0;
    while (f < rows.length && instant(rows, f) + rows.span_ms[f]! <= view.x0) f++;
    const scope = note(rows, zone);
    if (f === rows.length || instant(rows, f) >= view.x1) return { note: scope };
    const g: Grid = { x0: instant(rows, f), span: rows.span_ms[f]!, step: rows.step[f]!, k0: 0, n: 1, sigma: 0 };
    const w = Math.min(MAX_COLUMNS, Math.max(1, Math.ceil((view.x1 - g.x0) / g.span)));
    let e = f;
    while (e < rows.length && column(g, rows, e) < w) e++;
    const span = extent(rows, f, e, view);
    if (!span) return { note: scope };
    const pad = 0.1 * (span[1] - span[0]);
    g.k0 = Math.round((span[0] - pad) / g.step);
    const steps = Math.round((span[1] + pad) / g.step) - g.k0 + 1;
    g.n = Math.ceil(steps / MAX_STEPS);
    g.sigma = sigmaOf(g.n, g.step, lod);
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
    const { rows, view, lod, read, zone } = input as unknown as Input<Cells>;
    const r = was.raster;
    if (!r || from < 1 || from > rows.length) return null;
    const span = (r.x1 - r.x0) / r.w;
    const step = rows.step[from - 1]!;
    for (let i = from - 1; i < rows.length; i++) if (rows.step[i] !== step || rows.span_ms[i] !== span) return null;
    const k0 = Math.round(r.y0 / step + 0.5);
    const n = Math.round((r.y1 - r.y0) / (step * r.h));
    const g: Grid = { x0: r.x0, span, step, k0, n, sigma: sigmaOf(n, step, lod) };
    const [first, last] = [column(g, rows, from - 1), column(g, rows, rows.length - 1)];
    if (first < 0 || last >= r.w) return null;
    const fresh = extent(rows, from - 1, rows.length, view);
    if (fresh && (fresh[0] < r.y0 || fresh[1] > r.y1)) return null;
    write(g, r, rows, read, first, last);
    was.note = note(rows, zone);
    return { first, last };
  },
};
