// What `Chart` draws of a pane's `Shapes`, as pure functions: the tiles and label stacks inside the plot, each stack's
// size, the rect an arrow key moves to and where the tooltip sits.
import { checkShapes, type Columns, type Shapes } from "../layer/contract";
import { cellText, type Unit } from "../layer/tip";

export type Box = { x0: number; y0: number; x1: number; y1: number };
/** A column's unit, and with `signed` a `+` on a positive cell. */
export type Units<R> = Partial<Record<keyof R & string, Unit | { unit: Unit; signed: true }>>;
export type Tile = Box & { row: number; rgba: number };
/** A label drawn: a boxed stack at `px` (its first line the bolder), or with `start` one line from the box's left edge, clipped by the sheet. */
export type Block = Box & { lines: string[]; px: number | null; start: boolean };

const MAX_RECTS = 5_000;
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

/** The tiles and label stacks of `s` that meet a plot of `size`, each label's cell printed by its column's unit. Throws
 *  `checkShapes`' fault, or what `Chart` refuses to draw. */
export function plotOf<R>(s: Shapes, rows: Columns<R>, units: Units<R>, size: { w: number; h: number }, price: (v: number) => string): { tiles: Tile[]; labels: Block[] } {
  checkShapes(s, rows as Columns<unknown>);
  const what = waiting(s);
  if (what) throw new Error(`Chart draws up to 5,000 rects and their labels; ${what} waits for its GPU backend`);
  const meets = (b: Box) => b.x0 < size.w && b.x1 > 0 && b.y0 < size.h && b.y1 > 0;

  const tiles: Tile[] = [];
  const r = s.rects;
  for (let i = 0; r && i < r.row.length; i++) {
    const tile = { x0: r.x0[i]!, y0: r.y0[i]!, x1: r.x1[i]!, y1: r.y1[i]!, row: r.row[i]!, rgba: r.rgba[i]! };
    if (meets(tile)) tiles.push(tile);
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
  return { tiles, labels: [...starts, ...boxed].filter((b) => (b.x1 > b.x0 ? meets(b) : b.x0 >= 0 && b.x0 < size.w && b.y0 >= 0 && b.y0 < size.h)) };
}
