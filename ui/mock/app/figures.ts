// The kernel's chart figures for the fake kernel: the brick box, Heikin Ashi and the brick styles' rows
// (`get/bars?style=`, `/ws/market`'s styled frames), the volume profile (`chart/profile`) and the computed drawings'
// figures (`chart/drawings/values`).
import type { Row } from "@taji/plugin";

/** A brick style's row as the kernel's styled schema carries it. */
export type Brick = Row & { n: number; up: boolean; back?: number };
/** Point & figure's and Kagi's column, and Line break's line: its direction beside the prices. */
type Column = Row & { up: boolean; back?: number };

const ATR = 14;
/**
 * The most bricks, range bars or point & figure figures a pane builds; past it the builder answers null. Bounds the
 * build's time and memory: box 1 on 20k BTC 1m bars made 380k Renko bricks and 1.17M range bars.
 */
export const MAX_BRICKS = 50_000;

/** A box on the tick, never below one tick; with no tick, at 2 significant figures. */
export function snapBox(box: number, tick: number | null): number {
  if (tick === null || tick <= 0) return Number(box.toPrecision(2));
  const places = (String(tick).split(".")[1] ?? "").length;
  return Number((Math.max(1, Math.round(box / tick)) * tick).toFixed(places));
}

/**
 * Wilder's ATR(14) over the bars, rounded as `roundBox`; 0 with no bars. it is taken off daily bars at every
 * interval, so the pane passes daily rows where it has them.
 */
export function boxOf(rows: Row[], tick: number | null): number {
  if (rows.length === 0) return 0;
  const tr = rows.map((r, i) => (i === 0 ? r.h - r.l : Math.max(r.h - r.l, Math.abs(r.h - rows[i - 1]!.c), Math.abs(r.l - rows[i - 1]!.c))));
  const seed = tr.slice(0, ATR);
  let atr = seed.reduce((a, b) => a + b, 0) / seed.length;
  for (let i = ATR; i < tr.length; i++) atr = (atr * (ATR - 1) + tr[i]!) / ATR;
  return atr > 0 ? roundBox(atr, tick) : snapBox(tick ?? rows[0]!.c / 100, tick);
}

/**
 * A computed box (ATR, Percentage LTP) rounded: to a multiple of half its decade (6.6 → 6.5,
 * 0.43 → 0.45, 2,380 → 2,500; 1% of 778 → 8), then to the tick.
 */
export function roundBox(box: number, tick: number | null): number {
  const half = 10 ** Math.floor(Math.log10(box)) / 2;
  return snapBox(Number((Math.max(1, Math.round(box / half)) * half).toPrecision(12)), tick);
}

/** Traditional Renko on closes: a brick per box moved, two boxes from the last brick's far edge to reverse. */
export function renko(rows: Row[], box: number): Row[] | null {
  const out: Row[] = [];
  if (!(box > 0) || rows.length === 0) return out;
  const base = Math.floor(rows[0]!.c / box) * box;
  const eps = box * 1e-9;
  const at = (k: number) => base + k * box;
  // The last brick spans levels `bottom`..`top`; before the first, both are the base.
  let [bottom, top] = [0, 0];
  let v = 0;
  for (const r of rows) {
    v += r.v;
    const made = out.length;
    while (r.c >= at(top + 1) - eps) {
      out.push({ t: r.t, o: at(top), h: at(top + 1), l: at(top), c: at(top + 1), v: 0 });
      [bottom, top] = [top, top + 1];
      if (out.length > MAX_BRICKS) return null;
    }
    while (r.c <= at(bottom - 1) + eps) {
      out.push({ t: r.t, o: at(bottom), h: at(bottom), l: at(bottom - 1), c: at(bottom - 1), v: 0 });
      [bottom, top] = [bottom - 1, bottom];
      if (out.length > MAX_BRICKS) return null;
    }
    if (out.length > made) {
      out.at(-1)!.v = v;
      v = 0;
    }
  }
  return out;
}

/**
 * Range bars: each bar's path walks o→l→h→c when it closed up and o→h→l→c
 * when down; a range bar closes when its high − low reaches the box and the
 * next opens at that close. The last is the one still forming.
 */
