// The price axis's four modes over one plot that is linear in its own space:
// Linear, Percent and Indexed in price, Log in ln(price). The renderer draws in
// that space and the DOM places through `priceScale`, so a mark sits on its
// tag's price in every mode. An inverted axis mirrors `priceScale`'s pixels and
// negates the renderer's space, so its camera stays upright. Pure: no DOM, no three.
import { scaleLinear, type ScaleLinear } from "d3-scale";
import { boldTicks, decimals, EDGE, priceFormat, priceTicks, stepOf } from "./axes";
import { grouped } from "@taji/kit/chart/instrument";
import { levelPrice, type DrawnObject } from "./objects";
import type { Candle, Marks, Series, View } from "./draw";
import type { Mode } from "@taji/kit/chart/view";

/** Percent and Indexed read every price against the first visible bar's close. */
export const rebasing = (mode: Mode) => mode === "percent" || mode === "indexed";

/** A non-positive price has no logarithm: it floors here. */
const FLOOR = 1e-9;
const MINUS = "−";

export const toSpace = (mode: Mode, price: number) => (mode === "log" ? Math.log(Math.max(price, FLOOR)) : price);
export const fromSpace = (mode: Mode, v: number) => (mode === "log" ? Math.exp(v) : v);

/** Price to pixel and back, through the mode's space; `lin` is the plain scale over that space. */
export type PriceScale = ((price: number) => number) & {
  invert(px: number): number;
  lin: ScaleLinear<number, number>;
  mode: Mode;
};

/** The scale over `[v0, v1]` (space units) on an axis `h` px tall, its top `top` px down the plot; `flip` puts `v0` at the top. */
export function priceScale(mode: Mode, [v0, v1]: [number, number], h: number, top = 0, flip = false): PriceScale {
  const lin = scaleLinear().domain([v0, v1]).range(flip ? [top, top + h] : [top + h, top]);
  const y = ((price: number) => lin(toSpace(mode, price))) as PriceScale;
  y.invert = (px) => fromSpace(mode, lin.invert(px));
  y.lin = lin;
  y.mode = mode;
  return y;
}

/** The scale margins, shares of the axis's height. */
export const MARGIN_TOP = 0.1;
const MARGIN_BOTTOM = 0.08;

/** The least share of the axis the bars keep in an auto fit. */
const BARS_MIN = 0.4;

/** A flat window's span, as a share of its price: ticks a cent apart on 100, not at the 8th decimal. */
const FLAT = 1e-3;

/** The auto-fit window in space: the shown bars' low to high, with `top` of the axis over them (10% unless the pane
 *  reserves more for its legend) and 8% under, plus `foot`, the share a foot layer's strip holds at the axis's foot, so its
 *  marks never cover a bar; the bars keep {@link BARS_MIN} of the axis, the legend's reserve yielding first (`top` 0.5 over
 *  a 0.4 foot gives 0.12); on an inverted axis the margins keep to the screen, `top` over the low at its top (35 and 29 px
 *  of 350 either way). */
export function fitted(mode: Mode, low: number, high: number, flip = false, { top: asked = MARGIN_TOP, foot = 0 } = {}): [number, number] {
  const [a, b] = [toSpace(mode, low), toSpace(mode, high)];
  const span = b > a ? b - a : mode === "log" ? FLAT : Math.abs(a) * FLAT;
  const under = MARGIN_BOTTOM + foot;
  const top = Math.min(asked, Math.max(MARGIN_TOP, 1 - BARS_MIN - under));
  const whole = Math.max(span / (1 - top - under), 1e-6);
  return flip ? [a - whole * top, b + whole * under] : [a - whole * under, b + whole * top];
}

/**
 * An indicator pane's auto-fit in space: its series' `low` to `high` with its dashed `levels` (RSI's 30 and 70), under
 * the price axis's margins (AAPL: RSI 32.1–79.8 drew 30 at 9% over the pane's foot, its top 10% under
 * its head); columns stand on zero, as the volume pane.
 */
