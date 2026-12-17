// The line tools that ride the kernel's one `drawing` primitive, and
// the fib retracement's levels: what each draws and what its readout says.
// Pure, in bar index and price, as the renderer and the ghost both draw it.
import type { TextStyle, Visibility } from "./acts";
import { volume } from "./marks";
import type { Row } from "@taji/plugin";
import type { DrawnObject, Point } from "./objects";

/** The kernel's `DrawingTool`, each with the points it takes; `"2+"` is two or more, drawn until a double-click. */
export const POINTS = {
  info_line: 2,
  trend_angle: 2,
  horizontal_ray: 1,
  cross_line: 1,
  parallel_channel: 3,
  regression_trend: 2,
  flat_top_bottom: 3,
  disjoint_channel: 3,
  pitchfork: 3,
  schiff_pitchfork: 3,
  modified_schiff_pitchfork: 3,
  inside_pitchfork: 3,
  trend_based_fib_extension: 3,
  fib_channel: 3,
  fib_time_zone: 2,
  fib_speed_resistance_fan: 2,
  trend_based_fib_time: 3,
  fib_circles: 2,
  fib_spiral: 2,
  fib_speed_resistance_arcs: 2,
  fib_wedge: 3,
  pitchfan: 3,
  gann_box: 2,
  gann_square_fixed: 2,
  gann_square: 2,
  gann_fan: 2,
  xabcd_pattern: 5,
  cypher_pattern: 5,
  head_and_shoulders: 7,
  abcd_pattern: 4,
  triangle_pattern: 4,
  three_drives_pattern: 7,
  elliott_impulse_wave: 6,
  elliott_correction_wave: 4,
  elliott_triangle_wave: 6,
  elliott_double_combo_wave: 4,
  elliott_triple_combo_wave: 6,
  cyclic_lines: 2,
  time_cycles: 2,
  sine_line: 2,
  position_forecast: 2,
  bars_pattern: 2,
  ghost_feed: "2+",
  sector: 3,
  anchored_vwap: 1,
  fixed_range_volume_profile: 2,
  anchored_volume_profile: 1,
  price_range: 2,
  date_range: 2,
  date_and_price_range: 2,
  brush: "2+",
  highlighter: "2+",
  arrow_marker: 2,
  arrow: 2,
  arrow_mark_up: 1,
  arrow_mark_down: 1,
  rotated_rectangle: 3,
  path: "2+",
  circle: 2,
  ellipse: 3,
  polyline: "3+",
  triangle: 3,
  arc: 3,
  curve: 3,
  double_curve: 4,
  note: 2,
  price_note: 2,
  pin: 1,
  table: 1,
  callout: 2,
  comment: 1,
  price_label: 1,
  signpost: 1,
  flag_mark: 1,
  emoji: 1,
  sticker: 1,
  icon: 1,
} as const;
export type DrawingTool = keyof typeof POINTS;
export const isDrawingTool = (tool: unknown): tool is DrawingTool => typeof tool === "string" && tool in POINTS;
/** The fewest points a tool takes, and whether it takes more. */
export const pointsOf = (tool: DrawingTool): { n: number; more: boolean } => {
  const p = POINTS[tool];
  return typeof p === "number" ? { n: p, more: false } : { n: Number.parseInt(p), more: true };
};
export const admits = (tool: DrawingTool, n: number) => {
  const p = pointsOf(tool);
  return p.more ? n >= p.n : n === p.n;
};
/** The note lands in one click, its label this many bars right of the anchor at its price. */
const NOTE_LEG_BARS = 5;
/** A one-click note's two points: the anchor, and the label `NOTE_LEG_BARS` right of it. */
export const notePoints = (p: Point): Point[] => [p, { i: p.i + NOTE_LEG_BARS, price: p.price }];
/** The tools the kernel refuses without a label: the text is the drawing. */
export const LABELLED: ReadonlySet<DrawingTool> = new Set(["note", "table", "callout", "comment", "signpost", "emoji", "sticker", "icon"]);

/** The fib levels, the retracement's, the extension's and the channel's alike. */
export const FIB_LEVELS = [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1, 1.618, 2.618, 3.618, 4.236];

/** A colour by role, the palette's: the blues are the gold accent. */
export type Hue = "ink" | "grey" | "orange" | "gold" | "green" | "up" | "down" | "purple" | "pink";
export const HUE_TOKENS: Record<Hue, string> = {
  ink: "--ink",
  grey: "--fib-grey",
  orange: "--fib-orange",
  gold: "--accent",
  green: "--fib-green",
  up: "--up",
  down: "--down",
  purple: "--fib-purple",
  pink: "--fib-pink",
};

/**
 * Each tool's defaults: its levels and their colours, and a stroke not the line colour, posted
 * on creation. The blues map to gold; teals to up.
 */
const FAN: [number, Hue][] = [
  [0, "grey"],
  [0.25, "orange"],
  [0.382, "gold"],
  [0.5, "green"],
  [0.618, "up"],
  [0.75, "gold"],
  [1, "grey"],
];
const CIRCLES: [number, Hue][] = [
  [0.236, "down"],
  [0.382, "orange"],
  [0.5, "up"],
  [0.618, "green"],
  [0.786, "gold"],
  [1, "grey"],
  [1.618, "gold"],
  [2.618, "pink"],
  [3.618, "gold"],
  [4.236, "pink"],
];
const FORK: [number, Hue][] = [
  [0.5, "gold"],
  [1, "gold"],
];
export const LEVELS: Partial<Record<DrawingTool, [number, Hue][]>> = {
  pitchfork: FORK,
  schiff_pitchfork: FORK,
  modified_schiff_pitchfork: FORK,
  inside_pitchfork: FORK,
  pitchfan: FORK,
  fib_time_zone: [0, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89].map((n): [number, Hue] => [n, n === 0 ? "grey" : "gold"]),
  fib_speed_resistance_fan: FAN,
  trend_based_fib_time: [
    [0, "grey"],
    [0.382, "down"],
    [0.618, "green"],
    [1, "up"],
    [1.382, "gold"],
    [1.618, "grey"],
    [2, "gold"],
    [2.382, "pink"],
    [2.618, "purple"],
    [3, "gold"],
  ],
  fib_circles: CIRCLES,
  fib_speed_resistance_arcs: CIRCLES,
  fib_wedge: [
    [0.236, "down"],
    [0.382, "orange"],
    [0.5, "green"],
    [0.618, "up"],
    [0.786, "gold"],
    [1, "grey"],
  ],
  gann_box: FAN,
};
export const defaultLevels = (tool: DrawingTool): number[] | undefined =>
  tool === "trend_based_fib_extension" || tool === "fib_channel" ? FIB_LEVELS : LEVELS[tool]?.map(([r]) => r);
export const takesLevels = (tool: DrawingTool) => defaultLevels(tool) !== undefined;

/** A stroke other than the line colour that a new drawing of the tool takes. */
export const TOOL_HUE: Partial<Record<DrawingTool, Hue>> = {
  brush: "gold",
  polyline: "gold",
  highlighter: "down",
  circle: "orange",
  ellipse: "down",
  arc: "pink",
  triangle: "green",
  abcd_pattern: "green",
  head_and_shoulders: "green",
  rotated_rectangle: "up",
  curve: "gold",
  double_curve: "gold",
  path: "gold",
  xabcd_pattern: "gold",
  cypher_pattern: "gold",
  triangle_pattern: "gold",
  three_drives_pattern: "gold",
  elliott_impulse_wave: "gold",
  elliott_triangle_wave: "gold",
  elliott_triple_combo_wave: "gold",
  elliott_correction_wave: "green",
  elliott_double_combo_wave: "green",
  bars_pattern: "gold",
  cyclic_lines: "gold",
  time_cycles: "up",
  sine_line: "up",
  arrow_mark_up: "green",
  arrow_mark_down: "down",
  arrow_marker: "gold",
  arrow: "gold",
  ghost_feed: "gold",
  position_forecast: "gold",
  sector: "gold",
  anchored_vwap: "gold",
  fixed_range_volume_profile: "gold",
  anchored_volume_profile: "gold",
  note: "ink",
  price_note: "gold",
  pin: "gold",
  table: "gold",
  callout: "gold",
  comment: "gold",
  price_label: "gold",
  signpost: "gold",
  flag_mark: "gold",
};

