// The chart objects the kernel serves, turned into what the renderer draws.
// Pure: the anchors arrive in time and price, and leave in bar index and price,
// because the marks live on an index axis and a time never sits on a bar.
import { admits, barsPattern, isDrawingTool, shapeOf, type DrawingTool, type Edge } from "./drawings";
import { COMPUTED, fitOfValue, type DrawingValue } from "./figures";
import { stepOf } from "./frame";
import type { Row } from "@taji/plugin";
import type { Palette } from "./palette";
import type { TextStyle } from "./acts";

/** One row of `chart/<pane>/objects`. */
export type ObjectRow = { id: string; kind: string; node: string };

/**
 * The rows that have an object body. The list also carries trading lines,
 * whose node is under `trading/`; a one-chart desk names its objects without
 * the pane id.
 */
export function annotations(rows: ObjectRow[]): ObjectRow[] {
  return rows.filter((o) => o.node.startsWith("desk/") && o.node.endsWith(`/objects/${o.id}`));
}

/** One `chart/<pane>/objects/<id>` body, as the wire writes it. */
export type ObjectBody = {
  label?: string | null;
  primitive?: { kind?: string; payload?: Anchors };
  style?: { color?: number | string; width?: number | string; line_style?: string; opacity?: number; text?: TextStyle };
  /** Who sees it: one pane, the desk's charts, every desk (the No sync, Sync in layout, Sync globally). */
  scope?: { kind?: "pane" | "desk" | "global" };
  /** The named group of drawings it sits in. */
  group?: string | null;
  /** Its paint order among the chart's drawings, the Visual order: higher draws over lower. */
  z_index?: number;
};

type Anchor = { kind?: string; price?: number; time?: number };
type Anchors = {
  anchor?: Anchor;
  a?: Anchor;
  b?: Anchor;
  extend_left?: boolean;
  extend_right?: boolean;
  levels?: number[];
  tool?: string;
  points?: Anchor[];
  side?: string;
  entry?: Anchor;
  end?: Anchor;
  stop?: number;
  target?: number;
};

export type Stroke = { color: string; opacity: number; dashed: boolean; width: number };
export type Point = { i: number; price: number };
type Line = Pick<Palette, "hline" | "stroke">;

/** `text` a note's or callout's settings rows as the kernel keeps them, absent its tool's defaults. */
export type DrawnObject = Stroke & { id: string; label: string | null; text?: TextStyle } & (
    | { kind: "horizontal"; price: number }
    | { kind: "vertical"; i: number }
    | { kind: "trendline"; a: Point; b: Point; extendLeft: boolean; extendRight: boolean }
    | { kind: "rectangle"; a: Point; b: Point }
    | { kind: "fib"; a: Point; b: Point; levels: number[]; extendRight: boolean }
    | { kind: "text"; at: Point }
    /** The other tools; `fit` what it reads off the bars (`fitOf`), the kernel's figures for some, `r` a regression's Pearson's r. */
    | { kind: "drawing"; tool: DrawingTool; points: Point[]; levels: number[]; fit: Point[]; r: number | null }
    /** `end` is the box's right edge, a bar index. */
    | { kind: "position"; side: "long" | "short"; entry: Point; end: number; stop: number; target: number }
  );

/** A fib level's price: ratio 0 is `a`, 1 is `b`. */
export const levelPrice = (o: { a: Point; b: Point }, r: number) => o.a.price + r * (o.b.price - o.a.price);

/** The style words a client may post, for a kernel that answers in words. */
export const WIDTHS = { thin: 1, medium: 1.5, thick: 2.5 } as const;

/**
 * `style` as the page draws it. The kernel answers `color` as one packed
 * 0xAARRGGBB integer and `width` as pixels (`medium`
 * posts, `2.0` reads back), and the alpha byte multiplies `opacity` — that
 * precedence is the kernel's own, stated on `AnnotationStyle`. What the kernel
 * leaves unset is the palette's.
 */
