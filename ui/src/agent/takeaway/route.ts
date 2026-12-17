// Pure geometry over window boxes, apart from the DOM so a test can run it: a connector's path, a note's place, the toast
// stack's step off the proposal and box overlap.

/** A box in window px. */
export type Box = [x: number, y: number, w: number, h: number];
export type Point = [number, number];
const cubic = (P: Point[], t: number): Point =>
  [0, 1].map((i) => (1 - t) ** 3 * P[0]![i]! + 3 * (1 - t) ** 2 * t * P[1]![i]! + 3 * (1 - t) * t ** 2 * P[2]![i]! + t ** 3 * P[3]![i]!) as Point;
const inside = ([x, y]: Point, [bx, by, bw, bh]: Box, pad: number) => x > bx - pad && x < bx + bw + pad && y > by - pad && y < by + bh + pad;

/** A connector from the `card`'s edge nearest the `ring`, level with `row` (a y): one cubic into the ring's edge nearest
 *  that start whose curve keeps out of the card and off every box in `avoid`. Returns its start and path. */
export function route(row: number, card: Box, ring: Box, avoid: Box[]): { start: Point; d: string } {
  const [cx, , cw] = card;
  const [rx, ry, rw, rh] = ring;
  const mid = rx + rw / 2;
  const side = Math.abs(mid - (cx + cw)) <= Math.abs(mid - cx) ? 1 : -1;
  const start: Point = [side > 0 ? cx + cw : cx, row];
  // Each edge with the way out of the ring from it. A handle runs a share of the distance; its y is kept between the ends, so
  // (inside its control points' hull) the curve never dips below a start whose target is above, nor climbs over one below.
  const ends = [
    [rx, ry + rh / 2, -1, 0],
    [rx + rw, ry + rh / 2, 1, 0],
    [mid, ry + rh, 0, 1],
    [mid, ry, 0, -1],
  ].sort((a, b) => Math.hypot(a[0]! - start[0], a[1]! - start[1]) - Math.hypot(b[0]! - start[0], b[1]! - start[1]));
  const curves = ends.map(([x, y, ox, oy]): Point[] => {
    const reach = 0.4 * Math.hypot(x! - start[0], y! - start[1]);
    const [lo, hi] = [Math.min(row, y!), Math.max(row, y!)];
    return [start, [start[0] + side * reach, row], [x! + ox! * reach, Math.min(hi, Math.max(lo, y! + oy! * reach))], [x!, y!]];
  });
  const clear = (P: Point[]) =>
    Array.from({ length: 39 }, (_, i) => cubic(P, (i + 1) / 40)).every((q) => !inside(q, card, 0) && avoid.every((one) => !inside(q, one, 6)));
  const P = curves.find(clear) ?? curves[0]!;
  return { start, d: `M${P[0]}C${P[1]} ${P[2]} ${P[3]}` };
}

/** The area `a` and `b` share. */
export const overlap = ([ax, ay, aw, ah]: Box, [bx, by, bw, bh]: Box) =>
  Math.max(0, Math.min(ax + aw, bx + bw) - Math.max(ax, bx)) * Math.max(0, Math.min(ay + ah, by + bh) - Math.max(ay, by));

/** How far sideways the toast stack, its toasts' extent `stack`, moves to stand 8 px clear of `card`, the agent's proposal:
 *  0 where it already does; else to the `canvas`'s right edge, then its left, 6 px in, the first that clears; 0 where neither does. */
export function stackBeside(stack: Box, [x, y, w, h]: Box, [cx, , cw]: Box): number {
  const card: Box = [x - 8, y - 8, w + 16, h + 16];
  const [sx, sy, sw, sh] = stack;
  if (!overlap(stack, card)) return 0;
  const to = [cx + cw - 6 - sw, cx + 6].find((left) => !overlap([left, sy, sw, sh], card));
  return to === undefined ? 0 : to - sx;
}

export type NotePlace = { left: number; top: number; edge: "top" | "bottom"; caret: number };
const GAP = 12;
const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/** Where a note of `size` sits beside `ring` (a ringed anchor box) inside `canvas` inset 8 px: over a pane's top edge (start,
 *  then end), else under its bottom edge; under a level's line left of its tag, else over it. The first candidate that overlaps
 *  nothing (`obstacles`, the ring, a level's line) wins, else the least overlapped (ties: the earlier). */
export function noteAt([w, h]: [w: number, h: number], ring: Box, level: boolean, canvas: Box, obstacles: Box[]): NotePlace {
  const [rx, ry, rw, rh] = ring;
  const [cx, cy, cw, ch] = canvas;
  const line = ry + rh / 2;
  const over = ry - GAP - h;
  const under = ry + rh + GAP;
  const candidates: [left: number, top: number, edge: NotePlace["edge"]][] = level
    ? [
        [rx - 12 - w, line + GAP, "top"],
        [rx - 12 - w, line - GAP - h, "bottom"],
      ]
    : [
        [rx + 16, over, "bottom"],
        [rx + rw - 16 - w, over, "bottom"],
        [rx + 16, under, "top"],
        [rx + rw - 16 - w, under, "top"],
      ];
  const avoid = [...obstacles, ring, ...(level ? [[cx, line - 6, rx - cx, 12] as Box] : [])];
  let best: { place: NotePlace; score: number } | null = null;
  for (const [l, t, edge] of candidates) {
    const left = clamp(l, cx + 8, cx + cw - 8 - w);
    const top = clamp(t, cy + 8, cy + ch - 8 - h);
    const score = avoid.reduce((sum, one) => sum + overlap([left, top, w, h], one), 0);
    if (best === null || score < best.score) best = { place: { left, top, edge, caret: clamp((level ? rx - 40 : rx + 40) - left, 16, w - 16) }, score };
    if (score === 0) break;
  }
  return best!.place;
}