export type Drawing = Extract<DrawnObject, { kind: "drawing" }>;
/** The window a line extends to, in index and price; `px` and `py` the pixels a bar and a price unit take, for shapes drawn true on screen. */
export type Edge = { i0: number; i1: number; p0: number; p1: number; px?: number; py?: number };
/** `color` absent is the drawing's own; `width` in px and `alpha` scale the drawing's. */
export type Seg = { a: Point; b: Point; color?: string; dashed?: boolean; width?: number; alpha?: number };
export type Fill = { pts: Point[]; color?: string; alpha: number };
export type Shape = { segs: Seg[]; fills: Fill[] };
/**
 * The window's colours a drawing reads: a fib level's, a measure's up and
 * down, and `tone` a role's colour while the drawing keeps the line colour.
 */
export type Hues = { level: (r: number) => string | undefined; up: string; down: string; tone?: (hue: Hue) => string | undefined };

/**
 * A drawing's hues in the window's palette: a fib drawn in the default line
 * colour takes the per-level colours, one restyled draws every level
 * in its own colour, as the line-colour pick does.
 */
export function huesFor(color: string, palette: { hline: string; up: string; down: string; fib: Record<string, string>; hues?: Record<Hue, string> }): Hues {
  const own = color.toLowerCase() === palette.hline.toLowerCase();
  return { level: (r) => (own ? palette.fib[String(r)] : undefined), up: palette.up, down: palette.down, tone: (h) => (own ? palette.hues?.[h] : undefined) };
}

/** A level's colour for a tool with its own level table, else the retracement's. */
const levelHue = (o: Drawing, hues: Hues, r: number) => {
  const table = LEVELS[o.tool];
  if (!table) return hues.level(r);
  const hue = table.find(([q]) => q === r)?.[1];
  return hue ? hues.tone?.(hue) : undefined;
};

/** A channel and a fib's bands fill at 80 % transparency. */
const FILL = 0.2;

/** The price on the line through `a` and `b` at index `i`. */
export const along = (a: Point, b: Point, i: number) => (b.i === a.i ? b.price : a.price + ((b.price - a.price) * (i - a.i)) / (b.i - a.i));
const up = (p: Point, d: number): Point => ({ i: p.i, price: p.price + d });
const mid = (a: Point, b: Point): Point => ({ i: (a.i + b.i) / 2, price: (a.price + b.price) / 2 });
const lerp = (a: Point, b: Point, t: number): Point => ({ i: a.i + (b.i - a.i) * t, price: a.price + (b.price - a.price) * t });
const add = (a: Point, d: { i: number; price: number }): Point => ({ i: a.i + d.i, price: a.price + d.price });

/** Each level's segment and the bands between neighbours, coloured by `hue` (the farther level's band). */
function levels(lines: [number, Point, Point][], hue: (r: number) => string | undefined): Shape {
  const segs = lines.map(([r, a, b]) => ({ a, b, color: hue(r) }));
  const sorted = lines.toSorted((m, n) => m[0] - n[0]);
  const fills = sorted.slice(1).map(([r, a, b], k) => {
    const [, c, d] = sorted[k]!;
    return { pts: [c, d, b, a], color: hue(r), alpha: FILL };
  });
  return { segs, fills };
}

/** A retracement's lines: each ratio of `a`→`b` from the earlier anchor to the later, or to the edge. */
export function fibShape(o: { a: Point; b: Point; levels: number[]; extendRight: boolean }, edge: Edge, hue: (r: number) => string | undefined): Shape {
  const from = Math.min(o.a.i, o.b.i);
  const to = o.extendRight ? Math.max(edge.i1, o.a.i, o.b.i) : Math.max(o.a.i, o.b.i);
  const at = (r: number) => o.a.price + r * (o.b.price - o.a.price);
  const shape = levels(
    o.levels.map((r) => [r, { i: from, price: at(r) }, { i: to, price: at(r) }]),
    hue,
  );
  shape.segs.push({ a: o.a, b: o.b, dashed: true });
  return shape;
}

/** An extension's level prices: point 2's price plus each ratio of the 0→1 move. */
export const extensionPrice = (o: Pick<Drawing, "points">, r: number) => o.points[2]!.price + r * (o.points[1]!.price - o.points[0]!.price);

/** A fib channel's offset: point 2 off the 0→1 line, in price at its own index. */
export const channelOffset = (o: Pick<Drawing, "points">) => o.points[2]!.price - along(o.points[0]!, o.points[1]!, o.points[2]!.i);

/** Screen space, y up: what circles, arcs and fixed-size marks are drawn in, so they stay round at any zoom. */
type S = [number, number];
function screen(edge: Edge) {
  const px = edge.px ?? 1;
  const py = edge.py ?? (edge.i1 - edge.i0) / Math.max(edge.p1 - edge.p0, 1e-9);
  return { to: (p: Point): S => [p.i * px, p.price * py], from: ([u, v]: S): Point => ({ i: u / px, price: v / py }) };
}
/** An arc of `n` segments about `c`, radius `r`, from angle `a0` to `a1` (radians, y up). */
function arcPts(c: S, rx: number, ry: number, a0: number, a1: number, n = 48, tilt = 0): S[] {
  const [cos, sin] = [Math.cos(tilt), Math.sin(tilt)];
  return Array.from({ length: n + 1 }, (_, k) => {
    const a = a0 + ((a1 - a0) * k) / n;
    const [u, v] = [rx * Math.cos(a), ry * Math.sin(a)];
    return [c[0] + u * cos - v * sin, c[1] + u * sin + v * cos] as S;
  });
}
/** Fib circles' level `r`: the ellipse about the points' middle, `r` times the half box they span. */
const fibRing = (p0: Point, p1: Point, r: number, n = 64): Point[] => {
  const c = mid(p0, p1);
  const [hi, hp] = [Math.abs(p1.i - c.i) * r, Math.abs(p1.price - c.price) * r];
  return Array.from({ length: n + 1 }, (_, k) => ({ i: c.i + hi * Math.cos((2 * Math.PI * k) / n), price: c.price + hp * Math.sin((2 * Math.PI * k) / n) }));
};

const chain = (pts: Point[], more: Partial<Seg> = {}): Seg[] => pts.slice(1).map((b, k) => ({ a: pts[k]!, b, ...more }));
const ring = (pts: Point[], more: Partial<Seg> = {}): Seg[] => chain([...pts, pts[0]!], more);

/** The point where the ray from `a` through `b` leaves the window on the far side. */
function rayEnd(a: Point, b: Point, edge: Edge): Point {
  if (b.i === a.i) return { i: a.i, price: b.price >= a.price ? edge.p1 : edge.p0 };
  const i = b.i > a.i ? Math.max(edge.i1, b.i) : Math.min(edge.i0, b.i);
  return { i, price: along(a, b, i) };
}