export function stripFitted(low: number, high: number, levels: number[], log: boolean, columns: boolean): [number, number] {
  let [lo, hi] = [low, high];
  for (const level of levels) if (!log || level > 0) [lo, hi] = [Math.min(lo, level), Math.max(hi, level)];
  if (columns && !log) [lo, hi] = [Math.min(lo, 0), Math.max(hi, 0)];
  const [p0, p1] = fitted(log ? "log" : "linear", lo, hi);
  return [!log && columns && lo === 0 ? 0 : p0, p1];
}

/**
 * The axis drag from `from` to `to` px down an `h` px axis: the window about its centre scales by the
 * pointer's start height over the foot against its height now, each plus a fifth of the axis, so down widens and up
 * narrows, to a tenth at most; the pointer held inside the axis, a 1 px axis left as it is (80 px from
 * y 300 left labels 0.76 as far apart).
 */
export function dragScale([v0, v1]: [number, number], from: number, to: number, h: number): [number, number] {
  const fifth = 0.2 * (h - 1);
  const held = (y: number) => h - Math.min(Math.max(y, 0), h) + fifth;
  const k = Math.max(held(from) / held(to), 0.1);
  if (!(h > 1) || !Number.isFinite(k) || !(k > 0)) return [v0, v1];
  const [centre, half] = [(v0 + v1) / 2, ((v1 - v0) / 2) * k];
  return [centre - half, centre + half];
}

/**
 * A body drag's price pan with auto off: the window `[lo, hi]` (prices) shifted in the mode's space by `dy` px of an
 * `h` px axis. The grabbed value stays under the pointer: `priceScale` draws `v1 − v0` over `h` px, so `dy` px down is
 * `dy · (v1 − v0) / h` up the window; inverted, down the window.
 */
export function panned(mode: Mode, [lo, hi]: [number, number], dy: number, h: number, flip = false): [number, number] {
  if (!(h > 1) || dy === 0) return [lo, hi];
  const [v0, v1] = [toSpace(mode, lo), toSpace(mode, hi)];
  const d = ((flip ? -dy : dy) * (v1 - v0)) / h;
  return [fromSpace(mode, v0 + d), fromSpace(mode, v1 + d)];
}

const pct = (price: number, base: number) => (price / base - 1) * 100;
const idx = (price: number, base: number) => (price / base) * 100;

/** Prices to the rebased value Percent or Indexed reads, and back. */
const rebased = (mode: Mode, base: number) =>
  mode === "percent"
    ? { to: (price: number) => pct(price, base), from: (q: number) => base * (1 + q / 100) }
    : { to: (price: number) => idx(price, base), from: (q: number) => (base * q) / 100 };

/** The least gap between two price labels, in px. */
const LOG_GAP = 30;
/** A log step's mantissas: consecutive ones at most 2 apart, so the least that clears {@link LOG_GAP} spans under twice it. */
const LOG_STEPS = [1, 2, 2.5, 5];

/** The least of {@link LOG_STEPS} times a power of ten that is at least `least`. */
function logStep(least: number): number {
  const power = 10 ** Math.floor(Math.log10(least));
  const m = LOG_STEPS.find((one) => one * power >= least * (1 - 1e-9)) ?? 10;
  return Number((m * power).toPrecision(12));
}

/** The step of {@link LOG_STEPS} under `step`. */
function finer(step: number): number {
  const power = 10 ** Math.floor(Math.log10(step) + 1e-9);
  const m = LOG_STEPS.findLast((one) => one * power < step * (1 - 1e-9));
  return Number((m === undefined ? 5 * (power / 10) : m * power).toPrecision(12));
}

/** The roundest price in `[lo, hi]`: the highest multiple of the largest of {@link LOG_STEPS} times a power of ten with one there. */
function roundest(lo: number, hi: number): number | null {
  if (!(hi >= lo) || !(lo > 0)) return null;
  for (let power = 10 ** Math.ceil(Math.log10(hi)); power > (hi - lo) / 100; power /= 10)
    for (const m of LOG_STEPS.toReversed()) {
      const at = Number((Math.floor(hi / (m * power) + 1e-9) * m * power).toPrecision(12));
      if (at >= lo * (1 - 1e-9) && at > 0) return at;
    }
  return null;
}

