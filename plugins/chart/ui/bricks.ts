// How the brick styles draw the kernel's rows (`get/bars?style=`, `/ws/market`'s
// styled frames): Kagi's lines, point & figure's figures, and a time's brick.
// Pure. Each brick's `t` is the start of the time bar that last changed it, so
// times never decrease but can repeat.
import type { Row } from "@taji/plugin";
import { indexAt } from "./objects";

/** A brick with its own direction: a one-box point & figure column has none in its prices. */
/** `back`: point & figure's one-step-back figure, opposite `up`, at that level. */
export type Column = Row & { up: boolean; back?: number };

/** Segments `[i0, p0, i1, p1]` in the brick colours. */
export type Strokes = { up: number[][]; down: number[][] };

/**
 * Kagi's lines: each column's riser and the step into it, in the up colour (yang) once a rise passes
 * the last shoulder, in its down colour (yin) once a fall breaks the last waist; a column changes colour there.
 */
export function kagiStrokes(columns: Column[]): Strokes {
  const out: Strokes = { up: [], down: [] };
  let yang = columns[0]?.up ?? true;
  let shoulder = -Infinity;
  let waist = Infinity;
  columns.forEach((one, i) => {
    if (i > 0) (yang ? out.up : out.down).push([i - 1, one.o, i, one.o]);
    const turn = one.up ? (!yang && one.c > shoulder && one.o < shoulder ? shoulder : null) : yang && one.c < waist && one.o > waist ? waist : null;
    if (turn === null) (yang ? out.up : out.down).push([i, one.o, i, one.c]);
    else {
      (yang ? out.up : out.down).push([i, one.o, i, turn]);
      yang = !yang;
      (yang ? out.up : out.down).push([i, turn, i, one.c]);
    }
    if (one.up) shoulder = one.c;
    else waist = one.c;
  });
  return out;
}

/** Point & figure's marks: an X per box of a rising column, an O (a 12-sided ring) per box of a falling one. */
export function figureStrokes(columns: Column[], box: number): Strokes {
  const out: Strokes = { up: [], down: [] };
  const [w, hh] = [0.32, box * 0.42];
  const figure = (i: number, at: number, x: boolean) => {
    if (x) return void out.up.push([i - w, at - hh, i + w, at + hh], [i - w, at + hh, i + w, at - hh]);
    for (let s = 0; s < 12; s++) {
      const [a, b] = [(s / 12) * 2 * Math.PI, ((s + 1) / 12) * 2 * Math.PI];
      out.down.push([i + w * Math.cos(a), at + hh * Math.sin(a), i + w * Math.cos(b), at + hh * Math.sin(b)]);
    }
  };
  columns.forEach((one, i) => {
    const n = Math.round(Math.abs(one.c - one.o) / box);
    for (let k = 0; k <= n; k++) figure(i, Math.min(one.o, one.c) + k * box, one.up);
    if (one.back !== undefined) figure(i, one.back, !one.up);
  });
  return out;
}

/** A time's brick: the first at or after it; off either end, `indexAt`'s spacing. */
export function brickAt(bricks: Row[], time: number): number {
  if (bricks.length < 2 || time <= bricks[0]!.t || time > bricks.at(-1)!.t) return indexAt(bricks, time);
  let [low, high] = [0, bricks.length - 1];
  while (low < high) {
    const mid = (low + high) >> 1;
    if (bricks[mid]!.t >= time) high = mid;
    else low = mid + 1;
  }
  return low;
}