/** A fork's lines: the median from `start` through `m`, and each level's pair parallel to it through `m` ± r of the half-width. */
function fork(o: Drawing, start: Point, edge: Edge, hues: Hues): Shape {
  const [, p1, p2] = o.points as [Point, Point, Point];
  const m = mid(p1, p2);
  const half = { i: p2.i - m.i, price: p2.price - m.price };
  const d = { i: m.i - start.i, price: m.price - start.price };
  const lines: [number, Point, Point][] = [];
  for (const r of o.levels) {
    for (const s of r === 0 ? [1] : [1, -1]) {
      const at = { i: m.i + s * r * half.i, price: m.price + s * r * half.price };
      lines.push([s * r, at, rayEnd(at, add(at, d), edge)]);
    }
  }
  const shape = levels(lines, (r) => levelHue(o, hues, Math.abs(r)));
  shape.segs.push({ a: start, b: rayEnd(start, m, edge), color: hues.tone?.("down") }, { a: p1, b: p2 });
  if (start !== o.points[0]) shape.segs.push({ a: o.points[0]!, b: p1, dashed: true });
  return shape;
}

/** Vertical lines at `i` for each level, across the window. */
const verticals = (o: Drawing, hues: Hues, edge: Edge, at: (r: number) => number): Seg[] =>
  o.levels.map((r) => ({ a: { i: at(r), price: edge.p0 }, b: { i: at(r), price: edge.p1 }, color: levelHue(o, hues, r) }));

/** A Gann grid over the box `a`→`b`: each level's horizontal and vertical, the bands between filled. */
function gannGrid(o: Drawing, a: Point, b: Point, hues: Hues, ratios: number[], fills: boolean): Shape {
  const at = (r: number) => lerp(a, b, r);
  const rows: [number, Point, Point][] = ratios.map((r) => [r, { i: a.i, price: at(r).price }, { i: b.i, price: at(r).price }]);
  const shape = fills ? levels(rows, (r) => levelHue(o, hues, r)) : { segs: rows.map(([r, p, q]) => ({ a: p, b: q, color: levelHue(o, hues, r) })), fills: [] };
  for (const r of ratios) shape.segs.push({ a: { i: at(r).i, price: a.price }, b: { i: at(r).i, price: b.price }, color: levelHue(o, hues, r) });
  return shape;
}

/** Gann's angles, price over time against the 1×1. */
const GANN_FAN: [number, Hue][] = [
  [1 / 8, "orange"],
  [1 / 4, "up"],
  [1 / 3, "green"],
  [1 / 2, "up"],
  [1, "gold"],
  [2, "gold"],
  [3, "purple"],
  [4, "pink"],
  [8, "down"],
];

/** An arrowhead at `b` coming from `a`, `len` px long, as two segments or a filled triangle. */
function head(a: Point, b: Point, s: ReturnType<typeof screen>, len: number, filled: boolean): Shape {
  const [A, B] = [s.to(a), s.to(b)];
  const ang = Math.atan2(B[1] - A[1], B[0] - A[0]);
  const wing = (t: number): Point => s.from([B[0] - len * Math.cos(ang + t), B[1] - len * Math.sin(ang + t)]);
  const [l, r] = [wing(0.45), wing(-0.45)];
  return filled ? { segs: [], fills: [{ pts: [b, l, r], alpha: 1 }] } : { segs: [{ a: l, b }, { a: r, b }], fills: [] };
}

/** A mark of fixed pixel size drawn about `p`: `poly` in px, y up. */
const mark = (p: Point, s: ReturnType<typeof screen>, poly: S[]): Point[] => {
  const c = s.to(p);
  return poly.map(([u, v]) => s.from([c[0] + u, c[1] + v]));
};

/** The circle through three screen points, else null when they line up. */
function circleThrough(a: S, b: S, c: S): { c: S; r: number } | null {
  const d = 2 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
  if (Math.abs(d) < 1e-9) return null;
  const sq = (p: S) => p[0] * p[0] + p[1] * p[1];
  const ux = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
  const uy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
  return { c: [ux, uy], r: Math.hypot(a[0] - ux, a[1] - uy) };
}

const bezier = (pts: Point[], n = 40): Point[] =>
  Array.from({ length: n + 1 }, (_, k) => {
    let row = pts;
    const t = k / n;
    while (row.length > 1) row = row.slice(1).map((q, j) => lerp(row[j]!, q, t));
    return row[0]!;
  });

/** A pattern's legs and the triangles a harmonic fills: X-A-B and B-C-D. */
function harmonic(o: Drawing): Shape {
  const [x, a, b, c, d] = o.points as [Point, Point, Point, Point, Point];
  return {
    segs: [...chain(o.points), { a: x, b, dashed: true }, { a, b: c, dashed: true }, { a: b, b: d, dashed: true }, { a: x, b: d, dashed: true }],
    fills: [
      { pts: [x, a, b], alpha: FILL },
      { pts: [b, c, d], alpha: FILL },
    ],
  };
}

