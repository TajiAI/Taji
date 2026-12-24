// What `Chart` draws of a pane's `Shapes`, as pure functions: the tiles (rects and scatter points), the marks' paths and
// the label stacks inside the plot, each stack's size, the tile an arrow key moves to and where the tooltip sits.
import { checkShapes, type Columns, type Shapes } from "../layer/contract";
import { cssOf } from "../layer/rows";
import { cellText, type Unit } from "../layer/tip";

export type Box = { x0: number; y0: number; x1: number; y1: number };
/** A column's unit, and with `signed` a `+` on a positive cell. */
export type Units<R> = Partial<Record<keyof R & string, Unit | { unit: Unit; signed: true }>>;
/** A rect, or with `dot` a scatter point, boxed by its radius. */
export type Tile = Box & { row: number; rgba: number; dot?: true };
/** The marks `Chart` draws over the plot: pixels, `points`, `upper` and `lower` interleaved `x, y`, colours `0xRRGGBBAA` (an area's `stroke` the colour of its top edge). A non-finite pair is a gap. */
export type Marks = {
  lines?: { points: Float64Array; rgba: number; width?: number; dashed?: boolean; label?: string }[];
  areas?: { points: Float64Array; baseline: number; rgba: number; stroke?: number; label?: string }[];
  bands?: { upper: Float64Array; lower: Float64Array; rgba: number; label?: string }[];
  scatter?: { x: Float64Array; y: Float64Array; r?: Float64Array; rgba: Uint32Array; row: Uint32Array };
};
export type ChartShapes = Shapes & Marks;
/** One `<path>` of a mark: filled, or stroked at `width`. */
export type Path = { d: string; fill?: string; stroke?: string; width?: number; dashed?: boolean; label?: string };
/** A label drawn: a boxed stack at `px` (its first line the bolder), or with `start` one line from the box's left edge, clipped by the sheet. */
export type Block = Box & { lines: string[]; px: number | null; start: boolean };

const MAX_RECTS = 5_000;
/** The points of lines, areas, bands and scatter one chart draws. */
export const MAX_POINTS = 10_000;
const DOT_RADIUS = 4;
const SIZES = [22, 16, 12, 10];

/** The largest size at which `lines` fit a `w` by `h` box, a character 0.62 of the size wide and a line 1.25 high, inside 3 px a side and 2 above and below; else the stack less its last line; null where the first line fits at no size. */
export function fit(lines: readonly string[], w: number, h: number): { px: number; lines: string[] } | null {
  for (let n = lines.length; n > 0; n--) {
    const stack = lines.slice(0, n);
    const longest = Math.max(...stack.map((line) => line.length));
    const px = SIZES.find((px) => longest * 0.62 * px <= w - 6 && n * 1.25 * px <= h - 4);
    if (px !== undefined) return { px, lines: stack };
  }
  return null;
}

const TOLERANCE = 0.5;

/** The tile an arrow key moves to from `tiles[from]`, -1 where none lies that way: of those whose near edge is past this one's
 *  far edge, one overlapping it across the axis at the smallest gap (ties by the nearer centre), else the least gap plus
 *  twice the centres' offset across the axis (modern-web-guidance "spatial-navigation"). */
export function nearest(tiles: readonly Box[], from: number, dir: "left" | "right" | "up" | "down"): number {
  const along = dir === "left" || dir === "right";
  const ahead = dir === "right" || dir === "down";
  const span = (b: Box) => (along ? [b.x0, b.x1, b.y0, b.y1] : [b.y0, b.y1, b.x0, b.x1]) as [number, number, number, number];
  const [a0, a1, p0, p1] = span(tiles[from]!);
  let best = { at: -1, aligned: false, score: Infinity, offset: Infinity };
  tiles.forEach((tile, at) => {
    if (at === from) return;
    const [b0, b1, q0, q1] = span(tile);
    const gap = ahead ? b0 - a1 : a0 - b1;
    if (gap < -TOLERANCE) return;
    const offset = Math.abs(q0 + q1 - p0 - p1) / 2;
    const aligned = q0 < p1 && q1 > p0;
    const score = Math.max(0, gap) + (aligned ? 0 : 2 * offset);
    if (aligned !== best.aligned ? aligned : score < best.score || (score === best.score && offset < best.offset)) best = { at, aligned, score, offset };
  });
  return best.at;
}

