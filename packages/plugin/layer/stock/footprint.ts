// The stock `taji.footprint` builder, for a `cells` product of per-bar sizes by price and side: at each price a sell cell left of the bar and a buy cell right,
// shaded by its size against the bar's largest on that side, with a box label naming the size. Where the kernel served a bar's figures (a product declaring
// `figures`), each price is a row's low edge, `row` high, and the style's `mode`, `poc`, `value_area` and `imbalances` draw them.
import { type Ask, type Builder, type Columns, defineLayer, MAX_INSTANCES } from "../index";

type Footprint = { ts_utc: number; span_ms: number; price: readonly number[]; value: readonly number[]; buy: readonly number[]; sell: readonly number[]; unknown: readonly number[] };
type Figures = {
  row: number; poc: number; val: number; vah: number; volume: number; delta: number; max_delta: number; min_delta: number; stacks_buy: number; stacks_sell: number;
  delta_at: readonly number[]; imbalance_buy: readonly number[]; imbalance_sell: readonly number[]; stack_buy: readonly number[]; stack_sell: readonly number[];
};

// Cell edges as shares of the bar's span, leaving the middle for the candle; a one-cell mode spans both.
const SELL: [number, number] = [0.04, 0.46];
const BUY: [number, number] = [0.54, 0.96];
const WHOLE: [number, number] = [SELL[0], BUY[1]];
const FILL = 0.46; // of a row's height, each way from its middle
const ROW_PX = 14; // a row's height where no bar lists two prices
const AUTO_ROW_PX = 12; // the least height a row's number needs
// Four steps of alpha, by a size's share of the bar's largest on its side, held low so a flagged imbalance stands out from a merely large cell.
const STEPS: [under: number, alpha: number][] = [[0.25, 0.08], [0.5, 0.14], [0.75, 0.22]];
const DENSEST = 0.3;
const FLAGGED = 1;
const BAR = 0.56; // a profile mode's bar

const withAlpha = (rgba: number, opacity: number) => ((rgba & 0xffffff00) | Math.round(opacity * 255)) >>> 0;

const sized = (sizes: Float64Array) => sizes.reduce((n, v) => n + (Math.abs(v) > 0 ? 1 : 0), 0);
const largest = (sizes: Float64Array) => sizes.reduce((m, v) => Math.max(m, Math.abs(v)), 0);

