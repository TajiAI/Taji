// The two axes, computed and nothing else: no DOM, no three, no fetch. Ticks
// are chosen on time and drawn on the index axis, then thinned until no two
// labels touch — a date that would collide or clip is dropped, never squeezed.
import type { ScaleLinear } from "d3-scale";
import { scaleUtc } from "d3-scale";
import type { Row } from "@taji/plugin";
import { round, priceStep } from "@taji/kit/chart/steps";

/** `bold` marks a boundary: a new month or year on a daily series, a new day intraday. */
type TimeTick = { i: number; x: number; label: string; bold: boolean };

/** The display zone a caller names none. */
const NEW_YORK = "America/New_York";
const SHAPES = {
  day: { month: "short", day: "numeric" },
  year: { year: "numeric" },
  monthName: { month: "short" },
  date: { day: "numeric" },
  stamp: { weekday: "short", day: "2-digit", month: "short", year: "2-digit" },
  clock: { hour: "2-digit", minute: "2-digit", hour12: false },
  clockSeconds: { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false },
  weekday: { weekday: "short" },
  wall: { year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric", second: "numeric", hourCycle: "h23" },
} satisfies Record<string, Intl.DateTimeFormatOptions>;
const made = new Map<string, Intl.DateTimeFormat>();
/** One formatter per zone and shape: building one is the slow part. */
function format(timeZone: string, shape: keyof typeof SHAPES): Intl.DateTimeFormat {
  const key = `${timeZone}|${shape}`;
  let one = made.get(key);
  if (!one) made.set(key, (one = new Intl.DateTimeFormat("en-US", { timeZone, ...SHAPES[shape] })));
  return one;
}
/**
 * A daily or longer bar is a session date, whatever the display zone: the kernel stamps it at that date's
 * UTC midnight (`hub/feed.rs`), so it reads in UTC, as the 1D reads `Tue 11 Aug '26` in UTC, New York and
 * Tokyo alike.
 */
const DAY_ZONE = "UTC";

/** A daily or longer timeframe's count and unit (`D`, `2D`, `W`, `3M`, `Y`); null for an intraday one, or none. */
const longer = (timeframe: string | null) => {
  const [, count, unit] = /^(\d*)([DWMY])$/.exec(timeframe ?? "") ?? [];
  return unit ? { n: Number(count || 1), unit } : null;
};
/** Whether a timeframe's bars are session dates, by its unit: a day's, a week's, a month's or a year's, or any number of them. */
export const isDaily = (timeframe: string | null): boolean => longer(timeframe) !== null;

/** One label's own width, near enough: the mono face is about 6 px a glyph. */
const widthOf = (label: string) => label.length * 6 + 10;

/**
 * The time axis, labelled in `zone` (a daily series by its session date). Daily is the tiers
 * (`dailyTicks`); intraday is at most one tick per 90 px of plot, each landing on the first bar at or after its
 * instant. Both run on past the last bar after a pan: a 1D bar's date is the next of `ahead` (the
 * calendar's sessions after the last bar, their UTC midnights), an intraday one's its session's next slot (`slotsAfter`).
 * `xOf` is the caller's own index scale, which is what keeps this pure.
 */
export function timeTicks(
  rows: Row[],
  i0: number,
  i1: number,
  plotW: number,
  timeframe: string | null,
  xOf: (i: number) => number,
  zone = NEW_YORK,
  ahead: number[] = [],
  bricks = false,
): TimeTick[] {
  const daily = isDaily(timeframe);
  const lo = Math.max(0, Math.ceil(i0));
  const past = Math.floor(i1) - (rows.length - 1);
  const slots = !daily && past > 0 ? slotsAfter(rows, past) : [];
  const hi = Math.min(daily && rows.length ? Infinity : rows.length - 1 + slots.length, Math.floor(i1));
  if (hi <= lo || plotW <= 0) return [];
  if (daily) return dailyTicks((i) => tAt(rows, i, timeframe!, ahead), lo, hi, plotW, xOf, timeframe === "D");
  const tOf = (i: number) => (i < rows.length ? rows[i]!.t : slots[i - rows.length]!);
  const kept: TimeTick[] = [];
  // Against the last tick drawn, so a dropped tick never takes its new day or year with it; the first against the bar
  // before the window, so it reads the same wherever the window's edge falls in its day.
  let previous = new Date(tOf(Math.max(lo - 1, 0)) * 1000);
  let taken = -1;
  let right = -Infinity;
  const step = intervalOf((barSeconds(rows, timeframe) * plotW) / ((xOf(hi) - xOf(lo)) / (hi - lo)) / Math.max(2, Math.floor(plotW / 90)));
  // A brick's time is not a bar's step: bricks keep the window's wall-clock ticks.
  const opening = !bricks && step < DAY_S ? intervalBars(tOf, lo, hi, step, zone) : intradayInstants(tOf, lo, hi, Math.min(hi, rows.length - 1), plotW, zone).map((instant) => firstAtOrAfter(tOf, instant, lo, hi));
  for (const i of opening) {
    if (i === null || i === taken) continue;
    taken = i;
    const when = new Date(tOf(i) * 1000);
    const [label, bold] = labelOf(when, previous, zone, step < 60);
    const half = widthOf(label) / 2;
    const x = xOf(i);
    if (x - half < 0 || x + half > plotW) continue;
    if (x - half <= right) continue;
    right = x + half;
    previous = when;
    kept.push({ i, x, label, bold });
  }
  return kept;
}

/** d3's time-tick intervals to a day, in seconds (`d3-time`'s `tickIntervals`). */
const INTERVALS = [1, 5, 15, 30, 60, 300, 900, 1800, 3600, 3 * 3600, 6 * 3600, 12 * 3600];
const DAY_S = 86_400;

/** The interval for `target` seconds a tick by d3's own rule: the nearer by ratio of the two either side of it; a day or more past half a day's. */
function intervalOf(target: number): number {
  const list = [...INTERVALS, DAY_S];
  const at = list.findIndex((one) => one > target);
  if (at < 0) return DAY_S;
  if (at === 0) return list[0]!;
  return target / list[at - 1]! < list[at]! / target ? list[at - 1]! : list[at]!;
}

/** A bar's seconds: its timeframe's (`5m`, `1h`), else the least gap between the last bars. */
function barSeconds(rows: Row[], timeframe: string | null): number {
  const named = /^(\d+)(s|m|h)$/.exec(timeframe ?? "");
  if (named) return Number(named[1]) * { s: 1, m: 60, h: 3600 }[named[2] as "s" | "m" | "h"];
  const gaps = rows.slice(-50).map((row, k, all) => (k ? row.t - all[k - 1]!.t : Infinity)).filter((gap) => gap > 0);
  return gaps.length ? Math.min(...gaps) : 60;
}

/** A zone's offset holds across a quarter hour: every clock change falls on one, Adelaide's and Lord Howe's at the half. */
const QUARTER = 900;
/** Each zone's UTC offset in seconds, by the quarter hour it is read at: a frame reads one a bar, and the formatter is slow. */
const offsets = new Map<string, Map<number, number>>();
function offsetOf(zone: string, t: number): number {
  let zoned = offsets.get(zone);
  if (!zoned) offsets.set(zone, (zoned = new Map()));
  const quarter = Math.floor(t / QUARTER);
  let offset = zoned.get(quarter);
  if (offset === undefined) {
    const part = Object.fromEntries(format(zone, "wall").formatToParts(quarter * QUARTER * 1000).map(({ type, value }) => [type, Number(value)]));
    offset = Date.UTC(part.year!, part.month! - 1, part.day!, part.hour!, part.minute!, part.second!) / 1000 - quarter * QUARTER;
    zoned.set(quarter, offset);
  }
  return offset;
}

/**
 * The bars in `[lo, hi]` that open a new `step` of `zone`'s clock (a new hour, a new quarter hour):
 * intraday axis, whose step is set by the bar's width alone, so a night or a weekend in view coarsens nothing and a pan
 * never re-picks it. The window's first bar opens one when the bar before it is in another step.
 */
function intervalBars(tOf: (i: number) => number, lo: number, hi: number, step: number, zone: string): number[] {
  const stepOf = (t: number) => Math.floor((t + offsetOf(zone, t)) / step);
  const opened: number[] = [];
  let before = lo > 0 ? stepOf(tOf(lo - 1)) : null;
  for (let i = lo; i <= hi; i++) {
    const t = tOf(i);
    const now = stepOf(t);
    if (before === null ? (t + offsetOf(zone, t)) % step === 0 : now !== before) opened.push(i);
    before = now;
  }
  return opened;
}

/**
 * Past half a day a tick, the instants (UTC seconds) an intraday axis labels: d3's time ticks at most one per 90 px over the bars' part of the window,
 * stepped on through its future at their spacing, so the future's closed nights never coarsen the bars' ticks. d3 ticks on `zone`'s wall clock, read
 * UTC, so its days are the display zone's and never the machine's.
 */
function intradayInstants(tOf: (i: number) => number, lo: number, hi: number, bars: number, plotW: number, zone: string): number[] {
  const at = (i: number) => new Date((tOf(i) + offsetOf(zone, tOf(i))) * 1000);
  // A wall-clock tick back to its instant, by the offset in force there; a time the clock skips (Santiago's midnight on
  // 6 Sep '26) the instant after the skip, so the day's tick lands on its day.
  const instant = (wall: Date) => {
    const w = wall.getTime() / 1000;
    const guess = w - offsetOf(zone, w);
    const held = w - offsetOf(zone, guess);
    if (held + offsetOf(zone, held) === w) return held;
    return guess + offsetOf(zone, guess) === w ? guess : Math.max(guess, held);
  };
  if (bars - lo < 1) return scaleUtc().domain([at(lo), at(hi)]).ticks(Math.max(2, Math.floor(plotW / 90))).map(instant);
  const ticks = scaleUtc().domain([at(lo), at(bars)]).ticks(Math.max(2, Math.floor((plotW * (bars - lo)) / (hi - lo) / 90)));
  const step = ticks.length > 1 ? ticks[1]!.getTime() - ticks[0]!.getTime() : 0;
  for (let t = (ticks.at(-1)?.getTime() ?? 0) + step; step > 0 && t <= at(hi).getTime(); t += step) ticks.push(new Date(t));
  return ticks.map(instant);
}

/** A gap this long or longer between two intraday bars ends a session. */
const SESSION_GAP = 1800;

/**
 * The `n` intraday bar instants after the last, after a pan (a 5m chart's future runs on
 * through its session's hours, then the next session's): the bars' last whole session is the template, from its first
 * bar to its last a bar apart, each next session starting a day on from the last's start, those ending on a weekend
 * skipped. A series with no session gap (a pair) runs on a bar apart. Holidays are not known here.
 */
export function slotsAfter(rows: Row[], n: number): number[] {
  const last = rows.length - 1;
  if (last < 1) return [];
  const step = Math.min(...rows.slice(-50).map((row, k, all) => (k ? row.t - all[k - 1]!.t : Infinity)));
  if (!Number.isFinite(step) || step <= 0) return [];
  const starts = [0];
  for (let i = 1; i <= last; i++) if (rows[i]!.t - rows[i - 1]!.t >= Math.max(SESSION_GAP, 2 * step)) starts.push(i);
  const out: number[] = [];
  if (starts.length < 2) {
    for (let k = 1; k <= n; k++) out.push(rows[last]!.t + k * step);
    return out;
  }
  // The last whole session: the one before the last start, unless the bars end where it would.
  const from = starts.at(-2)!;
  const span = rows[starts.at(-1)! - 1]!.t - rows[from]!.t;
  // A session ends on a New York weekday: an equity's day, a future's from Sunday evening to Friday's.
  const weekday = (start: number) => !["Sat", "Sun"].includes(format(NEW_YORK, "weekday").format((start + span) * 1000));
  let start = rows[starts.at(-1)!]!.t;
  let t = rows[last]!.t;
  while (out.length < n) {
    t += step;
    if (t > start + span) {
      do start += 86_400;
      while (!weekday(start));
      t = start;
    }
    out.push(t);
  }
  return out;
}

/** Intraday: a new day says its date in bold, every other tick is the time, to the second when `seconds` and it is off the whole minute. */
function labelOf(when: Date, previous: Date, zone: string, seconds: boolean): [string, boolean] {
  const changed = (shape: keyof typeof SHAPES) => format(zone, shape).format(when) !== format(zone, shape).format(previous);
  if (changed("day")) return [format(zone, "day").format(when), true];
  return [format(zone, seconds && when.getTime() % 60_000 !== 0 ? "clockSeconds" : "clock").format(when), false];
}

/** A daily bar's tier, the coarsest boundary it opens against the bar before it: a half-year's and every second month's
 *  are months that thin the month tier when it does not fit; a 1D bar's fourth is every fourth bar from its month's
 *  first, a week's a W bar's. */
const DAY = 0;
const FOURTH = 1;
const WEEK = 2;
const MONTH = 3;
const BIMONTH = 4;
const HALF = 5;
const YEAR = 6;
const WEEK_MS = 7 * 86_400_000;

/**
 * The least gap (CSS px) between two daily labels' centres, and that a tier's ticks must stand apart for it to be drawn
 *: days every fourth bar from 12.9-13.45 px a bar, months alone at 12.8 and under;
 * at 2.53 px a bar months 53 px apart stand and those 48 and 51 px apart drop; every second month at 1.35-1.84, a year
 * and July at 1.2. W and M are held to the same rule.
 */
const LABEL_GAP = 52;
/** Bars between a 1D tier's ticks: every bar, every fourth; the month tiers' gaps are their ticks' average. */
const EVERY: Partial<Record<number, number>> = { [DAY]: 1, [FOURTH]: 4, [WEEK]: 1 };

function rankOf(when: Date, before: Date, inMonth: number, sessions: boolean): number {
  if (when.getUTCFullYear() !== before.getUTCFullYear()) return YEAR;
  const month = when.getUTCMonth();
  if (month !== before.getUTCMonth()) return month === 6 ? HALF : month % 2 === 0 ? BIMONTH : MONTH;
  if (sessions) return inMonth % 4 === 0 ? FOURTH : DAY;
  return when.getUTCDay() <= before.getUTCDay() || when.getTime() - before.getTime() >= WEEK_MS ? WEEK : DAY;
}

/**
 * The daily axis: every year boundary, then half-years, every second month, months, and on 1D every fourth
 * bar or every bar (a W series its weeks), down to the finest tier whose ticks stand `LABEL_GAP` apart. A new year
 * reads `2026`, a new month `Aug`, both bold; a day or week its date's number. Coarser ticks claim their room first; a
 * finer one nearer than `LABEL_GAP` to them is dropped. The series' first bar opens its year.
 */
function dailyTicks(tOf: (i: number) => number, lo: number, hi: number, plotW: number, xOf: (i: number) => number, sessions: boolean): TimeTick[] {
  const marks: { i: number; rank: number; when: Date }[] = [];
  // Bars since the month's first, counted from the window's first bar's month.
  let inMonth = 0;
  for (let i = Math.max(0, lo - 23); i <= hi; i++) {
    const when = new Date(tOf(i) * 1000);
    const before = new Date(tOf(Math.max(0, i - 1)) * 1000);
    inMonth = i === 0 || when.getUTCMonth() !== before.getUTCMonth() ? 0 : inMonth + 1;
    if (i >= lo) marks.push({ i, rank: i === 0 ? YEAR : rankOf(when, before, inMonth, sessions), when });
  }
  const perBar = (xOf(hi) - xOf(lo)) / (hi - lo);
  let tier = YEAR;
  for (const rank of sessions ? [DAY, FOURTH, MONTH, BIMONTH, HALF] : [DAY, WEEK, MONTH, BIMONTH, HALF]) {
    const count = marks.filter((mark) => mark.rank >= rank).length;
    if (count && (EVERY[rank] ?? (hi - lo) / count) * perBar >= LABEL_GAP) {
      tier = rank;
      break;
    }
  }
  const placed: TimeTick[] = [];
  for (const { i, rank, when } of marks.filter((mark) => mark.rank >= tier).sort((a, b) => b.rank - a.rank || a.i - b.i)) {
    const shape = rank === YEAR ? "year" : rank >= MONTH ? "monthName" : "date";
    const label = format(DAY_ZONE, shape).format(when);
    const half = widthOf(label) / 2;
    const x = xOf(i);
    if (x - half < 0 || x + half > plotW) continue;
    if (placed.some((one) => Math.abs(one.x - x) < LABEL_GAP)) continue;
    placed.push({ i, x, label, bold: rank >= MONTH });
  }
  return placed.sort((a, b) => a.i - b.i);
}

/**
 * Bar `i`'s session date, past the last bar the one it would take, as `events.tsx`'s `barOf` counts: D by the
 * calendar's sessions `ahead`, past them by
 * weekdays, or by calendar days for a series with weekend bars; W by
 * weeks, M by months, Y by years; a multiple by its count of them.
 */
function tAt(rows: Row[], i: number, timeframe: string, ahead: number[]): number {
  const last = rows.length - 1;
  if (i <= last) return rows[i]!.t;
  const { n, unit } = longer(timeframe)!;
  const on = (i - last) * n;
  if (unit === "D" && on <= ahead.length) return ahead[on - 1]!;
  const t = unit === "D" && ahead.length ? ahead.at(-1)! : rows[last]!.t;
  const steps = on - (unit === "D" ? ahead.length : 0);
  if (unit === "W") return t + steps * (WEEK_MS / 1000);
  const when = new Date(t * 1000);
  if (unit !== "D") return Date.UTC(when.getUTCFullYear(), when.getUTCMonth() + steps * (unit === "Y" ? 12 : 1), 1) / 1000;
  // A series with weekend bars (crypto) runs on by calendar days.
  if (rows.slice(-7).some((row) => [0, 6].includes(new Date(row.t * 1000).getUTCDay()))) return t + steps * 86_400;
  // Monday 0 .. Friday 4.
  const from = (when.getUTCDay() + 6) % 7;
  const to = from + steps;
  return t + (Math.floor(to / 5) * 7 + (to % 5) - from) * 86_400;
}

/** One bar's instant as the crosshair's chip reads it: `Mon 03 Aug '26` daily, then three spaces and
 *  `10:30` intraday in `zone`; `weekday` off, its Day of week on labels unticked, drops the `Mon`. */
export function stampOf(t: number, daily: boolean, zone = NEW_YORK, weekday = true): string {
  const when = new Date(t * 1000);
  const z = daily ? DAY_ZONE : zone;
  const part = Object.fromEntries(format(z, "stamp").formatToParts(when).map(({ type, value }) => [type, value]));
  const date = `${weekday ? `${part.weekday} ` : ""}${part.day} ${part.month} '${part.year}`;
  return daily ? date : `${date}   ${format(zone, "clock").format(when)}`;
}

function firstAtOrAfter(tOf: (i: number) => number, t: number, lo: number, hi: number): number | null {
  if (tOf(hi) < t) return null;
  let low = lo;
  let high = hi;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (tOf(mid) >= t) high = mid;
    else low = mid + 1;
  }
  return low;
}