export function strokeOf(style: ObjectBody["style"], line: Line): Stroke {
  const raw = style?.color;
  let color = line.hline;
  let alpha = 1;
  if (typeof raw === "number") {
    color = `#${(raw & 0xffffff).toString(16).padStart(6, "0")}`;
    alpha = ((raw >>> 24) & 0xff) / 255;
  } else if (typeof raw === "string" && raw !== "") {
    color = raw;
  }
  const width = typeof style?.width === "number" ? style.width : ((WIDTHS as Record<string, number>)[String(style?.width)] ?? line.stroke);
  return {
    color,
    opacity: alpha * (typeof style?.opacity === "number" ? style.opacity : 1),
    dashed: typeof style?.line_style === "string" && style.line_style !== "solid",
    width: Math.max(width, 0.5),
  };
}

/**
 * `style` as `update_annotation` takes it back: a hex colour (the alpha byte
 * folded into `opacity`) and the width word nearest the kernel's pixels.
 */
export function postedStyle(style: ObjectBody["style"], line: Line) {
  const stroke = strokeOf(style, line);
  const px = typeof style?.width === "number" ? style.width : stroke.width;
  const width: keyof typeof WIDTHS = px < 1.25 ? "thin" : px < 2.25 ? "medium" : "thick";
  const lineStyle = style?.line_style === "dashed" || style?.line_style === "dotted" ? style.line_style : "solid";
  return { color: stroke.color, opacity: stroke.opacity, width, line_style: lineStyle as "solid" | "dashed" | "dotted", ...(style?.text ? { text: style.text } : {}) };
}

/**
 * Where a UTC second sits on the index axis: between its neighbours by linear
 * interpolation, before the first on its gap and past the last on the bars' usual step (`stepOf`) — an anchor
 * the loaded window does not cover still draws in the right place.
 */
export function indexAt(rows: Row[], time: number): number {
  if (rows.length === 0) return 0;
  if (rows.length === 1) return 0;
  const first = rows[0]!.t;
  const last = rows[rows.length - 1]!.t;
  if (time <= first) return (time - first) / Math.max(rows[1]!.t - first, 1);
  if (time >= last) return rows.length - 1 + (time - last) / Math.max(stepOf(rows), 1);
  let lo = 0;
  let hi = rows.length - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (rows[mid]!.t <= time) lo = mid;
    else hi = mid;
  }
  return lo + (time - rows[lo]!.t) / Math.max(rows[hi]!.t - rows[lo]!.t, 1);
}

/** `indexAt`'s inverse: a whole index is its bar's time; before the first, its gap; past the last, the usual step. */
export function barTime(rows: Row[], i: number): number {
  const last = rows.length - 1;
  if (last < 1) return rows[0]?.t ?? 0;
  if (i >= 0 && i <= last) {
    const lo = Math.min(Math.floor(i), last - 1);
    return rows[lo]!.t + (i - lo) * (rows[lo + 1]!.t - rows[lo]!.t);
  }
  return i > last ? rows[last]!.t + (i - last) * stepOf(rows) : rows[0]!.t + i * (rows[1]!.t - rows[0]!.t);
}

/**
 * The drawable objects, and how many the page did not know how to draw. The
 * primitive enum is `#[non_exhaustive]`: a kind this page has never seen is
 * skipped and counted, never guessed at.
 */
export function drawnObjects(
  rows: Row[],
  entries: ObjectRow[],
  bodies: (ObjectBody | undefined)[],
  line: Line,
  timeIndex: (rows: Row[], time: number) => number = indexAt,
  values: ReadonlyMap<string, DrawingValue> = new Map(),
): { objects: DrawnObject[]; unknown: number } {
  const layers: { o: DrawnObject; z: number }[] = [];
  let unknown = 0;
  entries.forEach((entry, at) => {
    const body = bodies[at];
    if (!body?.primitive) return; // not read yet; neither drawn nor unknown
    const drawn = drawnObject(rows, entry.id, body, line, timeIndex, values.get(entry.id));
    if (drawn) layers.push({ o: drawn, z: body.z_index ?? 0 });
    else unknown += 1;
  });
  return { objects: paintOrder(layers).map((one) => one.o), unknown };
}