/** The largest of 1, 2 and 5 times a power of ten at most `hi`: a log axis's ladder where even one step is too fine. */
function ladder(hi: number): number {
  const power = 10 ** Math.floor(Math.log10(hi));
  return ([5, 2, 1].find((m) => m * power <= hi * (1 + 1e-9)) ?? 1) * power;
}

/**
 * The axis ticks as prices: Linear's every {@link priceStep}, on the instrument's `tick` when known; Percent's and Indexed's the same step over the rebased
 * value. Log's walk down from the top: each step the least of {@link LOG_STEPS} spanning
 * {@link LOG_GAP} px at that price, each tick a multiple of its step, so the ticks between two step changes are evenly
 * spaced, every power of ten in range is one, and no two stand over twice the gap apart.
 * All keep clear of the edges.
 */
export function scaleTicks(y: PriceScale, base: number, tick: number | null = null): number[] {
  if (y.mode === "linear" || base <= 0) return priceTicks(y.lin, tick);
  const [a, b] = y.lin.range() as [number, number];
  if (y.mode !== "log") {
    const { to, from } = rebased(y.mode, base);
    const [d0, d1] = y.lin.domain() as [number, number];
    return priceTicks(scaleLinear().domain([to(d0), to(d1)]).range([a, b])).map(from);
  }
  const [top, bottom] = [Math.min(a, b), Math.max(a, b)];
  const [d0, d1] = y.lin.domain() as [number, number];
  /** Pixels per unit of ln(price): `p` moves `k / p` px a unit. */
  const k = (bottom - top) / Math.abs(d1 - d0);
  const [lo, hi] = [Math.exp(Math.min(d0, d1)), Math.exp(Math.max(d0, d1))];
  // Off its step's grid (a step just changed), the tick takes the coarsest finer step that lands within twice the gap.
  const step = (p: number) => {
    const [under, floor] = [p * Math.exp(-LOG_GAP / k), p * Math.exp((-2 * LOG_GAP) / k)];
    for (let step = logStep((LOG_GAP * p) / k), n = 0; n < 4; step = finer(step), n++) {
      const at = Number((Math.floor(under / step + 1e-9) * step).toPrecision(12));
      const decade = 10 ** Math.floor(Math.log10(under) + 1e-9);
      if (decade >= floor * (1 - 1e-9) && decade > at) return decade;
      if (at >= floor * (1 - 1e-9)) return at > 0 ? at : ladder(under);
    }
    return ladder(under);
  };
  // A tick that would leave the power of ten under it closer than the gap gives way to the roundest one that clears it,
  // so every power of ten in range is a tick.
  const next = (p: number) => {
    const at = step(p);
    const decade = 10 ** Math.floor(Math.log10(at) + 1e-9);
    if (Math.abs(decade - at) < at * 1e-9 || decade < at * Math.exp(-LOG_GAP / k)) return at;
    const clear = roundest(Math.max(p * Math.exp((-2 * LOG_GAP) / k), decade * Math.exp(LOG_GAP / k)), p * Math.exp(-LOG_GAP / k));
    return clear ?? at;
  };
  const ticks: number[] = [];
  for (let p = next(hi * Math.exp(LOG_GAP / k)); p >= lo && ticks.length < 200; p = next(p)) ticks.push(p);
  return ticks.filter((price) => {
    const at = y(price);
    return at >= top + EDGE && at <= bottom - EDGE;
  });
}