/**
 * A price axis over `y`'s own pixel range: every multiple of {@link priceStep} (on the instrument's `tick` when known) off the two edges it would hang off,
 * whatever tag stands over one: the grid and the labels' decimals count on them all ({@link clearOfTags} takes the covered ones off the drawn labels).
 */
export function priceTicks(y: ScaleLinear<number, number>, tick: number | null = null): number[] {
  const [a, b] = y.domain() as [number, number];
  const [lo, hi] = [Math.min(a, b), Math.max(a, b)];
  const step = stepOf(y, tick);
  const ticks: number[] = [];
  for (let k = Math.ceil(lo / step); k * step <= hi; k++) ticks.push(round(k * step));
  return clear(y, ticks);
}

/** A treasury's axis at {@link priceTicks}' density, on a step of whole 32nds or points so its labels step evenly. */
export function thirtySecondsTicks(y: ScaleLinear<number, number>, tick: number): number[] {
  const [a, b] = y.domain() as [number, number];
  const [lo, hi] = [Math.min(a, b), Math.max(a, b)];
  const step = thirtySecondsStep(stepOf(y), tick);
  const ticks: number[] = [];
  for (let k = Math.ceil(lo / step); k * step <= hi; k++) ticks.push(k * step);
  return clear(y, ticks);
}

