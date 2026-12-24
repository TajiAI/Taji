// The plain rows the kernel's row products serve (`get/details`, `get/fundamentals` and the Arrow row products), as the window reads them.
import { itemsIn } from "./item";


/** One row by column name, as `rowsFromArrow` reads it. */
export type ArrowRow = Record<string, unknown>;

/** A read's rows and, off its metadata, its `provider`, `lapsed` (why a live read's feed ended), `lost` (frames
 *  dropped), `providers` (economic's answering providers) and `summary` (each symbol's figures that are not rows,
 *  `""` a symbol-less part's); null and 0 where unnamed. A plugin's own product also names the plugin that computed it
 *  (`computed_by`) and, for an estimate, the `model` that says how; each row's `knowable_utc` is a column of `rows`.
 *  `missing` is each symbol asked that no row is of, with why; `fields` what a column counts (the manifest's unit word) and
 *  means, that its text is a `decimal`'s, never an id's, and for a sum the `calc` asked, its formula; `follows` the items
 *  whose price moves a read under a sum; and, by item, of these rows or of a read under their sum: `feed` the provider's feed that quoted a chain, `delay_s` how
 *  many seconds late one runs, null where unsaid, and `gaps` the spans its provider holds no bar of; `cut` how many rows the kernel stopped at, more left, the ask naming no `limit`. Each is absent where there is none. */
export type RowsBody = { rows: ArrowRow[]; provider: string | null; lapsed: string | null; lost: number; providers?: string[]; summary?: Record<string, Record<string, unknown>>; computed_by?: { plugin: string; version: string }; model?: string; missing?: { symbol: string; reason: string }[]; fields?: Record<string, { unit?: string; doc?: string; decimal?: true; calc?: string }>; follows?: string[]; feed?: Record<string, string>; delay_s?: Record<string, number | null>; gaps?: Record<string, { from_utc: number; to_utc: number }[]>; cut?: number };

/** Whether a pane pinned to a provider reads `product` from it: a plugin's own (`<id>.<name>`) is its plugin's alone to serve, and `calc` is of no provider. */
export const pinnable = (product: string): boolean => product !== "calc" && !product.includes(".");

/** The reads whose answer moves with a symbol's price, a plugin's own beside them; any other stands for the day. */
const MOVING: ReadonlySet<string> = new Set(["bars", "calc", "chains", "quotes", "statistics", "trades"]);

/** Whether a price moves `product`'s answer to `words`: a span that ends at an instant is past. */
export const moves = ({ product, words }: { product?: string | null; words?: Record<string, string> | null }): boolean => product != null && (MOVING.has(product) || product.includes(".")) && !words?.to && !words?.at;

/** The items whose price moves `read`'s answer: those the answer says a sum in it `follows` and, where the product itself `moves`, those asked for. */
export const followed = (read: { product: string; words?: Record<string, string> }, follows: string[] = []): string[] => [
  ...new Set([...follows, ...(read.product !== "calc" && moves(read) ? itemsIn(read.words?.symbols ?? "") : [])]),
];

/** Whether a sum is among `body`'s columns. */
export const summed = ({ fields = {} }: Pick<RowsBody, "fields">): boolean => Object.values(fields).some(({ calc }) => calc);

/** `get/details`'s row of a symbol, composed per column off the linked sources; decimals exact text, dates `YYYY-MM-DD`,
 *  null where no source states it. `sources` is each stated column and its provider, in column order. */
export type DetailsRow = {
  symbol: string;
  knowable_utc: number;
  name: string | null;
  kind: string | null;
  exchange: string | null;
  currency: string | null;
  country: string | null;
  sector: string | null;
  industry: string | null;
  description: string | null;
  ceo: string | null;
  headquarters: string | null;
  employees: number | null;
  founded_year: number | null;
  homepage: string | null;
  cusip: string | null;
  figi: string | null;
  cik: string | null;
  logo_url: string | null;
  price_decimals: number | null;
  price_fraction: number | null;
  session_hours: string | null;
  session_liquid_hours: string | null;
  session_time_zone: string | null;
  list_date: string | null;
  expiry_date: string | null;
  underlying: string | null;
  strike: string | null;
  right: string | null;
  tradable: boolean | null;
  shortable: boolean | null;
  fractionable: boolean | null;
  market_cap: string | null;
  pe: string | null;
  pb: string | null;
  eps_ttm: string | null;
  beta: string | null;
  shares_outstanding: string | null;
  float: string | null;
  high_52w: string | null;
  low_52w: string | null;
  high_52w_date: string | null;
  low_52w_date: string | null;
  avg_volume_10d: string | null;
  avg_volume_30d: string | null;
  avg_volume_2w: string | null;
  avg_volume_3m: string | null;
  avg_volume_1y: string | null;
  dividend_yield: string | null;
  dividend_per_share: string | null;
  ex_dividend_date: string | null;
  next_earnings: string | null;
  sources: { column: string; provider: string }[];
};

/** One `get/fundamentals` line: `kind` income|balance|cash_flow|ratios|…, `period` annual|quarterly|ttm|snapshot|day,
 *  `line` the kernel's vocabulary (`revenue`, `cost_of_revenue`, …, costs negative), `value` and `growth_pct` exact text. */
export type FundamentalRow = {
  symbol: string;
  knowable_utc: number;
  kind: string;
  period: string;
  period_end_date: string | null;
  fiscal_year: number | null;
  fiscal_quarter: number | null;
  line: string;
  value: string | null;
  /** A money line's currency code (`usd`, `jpy`), else `shares`, `ratio`, `percent` or `count`. */
  unit: string;
  growth_pct: string | null;
  /** The filing a filing-source row was read from; null from any other provider. */
  accession: string | null;
  /** Whether an earlier vintage of the line differs; null where the provider serves one vintage. */
  restated: boolean | null;
  /** The row's provider: a joined line's own, else the statement's. */
  provider: string | null;
};