/** A drawing's place in its chart's paint order: its `z_index`, a tie in the list's order. */
export type Layer = { id: string; z: number };
/** Bottom first: by `z`, stably, so the list's order breaks a tie. */
export const paintOrder = <T extends { z: number }>(layers: T[]): T[] => layers.toSorted((a, b) => a.z - b.z);
export type Visual = "front" | "back" | "forward" | "backward";
const Z_MIN = -32768;
const Z_MAX = 32767;

/**
 * The Visual order rows over a chart's drawings (`layers` in the list's order): the `z_index` posts that put
 * `id` there, one when one does, else every drawing renumbered; null when it is already there (the row disabled).
 */
export function reorder(layers: Layer[], id: string, act: Visual): Layer[] | null {
  const order = paintOrder(layers);
  const k = order.findIndex((one) => one.id === id);
  if (k < 0) return null;
  const t = act === "front" ? order.length - 1 : act === "back" ? 0 : act === "forward" ? k + 1 : k - 1;
  if (t === k || t < 0 || t >= order.length) return null;
  const want = order.filter((one) => one.id !== id);
  want.splice(t, 0, order[k]!);
  const [below, above] = [want[t - 1], want[t + 1]];
  const tries = [...(below ? [below.z + 1, below.z] : []), ...(above ? [above.z - 1, above.z] : [])];
  const same = (z: number) =>
    paintOrder(layers.map((one) => (one.id === id ? { ...one, z } : one))).every((one, n) => one.id === want[n]!.id);
  const z = tries.find((one) => one >= Z_MIN && one <= Z_MAX && same(one));
  if (z !== undefined) return [{ id, z }];
  return want.map((one, n) => ({ id: one.id, z: n })).filter((one) => layers.find((was) => was.id === one.id)!.z !== one.z);
}

function drawnObject(rows: Row[], id: string, body: ObjectBody, line: Line, timeIndex: (rows: Row[], time: number) => number, value?: DrawingValue): DrawnObject | null {
  const payload = body.primitive?.payload ?? {};
  const head = { id, label: body.label ?? null, ...strokeOf(body.style, line), ...(body.style?.text ? { text: body.style.text } : {}) };
  const point = (anchor: Anchor | undefined): Point => ({
    i: timeIndex(rows, anchor?.time ?? 0),
    price: anchor?.price ?? 0,
  });
  switch (body.primitive?.kind) {
    case "horizontal":
      return { ...head, kind: "horizontal", price: payload.anchor?.price ?? 0 };
    case "vertical":
      return { ...head, kind: "vertical", i: timeIndex(rows, payload.anchor?.time ?? 0) };
    case "trendline":
      return {
        ...head,
        kind: "trendline",
        a: point(payload.a),
        b: point(payload.b),
        extendLeft: payload.extend_left === true,
        extendRight: payload.extend_right === true,
      };
    case "rectangle":
      return { ...head, kind: "rectangle", a: point(payload.a), b: point(payload.b) };
    case "fib_retracement":
      return {
        ...head,
        kind: "fib",
        a: point(payload.a),
        b: point(payload.b),
        levels: payload.levels ?? [],
        extendRight: payload.extend_right === true,
      };
    case "text":
      return { ...head, kind: "text", at: point(payload.anchor) };
    case "drawing": {
      const tool = payload.tool;
      if (!isDrawingTool(tool) || !admits(tool, payload.points?.length ?? 0)) return null;
      const points = payload.points!.map(point);
      const fit = fitOf(rows, tool, points, value, (time) => timeIndex(rows, time));
      return { ...head, kind: "drawing", tool, points, levels: payload.levels ?? [], ...fit };
    }
    case "position":
      return {
        ...head,
        kind: "position",
        side: payload.side === "short" ? "short" : "long",
        entry: point(payload.entry),
        end: timeIndex(rows, payload.end?.time ?? 0),
        stop: payload.stop ?? 0,
        target: payload.target ?? 0,
      };
    default:
      return null;
  }
}

/**
 * What a drawing reads off the bars under it: a regression's lines, a VWAP and a volume profile the kernel's
 * (`drawings/values`, its row `value`, placed by `index`), a bars pattern's bars.
 */