/** The step of 1/64, 1/32, 2/32, 4/32, 8/32, 16/32, then 1, 2, 5, 10, 20, 50… points nearest `want`, never under the tick. */
export function thirtySecondsStep(want: number, tick: number): number {
  const steps = [1 / 64, 1 / 32, 2 / 32, 4 / 32, 8 / 32, 16 / 32].filter((step) => step >= tick);
  for (let power = 1; (steps.at(-1) ?? 0) < want * 10; power *= 10) steps.push(power, 2 * power, 5 * power);
  return steps.reduce((best, step) => (Math.abs(Math.log(step / want)) < Math.abs(Math.log(best / want)) ? step : best));
}

/** How near the axis's top or bottom edge a label may stand, in px. */
export const EDGE = 5;

/** `ticks` off the axis's two edges. */
function clear(y: ScaleLinear<number, number>, ticks: number[]): number[] {
  // An inverted axis's range runs top to bottom.
  const [a, b] = y.range() as [number, number];
  const [top, bottom] = [Math.min(a, b), Math.max(a, b)];
  return ticks.filter((price) => y(price) >= top + EDGE && y(price) <= bottom - EDGE);
}

/** The plot's and the price axis's columns across a pane `w` px wide: the axis at x 0 on the left, else after the plot. */
export function columns(side: "right" | "left", w: number, axisW: number) {
  const plotW = Math.max(1, w - axisW);
  return side === "left"
    ? { plot: { x: axisW, w: plotW }, axis: { x: 0, w: axisW } }
    : { plot: { x: 0, w: plotW }, axis: { x: plotW, w: axisW } };
}