/** A drawing's lines and fills, its measures in `hues`' up or down by its direction. */
export function shapeOf(o: Drawing, edge: Edge, hues: Hues): Shape {
  const pts = o.points;
  const [p0, p1, p2] = pts as [Point, Point, Point];
  const s = screen(edge);
  const seg = (a: Point, b: Point, more: Partial<Seg> = {}): Seg => ({ a, b, ...more });
  const plain = (segs: Seg[], fills: Fill[] = []): Shape => ({ segs, fills });
  switch (o.tool) {
    case "info_line":
      return { segs: [seg(p0, p1)], fills: [] };
    case "trend_angle":
      return { segs: [seg(p0, p1), seg(p0, { i: p0.i + Math.max(Math.abs(p1.i - p0.i), 1), price: p0.price }, { dashed: true })], fills: [] };
    case "horizontal_ray":
      return { segs: [seg(p0, { i: Math.max(edge.i1, p0.i), price: p0.price })], fills: [] };
    case "cross_line":
      return {
        segs: [seg({ i: edge.i0, price: p0.price }, { i: edge.i1, price: p0.price }), seg({ i: p0.i, price: edge.p0 }, { i: p0.i, price: edge.p1 })],
        fills: [],
      };
    case "parallel_channel": {
      const d = p2.price - along(p0, p1, p2.i);
      return {
        segs: [seg(p0, p1), seg(up(p0, d), up(p1, d)), seg(up(p0, d / 2), up(p1, d / 2), { dashed: true })],
        fills: [{ pts: [p0, p1, up(p1, d), up(p0, d)], alpha: FILL }],
      };
    }
    case "regression_trend": {
      // Before the closes are read, the line between the two clicks.
      if (o.fit.length < 6) return { segs: [seg(p0, p1)], fills: [] };
      const [b0, b1, u0, u1, l0, l1] = o.fit as [Point, Point, Point, Point, Point, Point];
      return {
        segs: [seg(u0, u1), seg(l0, l1), seg(b0, b1, { dashed: true, color: hues.down })],
        fills: [{ pts: [u0, u1, l1, l0], alpha: FILL }],
      };
    }
    case "flat_top_bottom": {
      const [f0, f1] = [
        { i: p0.i, price: p2.price },
        { i: p1.i, price: p2.price },
      ];
      return { segs: [seg(p0, p1), seg(f0, f1)], fills: [{ pts: [p0, p1, f1, f0], alpha: FILL }] };
    }
    case "disjoint_channel": {
      const [q0, q1] = [
        { i: p1.i, price: p2.price },
        { i: p0.i, price: p2.price + (p1.price - p0.price) },
      ];
      return { segs: [seg(p0, p1), seg(q0, q1)], fills: [{ pts: [p0, p1, q0, q1], alpha: FILL }] };
    }
    case "pitchfork":
      return fork(o, p0, edge, hues);
    case "schiff_pitchfork":
      return fork(o, { i: p0.i, price: (p0.price + p1.price) / 2 }, edge, hues);
    case "modified_schiff_pitchfork":
      return fork(o, mid(p0, p1), edge, hues);
    case "inside_pitchfork":
      return fork(o, mid(p0, mid(p1, p2)), edge, hues);
    case "pitchfan": {
      const m = mid(p1, p2);
      const half = { i: p2.i - m.i, price: p2.price - m.price };
      const lines: [number, Point, Point][] = [[0, p0, rayEnd(p0, m, edge)]];
      for (const r of o.levels.filter((r) => r !== 0))
        for (const sgn of [1, -1]) lines.push([sgn * r, p0, rayEnd(p0, { i: m.i + sgn * r * half.i, price: m.price + sgn * r * half.price }, edge)]);
      const shape = plain(lines.map(([r, a, b]) => seg(a, b, { color: r === 0 ? hues.tone?.("down") : levelHue(o, hues, Math.abs(r)) })));
      shape.segs.push(seg(p1, p2));
      return shape;
    }
    case "trend_based_fib_extension": {
      const [from, to] = p1.i === p2.i ? [p2.i, p2.i + Math.max(Math.abs(p1.i - p0.i), 1)] : [Math.min(p1.i, p2.i), Math.max(p1.i, p2.i)];
      const shape = levels(
        o.levels.map((r) => [r, { i: from, price: extensionPrice(o, r) }, { i: to, price: extensionPrice(o, r) }]),
        hues.level,
      );
      shape.segs.push(seg(p0, p1, { dashed: true }), seg(p1, p2, { dashed: true }));
      return shape;
    }
    case "fib_channel": {
      const d = channelOffset(o);
      return levels(
        o.levels.map((r) => [r, up(p0, r * d), up(p1, r * d)]),
        hues.level,
      );
    }
    case "fib_time_zone":
      return plain([...verticals(o, hues, edge, (r) => p0.i + r * (p1.i - p0.i)), seg(p0, p1, { dashed: true })]);
    case "trend_based_fib_time":
      return plain([...verticals(o, hues, edge, (r) => p2.i + r * (p1.i - p0.i)), seg(p0, p1, { dashed: true }), seg(p1, p2, { dashed: true })]);
    case "fib_speed_resistance_fan": {
      const segs: Seg[] = [];
      const fills: Fill[] = [];
      const ends = o.levels.map((r) => rayEnd(p0, { i: p1.i, price: p1.price + (p0.price - p1.price) * r }, edge));
      o.levels.forEach((r, k) => {
        const color = levelHue(o, hues, r);
        segs.push(seg(p0, ends[k]!, { color }), seg(p0, rayEnd(p0, { i: p1.i + (p0.i - p1.i) * r, price: p1.price }, edge), { color }));
        // The grid inside the box, each ratio both ways.
        segs.push(seg({ i: p0.i, price: lerp(p0, p1, r).price }, { i: p1.i, price: lerp(p0, p1, r).price }, { color, alpha: 0.5 }));
        segs.push(seg({ i: lerp(p0, p1, r).i, price: p0.price }, { i: lerp(p0, p1, r).i, price: p1.price }, { color, alpha: 0.5 }));
        if (k > 0) fills.push({ pts: [p0, ends[k - 1]!, ends[k]!], color, alpha: FILL / 2 });
      });
      return plain(segs, fills);
    }
    case "fib_circles": {
      // The 1 level is the ellipse inside the box the two points span, each level that scaled about its
      // middle, and each band between a level and the one inside it filled in the level's colour.
      const ring = (r: number) => fibRing(p0, p1, r);
      const levels = o.levels.toSorted((a, b) => a - b);
      const fills = levels.map((r, k) => ({ pts: k ? [...ring(r), ...ring(levels[k - 1]!).reverse()] : ring(r), color: levelHue(o, hues, r), alpha: FILL / 2 }));
      return plain([...levels.flatMap((r) => chain(ring(r), { color: levelHue(o, hues, r) })), seg(p0, p1, { dashed: true })], fills);
    }
    case "fib_speed_resistance_arcs": {
      const [c, e] = [s.to(p0), s.to(p1)];
      const R = Math.hypot(e[0] - c[0], e[1] - c[1]);
      const [a0, a1] = e[1] >= c[1] ? [0, Math.PI] : [Math.PI, 2 * Math.PI];
      return plain([...o.levels.flatMap((r) => chain(arcPts(c, R * r, R * r, a0, a1).map(s.from), { color: levelHue(o, hues, r) })), seg(p0, p1, { dashed: true })]);
    }
    case "fib_spiral": {
      // The golden spiral about point 0, through point 1: a quarter turn grows it by φ.
      const [c, e] = [s.to(p0), s.to(p1)];
      const [R, base] = [Math.hypot(e[0] - c[0], e[1] - c[1]), Math.atan2(e[1] - c[1], e[0] - c[0])];
      const phi = (1 + Math.sqrt(5)) / 2;
      const spiral = Array.from({ length: 241 }, (_, k): S => {
        const t = -6 * Math.PI + (k / 240) * 8 * Math.PI;
        const r = R * phi ** ((t / Math.PI) * 2);
        return [c[0] + r * Math.cos(base + t), c[1] + r * Math.sin(base + t)];
      });
      return plain([...chain(spiral.map(s.from)), seg(p0, p1, { dashed: true })]);
    }
    case "fib_wedge": {
      const [c, e, f] = [s.to(p0), s.to(p1), s.to(p2)];
      const R = Math.hypot(e[0] - c[0], e[1] - c[1]);
      const [a0, a1] = [Math.atan2(e[1] - c[1], e[0] - c[0]), Math.atan2(f[1] - c[1], f[0] - c[0])];
      const span = ((a1 - a0 + 3 * Math.PI) % (2 * Math.PI)) - Math.PI;
      const arcs = o.levels.map((r) => [r, arcPts(c, R * r, R * r, a0, a0 + span, 32).map(s.from)] as const);
      const segs = [seg(p0, p1), seg(p0, s.from([c[0] + R * Math.cos(a0 + span), c[1] + R * Math.sin(a0 + span)])), ...arcs.flatMap(([r, arc]) => chain(arc, { color: levelHue(o, hues, r) }))];
      return plain(segs);
    }
    case "gann_box":
      return gannGrid(o, p0, p1, hues, o.levels, true);
    case "gann_square_fixed":
    case "gann_square": {
      // The fixed square keeps its sides equal on screen; the other takes both points.
      let q = p1;
      if (o.tool === "gann_square_fixed") {
        const [a, b] = [s.to(p0), s.to(p1)];
        const side = Math.max(Math.abs(b[0] - a[0]), Math.abs(b[1] - a[1]));
        q = s.from([a[0] + Math.sign(b[0] - a[0] || 1) * side, a[1] + Math.sign(b[1] - a[1] || 1) * side]);
      }
      const grid = gannGrid(o, p0, q, hues, [0, 0.25, 0.382, 0.5, 0.618, 0.75, 1], false);
      const tone = (h: Hue) => hues.tone?.(h);
      const ray = (t: Point, h: Hue) => seg(p0, t, { color: tone(h) });
      grid.segs.push(ray(q, "green"), ray({ i: q.i, price: lerp(p0, q, 0.5).price }, "up"), ray({ i: lerp(p0, q, 0.5).i, price: q.price }, "gold"));
      const [a, b] = [s.to(p0), s.to(q)];
      const [w, h] = [b[0] - a[0], b[1] - a[1]];
      for (const [r, hue] of [
        [1, "orange"],
        [2, "gold"],
        [3, "green"],
        [4, "up"],
        [5, "gold"],
      ] as [number, Hue][]) {
        const arc = arcPts(a, (Math.abs(w) * r) / 5, (Math.abs(h) * r) / 5, 0, Math.PI / 2, 24).map(([u, v]): S => [a[0] + (u - a[0]) * Math.sign(w || 1), a[1] + (v - a[1]) * Math.sign(h || 1)]);
        grid.segs.push(...chain(arc.map(s.from), { color: tone(hue), alpha: 0.6 }));
      }
      return grid;
    }
    case "gann_fan": {
      const d = { i: p1.i - p0.i, price: p1.price - p0.price };
      const ends = GANN_FAN.map(([k]) => rayEnd(p0, k >= 1 ? { i: p0.i + d.i / k, price: p1.price } : { i: p1.i, price: p0.price + d.price * k }, edge));
      return plain(
        GANN_FAN.map(([, h], k) => seg(p0, ends[k]!, { color: hues.tone?.(h) })),
        ends.slice(1).map((e, k) => ({ pts: [p0, ends[k]!, e], color: hues.tone?.(GANN_FAN[k + 1]![1]), alpha: FILL / 2 })),
      );
    }
    case "xabcd_pattern":
    case "cypher_pattern":
      return harmonic(o);
    case "head_and_shoulders": {
      const [, , t1, , t2] = pts as Point[];
      return plain(
        [...chain(pts), seg(rayEnd(t2!, t1!, edge), rayEnd(t1!, t2!, edge), { dashed: true })],
        [{ pts: [t1!, pts[3]!, t2!], alpha: FILL }],
      );
    }
    case "abcd_pattern": {
      const [a, b, c, d] = pts as [Point, Point, Point, Point];
      return plain([...chain(pts), seg(a, c, { dashed: true }), seg(b, d, { dashed: true })]);
    }
    case "triangle_pattern": {
      const [a, b, c, d] = pts as [Point, Point, Point, Point];
      return plain([...chain(pts), seg(a, c), seg(b, d)], [{ pts: [a, b, d, c], alpha: FILL }]);
    }
    case "three_drives_pattern":
      return plain(chain(pts));
    case "elliott_impulse_wave":
    case "elliott_correction_wave":
    case "elliott_triangle_wave":
    case "elliott_double_combo_wave":
    case "elliott_triple_combo_wave":
      return plain(chain(pts));
    case "cyclic_lines": {
      const step = p1.i - p0.i;
      if (Math.abs(step) < 1e-6) return plain([seg({ i: p0.i, price: edge.p0 }, { i: p0.i, price: edge.p1 })]);
      const segs: Seg[] = [];
      for (let i = p0.i, n = 0; i <= edge.i1 && n < 400; i += Math.abs(step), n++) segs.push(seg({ i, price: edge.p0 }, { i, price: edge.p1 }));
      return plain([...segs, seg(p0, p1, { dashed: true })]);
    }
    case "time_cycles": {
      // Half circles of point 0 to point 1's span along point 0's price, repeated to the window's edges.
      const [a, b] = [s.to(p0), s.to(p1)];
      const d = Math.abs(b[0] - a[0]);
      if (d < 1) return plain([seg(p0, p1)]);
      const segs: Seg[] = [];
      const first = a[0] - Math.ceil((a[0] - s.to({ i: edge.i0, price: 0 })[0]) / d) * d;
      for (let x = first, n = 0; x <= s.to({ i: edge.i1, price: 0 })[0] && n < 200; x += d, n++)
        segs.push(...chain(arcPts([x + d / 2, a[1]], d / 2, d / 2, 0, Math.PI, 24).map(s.from)));
      segs.push(seg({ i: edge.i0, price: p0.price }, { i: edge.i1, price: p0.price }, { alpha: 0.5 }));
      return plain(segs);
    }
    case "sine_line": {
      // Point 0 a crest, point 1 the trough after it: half a period, repeated across the window.
      const half = p1.i - p0.i;
      if (Math.abs(half) < 1e-6) return plain([seg(p0, p1)]);
      const [c, amp] = [(p0.price + p1.price) / 2, (p0.price - p1.price) / 2];
      const n = Math.min(Math.ceil(((edge.i1 - edge.i0) / Math.abs(half)) * 16), 2000);
      const wave = Array.from({ length: n + 1 }, (_, k): Point => {
        const i = edge.i0 + ((edge.i1 - edge.i0) * k) / n;
        return { i, price: c + amp * Math.cos((Math.PI * (i - p0.i)) / half) };
      });
      return plain(chain(wave));
    }
    case "position_forecast": {
      // A curve leaving the entry level and rising (or falling) into the target, an arrowhead on it.
      const curve = bezier([p0, { i: p1.i, price: p0.price }, p1]);
      const shape = head(curve.at(-4)!, p1, s, 10, false);
      shape.segs.unshift(...chain(curve));
      return shape;
    }
    case "bars_pattern":
      // Each bar's high to low over the span, moved so the first open sits at point 0.
      return o.fit.length ? plain(o.fit.slice(0, o.fit.length - (o.fit.length % 2)).flatMap((q, k) => (k % 2 ? [] : [seg(q, o.fit[k + 1]!)]))) : plain([seg(p0, p1, { dashed: true })]);
    case "ghost_feed": {
      // Bars along each leg, the body from where it starts to where it ends, up or down by its direction.
      const segs: Seg[] = [];
      const fills: Fill[] = [];
      for (let k = 1; k < pts.length; k++) {
        const [a, b] = [pts[k - 1]!, pts[k]!];
        const n = Math.max(Math.round(Math.abs(b.i - a.i)), 1);
        for (let j = 0; j < n; j++) {
          const [o0, c0] = [lerp(a, b, j / n).price, lerp(a, b, (j + 1) / n).price];
          const i = a.i + ((b.i - a.i) * (j + 0.5)) / n;
          const color = c0 >= o0 ? hues.up : hues.down;
          const wick = Math.abs(c0 - o0) * 0.6 + 1e-9;
          segs.push(seg({ i, price: Math.max(o0, c0) + wick }, { i, price: Math.min(o0, c0) - wick }, { color }));
          fills.push({ pts: [{ i: i - 0.35, price: o0 }, { i: i + 0.35, price: o0 }, { i: i + 0.35, price: c0 }, { i: i - 0.35, price: c0 }], color, alpha: 1 });
        }
      }
      return plain(segs, fills);
    }
    case "sector": {
      const [c, e, f] = [s.to(p0), s.to(p1), s.to(p2)];
      const R = Math.hypot(e[0] - c[0], e[1] - c[1]);
      const [a0, a1] = [Math.atan2(e[1] - c[1], e[0] - c[0]), Math.atan2(f[1] - c[1], f[0] - c[0])];
      const span = ((a1 - a0 + 3 * Math.PI) % (2 * Math.PI)) - Math.PI;
      const arc = arcPts(c, R, R, a0, a0 + span, 32).map(s.from);
      return plain([seg(p0, arc[0]!), ...chain(arc), seg(arc.at(-1)!, p0)], [{ pts: [p0, ...arc], alpha: FILL }]);
    }
    case "anchored_vwap":
      return o.fit.length > 1 ? plain(chain(o.fit)) : plain([]);
    case "fixed_range_volume_profile":
    case "anchored_volume_profile": {
      // `fit` is each row's box, low-left then high-right corner; its last pair the point of control's line.
      const boxes: Fill[] = [];
      const segs: Seg[] = [];
      const rows = o.fit.length - 2;
      for (let k = 0; k + 1 < rows; k += 2) {
        const [lo, hi] = [o.fit[k]!, o.fit[k + 1]!];
        boxes.push({ pts: [lo, { i: hi.i, price: lo.price }, hi, { i: lo.i, price: hi.price }], alpha: 0.35 });
      }
      if (o.fit.length >= 2) segs.push(seg(o.fit.at(-2)!, o.fit.at(-1)!, { color: hues.tone?.("pink") ?? hues.down }));
      if (o.tool === "fixed_range_volume_profile") segs.push(seg({ i: p0.i, price: edge.p0 }, { i: p0.i, price: edge.p1 }, { alpha: 0.3 }), seg({ i: p1.i, price: edge.p0 }, { i: p1.i, price: edge.p1 }, { alpha: 0.3 }));
      return plain(segs, boxes);
    }
    case "price_range":
    case "date_range":
    case "date_and_price_range": {
      const hue = (o.tool === "date_range" ? p1.i >= p0.i : p1.price >= p0.price) ? hues.up : hues.down;
      const [mi, mp] = [(p0.i + p1.i) / 2, (p0.price + p1.price) / 2];
      const box = [p0, { i: p1.i, price: p0.price }, p1, { i: p0.i, price: p1.price }];
      const segs: Seg[] = [];
      if (o.tool !== "date_range") segs.push(seg({ i: mi, price: p0.price }, { i: mi, price: p1.price }, { color: hue }));
      if (o.tool !== "price_range") segs.push(seg({ i: p0.i, price: mp }, { i: p1.i, price: mp }, { color: hue }));
      if (o.tool === "price_range") segs.push(seg(box[0]!, box[1]!, { color: hue }), seg(box[3]!, box[2]!, { color: hue }));
      if (o.tool === "date_range") segs.push(seg(box[0]!, box[3]!, { color: hue }), seg(box[1]!, box[2]!, { color: hue }));
      return { segs, fills: [{ pts: box, color: hue, alpha: FILL }] };
    }
    case "brush":
      return plain(chain(pts));
    case "highlighter":
      return plain(chain(pts, { width: 20, alpha: 0.2 }));
    case "arrow": {
      const shape = head(p0, p1, s, 10, false);
      shape.segs.unshift(seg(p0, p1));
      return shape;
    }
    case "arrow_marker": {
      // A fat arrow: a shaft a quarter of its head's width, the head a quarter of its length.
      const [a, b] = [s.to(p0), s.to(p1)];
      const len = Math.hypot(b[0] - a[0], b[1] - a[1]);
      if (len < 1) return plain([]);
      const [ux, uy] = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
      const [hl, w] = [Math.min(Math.max(len * 0.25, 12), 40), Math.min(Math.max(len * 0.12, 6), 18)];
      const at = (t: number, n: number): S => [a[0] + ux * t - uy * n, a[1] + uy * t + ux * n];
      const poly = [at(0, w / 4), at(len - hl, w / 4), at(len - hl, w), at(len, 0), at(len - hl, -w), at(len - hl, -w / 4), at(0, -w / 4)].map(s.from);
      return plain(ring(poly), [{ pts: poly, alpha: 1 }]);
    }
    case "arrow_mark_up":
    case "arrow_mark_down": {
      // A filled 14 px arrow under (up) or over (down) its point, pointing at it.
      const sign = o.tool === "arrow_mark_up" ? 1 : -1;
      const poly = mark(p0, s, [[0, 0], [7, -7 * sign], [3, -7 * sign], [3, -16 * sign], [-3, -16 * sign], [-3, -7 * sign], [-7, -7 * sign]].map(([u, v]): S => [u!, v! - 2 * sign]));
      return plain([], [{ pts: poly, alpha: 1 }]);
    }
    case "rotated_rectangle": {
      // Points 0 and 1 the midline of two sides, point 2 the half-width off it.
      const [a, b, c] = [s.to(p0), s.to(p1), s.to(p2)];
      const len = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
      const [nx, ny] = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
      const w = (c[0] - a[0]) * nx + (c[1] - a[1]) * ny;
      const poly = [
        [a[0] + nx * w, a[1] + ny * w],
        [b[0] + nx * w, b[1] + ny * w],
        [b[0] - nx * w, b[1] - ny * w],
        [a[0] - nx * w, a[1] - ny * w],
      ].map((q) => s.from(q as S));
      return plain(ring(poly), [{ pts: poly, alpha: FILL }]);
    }
    case "path": {
      const shape = head(pts.at(-2)!, pts.at(-1)!, s, 10, false);
      shape.segs.unshift(...chain(pts));
      return shape;
    }
    case "circle": {
      const [c, e] = [s.to(p0), s.to(p1)];
      const circle = arcPts(c, Math.hypot(e[0] - c[0], e[1] - c[1]), Math.hypot(e[0] - c[0], e[1] - c[1]), 0, 2 * Math.PI, 72).map(s.from);
      return plain(chain(circle), [{ pts: circle, alpha: FILL }]);
    }
    case "ellipse": {
      // Points 0 and 1 one axis, point 2's distance off it the other half-axis.
      const [a, b, c] = [s.to(p0), s.to(p1), s.to(p2)];
      const centre: S = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
      const rx = Math.hypot(b[0] - a[0], b[1] - a[1]) / 2 || 1;
      const tilt = Math.atan2(b[1] - a[1], b[0] - a[0]);
      const ry = Math.abs(-(c[0] - centre[0]) * Math.sin(tilt) + (c[1] - centre[1]) * Math.cos(tilt));
      const ellipse = arcPts(centre, rx, ry, 0, 2 * Math.PI, 72, tilt).map(s.from);
      return plain(chain(ellipse), [{ pts: ellipse, alpha: FILL }]);
    }
    case "polyline":
      return plain(ring(pts), [{ pts, alpha: FILL }]);
    case "triangle":
      return plain(ring(pts), [{ pts, alpha: FILL }]);
    case "arc": {
      // The circle's arc from point 0 to point 1 through point 2, its chord filled.
      const [a, b, c] = [s.to(p0), s.to(p1), s.to(p2)];
      const circle = circleThrough(a, c, b);
      if (!circle) return plain([seg(p0, p1)]);
      const ang = (q: S) => Math.atan2(q[1] - circle.c[1], q[0] - circle.c[0]);
      const [t0, t1, tc] = [ang(a), ang(b), ang(c)];
      const norm = (t: number) => ((t - t0) % (2 * Math.PI) + 2 * Math.PI) % (2 * Math.PI);
      const span = norm(tc) < norm(t1) ? norm(t1) : norm(t1) - 2 * Math.PI;
      const arc = arcPts(circle.c, circle.r, circle.r, t0, t0 + span, 48).map(s.from);
      return plain(chain(arc), [{ pts: arc, alpha: FILL }]);
    }
    case "curve":
      return plain(chain(bezier([p0, p2, p1])));
    case "double_curve":
      return plain(chain(bezier([p0, p2, pts[3]!, p1])));
    case "note":
      // A 1 px line from the anchor to the label, in the line colour.
      return plain([seg(p0, p1)]);
    case "pin":
    case "comment":
    case "emoji":
    case "sticker":
    case "icon":
    case "table":
      return plain([]);
    case "price_note":
      return plain([seg(p0, p1)]);
    case "callout": {
      // The pointer is the box's border.
      const border = split(textOf(o).border ?? o.color);
      return plain([seg(p0, p1, { color: border.color, alpha: border.alpha })]);
    }
    case "price_label":
      return plain([]);
    case "signpost":
      // A post from its bar's price up 40 px to the sign.
      return plain([seg(p0, mark(p0, s, [[0, 40]])[0]!)]);
    case "flag_mark": {
      const flag = mark(p0, s, [[0, 0], [0, 24], [16, 24], [11, 18], [16, 12], [0, 12]]);
      return plain([seg(flag[0]!, flag[1]!)], [{ pts: flag.slice(1), alpha: 1 }]);
    }
  }
}

