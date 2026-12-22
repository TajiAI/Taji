// The time left in a forming bar, as the last-price tag's second line reads it: an intraday bar's to its end, a daily
// bar's to its session's close.
import { barSpan } from "./sync";

const INTRADAY = new Set(["1m", "5m", "15m", "30m", "1h", "4h"]);
const DAY = new Intl.DateTimeFormat("en-CA", { timeZone: "America/New_York" });

/** `mm:ss`, `hh:mm:ss` from an hour, until `end`; `00:00` past it. */
export function timeLeft(end: number, now: number): string {
  const left = Math.max(0, Math.floor(end - now));
  const [h, m, s] = [Math.floor(left / 3600), Math.floor((left % 3600) / 60), left % 60];
  const two = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${two(h)}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

/** The time the last bar covers through: its end once that has passed, else `lastTick`, the last that changed it; null with no bar. */
export function coveredTo(rows: { t: number }[], timeframe: string | null, lastTick: number | null): number | null {
  const end = barSpan(rows, rows.length - 1, timeframe)?.[1];
  return end === undefined ? null : Math.min(lastTick ?? end, end);
}

/** Until the intraday bar opened at `t` closes; `null` off an intraday timeframe. */
export function countdown(t: number, timeframe: string | null, now: number): string | null {
  return intraday(timeframe) ? timeLeft(barSpan([{ t }], 0, timeframe)![1], now) : null;
}

/** When the forming bar `last` closes, as the price tag counts to it: an intraday bar's end, a daily bar's `sessionEnd`,
 *  later by a delayed feed's `delay`; null for a closed bar, or on a feed that streams nothing, whose bar never moves. */
export function closesAt(last: { t: number; closed?: boolean } | null, timeframe: string | null, sessionEnd: number | null, liveness: string | null | undefined, delay: number | null | undefined): number | null {
  if (last?.closed !== false || !streams(liveness)) return null;
  const end = intraday(timeframe) ? barSpan([last], 0, timeframe)![1] : sessionEnd;
  return end === null ? null : end + (liveness === "delayed" ? (delay ?? 0) : 0);
}

/** A feed whose forming bar moves: `live` or `delayed`. */
export const streams = (liveness: string | null | undefined) => liveness === "live" || liveness === "delayed";

export const intraday = (timeframe: string | null) => INTRADAY.has(timeframe ?? "");

/** A daily bar's session day, `yyyy-mm-dd`: its New York date at the bar's midday, whichever hour the vendor stamps it. */
export const sessionDay = (t: number) => DAY.format(new Date((t + 43_200) * 1000));