/** The ticks drawn bold: {@link boldTicks} on the axis's step (`step`, else the mode's own, Linear's on `tick`), over the values the labels read; none on Log. */
export function scaleBold(y: PriceScale, ticks: number[], base: number, step?: number, tick: number | null = null): Set<number> {
  if (y.mode === "log") return new Set();
  if (y.mode === "linear" || base <= 0) return boldTicks(ticks, step ?? stepOf(y.lin, tick));
  const { to } = rebased(y.mode, base);
  const [d0, d1] = y.lin.domain() as [number, number];
  const bold = boldTicks(ticks.map(to), step ?? stepOf(scaleLinear().domain([to(d0), to(d1)]).range(y.lin.range())));
  return new Set(ticks.filter((p) => bold.has(to(p))));
}

/**
 * What a tick (`signed` false) or a tag and the crosshair (`signed`) say: a price, Percent's `1.25%` or `+1.25%` of
 * `base`, or Indexed's `101.25`. Only the tags are signed.
 */
export function scaleFormat(y: PriceScale, ticks: number[], digits: number, base: number, signed = true): (price: number) => string {
  if (y.mode === "linear") return priceFormat(y.lin, ticks, digits);
  if (y.mode === "log" || base <= 0) return (price) => grouped(price, digits);
  const { to } = rebased(y.mode, base);
  const step = ticks.length > 1 ? Math.abs(to(ticks[1]!) - to(ticks[0]!)) : 0;
  const places = Math.max(2, decimals(step));
  if (y.mode === "indexed") return (price) => grouped(to(price), places);
  return (price) => {
    const q = to(price);
    const text = Math.abs(q).toFixed(places);
    const sign = Number(text) === 0 ? "" : q < 0 ? MINUS : signed ? "+" : "";
    return `${sign}${text}%`;
  };
}

/** Price into the renderer's space: the mode's, negated on an inverted axis. */
export const drawer = (mode: Mode, flip: boolean) => (flip ? (p: number) => -toSpace(mode, p) : (p: number) => toSpace(mode, p));

/** The window as the renderer draws it: negated on an inverted axis. */
export const drawnView = (v: View, flip: boolean): View => (flip ? { ...v, p0: -v.p1, p1: -v.p0 } : v);

/** A candle in the renderer's space; inverted, its high and low swap and it keeps its own direction's colour. */
export function spacedCandle(c: Candle, mode: Mode, flip = false): Candle {
  if (mode !== "log" && !flip) return c;
  const f = drawer(mode, flip);
  return flip ? { ...c, o: f(c.o), h: f(c.l), l: f(c.h), c: f(c.c), up: c.c >= c.o } : { ...c, o: f(c.o), h: f(c.h), l: f(c.l), c: f(c.c) };
}

/** Values over the price in the renderer's space. */
export const spacedValues = (values: (number | null)[], mode: Mode, flip = false) => {
  const f = drawer(mode, flip);
  return values.map((v) => (v === null ? null : f(v)));
};

const spacedWas = new WeakMap<object, [string, unknown]>();
/** `make()` for `src` under `key`, the same result again while both hold, so a tick's tail check finds the drawings it compared by reference. */
function remembered<T extends object, R>(src: T, key: string, make: () => R): R {
  const hit = spacedWas.get(src);
  if (hit?.[0] === key) return hit[1] as R;
  const out = make();
  spacedWas.set(src, [key, out]);
  return out;
}

/** A series' script drawings, each price through `f` (named `key`). */
const spacedDrawings = (s: Series, f: (v: number) => number, key: string): Partial<Series> => ({
  ...(s.lines ? { lines: s.lines.map((line) => ({ ...line, y1: f(line.y1), y2: f(line.y2) })) } : {}),
  ...(s.labels ? { labels: remembered(s.labels, key, () => s.labels!.map((label) => ({ ...label, y: f(label.y) }))) } : {}),
  ...(s.boxes ? { boxes: remembered(s.boxes, key, () => s.boxes!.map((box) => ({ ...box, top: f(box.top), bottom: f(box.bottom) }))) } : {}),
  ...(s.polylines ? { polylines: remembered(s.polylines, key, () => s.polylines!.map((line) => ({ ...line, points: line.points.map(([i, y]) => [i, f(y)] as [number, number]) }))) } : {}),
});