const span = (rows: Row[], i0: number, i1: number): [number, number] => [Math.max(Math.round(Math.min(i0, i1)), 0), Math.min(Math.round(Math.max(i0, i1)), rows.length - 1)];

/** Bars `p0.i` to `p1.i`'s highs and lows as pairs, moved so the first bar's open is at `p0`'s price. */
export function barsPattern(rows: Row[], p0: Point, p1: Point): Point[] {
  const [from, to] = span(rows, p0.i, p1.i);
  if (to < from) return [];
  const shift = p0.price - rows[from]!.o;
  const out: Point[] = [];
  for (let i = from; i <= to; i++) out.push({ i, price: rows[i]!.h + shift }, { i, price: rows[i]!.l + shift });
  return out;
}

const MINUS = "−";
const signed = (v: number, text: string) => (v < 0 ? `${MINUS}${text}` : text);

/** The time span: days, hours, minutes and seconds, the zero ones left out, negative going back. */
export function timeSpan(seconds: number): string {
  const s = Math.round(Math.abs(seconds));
  const parts = [
    [Math.floor(s / 86400), "d"],
    [Math.floor((s % 86400) / 3600), "h"],
    [Math.floor((s % 3600) / 60), "m"],
    [s % 60, "s"],
  ]
    .filter(([n]) => n !== 0)
    .map(([n, unit]) => `${n}${unit}`);
  return signed(seconds, parts.join(" ") || "0m");
}