export function fitOf(rows: Row[], tool: DrawingTool, points: Point[], value?: DrawingValue, index: (time: number) => number = (time) => indexAt(rows, time)): { fit: Point[]; r: number | null } {
  if (COMPUTED.has(tool)) return fitOfValue(value, index);
  const [p0, p1] = points as [Point, Point];
  if (tool === "bars_pattern") return { fit: barsPattern(rows, p0, p1), r: null };
  return { fit: [], r: null };
}

/** Plot pixels for an index and a price, and the indices the plot spans. */
export type Scales = { x: (i: number) => number; y: (price: number) => number; i0: number; i1: number; p0?: number; p1?: number };

/** How near a click must land on a drawing's stroke to pick it, in px. */
export const HIT = 5;

function toSegment(px: number, py: number, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax;
  const dy = by - ay;
  const t = dx === 0 && dy === 0 ? 0 : Math.min(1, Math.max(0, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)));
  return Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
}

/** A trendline's drawn ends: its anchors, carried to the plot's edges where it extends. */
function trendEnds(o: Extract<DrawnObject, { kind: "trendline" }>, at: Scales): [Point, Point] {
  const [a, b] = o.a.i <= o.b.i ? [o.a, o.b] : [o.b, o.a];
  const slope = (b.price - a.price) / Math.max(b.i - a.i, 1e-9);
  const along = (i: number): Point => ({ i, price: a.price + slope * (i - a.i) });
  return [o.extendLeft ? along(Math.min(at.i0, a.i)) : a, o.extendRight ? along(Math.max(at.i1, b.i)) : b];
}

/** A fib's level segments: from its earlier anchor to its later, or to the plot's right edge when extended. */
export function fibSegments(o: { a: Point; b: Point; levels: number[]; extendRight: boolean }, i1: number): [Point, Point][] {
  const from = Math.min(o.a.i, o.b.i);
  const to = o.extendRight ? Math.max(i1, o.a.i, o.b.i) : Math.max(o.a.i, o.b.i);
  return o.levels.map((r) => {
    const price = levelPrice(o, r);
    return [
      { i: from, price },
      { i: to, price },
    ];
  });
}

/**
 * The drawing whose stroke passes within `HIT` px of the point, the nearest if several do. A position is hit anywhere
 * in its boxes, or with `edges` (the hover's hand) by their edges alone.
 */
export function hitObject(objects: DrawnObject[], px: number, py: number, at: Scales, edges = false): string | null {
  let best: string | null = null;
  let closest = HIT;
  const seg = (p: Point, q: Point) => toSegment(px, py, at.x(p.i), at.y(p.price), at.x(q.i), at.y(q.price));
  for (const o of objects) {
    let d: number;
    if (o.kind === "horizontal") d = Math.abs(at.y(o.price) - py);
    else if (o.kind === "vertical") d = Math.abs(at.x(o.i) - px);
    else if (o.kind === "trendline") d = seg(...trendEnds(o, at));
    else if (o.kind === "fib") d = Math.min(...fibSegments(o, at.i1).map(([p, q]) => seg(p, q)));
    else if (o.kind === "text") d = Math.hypot(at.x(o.at.i) - px, at.y(o.at.price) - py);
    else if (o.kind === "drawing") {
      // A drawing that is its label alone (a note, an emoji) is picked near its point.
      const segs = shapeOf(o, edgeOf(at), NO_HUES).segs;
      d = segs.length ? Math.min(...segs.map((s) => seg(s.a, s.b))) : Math.hypot(at.x(o.points[0]!.i) - px, at.y(o.points[0]!.price) - py) / 2;
    }
    // Inside the box at the pick distance's edge: a stroke drawn over it stays pickable.
    else if (o.kind === "position") d = edges ? Math.min(...positionEdges(o).map(([p, q]) => seg(p, q))) : inPosition(o, px, py, at) ? HIT : Infinity;
    else {
      const [c, e] = [corner(o, 2), corner(o, 3)];
      d = Math.min(seg(o.a, c), seg(c, o.b), seg(o.b, e), seg(e, o.a));
    }
    if (d <= closest) {
      closest = d;
      best = o.id;
    }
  }
  return best;
}

