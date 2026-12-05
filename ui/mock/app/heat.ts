// The liquidity heatmap's mock data: a seeded ES book a second (`taji-orderflow.depth`, a `cells` product) and its prints
// (`taji-orderflow.prints`, `marks`) as `docs/plugins/layer.md` describes them. Every row is a pure function of (spec, second), so any
// slice of a 23-hour day is made without the seconds before it and the same call gives the same rows. Mock only: no kernel figure.
import type { Row } from "@taji/plugin";

export type HeatSpec = {
  seed: number;
  /** The price the walk drifts about. */
  mid0: number;
  tick: number;
  /** Levels a side the recorder keeps either side of the touch. */
  half: number;
  /** Recorded seconds, UTC: `[from, to)`. */
  from: number;
  to: number;
  /** Spans the recorder was down, `[from, to)`: no depth and no print, the bars go on. */
  gaps: [number, number][];
  /** Spans the market was shut: no bar, depth or print. */
  shut: [number, number][];
  /** Prints a second, on average. */
  rate: number;
};

export type DepthRow = { ts_utc: number; ts_ms: number; span_ms: number; step: number; price: number[]; value: number[] };
export type PrintRow = { ts_utc: number; ts_ms: number; price: number; size: number; side: number };

const hash = (seed: number, a: number, b = 0, c = 0): number => {
  let h = Math.imul(seed ^ 0x9e3779b9, 0x85ebca6b) ^ Math.imul((a | 0) + 0x7f4a7c15, 0xc2b2ae35) ^ Math.imul((b | 0) + 0x165667b1, 0x27d4eb2f) ^ Math.imul((c | 0) + 0x61c88647, 0x1b873593);
  h ^= h >>> 15;
  h = Math.imul(h, 0x2c1b3c6d);
  h ^= h >>> 12;
  h = Math.imul(h, 0x297a2d39);
  h ^= h >>> 15;
  return (h >>> 0) / 4294967296;
};
const gauss = (u: number, v: number) => Math.sqrt(-2 * Math.log(u + 1e-12)) * Math.cos(2 * Math.PI * v);
/** Value noise in [0, 1): `hash` at each integer of `x`, eased between. */
const smooth = (seed: number, stream: number, x: number): number => {
  const k = Math.floor(x);
  const f = x - k;
  const e = f * f * (3 - 2 * f);
  return hash(seed, stream, k) * (1 - e) + hash(seed, stream, k + 1) * e;
};
const inside = (spans: [number, number][], t: number) => spans.some(([a, b]) => t >= a && t < b);
const shown = (spec: HeatSpec, t: number) => !inside(spec.shut, t);

/** The mid at second `t`: slow waves and a little noise about `mid0`. */
export function midAt(spec: HeatSpec, t: number): number {
  const p = (k: number) => hash(spec.seed, 100 + k) * 2 * Math.PI;
  return spec.mid0 + 9 * Math.sin(t / 11000 + p(0)) + 6 * Math.sin(t / 3300 + p(1)) + 2.2 * Math.sin(t / 520 + p(2)) + 0.8 * Math.sin(t / 83 + p(3)) + 1.2 * (smooth(spec.seed, 110, t / 6) - 0.5);
}

/** The touch at `t`, in ticks: the best bid's index; the best ask is the next. */
const bidTick = (spec: HeatSpec, t: number) => Math.floor(midAt(spec, t) / spec.tick);

type Wall = { start: number; end: number; tick: number; side: 1 | -1; size: number };
const CELL = 150;
const MAX_LIFE = 3240;

/** The walls alive at some second of `[from, to)`: a few a cell, each a price a way off the mid when it stood up, a bid wall below and an ask wall above. */
function wallsIn(spec: HeatSpec, from: number, to: number): Wall[] {
  const walls: Wall[] = [];
  for (let c = Math.floor((from - MAX_LIFE) / CELL); c <= Math.floor(to / CELL); c++) {
    for (let j = 0; j < 2; j++) {
      if (hash(spec.seed, 200, c, j) >= (j === 0 ? 0.6 : 0.25)) continue;
      const start = c * CELL + hash(spec.seed, 201, c, j) * CELL;
      const end = start + 240 + 3000 * hash(spec.seed, 202, c, j) ** 2;
      if (end < from || start >= to) continue;
      const side = hash(spec.seed, 203, c, j) < 0.5 ? -1 : 1;
      const at = (midAt(spec, Math.floor(start)) + side * (3 + 22 * hash(spec.seed, 204, c, j))) / spec.tick;
      // Half stand on a 5-point price, the rest on a whole one, as resting size clusters there.
      const tick = hash(spec.seed, 205, c, j) < 0.5 ? Math.round(at / 20) * 20 : Math.round(at / 4) * 4;
      walls.push({ start, end, tick, side, size: 1200 + 3800 * hash(spec.seed, 206, c, j) ** 2 });
    }
  }
  return walls;
}

