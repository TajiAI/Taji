// The renderer contract (docs/plugins/layer.md): the shapes a layer returns, their caps and `checkShapes`. A leaf: `index` and `frame` both import it.
import { consts } from "@taji/wire";

export type Tokens = { up: number; down: number; ink: number; accent: number; muted: number }; // RGBA as 0xRRGGBBAA

/** One mark of a `taji.marks` layer (docs/plugins/layer.md § Draw marks): every position a column the product serves. */
export type Mark = { mark: "rect" | "band" | "segment" | "circle" | "label"; y: string; y2?: string; x?: string; x2?: string; text?: string; tone?: keyof Tokens; side?: string; width?: 1 | 2 | 3; dash?: boolean; r?: number };

type Segments = { x0: Float64Array; y0: Float64Array; x1: Float64Array; y1: Float64Array; rgba: Uint32Array; row: Uint32Array; widthPx: 1 | 2 | 3; dash?: [onPx: number, offPx: number] };
// With `x1` and `y1` a label is a box, `x`..`x1` by `y`..`y1`: its text is centred inside, from the left edge with `align: "start"` or to the right edge with `align: "end"`, and dropped where it does not fit.
// Its text is `rows[column][row][cell]` (`rows[column][row]` without `cell`); a label's `suffix` follows it, a box's too (` · 64`, ` of 34`).
// A label's `name` is the words it is called by in place of its column's (`0DTE wall`); a box's leads its text as written (`Expected move ±`).
type Labels = { x: Float64Array; y: Float64Array; row: Uint32Array; column: string; x1?: Float64Array; y1?: Float64Array; align?: "start" | "end"; cell?: Uint32Array; suffix?: string; name?: string };

// `segments` and `labels` are lists: a segment set has one width and a label set one column, and `taji.levels` needs two widths and a label set per level.
// `cell` is the index within the row's list columns that an instance stands for (a strike of a profile): a shader reads that cell's values and the tooltip names it.
// A circle fills as a pie, lit as a sphere: a wedge of `share` of it centred on 12 o'clock in `rgba`, the rest in `rgba2`.
export type Shapes = {
  rects?: { x0: Float64Array; x1: Float64Array; y0: Float64Array; y1: Float64Array; rgba: Uint32Array; row: Uint32Array; cell?: Uint32Array };
  circles?: { x: Float64Array; y: Float64Array; rPx: Float32Array; rgba: Uint32Array; row: Uint32Array; cell?: Uint32Array; share?: Float32Array; rgba2?: Uint32Array };
  segments?: (Segments & { cell?: Uint32Array })[];
  // `value` is row-major from y0 (`value[r * w + c]`): >= 0 a value, NOT_RECORDED a column with no recorded row, OUT_OF_BOOK a price outside the prices its row lists. `row[c]` is the served row column c draws, or NO_ROW.
  raster?: { x0: number; x1: number; y0: number; y1: number; w: number; h: number; value: Float32Array; row: Uint32Array };
  labels?: Labels[];
  /** One line the legend row shows after the layer's name, in its quiet ink: what the rows drawn cover. */
  note?: string;
};

/** Column-oriented rows: a list column is one `Float64Array` per row, a string column a `string[]` (`""` where null); decimals are numbers, null is `NaN`. */
export type Columns<R> = { length: number } & { [K in keyof R]: R[K] extends readonly number[] ? Float64Array[] : NonNullable<R[K]> extends string ? string[] : Float64Array };

export type Input<R> = {
  rows: Columns<R>;
  units: Record<string, string>; // column name -> manifest unit
  view: { x0: number; x1: number; y0: number; y1: number };
  lod: { msPerPx: number; pricePerPx: number };
  style: Record<string, number | boolean | string>;
  tokens: Tokens;
  zone: string; // the display zone, an IANA name: where a note states a time
  read: { from: number; to: number } | null; // UTC ms the host holds an answered read over
  name?: string; // the layer's label, its `[[ui.layers]]` row's `label`
  marks?: Mark[]; // the layer's `[[ui.layers]]` row's `marks`: `taji.marks` alone reads them
};

/** How a stock builder shapes its read: `grid` is the read's `grid=` word, a slice a chart session (under the chart's `session`) or the view's span, in place of `every`; `words` replace the binding's values. */
export type Ask = { grid?: "session" | "range"; words?: Record<string, string> };

/** A renderer: a stock one runs in the host, a custom one in the layer frame, which answers asynchronously.
 *  `append`, `ask` and `footRows` are stock only (`serveLayer` and `defineLayer` take `build` alone): `append`'s `was`, built on `i.rows`' first `from` rows at this style, view and LOD bucket,
 *  has rows `from`.. written in place; it returns the raster columns written, or null where a whole build is due. `words` are the binding's query words. */
export type Builder = {
  build(i: Input<never>): Shapes | Promise<Shapes>;
  append?(was: Shapes, i: Input<never>, from: number): { first: number; last: number } | null;
  ask?(i: { style: Input<never>["style"]; lod: Input<never>["lod"]; words: Record<string, string> }): Ask;
  footRows?(style: Input<never>["style"]): string[]; // a foot layer's text rows' names, top first: the band's height and labels before any build
};

export const MAX_INSTANCES = consts.maxLayerInstances;
export const MAX_RASTER_CELLS = 4_000_000;
export const MAX_RASTER_SIDE = 8_192;
export const NOT_RECORDED = -1;
export const OUT_OF_BOOK = -2;
export const NO_ROW = 0xffffffff;