/** The window a drawing's lines extend to, for picking: the plot's, in index and price. */
const edgeOf = (at: Scales): Edge => ({
  i0: at.i0,
  i1: at.i1,
  p0: at.p0 ?? -1e12,
  p1: at.p1 ?? 1e12,
  px: at.x(1) - at.x(0),
  py: at.p0 !== undefined && at.p1 !== undefined && at.p1 !== at.p0 ? Math.abs(at.y(at.p0) - at.y(at.p1)) / (at.p1 - at.p0) : undefined,
});
/** Picking reads geometry, never colour. */
const NO_HUES = { level: () => undefined, up: "", down: "" };

/**
 * The drawing a cursor's press at the point grabs: the selected one (`picked`) anywhere on its body or its text (`note`),
 * else, with Cmd/Ctrl, any under it to clone, a locked one too, else the unlocked one the hover's hand is on (`overObject`).
 */
export function grabAt(objects: DrawnObject[], picked: DrawnObject | undefined, note: string | null, px: number, py: number, at: Scales, cmd: boolean, stuck: (id: string) => boolean): DrawnObject | undefined {
  const body = picked && (note === picked.id || onBody(picked, px, py, at)) ? picked : undefined;
  const under = body ?? objects.find((o) => o.id === (note ?? (cmd ? hitObject(objects, px, py, at) : overObject(objects, px, py, at, stuck))));
  return under && (cmd || !stuck(under.id)) ? under : undefined;
}

/** The drawing a press at the point would grab, so the hover shows a hand: a stroke or a position's edge, never a locked one. */
export function overObject(objects: DrawnObject[], px: number, py: number, at: Scales, stuck: (id: string) => boolean): string | null {
  return hitObject(objects.filter((o) => !stuck(o.id)), px, py, at, true);
}

/** A rectangle's corners: 0 `a`, 1 `b`, 2 `a`'s time at `b`'s price, 3 `b`'s time at `a`'s price. */
function corner(o: { a: Point; b: Point }, k: number): Point {
  return [o.a, o.b, { i: o.a.i, price: o.b.price }, { i: o.b.i, price: o.a.price }][k]!;
}

type Position = Extract<DrawnObject, { kind: "position" }>;

/** A position's box edges: its stop, entry and target levels and its two sides. */
function positionEdges(o: Position): [Point, Point][] {
  const level = (price: number): [Point, Point] => [{ i: o.entry.i, price }, { i: o.end, price }];
  const side = (i: number): [Point, Point] => [{ i, price: o.stop }, { i, price: o.target }];
  return [level(o.stop), level(o.entry.price), level(o.target), side(o.entry.i), side(o.end)];
}

/** Inside a position's box, either zone. */
function inPosition(o: Position, px: number, py: number, at: Scales): boolean {
  const [x0, x1] = [at.x(o.entry.i), at.x(o.end)].sort((m, n) => m - n);
  const [y0, y1] = [at.y(o.stop), at.y(o.target)].sort((m, n) => m - n);
  return px >= x0! && px <= x1! && py >= y0! && py <= y1!;
}

/**
 * The points a drawing is reshaped by: a trendline's or fib's two ends, a
 * rectangle's four corners, a position's entry, stop and target on its left
 * edge and its end at the entry price; a horizontal, vertical or text drags by its body.
 */
export function handlesOf(o: DrawnObject): Point[] {
  if (o.kind === "drawing") return o.points;
  if (o.kind === "trendline" || o.kind === "fib") return [o.a, o.b];
  if (o.kind === "rectangle") return [0, 1, 2, 3].map((k) => corner(o, k));
  if (o.kind === "position")
    return [o.entry, { i: o.entry.i, price: o.stop }, { i: o.entry.i, price: o.target }, { i: o.end, price: o.entry.price }];
  return [];
}

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);

/**
 * The drawing with handle `k` moved to `p`; a rectangle's opposite corner stays
 * put. A position's prices keep its side's order at least `tick` apart, its end
 * at least a bar after its entry.
 */
