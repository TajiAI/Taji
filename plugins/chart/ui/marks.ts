// What the kernel answered, turned into what the renderer draws. Pure: no DOM,
// no three, no fetch — so it is the part of the page a test can hold.
import type { Style, TickStyle } from "@taji/kit/shell/tbglyphs";
import type { Row, StyleWords } from "@taji/plugin";
import { magnitude, unitText, type Unit } from "@taji/plugin/layer";
import type { DrawnObject } from "./objects";
import { resolve, stripsOf } from "./panes";
import type { Candle, Marks, Series, SeriesFill } from "./draw";
import type { Look } from "./looks";
import type { PluginRow } from "./layers";

/** A colour word as CSS: `accent`, `up` and `down` the theme's tokens, a hex as itself, `""` or null none. */
export const cssOf = (word: string | null | undefined): string | undefined =>
  word === "accent" || word === "up" || word === "down" ? `var(--${word})` : word || undefined;

/** A `#rrggbbaa` word without its alpha: the volume's values and tag take its columns' colour unblended. */
export const unblended = (word: string | null | undefined): string | undefined => (word && /^#[0-9a-f]{8}$/i.test(word) ? word.slice(0, 7) : word || undefined);

/** An output's value or tag colour at bar `at`: that bar's painted one, else `served`, either without its alpha. */
export const valueColour = (indicator: Indicator, at: number, served: string): string => unblended(cssOf(indicator.colors?.[at]) ?? served) ?? served;

/**
 * A plot's style as the kernel words it: the eleven, then a script's own: `char` a glyph at its value, `arrow` one
 * pointing by its value's sign, `candle` and `bar` four outputs drawn as one, `bgcolor` its bar's pane background, `barcolor` its
 * bar on the price, `marker` a shape above or below its bar.
 */
export type PlotStyle =
  | "line"
  | "line_breaks"
  | "step"
  | "step_breaks"
  | "step_diamonds"
  | "histogram"
  | "cross"
  | "area"
  | "area_breaks"
  | "columns"
  | "circles"
  | "char"
  | "arrow"
  | "candle"
  | "bar"
  | "bgcolor"
  | "barcolor"
  | "marker";

/** The styles whose values are no price on the scale: the fit skips them and the axis tags none. */
const UNPRICED: ReadonlySet<PlotStyle> = new Set(["arrow", "bgcolor", "barcolor"]);
export const priceLike = (style: PlotStyle | undefined) => !style || !UNPRICED.has(style);
/** A plot's or level's dash, the colour popup's Line style. */
export type Dash = "solid" | "dashed" | "dotted";

/** What the binding shows (`show`): the legend's values and inputs, the scale's labels, a script's drawings (`lines`: its lines and polylines; `boxes`; `labels`) and tables, and whether the chart's interval is ticked in Visibility. */
export type Show = { values: boolean; inputs: boolean; scale_labels: boolean; lines: boolean; boxes: boolean; labels: boolean; tables: boolean; interval: boolean };

/** A fill between two plots or two levels (indices), or from a plot or a level (index) to a constant; `colors` its palette when painted, else its one colour; `computed` its colour per row the kernel's own. */
export type Fill = { between: { plots: [number, number] } | { levels: [number, number] } | { plot_at: [number, number] } | { level_at: [number, number] }; title: string; colors: string[]; alpha: number; computed?: true; visible?: false };

/** The plot a fill starts from, which its row colours ride on. */
export const fillFrom = (between: Fill["between"]) => ("plots" in between ? between.plots[0] : "plot_at" in between ? between.plot_at[0] : undefined);

/** A script line's dash, or a solid line with a head at its first end, its second or both. */
export type LineStyle = Dash | "arrow_left" | "arrow_right" | "arrow_both";
/** A script's `extend.*`: a line or box drawn on past its ends to the pane's edge. */
export type Extend = "none" | "left" | "right" | "both";
export type TextSize = "auto" | "tiny" | "small" | "normal" | "large" | "huge";
/**
 * A script's drawings as served: every x a time (UTC seconds), null where the kernel has none; a y a price, null for na. `off` holds,
 * per x off the series (keyed by its field, a polyline's by point index), its bars past the last bar (positive) or before the first.
 */
export type Off = { off?: Record<string, number> };
export type ScriptLine = { x1: number | null; y1: number | null; x2: number | null; y2: number | null; color: string; width: number; style: LineStyle; extend?: Extend } & Off;
export type ScriptLabel = {
  x: number | null;
  y: number | null;
  text: string;
  yloc: "price" | "abovebar" | "belowbar";
  color: string;
  style: string;
  textcolor: string;
  size: TextSize;
  textalign: "left" | "center" | "right";
  tooltip: string | null;
} & Off;
export type ScriptBox = {
  left: number | null;
  top: number | null;
  right: number | null;
  bottom: number | null;
  border_color: string | null;
  border_width: number;
  border_style: Dash;
  extend: Extend;
  bg: string | null;
  text: string;
  text_color: string;
  text_size: TextSize;
  text_halign: "left" | "center" | "right";
  text_valign: "top" | "center" | "bottom";
} & Off;
export type ScriptPolyline = { points: [number | null, number | null][]; curved: boolean; closed: boolean; line_color: string | null; fill_color: string | null; line_style: Dash; line_width: number } & Off;
export type TablePosition = `${"top" | "middle" | "bottom"}_${"left" | "center" | "right"}`;
export type ScriptCell = { column: number; row: number; text: string; color: string; bg: string | null; halign: "left" | "center" | "right"; size: "tiny" | "small" | "normal" | "large" | "huge" };
export type ScriptTable = { position: TablePosition; columns: number; rows: number; bg: string | null; frame: string | null; frame_width: number; border: string | null; cells: ScriptCell[] };
export type Tone = "positive" | "negative" | "neutral";
export type ScriptCard = {
  position: TablePosition;
  pill: { text: string; tone: Tone } | null;
  caption: string;
  estimate: boolean;
  values: { label: string; value: number | null; unit: Unit; signed: boolean }[];
};
export type ScriptBars = { caption: string; unit: Unit; signed: boolean; estimate: boolean; categories: { label: string; sub: string; value: number | null }[] };
/**
 * A script's whole current set of drawings, tables, cards and bars panel (`drawings`), with the times of the `first` and `last` bars
 * an `off` counts from, each present while one does; a scene may send lines (without `extend`) and tables alone.
 */
export type Drawings = {
  lines: ScriptLine[];
  labels?: ScriptLabel[];
  boxes?: ScriptBox[];
  polylines?: ScriptPolyline[];
  tables: ScriptTable[];
  cards?: ScriptCard[];
  bars?: ScriptBars;
  first?: number;
  last?: number;
};
/** A script's drawings with each x mapped to an index of the rows it draws over, fractional off the series. */
export type DrawnLine = { i1: number; y1: number; i2: number; y2: number; color: string; width: number; style: LineStyle; extend: Extend };
export type DrawnLabel = Omit<ScriptLabel, "x" | "y" | "tooltip" | "off"> & { i: number; y: number };
export type DrawnBox = Omit<ScriptBox, "left" | "top" | "right" | "bottom" | "off"> & { i1: number; top: number; i2: number; bottom: number };
export type DrawnPolyline = Omit<ScriptPolyline, "points" | "off"> & { points: [number, number][] };

/** Why an indicator computes nothing: its `kind` (`threw`, `compile`; `waiting`, a read still out, nothing stopped), `message`, the bar's instant `at` and the script's `line` and `column`. */
export type Fault = { kind?: string; message: string; at?: number; line?: number; column?: number };

/** A binding's look as the kernel streams it: `legend` the inputs after the name, each with the param it sets; `levels` and `fills` as `looks.ts` reads them. */
export type Meta = {
  name: string;
  definition: string;
  legend: { text: string; key?: string }[];
  levels: { title?: string; value: number; color: string; line?: Dash; visible?: false }[];
  fills: Fill[];
  show: Show;
  /** Decimals the binding's values print with, when set. */
  precision?: number;
  drawings?: Drawings;
  /** Why it computes nothing, as the kernel words it (`at` a UTC instant in seconds); its batch then holds no rows. */
  fault?: Fault;
  /** UTC seconds it computes from, when set. */
  origin?: number;
  /** The providers that answered a script's `data.product` reads, by id, while it names any. */
  provider?: string[];
  /** A plugin layer's reads (`layers.ts`): the products the window streams for it; its batch holds no rows. */
  reads?: { product: string; query: string }[];
  /** A plugin layer's shader path, when it names one. */
  shader?: string;
  /** A Desk custom's binding, faulted or not. */
  yours?: true;
};

/**
 * One output's own look: its Data window `title`, its served `color` (a painted one's palette slot 0) and `colors` (a painted one's
 * palette), its draw shift in bars, its width 1–4, whether Style shows it, whether its line `bridge`s nulls whatever its style, its
 * dash (absent solid), whether it draws a `priceLine` across the pane at its last value, whether its colour per row is `computed`, and
 * the `unit` its values count.
 */
export type Plot = { title: string; color: string; colors?: string[]; offset: number; width: number; visible: boolean; bridge?: true; line?: Dash; priceLine?: true; glyph?: Glyph; mark?: Mark; computed?: true; unit?: Unit };
/** A `char` plot's character and where it draws against its value. */
export type Glyph = { char: string; at: "above" | "below" | "value" };
/** A `marker` plot's shape and the side of its bar it draws on. */
export type Mark = { shape: "triangle-up" | "triangle-down" | "circle"; at: "above" | "below" };

/**
 * One output of a binding (`indicators.ts`): `v` is aligned index-for-index to `rows`; `pane` is where it draws; `color` the
 * served one, `null` the palette slot. `kind` is the geometry family (`histogram` for columns and histograms, else `line`), `style`
 * the served kind; `colors` each row's colour, null drawing nothing; `fillColors[k]` fill k's colour per row, on the output that
 * fill starts from. A `valueless` entry stands for a binding with no outputs, all-null. `lines`, `labels`, `boxes` and
 * `polylines` the binding's script drawings, on its first entry only. Volume's `up`/`down` are the colours its band reads. `meta` and `plot` are the kernel's look, absent on a
 * scene that sends none.
 */
export type Indicator = {
  id: string;
  name: string;
  pane?: "overlay" | "subplot";
  color?: string | null;
  kind?: "line" | "histogram";
  style?: PlotStyle;
  valueless?: true;
  colors?: (string | null)[];
  fillColors?: Record<number, (string | null)[]>;
  lines?: DrawnLine[];
  labels?: DrawnLabel[];
  boxes?: DrawnBox[];
  polylines?: DrawnPolyline[];
  meta?: Meta;
  plot?: Plot;
  v: (number | null)[];
};

export type BarsReply = { rows?: Row[]; indicators?: Indicator[] };

/** A pane's bound outputs and the rows they align to. */
export type ValuesRead = { count: number; first_utc: number | null; last_utc: number | null; indicators: Indicator[] };

export const TICK_REASON = "Needs tick data";
export const FOOTPRINT_REASON = "Needs a footprint plugin";

/** The id of the first installed `main` layer a `taji.footprint` renderer draws, the style menu's Volume footprint; null with none. */
export const footprintLayer = (plugins: (PluginRow & { enabled?: boolean })[] | undefined): string | null =>
  plugins?.filter((plugin) => plugin.enabled !== false).flatMap((plugin) => plugin.layers ?? []).find((layer) => layer.slot === "main" && layer.renderer === "taji.footprint")?.id ?? null;

export const STYLES: readonly { id: Style; name: string }[] = [
  { id: "bars", name: "Bars" },
  { id: "candles", name: "Candles" },
  { id: "hollow_candles", name: "Hollow candles" },
  { id: "volume_candles", name: "Volume candles" },
  { id: "line", name: "Line" },
  { id: "line_markers", name: "Line with markers" },
  { id: "step_line", name: "Step line" },
  { id: "area", name: "Area" },
  { id: "hlc_area", name: "HLC area" },
  { id: "baseline", name: "Baseline" },
  { id: "columns", name: "Columns" },
  { id: "high_low", name: "High-low" },
  { id: "heikin", name: "Heikin Ashi" },
  { id: "renko", name: "Renko" },
  { id: "line_break", name: "Line break" },
  { id: "kagi", name: "Kagi" },
  { id: "point_figure", name: "Point & figure" },
  { id: "range", name: "Range" },
];

export const TICK_STYLES: readonly { id: TickStyle; name: string }[] = [
  { id: "volume_footprint", name: "Volume footprint" },
  { id: "tpo", name: "Time price opportunity" },
  { id: "session_volume_profile", name: "Session volume profile" },
];

/** The Bar's style menu: its groups in its order. */
export const STYLE_GROUPS: readonly (Style | TickStyle)[][] = [
  ["bars", "candles", "hollow_candles", "volume_candles"],
  ["line", "line_markers", "step_line"],
  ["area", "hlc_area", "baseline"],
  ["columns", "high_low"],
  ["volume_footprint", "tpo", "session_volume_profile"],
  ["heikin", "renko", "line_break", "kagi", "point_figure", "range"],
];

/** The styles whose rows are the kernel's bricks (`get/bars?style=`), so an index is a brick, not a bar. */
export const BRICKED: ReadonlySet<Style> = new Set(["renko", "line_break", "kagi", "point_figure", "range"]);

/**
 * What a brick window is framed by: the style, the box's method as `boxMethod` words it and the box the user picked.
 * The ATR box is not in it, so its drift as history pages in keeps the window; Line break has no box.
 */
export const brickKey = (style: Style, method: string, pick: number | null): string =>
  !BRICKED.has(style) ? "" : style === "line_break" ? style : `${style}:${method}:${pick}`;

/** Which box a brick pane draws, the same in the pane, its legend and the Settings dialog: a picked box over a percent over the ATR. */
export const boxPickOf = (picked: number | null, percent: number | null): "traditional" | "percentage" | "atr" =>
  picked !== null ? "traditional" : percent !== null ? "percentage" : "atr";

/** How the kernel sized a brick box (`view.box_method`): the user's pick, the Percentage LTP, or Wilder's ATR(14). */
export type BoxMethod = "traditional" | "percent" | "atr";

/** The box's method as the legend words it: `ATR(14)`, `Traditional` for a picked box, `Percentage LTP(1%)`. */
export const boxMethod = (method: BoxMethod | null, percent: number | null): string =>
  method === "traditional" ? "Traditional" : method === "percent" ? `Percentage LTP(${percent ?? 1}%)` : "ATR(14)";

/**
 * The style words a pane streams its rows in (`/ws/market`'s and `get/bars`' `style`): Heikin Ashi none, a boxed style the
 * kernel's `box_size` (Kagi's reversal amount, point & figure's box with its reversal and One step back), Line break its
 * lines. Null on a time-bar style, and on a boxed one until the kernel sizes its box.
 */
export function styleWords(style: Style, box: string | null, lines: number, reversal: number, oneStepBack: boolean): StyleWords | null {
  if (style === "heikin") return { style };
  if (style === "line_break") return { style, lines };
  if (!BRICKED.has(style) || box === null) return null;
  if (style === "point_figure") return { style, box, reversal, ...(oneStepBack ? { one_step_back: true } : {}) };
  return { style, box };
}

/**
 * The legend's brick title: `Renko [ATR(14), 7]`, `PnF [ATR(14), 7, 3]`, `Line Break [3]`,
 * `Renko [Percentage LTP(1%), 8]`; range bars carry no inputs. Null on a time-bar style.
 */
export function brickTitle(style: Style, box: string, method: string, lines: number, reversal: number): string | null {
  if (style === "renko") return `Renko [${method}, ${box}]`;
  if (style === "kagi") return `Kagi [${method}, ${box}]`;
  if (style === "point_figure") return `PnF [${method}, ${box}, ${reversal}]`;
  if (style === "line_break") return `Line Break [${lines}]`;
  if (style === "range") return "Range";
  return null;
}

/** What the legend's value row reads per style: the close alone on the line styles. */
export function ohlcOf(style: Style): readonly ("o" | "h" | "l" | "c")[] {
  if (style === "line" || style === "line_markers" || style === "step_line" || style === "area" || style === "baseline" || style === "columns") return ["c"];
  if (style === "high_low") return ["h", "l"];
  if (style === "hlc_area") return ["h", "l", "c"];
  return ["o", "h", "l", "c"];
}

/** A horizontal annotation as the page carries it. */
export type HLine = { id: string; price: number };

/**
 * The outputs with a value somewhere in the range; the same array when all have one. A binding emits
 * every output it declares, so one switched off (VWAP's bands with `bands: false`) arrives all-null.
 * A binding with no value at all keeps its first output, so its legend row (and ✕) stays.
 */
export function withValues(indicators: Indicator[]): Indicator[] {
  const valued = (one: Indicator) => one.v.some((v) => typeof v === "number");
  const live = new Set(indicators.filter(valued).map((one) => one.id));
  const kept = indicators.filter((one, n) => valued(one) || (!live.has(one.id) && indicators.findIndex((other) => other.id === one.id) === n));
  return kept.length === indicators.length ? indicators : kept;
}

/** The legend's rows: one per binding, its outputs (entries sharing `id`) each keeping its colour slot `n`. */
export function byBinding(indicators: Indicator[]): { id: string; outputs: { indicator: Indicator; n: number }[] }[] {
  const out: { id: string; outputs: { indicator: Indicator; n: number }[] }[] = [];
  indicators.forEach((indicator, n) => {
    const at = out.find((one) => one.id === indicator.id);
    if (at) at.outputs.push({ indicator, n });
    else out.push({ id: indicator.id, outputs: [{ indicator, n }] });
  });
  return out;
}

/**
 * The bars reply as marks. x is the bar index, never the time: the index axis
 * is how a weekend or a halt closes up rather than leaving a gap.
 */
/** The bindings the volume columns are: the first overlay histogram's, and every overlay binding of its definition (a desk
 *  may bind Volume twice), none of them on the price's scale. */
export function bandIds(indicators: Indicator[]): ReadonlySet<string> {
  const first = indicators.find((one) => one.kind === "histogram" && one.pane !== "subplot");
  const of = first?.meta?.definition;
  return new Set(first ? indicators.filter((one) => one.id === first.id || (of && one.pane !== "subplot" && one.meta?.definition === of)).map((one) => one.id) : []);
}

export function toMarks(reply: BarsReply, objects: DrawnObject[], hidden: ReadonlySet<string> = new Set(), strips?: number[], looks?: Look[]): Marks {
  const rows = reply.rows ?? [];
  return {
    candles: rows.map((r, i) => candle(r, i)),
    series: toSeries(reply.indicators ?? [], hidden, strips, looks),
    objects,
    style: "candles",
    last: rows.at(-1)?.c ?? null,
  };
}

/**
 * The bound series as the renderer draws them, each in its `strips` (the default stack's when absent), in its `looks`
 * (`looks.ts`). A `hidden` binding's keep their colour slots, strip, band and values, and draw nothing; so does a plot Style
 * hides, and every output of a binding whose Visibility leaves the chart's interval unticked. A valueless entry, or one whose
 * binding turned its scale labels off, carries no value tag. A binding's script drawings ride its first entry unless it is
 * eye-hidden, Style turns that kind off (polylines ride `lines`), or its interval is unticked; a plot Style hides keeps them, as they are the binding's.
 */
export function toSeries(
  indicators: Indicator[],
  hidden: ReadonlySet<string> = new Set(),
  strips = stripsOf(resolve([], indicators), indicators),
  looks?: Look[],
): Series[] {
  // The volume band is its bindings' histograms and every line they draw, in whichever pane it is.
  const bands = bandIds(indicators);
  return indicators.map((indicator, n) => {
    const kind = indicator.kind ?? "line";
    const out = hidden.has(indicator.id) || indicator.meta?.show.interval === false;
    const ohlc = ohlcAt(indicators, n);
    const off = out || partOf(indicators, n) || indicator.plot?.visible === false;
    const on = (kind: "lines" | "boxes" | "labels") => !out && indicator.meta?.show[kind] !== false;
    const { lines, polylines } = on("lines") ? indicator : {};
    const labels = on("labels") ? indicator.labels : undefined;
    const boxes = on("boxes") ? indicator.boxes : undefined;
    return {
      id: indicator.id,
      values: indicator.v,
      strip: strips[n]!,
      color: looks?.[n]?.color ?? indicator.color ?? null,
      ...decor(indicators, n, looks),
      kind,
      style: indicator.style ?? (kind === "histogram" ? "columns" : "line"),
      width: indicator.plot?.width ?? 1,
      ...(indicator.plot?.bridge ? { bridge: true as const } : {}),
      ...(indicator.plot?.line && indicator.plot.line !== "solid" ? { line: indicator.plot.line } : {}),
      ...(indicator.plot?.priceLine ? { priceLine: true as const } : {}),
      ...(indicator.colors ? { colors: indicator.colors } : {}),
      ...(ohlc ? { ohlc } : {}),
      ...(indicator.plot?.glyph ? { glyph: indicator.plot.glyph } : {}),
      ...(indicator.plot?.mark ? { mark: indicator.plot.mark } : {}),
      ...(lines ? { lines } : {}),
      ...(labels ? { labels } : {}),
      ...(boxes ? { boxes } : {}),
      ...(polylines ? { polylines } : {}),
      band: bands.has(indicator.id),
      ...(off ? { hidden: true } : {}),
      ...(indicator.valueless || indicator.meta?.show.scale_labels === false || !priceLike(indicator.style) ? { tag: false as const } : {}),
    };
  });
}

/** Whether entry `n` is one of a candle's or bar's later columns: they ride its first, which draws all four, and a Style row of their own does nothing. */
export const partOf = (indicators: Indicator[], n: number) => (indicators[n]!.style === "candle" || indicators[n]!.style === "bar") && !ohlcAt(indicators, n);

/** Entry `n`'s open, high, low and close when it is a candle's or bar's first output (`<plot>.open`), its three parts after it. */
function ohlcAt(indicators: Indicator[], n: number): Series["ohlc"] {
  const first = indicators[n]!;
  if ((first.style !== "candle" && first.style !== "bar") || !first.name.endsWith(".open")) return undefined;
  const base = first.name.slice(0, -"open".length);
  const parts = ["high", "low", "close"].map((_, k) => indicators[n + 1 + k]);
  if (parts.some((one, k) => one?.id !== first.id || one.name !== base + ["high", "low", "close"][k])) return undefined;
  return [first.v, parts[0]!.v, parts[1]!.v, parts[2]!.v];
}

/**
 * A line's drawn pairs with their colours, in path order, a pair with no colour dropped: each segment takes the colour of the
 * row it ends on (`colors[x1]`), so a step's riser and the run into a bar are that bar's. A pivot plot whose colour is na on the
 * bar where the value jumps hides the segment ending on that bar.
 */
export function colouredPairs(pairs: number[][], colors: (string | null)[]): { pairs: number[][]; colors: string[] } {
  const out: { pairs: number[][]; colors: string[] } = { pairs: [], colors: [] };
  for (const pair of pairs) {
    const color = colors[Math.round(pair[2]!)];
    if (color == null) continue;
    out.pairs.push(pair);
    out.colors.push(color);
  }
  return out;
}

/** The `plotarrow` heights in CSS px, `minheight` 5 to `maxheight` 100. */
export const ARROW_PX: [min: number, max: number] = [5, 100];

/**
 * Each row's arrow length in CSS px, signed as its value (positive up), from `ARROW_PX[0]` to `ARROW_PX[1]` by its share of the
 * largest absolute value in `values`; null where the value is null or zero, for which no arrow draws, or where `hung` says
 * the row has no bar to hang on.
 */
export function arrowLengths(values: (number | null)[], hung: (i: number) => boolean = () => true): (number | null)[] {
  const shown = values.map((v, i) => (hung(i) ? v : null));
  let most = 0;
  for (const v of shown) most = Math.max(most, Math.abs(v ?? 0));
  const [lo, hi] = ARROW_PX;
  return shown.map((v) => (v == null || v === 0 || most === 0 ? null : Math.sign(v) * (lo + ((hi - lo) * Math.abs(v)) / most)));
}

/** A binding's shown levels and its levels fills on its first output, and a plots fill on the output it starts from: every visible fill that lands there, in order. */
function decor(indicators: Indicator[], n: number, looks?: Look[]): Pick<Series, "levels" | "fills"> {
  const look = looks?.[n];
  if (!look?.study) return {};
  const { levels, fills } = look.study;
  const out: Pick<Series, "levels" | "fills"> = {};
  const land = (fill: SeriesFill) => (out.fills ??= []).push(fill);
  if (look.output === 0 && levels) out.levels = levels.filter((level) => level.visible).map(({ value, color, line }) => ({ value, color, line }));
  fills.forEach((fill, k) => {
    if (!fill.visible) return;
    const [color, alpha] = [fill.colors[0]!, fill.alpha];
    const { between } = fill;
    if ("levels" in between) {
      const [a, b] = between.levels.map((at) => levels?.[at]?.value);
      if (look.output === 0 && a !== undefined && b !== undefined) land({ color, alpha, between: [a, b] });
      return;
    }
    if ("level_at" in between) {
      const a = levels?.[between.level_at[0]]?.value;
      if (look.output === 0 && a !== undefined) land({ color, alpha, between: [a, between.level_at[1]] });
      return;
    }
    if (look.output !== fillFrom(between)) return;
    const to =
      "plot_at" in between
        ? indicators[n]!.v.map((v) => (v == null ? null : between.plot_at[1]))
        : indicators.find((one, j) => one.id === indicators[n]!.id && looks![j]?.output === between.plots[1])?.v;
    const colors = indicators[n]!.fillColors?.[k];
    if (to) land({ color, alpha, to, ...(colors ? { colors } : {}) });
  });
  return out;
}

/**
 * The indicator's drawable runs: `[i0, v0, i1, v1]` per segment, with a null
 * ending the run it is in; with `bridge` a segment joins each value to the next
 * one, skipping nulls (the `plot.style_line`). A lone point draws
 * nothing — two ends make a line.
 */
export function segments(line: (number | null)[], bridge = false): number[][] {
  const out: number[][] = [];
  let from = -1;
  for (let i = 0; i < line.length; i++) {
    const b = line[i];
    if (b === null || b === undefined) {
      if (!bridge) from = -1;
      continue;
    }
    if (from >= 0) out.push([from, line[from]!, i, b]);
    from = i;
  }
  return out;
}

// The script plot styles: `style_line`, `style_stepline` and `style_area` join the last value to the
// next across na; their `br` forms leave the gap.
const JOINED: ReadonlySet<PlotStyle> = new Set(["line", "step", "step_diamonds", "area"]);

/** Whether a series' line joins across nulls: its style's way, or always where the kernel says `bridge`. */
export const joins = (style: PlotStyle, bridge = false) => bridge || JOINED.has(style);

/**
 * A line style's drawn pairs `[x0, y0, x1, y1]` off its runs ([`segments`]): a step style holds each value to the next bar and
 * rises there, at the bar's middle as `style_stepline` does; every other its runs as they are.
 */
export function pathOf(values: (number | null)[], style: PlotStyle, bridge = false): number[][] {
  const runs = segments(values, joins(style, bridge));
  if (style !== "step" && style !== "step_breaks" && style !== "step_diamonds") return runs;
  return runs.flatMap(([x0, y0, x1, y1]) => [
    [x0!, y0!, x1!, y0!],
    [x1!, y0!, x1!, y1!],
  ]);
}

/**
 * The fill under `pairs` down to `base` as triangles, `[x, y]` thrice each: `style_area` fills between its line and
 * `histbase` (0, which the kernel does not serve otherwise); a pair crossing the base is cut where it crosses.
 */
export function areaOf(pairs: number[][], base = 0): number[] {
  const out: number[] = [];
  for (const [x0, y0, x1, y1] of pairs) {
    const [d0, d1] = [y0! - base, y1! - base];
    if (d0 * d1 < 0) {
      const x = x0! + ((x1! - x0!) * d0) / (d0 - d1);
      out.push(x0!, y0!, x0!, base, x, base, x, base, x1!, base, x1!, y1!);
    } else out.push(x0!, y0!, x0!, base, x1!, y1!, x1!, y1!, x0!, base, x1!, base);
  }
  return out;
}

/**
 * A live frame folded into the pane's tail IN PLACE: the tail's own `t` rewrites
 * the last row, a later `t` appends. In place because the tail is what the
 * renderer already holds — a tick writes one instance, never a new array and a
 * rebuild. A minute's close may land after the next one formed:
 * a closed frame for an earlier `t` rewrites that row where it is
 * (`candle.i` its index), or goes in at its place (`inserted`, which shifts the
 * indices after it). `null` is a dropped frame: a forming one older than the
 * tail, or one arriving after its bar closed, which never reopens it.
 */
export function applyBar(rows: Row[], bar: Row): { append: boolean; candle: Candle; inserted?: true } | null {
  const last = rows.at(-1);
  if (last && bar.t < last.t) {
    if (bar.closed === false) return null;
    const at = rows.findLastIndex((row) => row.t <= bar.t);
    if (at >= 0 && rows[at]!.t === bar.t) {
      rows[at] = { ...rows[at]!, ...bar };
      return { append: false, candle: candle(rows[at]!, at) };
    }
    rows.splice(at + 1, 0, bar);
    return { append: false, candle: candle(bar, at + 1), inserted: true };
  }
  if (last && bar.t === last.t && last.closed !== false && bar.closed === false) return null;
  const append = !last || bar.t > last.t;
  const row = append ? bar : { ...last, ...bar };
  if (append) rows.push(row);
  else rows[rows.length - 1] = row;
  const i = rows.length - 1;
  return { append, candle: candle(row, i) };
}

function candle(r: Row, i: number): Candle {
  return { i, o: r.o, h: r.h, l: r.l, c: r.c, v: r.v };
}

/** The volume: two decimals, a narrow space, K, M or B ("22.62 M"); under a thousand, whole. */
export function volume(value: number): string {
  const { size, suffix } = magnitude(Math.abs(value));
  return size === 1 ? String(Math.round(value)) : `${(value / size).toFixed(2)}\u202f${suffix}`;
}

/** Strip `k`'s values as the one unit its plots state prints them: a card's text unsigned, its K, M or B after a
 *  narrow space; null where its plots state none or two. */
export function unitFormat(indicators: Indicator[], strips: number[], k: number, price: (v: number) => string): ((v: number) => string) | null {
  const units = new Set(indicators.filter((one, n) => strips[n] === k && !one.valueless).map((one) => one.plot?.unit));
  const [unit] = units;
  if (units.size !== 1 || unit === undefined) return null;
  return (v) => {
    const { text, suffix } = unitText(v, unit, false, price);
    return suffix ? `${text}\u202f${suffix}` : text;
  };
}