export function range(rows: Row[], box: number): Row[] | null {
  const out: Row[] = [];
  if (!(box > 0) || rows.length === 0) return out;
  const eps = box * 1e-9;
  const first = rows[0]!.o;
  let bar: Row = { t: rows[0]!.t, o: first, h: first, l: first, c: first, v: 0 };
  let v = 0;
  for (const r of rows) {
    const made = out.length;
    const path = r.c >= r.o ? [r.o, r.l, r.h, r.c] : [r.o, r.h, r.l, r.c];
    for (const q of path) {
      while (q >= bar.l + box - eps) {
        const c = bar.l + box;
        out.push({ ...bar, t: r.t, h: c, c });
        bar = { t: r.t, o: c, h: c, l: c, c, v: 0 };
        if (out.length > MAX_BRICKS) return null;
      }
      while (q <= bar.h - box + eps) {
        const c = bar.h - box;
        out.push({ ...bar, t: r.t, l: c, c });
        bar = { t: r.t, o: c, h: c, l: c, c, v: 0 };
        if (out.length > MAX_BRICKS) return null;
      }
      bar = { ...bar, h: Math.max(bar.h, q), l: Math.min(bar.l, q), c: q };
    }
    v += r.v;
    if (out.length > made) {
      out.at(-1)!.v = v;
      v = 0;
    }
  }
  out.push({ ...bar, t: rows.at(-1)!.t, v, closed: false });
  return out;
}

/**
 * Line break on closes: a close past the last line's end draws a line on in its direction; a reversal needs a close
 * past every one of the last `lines` lines.
 */
export function lineBreak(rows: Row[], lines: number): Column[] {
  const out: Column[] = [];
  if (rows.length === 0) return out;
  const start = rows[0]!.o;
  let v = 0;
  const push = (t: number, o: number, c: number) => {
    out.push({ t, o, c, h: Math.max(o, c), l: Math.min(o, c), v, up: c > o });
    v = 0;
  };
  for (const r of rows) {
    v += r.v;
    const last = out.at(-1);
    if (!last) {
      if (r.c !== start) push(r.t, start, r.c);
      continue;
    }
    const recent = out.slice(-Math.max(1, lines));
    const top = Math.max(...recent.map((b) => b.h));
    const bottom = Math.min(...recent.map((b) => b.l));
    if (last.up ? r.c > last.c : r.c < last.c) push(r.t, last.c, r.c);
    else if (last.up ? r.c < bottom : r.c > top) push(r.t, last.o, r.c);
  }
  return out;
}

/** Kagi on closes: a column runs on while the close goes its way, and turns at a move of `reversal` against it. */
export function kagi(rows: Row[], reversal: number): Column[] {
  const out: Column[] = [];
  if (!(reversal > 0) || rows.length === 0) return out;
  const start = rows[0]!.c;
  const eps = reversal * 1e-9;
  let v = 0;
  for (const r of rows) {
    v += r.v;
    const last = out.at(-1);
    const from = last?.c ?? start;
    const runs = last && (last.up ? r.c > last.c : r.c < last.c);
    if (runs) {
      Object.assign(last, { t: r.t, c: r.c, h: Math.max(last.o, r.c), l: Math.min(last.o, r.c), v: last.v + v });
      v = 0;
    } else if (Math.abs(r.c - from) >= reversal - eps) {
      out.push({ t: r.t, o: from, c: r.c, h: Math.max(from, r.c), l: Math.min(from, r.c), v, up: r.c > from });
      v = 0;
    }
  }
  return out;
}

/**
 * Point & figure on closes, on a grid of `box`: an X column rises a box at a time, an O column falls; a turn takes
 * `reversal` boxes and starts a box from the last column's end. `o` and `c` are the column's first and last box. The
 * first column starts on the first grid line a close crosses either way. With `oneStepBack` and a reversal of 1, a
 * one-figure column takes the turn's figure itself (the One step back building): `back` is that first
 * figure's level, and the column runs on in the turn's direction.
 */