export function reshaped<T extends DrawnObject>(o: T, k: number, p: Point, tick = 0): T {
  // A fit is the bars': it is reread once the kernel holds the new points.
  if (o.kind === "drawing") return { ...o, points: o.points.map((q, n) => (n === k ? p : q)), fit: [], r: null };
  if (o.kind === "trendline" || o.kind === "fib") return k === 0 ? { ...o, a: p } : { ...o, b: p };
  if (o.kind === "position") {
    const up = o.side === "long" ? 1 : -1;
    const e = o.entry.price;
    if (k === 0) {
      const [lo, hi] = [Math.min(o.stop, o.target) + tick, Math.max(o.stop, o.target) - tick];
      return { ...o, entry: { i: Math.min(p.i, o.end - 1), price: clamp(p.price, lo, hi) } };
    }
    if (k === 1) return { ...o, stop: up > 0 ? Math.min(p.price, e - tick) : Math.max(p.price, e + tick) };
    if (k === 2) return { ...o, target: up > 0 ? Math.max(p.price, e + tick) : Math.min(p.price, e - tick) };
    return { ...o, end: Math.max(p.i, o.entry.i + 1) };
  }
  if (o.kind !== "rectangle") return o;
  if (k === 0) return { ...o, a: p };
  if (k === 1) return { ...o, b: p };
  if (k === 2) return { ...o, a: { i: p.i, price: o.a.price }, b: { i: o.b.i, price: p.price } };
  return { ...o, a: { i: o.a.i, price: p.price }, b: { i: p.i, price: o.b.price } };
}

/** A press that grabs the selected drawing to move it: its stroke, or anywhere inside a rectangle or a drawing's fill. */
export function onBody(o: DrawnObject, px: number, py: number, at: Scales): boolean {
  if (hitObject([o], px, py, at) !== null) return true;
  if (o.kind === "drawing")
    return shapeOf(o, edgeOf(at), NO_HUES).fills.some((f) => inside(f.pts.map((p) => [at.x(p.i), at.y(p.price)] as const), px, py));
  if (o.kind !== "rectangle") return false;
  const [x0, x1] = [at.x(o.a.i), at.x(o.b.i)].sort((m, n) => m - n);
  const [y0, y1] = [at.y(o.a.price), at.y(o.b.price)].sort((m, n) => m - n);
  return px >= x0! && px <= x1! && py >= y0! && py <= y1!;
}

/** What the canvas paints during reshape `r`: its `shape` in place of its `base`, or a clone's beside it. */
export function paintedObjects(objects: DrawnObject[], r: { base: DrawnObject; shape: DrawnObject; clone: boolean } | null): DrawnObject[] {
  if (!r || r.shape === r.base) return objects;
  return r.clone ? [...objects, r.shape] : objects.map((o) => (o.id === r.base.id ? r.shape : o));
}

/** The drawing moved `di` bars, each price through `price`. */
export function moved<T extends DrawnObject>(o: T, di: number, price: (p: number) => number): T {
  const shift = (p: Point): Point => ({ i: p.i + di, price: price(p.price) });
  if (o.kind === "drawing") return { ...o, points: o.points.map(shift), fit: o.fit.map(shift) };
  if (o.kind === "horizontal") return { ...o, price: price(o.price) };
  if (o.kind === "vertical") return { ...o, i: o.i + di };
  if (o.kind === "text") return { ...o, at: { i: o.at.i + di, price: price(o.at.price) } };
  if (o.kind === "position")
    return { ...o, entry: { i: o.entry.i + di, price: price(o.entry.price) }, end: o.end + di, stop: price(o.stop), target: price(o.target) };
  return { ...o, a: { i: o.a.i + di, price: price(o.a.price) }, b: { i: o.b.i + di, price: price(o.b.price) } };
}

/** Inside a polygon of screen points, by the even-odd rule. */
function inside(poly: (readonly [number, number])[], px: number, py: number): boolean {
  let odd = false;
  for (let k = 0, j = poly.length - 1; k < poly.length; j = k++) {
    const [xk, yk] = poly[k]!;
    const [xj, yj] = poly[j]!;
    if (yk > py !== yj > py && px < ((xj - xk) * (py - yk)) / (yj - yk) + xk) odd = !odd;
  }
  return odd;
}
