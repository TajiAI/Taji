// A symbol's news: the kernel's `get/news` rows mapped to stories.
import { addDays, stampIn } from "../calendar/rows";
import { itemOf, symbolsWord } from "../state/item";

/** `provider` the publisher, `by` the data provider that served the row. */
export type Story = { id: string; at: number; symbols: string[]; headline: string; provider: string; by?: string | null; author: string | null; body: string[] };

/** `get/news`'s query for `symbol`'s stories of the past week, `limit` at most: a range read names its `from`, by New York date so the query holds still all day. */
export function latestNews(symbol: string, limit: number, now = Date.now()): string {
  const from = addDays(stampIn(now, "America/New_York").slice(0, 10), -7);
  return `${symbolsWord(itemOf("equity", symbol))}&from=${from}&limit=${limit}`;
}

type Row = Record<string, unknown>;
const text = (v: unknown): string | null => (typeof v === "string" && v.trim() ? v : null);

/** One `get/news` row (`taji_brokerage::reference` news: `published_utc` seconds, `symbols` a list, `body` plain text else `summary`); null without a headline or time. */
function storyOf(row: Row, i: number): Story | null {
  const headline = text(row.headline);
  const at = typeof row.published_utc === "number" ? row.published_utc * 1000 : NaN;
  if (!headline || !Number.isFinite(at)) return null;
  const symbols = Array.isArray(row.symbols) ? row.symbols.filter((one): one is string => typeof one === "string") : [];
  const body = (text(row.body) ?? text(row.summary) ?? "")
    .split(/\n\s*\n/)
    .map((one) => one.trim())
    .filter(Boolean);
  return {
    id: String(row.id ?? i),
    at,
    symbols,
    headline,
    provider: text(row.source) ?? "",
    by: text(row.provider),
    author: text(row.author),
    body,
  };
}

/** The stories a `get/news` answer holds, newest first; none for a refusal, an unknown shape or no rows. */
export function storiesOf(answer: unknown): Story[] {
  const rows = (answer as { rows?: unknown } | null)?.rows;
  if (!Array.isArray(rows)) return [];
  const stories = rows.flatMap((row, i) => {
    const one = row && typeof row === "object" ? storyOf(row as Row, i) : null;
    return one ? [one] : [];
  });
  return stories.sort((a, b) => b.at - a.at);
}

const RELATIVE = new Intl.RelativeTimeFormat("en-US", { numeric: "auto" });
const DAY = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });

/** A row's time: `5 hours ago`, `yesterday`, `3 days ago` within the week, else `Oct 7`. */
export function ago(at: number, now: number): string {
  const minutes = Math.max(0, Math.round((now - at) / 60_000));
  if (minutes < 60) return RELATIVE.format(-Math.max(1, minutes), "minute");
  if (minutes < 24 * 60) return RELATIVE.format(-Math.round(minutes / 60), "hour");
  const days = Math.round(minutes / (24 * 60));
  return days <= 7 ? RELATIVE.format(-days, "day") : DAY.format(at);
}