const layer = defineLayer<Footprint>({
  build({ rows, lod, style, tokens }) {
    const figures = rows as Partial<Columns<Figures>>;
    const mode = style.mode ?? "split";
    const [poc, area, imbalances] = (["poc", "value_area", "imbalances"] as const).map((key) => style[key] !== false);

    let h = Infinity;
    for (const prices of rows.price)
      for (let i = 1; i < prices.length; i++) {
        const gap = prices[i]! - prices[i - 1]!;
        if (gap > 0 && gap < h) h = gap;
      }
    if (h === Infinity) h = ROW_PX * lod.pricePerPx;
    // Each figure part holds only where its own column does for the row: a null is NaN, in a list too (an empty one counts as null).
    const has = (column: keyof Figures, r: number) => Number.isFinite((figures[column] as Float64Array | undefined)?.[r]);
    const listed = (column: keyof Figures, r: number) => {
      const list = (figures[column] as Float64Array[] | undefined)?.[r];
      return list?.some(Number.isFinite) ? list : null;
    };
    const count = (column: keyof Figures, r: number) => (has(column, r) ? (figures[column] as Float64Array)[r]! : 0);

    // A bar's instances: a rect and a label per cell drawn, and its figures' outline and segments. The newest bars that fit under the cap are kept.
    const cost = (r: number) => {
      const n = rows.price[r]!.length;
      const cells =
        mode === "delta" ? (listed("delta_at", r) ? n + sized(listed("delta_at", r)!) : 0)
        : mode === "total" ? n + sized(rows.value[r]!)
        : (mode === "profile" ? n : 2 * n) + sized(rows.sell[r]!) + sized(rows.buy[r]!);
      return cells + (has("poc", r) || has("val", r) ? 5 + count("stacks_buy", r) + count("stacks_sell", r) : 0);
    };
    let [first, used] = [rows.length, 0];
    while (first > 0 && used + cost(first - 1) <= MAX_INSTANCES) used += cost(--first);

    const rect = { x0: [] as number[], x1: [] as number[], y0: [] as number[], y1: [] as number[], rgba: [] as number[], row: [] as number[], cell: [] as number[] };
    const box = (column: string) => ({ column, x: [] as number[], y: [] as number[], x1: [] as number[], y1: [] as number[], row: [] as number[], cell: [] as number[] });
    const line = () => ({ x0: [] as number[], y0: [] as number[], x1: [] as number[], y1: [] as number[], rgba: [] as number[], row: [] as number[] });
    // Delta mode prints a column the product may not serve: then there is no label set (a label's column must be served).
    const cells = mode === "split" ? [box("sell"), box("buy")] : mode === "delta" ? (figures.delta_at ? [box("delta_at")] : []) : [box("value")];
    const [thin, wide] = [line(), line()];
    const fill = (r: number, c: number, x0: number, x1: number, y0: number, y1: number, rgba: number) => {
      rect.x0.push(x0), rect.x1.push(x1), rect.y0.push(y0), rect.y1.push(y1), rect.rgba.push(rgba), rect.row.push(r), rect.cell.push(c);
    };
    const label = (b: ReturnType<typeof box>, r: number, c: number, x0: number, x1: number, y0: number, y1: number) => {
      b.x.push(x0), b.x1.push(x1), b.y.push(y0), b.y1.push(y1), b.row.push(r), b.cell.push(c);
    };
    const segment = (l: ReturnType<typeof line>, r: number, x0: number, y0: number, x1: number, y1: number, rgba: number) => {
      l.x0.push(x0), l.y0.push(y0), l.x1.push(x1), l.y1.push(y1), l.rgba.push(rgba), l.row.push(r);
    };

    for (let r = first; r < rows.length; r++) {
      const [t, span, prices] = [rows.ts_utc[r]! * 1000, rows.span_ms[r]!, rows.price[r]!];
      const at = (share: number) => t + share * span;
      // A served row is labelled by its low edge; any other price is its row's middle.
      const height = Number.isFinite(figures.row?.[r]) ? figures.row![r]! : h;
      const middle = (price: number) => price + (Number.isFinite(figures.row?.[r]) ? height / 2 : 0);
      const [low, high] = [(price: number) => middle(price) - height / 2, (price: number) => middle(price) + height / 2];
      const shade = (share: number) => STEPS.find(([under]) => share < under)?.[1] ?? DENSEST;

      if (mode === "profile") {
        const top = largest(rows.value[r]!);
        for (let c = 0; c < prices.length; c++) {
          // A number's box is its whole row, since its text is sized by the row; the fill keeps FILL.
          label(cells[0]!, r, c, at(WHOLE[0]), at(WHOLE[1]), low(prices[c]!), high(prices[c]!));
          let x = at(WHOLE[0]);
          for (const [size, colour] of [[rows.sell[r]![c]!, tokens.down], [rows.buy[r]![c]!, tokens.up]] as const) {
            if (!(size > 0)) continue;
            const x1 = x + (size / top) * (WHOLE[1] - WHOLE[0]) * span;
            fill(r, c, x, x1, middle(prices[c]!) - FILL * height, middle(prices[c]!) + FILL * height, withAlpha(colour, BAR));
            x = x1;
          }
        }
      } else {
        const sides =
          mode === "split" ?
            [
              { sizes: rows.sell[r]!, edge: SELL, colour: () => tokens.down, flags: imbalances ? listed("imbalance_sell", r) : null, labels: cells[0]! },
              { sizes: rows.buy[r]!, edge: BUY, colour: () => tokens.up, flags: imbalances ? listed("imbalance_buy", r) : null, labels: cells[1]! },
            ]
          : mode === "delta" ? (listed("delta_at", r) ? [{ sizes: listed("delta_at", r)!, edge: WHOLE, colour: (v: number) => (v > 0 ? tokens.up : tokens.down), flags: null, labels: cells[0]! }] : [])
          : [{ sizes: rows.value[r]!, edge: WHOLE, colour: () => tokens.muted, flags: null, labels: cells[0]! }];
        for (const { sizes, edge, colour, flags, labels } of sides) {
          const top = largest(sizes);
          for (let c = 0; c < prices.length; c++) {
            const [x0, x1] = [at(edge[0]), at(edge[1])];
            label(labels, r, c, x0, x1, low(prices[c]!), high(prices[c]!));
            if (!(Math.abs(sizes[c]!) > 0)) continue;
            const alpha = flags?.[c] === 1 ? FLAGGED : shade(Math.abs(sizes[c]!) / top);
            fill(r, c, x0, x1, middle(prices[c]!) - FILL * height, middle(prices[c]!) + FILL * height, withAlpha(colour(sizes[c]!), alpha));
          }
        }
      }

      const [left, right] = [at(WHOLE[0]), at(WHOLE[1])];
      if (poc && has("poc", r)) {
        const [y0, y1] = [low(figures.poc![r]!), high(figures.poc![r]!)];
        for (const [xa, ya, xb, yb] of [[left, y0, right, y0], [right, y0, right, y1], [right, y1, left, y1], [left, y1, left, y0]] as const)
          segment(thin, r, xa, ya, xb, yb, tokens.accent);
      }
      // Just inside the sell edge, so a sell stack's line at the edge leaves it whole.
      const inside = left + 2 * lod.msPerPx;
      if (area && has("val", r) && has("vah", r)) segment(wide, r, inside, low(figures.val![r]!), inside, high(figures.vah![r]!), tokens.ink);
      if (imbalances)
        for (const [runs, x, colour] of [[listed("stack_sell", r), left, tokens.down], [listed("stack_buy", r), right, tokens.up]] as const)
          for (let c = 0; runs && c < runs.length; c++)
            if (runs[c]! > 0 && !(runs[c - 1]! > 0)) segment(wide, r, x, low(prices[c]!), x, high(prices[c + runs[c]! - 1]!), colour);
    }
    const labels = (b: ReturnType<typeof box>) => ({
      x: Float64Array.from(b.x),
      y: Float64Array.from(b.y),
      x1: Float64Array.from(b.x1),
      y1: Float64Array.from(b.y1),
      row: Uint32Array.from(b.row),
      cell: Uint32Array.from(b.cell),
      column: b.column,
    });
    const segments = (l: ReturnType<typeof line>, widthPx: 1 | 2) => ({
      x0: Float64Array.from(l.x0),
      y0: Float64Array.from(l.y0),
      x1: Float64Array.from(l.x1),
      y1: Float64Array.from(l.y1),
      rgba: Uint32Array.from(l.rgba),
      row: Uint32Array.from(l.row),
      widthPx,
    });
    const lines = [segments(thin, 1), segments(wide, 2)].filter((s) => s.x0.length > 0);
    const note = first > 0 && `Newest ${rows.length - first} bars`;
    return {
      rects: {
        x0: Float64Array.from(rect.x0),
        x1: Float64Array.from(rect.x1),
        y0: Float64Array.from(rect.y0),
        y1: Float64Array.from(rect.y1),
        rgba: Uint32Array.from(rect.rgba),
        row: Uint32Array.from(rect.row),
        cell: Uint32Array.from(rect.cell),
      },
      labels: cells.map(labels),
      ...(lines.length > 0 && { segments: lines }),
      ...(note && { note }),
    };
  },
});

/** The least of 1, 2 and 5 times a power of ten at or over `least`: a binding's automatic `row`. */
export function rowStep(least: number): number {
  const e = Math.floor(Math.log10(least));
  // Dividing by a power of ten keeps a fractional step's decimal exact (2 / 1000, not 2 * 0.001).
  return [1, 2, 5, 10].map((m) => (e < 0 ? m / 10 ** -e : m * 10 ** e)).find((s) => s >= least)!;
}

/** While the binding's `row` is 0, the step that keeps a row `AUTO_ROW_PX` tall; a product with no `row` word, or a set one, reads as bound. */
function ask({ lod, words }: Parameters<NonNullable<Builder["ask"]>>[0]): Ask {
  return Number(words.row) !== 0 ? {} : { words: { row: String(rowStep(AUTO_ROW_PX * lod.pricePerPx)) } };
}

export const footprint = { ...layer, ask };