/** The scatter point a key moves to from `tiles[from]`, -1 past the last: left and right walk the points in x order, up
 *  and down in y order, so every point is reached, one inside a rect or under another too; `first` and `last` are the ends across. */
export function step(tiles: readonly Tile[], from: number, dir: "left" | "right" | "up" | "down" | "first" | "last"): number {
  const across = dir !== "up" && dir !== "down";
  const key = (t: Tile) => (across ? [t.x0 + t.x1, t.y0 + t.y1] : [t.y0 + t.y1, t.x0 + t.x1]) as [number, number];
  const order = tiles.flatMap((t, at) => (t.dot ? [at] : [])).sort((a, b) => key(tiles[a]!)[0] - key(tiles[b]!)[0] || key(tiles[a]!)[1] - key(tiles[b]!)[1] || a - b);
  if (dir === "first" || dir === "last") return order.at(dir === "first" ? 0 : -1)!;
  return order[order.indexOf(from) + (dir === "right" || dir === "down" ? 1 : -1)] ?? -1;
}

const clamp = (v: number, hi: number) => Math.min(Math.max(v, 0), Math.max(hi, 0));

/** The tooltip's top left: 12 px right of and below `box` (the pointer, a point), or `beside` it top-aligned; on the other side where it would leave the plot, then held inside it. */
export function placeTip(box: Box, tip: { w: number; h: number }, plot: { w: number; h: number }, beside: boolean): { x: number; y: number } {
  const x = box.x1 + 12 + tip.w <= plot.w ? box.x1 + 12 : box.x0 - 12 - tip.w;
  const y = beside ? box.y0 : box.y1 + 12 + tip.h <= plot.h ? box.y1 + 12 : box.y0 - 12 - tip.h;
  return { x: clamp(x, plot.w - tip.w), y: clamp(y, plot.h - tip.h) };
}

/** What `Chart` cannot draw in `s`, or null. */
function waiting(s: Shapes): string | null {
  const rects = s.rects?.row.length ?? 0;
  const what = [s.circles && "circles", s.segments?.length && "segments", s.raster && "a raster", rects > MAX_RECTS && `${rects.toLocaleString("en-US")} rects`].filter(Boolean);
  return what.length ? what.join(", ") : null;
}

type Point = [x: number, y: number];

/** The unbroken stretches of interleaved `points`, split where `also` (a band's other edge) or the pair itself is not finite. */
function runs(points: Float64Array, also: Float64Array = points): Point[][] {
  const out: Point[][] = [[]];
  for (let i = 0; i < points.length; i += 2) {
    if ([points[i], points[i + 1], also[i], also[i + 1]].every(Number.isFinite)) out.at(-1)!.push([points[i]!, points[i + 1]!]);
    else out.push([]);
  }
  return out.filter((run) => run.length > 0);
}

const through = (run: Point[]) => run.map(([x, y], i) => `${i ? "L" : "M"}${x} ${y}`).join("");
// A lone point draws as its round cap.
const stroked = (points: Float64Array) => runs(points).map((run) => through(run) + (run.length === 1 ? "h0" : "")).join("");

/** `s`'s bands, areas and lines as paths, back to front. Throws on a set past `MAX_POINTS`, uneven or unpaired. */
function pathsOf({ lines = [], areas = [], bands = [], scatter }: Marks): Path[] {
  const pairs = [...lines.map((l) => l.points), ...areas.map((a) => a.points), ...bands.flatMap((b) => [b.upper, b.lower])];
  const n = pairs.reduce((sum, p) => sum + p.length / 2, scatter?.row.length ?? 0);
  if (n > MAX_POINTS) throw new Error(`Chart draws up to 10,000 points of lines, areas, bands and scatter; got ${Math.ceil(n).toLocaleString("en-US")}`);
  const odd = pairs.find((p) => p.length % 2);
  if (odd) throw new Error(`Chart reads x, y pairs; a mark holds ${odd.length} numbers`);

  const paths: Path[] = [];
  for (const { upper, lower, rgba, label } of bands) {
    if (upper.length !== lower.length) throw new Error(`bands: upper has ${upper.length / 2} points but lower has ${lower.length / 2}`);
    const under = runs(lower, upper);
    const d = runs(upper, lower).map((run, i) => `${through(run)}L${[...under[i]!].reverse().map((p) => p.join(" ")).join("L")}Z`);
    paths.push({ d: d.join(""), fill: cssOf(rgba), label });
  }
  for (const { points, baseline, rgba, stroke, label } of areas) {
    if (!Number.isFinite(baseline)) throw new Error(`areas: baseline ${baseline} is not a pixel`);
    const d = runs(points).map((run) => `${through(run)}L${run.at(-1)![0]} ${baseline}L${run[0]![0]} ${baseline}Z`);
    paths.push({ d: d.join(""), fill: cssOf(rgba), label });
    if (stroke !== undefined) paths.push({ d: stroked(points), stroke: cssOf(stroke), width: 1.5 });
  }
  for (const { points, rgba, width = 1.5, dashed, label } of lines) paths.push({ d: stroked(points), stroke: cssOf(rgba), width, dashed, label });
  return paths.filter((path) => path.d);
}