/**
 * A measure from `a` to `b` in the words: the price line (change,
 * percent of `a`, ticks), the time line (bars, span) and the volume between.
 */
export function rangeReadout(rows: Row[], a: Point, b: Point, tick: number, fmt: (price: number) => string): { price: string; time: string; vol: string } {
  const change = b.price - a.price;
  const pct = a.price === 0 ? 0 : (100 * change) / Math.abs(a.price);
  const ticks = tick > 0 ? Math.round(Math.abs(change) / tick) : 0;
  const bars = Math.round(b.i - a.i);
  const time = (i: number) => rows[Math.min(Math.max(Math.round(i), 0), rows.length - 1)]?.t ?? 0;
  const [from, to] = [Math.max(Math.round(Math.min(a.i, b.i)), 0), Math.min(Math.round(Math.max(a.i, b.i)), rows.length - 1)];
  let sum = 0;
  for (let i = from; i <= to; i++) sum += rows[i]!.v;
  return {
    price: `${signed(change, fmt(Math.abs(change)))} (${signed(change, Math.abs(pct).toFixed(2))}%) ${signed(change, String(ticks))}`,
    time: `${signed(bars, String(Math.abs(bars)))} bars, ${timeSpan(time(b.i) - time(a.i))}`,
    vol: `Vol ${volume(sum)}`,
  };
}