/** A last tag's height, High's and Low's, the stack's step (the session's 16 px tags clear it), and how far the last tag reaches under its price with its countdown's second line (chart.css `.lasttag`, `.cd`). */
const TAG_H = 17;
const COUNTDOWN_TAIL = 22;
/** A tick label's ink height, near enough: a tag over any of it hides the label, as half a label reads as a smudge. */
const LABEL_INK = 12;

/** The rows `[a, b]` a tag covers on an axis: its height about `at`, with a countdown's second line under it when `counting`. */
export const tagSpan = (at: number, counting = false) => ({ a: at - TAG_H / 2, b: at + (counting ? COUNTDOWN_TAIL : TAG_H / 2) });

/** `ticks` whose label stands clear of every tag in `tags`, by `y`'s own pixels. */
export function clearOfTags(ticks: number[], y: (price: number) => number, tags: { a: number; b: number }[]): number[] {
  return ticks.filter((price) => tags.every(({ a, b }) => y(price) + LABEL_INK / 2 <= a || y(price) - LABEL_INK / 2 >= b));
}

/**
 * The No overlapping labels: the last tag (with its countdown) stays at its price; each tag in turn, where it
 * would overlap one already placed, moves just past it to its own side of that tag's price (`tie` on a tie: High above,
 * the rest below), and on the same way past any further, so High, last and Post stack in that order; each is held inside `[top, bottom]`, stacking the other way at an edge.
 */
