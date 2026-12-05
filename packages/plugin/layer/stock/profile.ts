// The stock `taji.profile` builder, for a `profile` product: the newest row, muted with its age in the note once it is older than
// the read's end by more than two of its own row intervals.
import { defineLayer } from "../index";

type Profile = { ts_utc: number; price: readonly number[]; value: readonly number[] };

const BUCKETS = ["d0", "d1_7", "d8_30", "d31_60", "d61_120", "d121"] as const;

const withAlpha = (rgba: number, opacity: number) => ((rgba & 0xffffff00) | Math.round(Math.min(Math.max(opacity, 0), 1) * 255)) >>> 0;

const mix = (a: number, b: number, t: number) => {
  let out = 0;
  for (const shift of [24, 16, 8, 0]) out = (out << 8) | Math.round(((a >>> shift) & 255) * (1 - t) + ((b >>> shift) & 255) * t);
  return out >>> 0;
};

export const profile = defineLayer<Profile>({
  build({ rows, view, tokens, style, read, zone }) {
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
    const x0: number[] = [], x1: number[] = [], y0: number[] = [], y1: number[] = [], rgba: number[] = [], cell: number[] = [];
    for (let i = 0; i < m; i++) {
      const lower = i > 0 ? (price[i]! + price[i - 1]!) / 2 : price[i]! - (price[i + 1]! - price[i]!) / 2;
      const upper = i < m - 1 ? (price[i]! + price[i + 1]!) / 2 : price[i]! + (price[i]! - price[i - 1]!) / 2;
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
    return {
      rects: { x0: Float64Array.from(x0), x1: Float64Array.from(x1), y0: Float64Array.from(y0), y1: Float64Array.from(y1), rgba: Uint32Array.from(rgba), row: new Uint32Array(x0.length).fill(last), cell: Uint32Array.from(cell) },
      ...(edge ? {} : { segments: [zero] }),
      ...note,
    };
  },
});
