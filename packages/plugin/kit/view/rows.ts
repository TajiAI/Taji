// The rows of an answer as the kit's parts take them: which is the latest, and each one's key.
import { decimalNumber } from "@taji/kit/state/arrow";
import type { Row, Source } from "./parts";

const EVENT = ["ts_event", "ts_init"];
const KNOWN = ["knowable_utc"];
/** The columns a row's time is read from, the first that states one: those the kernel's sums read (`engine/crates/taji/src/calc.rs`
 *  `Read::clock`) and, of dated records no sum puts in order, when each was known. */
const CLOCKS: Record<string, string[] | undefined> = {
  bars: ["start_dt"],
  trades: EVENT,
  option_flow: EVENT,
  imbalance: EVENT,
  status: EVENT,
  index_daily: ["ts_utc"],
  earnings: ["report_date"],
  corporate_actions: ["ex_date", "effective_date"],
  ratings: KNOWN,
  news: KNOWN,
  transcripts: KNOWN,
  filings: KNOWN,
  insider_trades: KNOWN,
  executive_comp: KNOWN,
  ownership_stakes: KNOWN,
  political_trades: KNOWN,
};
const OWN = ["ts_ms", "ts_utc"];

/** The columns that put `of`'s rows in time; none where a row is a symbol, a contract or a statistic. */
function clockOf({ product = "", words }: Partial<Source>): string[] {
  if (product === "quotes") return words?.from || words?.limit ? ["ts"] : [];
  return CLOCKS[product] ?? (product.includes(".") ? OWN : []);
}

/** Whether `of`'s `rows` are served newest first, as some products are. */
export function newestFirst(rows: Row[], of: Partial<Source>): boolean {
  const clock = clockOf(of);
  const at = (row: Row | undefined) => clock.map((column) => decimalNumber(row?.[column]) ?? Date.parse(String(row?.[column]))).find(Number.isFinite) ?? -Infinity;
  return at(rows[0]) > at(rows.at(-1));
}

/** The latest of `of`'s `rows`. */
export const latestRow = (rows: Row[], of: Partial<Source>): Row | undefined => (newestFirst(rows, of) ? rows[0] : rows.at(-1));

/** Each row's key: its symbol and instant, else its place; the second of two that share one ends in `~2`. */
export function rowKeys(rows: Row[]): string[] {
  const seen = new Map<string, number>();
  return rows.map((row, i) => {
    const key = `${row.symbol ?? ""}@${row.ts_utc ?? i}`;
    const nth = (seen.get(key) ?? 0) + 1;
    seen.set(key, nth);
    return nth === 1 ? key : `${key}~${nth}`;
  });
}