export function stackTags(tags: { at: number; tie: -1 | 1 }[], lastY: number | null, counting: boolean, top: number, bottom: number): number[] {
  const half = TAG_H / 2;
  const placed: { a: number; b: number; at: number }[] = lastY === null ? [] : [{ a: lastY - half, b: lastY + (counting ? COUNTDOWN_TAIL : half), at: lastY }];
  return tags.map(({ at, tie }) => {
    const held = (v: number) => Math.min(Math.max(v, top + half), bottom - half);
    let y = held(at);
    let way = 0;
    for (let n = 0; n <= 2 * placed.length; n++) {
      const hit = placed.find(({ a, b }) => y + half > a && y - half < b);
      if (!hit) break;
      way ||= Math.sign(at - hit.at) || tie;
      y = way < 0 ? hit.a - half : hit.b + half;
      // Past the pane's edge: held inside it and stacked the other way, so the clamp cannot land it back on a tag.
      if (y !== held(y)) [y, way] = [held(y), -way];
    }
    placed.push({ a: y - half, b: y + half, at: y });
    return y;
  });
}

/**
 * The last visible bar's close for its outlined tag while the last bar is scrolled off the right (`edge` its index, else
 * `null`): none where it prints as `last`, the last price, whose filled tag already stands there.
 */
