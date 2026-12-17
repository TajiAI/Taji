// What the chart draws, apart from drawing it: the marks it is handed, the `Renderer` it draws through and the geometry
// that needs no GPU. It imports no three: the pane loads `render.ts`, which does, when it first draws.
import type { Strokes } from "./bricks";
import type { Style } from "@taji/kit/shell/tbglyphs";
import { segments, type Dash, type DrawnBox, type DrawnLabel, type DrawnLine, type DrawnPolyline, type Extend, type Glyph, type LineStyle, type Mark, type PlotStyle, type TextSize } from "./marks";
import type { DrawnObject } from "./objects";
import type { Palette } from "./palette";
import type { Output } from "@taji/kit/chart/buffer";
import type { ShaderModule, Shapes } from "@taji/plugin/layer";
import type { Scale } from "@taji/plugin/layer/stock";
import type { RasterQuads } from "./layers";

// i = bar index, never time; `up` its direction where the drawn prices do not say it (an inverted axis's negated space)
export type Candle = { i: number; o: number; h: number; l: number; c: number; v: number; up?: boolean };
/**
 * One bound series: strip -1 draws over the price, else in that subplot strip; `band` draws in the volume band,
 * which is the price's bottom 18 % over the price and fills its strip in one.
 * `color` is the output's served one, `null` its palette slot; `colors` each row's, null drawing nothing, absent every row
 * `color`. `style` is the served kind (`columns` tile their slot, `histogram` is the thin bars, `circles` and
 * `cross` a mark of `markPx` at each value, the line styles `pathOf`'s pairs, `step_diamonds` a diamond at each value, the
 * area styles their line over `areaOf`'s fill in its colour's own alpha) at `width` × `--stroke`, in its `line` dash; a
 * `priceLine` crosses the pane at its last value. The band's columns take its `colors`, a row with none drawing no column. `hidden`
 * (the legend's eye) draws nothing, but a hidden band histogram still scales the band its lines draw on.
 * `tag: false` puts no value tag on the axis. `lines`, `labels`, `boxes` and `polylines` are the binding's script drawings, drawn
 * even when the series is `hidden`. A `marker` draws its `mark` above or below its bar.
 * A line style with `colors` draws each segment in the colour of the row it ends on (`colouredPairs`), one stroke per alpha. A `char` draws `glyph` at
 * its value, an `arrow` points by its value's sign (`arrowLengths`) from its bar on the price or zero in a strip, a `candle` or
 * `bar` its `ohlc`, a `bgcolor` tiles its rows' slots top to bottom of its scene, and a `barcolor` recolours the candles.
 */
export type Series = {
  id: string;
  values: (number | null)[];
  strip: number;
  color: string | null;
  kind: "line" | "histogram";
  style: PlotStyle;
  width: number;
  /** Its line joins across null values whatever its style (`joins`). */
  bridge?: true;
  /** Its dash; absent, solid. */
  line?: Exclude<Dash, "solid">;
  priceLine?: true;
  colors?: (string | null)[];
  lines?: DrawnLine[];
  labels?: DrawnLabel[];
  boxes?: DrawnBox[];
  polylines?: DrawnPolyline[];
  mark?: Mark;
  band: boolean;
  hidden?: boolean;
  tag?: false;
  /** A candle's or bar's open, high, low and close per row, on its first output. */
  ohlc?: [(number | null)[], (number | null)[], (number | null)[], (number | null)[]];
  glyph?: Glyph;
  /** The study look (`looks.ts`): levels in their dash (absent, solid), and fills each between two of them or down to another series' values, in `color` or each row's `colors`. */
  levels?: { value: number; color: string; line?: Dash }[];
  fills?: SeriesFill[];
};
export type SeriesFill = { color: string; colors?: (string | null)[]; alpha: number; between?: [number, number]; to?: (number | null)[] };
/** `last` is the vendor's tail close, where the last-price line sits whatever `candles` draws; `strokes` Kagi's and point & figure's lines, which draw in place of the candles. */
export type Marks = { candles: Candle[]; series: Series[]; objects: DrawnObject[]; style: Style; last: number | null; strokes?: Strokes };
/** A compared symbol's closes in the main series' price, drawn as the Line style draws. */
export type CompareLine = { values: (number | null)[]; color: string };
/** Per-instance attributes and style uniforms fed to a shaded layer's WGSL module. */
export type LayerShader = { module: ShaderModule; attributes: Record<string, Float32Array>; t: Float32Array; style: Record<string, number> };
/** Callbacks a pane attaches for GPU pass timing and validation errors on shader layers, and for how many box texts a layer draws, called when that changes. */
export type LayerHooks = { onShaderTime?: (id: string, ms: number) => void; onShaderError?: (id: string, message: string) => void; onTexts?: (id: string, n: number) => void };
/**
 * A layer's value raster (`Shapes.raster`) as drawn: its texels through `quads` (`projected`), coloured by `lut` (`ramp.ts` `lut`)
 * at the cut-offs `setRasterCut` sets, on `scale`.
 */
export type LayerRaster = { value: Float32Array; w: number; h: number; quads: RasterQuads; lut: Uint8Array; scale: Scale; opacity: number };
/**
 * A plugin layer's shapes in the renderer's space (`layers.ts` `projected`): `behind` and `above` x a bar index, `dock` x 0..1
 * of its `band` (its right edge's CSS px from the plot's right, and its width); y a price. `main` is `behind`'s x and y, drawn
 * after the `behind` layers; `foot` is `behind`'s x and y 0..1 up the volume band's strip, drawn after `behind` and before `main`. `texts` are its box labels as text,
 * drawn in its x and y but on a dock or the foot. `glows` are line segments in the same space the renderer haloes, beneath every line of the slot.
 */
