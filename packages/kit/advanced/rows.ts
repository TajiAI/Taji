// The Advanced view's figures: the five column sets (Price and Financials off the watchlist's rows and `get/details`,
// the rest no read serves), the symbol distribution, and the Earnings, Dividends and News tabs merged from one
// read per listed symbol through the Calendars' and News' adapters. A field no read serves is null, shown "—"; one whose
// row's own read still pends is "", shown empty, so each row hydrates on its read and no "—" flashes before it.
import { addDays, dividendsOf, earningsOf, type Dividend, type Earning } from "../calendar/rows";
import type { WatchRow } from "../desk/rows";
import { decimalNumber } from "../state/arrow";
import { priceOf } from "../state/quote";
import type { DetailsRow } from "../state/rows";
import { storiesOf, type Story } from "../news/rows";

/** Each answer read, or null while any is pending, so nothing (a "—") flashes before served rows. */
export function answered(reads: { data: unknown; error: Error | null }[]): unknown[] | null {
  return reads.some((read) => read.data === undefined && read.error === null) ? null : reads.map((read) => read.data ?? null);
}

/** Each read's answer on its own: its data, null where it was refused, undefined while it pends. */
export function each<T>(reads: { data: T | undefined; error: Error | null }[]): (T | null | undefined)[] {
  return reads.map((read) => (read.data === undefined && read.error === null ? undefined : (read.data ?? null)));
}

/** A listed symbol's name: its details' (null where none is served), "" while its details read pends. */
export const nameOf = (body: DetailsRow | null | undefined): string | null => (body === undefined ? "" : (body?.name ?? null));

export type SetId = "price" | "financials" | "performance" | "risk" | "technicals";

/** Each set's word and its columns' heads. */
export const SETS: [SetId, string, string[]][] = [
  ["price", "Price", ["Last", "Chg%", "Chg", "Volume", "Avg Vol (10)", "Market Cap"]],
  ["financials", "Financials", ["Revenue", "EPS", "P/E Ratio", "Beta", "Dividend", "Yield"]],
  ["performance", "Performance", ["Perf % 1W", "Perf % 1M", "Perf % 3M", "Perf % YTD", "Perf % 1Y", "Perf % 5Y", "Perf % All time"]],
  ["risk", "Risk", ["Beta 1Y", "Beta 3Y", "Beta 5Y", "Volatility 1D", "Volatility 1W", "Volatility 1M"]],
  ["technicals", "Technicals", ["Tech Rating", "MA Rating", "Os Rating", "RSI (14)", "Mom (10)", "AO", "CCI (20)"]],
];

/** The sets a read serves; the others show the empty state. */
export const SERVED: SetId[] = ["price", "financials"];

/** The first read's refusal where every read of a tab was refused (nothing served it), else null. */
export function refusal(reads: { error: Error | null }[]): Error | null {
  return reads.length > 0 && reads.every((read) => read.error) ? reads[0]!.error : null;
}

/** One cell: a price (with its row's currency), a percent, a count, a ratio, or nothing served. */
export type Cell = { kind: "price" | "change" | "pct" | "count" | "big" | "ratio"; n: number } | null;

/** A watchlist row's cells in `set`'s columns (Price or Financials), `body` its details: a details cell is "" while they pend. */
export function cellsOf(set: "price" | "financials", row: WatchRow, body: DetailsRow | null | undefined): (Cell | "")[] {
  const of = (kind: NonNullable<Cell>["kind"], n: number | null | undefined): Cell => (n === null || n === undefined ? null : { kind, n });
  const held = (kind: NonNullable<Cell>["kind"], field: "market_cap" | "pe" | "dividend_yield") => (body === undefined ? "" : of(kind, decimalNumber(body?.[field])));
  return set === "price"
    ? [of("price", priceOf(row)), of("pct", row.change_pct), of("change", row.change), of("count", row.volume), null, held("big", "market_cap")]
    : [null, null, held("ratio", "pe"), null, null, held("pct", "dividend_yield")];
}

/** Whether the kind `get/details` states is a fund's. */
export const isFund = (kind: string | null | undefined): boolean => ["etf", "fund"].includes(kind?.toLowerCase() ?? "");

/** The symbol type words: an equity's from the kind `get/details` states (null where none does, so an ETF
 *  is never called a stock), every other class's from the class. */
export function typeOf(row: Pick<WatchRow, "class">, body: Pick<DetailsRow, "kind"> | null): string | null {
  const kind = body?.kind?.toLowerCase() ?? null;
  if (isFund(kind)) return "Fund";
  if (kind) return kind[0]!.toUpperCase() + kind.slice(1);
  const word: Record<string, string> = { future: "Futures", option: "Option", crypto: "Crypto", index: "Index", future_option: "Futures option" };
  return word[row.class] ?? null;
}

export type Slice = { label: string; count: number };

/** `labels` counted, the largest first; nulls left out. */
export function slices(labels: (string | null)[]): Slice[] {
  const counts = new Map<string, number>();
  for (const label of labels) if (label) counts.set(label, (counts.get(label) ?? 0) + 1);
  return [...counts].map(([label, count]) => ({ label, count })).sort((a, b) => b.count - a.count || a.label.localeCompare(b.label));
}

/** Every answer's earnings from `today` through 30 days on, by date. */
export function upcomingEarnings(answers: unknown[], today: string): Earning[] {
  const last = addDays(today, 30);
  return answers
    .flatMap((answer) => earningsOf(answer) ?? [])
    .filter((row) => row.date >= today && row.date <= last)
    .sort((a, b) => a.date.localeCompare(b.date) || a.symbol.localeCompare(b.symbol));
}

/** Every answer's cash dividends, by ex-dividend or payment date. */
export function upcomingDividends(answers: unknown[], by: "ex" | "paid"): Dividend[] {
  const key = (row: Dividend) => (by === "ex" ? row.date : (row.paid ?? "9999"));
  return answers.flatMap((answer) => dividendsOf(answer) ?? []).sort((a, b) => key(a).localeCompare(key(b)) || a.symbol.localeCompare(b.symbol));
}

/** Every answer's stories once (by provider and headline), newest first. */
export function headlines(answers: unknown[]): Story[] {
  const seen = new Set<string>();
  return answers
    .flatMap((answer) => storiesOf(answer))
    .filter((story) => {
      const key = `${story.provider}\n${story.headline}`;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    })
    .sort((a, b) => b.at - a.at);
}

/** A story's identity in the merged list: its row key, which outlives a re-sort as more symbols' reads answer. */
export const storyKey = (story: Story): string => `${story.id}\n${story.headline}`;

/** Where the story keyed `key` now sits in `stories`, null when none is open or it is gone. */
export function storyAt(stories: Story[], key: string | null): number | null {
  const at = key === null ? -1 : stories.findIndex((story) => storyKey(story) === key);
  return at < 0 ? null : at;
}

/** The date bands (`.adv-band` sets their capitals): Today & yesterday, then the rest of the next 30 days; a row without the date, its own band. */
export function bandsOf<T>(rows: T[], date: (row: T) => string | null, today: string): [string, T[]][] {
  return (
    [
      ["Today & yesterday", rows.filter((row) => { const at = date(row); return at !== null && at <= today; })],
      ["Next 30 days", rows.filter((row) => { const at = date(row); return at !== null && at > today; })],
      ["Date not served", rows.filter((row) => date(row) === null)],
    ] as [string, T[]][]
  ).filter(([, group]) => group.length > 0);
}