/**
 * A forecast's verdict: `success` once a bar after the entry
 * reaches the target by the target's bar, `failure` when that bar has closed
 * without it, else none yet; and the span it gives itself.
 */
export function forecast(rows: Row[], a: Point, b: Point): { status: "success" | "failure" | null; span: string } {
  const up = b.price >= a.price;
  const [from, to] = [Math.max(Math.round(a.i) + 1, 0), Math.round(b.i)];
  let status: "success" | "failure" | null = null;
  for (let i = from; i <= Math.min(to, rows.length - 1) && !status; i++) if (up ? rows[i]!.h >= b.price : rows[i]!.l <= b.price) status = "success";
  if (!status && to <= rows.length - 1) status = "failure";
  return { status, span: timeSpan(timeAt(rows, b.i) - timeAt(rows, a.i)) };
}

/** Bar `i`'s time, a bar past the last stepping on by the last bar's length. */
function timeAt(rows: Row[], i: number): number {
  const k = Math.max(Math.round(i), 0);
  const last = rows.length - 1;
  if (k <= last) return rows[k]?.t ?? 0;
  const step = last > 0 ? rows[last]!.t - rows[last - 1]!.t : 0;
  return (rows[last]?.t ?? 0) + (k - last) * step;
}

/** A line's angle on screen in degrees, up positive, as the trend angle reads it. */
export const screenAngle = (ax: number, ay: number, bx: number, by: number) => (Math.atan2(ay - by, bx - ax) * 180) / Math.PI;

/**
 * The tags a drawing reads out over the plot: at a point, `side` the way they
 * stack from it, one string a row. `look` is how a text drawing shows its
 * label: a note's box, a comment's bubble, a table's cells, an emoji, a
 * sticker or an icon; a pattern's letters are `letter`.
 */
export type Tag = {
  at: Point;
  side: "above" | "below" | "right" | "left" | "center";
  rows: string[];
  color?: string;
  look?: "letter" | "chip" | "box" | "bubble" | "table" | "emoji" | "sticker" | "icon";
  /** A note's or callout's settings rows, resolved. */
  text?: TextStyle;
};

/** The tools whose words take the Text tab rows. */
export const TEXT_TOOLS: ReadonlySet<DrawingTool> = new Set(["note", "callout"]);

/** `#RRGGBB` at alpha `a`, as `#RRGGBBAA`. */
export const withAlpha = (hex: string, a: number) => `${hex.slice(0, 7)}${Math.round(Math.min(Math.max(a, 0), 1) * 255).toString(16).padStart(2, "0")}`;
/** `#RRGGBB[AA]` as its colour and alpha. */
export const split = (hex: string) => ({ color: hex.slice(0, 7), alpha: hex.length === 9 ? parseInt(hex.slice(7), 16) / 255 : 1 });

/** A note's Label background and border, each at 100%; the border 1 px when on. */
export const NOTE_LABEL = { background: "#2e2e2e", border: "#4a4a4a" };

/**
 * A note's or callout's rows as drawn: the kernel's, else
 * defaults: 14 px, a note's words
 * rgb(219,219,219) on its label background with no border (1 px when on), a
 * callout's white words in a box filled with its border colour at 0.7, its
 * border the drawing's colour at the second of four thicknesses.
 */
export function textOf(o: { tool?: string; color: string; text?: TextStyle }): TextStyle {
  if (o.text) return o.text;
  const callout = o.tool === "callout";
  return {
    color: callout ? "#ffffff" : "#dbdbdb",
    size: 14,
    bold: false,
    italic: false,
    background: callout ? withAlpha(o.color, 0.7) : NOTE_LABEL.background,
    border: callout ? o.color : null,
    border_width: callout ? 2 : 1,
    wrap: false,
    title: null,
    visibility: null,
  };
}

/** Whether a drawing kept to `v`'s intervals shows on the chart's interval `tf` (`5s`, `5m`, `1h`, `D`, `3M`). */
export function visibleOn(v: Visibility | null | undefined, tf: string | null | undefined): boolean {
  const [, count = "", unit = ""] = (tf && /^(\d*)([smhDWMY])$/.exec(tf)) || [];
  if (!v || !unit) return true;
  const n = Number(count || 1) * (unit === "Y" ? 12 : 1);
  const span = { s: v.seconds, m: v.minutes, h: v.hours, D: v.days, W: v.weeks, M: v.months, Y: v.months }[unit];
  return !!span && n >= span[0] && n <= span[1];
}

/** Each pattern's point names; an empty name is unlabelled. */
const NAMES: Partial<Record<DrawingTool, string[]>> = {
  xabcd_pattern: ["X", "A", "B", "C", "D"],
  cypher_pattern: ["X", "A", "B", "C", "D"],
  abcd_pattern: ["A", "B", "C", "D"],
  triangle_pattern: ["A", "B", "C", "D"],
  head_and_shoulders: ["", "Left Shoulder", "", "Head", "", "Right Shoulder", ""],
  three_drives_pattern: ["", "1", "", "2", "", "3", ""],
  elliott_impulse_wave: ["0", "1", "2", "3", "4", "5"],
  elliott_correction_wave: ["0", "A", "B", "C"],
  elliott_triangle_wave: ["0", "A", "B", "C", "D", "E"],
  elliott_double_combo_wave: ["0", "W", "X", "Y"],
  elliott_triple_combo_wave: ["0", "W", "X", "Y", "X", "Z"],
};