export function edgeClose(rows: Row[], edge: number | null, last: number, text: (price: number) => string): number | null {
  if (edge === null) return null;
  const close = rows[edge]!.c;
  return text(close) === text(last) ? null : close;
}

export type Extreme = { i: number; price: number };

/** The highest high and lowest low of the bars whose centre is in `[i0, i1]`; null when none is. */
export function hiLo(candles: Row[], i0: number, i1: number): { high: Extreme; low: Extreme } | null {
  const lo = Math.max(0, Math.ceil(i0));
  const hi = Math.min(candles.length - 1, Math.floor(i1));
  if (hi < lo) return null;
  let [high, low] = [lo, lo];
  for (let i = lo + 1; i <= hi; i++) {
    if (candles[i]!.h > candles[high]!.h) high = i;
    if (candles[i]!.l < candles[low]!.l) low = i;
  }
  return { high: { i: high, price: candles[high]!.h }, low: { i: low, price: candles[low]!.l } };
}

/** The tick step's own precision, never under the `digits` a price reads in. */
export function priceFormat(y: ScaleLinear<number, number>, ticks: number[], digits: number): (price: number) => string {
  const step = ticks.length > 1 ? Math.abs(ticks[1]! - ticks[0]!) : 0;
  const places = Math.max(digits, decimals(step));
  return y.tickFormat(Math.max(ticks.length, 2), `,.${places}f`);
}

