// The stock `taji.volume_profile` builder, for a `cells` product with footprint figures folded over a session or the view: the newest row
// in the dock, a bar a row from the axis edge (sell, then buy, then unknown), the POC row in `accent`, rows outside `val`..`vah` dimmer.
import { defineLayer, type Ask, type Builder, type Columns } from "../index";
import { rowStep } from "./footprint";

type VolumeProfile = { ts_utc: number; price: readonly number[]; value: readonly number[]; buy: readonly number[]; sell: readonly number[] };
/** The kernel's, on a folded read of a `figures` product; absent where a read is not folded (a mock's), `unknown` where a product declares none. */
type Served = { unknown: readonly number[]; row: number; poc: number; vah: number; val: number };

// The least height an automatic row keeps: a bar's, or a number's where labels are drawn.
const BAR_PX = 4;
const LABEL_PX = 12;
const OUTSIDE = 0.4; // of the opacity, outside the value area

const withAlpha = (rgba: number, opacity: number) => ((rgba & 0xffffff00) | Math.round(Math.min(Math.max(opacity, 0), 1) * 255)) >>> 0;

const drawn = defineLayer<VolumeProfile>({
  build({ rows, lod, style, tokens }) {
    const last = rows.length - 1;
    if (last < 0) return {};
    const [price, value] = [rows.price[last]!, rows.value[last]!];
    const m = price.length;
    if (m === 0) return {};
    const figures = rows as Partial<Columns<Served>>;
    const served = figures.row?.[last] ?? NaN;
    // A row is null where the slice traded one price and the tick is unknown, or where no figures are served.
    const h = Number.isFinite(served) ? served : LABEL_PX * lod.pricePerPx;
    const [poc, val, vah] = [figures.poc?.[last] ?? NaN, figures.val?.[last] ?? NaN, figures.vah?.[last] ?? NaN];
    // Without a value area every row is inside it.
    const inside = (p: number) => !Number.isFinite(val) || (p >= val && p <= vah);
    const opacity = typeof style.opacity === "number" ? style.opacity : 0.8;
    const parts = style.sides === false ? [{ sizes: value, colour: tokens.muted }] : [
      { sizes: rows.sell[last]!, colour: tokens.down },
      { sizes: rows.buy[last]!, colour: tokens.up },
      { sizes: figures.unknown?.[last] ?? [], colour: tokens.muted },
    ];

    const peak = value.reduce((top, v) => (v > top ? v : top), 0);
    const x0: number[] = [], x1: number[] = [], y0: number[] = [], y1: number[] = [], rgba: number[] = [], cell: number[] = [];
    for (let i = 0; i < m; i++) {
      const p = price[i]!;
      const alpha = inside(p) ? opacity : opacity * OUTSIDE;
      let edge = 1;
      for (const { sizes, colour } of parts) {
        if (!(sizes[i]! > 0)) continue;
        x1.push(edge);
        x0.push((edge -= sizes[i]! / peak));
        y0.push(p);
        y1.push(p + h);
        rgba.push(withAlpha(p === poc ? tokens.accent : colour, alpha));
        cell.push(i);
      }
    }
    const traded = Array.from({ length: m }, (_, i) => i).filter((i) => value[i]! > 0);
    const labels = style.labels === false ? {} : {
      labels: [{
        x: new Float64Array(traded.length),
        x1: new Float64Array(traded.length).fill(1),
        y: Float64Array.from(traded, (i) => price[i]!),
        y1: Float64Array.from(traded, (i) => price[i]! + h),
        row: new Uint32Array(traded.length).fill(last),
        cell: Uint32Array.from(traded),
        column: "value",
        align: "end" as const,
      }],
    };
    return {
      rects: { x0: Float64Array.from(x0), x1: Float64Array.from(x1), y0: Float64Array.from(y0), y1: Float64Array.from(y1), rgba: Uint32Array.from(rgba), row: new Uint32Array(x0.length).fill(last), cell: Uint32Array.from(cell) },
      ...labels,
    };
  },
});

export const volumeProfile: Builder = {
  build: drawn.build,
  ask({ style, lod, words }): Ask {
    const grid = style.range === "view" ? "range" : "session";
    if (Number(words.row) !== 0) return { grid };
    return { grid, words: { row: String(rowStep((style.labels === false ? BAR_PX : LABEL_PX) * lod.pricePerPx)) } };
  },
};