/** One level's peak resting size in second `t`, `k` ticks from its side's touch: a depth that thickens away from the touch, each level's own thickness, round prices thicker, flicker, and now and then pulled. */
function sizeOf(spec: HeatSpec, i: number, k: number, t: number): number {
  const base = 25 + 230 * (1 - Math.exp(-k / 30));
  const level = Math.exp(0.55 * gauss(hash(spec.seed, 300, i), hash(spec.seed, 301, i)));
  const round = (i % 4 === 0 ? 1.35 : 1) * (i % 20 === 0 ? 1.7 : 1);
  const slot = Math.floor(t / 6);
  const flicker = Math.exp(0.35 * gauss(hash(spec.seed, 302, i, slot), hash(spec.seed, 303, i, slot)));
  const pulled = hash(spec.seed, 304, i, Math.floor(t / 20)) < 0.05 ? 0.15 : 1;
  return base * level * round * flicker * pulled * (1 + 0.2 * hash(spec.seed, 305, i, t));
}

/** The book recorded in second `t`: `half` levels a side, prices ascending, `walls` added. */
function bookAt(spec: HeatSpec, walls: Wall[], t: number): DepthRow {
  const bid = bidTick(spec, t);
  const live = walls.filter((w) => t >= w.start && t < w.end).map((w) => ({ w, e: Math.min(1, (t - w.start) / 15, (w.end - t) / 20) * (0.85 + 0.3 * hash(spec.seed, 207, w.tick, Math.floor(t / 5))) }));
  const price: number[] = [];
  const value: number[] = [];
  const level = (i: number, k: number, side: 1 | -1) => {
    let s = sizeOf(spec, i, k, t);
    for (const { w, e } of live) {
      const d = Math.abs(i - w.tick);
      if (w.side === side && d <= 1) s += w.size * e * (d === 0 ? 1 : 0.35);
    }
    price.push(i * spec.tick);
    value.push(Math.max(1, Math.round(s)));
  };
  for (let k = spec.half - 1; k >= 0; k--) level(bid - k, k, -1);
  for (let k = 0; k < spec.half; k++) level(bid + 1 + k, k, 1);
  return { ts_utc: t, ts_ms: t * 1000, span_ms: 1000, step: spec.tick, price, value };
}

/** The depth rows of seconds `[from, to)`, clipped to the spec's recorded span and dropping its gaps and shut spans. */
export function heatDepth(spec: HeatSpec, from: number, to: number): DepthRow[] {
  const [a, b] = [Math.max(from, spec.from), Math.min(to, spec.to)];
  const walls = a < b ? wallsIn(spec, a, b) : [];
  const rows: DepthRow[] = [];
  for (let t = a; t < b; t++) if (shown(spec, t) && !inside(spec.gaps, t)) rows.push(bookAt(spec, walls, t));
  return rows;
}

/** The prints of seconds `[from, to)`, by their millisecond: clustered in time, at the touch (a sweep a tick or more through it now and then), mostly lots of a few with a block now and then, and buyers when the mid is rising. */
export function heatPrints(spec: HeatSpec, from: number, to: number): PrintRow[] {
  const rows: PrintRow[] = [];
  for (let t = Math.max(from, spec.from); t < Math.min(to, spec.to); t++) {
    if (!shown(spec, t) || inside(spec.gaps, t)) continue;
    const want = spec.rate * (0.3 + 1.7 * smooth(spec.seed, 400, t / 20));
    const n = Math.floor(want) + (hash(spec.seed, 401, t) < want - Math.floor(want) ? 1 : 0);
    const bid = bidTick(spec, t);
    const buyers = 0.5 + 0.35 * Math.tanh(((midAt(spec, t + 20) - midAt(spec, t - 20)) / 40) * 40);
    const second: PrintRow[] = [];
    for (let j = 0; j < n; j++) {
      const side = hash(spec.seed, 402, t, j) < 0.02 ? 0 : hash(spec.seed, 403, t, j) < buyers ? 1 : -1;
      const sweep = hash(spec.seed, 404, t, j) < 0.12 ? 1 + Math.floor(3 * hash(spec.seed, 405, t, j)) : 0;
      const buy = side === 0 ? hash(spec.seed, 406, t, j) < 0.5 : side > 0;
      const block = hash(spec.seed, 407, t, j) < 0.012 ? 40 + Math.floor(260 * hash(spec.seed, 408, t, j) ** 2) : 0;
      const lot = Math.max(1, Math.round(Math.exp(1 + 0.95 * gauss(hash(spec.seed, 409, t, j), hash(spec.seed, 410, t, j)))));
      second.push({
        ts_utc: t,
        ts_ms: t * 1000 + Math.floor(1000 * hash(spec.seed, 411, t, j)),
        price: (buy ? bid + 1 + sweep : bid - sweep) * spec.tick,
        size: lot + block,
        side,
      });
    }
    rows.push(...second.sort((x, y) => x.ts_ms - y.ts_ms));
  }
  return rows;
}

