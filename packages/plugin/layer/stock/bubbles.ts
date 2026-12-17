// The stock `taji.bubbles` builder, for a `marks` product of prints: one disc a group of prints sharing an 8 px cell, at its size-weighted time and price, a pie of the buyers' share and the sellers'; discs whose centres nearly coincide are one disc.
// `labels` prints each drawn disc's largest `size` above it from its left edge, after the layer's name: a mark on a level line keeps its figure off that level's line and plate; `span` names a price column a 2 px segment runs from to the disc's centre.
import type { Shapes } from "../contract";
import { defineLayer } from "../index";
import { toneOf } from "../rows";

type Print = { ts_ms: number; price: number; size: number; side: number };

const CELL_PX = 8;
const R_MIN = 4;
const R_MAX: [number, number, number] = [0.06, 14, 24]; // a share of the plot's height, clamped
const ALPHA = 0xd9; // 0.85: the heatmap shows through a disc
const NEAR = 1 / 3; // discs merge when their centres are within this share of the smaller radius
const GRID_PX = 48; // two radii never exceed it, so a disc's neighbours are in the 3 by 3 cells about its own
const HIDDEN = 0.6; // with no `min_size`, groups under this percentile of the view's sums are not drawn
const LABEL_W_PX = 64;
const CHAR_PX = 7; // a 12 px glyph's width at most: the box widens this much a character of the name
const LABEL_H_PX = 14;

type Group = { sum: number; at: number; buy: number; sell: number; t: number; p: number };
type Disc = Group & { x: number; y: number; r: number; cell: string };

