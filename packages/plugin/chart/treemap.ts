// A squarified treemap (Bruls, Huizing, van Wijk, "Squarified Treemaps", 2000), following d3-hierarchy's `squarifyRatio`
// (https://github.com/d3/d3-hierarchy/blob/main/src/treemap/squarify.js, ISC) with its slice and dice.
import type { Columns, Shapes } from "../layer/contract";
import { stepped, type PlotTokens } from "./stepped";

type Box = { x0: number; y0: number; x1: number; y1: number };
type Item = { size: number; at: number };

const PHI = (1 + Math.sqrt(5)) / 2; // squarify.js line 4, d3's target aspect: wide tiles hold their words better than square ones

/** `items`, largest first and each above 0, tiled in `box`, boxes in item order. A row of items grows while its worst aspect ratio does not worsen (squarify.js 28-43). */
function squarify(items: Item[], box: Box): Box[] {
  const out: Box[] = [];
  let { x0, y0 } = box;
  const { x1, y1 } = box;
  let value = items.reduce((sum, i) => sum + i.size, 0);
  for (let i0 = 0; i0 < items.length; ) {
    const [dx, dy] = [x1 - x0, y1 - y0];
    const alpha = Math.max(dy / dx, dx / dy) / (value * PHI);
    let [sum, hi, lo, i1] = [items[i0]!.size, items[i0]!.size, items[i0]!.size, i0 + 1];
    let worst = Math.max(hi / (sum * sum * alpha), (sum * sum * alpha) / lo);
    for (; i1 < items.length; i1++) {
      const s = items[i1]!.size;
      const beta = (sum + s) * (sum + s) * alpha;
      const next = Math.max(Math.max(hi, s) / beta, beta / Math.min(lo, s));
      if (next > worst) break;
      [sum, hi, lo, worst] = [sum + s, Math.max(hi, s), Math.min(lo, s), next];
    }
    const row = items.slice(i0, i1);
    // The row runs along the box's longer side (squarify.js 46-48): across a tall box (dice), down a wide one (slice).
    if (dx < dy) {
      const bottom = i1 === items.length ? y1 : y0 + (dy * sum) / value;
      let x = x0;
      for (const item of row) out.push({ x0: x, x1: (x += (dx * item.size) / sum), y0, y1: bottom });
      y0 = bottom;
    } else {
      const right = i1 === items.length ? x1 : x0 + (dx * sum) / value;
      let y = y0;
      for (const item of row) out.push({ x0, x1: right, y0: y, y1: (y += (dy * item.size) / sum) });
      x0 = right;
    }
    value -= sum;
    i0 = i1;
  }
  return out;
}

const bySize = (a: Item, b: Item) => b.size - a.size || a.at - b.at;

/** Rows tiled by `size`, grouped under header strips by `group`, coloured by `colour` through `stepped`; `labels` are boxed over each tile. A row whose size is not above 0 (or is `NaN`) draws nothing. */
export function treemap<R>(
  rows: Columns<R>,
  opts: { size: keyof R & string; group?: keyof R & string; colour?: keyof R & string; step?: number; labels?: readonly (keyof R & string)[]; header?: number; gap?: number },
  size: { w: number; h: number },
  tokens: PlotTokens,
): Shapes {
  if (!(size.w > 0 && size.h > 0)) return {};
  const [header, half, step] = [opts.header ?? 18, (opts.gap ?? 1) / 2, opts.step ?? 1];
  const column = rows as unknown as Record<string, Float64Array & string[]>;
  const sizes = column[opts.size]!;
  const names = opts.group ? column[opts.group]! : undefined;

  const groups = new Map<string, Item[]>();
  for (let at = 0; at < rows.length; at++) {
    if (!(sizes[at]! > 0)) continue;
    const name = names?.[at] ?? "";
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name)!.push({ size: sizes[at]!, at });
  }
  const ordered = [...groups]
    .map(([name, items]) => ({ name, items: items.sort(bySize), size: items.reduce((sum, i) => sum + i.size, 0) }))
    .sort((a, b) => b.size - a.size || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  const boxes = squarify(
    ordered.map((g, at) => ({ size: g.size, at })),
    { x0: 0, y0: 0, x1: size.w, y1: size.h },
  );

  const tiles: { box: Box; row: number }[] = [];
  const strips: { box: Box; row: number }[] = [];
  ordered.forEach((g, i) => {
    const box = boxes[i]!;
    const strip = names && box.y1 - box.y0 >= header + 8 ? header : 0;
    if (strip) strips.push({ box: { ...box, y1: box.y0 + strip }, row: g.items[0]!.at });
    const inner = squarify(g.items, { ...box, y0: box.y0 + strip });
    g.items.forEach((item, k) => {
      const b = inner[k]!;
      const [ix, iy] = [Math.min(half, (b.x1 - b.x0) / 2), Math.min(half, (b.y1 - b.y0) / 2)];
      tiles.push({ box: { x0: b.x0 + ix, y0: b.y0 + iy, x1: b.x1 - ix, y1: b.y1 - iy }, row: item.at });
    });
  });

  const field = (list: { box: Box }[], key: keyof Box) => Float64Array.from(list, (t) => t.box[key]);
  const colour = opts.colour ? column[opts.colour]! : undefined;
  const [x0, x1, y0, y1, row] = [field(tiles, "x0"), field(tiles, "x1"), field(tiles, "y0"), field(tiles, "y1"), Uint32Array.from(tiles, (t) => t.row)];
  const boxed = (column: string) => ({ x: x0, y: y0, x1, y1, row, column });
  const shapes: Shapes = {
    rects: { x0, x1, y0, y1, row, rgba: Uint32Array.from(tiles, (t) => (colour ? stepped(colour[t.row]!, step, tokens) : tokens.surface2)) },
    labels: [
      ...(opts.group && strips.length ? [{ x: field(strips, "x0"), y: field(strips, "y0"), x1: field(strips, "x1"), y1: field(strips, "y1"), row: Uint32Array.from(strips, (s) => s.row), column: opts.group, align: "start" as const }] : []),
      ...(opts.labels ?? []).map(boxed),
    ],
  };
  if (tiles.length < rows.length) shapes.note = `${tiles.length} of ${rows.length} sized`;
  return shapes;
}