const count = (s: Shapes) =>
  (s.rects?.x0.length ?? 0) +
  (s.circles?.x.length ?? 0) +
  (s.segments?.reduce((n, g) => n + g.x0.length, 0) ?? 0) +
  (s.labels?.reduce((n, g) => n + g.x.length, 0) ?? 0);

const thousands = (n: number) => n.toLocaleString("en-US");

/** Throws unless every array of one set has the same length. */
function sameLength(set: string, fields: Record<string, { length: number } | undefined>) {
  const present = Object.entries(fields).filter((e): e is [string, { length: number }] => e[1] !== undefined);
  const [first, ...rest] = present;
  const odd = rest.find(([, a]) => a.length !== first![1].length);
  if (odd) throw new Error(`${set}: ${odd[0]} has ${odd[1].length} entries but ${first![0]} has ${first![1].length}`);
}

/** Throws naming the cap or fault. The host runs it on every answer, whichever realm built it. */
export function checkShapes(s: Shapes, rows: Columns<unknown>): void {
  const n = count(s);
  if (n > MAX_INSTANCES) throw new Error(`layer drew ${n} instances; the cap is ${thousands(MAX_INSTANCES)} a layer`);
  const lists = Object.values(rows as Record<string, unknown>).filter((c): c is Float64Array[] =>Array.isArray(c) && c[0] instanceof Float64Array);
  const inRows = (set: string, at: Uint32Array) => {
    for (const r of at) if (r >= rows.length) throw new Error(`${set}: row ${r} is past the ${rows.length} rows served`);
  };
  const inLists = (set: string, at: Uint32Array, of: Uint32Array) => {
    let [row, room] = [-1, 0];
    at.forEach((c, i) => {
      // An empty list (a null one) states no entries, so it bounds no cell; a row stating none has room 0.
      if (of[i] !== row) {
        const stated = lists.map((l) => l[of[i]!]!.length).filter((k) => k > 0);
        [row, room] = [of[i]!, stated.length === 0 ? 0 : Math.min(...stated)];
      }
      if (c >= room) throw new Error(`${set}: cell ${c} is past the ${room} entries of row ${row}'s list`);
    });
  };
  if (s.note !== undefined && (typeof s.note !== "string" || s.note.includes("\n"))) throw new Error("note is not one line of text");
  const { rects, circles, raster } = s;
  if (rects) {
    sameLength("rects", rects);
    inRows("rects", rects.row);
    if (rects.cell) inLists("rects", rects.cell, rects.row);
  }
  if (circles) {
    sameLength("circles", circles);
    inRows("circles", circles.row);
    if (circles.cell) inLists("circles", circles.cell, circles.row);
    if (!circles.share !== !circles.rgba2) throw new Error("circles: share and rgba2 come together, or neither is given");
    for (const f of circles.share ?? []) if (!(f >= 0 && f <= 1)) throw new Error(`circles: share ${f} is outside 0 to 1`);
  }
  for (const g of s.segments ?? []) {
    const { widthPx, dash, ...arrays } = g;
    sameLength("segments", arrays);
    inRows("segments", g.row);
    if (g.cell) inLists("segments", g.cell, g.row);
    if (![1, 2, 3].includes(widthPx)) throw new Error(`segments: widthPx ${widthPx} is not 1, 2 or 3`);
  }
  for (const g of s.labels ?? []) {
    const { column, align, suffix, name, ...arrays } = g;
    if (!g.x1 !== !g.y1) throw new Error("labels: x1 and y1 come together, or neither is given");
    if (align !== undefined && align !== "start" && align !== "end") throw new Error(`labels: align ${align} is not "start" or "end"`);
    if (suffix !== undefined && (typeof suffix !== "string" || suffix.includes("\n"))) throw new Error("labels: suffix is not one line of text");
    if (name !== undefined && (typeof name !== "string" || name.includes("\n"))) throw new Error("labels: name is not one line of text");
    sameLength("labels", arrays);
    inRows("labels", g.row);
    if (!(column in rows)) throw new Error(`labels: column ${column} is not served`);
    const served = (rows as Record<string, unknown>)[column];
    // A list column is an array of `Float64Array`s; an empty array shows no kind, and its labels are empty either way.
    const kind = !Array.isArray(served) ? false : served.length > 0 ? served[0] instanceof Float64Array : undefined;
    if (kind === true && !g.cell) throw new Error(`labels: column ${column} is a list column and needs cell`);
    if (kind === false && g.cell) throw new Error(`labels: column ${column} is a scalar column, so cell is refused`);
    if (g.cell) inLists("labels", g.cell, g.row);
  }
  if (raster) {
    const cells = raster.w * raster.h;
    if (raster.w > MAX_RASTER_SIDE || raster.h > MAX_RASTER_SIDE) throw new Error(`raster is ${raster.w} by ${raster.h}; a side is at most ${thousands(MAX_RASTER_SIDE)}`);
    if (cells > MAX_RASTER_CELLS) throw new Error(`raster has ${cells} cells; the cap is ${thousands(MAX_RASTER_CELLS)} a layer`);
    if (raster.value.length !== cells) throw new Error(`raster: value has ${raster.value.length} entries but w * h is ${cells}`);
    if (raster.row.length !== raster.w) throw new Error(`raster: row has ${raster.row.length} entries but w is ${raster.w}`);
    for (const r of raster.row) if (r !== NO_ROW && r >= rows.length) throw new Error(`raster: row ${r} is past the ${rows.length} rows served`);
  }
}
