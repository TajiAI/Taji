// How a served value prints: the parts, the table pane's cells and a written pane's own words.
import { decimalsOf, grouped } from "@taji/kit/chart/instrument";
import { decimalNumber } from "@taji/kit/state/arrow";
import { classOf } from "@taji/kit/state/item";
import { asOfIn, clockIn } from "@taji/kit/state/time";
import { cellText, wordsOf as spaced, type Unit } from "../../layer/tip";

export type Format = "price" | "percent" | "fraction" | "ratio" | "int" | "date" | "time" | "dollars" | "text";

/** Exactly `digits` decimals; `signed`, a rise with its plus. */
export const digitsOf = (digits: number, signed = false) => new Intl.NumberFormat("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits, signDisplay: signed ? "exceptZero" : "auto" });

const PERCENT = digitsOf(2, true);
const RATIO = digitsOf(2);
/** A ratio under 1 of no format: a volatility of 0.3214 and a delta of 0.0451 are lost at two decimals. */
const PART = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 4 });
const INT = digitsOf(0);
const COMPACT = { notation: "compact", style: "currency", currency: "USD", minimumFractionDigits: 2, maximumFractionDigits: 2 } as const;
const DOLLARS = new Intl.NumberFormat("en-US", { ...COMPACT, signDisplay: "exceptZero" });
const USD = new Intl.NumberFormat("en-US", COMPACT);
const PLAIN = new Intl.NumberFormat("en-US", { maximumFractionDigits: 4 });

/** A formatted number with the price axis's minus. */
export const minus = (text: string) => text.replace(/^-/, "−");

/** The classes whose prices are finer than a cent as a rule: a euro future at 1.08525, a coin at 0.00001234. */
const FINE: ReadonlySet<string> = new Set(["future", "future_option", "crypto", "forex"]);

/** The decimals a price of `item` prints at. A stock's, an option's, an index's or one of no item: 2, or 4 under $1. A `FINE` one's: its own,
 *  2 to 8, as far as six figures, and a future's past them (a Treasury at 110.515625) but one worked out, an average say, whose have no end. */
export function priceDigits(n: number, item = ""): number {
  const kind = classOf(item);
  if (!FINE.has(kind)) return Math.abs(n) < 1 ? 4 : 2;
  const own = decimalsOf(n);
  const six = 5 - Math.floor(Math.log10(Math.abs(n)));
  return Math.min(8, Math.max(2, kind.startsWith("future") && own <= 8 ? own : Math.min(own, six)));
}

/** `n` as a price of `item`. */
export const priceText = (n: number, item?: string) => minus(grouped(n, priceDigits(n, item)));

/** What a value is of: its column's `unit`, whether its text is a `decimal`'s, and the `item` whose price it may be. */
export type Of = { unit?: string; decimal?: boolean; item?: string };

/** A number of no format: up to four decimals. */
export const plain = (n: number) => minus(PLAIN.format(n));

/** A decimal's exact text with thousands separators. */
const separated = (text: string) => minus(text.replace(/^-?\d+/, (whole) => whole.replace(/\B(?=(\d{3})+$)/g, ",")));

/** The unit words a column's field states, as the kernel spells them (`taji_plugin`'s `Unit`). */
const UNITS: ReadonlySet<string> = new Set<Unit>(["price", "usd", "shares", "contracts", "ratio", "percent", "count"]);

/** The units of what is counted, short enough under 100,000 to print in full. */
const COUNTS: ReadonlySet<string> = new Set<Unit>(["shares", "contracts", "count"]);

/** Past a round value's last digit is a float's own noise alone. */
const ROUND = new Intl.NumberFormat("en-US", { maximumFractionDigits: 10 });
const AXIS_DOLLARS = new Intl.NumberFormat("en-US", { notation: "compact", style: "currency", currency: "USD", minimumFractionDigits: 0, maximumFractionDigits: 2 });

/** A round value on an axis in its column's `unit`: `-2%`, `$1.5B`, with no digit it does not need. */
export const roundText = (n: number, unit?: string) => minus(unit === "usd" ? AXIS_DOLLARS.format(n) : `${ROUND.format(n)}${unit === "percent" ? "%" : ""}`);

/** `roundText` for an axis whose figures print in `format`, else in `unit`. */
export const axisText = (n: number, format: Format | undefined, unit?: string) =>
  format === "fraction" ? roundText(n * 100, "percent") : roundText(n, format === "percent" ? "percent" : format === "dollars" ? "usd" : format ? undefined : unit);

/** A column's name in words: `gap_pct` is "Gap %". */
export const wordsOf = (column: string) => (column === "ts_utc" ? "Time" : spaced(column).replace(/\bpct\b/gi, "%"));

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

const DAY = 86_400;

const days = new Map<string, Record<"day" | "dated" | "year" | "month", Intl.DateTimeFormat>>();