export const bubbles = defineLayer<Print>({
  build({ rows, view, lod, style, tokens, name }) {
    const [ts, price, size] = [rows.ts_ms, rows.price, rows.size];
    // Rows run in time: only the view's are grouped, so a print pushed onto a day costs the view, not the day.
    const first = (t: number) => {
      let [lo, hi] = [0, rows.length];
      while (lo < hi) {
        const mid = (lo + hi) >>> 1;
        if (ts[mid]! < t) lo = mid + 1;
        else hi = mid;
      }
      return lo;
    };
    const [i0, i1] = [first(view.x0), first(view.x1 + 1)];
    const side = rows.side as Float64Array | undefined;
    const [dt, dp] = [CELL_PX * lod.msPerPx, CELL_PX * lod.pricePerPx];
    // Time cell, then price cell: their product would pass 2^53. `t` and `p` sum size-weighted times and prices.
    const cells = new Map<number, Map<number, Group>>();
    for (let i = i0; i < i1; i++) {
      const s = side?.[i] ?? 0;
      const col = Math.floor(ts[i]! / dt);
      let column = cells.get(col);
      if (!column) cells.set(col, (column = new Map()));
      const key = Math.floor(price[i]! / dp);
      let g = column.get(key);
      if (!g) column.set(key, (g = { sum: 0, at: i, buy: 0, sell: 0, t: 0, p: 0 }));
      g.sum += size[i]!;
      g.t += size[i]! * ts[i]!;
      g.p += size[i]! * price[i]!;
      if (size[i]! > size[g.at]!) g.at = i;
      if (s > 0) g.buy += size[i]!;
      else if (s < 0) g.sell += size[i]!;
    }

    const all = [...cells.values()].flatMap((c) => [...c.values()]);
    const sums = all.map((g) => g.sum).sort((a, b) => a - b);
    const minSize = typeof style.min_size === "number" ? style.min_size : (sums[Math.floor(HIDDEN * sums.length)] ?? 0);
    const groups = all.filter((g) => g.sum >= minSize);
    const fixed = typeof style.size_ref === "number" && style.size_ref > 0;
    let ref = fixed ? (style.size_ref as number) : groups.reduce((m, g) => Math.max(m, g.sum), 0);
    // A build's view is the plot widened by its own height each way (the host's `widened`): the plot is a third of it.
    const rMax = Math.min(R_MAX[2], Math.max(R_MAX[1], R_MAX[0] * ((view.y1 - view.y0) / 3 / lod.pricePerPx)));
    // Area is in proportion to size, the reference's rMax, never under R_MIN: a print four times another's reads four times its area.
    const radius = (sum: number) => (ref <= 0 ? R_MIN : Math.max(R_MIN, rMax * Math.sqrt(Math.min(1, sum / ref))));
    const grid = new Map<string, Set<Disc>>();
    const centre = (d: Group): [number, number] => (d.sum > 0 ? [d.t / d.sum, d.p / d.sum] : [ts[d.at]!, price[d.at]!]);
    const place = (d: Disc) => {
      const [t, p] = centre(d);
      [d.x, d.y, d.r] = [t / lod.msPerPx, p / lod.pricePerPx, radius(d.sum)];
      d.cell = `${Math.floor(d.x / GRID_PX)},${Math.floor(d.y / GRID_PX)}`;
      const cell = grid.get(d.cell);
      if (cell) cell.add(d);
      else grid.set(d.cell, new Set([d]));
    };
    const near = (d: Disc) => {
      const [cx, cy] = d.cell.split(",").map(Number) as [number, number];
      let hit: Disc | null = null;
      for (let i = cx - 1; i <= cx + 1; i++)
        for (let j = cy - 1; j <= cy + 1; j++)
          for (const k of grid.get(`${i},${j}`) ?? [])
            if (k !== d && Math.hypot(k.x - d.x, k.y - d.y) < NEAR * Math.min(d.r, k.r) && (!hit || k.sum > hit.sum)) hit = k;
      return hit;
    };
    // Largest first (ties the lower row): a group whose centre nearly meets a placed disc's joins the larger of the two, which moves to
    // their size-weighted centre and grows, and is checked again until it meets none. Discs further apart overlap.
    for (const g of groups.sort((a, b) => b.sum - a.sum || a.at - b.at)) {
      let d: Disc = { ...g, x: 0, y: 0, r: 0, cell: "" };
      place(d);
      for (let hit = near(d); hit; hit = near(d)) {
        const [big, small] = hit.sum >= d.sum ? [hit, d] : [d, hit];
        for (const one of [big, small]) grid.get(one.cell)!.delete(one);
        if (size[small.at]! > size[big.at]!) big.at = small.at;
        for (const k of ["sum", "buy", "sell", "t", "p"] as const) big[k] += small[k];
        place(big);
        d = big;
      }
    }
    const kept = [...grid.values()].flatMap((cell) => [...cell]).sort((a, b) => a.at - b.at);
    // Without `size_ref`, the largest disc drawn is full size, not the largest group before merging: merged discs keep their
    // differences in size.
    if (!fixed) {
      ref = kept.reduce((m, d) => Math.max(m, d.sum), 0);
      for (const d of kept) d.r = radius(d.sum);
    }
    const alpha = (c: number) => ((c & 0xffffff00) | ALPHA) >>> 0;
    const ink = (key: "up" | "down") => toneOf(style, tokens, key);
    const sided = (g: Group) => g.buy + g.sell > 0;
    const shapes: Shapes = {
      circles: {
        x: Float64Array.from(kept, (d) => centre(d)[0]),
        y: Float64Array.from(kept, (d) => centre(d)[1]),
        rPx: Float32Array.from(kept, (d) => d.r),
        rgba: Uint32Array.from(kept, (d) => alpha(sided(d) ? ink("up") : tokens.muted)),
        row: Uint32Array.from(kept, (d) => d.at),
        share: Float32Array.from(kept, (d) => (sided(d) ? d.buy / (d.buy + d.sell) : 1)),
        rgba2: Uint32Array.from(kept, (d) => alpha(sided(d) ? ink("down") : tokens.muted)),
      },
    };
    if (style.labels === true) {
      const lead = name ? `${name} ` : undefined;
      const wide = (LABEL_W_PX + CHAR_PX * (lead?.length ?? 0)) * lod.msPerPx;
      const x = Float64Array.from(kept, (d) => centre(d)[0] - d.r * lod.msPerPx);
      const y = Float64Array.from(kept, (d) => centre(d)[1] + d.r * lod.pricePerPx);
      shapes.labels = [
        {
          x,
          x1: x.map((v) => v + wide),
          y,
          y1: y.map((v) => v + LABEL_H_PX * lod.pricePerPx),
          row: Uint32Array.from(kept, (d) => d.at),
          column: "size",
          align: "start",
          ...(lead && { name: lead }),
        },
      ];
    }
    const from = typeof style.span === "string" ? (rows as unknown as Record<string, Float64Array | undefined>)[style.span] : undefined;
    if (from) {
      const spans = kept.filter((d) => !Number.isNaN(from[d.at]!));
      const at = Float64Array.from(spans, (d) => centre(d)[0]);
      shapes.segments = [
        {
          x0: at,
          x1: at.slice(),
          y0: Float64Array.from(spans, (d) => from[d.at]!),
          y1: Float64Array.from(spans, (d) => centre(d)[1]),
          rgba: Uint32Array.from(spans, (d) => (!sided(d) ? tokens.muted : d.buy >= d.sell ? ink("up") : ink("down"))),
          row: Uint32Array.from(spans, (d) => d.at),
          widthPx: 2,
        },
      ];
    }
    return shapes;
  },
});