/** The labels drawn bold: every 2 steps of a `step` of 2.5 or 5 times a power of ten, every 5 of any other, counted from zero. */
export function boldTicks(values: number[], step: number): Set<number> {
  if (!(step > 0)) return new Set();
  const m = round(step / 10 ** Math.floor(Math.log10(step) + 1e-9));
  const every = step * (m === 2.5 || m === 5 ? 2 : 5);
  return new Set(values.filter((v) => Math.abs(v / every - Math.round(v / every)) < 1e-6));
}

/** {@link priceStep} over `y`'s own domain and pixel range. */
export function stepOf(y: ScaleLinear<number, number>, tick: number | null = null): number {
  const [a, b] = y.domain() as [number, number];
  const [top, bottom] = y.range() as [number, number];
  return priceStep(Math.min(a, b), Math.max(a, b), Math.abs(bottom - top), tick);
}

export function decimals(step: number): number {
  if (!Number.isFinite(step) || step <= 0) return 2;
  const text = step.toExponential();
  const exponent = Number(text.slice(text.indexOf("e") + 1));
  return Math.max(0, -exponent);
}

/** The price axis's width before its labels are measured. */
export const AXIS_START = 60;
/** A label's room beside its ink, in px. */
const LABEL_ROOM = 18.75;

/** The price axis's width: the widest label's ink and its room, rounded up to even. */
export function axisWidth(labels: string[], measure: (text: string) => number): number {
  const widest = labels.reduce((most, label) => Math.max(most, measure(label)), 0);
  const w = Math.ceil(widest + LABEL_ROOM);
  return w + (w % 2);
}