/** `zone`'s words for a day. */
function daysIn(zone: string) {
  let held = days.get(zone);
  if (!held) days.set(zone, (held = { day: new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", day: "numeric" }), dated: new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", day: "numeric", year: "numeric" }), year: new Intl.DateTimeFormat("en-US", { timeZone: zone, year: "numeric" }), month: new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", year: "numeric" }) }));
  return held;
}

/** `t`'s day in `zone`, off epoch seconds: `Sep 30`, with its year where that is not this one. */
export function dayText(t: number, zone: string, now = Date.now() / 1000): string {
  const held = daysIn(zone);
  return held[held.year.format(t * 1000) === held.year.format(now * 1000) ? "day" : "dated"].format(t * 1000);
}

/** `t`'s day on an axis `span` seconds long, short enough for a narrow plot: `Sep 30`, or `Dec ’25` past half a year, cut
 * from the whole year: a two-digit one has its own ’ since CLDR 49. */
export const axisDay = (t: number, zone: string, span: number) => (span > 183 * DAY ? daysIn(zone).month.format(t * 1000).replace(/ \d\d/, " ’") : dayText(t, zone, t));

/** When a figure is from: its time where that is today in `zone`, else its day. */
export const whenText = (t: number, zone: string, now: number) => (dayText(t, zone, now) === dayText(now, zone, now) ? clockIn(zone)(t * 1000) : dayText(t, zone, now));

/** The zone `times` have their days in: a daily bar is stamped at its day's midnight UTC. */
export const dayZone = (times: number[], zone: string) => (times.every((t) => t % DAY === 0) ? "UTC" : zone);

/** Whether `times` differ by their day alone: one stamped at a clock time still says it. */
export function onlyDays(times: number[], zone: string): boolean {
  if (times.length === 0) return false;
  if (dayZone(times, zone) === "UTC") return true;
  const clock = stampsIn(zone).time;
  return times.length > 1 && times.every((t) => clock(t) === clock(times[0]!));
}

/** A served value's words in `format` and `zone`: a decimal's exact text prints as its number, a `price` at its `item`'s own decimals, a
 *  `fraction` as its percent and a day served as text (`2027-01-28`) as its `date`; with no format it prints in its column's `unit`, else
 *  a number and a `decimal` with separators, and any other text, whose digits may be an id's, as served. Null where nothing was served. */
export function printed(value: unknown, format: Format | null | undefined, zone: string, { unit, decimal, item }: Of = {}): string | null {
  if (value === null || value === undefined || (typeof value === "number" && !Number.isFinite(value))) return null;
  const n = decimalNumber(value);
  const day = format === "date" && /^\d{4}-\d\d-\d\d$/.test(String(value)) ? Date.parse(String(value)) : NaN;
  if (!Number.isNaN(day)) return dayText(day / 1000, "UTC");
  if (n === null || format === "text") return String(value);
  if (!format && unit === "usd") return minus(USD.format(n));
  if (!format && unit === "ratio" && Math.abs(n) < 1) return minus(PART.format(n));
  if (!format && unit && COUNTS.has(unit) && Math.abs(n) < 100_000) return plain(n);
  if (!format && unit && UNITS.has(unit)) return cellText(n, unit as Unit, (v) => priceText(v, item));
  if (!format) return typeof value === "number" ? plain(n) : decimal ? separated(String(value)) : minus(String(value));
  if (format === "price") return priceText(n, item);
  if (format === "percent") return `${minus(PERCENT.format(n))}%`;
  if (format === "fraction") return `${minus(PERCENT.format(n * 100))}%`;
  if (format === "int") return minus(INT.format(n));
  if (format === "date" || format === "time") return stampsIn(zone)[format](n);
  return minus((format === "dollars" ? DOLLARS : RATIO).format(n));
}

/** `printed` in a view, where a plus says a direction: a part of one has none, nor has what else is `sized`. */
export const viewText = (value: unknown, format: Format | null | undefined, zone: string, of?: Of, sized = format === "fraction") => {
  const text = printed(value, format, zone, of);
  return sized ? (text?.replace(/^\+/, "") ?? null) : text;
};

/** How `column` of an answer's `rows` prints in `format`: as `viewText` does, but dates that differ by their day alone print the day, a daily
 *  bar's the one it is stamped. */
export function columnText(rows: Record<string, unknown>[], column: string, format: Format | null | undefined, zone: string): (value: unknown, of?: Of, sized?: boolean) => string | null {
  const times = format === "date" ? rows.map((row) => decimalNumber(row[column])).filter((at) => at !== null) : [];
  const day = onlyDays(times, zone) ? dayZone(times, zone) : null;
  return (value, of, sized) => {
    const at = decimalNumber(value);
    return day !== null && at !== null ? dayText(at, day) : viewText(value, format, zone, of, sized);
  };
}

/** The round step nearest `raw`: 1, 2 or 5 by a power of ten. */
export function roundStep(raw: number): number {
  const unit = 10 ** Math.floor(Math.log10(raw));
  return (raw / unit >= Math.sqrt(50) ? 10 : raw / unit >= Math.sqrt(10) ? 5 : raw / unit >= Math.SQRT2 ? 2 : 1) * unit;
}

/** Round values, about `count` of them, across `[lo, hi]`. */
export function axisTicks(lo: number, hi: number, count: number): number[] {
  const raw = (hi - lo) / count;
  const unit = 10 ** Math.floor(Math.log10(raw));
  return ticksBy([1, 2, 5, 10].map((m) => m * unit).find((s) => s >= raw)!, lo, hi);
}

/** The multiples of `step` across `[lo, hi]`. */
export function ticksBy(step: number, lo: number, hi: number): number[] {
  const out: number[] = [];
  for (let i = Math.ceil(lo / step); i * step <= hi; i++) out.push(i * step);
  return out;
}
