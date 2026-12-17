// The auto timeframe's pick, pure: the ladder's rung a zoom moves the pane to once the bar's width leaves the band.
// Layout arithmetic over bar times, no trading meaning, so it is the window's.
import { keyLabel, mac } from "@taji/kit/shell/keymap";
import { indexOf, nearestIndexOf, timeAt } from "./frame";
import type { Row } from "@taji/plugin";

const UNIT_S: Record<string, number> = { s: 1, m: 60, h: 3600, D: 86_400, W: 604_800, M: 2_629_746, Y: 31_556_952 };
/** 1970-01-05, a Monday: the weeks start on one. */
const MONDAY_S = 345_600;

const parts = (tf: string): [number, string] | null => {
  const [, count = "", unit = ""] = /^(\d*)([smhDWMY])$/.exec(tf) ?? [];
  return unit ? [Number(count || 1), unit] : null;
};

/** A timeframe's nominal seconds, null for no interval word. */
const secondsOf = (tf: string): number | null => {
  const at = parts(tf);
  return at ? at[0] * UNIT_S[at[1]]! : null;
};

/** The `tf` bar a time falls in, by UTC calendar for weeks, months and years. */
function bucketOf(tf: string, t: number): number {
  const [n, unit] = parts(tf)!;
  if (unit === "M" || unit === "Y") {
    const day = new Date(t * 1000);
    return Math.floor((day.getUTCFullYear() * 12 + day.getUTCMonth()) / (unit === "Y" ? 12 * n : n));
  }
  return Math.floor((unit === "W" ? t - MONDAY_S : t) / (n * UNIT_S[unit]!));
}

/**
 * The finer rung's bars per bar of the coarser over `rows[i0..i1]`, the rows on `from`, the neighbour `to`. Going
 * coarser it counts the rows into `to`'s bars, so a market's closed hours count for nothing (an equity day is 2 4h
 * bars, not 6); going finer there are no finer rows to count, and it is the rungs' nominal seconds.
 */
export function rungRatio(rows: Row[], i0: number, i1: number, from: string, to: string): number {
  const [a, b] = [secondsOf(from), secondsOf(to)];
  if (a === null || b === null) return 1;
  const nominal = Math.max(a, b) / Math.min(a, b);
  if (b < a) return nominal;
  const buckets = rows.slice(Math.max(Math.ceil(i0), 0), Math.min(Math.floor(i1), rows.length - 1) + 1).map((row) => bucketOf(to, row.t));
  // The span's first and last coarser bars can be cut by its edges: only whole ones count.
  const whole = buckets.filter((one) => one !== buckets[0] && one !== buckets.at(-1));
  const n = new Set(whole).size;
  return n > 0 ? whole.length / n : nominal;
}

/**
 * The rung a bar `spacing` px wide moves `timeframe` to on `ladder` (finest first): below `min` the nearest coarser,
 * above `max` the nearest finer, whose bar's width (the width times `ratio(to)`, `timeframe`'s bars per `to`'s, going
 * coarser; over it going finer) lands inside the band, walking past any that land short and any `refused`; null inside
 * the band, off the ladder, or where none lands inside it.
 */
export function autoStep(spacing: number, timeframe: string, ladder: string[], min: number, max: number, ratio: (to: string) => number, refused: ReadonlySet<string> = new Set()): string | null {
  const up = spacing < min;
  if (!up && !(spacing > max)) return null;
  const at = ladder.indexOf(timeframe);
  if (at < 0) return null;
  for (let k = at + (up ? 1 : -1); k >= 0 && k < ladder.length; k += up ? 1 : -1) {
    const to = ladder[k]!;
    if (refused.has(to)) continue;
    const landing = up ? spacing * ratio(to) : spacing / ratio(to);
    if (landing >= min && landing <= max) return to;
    // Past the band: every rung on lands further past it.
    if (up ? landing > max : landing < min) return null;
  }
  return null;
}

/** A band edge's detent: the band's last 15% toward it, in log spacing. */
const DETENT_ZONE = 0.15;
/** The share of a wheel step's zoom the detent holds back at its edge, so pushing on still crosses. */
export const DETENT_HOLD = 0.75;

/**
 * How deep a bar `spacing` px wide sits in the detent of the band `[min, max]`'s nearer edge: 0 outside it and past
 * the edge (the zoom runs free there, and the switch waits for rest), up to 1 at the edge. A wheel step toward the
 * edge is damped by it, its factor `factor ** (1 - DETENT_HOLD * depth)`; the gate's thumb stretches with it.
 */