export type LayerDraw = { id?: string; slot: "behind" | "main" | "above" | "dock" | "foot"; band: [right: number, width: number] | null; shapes: Shapes; shader?: LayerShader | null; raster?: LayerRaster; texts?: BoxTexts[]; glows?: Shapes["segments"] };
/** A label set's boxes (`layers.ts` `boxTexts`): `text(k, places)` the k-th box's words, a K, M, B figure's fraction at `places` digits (2 where unset), centred in it, from its left edge (`start`) or to its right edge (`end`). */
export type BoxTexts = { x0: Float64Array; x1: Float64Array; y0: Float64Array; y1: Float64Array; text: (k: number, places?: 0 | 1 | 2) => string; align?: "start" | "end" };
/** The room a box text keeps each side of it in its box, CSS px. */
export const BOX_TEXT_PAD = 2;
/**
 * Where a box text's picture anchors in a box `l`..`r`: `at` the box's x it pins, `ax` the picture's px on it, `paint` the text's alignment
 * in the picture, whose text runs from `halo` to `halo + textW` px; a start text keeps `BOX_TEXT_PAD` inside the left edge, an end text inside the right.
 */
export function boxTextAnchor(align: BoxTexts["align"], l: number, r: number, textW: number, halo: number): { at: number; ax: number; paint: "left" | "center" | "right" } {
  if (align === "start") return { at: l, ax: halo - BOX_TEXT_PAD, paint: "left" };
  if (align === "end") return { at: r, ax: halo + textW + BOX_TEXT_PAD, paint: "right" };
  return { at: (l + r) / 2, ax: halo + textW / 2, paint: "center" };
}
/** One size for a bake's box texts and each text's form: null where a row is under 12 px, or some text fits no form at 9 px. `wide(k, places)` is box k's text width at 12 px; its width at `px` is that × px / 12. */
export function boxTextFit(boxes: { rowPx: number; roomPx: number }[], wide: (k: number, places: 0 | 1 | 2) => number): { px: number; places: Uint8Array } | null {
  if (boxes.length === 0) return null;
  const cap = Math.min(12, Math.floor(0.75 * boxes.reduce((least, box) => Math.min(least, box.rowPx), Infinity)));
  if (cap < 9) return null;
  const room = boxes.map((box) => box.roomPx - 2 * BOX_TEXT_PAD);
  let px = cap;
  boxes.forEach((_, k) => {
    if ((wide(k, 2) * cap) / 12 > room[k]!) px = Math.min(px, Math.floor((12 * room[k]!) / wide(k, 0)));
  });
  if (px < 9) return null;
  // A form is chosen by its measured width, never by an assumed order: `(999960 / 1e3).toFixed(1)` is `1000.0`.
  const places = Uint8Array.from(room, (one, k) => ([2, 1, 0] as const).find((p) => (wide(k, p) * px) / 12 <= one) ?? 0);
  return { px, places };
}
/** Baked box texts stay shown while the rows and boxes stay at least this share of their size at the bake: a zoom out hides them, never shrinks them. */
export const BOX_TEXT_SHRINK = 0.75;
/** Box texts' last bake: the view span it covers, null where none was taken, and the plot's CSS size it measured their fit on (`resize`'s width, the price region's height). */
export type Baked = { span: { i0: number; i1: number; p0: number; p1: number } | null; plot: [w: number, h: number] };
/** Whether box texts baked as `baked` bake again at `view` on a plot `plot`: never baked, a view past the span, or a plot of another size. */
export function rebakeDue(baked: Baked, view: Pick<View, "i0" | "i1" | "p0" | "p1">, plot: [w: number, h: number]): boolean {
  const { span } = baked;
  if (!span || baked.plot[0] !== plot[0] || baked.plot[1] !== plot[1]) return true;
  return view.i0 < span.i0 || view.i1 > span.i1 || view.p0 < span.p0 || view.p1 > span.p1;
}
/** A subplot strip: its pixel band in the plot and the value window it shows. */
export type Strip = { top: number; h: number; p0: number; p1: number };
/** The visible index and price window, the price region's top and height (0 while another pane is maximized), and the strips. */
export type View = { i0: number; i1: number; p0: number; p1: number; priceTop: number; priceH: number; strips: Strip[] };

export interface Renderer {
  setMarks(m: Marks): void; // full rebuild
  setSeries(series: Series[]): void; // the bound series alone, in place where only values moved; candles are rewritten only if the volume band moved
  setLast(c: Candle, append: boolean, last: number): void; // one instance write per mesh
  /** An earlier candle rewritten where it is (`c.i`), and the one after it, whose colour may read it: a close that landed after the next bar formed. */
  setAt(c: Candle): void;
  /** The drawings alone (a drawing's kernel figures reread), the candles kept. */
  setObjects(objects: DrawnObject[]): void;
  setHLine(id: string, price: number): void; // drag preview
  setCompare(lines: CompareLine[]): void;
  /** The plugin layers, each drawn in its slot: `behind` then `main` under the main series, the docks then `above` over it, all under the drawings and the last-price line. */
  setLayers(layers: LayerDraw[], hooks?: LayerHooks): void;
  /** Columns `first..last` of layer `id`'s raster, written in place in its `value`, uploaded alone. */
  writeRaster(id: string, first: number, last: number): void;
  /** Layer `id`'s raster cut-offs (`ramp.ts` `entry`): a size at or under `lo` draws the ramp's floor, `lo..hi` its first nine tenths, `hi..top` the last. */
  setRasterCut(id: string, lo: number, hi: number, top: number): void;
  setView(v: View): void;
  /** The chart Settings' candle colours and toggles (`settings.ts`). */
  setLook(look: Look): void;
  /** Hides the main series: its bars or closes, its style's lines and its last-price line draw nothing. */
  setSeriesHidden(hidden: boolean): void;
  /** Caps the candle body at `share` of its slot while a `main` or raster layer draws; null restores it. */
  setBodyShare(share: number | null): void;
  /** The whole foot's share of the price area its `foot` layers stack in (`footBands`' `total`); the volume band's own strip, where it has one, holds it whole. */
  setFoot(share: number): void;
  /** The pending frame drawn now, not on the next one: a caller already in a frame keeps the GPU with its DOM. */
  draw(): void;
  /** The tokens re-read after a theme or accent switch: every mark rebuilt as `setMarks` does, on the same device and canvas. */
  setPalette(palette: Palette): void;
  /** Under a page (`usePaneShown`): see `pace`. */
  setHidden(hidden: boolean): void;
  /** `device`: the canvas's box in device px (`devicePixelContentBoxSize`), null until measured. */
  resize(w: number, h: number, dpr: number, device: [number, number] | null): void;
  backend(): "webgpu" | "webgl2";
  /** What the canvas's context reports it draws: its space, and on WebGPU its format and tone mapping. */
  output(): Output;
  dispose(): void;
}

