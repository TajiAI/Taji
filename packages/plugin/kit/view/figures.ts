// How a served value prints: the parts, the table pane's cells and a written pane's own words.
import { decimalNumber } from "@taji/kit/state/arrow";
import { asOfIn } from "@taji/kit/state/time";

export type Format = "price" | "percent" | "fraction" | "ratio" | "int" | "date" | "time" | "dollars" | "text";

const digitsOf = (digits: number, signed = false) => new Intl.NumberFormat("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits, signDisplay: signed ? "exceptZero" : "auto" });

const PRICE = digitsOf(2);
const SMALL_PRICE = digitsOf(4);
const PERCENT = digitsOf(2, true);
const RATIO = digitsOf(2);
const INT = digitsOf(0);
const DOLLARS = new Intl.NumberFormat("en-US", { notation: "compact", style: "currency", currency: "USD", minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: "exceptZero" });
const PLAIN = new Intl.NumberFormat("en-US", { maximumFractionDigits: 4 });

/** A number of no format: up to four decimals. */
export const plain = (n: number) => PLAIN.format(n);

type Stamp = (t: number) => string;

const stamps = new Map<string, { date: Stamp; time: Stamp }>();

/** `zone`'s date and time words, off epoch seconds. */
function stampsIn(zone: string) {
  let held = stamps.get(zone);
  if (!held) {
    const clock = new Intl.DateTimeFormat("en-US", { timeZone: zone, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });
    stamps.set(zone, (held = { date: asOfIn(zone), time: (t) => clock.format(t * 1000) }));
  }
  return held;
}

/** A served value's words in `format` and `zone`: a decimal's exact text prints as its number, a `fraction` as
 *  its percent, and with no format text stands as served and a number plain. Null where nothing was served. */
export function printed(value: unknown, format: Format | null | undefined, zone: string): string | null {
  if (value === null || value === undefined || (typeof value === "number" && !Number.isFinite(value))) return null;
  const n = decimalNumber(value);
  if (n === null || format === "text") return String(value);
  if (!format) return typeof value === "number" ? plain(n) : String(value);
  if (format === "price") return (Math.abs(n) < 1 ? SMALL_PRICE : PRICE).format(n);
  if (format === "percent") return `${PERCENT.format(n)}%`;
  if (format === "fraction") return `${PERCENT.format(n * 100)}%`;
  if (format === "int") return INT.format(n);
  if (format === "date" || format === "time") return stampsIn(zone)[format](n);
  return (format === "dollars" ? DOLLARS : RATIO).format(n);
}

/** Round values, about `count` of them, across `[lo, hi]`. */
export function axisTicks(lo: number, hi: number, count: number): number[] {
  const raw = (hi - lo) / count;
  const unit = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * unit).find((s) => s >= raw)!;
  const out: number[] = [];
  for (let i = Math.ceil(lo / step); i * step <= hi; i++) out.push(i * step);
  return out;
}