/** A point's label goes above a peak and below a trough. */
const peakSide = (pts: Point[], k: number): "above" | "below" => {
  const p = pts[k]!;
  const near = [pts[k - 1], pts[k + 1]].filter((q): q is Point => q !== undefined);
  return near.every((q) => q.price <= p.price) ? "above" : "below";
};

/** |a→b| over |c→d| in price, as a harmonic's legs read. */
const ratio = (a: Point, b: Point, c: Point, d: Point) => (Math.abs(c.price - d.price) < 1e-12 ? "" : (Math.abs(b.price - a.price) / Math.abs(d.price - c.price)).toFixed(3));

/**
 * A drawing's readouts: a measure's over its box (above going up, else
 * below), an info line's beside its end, a fib's ratio and price at each
 * level's left end, a regression's r under its lower band, a pattern's
 * letters and a text drawing's label. The trend angle's degrees are the
 * page's, which knows the screen.
 */
export function tagsOf(o: Drawing, rows: Row[], tick: number, fmt: (price: number) => string, hues: Hues, edge?: Edge): Tag[] {
  const [p0, p1] = o.points as [Point, Point];
  const label = o.label ?? "";
  if (o.tool === "price_range" || o.tool === "date_range" || o.tool === "date_and_price_range") {
    const read = rangeReadout(rows, p0, p1, tick, fmt);
    const rising = o.tool === "date_range" ? true : p1.price >= p0.price;
    const hue = (o.tool === "date_range" ? p1.i >= p0.i : rising) ? hues.up : hues.down;
    const words = o.tool === "price_range" ? [read.price] : o.tool === "date_range" ? [read.time, read.vol] : [read.price, read.time, read.vol];
    const at = { i: (p0.i + p1.i) / 2, price: rising ? Math.max(p0.price, p1.price) : Math.min(p0.price, p1.price) };
    return [{ at, side: rising ? "above" : "below", rows: words, color: hue }];
  }
  if (o.tool === "position_forecast") {
    const read = forecast(rows, p0, p1);
    const day = (i: number) => new Date(timeAt(rows, i) * 1000).toISOString().slice(0, 10);
    const change = p1.price - p0.price;
    const pct = p0.price === 0 ? 0 : (100 * change) / Math.abs(p0.price);
    const up = change >= 0;
    const tags: Tag[] = [
      { at: p0, side: up ? "below" : "above", rows: [fmt(p0.price), day(p0.i)], look: "chip" },
      { at: p1, side: up ? "above" : "below", rows: [`${signed(change, fmt(Math.abs(change)))} (${signed(change, Math.abs(pct).toFixed(2))}%) in ${read.span}`, `${fmt(p1.price)} · ${day(p1.i)}`], look: "chip" },
    ];
    // The verdict sits over the target's chip, 44 px further out.
    if (read.status && edge?.py)
      tags.push({ at: { i: p1.i, price: p1.price + ((up ? 1 : -1) * 44) / edge.py }, side: up ? "above" : "below", rows: [read.status === "success" ? "✓ SUCCESS" : "✕ FAILURE"], color: read.status === "success" ? hues.up : hues.down, look: "chip" });
    return tags;
  }
  if (o.tool === "info_line") {
    const read = rangeReadout(rows, p0, p1, tick, fmt);
    return [{ at: p1, side: "right", rows: [read.price, read.time] }];
  }
  if (o.tool === "fib_circles") {
    const c = mid(p0, p1);
    const hp = Math.abs(p1.price - c.price);
    return o.levels.map((r) => ({ at: { i: c.i, price: c.price - hp * r }, side: "above" as const, rows: [String(r)], color: levelHue(o, hues, r) }));
  }
  if (o.tool === "trend_based_fib_extension" || o.tool === "fib_channel") {
    return o.levels.map((r) => {
      const at: Point =
        o.tool === "fib_channel"
          ? { i: Math.min(p0.i, p1.i), price: along(p0, p1, Math.min(p0.i, p1.i)) + r * channelOffset(o) }
          : { i: Math.min(p1.i, o.points[2]!.i), price: extensionPrice(o, r) };
      return { at, side: "right", rows: [`${r} (${fmt(at.price)})`], color: hues.level(r) };
    });
  }
  if (o.tool === "fib_time_zone" || o.tool === "trend_based_fib_time") {
    const base = o.tool === "fib_time_zone" ? p0.i : o.points[2]!.i;
    const low = edge ? edge.p0 + (edge.p1 - edge.p0) * 0.02 : Math.min(...o.points.map((p) => p.price));
    return o.levels.map((r) => ({ at: { i: base + r * (p1.i - p0.i), price: low }, side: "right", rows: [String(r)], color: levelHue(o, hues, r) }));
  }
  if (o.tool === "gann_box") {
    return o.levels.map((r) => ({ at: { i: Math.min(p0.i, p1.i), price: lerp(p0, p1, r).price }, side: "left", rows: [String(r)], color: levelHue(o, hues, r) }));
  }
  const names = NAMES[o.tool];
  if (names) {
    // A chart pattern's names and ratios are the filled chips; a wave's numbers are bare.
    const look = o.tool.startsWith("elliott") ? ("letter" as const) : ("chip" as const);
    const tags: Tag[] = names.flatMap((name, k) => (name && o.points[k] ? [{ at: o.points[k]!, side: peakSide(o.points, k), rows: [name], look }] : []));
    if (o.tool === "xabcd_pattern" || o.tool === "cypher_pattern") {
      const [x, a, b, c, d] = o.points as [Point, Point, Point, Point, Point];
      for (const [m, n, text] of [
        [x, b, ratio(a, b, x, a)],
        [a, c, ratio(b, c, a, b)],
        [b, d, ratio(c, d, b, c)],
        [x, d, ratio(a, d, x, a)],
      ] as [Point, Point, string][])
        if (text) tags.push({ at: mid(m, n), side: "center", rows: [text], look: "chip" });
    }
    return tags;
  }
  if (o.tool === "regression_trend" && o.r !== null && o.fit.length === 6) return [{ at: o.fit[4]!, side: "below", rows: [o.r.toFixed(2)] }];
  if (o.tool === "anchored_vwap" && o.fit.length) return [{ at: o.fit.at(-1)!, side: "right", rows: ["VWAP", fmt(o.fit.at(-1)!.price)] }];
  if (o.tool === "sector") {
    const read = rangeReadout(rows, p0, p1, tick, fmt);
    return [{ at: p1, side: "right", rows: [read.price] }];
  }
  switch (o.tool) {
    case "note":
      return [{ at: p1, side: "right", rows: label.split("\n"), look: "box", text: textOf(o) }];
    case "comment":
      return [{ at: p0, side: "above", rows: label.split("\n"), look: "bubble" }];
    case "callout":
      return [{ at: p1, side: "center", rows: label.split("\n"), look: "bubble", text: textOf(o) }];
    case "pin":
      return label ? [{ at: p0, side: "above", rows: [label], look: "box" }] : [{ at: p0, side: "above", rows: ["●"], look: "letter" }];
    case "price_note":
      return [{ at: p1, side: "right", rows: [fmt(p0.price)], look: "box" }];
    case "price_label":
      return [{ at: p0, side: "above", rows: [fmt(p0.price)], look: "bubble" }];
    case "signpost":
      return [{ at: p0, side: "above", rows: [label], look: "bubble" }];
    case "table":
      return [{ at: p0, side: "right", rows: label.split("\n"), look: "table" }];
    case "emoji":
    case "sticker":
    case "icon":
      return [{ at: p0, side: "center", rows: [label], look: o.tool }];
  }
  return [];
}