/**
 * How the candles draw: body, border and wick tones by direction, which parts show, whether direction is against the
 * previous close, and the ground a hollow body (borders without a body) shows.
 */
export type Look = {
  bodyUp: string;
  bodyDown: string;
  borderUp: string;
  borderDown: string;
  wickUp: string;
  wickDown: string;
  body: boolean;
  border: boolean;
  wick: boolean;
  prevClose: boolean;
  lastLine: boolean;
  ground: string;
  /** Each other style's colours and switches, Settings' Symbol rows for it. */
  barUp: string;
  barDown: string;
  hlcBars: boolean;
  line: string;
  area: string;
  hlcHigh: string;
  hlcLow: string;
  hlcClose: string;
  baselineTop: string;
  baselineBottom: string;
  /** Percent of the shown price range from its bottom. */
  baselineLevel: number;
  columnUp: string;
  columnDown: string;
  columnPrevClose: boolean;
  highLow: string;
  brickUp: string;
  brickDown: string;
};

/** The styles that draw candle bodies; the brick styles in the brick colours. */
export const CANDLED = new Set<Style>(["candles", "heikin", "hollow_candles", "renko", "range", "line_break"]);
export const BRICKS = new Set<Style>(["renko", "range", "line_break"]);
/** The styles drawn off the closes as lines, rebuilt whole with a tick. */
export const CLOSED = new Set<Style>(["line", "line_markers", "step_line", "area", "hlc_area", "baseline"]);
/** The fills: HLC area's bands, Baseline's from its line (strong) to its base (faint), Columns'. */
export const HLC_FILL = 0.25;
export const BASE_FILL: [line: number, base: number] = [0.28, 0.05];
export const COLUMN_ALPHA = 0.5;
/** A Line with markers dot, in CSS px; the dots hide where bars stand closer than three of them. */
export const MARKER = 4;
/** A script char's glyph square in CSS px. */
export const GLYPH = 12;

/**
 * A drawing buffer's side in device px for a canvas side `css` px at `dpr`: Chromium's measure of the box
 * (`devicePixelContentBoxSize`) while it is the box of this size, else `css × dpr` rounded. A buffer of any other size
 * is resampled into the box, every edge soft (`css × dpr` is fractional at most zooms).
 */
export function backing(css: number, dpr: number, device: number | undefined): number {
  return device !== undefined && Math.abs(device - css * dpr) < 1 ? device : Math.round(css * dpr);
}

/**
 * Every bar mark's size in device pixels for bars `slot` device px apart at `dpr` (a 6 CSS px step at 2x: 10 px bodies and columns, 2 px gaps). A body is 3 CSS px from 2.5 to 4 CSS px of step, else a
 * share of the slot easing from all of it to 80 % as the step widens, never wider than the slot, one px narrower if its
 * parity differs from the wick's so it centres on it. A column tiles its slot less `gap`; `inset` is a rim's thickness
 * (a body three wicks wide or more, with borders or hollow), `inner` the body inside it; `rows` the least a body stands,
 * so a doji is a flat bar. A bars-style tick reaches half again three tenths of the slot from the bar's middle, short of
 * the next bar's; 0 draws none. `cap` limits the body to that share of the slot, never under the wick.
 */
export function markWidths(slot: number, dpr: number, rim: boolean, cap?: number) {
  const wick = Math.max(1, Math.round(dpr));
  const css = slot / dpr;
  const share = css >= 2.5 && css <= 4 ? 3 * dpr : slot * (1 - (0.4 / Math.PI) * Math.atan(Math.max(css - 4, 0)));
  let body = Math.max(Math.min(Math.floor(share), Math.floor(slot), cap === undefined ? Infinity : Math.floor(cap * slot)), wick);
  if ((body - wick) % 2) body -= 1;
  const inset = rim && body >= 3 * wick ? wick : 0;
  let span = Math.floor(0.3 * slot);
  if (span >= 2 && (span - wick) % 2) span -= 1;
  const room = Math.floor((Math.floor(slot) - 1) / 2) - Math.ceil(wick / 2);
  const tick = Math.max(Math.min(Math.ceil(1.5 * span) - Math.floor(wick / 2), room), Math.min(1, room), 0);
  // No pixel of ground fits beside a wick: wicks tile their slots, or they snap into lit pairs, each a fused candle.
  const tiled = slot < wick + 1;
  return { wick, body, inner: body - 2 * inset, inset, rows: wick, gap: Math.ceil(slot) <= 1 ? 0 : Math.max(1, Math.floor(dpr)), tick, tiled };
}