/** The tiles, paths and label stacks of `s` that meet a plot of `size`, each label's cell printed by its column's unit. Throws
 *  `checkShapes`' fault, or what `Chart` refuses to draw. */
export function plotOf<R>(s: ChartShapes, rows: Columns<R>, units: Units<R>, size: { w: number; h: number }, price: (v: number) => string): { tiles: Tile[]; paths: Path[]; labels: Block[] } {
  checkShapes(s, rows as Columns<unknown>);
  const what = waiting(s);
  if (what) throw new Error(`Chart draws up to 5,000 rects and their labels; ${what} waits for its GPU backend`);
  const meets = (b: Box) => b.x0 < size.w && b.x1 > 0 && b.y0 < size.h && b.y1 > 0;
  const paths = pathsOf(s);

  const tiles: Tile[] = [];
  const r = s.rects;
  for (let i = 0; r && i < r.row.length; i++) {
    const tile = { x0: r.x0[i]!, y0: r.y0[i]!, x1: r.x1[i]!, y1: r.y1[i]!, row: r.row[i]!, rgba: r.rgba[i]! };
    if (meets(tile)) tiles.push(tile);
  }
  const p = s.scatter;
  if (p) {
    const odd = Object.entries(p).find(([, a]) => a && a.length !== p.row.length);
    if (odd) throw new Error(`scatter: ${odd[0]} has ${odd[1]!.length} entries but row has ${p.row.length}`);
  }
  for (let i = 0; p && i < p.row.length; i++) {
    const row = p.row[i]!;
    if (row >= rows.length) throw new Error(`scatter: row ${row} is past the ${rows.length} rows served`);
    const [x, y, radius] = [p.x[i]!, p.y[i]!, p.r?.[i] ?? DOT_RADIUS];
    const tile: Tile = { x0: x - radius, y0: y - radius, x1: x + radius, y1: y + radius, row, rgba: p.rgba[i]!, dot: true };
    if (radius > 0 && meets(tile)) tiles.push(tile);
  }

  const cells = rows as unknown as Record<string, ArrayLike<number | string>>;
  const text = (column: string, row: number) => {
    const unit = units[column as keyof R & string];
    return typeof unit === "object" ? cellText(cells[column]![row]!, unit.unit, price, true) : cellText(cells[column]![row]!, unit, price);
  };
  const starts: Block[] = [];
  const stacks = new Map<string, Box & { lines: string[] }>();
  for (const set of s.labels ?? []) {
    for (let i = 0; i < set.row.length; i++) {
      const box = { x0: set.x[i]!, y0: set.y[i]!, x1: set.x1?.[i] ?? set.x[i]!, y1: set.y1?.[i] ?? set.y[i]! };
      const line = text(set.column, set.row[i]!);
      if (set.align === "start" || !set.x1) starts.push({ ...box, lines: [line], px: null, start: true });
      else {
        const key = `${box.x0},${box.y0},${box.x1},${box.y1}`;
        if (!stacks.has(key)) stacks.set(key, { ...box, lines: [] });
        stacks.get(key)!.lines.push(line);
      }
    }
  }
  const boxed = [...stacks.values()].flatMap((stack): Block[] => {
    const fits = fit(stack.lines, stack.x1 - stack.x0, stack.y1 - stack.y0);
    return fits ? [{ ...stack, ...fits, start: false }] : [];
  });
  return { tiles, paths, labels: [...starts, ...boxed].filter((b) => (b.x1 > b.x0 ? meets(b) : b.x0 >= 0 && b.x0 < size.w && b.y0 >= 0 && b.y0 < size.h)) };
}
