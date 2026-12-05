// The stock `taji.footprint` builder, for a `cells` product of per-bar sizes by price and side: at each price a sell cell left of the bar and a buy cell right,
// shaded by its size against the bar's largest on that side, with a box label naming the size.
import { defineLayer, MAX_INSTANCES } from "../index";

type Footprint = { ts_utc: number; span_ms: number; price: readonly number[]; value: readonly number[]; buy: readonly number[]; sell: readonly number[]; unknown: readonly number[] };

// Cell edges as shares of the bar's span, leaving the middle for the candle.
const SELL: [number, number] = [0.04, 0.46];
const BUY: [number, number] = [0.54, 0.96];
const FILL = 0.46; // of a row's height, each way from its price
const ROW_PX = 14; // a row's height where no bar lists two prices
// Four steps of alpha, by a size's share of the bar's largest on its side.
const STEPS: [under: number, alpha: number][] = [[0.25, 0.14], [0.5, 0.26], [0.75, 0.4]];
const DENSEST = 0.56;

const withAlpha = (rgba: number, opacity: number) => ((rgba & 0xffffff00) | Math.round(opacity * 255)) >>> 0;

const sized = (sizes: Float64Array) => sizes.reduce((n, v) => n + (v > 0 ? 1 : 0), 0);

export const footprint = defineLayer<Footprint>({
  build({ rows, lod, tokens }) {
    let h = Infinity;
    for (const prices of rows.price)
      for (let i = 1; i < prices.length; i++) {
        const gap = prices[i]! - prices[i - 1]!;
        if (gap > 0 && gap < h) h = gap;
      }
    if (h === Infinity) h = ROW_PX * lod.pricePerPx;

    // A bar's instances: a rect per side with size and a label per side and price. The newest bars that fit under the cap are kept.
    const cost = (r: number) => rows.price[r]!.length * 2 + sized(rows.sell[r]!) + sized(rows.buy[r]!);
    let [first, used] = [rows.length, 0];
    while (first > 0 && used + cost(first - 1) <= MAX_INSTANCES) used += cost(--first);

    const rect = { x0: [] as number[], x1: [] as number[], y0: [] as number[], y1: [] as number[], rgba: [] as number[], row: [] as number[], cell: [] as number[] };
    const box = () => ({ x: [] as number[], y: [] as number[], x1: [] as number[], y1: [] as number[], row: [] as number[], cell: [] as number[] });
    const [sells, buys] = [box(), box()];
    for (let r = first; r < rows.length; r++) {
      const [t, span, prices] = [rows.ts_utc[r]! * 1000, rows.span_ms[r]!, rows.price[r]!];
      const sides = [
        { sizes: rows.sell[r]!, edge: SELL, colour: tokens.down, labels: sells },
        { sizes: rows.buy[r]!, edge: BUY, colour: tokens.up, labels: buys },
      ];
      for (const { sizes, edge, colour, labels } of sides) {
        const top = sizes.reduce((m, v) => (v > m ? v : m), 0);
        for (let c = 0; c < prices.length; c++) {
          const [x0, x1, y0, y1] = [t + edge[0] * span, t + edge[1] * span, prices[c]! - FILL * h, prices[c]! + FILL * h];
          // A number's box is its whole row, since its text is sized by the row; the fill keeps FILL.
          labels.x.push(x0), labels.x1.push(x1), labels.y.push(prices[c]! - h / 2), labels.y1.push(prices[c]! + h / 2), labels.row.push(r), labels.cell.push(c);
          if (!(sizes[c]! > 0)) continue;
          const share = sizes[c]! / top;
          rect.x0.push(x0), rect.x1.push(x1), rect.y0.push(y0), rect.y1.push(y1), rect.row.push(r), rect.cell.push(c);
          rect.rgba.push(withAlpha(colour, STEPS.find(([under]) => share < under)?.[1] ?? DENSEST));
        }
      }
    }
    const label = (b: ReturnType<typeof box>, column: string) => ({
      x: Float64Array.from(b.x),
      y: Float64Array.from(b.y),
      x1: Float64Array.from(b.x1),
      y1: Float64Array.from(b.y1),
      row: Uint32Array.from(b.row),
      cell: Uint32Array.from(b.cell),
      column,
    });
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
      labels: [label(sells, "sell"), label(buys, "buy")],
      ...(first > 0 ? { note: `Newest ${rows.length - first} bars` } : {}),
    };
  },
});