/** Kagi's line width in CSS px for bars `spacing` CSS px apart. */
export const kagiWidth = (spacing: number) => 2 * Math.round(0.152 * spacing) + 1;

/** Headroom over the bar count, so an append writes rather than rebuilds. */
export const SLACK = 512;

/** Whether a layer draws in the price area, over the candles: a `main` layer or a raster, wherever its slot. */
export const overPrice = (draws: Pick<LayerDraw, "slot" | "raster">[]): boolean => draws.some((one) => one.slot === "main" || Boolean(one.raster));

/** Whether a layer draws in the volume band's strip: the candles' volume columns yield it the strip. */
export const footDraws = (draws: Pick<LayerDraw, "slot">[]): boolean => draws.some((one) => one.slot === "foot");

/** How far in from the plot's right edge the docks reach, CSS px: where a dock's strip begins, and every other layer's pass ends. */
export const dockEdge = (draws: Pick<LayerDraw, "band">[]): number => Math.max(0, ...draws.map((one) => (one.band ? one.band[0] + one.band[1] : 0)));

/** A layer pass's scissor width from the plot's left, CSS px: a dock is a column, so no layer in the price area draws under it. */
export const passClip = (w: number, draws: Pick<LayerDraw, "band">[]): number => w - dockEdge(draws);

/** The share of the plot's bottom the tallest visible volume column fills: 25 %, and 10 % over a layer in the price area (`overPrice`), so its lower rows show while the columns still read. */
export const volumeBand = (over: boolean) => (over ? 0.1 : 0.25);

/** A rectangle's fill is a wash, never a block: the candles read through it. */
export const RECT_FILL = 0.13;
/** A position's target and stop zones, in `--up` and `--down`. */
export const ZONE_FILL = 0.18;

/** Baseline's close runs `[x0, y0, x1, y1]` above and under `base`; a run crossing it splits where it crosses. */
export function baselineRuns(runs: number[][], base: number): { above: number[][]; under: number[][] } {
  const [above, under]: number[][][] = [[], []];
  for (const [x0, y0, x1, y1] of runs) {
    const cut = (y0! - base) * (y1! - base) < 0 ? x0! + ((x1! - x0!) * (base - y0!)) / (y1! - y0!) : null;
    const parts = cut === null ? [[x0!, y0!, x1!, y1!]] : [[x0!, y0!, cut, base], [cut, base, x1!, y1!]];
    for (const part of parts) (part[1]! + part[3]! >= 2 * base ? above : under).push(part);
  }
  return { above, under };
}

/** The histogram the volume band draws as columns, one per bar in its served colour; `null` draws no band. */
export function bandOf(series: Series[]): Series | null {
  return series.find((one) => one.band && one.kind === "histogram") ?? null;
}

/**
 * A closed bar's column rewritten in place (`setAt`, a close landing after the next bar formed): the band's own value,
 * as a rebuild draws it, wherever the band holds the bar; the stream's volume only for a bar the band has not reread yet.
 */
export const closedVolume = (band: readonly (number | null)[] | null, c: { i: number; v: number }): number =>
  band && c.i < band.length ? (band[c.i] ?? 0) : c.v;

/** The volume band's top value: its histogram's tallest column among bars `i0`–`i1`, shown or hidden; 1 with none. */
export function bandTop(series: Series[], i0 = 0, i1 = Infinity): number {
  const values = bandOf(series)?.values ?? [];
  let high = 0;
  for (let i = Math.max(0, Math.ceil(i0)); i <= Math.min(values.length - 1, Math.floor(i1)); i++) high = Math.max(high, values[i] ?? 0);
  return high || 1;
}

/** The series' values at bar `at`, each tagged on the axis as indicator value labels are: the shown ones of
 *  an oscillator's pane or the price's (`strip` -1), not the volume band's or one with `tag: false`. `n` is the series' place. */
export function lastTags(series: Series[], at: number): { n: number; strip: number; value: number }[] {
  return series.flatMap((one, n) => {
    const value = one.values[at];
    return one.band || one.hidden || one.tag === false || value === null || value === undefined ? [] : [{ n, strip: one.strip, value }];
  });
}

/** Rows grouped by their colour, in first-seen order, a null colour's rows dropped: each group draws as one object. */
export function byColour(colours: (string | null)[]): { color: string; rows: number[] }[] {
  const groups = new Map<string, number[]>();
  colours.forEach((color, i) => {
    if (color === null || color === undefined) return;
    const rows = groups.get(color);
    if (rows) rows.push(i);
    else groups.set(color, [i]);
  });
  return [...groups].map(([color, rows]) => ({ color, rows }));
}

export type ViewWindow = Pick<View, "i0" | "i1" | "p0" | "p1" | "priceH">;

/**
 * Whether drawings built for `built` still draw `now` as a rebuild would: same scales (their dashes, arcs and heads follow
 * them), and `now` inside the span and price range they were built a span and a range past each side of the view.
 */
export function objectsStand(built: ViewWindow | null, now: ViewWindow): boolean {
  if (!built) return false;
  const [span, range] = [built.i1 - built.i0, built.p1 - built.p0];
  const same = (a: number, b: number) => Math.abs(a - b) <= 1e-9 * Math.max(Math.abs(a), Math.abs(b), 1);
  return (
    same(now.i1 - now.i0, span) &&
    same(now.p1 - now.p0, range) &&
    same(now.priceH, built.priceH) &&
    now.i0 >= built.i0 - span &&
    now.i1 <= built.i1 + span &&
    now.p0 >= built.p0 - range &&
    now.p1 <= built.p1 + range
  );
}