export function detent(spacing: number, min: number, max: number): number {
  if (!(spacing >= min && spacing <= max)) return 0;
  const into = Math.min(Math.log(spacing / min), Math.log(max / spacing));
  return Math.max(0, 1 - into / (DETENT_ZONE * Math.log(max / min)));
}

/**
 * A wheel step's zoom `factor` on a bar `spacing` px wide, held so a burst that began outside the detents (`free`
 * false) lands on a band edge of `[min, max]` and never crosses it: the switch is one burst's reach, the next burst's
 * crossing. `autoStep` is strict, so the edge itself switches nothing. A burst that began in a detent or past it is free.
 */
export function holdAtEdge(spacing: number, factor: number, min: number, max: number, free: boolean): number {
  if (free) return factor;
  let held = Math.min(Math.max(spacing * factor, min), max) / spacing;
  // The division can round the product a hair past the edge.
  while (spacing * held < min) held *= 1 + Number.EPSILON;
  while (spacing * held > max) held *= 1 - Number.EPSILON;
  return held;
}

/** How far past a band edge a wheel or pinch burst must push to switch: the floor times it, the ceiling over it. */
export const PUSH = 0.7;

/** Whether a bar `spacing` px wide has been pushed past the band `[min, max]`'s edge far enough for a burst to switch. */
export const pushed = (spacing: number, min: number, max: number) => spacing < min * PUSH || spacing > max / PUSH;

/**
 * Where a burst that rests at `spacing` leaves the bar: a push that stopped short of `PUSH` springs back to its edge,
 * switching nothing; a bar inside the band, or pushed through, stays.
 */
export function restAt(spacing: number, min: number, max: number): number {
  if (pushed(spacing, min, max)) return spacing;
  return spacing < min ? min : spacing > max ? max : spacing;
}

/** Whether a burst that began at `began` px holds its timeframe: it began strictly outside the band, where a ⌥ zoom can leave the bar. */
export const holdsTimeframe = (began: number, min: number, max: number) => began < min || began > max;

/**
 * A wheel burst's end, which `began` at a bar width and rests at `spacing`: where it leaves the bar and whether its
 * switch fires. A burst that `holdsTimeframe` is not sprung back; one that began at the edge pushes as `restAt`.
 */
export function commitBurst(began: number, spacing: number, min: number, max: number): { rest: number; switches: boolean } {
  if (holdsTimeframe(began, min, max)) return { rest: spacing, switches: false };
  return { rest: restAt(spacing, min, max), switches: true };
}

/** The line under the gate: the bypass and the toggle, their keys as this platform prints them. */
export const gateHint = (onMac = mac()) =>
  `${keyLabel("scrollZoom", onMac)} to zoom without switching · ${keyLabel("autoTimeframe", onMac)} or open chart settings to turn off auto timeframe`;

/** A wheel burst is over, and its switch fires, once no wheel event has come for this long. */
export const AUTO_REST_MS = 120;

/**
 * A wheel burst's switch, committed once no step has come for `ms`: `commit(spacing, at)`, the bar's width the burst's
 * steps make and the last step's plot x. Past the scale's clamp the steps go on multiplying, so a flick lands on the
 * rung its zoom reached, in one switch.
 */
export function burst(ms: number, commit: (spacing: number, at: number) => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let spacing: number | null = null;
  return {
    /** A zoom step by `factor` that took the bar from `before` px to `after` about plot x `at`. */
    step(before: number, factor: number, after: number, at: number) {
      spacing = Math.abs(after - before * factor) > 1e-9 * after ? (spacing ?? before) * factor : after;
      clearTimeout(timer);
      timer = setTimeout(() => {
        const width = spacing!;
        spacing = null;
        commit(width, at);
      }, ms);
    },
    cancel() {
      clearTimeout(timer);
      spacing = null;
    },
    /** The bar's width the burst in hand has made, null between bursts. */
    get spacing() {
      return spacing;
    },
  };
}

/** The rungs the pane holds warm on `ladder`: the next two the way the zoom last went (`coarser`), and D, W and M, which are cheap. None off it. */
export function warmRungs(timeframe: string, ladder: string[], coarser: boolean): string[] {
  const at = ladder.indexOf(timeframe);
  if (at < 0) return [];
  const ahead = coarser ? ladder.slice(at + 1, at + 3) : ladder.slice(Math.max(at - 2, 0), at);
  return ladder.filter((rung) => ahead.includes(rung) || (rung !== timeframe && ["D", "W", "M"].includes(rung)));
}