/**
 * The width the price axis takes when its labels measure `next` against the `prev` it has: mid-gesture (`moving`) it only
 * grows, so a tag whose digits come and go as a pan moves never resizes the plot under the pointer; at rest it takes
 * what it measures: its price axis lays out again only on a wider one, and a 5m QQQ axis held 66 px
 * through a slow pan.
 * Nor does it narrow at rest after it grew, until the camera moves again (`AxisHold.moved`): the plot is the pane less
 * the axis, so the narrower axis brings back the bar whose label widened it, and the two widths would flip every render
 * (React #185, walk e8). The hold is a flag, not the camera's numbers: `TimeScale.size` recomputes its edges off each
 * width, so they differ in their last digits between the two.
 */
export const heldAxisWidth = (prev: number, next: number, moving: boolean, grew = false) =>
  (moving || grew) && next < prev ? prev : next;

/** `heldAxisWidth` with its own grew flag: `width` takes each measure, `moved` a real camera move or a new series. */
export class AxisHold {
  private grew = false;
  width(prev: number, next: number, moving: boolean): number {
    const w = heldAxisWidth(prev, next, moving, this.grew);
    if (w > prev) this.grew = true;
    return w;
  }
  moved(): void {
    this.grew = false;
  }
}

let ink: CanvasRenderingContext2D | null = null;
const widths = new Map<string, number>();
/** Each measured element's font by its class: read once, as `getComputedStyle` after a render forces a style recalc. */
const fonts = new WeakMap<Element, [string, string]>();

/**
 * Whether a tag's fill takes the dark words: black reads higher than white on it, which is a relative luminance
 * (WCAG) over 0.179, where 1.05 / (L + 0.05) = (L + 0.05) / 0.05. A colour that is not `#rrggbb` reads white.
 */
export function lightFill(color: string): boolean {
  const hex = /^#([0-9a-f]{6})/i.exec(color)?.[1];
  if (!hex) return false;
  const [r, g, b] = [0, 2, 4].map((k) => {
    const c = parseInt(hex.slice(k, k + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b! > 0.179;
}

/** A label's ink width in `like`'s font as a canvas measures it, without the page's tabular figures. */
export function textWidth(like: Element, text: string): number {
  let [cls, font] = fonts.get(like) ?? [];
  if (cls !== like.className || font === undefined) {
    const style = getComputedStyle(like);
    // The computed `font` shorthand is empty while a font feature is set.
    font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    fonts.set(like, [like.className, font]);
  }
  const key = `${font}|${text}`;
  let width = widths.get(key);
  if (width === undefined) {
    ink ??= document.createElement("canvas").getContext("2d")!;
    ink.font = font;
    width = ink.measureText(text).width;
    // A width measured in a fallback while the font loads is not kept: the pane measures again once it has loaded.
    if (document.fonts.check(font)) widths.set(key, width);
  }
  return width;
}
