// What analysts expect of a stock, as the Financials' Forecast tab draws it: the price target and the count of views
// (`get/fundamentals` `kind=analyst`), the consensus by period (`get/estimates`) and each firm's action (`get/ratings`).
// Every figure is the kernel's; the window selects, places and words it.
import { decimalNumber } from "../state/arrow";
import { figure, type Unit } from "./Chart";
import { analystOf, MONTH, type Line, type Table } from "./rows";

/** The analysts' lowest, mean and highest target, null each not stated; `upside` the kernel's, off that same mean. */
export type PriceTarget = { low: number | null; mean: number | null; high: number | null; upside: number | null };

/** The price target an `analyst` answer holds; null where it states none of the three. */
export function priceTargetOf(answer: unknown): PriceTarget | null {
  const [low, mean, high, upside] = ["target_low", "target_price", "target_high", "target_upside"].map((line) => analystOf(answer, line));
  if (!low && !mean && !high) return null;
  return { low: low?.value ?? null, mean: mean?.value ?? null, high: high?.value ?? null, upside: mean && upside?.known === mean.known ? upside.value : null };
}

/** Where each price stands along the track, in percent of a scale that holds them all (a last price can lie outside low
 *  to high); null unless both ends of the targets are stated. */
export function trackOf({ low, mean, high }: PriceTarget, last: number | null): { low: number; high: number; mean: number | null; last: number | null } | null {
  if (low === null || high === null) return null;
  const stated = [low, mean, high, last].filter((one) => one !== null);
  const [from, to] = [Math.min(...stated), Math.max(...stated)];
  const at = (price: number) => (to === from ? 50 : ((price - from) / (to - from)) * 100);
  return { low: at(low), high: at(high), mean: mean === null ? null : at(mean), last: last === null ? null : at(last) };
}

export type View = { name: "Buy" | "Hold" | "Sell"; count: number };

/** How many analysts hold each view an `analyst` answer states, zero a stated count. */
export function viewsOf(answer: unknown): View[] {
  return ([["Buy", "analyst_buy"], ["Hold", "analyst_hold"], ["Sell", "analyst_sell"]] as const).flatMap(([name, line]) => {
    const held = analystOf(answer, line);
    return held ? [{ name, count: held.value }] : [];
  });
}

/** A `get/estimates` row (`taji_brokerage::reference` `estimates`): decimals as text, `unit` null where the provider does not say. */
export type Estimate = {
  symbol: string;
  knowable_utc: number;
  period: "annual" | "quarterly";
  period_end_date: string;
  line: "revenue" | "eps" | "ebitda" | "ebit" | "net_income";
  low: string | null;
  mean: string | null;
  high: string | null;
  analysts: number | null;
  unit: string | null;
  provider: string | null;
};

const LINES: [line: Estimate["line"], name: string, unit: Unit][] = [
  ["revenue", "Revenue", "money"],
  ["eps", "EPS", "price"],
  ["ebitda", "EBITDA", "money"],
  ["ebit", "EBIT", "money"],
  ["net_income", "Net income", "money"],
];

/** `rows` of one `period` kind as a statement table: a column a period end, oldest first, a line its means over its high,
 *  low and analysts, opening on the first period that ends `today` or later; null where the answer holds none. */
export function estimatesOf(rows: Estimate[], period: Estimate["period"], today: string): Table | null {
  const held = rows.filter((row) => row.period === period);
  const dates = [...new Set(held.map((row) => row.period_end_date))].sort();
  const stated = LINES.flatMap(([line, name, unit]) => {
    const cells = dates.map((date) => held.find((row) => row.line === line && row.period_end_date === date));
    return cells.some(Boolean) ? [{ name, unit, cells, code: cells.find((row) => row?.unit)?.unit?.toUpperCase() ?? null }] : [];
  });
  if (!stated.length) return null;
  // The head speaks for every line, so one line of no stated currency leaves each other line to name its own.
  const currency = stated.every((one) => one.code) ? stated[0]!.code : null;
  const ahead = dates.findIndex((date) => date >= today);
  return {
    // A fiscal year is named by its company (one ending Jan 2027 is FY 2026 or FY 2027), which no estimate states: its end is.
    periods: dates.map((date) => `${period === "annual" ? "FY" : "Q"} ending ${MONTH.format(Date.parse(date))}`),
    dates,
    ...(ahead < 0 ? {} : { opens: ahead }),
    currency,
    lines: stated.map(({ name, unit, cells, code }): Line => {
      const providers = cells.map((row) => row?.provider ?? null);
      const of = (key: "low" | "mean" | "high" | "analysts") => cells.map((row) => decimalNumber(row?.[key]));
      const children = ([["High", "high", unit], ["Low", "low", unit], ["Analysts", "analysts", "count"]] as const)
        .map(([name, key, unit]): Line => ({ name, values: of(key), unit, providers }))
        .filter((one) => one.values.some((value) => value !== null));
      return { name: code && code !== currency ? `${name} (${code})` : name, values: of("mean"), unit, providers, ...(children.length ? { children } : {}) };
    }),
  };
}

/** A `get/ratings` row (`taji_brokerage::reference` `ratings`): one firm's action, `action` null where it set a target alone. */
export type Rating = {
  symbol: string;
  knowable_utc: number;
  date: string | null;
  firm: string;
  analyst: string | null;
  action: "upgrade" | "downgrade" | "initiate" | "maintain" | "reiterate" | null;
  grade_from: string | null;
  grade_to: string | null;
  target_from: string | null;
  target_to: string | null;
  provider: string | null;
};

/** A row's own key: a firm can state two actions one day, both known when it ends. */
export const ratingKey = (row: Rating): string => [row.knowable_utc, row.firm, row.grade_to, row.target_to].join("|");

const ACTIONS: Record<NonNullable<Rating["action"]>, string> = { upgrade: "Upgrade", downgrade: "Downgrade", initiate: "Initiated", maintain: "Maintained", reiterate: "Reiterated" };
export const actionWord = (action: Rating["action"]): string => (action ? ACTIONS[action] : "Target set");

/** What a firm moved `to`, `—` where it does not say, and `from`, null where that is not stated or the same. */
export type Move = { to: string; from: string | null };
const moved = (from: string | null, to: string | null): Move => ({ to: to ?? "—", from: from === to ? null : from });
const priced = (text: string | null): string | null => {
  const price = decimalNumber(text);
  return price === null ? null : figure(price, "price");
};

export const gradeMove = (row: Rating): Move => moved(row.grade_from, row.grade_to);
export const targetMove = (row: Rating): Move => moved(priced(row.target_from), priced(row.target_to));