/** `next` written over `target`'s array from float `at` on, where it is, when it reaches the array's end: false (nothing written) where the buffer must be made again. */
export function rewrite(target: { array: { length: number; set(from: ArrayLike<number>, at?: number): void }; needsUpdate: boolean }, next: Float32Array, at = 0): boolean {
  if (target.array.length !== at + next.length) return false;
  target.array.set(next, at);
  target.needsUpdate = true;
  return true;
}

/** `segments(values)` from the pair that starts at bar `from`, for a series with no gaps, given its values from there (`tail`): a tick's changed pairs, without walking the history. */
export function tailPairs(tail: number[], from: number): number[][] {
  return segments(tail).map(([x0, y0, x1, y1]) => [x0! + from, y0!, x1! + from, y1!]);
}

/** HLC area's quads `[x0, a0, b0, x1, a1, b1]` between `a` and `b` of consecutive bars, from the pair that starts at bar `from`. */
export function tailBands(bars: { i: number; h: number; l: number; c: number }[], a: "h" | "l" | "c", b: "h" | "l" | "c", from: number): number[][] {
  return bars.slice(from + 1).map((bar, k) => {
    const prior = bars[from + k]!;
    return [prior.i, prior[a], prior[b], bar.i, bar[a], bar[b]];
  });
}

/**
 * The fill between `a` and `b` as triangles, `[x, y]` thrice each, grouped by colour: the quad between rows i − 1 and i in row
 * i's colour, cut where the two cross inside it into a triangle each side, so no part of it draws outside the band or twice.
 */
export function quads(a: (number | null)[], b: (number | null)[], colours: (string | null)[]): { color: string; points: number[] }[] {
  const groups = new Map<string, number[]>();
  for (let i = 1; i < Math.min(a.length, b.length); i++) {
    const [a0, a1, b0, b1, color] = [a[i - 1], a[i], b[i - 1], b[i], colours[i]];
    if (a0 == null || a1 == null || b0 == null || b1 == null || color == null) continue;
    const points = groups.get(color) ?? groups.set(color, []).get(color)!;
    const [d0, d1] = [a0 - b0, a1 - b1];
    if (d0 * d1 < 0) {
      const t = d0 / (d0 - d1);
      const [x, y] = [i - 1 + t, a0 + t * (a1 - a0)];
      points.push(i - 1, a0, i - 1, b0, x, y, x, y, i, a1, i, b1);
    } else points.push(i - 1, a0, i - 1, b0, i, a1, i, a1, i - 1, b0, i, b1);
  }
  return [...groups].map(([color, points]) => ({ color, points }));
}

const parsed = new Map<string, { rgb: string; alpha: number }>();
/** A colour word as three takes it: `accent`, `up` and `down` read off `tokens`; `#rrggbbaa` its `#rrggbb` and its alpha; any other word whole and opaque. */
export function parseColour(word: string, tokens: { accent: string; up: string; down: string }): { rgb: string; alpha: number } {
  const resolved = word === "accent" || word === "up" || word === "down" ? tokens[word] : word;
  let one = parsed.get(resolved);
  if (!one) {
    const hex = /^#([0-9a-f]{6})([0-9a-f]{2})$/i.exec(resolved);
    one = hex ? { rgb: `#${hex[1]}`, alpha: Number.parseInt(hex[2]!, 16) / 255 } : { rgb: resolved, alpha: 1 };
    parsed.set(resolved, one);
  }
  return one;
}

/** A `cross` or `circles` mark's size in device px: 5 and 4 CSS px at width 1, two more per width step. */
export const markPx = (style: "circles" | "cross", width: number, dpr: number) => Math.round(((style === "cross" ? 5 : 4) + 2 * (width - 1)) * dpr);

/** A script line's and a plot's dash and gap in CSS px. */
export const LINE_DASH: Record<Dash, [number, number] | null> = { solid: null, dashed: [6, 4], dotted: [1.5, 3] };
/** A script line's dash; an arrow style's line is solid. */
export const dashOf = (style: LineStyle) => (style === "dashed" || style === "dotted" ? LINE_DASH[style] : null);

/** `at`'s scene's height in CSS px and value range: a strip's own window, the price's, or the volume band's (`volumeEnds`, its camera's bottom and top over the price's height). */
export function sceneRangeOf(view: View, at: "volume" | "price" | number, volumeEnds: [number, number]): [h: number, p0: number, p1: number] {
  const own = typeof at === "number" ? view.strips[at] : undefined;
  return own ? [own.h, own.p0, own.p1] : at === "price" ? [view.priceH, view.p0, view.p1] : [view.priceH, ...volumeEnds];
}

/** CSS px per price unit in `at`'s scene (`sceneRangeOf`). */
export function perPriceOf(view: View, at: "volume" | "price" | number, volumeEnds: [number, number]): number {
  const [h, p0, p1] = sceneRangeOf(view, at, volumeEnds);
  return h / Math.max(Math.abs(p1 - p0), 1e-9);
}

/**
 * Each segment's dash distances in screen px, `[start, end]` per pair: a segment is as long as its pixels (`perPixel` index units
 * across, `perValue` px a value), each starting its own dash, or with `chained` one run on across joined pairs.
 */
export function dashRuns(pairs: number[][], perPixel: number, perValue: number, chained = false): number[] {
  const out: number[] = [];
  let run = 0;
  pairs.forEach(([x0, y0, x1, y1], k) => {
    const prev = pairs[k - 1];
    if (!chained || prev?.[2] !== x0 || prev?.[3] !== y0) run = 0;
    out.push(run, (run += Math.hypot((x1! - x0!) / perPixel, (y1! - y0!) * perValue)));
  });
  return out;
}

/**
 * A script line's ends as drawn: `extend` "right" a ray from its first end through its second, "left" from its second through its
 * first, "both" the whole line, reaching past bar −`span` and 2·`span` (the fills' reach) or, upright, to `reach`, its scene's value
 * range with room either side.
 */
