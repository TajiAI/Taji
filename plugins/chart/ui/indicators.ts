// A pane's indicator values as the kernel pushes them on `/ws/market` (`product: "indicators"`): one stream per chart,
// however many surfaces read it, one Arrow frame per binding. A frame's rows replace every held row of its binding at
// or after its first `start_dt`, so a tick is one row and a recompute is the slice from the first row that changed. A slot
// column (field metadata `of`) is a painted output's or fill's palette slot per row, or a computed one's `0xRRGGBBAA`, held
// and spliced as the values are.
import { tableFromIPC, type Timestamp, type Vector } from "apache-arrow";
import { useEffect, useMemo, useSyncExternalStore } from "react";
import { type Header, type Row } from "@taji/plugin";
import { market } from "@taji/plugin/window";
import { fillFrom } from "./marks";
import type { Unit } from "@taji/plugin/layer";
import type { Dash, Drawings, Glyph, Indicator, Mark, Meta, Plot, PlotStyle, ValuesRead } from "./marks";

/**
 * A binding's rows: `times` (UTC seconds), one column per output, null where it drew nothing, and each painted output's
 * (`slots`, by output) and fill's (`fillSlots`, by fill) palette slot or computed RGBA per row.
 */
type Bound = {
  pane: Indicator["pane"];
  meta: Meta;
  outputs: { name: string; kind: "line" | "histogram"; style: PlotStyle; plot: Plot }[];
  /** The schema's and its outputs' metadata: a frame of the same look writes its rows over the held ones in place. */
  look: string;
  times: number[];
  columns: (number | null)[][];
  slots: ((number | null)[] | null)[];
  fillSlots: ((number | null)[] | null)[];
};

const STYLES = new Set<string>([
  "line",
  "line_breaks",
  "step",
  "step_breaks",
  "step_diamonds",
  "histogram",
  "cross",
  "area",
  "area_breaks",
  "columns",
  "circles",
  "char",
  "arrow",
  "candle",
  "bar",
  "bgcolor",
  "barcolor",
  "marker",
]);
const AT = new Set<string>(["above", "below", "value"]);
const SHAPES = new Set<string>(["triangle-up", "triangle-down", "circle"]);
const UNITS = new Set<string>(["price", "usd", "shares", "contracts", "ratio", "percent", "count"]);
const DASHES = new Set<string>(["dashed", "dotted"]);
const SHOWN = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };

type Stream = {
  id: string;
  chart: string;
  readers: number;
  bound: Map<string, Bound>;
  /** Undefined until the first flush after a rows frame. */
  seen: number | undefined;
  /** The bindings held from before a re-ask, drawn until the kernel's answer: each one it resends is replaced whole, and those it does not are dropped at the flush after its first frame. */
  stale: Set<string>;
  /** A frame heard since the re-ask. */
  answered: boolean;
  /** The pane's last read ([`indicatorsOf`] with rows): the rows it aligned, how many, and what it returned. */
  read?: { rows: Row[]; n: number; out: ValuesRead };
  /** Since that read, each binding's first row rewritten in place; null when a binding came, went or changed look. */
  touched: Map<string, number> | null;
};

const streams = new Map<string, Stream>();
const byId = new Map<string, Stream>();
const watching = new Set<() => void>();
let ids = 0;
/** The streams that heard a frame since the last flush. */
const dirty = new Set<Stream>();
let flushing = false;
let send: ((msg: object) => void) | null = null;

const frameOf = (run: () => void) => (globalThis.requestAnimationFrame ? globalThis.requestAnimationFrame(run) : setTimeout(run, 16));

/**
 * A stream asked again (a reopen) keeps what it held until the kernel answers, so a pane is not blanked meanwhile: the kernel
 * resends every binding, and one gone while the socket was down goes at the flush after the answer's first frame.
 */
function ask(one: Stream): void {
  one.stale = new Set(one.bound.keys());
  one.answered = false;
  send?.({ type: "stream", id: one.id, product: "indicators", chart: one.chart });
}

/** Wakes the readers once per animation frame, moving only the streams that heard a frame in it. */
function wake(one: Stream): void {
  dirty.add(one);
  if (flushing) return;
  flushing = true;
  frameOf(() => {
    flushing = false;
    for (const each of dirty) {
      each.seen = (each.seen ?? 0) + 1;
      if (!each.answered) continue;
      if (each.stale.size > 0) each.touched = null;
      for (const id of each.stale) each.bound.delete(id);
      each.stale.clear();
      each.answered = false;
    }
    dirty.clear();
    for (const hear of watching) hear();
  });
}