/** The series over the price, with their script drawings, in the renderer's space; volume and the subplot strips keep their own. */
export function spacedSeries(series: Series[], mode: Mode, flip = false): Series[] {
  if (mode !== "log" && !flip) return series;
  const f = drawer(mode, flip);
  return series.map((s) => (s.strip < 0 && !s.band ? { ...s, values: spacedValues(s.values, mode, flip), ...spacedDrawings(s, f, `${mode}${flip}`) } : s));
}

/** The indicator panes on their own log scale (`logs[strip]`, the pane's `L`) in the renderer's space, floored as the price's. */
export function loggedStrips(series: Series[], logs: readonly boolean[]): Series[] {
  if (!logs.some(Boolean)) return series;
  const ln = (v: number | null) => (v === null ? null : toSpace("log", v));
  return series.map((s) =>
    s.strip < 0 || !logs[s.strip]
      ? s
      : {
          ...s,
          values: s.values.map(ln),
          ...spacedDrawings(s, (v) => toSpace("log", v), "log"),
          levels: s.levels?.map((level) => ({ ...level, value: toSpace("log", level.value) })),
          fills: s.fills?.map((fill) => ({ ...fill, between: fill.between?.map((v) => toSpace("log", v)) as [number, number] | undefined, to: fill.to?.map(ln) })),
        },
  );
}

/** Every price-region mark in the renderer's space; volume and the subplot strips keep their own. */
export function spaced(marks: Marks, mode: Mode, flip = false): Marks {
  if (mode !== "log" && !flip) return marks;
  const f = drawer(mode, flip);
  return {
    ...marks,
    candles: marks.candles.map((c) => spacedCandle(c, mode, flip)),
    last: marks.last === null ? null : f(marks.last),
    series: spacedSeries(marks.series, mode, flip),
    strokes: marks.strokes && {
      up: marks.strokes.up.map(([i0, p0, i1, p1]) => [i0!, f(p0!), i1!, f(p1!)]),
      down: marks.strokes.down.map(([i0, p0, i1, p1]) => [i0!, f(p0!), i1!, f(p1!)]),
    },
    objects: marks.objects.map((o): DrawnObject => {
      if (o.kind === "horizontal") return { ...o, price: f(o.price) };
      if (o.kind === "vertical") return o;
      if (o.kind === "text") return { ...o, at: { ...o.at, price: f(o.at.price) } };
      if (o.kind === "position") return { ...o, entry: { ...o.entry, price: f(o.entry.price) }, stop: f(o.stop), target: f(o.target) };
      if (o.kind === "drawing") {
        const at = (p: { i: number; price: number }) => ({ ...p, price: f(p.price) });
        return { ...o, points: o.points.map(at), fit: o.fit.map(at) };
      }
      const [a, b] = [
        { ...o.a, price: f(o.a.price) },
        { ...o.b, price: f(o.b.price) },
      ];
      // A level is a price: in the drawn space its ratio is where that price lands between the spaced anchors.
      if (o.kind === "fib") return { ...o, a, b, levels: o.levels.map((r) => (f(levelPrice(o, r)) - a.price) / (b.price - a.price)) };
      return { ...o, a, b };
    }),
  };
}

/**
 * The Lock price to bar ratio: the price units one bar's width stands for, off a window `[i0, i1]` × `[p0, p1]`
 * drawn `w` × `h` px.
 */
export const ratioOf = (i0: number, i1: number, p0: number, p1: number, w: number, h: number) => ((p1 - p0) * w) / (h * Math.max(i1 - i0, 1e-9));

/** The price window `ratio` holds over `[i0, i1]` about `centre`: a horizontal zoom rescales the price with it. */
export function lockedWindow(ratio: number, centre: number, i0: number, i1: number, w: number, h: number): [number, number] {
  const half = (ratio * h * (i1 - i0)) / Math.max(w, 1) / 2;
  return [centre - half, centre + half];
}