export function extendedEnds({ i1, y1, i2, y2 }: Pick<DrawnLine, "i1" | "y1" | "i2" | "y2">, extend: Extend, span: number, reach: [lo: number, hi: number]): [number, number, number, number] {
  const [dx, dy] = [i2 - i1, y2 - y1];
  if (extend === "none" || (dx === 0 && dy === 0)) return [i1, y1, i2, y2];
  if (dx === 0) {
    const up = dy > 0;
    return [i1, extend === "left" || extend === "both" ? reach[up ? 0 : 1] : y1, i2, extend === "right" || extend === "both" ? reach[up ? 1 : 0] : y2];
  }
  const far = (3 * span + Math.abs(i1) + Math.abs(i2)) / Math.abs(dx);
  const [t0, t1] = [extend === "left" || extend === "both" ? -far : 0, extend === "right" || extend === "both" ? 1 + far : 1];
  return [i1 + t0 * dx, y1 + t0 * dy, i1 + t1 * dx, y1 + t1 * dy];
}

const ATLAS_WIDTH = 2048;
/** A texture side the atlas stays within (WebGPU's default maximum). */
const ATLAS_SIDE = 8192;

/**
 * Shelf-packs pictures of `sizes` (CSS px) at `scale` device px per CSS px into pages, a page 2048 wide and up to 8192 tall: a
 * picture past the page height opens the next page, and one wider than a page gets a page its width. One past a texture side is
 * packed at the scale that fits it, so none is dropped.
 */
export function packAtlas(sizes: { w: number; h: number }[], scale: number): { pages: { width: number; height: number }[]; places: { page: number; x: number; y: number; scale: number }[] } {
  const pages: { width: number; height: number }[] = [];
  const places: { page: number; x: number; y: number; scale: number }[] = [];
  let [open, x, y, shelf] = [-1, 0, 0, 0];
  for (const size of sizes) {
    const s = Math.min(scale, (ATLAS_SIDE - 2) / Math.max(size.w, 1e-9), (ATLAS_SIDE - 2) / Math.max(size.h, 1e-9));
    const [w, h] = [Math.ceil(size.w * s) + 2, Math.ceil(size.h * s) + 2];
    if (w > ATLAS_WIDTH) {
      places.push({ page: pages.push({ width: w, height: h }) - 1, x: 0, y: 0, scale: s });
      continue;
    }
    if (open >= 0 && x + w > ATLAS_WIDTH) [x, y, shelf] = [0, y + shelf, 0];
    if (open < 0 || y + h > ATLAS_SIDE) {
      open = pages.push({ width: ATLAS_WIDTH, height: 0 }) - 1;
      [x, y, shelf] = [0, 0, 0];
    }
    places.push({ page: open, x, y, scale: s });
    [x, shelf] = [x + w, Math.max(shelf, h)];
    pages[open]!.height = y + shelf;
  }
  return { pages, places };
}

/** The value range a vertical line is drawn to: the view's `lo` to `hi` with a view's height more either side, so a pan or zoom within that needs no redraw. */
export const reachOf = (lo: number, hi: number): [number, number] => {
  const [a, b] = [Math.min(lo, hi), Math.max(lo, hi)];
  return [a - (b - a), b + (b - a)];
};

/** A smooth curve through `points` (a uniform Catmull-Rom spline, 12 samples a span; a closed path wraps), as vertices; the curve is unobserved. */
export function curveThrough(points: [number, number][], closed: boolean): [number, number][] {
  const n = points.length;
  if (n < 3) return points;
  const out: [number, number][] = [];
  const at = (k: number) => (closed ? points[((k % n) + n) % n]! : points[Math.min(Math.max(k, 0), n - 1)]!);
  for (let k = 0; k < (closed ? n : n - 1); k++) {
    const [p0, p1, p2, p3] = [at(k - 1), at(k), at(k + 1), at(k + 2)];
    for (let s = 0; s < 12; s++) {
      const [t, t2, t3] = [s / 12, (s / 12) ** 2, (s / 12) ** 3];
      const along = (a: number) => 0.5 * (2 * p1[a]! + (p2[a]! - p0[a]!) * t + (2 * p0[a]! - 5 * p1[a]! + 4 * p2[a]! - p3[a]!) * t2 + (3 * p1[a]! - p0[a]! - 3 * p2[a]! + p3[a]!) * t3);
      out.push([along(0), along(1)]);
    }
  }
  if (!closed) out.push(points[n - 1]!);
  return out;
}

/**
 * A label's text in CSS px by `size`, and its bubble's padding either side of the text block (across, down) and pointer:
 * bubbles 37×16, 57×25, 81×38, 107×51 and pointers 5, 8, 12, 16 at tiny, normal, large, huge. `small` is interpolated; `auto` draws as `normal`.
 */