/**
 * A row's colour off its slot column: a palette slot's word, or a computed one's `0xRRGGBBAA` as `#rrggbbaa`; null draws
 * nothing (no slot, or alpha 0).
 */
export function colourOf(slot: number | null, palette: string[], computed: boolean | undefined): string | null {
  if (slot === null) return null;
  if (!computed) return palette[slot] ?? null;
  return slot % 256 === 0 ? null : `#${slot.toString(16).padStart(8, "0")}`;
}

/** The index of the first of the sorted `rows` after `t`. */
function upperBound(rows: Row[], t: number): number {
  let [lo, hi] = [0, rows.length];
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid]!.t <= t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** The index of the first of the sorted `times` at or after `t`. */
function lowerBound(times: number[], t: number): number {
  let [lo, hi] = [0, times.length];
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (times[mid]! < t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * `column`'s rows over `scale`, null where null, read off each chunk's buffers: `get` per row costs a 32,500-bar pane's
 * frames milliseconds. A 64-bit value is read from its two 32-bit halves, so no row becomes a BigInt (exact below 2^53).
 */
function numbers(column: Vector, scale = 1): (number | null)[] {
  const out: (number | null)[] = new Array(column.length);
  let row = 0;
  for (const { values, nullBitmap, nullCount, offset, length } of column.data) {
    const halves = values instanceof BigInt64Array ? new Int32Array(values.buffer, values.byteOffset, length * 2) : null;
    for (let i = 0; i < length; i++, row++) {
      const bit = offset + i;
      out[row] =
        nullCount > 0 && (nullBitmap![bit >> 3]! & (1 << (bit & 7))) === 0 ? null : (halves ? halves[2 * i + 1]! * 2 ** 32 + (halves[2 * i]! >>> 0) : (values[i] as number)) / scale;
    }
  }
  return out;
}

function frame(header: Header, arrow: Uint8Array | null): void {
  if (!("id" in header)) return;
  const one = byId.get(header.id);
  if (!one) return;
  if (one.stale.size > 0) one.answered = true;
  if (header.type === "dropped") {
    one.stale.delete(String(header.binding));
    one.bound.delete(String(header.binding));
    one.touched = null;
    return wake(one);
  }
  if (header.type !== "rows" || !arrow || arrow.length === 0) return;
  const table = tableFromIPC(arrow);
  const meta = table.schema.metadata;
  const fields = table.schema.fields.filter((field) => field.name !== "start_dt");
  const valued = fields.filter((field) => !field.metadata.has("of"));
  const outputs = valued.map((field) => {
    const word = field.metadata.get("kind") ?? "line";
    const style = (STYLES.has(word) ? word : "line") as PlotStyle;
    const colors = field.metadata.get("colors");
    const plot: Plot = {
      title: field.metadata.get("title") ?? field.name,
      color: field.metadata.get("color") ?? "",
      ...(colors ? { colors: JSON.parse(colors) as string[] } : {}),
      offset: Number(field.metadata.get("offset") ?? 0),
      width: Number(field.metadata.get("width") ?? 1),
      visible: field.metadata.get("visible") !== "false",
      ...(field.metadata.get("bridge") === "true" ? { bridge: true as const } : {}),
      ...(DASHES.has(field.metadata.get("line") ?? "") ? { line: field.metadata.get("line") as Dash } : {}),
      ...(field.metadata.get("price_line") === "true" ? { priceLine: true as const } : {}),
      ...(field.metadata.has("char") ? { glyph: { char: field.metadata.get("char")!, at: (AT.has(field.metadata.get("at") ?? "") ? field.metadata.get("at") : "value") as Glyph["at"] } } : {}),
      ...(SHAPES.has(field.metadata.get("shape") ?? "") ? { mark: { shape: field.metadata.get("shape") as Mark["shape"], at: field.metadata.get("at") === "above" ? ("above" as const) : ("below" as const) } } : {}),
      ...(field.metadata.get("computed") === "true" ? { computed: true as const } : {}),
      ...(UNITS.has(field.metadata.get("unit") ?? "") ? { unit: field.metadata.get("unit") as Unit } : {}),
    };
    return { name: field.name, kind: style === "columns" || style === "histogram" ? ("histogram" as const) : ("line" as const), style, plot };
  });
  const fills: Meta["fills"] = JSON.parse(meta.get("fills") ?? "[]");
  const start = table.getChild("start_dt") as Vector<Timestamp>;
  const times = numbers(start, 1000 ** start.type.unit) as number[];
  const read = (name: string) => numbers(table.getChild(name)!);
  const columns = valued.map((field) => read(field.name));
  // A slot column whose output or fill is absent is dropped.
  const slots: ((number | null)[] | null)[] = outputs.map(() => null);
  const fillSlots: ((number | null)[] | null)[] = fills.map(() => null);
  for (const field of fields) {
    const of = field.metadata.get("of");
    if (of === undefined) continue;
    const [into, at] = of.startsWith("fill:") ? [fillSlots, Number(of.slice(5))] : [slots, outputs.findIndex((o) => o.name === of)];
    if (at >= 0 && at < into.length) into[at] = read(field.name);
  }
  const id = String(header.binding);
  // A binding held from before a re-ask is resent whole: none of its older rows stay.
  let held = one.stale.delete(id) ? undefined : one.bound.get(id);
  // A different set of columns is a different binding under the same id: nothing held fits it.
  const shape = (bound: Pick<Bound, "outputs" | "slots" | "fillSlots">) =>
    [bound.outputs.map((o) => o.name).join(), bound.slots.map(Boolean).join(), bound.fillSlots.map(Boolean).join()].join("|");
  if (held && shape(held) !== shape({ outputs, slots, fillSlots })) held = undefined;
  const at = held ? lowerBound(held.times, times[0] ?? Infinity) : 0;
  const look = JSON.stringify([[...meta], outputs]);
  // A tick is one row: written over the held arrays, not a copy of every row before it. The same shape holds a slot column where the frame has one.
  if (held && held.look === look) {
    const overwrite = <T,>(kept: T[], now: T[]) => {
      kept.length = at + now.length;
      for (let k = 0; k < now.length; k++) kept[at + k] = now[k]!;
    };
    overwrite(held.times, times);
    columns.forEach((column, k) => overwrite(held.columns[k]!, column));
    slots.forEach((column, k) => column && overwrite(held.slots[k]!, column));
    fillSlots.forEach((column, k) => column && overwrite(held.fillSlots[k]!, column));
    one.touched?.set(id, Math.min(one.touched.get(id) ?? Infinity, at));
    return wake(one);
  }
  one.touched = null;
  const splice = <T,>(was: T[] | null | undefined, now: T[]) => (was?.slice(0, at) ?? []).concat(now);
  const precision = meta.get("precision");
  const drawings = meta.get("drawings");
  const fresh = !one.bound.has(id);
  one.bound.set(id, {
    pane: meta.get("pane") === "subplot" ? "subplot" : "overlay",
    meta: {
      name: meta.get("name") ?? "",
      definition: meta.get("definition") ?? "",
      legend: JSON.parse(meta.get("legend") ?? "[]"),
      levels: JSON.parse(meta.get("levels") ?? "[]"),
      fills,
      show: { ...SHOWN, ...JSON.parse(meta.get("show") ?? "{}") },
      ...(precision ? { precision: Number(precision) } : {}),
      ...(drawings ? { drawings: JSON.parse(drawings) } : {}),
      fault: meta.get("fault") ? (JSON.parse(meta.get("fault")!) as Meta["fault"]) : undefined,
      origin: meta.has("origin") ? Number(meta.get("origin")) : undefined,
      ...(meta.has("provider") ? { provider: JSON.parse(meta.get("provider")!) as string[] } : {}),
      ...(meta.has("reads") ? { reads: JSON.parse(meta.get("reads")!) } : {}),
      ...(meta.has("shader") ? { shader: meta.get("shader")! } : {}),
      ...(meta.get("yours") === "true" ? { yours: true as const } : {}),
    },
    outputs,
    look,
    times: splice(held?.times, times),
    columns: columns.map((column, k) => splice(held?.columns[k], column)),
    slots: slots.map((column, k) => column && splice(held?.slots[k], column)),
    fillSlots: fillSlots.map((column, k) => column && splice(held?.fillSlots[k], column)),
  });
  // The kernel lists a pane's bindings by object id, a UUID v7's text sorting in bind order: one heard anew, a whole resend
  // after its `dropped` included, takes its place there, not the end, so the legend and the draw order never hang on arrival.
  if (fresh) one.bound = new Map([...one.bound].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
  wake(one);
}

function opened(): void {
  for (const one of streams.values()) ask(one);
}

/** Streams `chart`'s indicator values until the returned stop is called. */
export function watchIndicators(chart: string): () => void {
  let one = streams.get(chart);
  if (!one) {
    one = { id: `i${++ids}`, chart, readers: 0, bound: new Map(), seen: undefined, stale: new Set(), answered: false, touched: null };
    streams.set(chart, one);
    byId.set(one.id, one);
    send ??= market({ frame, opened });
    ask(one);
  }
  one.readers++;
  const held = one;
  return () => {
    held.readers--;
    // A reader that moves to another chart keeps nothing it left; one that stays through a rerender is watched again first.
    queueMicrotask(() => {
      if (held.readers > 0 || streams.get(chart) !== held) return;
      streams.delete(chart);
      byId.delete(held.id);
      send?.({ type: "unsubscribe", id: held.id });
    });
  };
}

/**
 * `v` as drawn: the value at row i lands at bar i + `offset`. A positive offset runs past the last bar, padded with null, so the
 * leads and the cloud draw beyond the last candle; a negative one drops what falls off the first.
 */
export function drawn<T>(v: (T | null)[], offset: number): (T | null)[] {
  if (offset === 0) return v;
  return Array.from({ length: v.length + Math.max(offset, 0) }, (_, i) => v[i - offset] ?? null);
}

/**
 * What the kernel has pushed for `chart`, undefined until its first frame. With `rows`, each output is aligned to them by time
 * (null where the binding has no row at a time) and `count`, `first_utc` and `last_utc` are theirs; without, each binding keeps
 * its own rows, and those are the first binding's. A binding with no outputs is one valueless entry, all-null over those rows.
 * A binding's script lines sit on its first entry, each end at the row of its exact time; a line with an end on no row is skipped.
 */
export function indicatorsOf(chart: string, rows?: Row[]): ValuesRead | undefined {
  const one = streams.get(chart);
  if (!one || one.seen === undefined) return undefined;
  if (!rows) return aligned(one);
  const was = one.read;
  // The same rows, written in place since: as long or appended to (its last row still where it was).
  const kept = was && was.rows === rows && one.touched && rows.length >= was.n && (was.n === 0 || rows[was.n - 1]!.t === was.out.last_utc);
  const out = kept ? retailed(one, rows, was, one.touched!) : aligned(one, rows);
  one.read = { rows, n: rows.length, out };
  one.touched = new Map();
  return out;
}

/**
 * [`indicatorsOf`] off its last read: each binding's outputs, their colours and fills realigned only from the first bar past its
 * last row not rewritten (and from the first appended bar), the rest of each copied. A tick of the forming bar realigns one bar, not 32,500.
 */
function retailed(one: Stream, rows: Row[], was: NonNullable<Stream["read"]>, touched: Map<string, number>): ValuesRead {
  if (touched.size === 0 && rows.length === was.n) return was.out;
  const indicators: Indicator[] = [];
  let k = 0;
  for (const [id, bound] of one.bound) {
    const j0 = touched.get(id);
    const outputs = was.out.indicators.slice(k, (k += Math.max(1, bound.outputs.length)));
    if (j0 === undefined && rows.length === was.n) {
      indicators.push(...outputs);
      continue;
    }
    // The drawings are the binding's meta's, unchanged on this path: while the rows are as many, the arrays drawn are the last read's.
    const drawings = bound.meta.drawings;
    const owned = drawings && rows.length !== was.n ? drawnOf(drawings, rows.length, (i) => rows[i]!.t) : {};
    if (bound.outputs.length === 0) {
      indicators.push({ ...outputs[0]!, v: rows.length === was.n ? outputs[0]!.v : rows.map(() => null), ...owned });
      continue;
    }
    // The first bar past the binding's last row left as it was; on an append, back far enough that an output drawn bars on fills the new bars.
    const last = j0 === undefined ? Infinity : j0 === 0 ? -Infinity : bound.times[j0 - 1]!;
    const shift = rows.length > was.n ? Math.max(0, ...bound.outputs.map(({ plot }) => plot.offset)) : 0;
    const i0 = Math.max(0, Math.min(upperBound(rows, last), was.n - shift));
    let j = lowerBound(bound.times, rows[i0]?.t ?? Infinity);
    const at: number[] = [];
    for (let i = i0; i < rows.length; i++) {
      while (j < bound.times.length && bound.times[j]! < rows[i]!.t) j++;
      at.push(bound.times[j] === rows[i]!.t ? j : -1);
    }
    // Drawn `offset` bars on, as [`drawn`]: bar d shows the binding's row aligned to bar d − offset, `value` of it.
    const redrawn = <T,>(old: (T | null)[], offset: number, value: (n: number) => T | null) => {
      const v = old.slice(0, rows.length + Math.max(offset, 0));
      for (let d = Math.max(0, i0 + offset); d < rows.length + Math.max(offset, 0); d++) {
        const n = at[d - offset - i0];
        v[d] = n === undefined || n < 0 ? null : value(n);
      }
      return v;
    };
    bound.outputs.forEach(({ plot }, o) => {
      const prior = outputs[o]!;
      const column = bound.columns[o]!;
      const slots = bound.slots[o];
      const fillColors: Record<number, (string | null)[]> = {};
      bound.meta.fills.forEach((fill, f) => {
        const column = bound.fillSlots[f];
        if (column && fillFrom(fill.between) === o)
          fillColors[f] = redrawn(prior.fillColors![f]!, plot.offset, (n) => colourOf(column[n]!, fill.colors, fill.computed));
      });
      indicators.push({
        ...prior,
        ...(slots ? { colors: redrawn(prior.colors!, plot.offset, (n) => colourOf(slots[n]!, plot.colors ?? [], plot.computed)) } : {}),
        ...(Object.keys(fillColors).length > 0 ? { fillColors } : {}),
        ...(o === 0 ? owned : {}),
        v: redrawn(prior.v, plot.offset, (n) => column[n]!),
      });
    });
  }
  return { count: rows.length, first_utc: rows[0]?.t ?? null, last_utc: rows.at(-1)?.t ?? null, indicators };
}

/**
 * A script's drawings over `n` rows (row i at `timeAt(i)`): each x the row at its time, or, off the series, the row of the bar its
 * served `off` counts from plus that `off`; a drawing with an x on no row or null, or a priced y null, is skipped, and a polyline
 * keeps its points that place, two or more.
 */
export function drawnOf(drawings: Drawings, n: number, timeAt: (i: number) => number): Required<Pick<Indicator, "lines" | "labels" | "boxes" | "polylines">> {
  const rowOf = (t: number | null | undefined): number | undefined => {
    if (t == null || n === 0) return undefined;
    let [lo, hi] = [0, n - 1];
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (timeAt(mid) < t) lo = mid + 1;
      else hi = mid;
    }
    return timeAt(lo) === t ? lo : undefined;
  };
  // An x off the series lies its served bars off the row of the bar they count from.
  const indexOf = (t: number | null, off: number | undefined): number | undefined => {
    if (off === undefined) return rowOf(t);
    const from = rowOf(off > 0 ? drawings.last : drawings.first);
    return from === undefined ? undefined : from + off;
  };
  const lines = drawings.lines.flatMap(({ x1, y1, x2, y2, color, width, style, extend = "none", off }) => {
    const [i1, i2] = [indexOf(x1, off?.x1), indexOf(x2, off?.x2)];
    return i1 === undefined || i2 === undefined || y1 === null || y2 === null ? [] : [{ i1, y1, i2, y2, color, width, style, extend }];
  });
  const labels = (drawings.labels ?? []).flatMap(({ x, y, tooltip: _, off, ...rest }) => {
    const i = indexOf(x, off?.x);
    return i === undefined || (y === null && rest.yloc === "price") ? [] : [{ ...rest, i, y: y ?? 0 }];
  });
  const boxes = (drawings.boxes ?? []).flatMap(({ left, top, right, bottom, off, ...rest }) => {
    const [i1, i2] = [indexOf(left, off?.left), indexOf(right, off?.right)];
    return i1 === undefined || i2 === undefined || top === null || bottom === null ? [] : [{ ...rest, i1, top, i2, bottom }];
  });
  const polylines = (drawings.polylines ?? []).flatMap(({ points, off, ...rest }) => {
    const placed = points.flatMap(([x, y], k) => {
      const i = indexOf(x, off?.[k]);
      return i === undefined || y === null ? [] : [[i, y] as [number, number]];
    });
    return placed.length < 2 ? [] : [{ ...rest, points: placed }];
  });
  return { lines, labels, boxes, polylines };
}

/** Every binding's outputs aligned to `rows` whole, or each its own rows without them ([`indicatorsOf`]). */
function aligned(one: Stream, rows?: Row[]): ValuesRead {
  const indicators: Indicator[] = [];
  for (const [id, bound] of one.bound) {
    // The first of the binding's rows at or after the pane's first bar, then both in step.
    let j = rows ? lowerBound(bound.times, rows[0]?.t ?? Infinity) : 0;
    const at = rows ? rows.map((row) => {
      while (j < bound.times.length && bound.times[j]! < row.t) j++;
      return bound.times[j] === row.t ? j : -1;
    }) : null;
    const aligned = <T,>(column: (T | null)[]) => (at ? at.map((n) => (n < 0 ? null : column[n]!)) : column.slice());
    const painted = (slots: (number | null)[], palette: string[], computed: boolean | undefined) => aligned(slots).map((slot) => colourOf(slot, palette, computed));
    const drawings = bound.meta.drawings;
    const owned = drawings ? (rows ? drawnOf(drawings, rows.length, (i) => rows[i]!.t) : drawnOf(drawings, bound.times.length, (i) => bound.times[i]!)) : {};
    if (bound.outputs.length === 0) {
      indicators.push({
        id,
        name: "",
        valueless: true,
        pane: bound.pane,
        color: null,
        kind: "line",
        style: "line",
        meta: bound.meta,
        plot: { title: bound.meta.name, color: "", offset: 0, width: 1, visible: true },
        v: (rows ?? bound.times).map(() => null),
        ...owned,
      });
      continue;
    }
    bound.outputs.forEach(({ name, kind, style, plot }, k) => {
      const slots = bound.slots[k];
      const fillColors: Record<number, (string | null)[]> = {};
      bound.meta.fills.forEach((fill, f) => {
        const column = bound.fillSlots[f];
        if (column && fillFrom(fill.between) === k) fillColors[f] = drawn(painted(column, fill.colors, fill.computed), plot.offset);
      });
      indicators.push({
        id,
        name,
        pane: bound.pane,
        color: plot.color || null,
        kind,
        style,
        meta: bound.meta,
        plot,
        ...(slots ? { colors: drawn(painted(slots, plot.colors ?? [], plot.computed), plot.offset) } : {}),
        ...(Object.keys(fillColors).length > 0 ? { fillColors } : {}),
        ...(k === 0 ? owned : {}),
        v: drawn(aligned(bound.columns[k]!), plot.offset),
      });
    });
  }
  const times = rows ? rows.map((row) => row.t) : (one.bound.values().next().value?.times ?? []);
  return { count: times.length, first_utc: times[0] ?? null, last_utc: times.at(-1) ?? null, indicators };
}

/** How many flushes `chart` has had a frame in: moves only for the chart whose frame it was, undefined before its first. */
export const versionOf = (chart: string | null): number | undefined => (chart === null ? undefined : streams.get(chart)?.seen);

const onValues = (hear: () => void) => {
  watching.add(hear);
  return () => watching.delete(hear);
};

/** `chart`'s indicator values ([`indicatorsOf`]); null reads none. */
export function useIndicatorValues(chart: string | null, rows?: Row[]): ValuesRead | undefined {
  useEffect(() => (chart === null ? undefined : watchIndicators(chart)), [chart]);
  const snapshot = useMemo(() => {
    const held: { at: string; values: ValuesRead | undefined } = { at: "", values: undefined };
    return () => {
      // The rows are written in place by the live stream, so their length and last time stand for their change.
      const at = `${versionOf(chart)}|${rows?.length}|${rows?.at(-1)?.t}`;
      if (at !== held.at) Object.assign(held, { at, values: chart === null ? undefined : indicatorsOf(chart, rows) });
      return held.values;
    };
  }, [chart, rows]);
  return useSyncExternalStore(onValues, snapshot, () => undefined);
}