export function pointFigure(rows: Row[], box: number, reversal: number, oneStepBack = false): Column[] | null {
  const out: Column[] = [];
  if (!(box > 0) || rows.length === 0) return out;
  const eps = 1e-9;
  const below = (p: number) => Math.floor(p / box + eps) * box;
  const above = (p: number) => Math.ceil(p / box - eps) * box;
  const [floor, ceil] = [below(rows[0]!.c), above(rows[0]!.c)];
  let v = 0;
  const push = (t: number, o: number, c: number, up: boolean) => {
    out.push({ t, o, c, h: Math.max(o, c), l: Math.min(o, c), v, up });
    v = 0;
  };
  for (const r of rows) {
    v += r.v;
    const last = out.at(-1);
    if (!last) {
      if (below(r.c) >= floor + box * (1 - eps)) push(r.t, floor + box, below(r.c), true);
      else if (above(r.c) <= ceil - box * (1 - eps)) push(r.t, ceil - box, above(r.c), false);
      continue;
    }
    const on = last.up ? below(r.c) : above(r.c);
    if (last.up ? on > last.c : on < last.c) {
      Object.assign(last, { t: r.t, c: on, h: Math.max(last.h, on), l: Math.min(last.l, on), v: last.v + v });
      v = 0;
    } else if (last.up ? r.c <= last.c - reversal * box * (1 - eps) : r.c >= last.c + reversal * box * (1 - eps)) {
      const [o, c] = [last.up ? last.c - box : last.c + box, last.up ? above(r.c) : below(r.c)];
      if (oneStepBack && reversal === 1 && last.o === last.c && last.back === undefined) {
        Object.assign(last, { t: r.t, o, c, h: Math.max(last.c, o, c), l: Math.min(last.c, o, c), v: last.v + v, up: !last.up, back: last.c });
        v = 0;
      } else push(r.t, o, c, !last.up);
    }
  }
  const figures = out.reduce((n, one) => n + Math.round(Math.abs(one.c - one.o) / box) + 1, 0);
  return figures > MAX_BRICKS ? null : out;
}


/** Heikin Ashi off the bars (the standard rule), seeded at the first. */
export function heikin(rows: Row[]): Row[] {
  const out: Row[] = [];
  for (const raw of rows) {
    const prev = out.at(-1);
    const o = prev ? (prev.o + prev.c) / 2 : (raw.o + raw.c) / 2;
    const c = (raw.o + raw.h + raw.l + raw.c) / 4;
    out.push({ ...raw, o, c, h: Math.max(raw.h, o, c), l: Math.min(raw.l, o, c) });
  }
  return out;
}

/** The kernel's volume profile (`chart/profile`'s `profile`): 24 equal rows here, `poc`, the 70% value area. */
export type VolumeProfile = { low: number; row_height: number; up: number[]; down: number[]; poc: number; poc_price: number; value_area: [number, number]; val: number; vah: number };

const AREA = 0.7;

export function profileOf(shown: Row[], count = 24): VolumeProfile | null {
  if (shown.length === 0) return null;
  const lo = Math.min(...shown.map((r) => r.l));
  const step = (Math.max(...shown.map((r) => r.h)) - lo) / count;
  const up = new Array<number>(count).fill(0);
  const down = new Array<number>(count).fill(0);
  const rowOf = (price: number) => (step > 0 ? Math.min(count - 1, Math.floor((price - lo) / step)) : 0);
  for (const bar of shown) {
    const into = bar.c >= bar.o ? up : down;
    if (bar.h === bar.l) {
      into[rowOf(bar.l)]! += bar.v;
      continue;
    }
    for (let k = rowOf(bar.l); k <= rowOf(bar.h); k++) {
      const overlap = Math.min(bar.h, lo + (k + 1) * step) - Math.max(bar.l, lo + k * step);
      if (overlap > 0) into[k]! += (bar.v * overlap) / (bar.h - bar.l);
    }
  }
  const at = (k: number) => (k >= 0 && k < count ? up[k]! + down[k]! : -1);
  const total = up.reduce((sum, v, k) => sum + v + down[k]!, 0);
  if (total <= 0) return null;
  let poc = 0;
  for (let k = 1; k < count; k++) if (at(k) > at(poc)) poc = k;
  let [a, b, held] = [poc, poc, at(poc)];
  while (held < AREA * total && (a > 0 || b < count - 1)) {
    if (at(b + 1) >= at(a - 1)) held += at(++b);
    else held += at(--a);
  }
  return { low: lo, row_height: step, up, down, poc, poc_price: lo + (poc + 0.5) * step, value_area: [a, b], val: lo + a * step, vah: lo + (b + 1) * step };
}