export const LABEL: Record<TextSize, { px: number; pad: [x: number, y: number]; pointer: number }> = {
  auto: { px: 12, pad: [9.5, 5], pointer: 8 },
  tiny: { px: 7, pad: [7, 3.5], pointer: 5 },
  small: { px: 9, pad: [8, 3.5], pointer: 6 },
  normal: { px: 12, pad: [9.5, 5], pointer: 8 },
  large: { px: 18, pad: [12.5, 7.5], pointer: 12 },
  huge: { px: 24, pad: [15.5, 10.5], pointer: 16 },
};
/** A box's text in CSS px by `size`: the tables' (`auto` fits the box, `fitPx`). */
export const BOX_PX: Record<Exclude<TextSize, "auto">, number> = { tiny: 8, small: 10, normal: 14, large: 20, huge: 36 };
const SHAPE_PX: Record<TextSize, number> = { auto: 20, tiny: 10, small: 14, normal: 20, large: 28, huge: 36 };
/** The canvas reads the app's face from its token: a canvas cannot resolve `var()`. */
let face: string | undefined;
export const labelFont = () => (face ??= getComputedStyle(document.documentElement).getPropertyValue("--sans").trim());
/** A text block's height in CSS px: `lines` at 1.25 × its font size. */
export const blockH = (lines: number, px: number) => Math.ceil(lines * px * 1.25);
/** A box's `auto` text size: the largest that fits its `lines` and one line `widthAt1` wide at 1 px inside the box's w × h less the 4 px text margin each side. */
export const fitPx = (widthAt1: number, lines: number, w: number, h: number) => Math.max(1, Math.min((w - 8) / Math.max(widthAt1, 1e-9), (h - 8) / (lines * 1.25)));
export type Box2 = { x: number; y: number; w: number; h: number };
/**
 * A label's picture in CSS px, y down from its top left: its size, its anchor (the label's point) in it, its text block, and its
 * bubble and pointer or its shape. Bubbles (`label_*`) sit off the point by their pointer, `label_center` on it; a shape centres on
 * the point under its text; `none` and `text_outline` are the text centred on the point.
 */
export function labelFrame(style: string, size: TextSize, text: { w: number; h: number }): { w: number; h: number; ax: number; ay: number; text: Box2; bubble?: Box2; pointer?: number[]; shape?: Box2 } {
  const [tw, th] = [text.w, text.h];
  if (style === "none" || style === "text_outline") return { w: tw, h: th, ax: tw / 2, ay: th / 2, text: { x: 0, y: 0, w: tw, h: th } };
  if (style.startsWith("label_")) {
    const { pad, pointer: P } = LABEL[size];
    const [bw, bh] = [Math.max(tw + 2 * pad[0], 2 * P + 4), th + 2 * pad[1]];
    const at = (x: number, y: number, w: number, h: number, ax: number, ay: number, pointer?: number[]) => ({
      w,
      h,
      ax,
      ay,
      bubble: { x, y, w: bw, h: bh },
      text: { x: x + (bw - tw) / 2, y: y + pad[1], w: tw, h: th },
      ...(pointer ? { pointer } : {}),
    });
    switch (style) {
      case "label_up":
        return at(0, P, bw, bh + P, bw / 2, 0, [bw / 2 - P, P, bw / 2 + P, P, bw / 2, 0]);
      case "label_down":
        return at(0, 0, bw, bh + P, bw / 2, bh + P, [bw / 2 - P, bh, bw / 2 + P, bh, bw / 2, bh + P]);
      case "label_left":
        return at(P, 0, bw + P, bh, 0, bh / 2, [P, bh / 2 - P, P, bh / 2 + P, 0, bh / 2]);
      case "label_right":
        return at(0, 0, bw + P, bh, bw + P, bh / 2, [bw, bh / 2 - P, bw, bh / 2 + P, bw + P, bh / 2]);
      case "label_lower_left":
        return at(P, 0, bw + P, bh + P, 0, bh + P, [P, bh - P, 2 * P, bh, 0, bh + P]);
      case "label_lower_right":
        return at(0, 0, bw + P, bh + P, bw + P, bh + P, [bw, bh - P, bw - P, bh, bw + P, bh + P]);
      case "label_upper_left":
        return at(P, P, bw + P, bh + P, 0, 0, [P, 2 * P, 2 * P, P, 0, 0]);
      case "label_upper_right":
        return at(0, P, bw + P, bh + P, bw + P, 0, [bw, 2 * P, bw - P, P, bw + P, 0]);
      default:
        return at(0, 0, bw, bh, bw / 2, bh / 2);
    }
  }
  const side = SHAPE_PX[size];
  const gap = th > 0 ? 4 : 0;
  const w = Math.max(side, tw);
  const h = th + gap + side;
  return { w, h, ax: w / 2, ay: h - side / 2, text: { x: (w - tw) / 2, y: 0, w: tw, h: th }, shape: { x: (w - side) / 2, y: th + gap, w: side, h: side } };
}

/** A box text's frame: the text 4 CSS px inside the box's corner, edge or middle its alignment names, which is its anchor. */
export function boxTextFrame(halign: DrawnBox["text_halign"], valign: DrawnBox["text_valign"], text: { w: number; h: number }) {
  const [w, h] = [text.w + 8, text.h + 8];
  return { w, h, ax: halign === "left" ? 0 : halign === "right" ? w : w / 2, ay: valign === "top" ? 0 : valign === "bottom" ? h : h / 2, text: { x: 4, y: 4, w: text.w, h: text.h } };
}

/** Where a box's text anchors: the corner, edge midpoint or middle of the box its alignment names. */
export const boxTextAt = (box: Pick<DrawnBox, "i1" | "i2" | "top" | "bottom" | "text_halign" | "text_valign">): [number, number] => [
  box.text_halign === "left" ? box.i1 : box.text_halign === "right" ? box.i2 : (box.i1 + box.i2) / 2,
  box.text_valign === "top" ? box.top : box.text_valign === "bottom" ? box.bottom : (box.top + box.bottom) / 2,
];

