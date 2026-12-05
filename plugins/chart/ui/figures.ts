// The kernel's chart figures as the window draws them: `chart/profile` and
// `chart/drawings/values`, computed off the pane's bars there. Pure: the
// kernel's rows and the pane's time-to-index in, what the renderer places out.
import { decimalNumber } from "@taji/kit/state/arrow";
import type { Point } from "./objects";
import type { Row } from "@taji/plugin";

/**
 * A volume profile as the kernel answers it: row `k` spans `low + k·row_height` to `low + (k+1)·row_height`; `poc`
 * and `value_area` (inclusive) are rows, `val`/`vah` the area's edges.
 */
export type VolumeProfile = {
  low: number;
  row_height: number;
  up: number[];
  down: number[];
  poc: number;
  poc_price: number;
  value_area: [number, number];
  val: number;
  vah: number;
};

/** `chart/profile?from=&to=`: the first and last bar times it read, `null` over none. */
export type ProfileNode = { from: number | null; to: number | null; profile: VolumeProfile | null };

/** One computed drawing of `chart/drawings/values`: the bar times of its span and the figures its tool takes. */
export type DrawingValue = {
  id: string | null;
  tool: string;
  from: number | null;
  to: number | null;
  /** `regression_trend`: each `[price at from, price at to]`. */
  base?: [number, number] | null;
  upper?: [number, number] | null;
  lower?: [number, number] | null;
  pearson_r?: number | null;
  /** `anchored_vwap`: the span's bar times and the VWAP at each, `null` until volume trades. */
  t?: number[] | null;
  v?: (number | null)[] | null;
  /** The volume profiles'. */
  profile?: VolumeProfile | null;
};
export type DrawingValues = { drawings: DrawingValue[] };

/** A profile as the wire sends it: its prices decimal strings, its volumes, rows and value area numbers. */
export type ProfileRead = Omit<VolumeProfile, "low" | "row_height" | "poc_price" | "val" | "vah"> & { low: string; row_height: string; poc_price: string; val: string; vah: string };
/** `chart/profile` as the wire sends it. */
export type ProfileNodeRead = { from: number | null; to: number | null; profile: ProfileRead | null };
type Ends = [string, string] | null;
/** One `drawings/values` row as the wire sends it: every price a decimal string, `pearson_r` a number. */
export type DrawingRead = Omit<DrawingValue, "base" | "upper" | "lower" | "v" | "profile"> & {
  base?: Ends;
  upper?: Ends;
  lower?: Ends;
  v?: (string | null)[] | null;
  profile?: ProfileRead | null;
};
export type DrawingsRead = { drawings: DrawingRead[] };

/** A profile's prices as numbers, the ones the pane places and prints. */
export function numberedProfile(read: ProfileRead | null): VolumeProfile | null {
  if (!read) return null;
  const [low, row_height, poc_price, val, vah] = [read.low, read.row_height, read.poc_price, read.val, read.vah].map(decimalNumber);
  // A price that reads as none draws no profile, never one at zero.
  if (low == null || row_height == null || poc_price == null || val == null || vah == null) return null;
  return { ...read, low, row_height, poc_price, val, vah };
}

/** `drawings/values` with its prices as numbers; the read not yet landed stays absent. */
export function numberedDrawings(read: DrawingsRead | undefined): DrawingValues | undefined {
  if (!read) return undefined;
  // A line whose end reads as none is no line, never one to zero.
  const ends = (pair: Ends | undefined): [number, number] | null | undefined => {
    if (!pair) return pair;
    const [from, to] = pair.map(decimalNumber);
    return from == null || to == null ? null : [from, to];
  };
  return {
    drawings: read.drawings.map(({ base, upper, lower, v, profile, ...rest }) => ({
      ...rest,
      ...(base !== undefined && { base: ends(base) }),
      ...(upper !== undefined && { upper: ends(upper) }),
      ...(lower !== undefined && { lower: ends(lower) }),
      ...(v !== undefined && { v: v && v.map(decimalNumber) }),
      ...(profile !== undefined && { profile: numberedProfile(profile) }),
    })),
  };
}

/** The tools whose figures are the kernel's (`drawings/values`). */
export const COMPUTED: ReadonlySet<string> = new Set(["regression_trend", "anchored_vwap", "fixed_range_volume_profile", "anchored_volume_profile"]);

/**
 * The reads a bar's close moves on `chart`: its drawings' values and each profile it shows, by their exact paths. Not
 * a frame's `invalidate`, which also rereads every ancestor (`desk/<id>`, a live read) on each close.
 */
export const figureReads = (chart: string) => (path: string) => path === `${chart}/drawings/values` || path.startsWith(`${chart}/profile?`);

/** The bar times a profile over the shown bars `i0`–`i1` asks `chart/profile` for; null with no rows. */
export function profileSpan(rows: Row[], i0: number, i1: number): { from: number; to: number } | null {
  if (rows.length === 0) return null;
  const at = (i: number) => rows[Math.min(Math.max(i, 0), rows.length - 1)]!.t;
  return { from: at(Math.floor(i0)), to: at(Math.ceil(i1)) };
}

/** The kernel's rows by drawing id, the read's rows not yet landed or its id-less rows left out. */
export const valuesById = (node: DrawingValues | undefined): ReadonlyMap<string, DrawingValue> =>
  new Map((node?.drawings ?? []).flatMap((one) => (one.id === null ? [] : [[one.id, one] as const])));

/**
 * What a computed drawing draws, off its kernel row, as `fit` points placed by `index` (a bar time's index): a
 * regression's base, upper and lower lines (their two ends each) and Pearson's r; a VWAP's line; a volume profile's
 * rows (each its low-left then high-right corner, as wide as its share of the busiest row of a third of the span) and
 * then its point of control's line across the span. Nothing until the row lands.
 */
export function fitOfValue(value: DrawingValue | undefined, index: (time: number) => number): { fit: Point[]; r: number | null } {
  if (!value || value.from === null || value.to === null) return { fit: [], r: null };
  const [i0, i1] = [index(value.from), index(value.to)];
  if (value.tool === "regression_trend") {
    const { base, upper, lower } = value;
    if (!base || !upper || !lower) return { fit: [], r: null };
    const line = ([a, b]: [number, number]): Point[] => [
      { i: i0, price: a },
      { i: i1, price: b },
    ];
    return { fit: [...line(base), ...line(upper), ...line(lower)], r: value.pearson_r ?? null };
  }
  if (value.tool === "anchored_vwap") {
    const t = value.t ?? [];
    const fit = (value.v ?? []).flatMap((price, k) => (price === null || t[k] === undefined ? [] : [{ i: index(t[k]!), price }]));
    return { fit, r: null };
  }
  const profile = value.profile;
  if (!profile) return { fit: [], r: null };
  const volumes = profile.up.map((up, k) => up + profile.down[k]!);
  const most = Math.max(...volumes, 1e-9);
  const width = Math.max((i1 - i0) / 3, 1);
  const fit: Point[] = [];
  volumes.forEach((v, k) => {
    const lo = profile.low + k * profile.row_height;
    fit.push({ i: i0, price: lo }, { i: i0 + (width * v) / most, price: lo + 0.9 * profile.row_height });
  });
  fit.push({ i: i0, price: profile.poc_price }, { i: Math.max(i1, i0 + 1), price: profile.poc_price });
  return { fit, r: null };
}