/** A switch's anchor: plot x `x` the zoom keeps, its index `i` on the old rows, the old bar's width `spacing`. */
export type Anchor = { x: number; i: number; spacing: number };

/**
 * The window `[i0, i1]` on the new rung's `rows`, across a plot `w` wide, that a switch from `was` lands on: the bar
 * `factor` times as wide, the anchor kept at its x, on its time, or past `was`'s last bar the same px past `rows`' last
 * (an extrapolated time there is each rung's own step, and lands elsewhere). At the same width (a session switch) a
 * time in a gap the new rows lack lands on the nearer bar.
 */
export function landing(was: Row[], rows: Row[], { x, i, spacing }: Anchor, factor: number, w: number): [number, number] {
  const next = spacing * factor;
  const past = i - (was.length - 1);
  const j = past > 0 ? rows.length - 1 + (past * spacing) / next : (factor === 1 ? nearestIndexOf : indexOf)(rows, timeAt(was, i));
  return [j - x / next, j + (w - x) / next];
}

/** A switch landing on `rows`: the window `landing` gives, a session switch's anchored by the switch's anchor (the newest bar, or by time when scrolled back) so the clamp never moves its right edge. */
export function landOn(time: { w: number; frame(i0: number, i1: number, anchored?: boolean): void }, { was, anchor, factor, auto }: Switch, rows: Row[]): void {
  time.frame(...landing(was, rows, anchor, factor, time.w), !auto);
}

/**
 * Whether `rows`, the new rung `to`'s, hold the window a switch from `was` lands on (`landing`'s, across `w`): its
 * first bar's bucket and its last's, or `was`'s last's where the window runs past it. A load's frames come oldest
 * first, so its first reaches back but not yet to the end.
 */
export function holdsLanding(rows: Row[], was: Row[], { x, i, spacing }: Anchor, w: number, to: string): boolean {
  if (rows.length < 2 || was.length < 2) return false;
  const first = Math.max(timeAt(was, i - x / spacing), was[0]!.t);
  const last = Math.min(timeAt(was, i + (w - x) / spacing), was.at(-1)!.t);
  return bucketOf(to, rows[0]!.t) <= bucketOf(to, first) && bucketOf(to, rows.at(-1)!.t) >= bucketOf(to, last);
}

/**
 * A switch in flight: the series it left (`seriesOf`) and that one's rows, which the pane draws until the new rows
 * cover the window it lands on (`holdsOld`); the anchor on the rows drawn (`was`) and the bar's width `factor`, which
 * frame the new rows (`landing`) across `w`. `auto` is the auto timeframe's, which turning auto off ends.
 */
export type Switch = { from: string; to: string; rows: Row[]; was: Row[]; anchor: Anchor; w: number; factor: number; auto: boolean };

/** A pane's series, which a switch goes between: its symbol, its interval and its session. */
export const seriesOf = (symbol: string, timeframe: string, session: string) => `${symbol}|${timeframe}|${session}`;

/** Whether a switch still stands for a pane on `identity`: a symbol changed, or auto turned off on an auto one, ends it. */
export const lives = ({ from, to, auto: of }: Pick<Switch, "from" | "to" | "auto">, identity: string, auto: boolean) => (auto || !of) && (identity === from || identity === to);

/**
 * The switch a change of session alone makes: the rows drawn held until the new session's cover the
 * window, which lands at the bar's width it had and on the time at its right edge. Null for any other change.
 */
export function sessionSwitch(from: string, to: string, rows: Row[], was: Row[], time: { w: number; spacing: number; index(px: number): number }): Switch | null {
  const series = (id: string) => id.slice(0, id.lastIndexOf("|"));
  if (from === to || series(from) !== series(to) || was.length < 2) return null;
  return { from, to, rows, was, anchor: { x: time.w, i: time.index(time.w), spacing: time.spacing }, w: time.w, factor: 1, auto: false };
}

/** Whether the pane draws `inFlight`'s old rows on `identity`: until the new `rows` are `whole` or cover its landing. Its live frames wait with them. */
export const holdsOld = (inFlight: Switch | null, identity: string, rows: Row[], whole: boolean, timeframe: string): inFlight is Switch =>
  inFlight !== null && inFlight.to === identity && !whole && !holdsLanding(rows, inFlight.was, inFlight.anchor, inFlight.w, timeframe);