/** A `marker`'s shape in CSS px about its anchor, y up: a triangle 10 wide and 9 tall or a circle 9 across, 3 px off its bar's high (`above`) or low. */
export function markShape(mark: Mark): number[] {
  const [w, h, gap] = [10, 9, 3];
  const [near, far] = mark.at === "above" ? [gap, gap + h] : [-gap, -gap - h];
  if (mark.shape === "circle") {
    const [cy, r] = [(near + far) / 2, h / 2];
    const ring = Array.from({ length: 16 }, (_, k) => [r * Math.cos((k * Math.PI) / 8), cy + r * Math.sin((k * Math.PI) / 8)] as const);
    return ring.flatMap(([x, y], k) => [0, cy, 0, x, y, 0, ring[(k + 1) % 16]![0], ring[(k + 1) % 16]![1], 0]);
  }
  // An up triangle's apex is its top; it sits on the side its `at` names either way.
  const [apex, base] = mark.shape === "triangle-up" ? [Math.max(near, far), Math.min(near, far)] : [Math.min(near, far), Math.max(near, far)];
  return [0, apex, 0, -w / 2, base, 0, w / 2, base, 0];
}
/** A level's: the dashed hline 4 px on, 4 off; dotted as the last-price line, 1 on, 3 off. */
export const LEVEL_DASH: Record<Dash, [number, number] | null> = { solid: null, dashed: [4, 4], dotted: [1, 3] };
/** A plot's Price line: the last-price line's 1 px on, 3 off. */
export const PRICE_DASH: [number, number] = [1, 3];

/** Where a series draws: the volume band, over the price, or its subplot strip. */
export function sceneOf(one: Series): "volume" | "price" | number {
  return one.band ? "volume" : one.strip < 0 ? "price" : one.strip;
}

/** The first index where `a` and `b` differ, their length where none does; null for two lengths. */
function firstDiff<T>(a: (T | null)[], b: (T | null)[]): number | null {
  if (a.length !== b.length) return null;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  return i;
}

/**
 * Each of `next`'s series' first bar whose values, row colours (or fills' `to` and colours) differ from `prev`'s, its length
 * where none does; null where anything else differs (a series more or less, a bar more, a colour, a style, a pane, an eye, a
 * level, a script line, or by reference a label, box, polyline or mark: the state keeps them across a tick that leaves them as served), which rebuilds. A tick of the live bar moves its last bar's values alone.
 */
export function seriesTail(prev: Series[], next: Series[]): number[] | null {
  if (prev.length !== next.length) return null;
  const tails: number[] = [];
  for (const [n, a] of prev.entries()) {
    const b = next[n]!;
    if (a.id !== b.id || a.strip !== b.strip || a.color !== b.color || a.kind !== b.kind || a.style !== b.style || a.width !== b.width || a.tag !== b.tag || a.line !== b.line || !a.priceLine !== !b.priceLine) return null;
    if (a.band !== b.band || !a.hidden !== !b.hidden || !a.colors !== !b.colors || !a.bridge !== !b.bridge) return null;
    const [ka, kb] = [a.lines ?? [], b.lines ?? []];
    if (ka.length !== kb.length || ka.some((line, k) => (Object.keys(line) as (keyof DrawnLine)[]).some((key) => line[key] !== kb[k]![key]))) return null;
    if (a.labels !== b.labels || a.boxes !== b.boxes || a.polylines !== b.polylines || a.mark !== b.mark) return null;
    const [la, lb] = [a.levels ?? [], b.levels ?? []];
    if (la.length !== lb.length || la.some((level, k) => level.value !== lb[k]!.value || level.color !== lb[k]!.color || level.line !== lb[k]!.line)) return null;
    const [fa, fb] = [a.fills ?? [], b.fills ?? []];
    if (fa.length !== fb.length || fa.some((f, k) => f.color !== fb[k]!.color || f.alpha !== fb[k]!.alpha || f.between?.[0] !== fb[k]!.between?.[0] || f.between?.[1] !== fb[k]!.between?.[1] || !f.to !== !fb[k]!.to || !f.colors !== !fb[k]!.colors)) return null;
    const diffs = [firstDiff(a.values, b.values)];
    if (a.colors && b.colors) diffs.push(firstDiff(a.colors, b.colors));
    fa.forEach((f, k) => {
      if (f.to && fb[k]!.to) diffs.push(firstDiff(f.to, fb[k]!.to!));
      if (f.colors && fb[k]!.colors) diffs.push(firstDiff(f.colors, fb[k]!.colors!));
    });
    if (diffs.includes(null)) return null;
    tails.push(Math.min(...(diffs as number[])));
  }
  return tails;
}

/**
 * The renderer's one frame: `touch` marks it dirty and asks for the next animation frame, `draw` paints what is dirty.
 * Hidden (a page over the stage), a mark asks for no frame and a draw paints nothing; shown again, it paints at once if
 * anything was marked meanwhile, so the return shows the current frame and a page costs the GPU nothing.
 */
export function pace(paint: () => void) {
  let dirty = false;
  let frame = 0;
  let hidden = false;
  let disposed = false;
  const cancel = () => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
  };
  const draw = () => {
    cancel();
    if (!dirty || disposed || hidden) return;
    dirty = false;
    paint();
  };
  return {
    touch() {
      dirty = true;
      if (frame || hidden) return;
      frame = requestAnimationFrame(draw);
    },
    draw,
    /** Marked and drawn in this task. */
    now() {
      dirty = true;
      draw();
    },
    hide(next: boolean) {
      hidden = next;
      if (next) cancel();
      else draw();
    },
    dispose() {
      disposed = true;
      cancel();
    },
  };
}

/**
 * A lost device (WebGPU's `device.lost`, WebGL's `webglcontextlost`; three drops its own `destroyed`) goes to `onLost`
 * after three's handler, which stops the renderer's draws. The returned call takes the hook back, for a dispose that
 * loses the context on purpose.
 */
export function heedLoss<I>(renderer: { onDeviceLost: (info: I) => void }, onLost: () => void): () => void {
  const own = renderer.onDeviceLost.bind(renderer);
  renderer.onDeviceLost = (info) => {
    own(info);
    onLost();
  };
  return () => {
    renderer.onDeviceLost = () => {};
  };
}