/** 1-minute bars over the spec's span off the same mid, none where the market is shut. */
export function heatBars(spec: HeatSpec): Row[] {
  const on = (p: number) => Math.round(p / spec.tick) * spec.tick;
  const bars: Row[] = [];
  for (let t = Math.ceil(spec.from / 60) * 60; t + 60 <= spec.to; t += 60) {
    if (!shown(spec, t)) continue;
    const marks = Array.from({ length: 12 }, (_, k) => on(midAt(spec, t + 5 * k)));
    bars.push({ t, o: marks[0]!, h: Math.max(...marks), l: Math.min(...marks), c: marks[11]!, v: 800 + Math.floor(2200 * hash(spec.seed, 500, t / 60)) });
  }
  return bars;
}

const col = (name: string, type: string, extra: Record<string, unknown> = {}) => ({ name, type, nullable: false, ...extra });

/** `taji-orderflow`'s `GET /read/plugins` row as far as the chart reads it: the two products of 4.6 and the layers that draw them. */
export const HEAT_PLUGIN = {
  id: "taji-orderflow",
  version: "0.1.0",
  source: "dev",
  enabled: true,
  reason: null,
  name: "Order flow",
  free: false,
  kind: "data",
  mark: null,
  claims: ["taji-orderflow"],
  verbs: [],
  nodes: [],
  skill: [],
  indicators: [],
  ui: null,
  layers: [
    {
      id: "taji-orderflow.heatmap",
      label: "Liquidity heatmap",
      product: "taji-orderflow.depth",
      renderer: "taji.heatmap",
      shader: null,
      slot: "behind",
      style: [
        { name: "ramp", type: "string", default: "thermal", values: ["thermal", "mono"], doc: "The colour ramp." },
        { name: "scale", type: "string", default: "log", values: ["linear", "sqrt", "log"], doc: "How a size maps to the ramp." },
        { name: "lower", type: "float", default: 0, min: 0, max: 1000000, doc: "The size drawn as nothing; 0 is automatic." },
        { name: "upper", type: "float", default: 0, min: 0, max: 1000000, doc: "The size drawn at full strength; 0 is automatic." },
        { name: "opacity", type: "float", default: 1, min: 0, max: 1 },
      ],
    },
    {
      id: "taji-orderflow.bubbles",
      label: "Trade bubbles",
      product: "taji-orderflow.prints",
      renderer: "taji.bubbles",
      shader: null,
      slot: "above",
      style: [
        { name: "min_size", type: "float", default: 0, min: 0, max: 1000000, doc: "Hide a bubble under this size." },
        { name: "size_ref", type: "float", default: 0, min: 0, max: 1000000, doc: "The size drawn at full radius; 0 is the largest in view." },
      ],
    },
  ],
  products: [
    {
      product: "taji-orderflow.depth",
      description: "The resting book a second: its peak size at each price level around the touch.",
      shape: "cells",
      store: true,
      words: [],
      columns: [
        col("ts_utc", "int"),
        col("ts_ms", "int", { doc: "The second's start, epoch milliseconds." }),
        col("span_ms", "int"),
        col("step", "decimal", { doc: "A cell's height in price." }),
        col("price", "list<decimal>", { unit: "price", doc: "The levels, ascending." }),
        col("value", "list<float>", { unit: "contracts", doc: "The peak resting size at each level over the second." }),
      ],
    },
    {
      product: "taji-orderflow.prints",
      description: "Each trade: its price, size and the side that took it.",
      shape: "marks",
      store: true,
      words: [],
      columns: [
        col("ts_utc", "int"),
        col("ts_ms", "int"),
        col("price", "decimal", { unit: "price" }),
        col("size", "float", { unit: "contracts" }),
        col("side", "int", { doc: "1 buyer-initiated, -1 seller, 0 unknown." }),
      ],
    },
  ],
};
