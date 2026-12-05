// The stock `taji.bubbles` builder, for a `marks` product of prints: one circle a group of prints sharing an 8 px cell, its ring split into the buyers' share and the sellers', a group touching a larger one's circle not drawn.
import { defineLayer } from "../index";

type Print = { ts_ms: number; price: number; size: number; side: number };

const CELL_PX = 8;
const R_MAX = 16;
const R_MIN = 3;
const ALPHA = 0xff; // the host rings each circle in it and fills at half of it
const GRID_PX = 32; // two radii never exceed it, so a circle's neighbours are in the 3 by 3 cells about its own
const HIDDEN = 0.6; // without `min_size`, groups under this percentile of the view's sums are not drawn

type Group = { sum: number; at: number; buy: number; sell: number };

export const bubbles = defineLayer<Print>({
  build({ rows, view, lod, style, tokens }) {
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
    // Time cell, then price cell: their product would pass 2^53.
    const cells = new Map<number, Map<number, Group>>();
    for (let i = i0; i < i1; i++) {
      const s = side?.[i] ?? 0;
      const col = Math.floor(ts[i]! / dt);
      let column = cells.get(col);
      if (!column) cells.set(col, (column = new Map()));
      const key = Math.floor(price[i]! / dp);
      let g = column.get(key);
      if (!g) column.set(key, (g = { sum: 0, at: i, buy: 0, sell: 0 }));
      g.sum += size[i]!;
      if (size[i]! > size[g.at]!) g.at = i;
      if (s > 0) g.buy += size[i]!;
      else if (s < 0) g.sell += size[i]!;
    }

    const all = [...cells.values()].flatMap((c) => [...c.values()]);
    const sums = all.map((g) => g.sum).sort((a, b) => a - b);
    const minSize = typeof style.min_size === "number" ? style.min_size : (sums[Math.floor(HIDDEN * sums.length)] ?? 0);
    const groups = all.filter((g) => g.sum >= minSize);
    const ref = typeof style.size_ref === "number" && style.size_ref > 0 ? style.size_ref : groups.reduce((m, g) => Math.max(m, g.sum), 0);
    // Area is linear in size from the smallest drawn group (R_MIN) to the reference (R_MAX).
    const radius = (sum: number) =>
      ref <= 0 ? R_MIN : ref <= minSize ? R_MAX : Math.sqrt(R_MIN ** 2 + (R_MAX ** 2 - R_MIN ** 2) * Math.min(1, Math.max(0, (sum - minSize) / (ref - minSize))));
    // Largest first (ties the lower row), a group is kept only if clear of every kept circle.
    const kept: { g: Group; x: number; y: number; r: number }[] = [];
    const grid = new Map<string, typeof kept>();
    for (const g of groups.sort((a, b) => b.sum - a.sum || a.at - b.at)) {
      const [x, y, r] = [ts[g.at]! / lod.msPerPx, price[g.at]! / lod.pricePerPx, radius(g.sum)];
      const [cx, cy] = [Math.floor(x / GRID_PX), Math.floor(y / GRID_PX)];
      let clear = true;
      for (let i = cx - 1; clear && i <= cx + 1; i++)
        for (let j = cy - 1; clear && j <= cy + 1; j++)
          clear = !grid.get(`${i},${j}`)?.some((k) => Math.hypot(k.x - x, k.y - y) < r + k.r);
      if (!clear) continue;
      const circle = { g, x, y, r };
      kept.push(circle);
      const key = `${cx},${cy}`;
      const cell = grid.get(key);
      if (cell) cell.push(circle);
      else grid.set(key, [circle]);
    }
    kept.sort((a, b) => a.g.at - b.g.at);
    const alpha = (c: number) => ((c & 0xffffff00) | ALPHA) >>> 0;
    const sided = (g: Group) => g.buy + g.sell > 0;
    return {
      circles: {
        x: Float64Array.from(kept, ({ g }) => ts[g.at]!),
        y: Float64Array.from(kept, ({ g }) => price[g.at]!),
        rPx: Float32Array.from(kept, ({ r }) => r),
        rgba: Uint32Array.from(kept, ({ g }) => alpha(sided(g) ? tokens.up : tokens.muted)),
        row: Uint32Array.from(kept, ({ g }) => g.at),
        share: Float32Array.from(kept, ({ g }) => (sided(g) ? g.buy / (g.buy + g.sell) : 1)),
        rgba2: Uint32Array.from(kept, ({ g }) => alpha(sided(g) ? tokens.down : tokens.muted)),
      },
    };
  },
});