/** The closes' least-squares line over `rows` and ±2 sd of its residuals (divisor n−1), each `[at first, at last]`. */
export function regression(rows: Row[]): { base: [number, number]; upper: [number, number]; lower: [number, number]; pearson_r: number } | null {
  const n = rows.length;
  if (n < 2) return null;
  let [sx, sy, sxx, sxy, syy] = [0, 0, 0, 0, 0];
  rows.forEach(({ c }, i) => {
    sx += i;
    sy += c;
    sxx += i * i;
    sxy += i * c;
    syy += c * c;
  });
  const slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
  const at = (i: number) => (sy - slope * sx) / n + slope * i;
  const sd = Math.sqrt(rows.reduce((sum, { c }, i) => sum + (c - at(i)) ** 2, 0) / (n - 1));
  const spread = Math.sqrt((n * sxx - sx * sx) * (n * syy - sy * sy));
  const line = (d: number): [number, number] => [at(0) + d, at(n - 1) + d];
  return { base: line(0), upper: line(2 * sd), lower: line(-2 * sd), pearson_r: spread === 0 ? 0 : (n * sxy - sx * sy) / spread };
}

/** Σ(hlc3·volume)/Σvolume from the first row, `null` until volume trades. */
export function anchoredVwap(rows: Row[]): (number | null)[] {
  let [pv, v] = [0, 0];
  return rows.map((r) => {
    pv += ((r.h + r.l + r.c) / 3) * r.v;
    v += r.v;
    return v > 0 ? pv / v : null;
  });
}

/** The style words a styled ask carries (`get/bars?style=`, a `stream`'s), as the kernel reads them. */
export type StyleAsk = { style: string; box?: number; reversal?: number; lines?: number; one_step_back?: boolean };

/**
 * The kernel's rows of `rows` in the asked style: Heikin Ashi a bar each, every other style a brick each with its `n`
 * and `up`; null past 50,000 rows, the kernel's `too_many_rows`.
 */
export function styledRows(rows: Row[], ask: StyleAsk): Row[] | Brick[] | null {
  if (ask.style === "heikin") return heikin(rows);
  const box = ask.box ?? 0;
  const built: (Row & { up?: boolean; back?: number })[] | null =
    ask.style === "renko"
      ? renko(rows, box)
      : ask.style === "range"
        ? range(rows, box)
        : ask.style === "line_break"
          ? lineBreak(rows, ask.lines ?? 3)
          : ask.style === "kagi"
            ? kagi(rows, box)
            : ask.style === "point_figure"
              ? pointFigure(rows, box, ask.reversal ?? 3, ask.one_step_back === true)
              : [];
  return built && built.map((one, n) => ({ ...one, n, up: one.up ?? one.c >= one.o }));
}

/** `view.box_size` and `box_method` as the kernel sizes them off the pane's bars; null off the boxed styles or with none. */
export function brickBox(rows: Row[], style: string, picked: number | null, percent: number | null, tick: number | null): { box_size: string; box_method: "traditional" | "percent" | "atr" } | null {
  if (!["renko", "kagi", "point_figure", "range"].includes(style) || rows.length === 0) return null;
  const pct = style === "range" ? null : percent;
  const [size, method] =
    picked !== null && picked > 0
      ? [snapBox(picked, tick), "traditional" as const]
      : pct !== null && rows.at(-1)!.c > 0
        ? [roundBox((rows.at(-1)!.c * pct) / 100, tick), "percent" as const]
        : [boxOf(rows, tick), "atr" as const];
  return { box_size: String(size), box_method: method };
}
