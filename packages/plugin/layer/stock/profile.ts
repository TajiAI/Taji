// The stock `taji.profile` builder, for a `profile` product: the newest row, muted with its age in the note once it is older than
// the read's end by more than two of its own row intervals. Style `labels` names a served list column, printed in each row, by the edge where the bars are anchored there; rows under
// the 12 px a box text needs get a 13 px box each, largest `|value|` first, wherever it overlaps no larger level's box.
import { defineLayer } from "../index";

type Profile = { ts_utc: number; price: readonly number[]; value: readonly number[] };

// A box text needs a 12 px box; a pixel more keeps the host's rounding of the box's height from dropping it.
const BOX_PX = 13;

const BUCKETS = ["d0", "d1_7", "d8_30", "d31_60", "d61_120", "d121"] as const;

const withAlpha = (rgba: number, opacity: number) => ((rgba & 0xffffff00) | Math.round(Math.min(Math.max(opacity, 0), 1) * 255)) >>> 0;

const mix = (a: number, b: number, t: number) => {
  let out = 0;
  for (const shift of [24, 16, 8, 0]) out = (out << 8) | Math.round(((a >>> shift) & 255) * (1 - t) + ((b >>> shift) & 255) * t);
  return out >>> 0;
};

export const profile = defineLayer<Profile>({
  build({ rows, view, lod, tokens, style, read, zone }) {
    const n = rows.length;
    if (n === 0) return {};
    const last = n - 1;
    const asOf = rows.ts_utc[last]! * 1000;
    const stale = n > 1 && read != null && read.to - asOf > 2 * (asOf - rows.ts_utc[last - 1]! * 1000);
    const price = rows.price[last]!;
    const net = rows.value[last]!;
    const opacity = typeof style.opacity === "number" ? style.opacity : 0.8;
    const served = rows as unknown as Partial<Record<(typeof BUCKETS)[number], Float64Array[]>>;
    const buckets = style.buckets === true && BUCKETS.every((b) => served[b]) ? BUCKETS.map((b) => served[b]![last]!) : null;

    const edge = style.anchor === "edge";
    const note = stale ? { note: `as of ${new Intl.DateTimeFormat("en-GB", { timeZone: zone, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(asOf)}` } : {};
    const zero = { x0: Float64Array.of(0.5), y0: Float64Array.of(view.y0), x1: Float64Array.of(0.5), y1: Float64Array.of(view.y1), rgba: Uint32Array.of(tokens.muted), row: Uint32Array.of(last), widthPx: 1 as const };
    const m = price.length;
    if (m < 2) return edge ? note : { segments: [zero] };

    const muted = withAlpha(tokens.muted, opacity);
    const ramp = BUCKETS.map((_, k) => (stale ? muted : withAlpha(mix(tokens.accent, tokens.muted, k / (BUCKETS.length - 1)), opacity)));
    const partsOf = (i: number) => (buckets ? buckets.map((b, k) => ({ v: b[i]!, colour: ramp[k]! })) : [{ v: net[i]!, colour: stale ? muted : withAlpha(net[i]! >= 0 ? tokens.up : tokens.down, opacity) }]);

    let peak = 0;
    for (let i = 0; i < m; i++) {
      const size = edge ? partsOf(i).reduce((sum, { v }) => sum + (Math.abs(v) > 0 ? Math.abs(v) : 0), 0) : Math.abs(net[i]!);
      if (size > peak) peak = size;
    }
    const unit = peak > 0 ? (edge ? 1 : 0.5) / peak : 0;
    const bounds = (i: number) => [
      i > 0 ? (price[i]! + price[i - 1]!) / 2 : price[i]! - (price[i + 1]! - price[i]!) / 2,
      i < m - 1 ? (price[i]! + price[i + 1]!) / 2 : price[i]! + (price[i]! - price[i - 1]!) / 2,
    ] as const;
    const x0: number[] = [], x1: number[] = [], y0: number[] = [], y1: number[] = [], rgba: number[] = [], cell: number[] = [];
    for (let i = 0; i < m; i++) {
      const [lower, upper] = bounds(i);
      let [right, left] = edge ? [1, 1] : [0.5, 0.5];
      for (const { v, colour } of partsOf(i)) {
        if (!(Math.abs(v) > 0)) continue;
        const w = Math.abs(v) * unit;
        if (v > 0 && !edge) {
          x0.push(right);
          x1.push((right += w));
        } else {
          x1.push(left);
          x0.push((left -= w));
        }
        y0.push(lower);
        y1.push(upper);
        rgba.push(colour);
        cell.push(i);
      }
    }
    const column = typeof style.labels === "string" ? style.labels : "";
    const named = Object.prototype.hasOwnProperty.call(rows, column) ? (rows as unknown as Record<string, unknown>)[column] : undefined;
    const labelled = Array.isArray(named) && named[last] instanceof Float64Array && named[last].length >= m;
    const labels = labelled ? [labelBoxes(m, bounds, net, BOX_PX * lod.pricePerPx, last, column, edge ? "end" : "start")] : [];
    return {
      rects: { x0: Float64Array.from(x0), x1: Float64Array.from(x1), y0: Float64Array.from(y0), y1: Float64Array.from(y1), rgba: Uint32Array.from(rgba), row: new Uint32Array(x0.length).fill(last), cell: Uint32Array.from(cell) },
      ...(edge ? {} : { segments: [zero] }),
      ...(labels.length ? { labels } : {}),
      ...note,
    };
  },
});

// Rows of a full box keep it and go first; smaller rows follow largest first, each box centred on its row inside the profile's range.
function labelBoxes(m: number, bounds: (i: number) => readonly [number, number], net: ArrayLike<number>, box: number, last: number, column: string, align: "start" | "end") {
  const [lo, hi] = [bounds(0)[0], bounds(m - 1)[1]];
  const full = (i: number) => bounds(i)[1] - bounds(i)[0] >= box;
  const order = Array.from({ length: m }, (_, i) => i).sort((a, b) => Number(full(b)) - Number(full(a)) || Math.abs(net[b]!) - Math.abs(net[a]!) || a - b);
  const placed: { i: number; y0: number; y1: number }[] = [];
  // A level's box, labelled or not, keeps every smaller level's label out of it: a label never sits beside a larger level that has none.
  const boxes: { y0: number; y1: number }[] = [];
  for (const i of order) {
    const [lower, upper] = bounds(i);
    let [y0, y1] = [lower, upper];
    if (!full(i)) {
      y0 = Math.max(Math.min((lower + upper - box) / 2, hi - box), lo);
      y1 = Math.min(y0 + box, hi);
    }
    if (boxes.every((p) => y1 <= p.y0 || p.y1 <= y0)) placed.push({ i, y0, y1 });
    boxes.push({ y0, y1 });
  }
  placed.sort((a, b) => a.i - b.i);
  const k = placed.length;
  return { x: new Float64Array(k), y: Float64Array.from(placed, (p) => p.y0), x1: new Float64Array(k).fill(1), y1: Float64Array.from(placed, (p) => p.y1), row: new Uint32Array(k).fill(last), cell: Uint32Array.from(placed, (p) => p.i), column, align };
}
