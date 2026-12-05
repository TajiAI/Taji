// The `@taji/indicators` module an indicator imports. Taji only strips types, so this file is what type-checks your source.
declare module "@taji/indicators" {
  type Bounds = { min?: number; max?: number };
  /**
   * How the Inputs dialog draws an input: `title`, `group`, `inline` (inputs sharing an id share a row, and sit together), `tooltip`
   * and `active` (the name of a `bool` input that enables this one). Strings of 1–64 characters, a tooltip up to 1024. `confirm`, on a `time`
   * or `price` input only: adding the indicator in the window asks the user to click the chart for it (a `time` and a `price` sharing an
   * `inline` id are one click, one point); over MCP, set it in `params`.
   */
  export type Dialog = { title?: string; group?: string; inline?: string; tooltip?: string; active?: string; confirm?: boolean };

  export type IntInput = { kind: "int"; default: number } & Bounds & Dialog;
  export type FloatInput = { kind: "float"; default: number } & Bounds & Dialog;
  export type BoolInput = { kind: "bool"; default: boolean } & Dialog;
  export type ChoiceInput<T extends string = string> = { kind: "choice"; default: T; options: readonly T[] } & Dialog;
  export type SourceWord = "open" | "high" | "low" | "close" | "volume" | "hl2" | "hlc3" | "ohlc4" | "hlcc4";
  export type PeriodWord = "session" | "week" | "month" | "quarter" | "year" | "decade" | "century";
  export type SourceInput = { kind: "source"; default: SourceWord } & Dialog;
  export type AnchorInput = { kind: "anchor"; default: PeriodWord | "time"; at?: string } & Dialog;
  export type TimeInput = { kind: "time"; default?: number } & Dialog;
  export type PriceInput = { kind: "price"; default?: number } & Dialog;
  export type TextInput = { kind: "text" | "color" | "session" | "interval" | "symbol"; default: string } & Dialog;
  export type InputSpec = IntInput | FloatInput | BoolInput | ChoiceInput | SourceInput | AnchorInput | TextInput | TimeInput | PriceInput;

  /** Input, `data`, plot and fill names share one namespace. `calc`, `calc_closes`, `offset`, `origin` and `style` are reserved input names; `colors` a reserved plot name. */
  export const input: {
    int(default_: number, o?: Bounds & Dialog): IntInput;
    float(default_: number, o?: Bounds & Dialog): FloatInput;
    bool(default_: boolean, o?: Dialog): BoolInput;
    choice<const T extends string>(default_: NoInfer<T>, o: { options: readonly T[] } & Dialog): ChoiceInput<T>;
    /** A number per bar: the field, or another indicator's plot the user picks. Read it in `next`. */
    source(default_?: SourceWord, o?: Dialog): SourceInput;
    /**
     * Where the anchor's period starts, per bar. Read it in `next`. `"time"` with `at` (a `time` input's name): one period from the first
     * bar opening at or after that instant, never reset; before it `starts` is false and `period_start` NaN, from it `period_start` is that
     * bar's `time`.
     */
    anchor(default_?: PeriodWord | "time", o?: { at?: string } & Dialog): AnchorInput;
    /** UTC milliseconds (compare `bar.time * 1000`); the dialog draws a date and a time. No default only with `confirm`. */
    time(default_?: number, o?: Dialog): TimeInput;
    /** A price; the dialog draws a number stepping by the instrument's tick. No default only with `confirm`. */
    price(default_?: number, o?: Dialog): PriceInput;
    /** A string. */
    text(default_: string, o?: Dialog): TextInput;
    /** A string, `#rrggbb` or `#rrggbbaa`; the dialog draws a swatch. */
    color(default_: Color, o?: Dialog): TextInput;
    /** A string, `HHMM-HHMM` (`0930-1600`); the dialog draws two time fields. */
    session(default_: string, o?: Dialog): TextInput;
    /** A string, an interval word (`5m`, `1h`, `D`, `W`); the dialog draws the interval menu. */
    interval(default_: string, o?: Dialog): TextInput;
    /** A string, a symbol. */
    symbol(default_: string, o?: Dialog): TextInput;
  };

  /**
   * `depth` (1–500, default 1) is how many closed bars `.at(k)` reaches. `asof: "open"` makes `.last` the bar closed by this
   * bar's open, never the one its close
   * completes; the default `"close"` makes it the newest bar closed by this bar's close.
   */
  export type BarsData = { kind: "bars"; interval?: string; symbol?: string; depth?: number; asof?: "close" | "open" };
  export type EventWord = "dividends" | "splits" | "earnings";
  export type EventsData<E extends EventWord = EventWord> = { kind: "events"; event: E };
  /** A query word's value: a plugin product's typed words, a core product's query words. */
  export type ProductWord = number | boolean | string;
  /**
   * A plugin's generated `indicators/products.d.ts` augments this with `"<plugin>.<product>": { row: {...}; words: {...} }`,
   * as `@tanstack/react-router`'s `Register`; a product it does not name (a core product's, a plugin without the file) is open.
   */
  export interface Products {}
  type RowOf<K extends string> = K extends keyof Products ? (Products[K] extends { row: infer R } ? R : ProductRow) : ProductRow;
  type WordsOf<K extends string> = K extends keyof Products
    ? Products[K] extends { words: infer W } ? W : Record<string, ProductWord>
    : Record<string, ProductWord>;
  export type ProductData<K extends string = string> = {
    kind: "product";
    product: K;
    words?: WordsOf<K>;
    symbol?: string;
    asof?: "close" | "open";
  };
  export type DataSpec = BarsData | EventsData | ProductData;

  export const data: {
    /** The bars of `interval` and `symbol`, each by default the chart's. */
    bars(o?: { interval?: string; symbol?: string; depth?: number; asof?: "close" | "open" }): BarsData;
    /** The chart symbol's cash dividends, splits or earnings reports, as Taji's data hub stores them. */
    events<E extends EventWord>(event: E): EventsData<E>;
    /**
     * The rows of a product whose row is one instant of one item: a plugin's (`taji-gex.levels`) or the hub's `trades`,
     * `quotes`, `index_daily`, `statistics`, `imbalance`, `status` or `option_flow`, on `symbol`, by default the chart's. A word the
     * product does not declare, a value out of its range, `chains` and `depth` are refused at write.
     */
    product<K extends string>(
      product: K,
      words?: WordsOf<K>,
      o?: { symbol?: string; asof?: "close" | "open" },
    ): ProductData<K>;
  };

  /** `#rrggbb` or `#rrggbbaa`, hex in any case. */
  export type Color = string;
  /** How a plot draws: `title` (1–64 characters) names its Style row, else the plot's name does; `width` is 1–4; `unit` formats its own pane's axis and legend as a card's values. */
  export type Look = { title?: string; color?: Color; width?: 1 | 2 | 3 | 4; unit?: Unit };
  /** A palette of 1–8 colours instead of one: `next` picks a slot per bar under `colors`. */
  export type Painted = { title?: string; colors: readonly [Color, ...Color[]]; width?: 1 | 2 | 3 | 4; unit?: Unit };
  /** A colour computed per bar (`color.from_gradient`, `color.rgb` of a series): `next` returns it under `colors`; Style offers no swatch. */
  export type Computed = { title?: string; colors: "computed"; width?: 1 | 2 | 3 | 4; unit?: Unit };
  /**
   * Plot styles (`histogram` thin bars, `columns` wide ones), then `arrow` (up for a positive
   * value, down for a negative, longer the larger), `candle` and `bar` (`next` returns
   * `{ open, high, low, close }`), `bgcolor` and `barcolor` (the bar's pane background, or its bar on the price, in the plot's
   * colour wherever its value is a number).
   */
  export type StyledKind =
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
    | "arrow"
    | "candle"
    | "bar"
    | "bgcolor"
    | "barcolor";
  export type StyledPlot<K extends StyledKind = StyledKind> = { kind: K } & (Look | Painted | Computed);
  /** One character `above` or `below` its value, or centred on it (`value`). */
  export type CharPlot = { kind: "char"; char: string; at: "above" | "below" | "value" } & (Look | Painted | Computed);
  export type MarkerPlot = { kind: "marker"; shape: "triangle-up" | "triangle-down" | "circle"; at: "above" | "below" };
  /** Fixed horizontal lines. Not an output: `next` does not return it. */
  export type LevelsPlot = { kind: "levels"; values: number[] };
  export type PlotSpec = StyledPlot | CharPlot | MarkerPlot | LevelsPlot;
  /** A candle's or bar's value for a bar. */
  export type Ohlc = { open: number; high: number; low: number; close: number };

  type Styled<K extends StyledKind> = { (o: Painted): { kind: K } & Painted; (o: Computed): { kind: K } & Computed; (o?: Look): { kind: K } & Look };
  export const plot: {
    line: Styled<"line">;
    line_breaks: Styled<"line_breaks">;
    step: Styled<"step">;
    step_breaks: Styled<"step_breaks">;
    step_diamonds: Styled<"step_diamonds">;
    histogram: Styled<"histogram">;
    cross: Styled<"cross">;
    area: Styled<"area">;
    area_breaks: Styled<"area_breaks">;
    columns: Styled<"columns">;
    circles: Styled<"circles">;
    arrow: Styled<"arrow">;
    candle: Styled<"candle">;
    bar: Styled<"bar">;
    bgcolor: Styled<"bgcolor">;
    barcolor: Styled<"barcolor">;
    /** `at` defaults to `above`. */
    char(char: string, o: Painted & { at?: CharPlot["at"] }): CharPlot & Painted;
    char(char: string, o: Computed & { at?: CharPlot["at"] }): CharPlot & Computed;
    char(char: string, o?: Look & { at?: CharPlot["at"] }): CharPlot & Look;
    /** Drawn where `next` returns a number for it; NaN draws nothing. */
    marker(o: { shape: MarkerPlot["shape"]; at: MarkerPlot["at"] }): MarkerPlot;
    levels(values: number[]): LevelsPlot;
  };

  /** A fill's edge: a plot's name, or a number, which is the script's level of that value where it has one, else a constant. */
  export type Edge = string | number;
  /** `alpha` (0–1, absent 1) scales a colour without its own alpha. */
  export type FillSpec = { a: Edge; b: Edge; title?: string; alpha?: number } & ({ color?: Color } | { colors: readonly [Color, ...Color[]] | "computed" });
  /**
   * A fill between two plots, or a plot or level and a number; one side names a plot or a level. Painted (`colors`),
   * `next` picks its slot per bar under the fill's name in `colors`; `colors: "computed"`, `next` returns its colour there.
   */
  export function fill(a: Edge, b: Edge, o: { title?: string; colors: readonly [Color, ...Color[]]; alpha?: number }): { a: Edge; b: Edge; title?: string; colors: readonly [Color, ...Color[]]; alpha?: number };
  export function fill(a: Edge, b: Edge, o: { title?: string; colors: "computed"; alpha?: number }): { a: Edge; b: Edge; title?: string; colors: "computed"; alpha?: number };
  export function fill(a: Edge, b: Edge, o?: { title?: string; color?: Color; alpha?: number }): { a: Edge; b: Edge; title?: string; color?: Color; alpha?: number };

  /**
   * `transp` 0 (opaque) gives `#rrggbb`, else `#rrggbbaa` with alpha byte
   * `round((100 − transp) × 255 / 100)`. A channel outside 0–255, a `transp` outside 0–100 or a malformed colour throws.
   */
  export const color: {
    rgb(r: number, g: number, b: number, transp?: number): Color;
    /** `c` with its alpha replaced. A property, since `new(…)` in a type is a constructor. */
    new: (c: Color, transp: number) => Color;
    /**
     * Where `value` sits from `bottom_value` to `top_value` interpolates the alpha and the alpha-premultiplied
     * channels, each floored; at or beyond an end, that colour. A null colour is clear black, so a null bottom keeps the top's
     * red, green and blue as alpha rises from 0. An na `value` or bound, or a clear result, is null, no colour.
     * A flat range (`bottom_value == top_value`) is `"#00000000"`, clear black (reads 0, 0, 0, 100), for every value and colour.
     */
    from_gradient(value: number, bottom_value: number, top_value: number, bottom_color: Color | null, top_color: Color | null): Color | null;
    /** A channel, 0–255; 0 for null. */
    r(c: Color | null): number;
    g(c: Color | null): number;
    b(c: Color | null): number;
    /** Transparency, 0 opaque to 100 clear, off the alpha byte: `(255 − alpha) × 100 / 255` rounded; 100 for null. */
    t(c: Color | null): number;
  };

  /** A `ta` primitive. State lives in Taji, committed on a close and restored on a tick: keep the handle in `setup`'s state, never anywhere else. */
  export interface Ta {
    /** The value for this bar; NaN until the primitive has enough bars. Feed it every bar. */
    next(x: number): number;
  }
  export interface Cross {
    /** True on the bar `x` crosses `y`. */
    next(x: number, y: number): boolean;
  }

  /**
   * Created in `setup` only: calling one in `next` throws. Lengths are 1..100000.
   * `rsi`, `ema`, `rma` and `sma` are the built-ins' own, bit for bit.
   */
  export const ta: {
    sma(length: number): Ta;
    ema(length: number): Ta;
    rma(length: number): Ta;
    rsi(length: number): Ta;
    /** `x - x[length]`. */
    change(length?: number): Ta;
    crossUp(): Cross;
    crossDown(): Cross;
  };

  /** A bar. NaN is na everywhere: a missing value is NaN, never `undefined` or `null`. */
  export interface Bar {
    /** UTC seconds of the bar's open, not milliseconds. */
    time: number;
    open: number;
    high: number;
    low: number;
    close: number;
    volume: number;
    hl2: number;
    hlc3: number;
    ohlc4: number;
    session: {
      /** The trading day the bar belongs to, `yyyymmdd`. */
      date: number;
      /** 0 premarket, 1 regular, 2 postmarket; NaN where unclassified. */
      phase: number;
    };
  }

  export interface Ctx {
    /** Index of the bar being computed, from 0. */
    index: number;
    first: boolean;
    /** False on a tick of the forming bar, true on a close. */
    closed: boolean;
    /** False while history is computed, true on live bars. */
    live: boolean;
    /** True on history's last bar and on every live bar: where a table is filled. */
    last: boolean;
    /** The chart symbol's facts. */
    syminfo: Syminfo;
  }

  /** A field Taji holds none of is `null` (an equity's `type`, a future's `timezone`). */
  export interface Syminfo {
    /** The symbol as the chart spells it. */
    readonly tickerid: string | null;
    /** `"index"`, `"futures"`, `"crypto"` or `"forex"`. */
    readonly type: string | null;
    /** A pair's quote currency. */
    readonly currency: string | null;
    /** The price increment: the ladder's rung at the last close. */
    readonly mintick: number | null;
    /** Dollars per 1.0 of price per contract. */
    readonly pointvalue: number | null;
    /** IANA. */
    readonly timezone: string | null;
    /** The chart's session word: `"regular"` or `"extended"`, else `"24h"`, `"pre"` or `"post"`. */
    readonly session: string | null;
  }

  export interface Anchor {
    /** True on the bar the period starts. */
    starts: boolean;
    /** The period's calendar start, `yyyymmdd` (a week's Monday, a month's 1st: it may be a holiday); for `time`, the start bar's `bar.time`, NaN before it. */
    period_start: number;
  }

  export type SeriesBar = { time: number; open: number; high: number; low: number; close: number; volume: number };

  /**
   * A `data` series at this bar. One whose interval is below the one the indicator computes on serves only `intrabars`; its
   * other members throw.
   */
  export interface Series {
    /** The newest closed bar of the series, NaN before one has closed. */
    last: SeriesBar;
    /** True when `last` is a different bar than on the bar before. */
    changed: boolean;
    /** The k-th closed bar before `last` (`at(0)` is `last`), NaN beyond history; k past the declared `depth` throws. */
    at(k: number): SeriesBar;
    /**
     * The series' bar in progress as of this bar's close: the chart's bars since its open, folded. Only where the chart's
     * bars nest in the series' (one symbol; e.g. 5m in 1h, not 7m in 1h; a regular-hours chart in D), else reading it throws.
     * Reading it marks the indicator repainting: history shows each bar's fold, as a replay does.
     */
    forming: SeriesBar;
    /**
     * The series' bars inside this bar, oldest first; on a forming bar those closed so far
     * and the forming one. Only on an interval below the one the indicator computes on, nesting in its bars by the calendar
     * (1m in 5m, not 2m in 5m). Empty before the newest 200,000 intrabars, on the bar holding the first held one (unless an
     * intraday bar opens on it) and where the store holds none.
     */
    intrabars: readonly SeriesBar[];
  }

  /**
   * An event's session date (`yyyymmdd`) and its figures, NaN where the hub holds none: a dividend's `amount`, a split's
   * `ratio_from` and `ratio_to` (4-for-1 is 1 and 4), an earnings report's EPS estimate, actual and surprise (actual − estimate,
   * and as a percent of the estimate's size).
   */
  export type EventOf<E extends EventWord> = { date: number } & (E extends "dividends"
    ? { amount: number }
    : E extends "splits"
      ? { ratio_from: number; ratio_to: number }
      : { eps_estimate: number; eps_actual: number; eps_surprise: number; eps_surprise_pct: number });

  /** A `data.events` entry at this bar. */
  export interface Events<E extends EventWord> {
    /** The newest event dated on or before this bar's close and knowable by it; NaN fields before one. */
    last: EventOf<E>;
    /** True when `last` is a different event than on the bar before. */
    changed: boolean;
  }

  /** A product row: a number, decimal or instant (UTC seconds) a number, a list a `Float64Array`, a bool a bool; no strings. */
  export type ProductRow = { readonly [column: string]: number | boolean | Float64Array | null };

  /**
   * A `data.product` entry at this bar. A row is knowable at its `knowable_utc`, else its product's `knowable`, else its
   * time (`ts_init`, `ts_utc`, `ts_ms`), and seen by the bar whose close (open, under `asof: "open"`) reaches it.
   */
  export interface Product<K extends string = string> {
    /** The newest row knowable by this bar; every number NaN and every other column null before one. */
    last: RowOf<K>;
    /** True when `last` is a different row than on the bar before. */
    changed: boolean;
    /** The rows that became knowable inside this bar, oldest first; the newest 4,096 when more did. */
    rows: readonly RowOf<K>[];
  }

  /**
   * Where a drawing's x is: `"bar_index"` (the default) a `ctx.index`, from 10,000 bars before the bar `new` or
   * `set` runs on to 500 bars after it; `"bar_time"` a `time` in UTC seconds, any instant, the future included. A y is a
   * price, NaN drawing nothing.
   */
  export type Xloc = "bar_time" | "bar_index";
  export type Dash = "solid" | "dashed" | "dotted";
  /** A line or box drawn on past its ends to the pane's edge. */
  export type Extend = "none" | "left" | "right" | "both";
  export type TextSize = "auto" | "tiny" | "small" | "normal" | "large" | "huge";
  /** Defaults: `#2962ff`, width 1, `solid`, `extend: "none"`. `arrow_*` draws a head at x1, x2 or both. */
  export type LineSpec = {
    x1: number;
    y1: number;
    x2: number;
    y2: number;
    xloc?: Xloc;
    extend?: Extend;
    color?: Color;
    width?: 1 | 2 | 3 | 4;
    style?: Dash | "arrow_left" | "arrow_right" | "arrow_both";
  };
  /** A label's shape. */
  export type LabelStyle =
    | "none"
    | "xcross"
    | "cross"
    | "triangleup"
    | "triangledown"
    | "flag"
    | "circle"
    | "arrowup"
    | "arrowdown"
    | "label_up"
    | "label_down"
    | "label_left"
    | "label_right"
    | "label_lower_left"
    | "label_lower_right"
    | "label_upper_left"
    | "label_upper_right"
    | "label_center"
    | "square"
    | "diamond"
    | "text_outline";
  /**
   * Defaults: text `""`, `yloc: "price"`, colour `#2962ff`, `label_down`, text colour `#ffffff`, size `normal`, `center`, no
   * tooltip. `yloc` `abovebar` or `belowbar` sits it on its bar's high or low, ignoring `y`. Text at most 40960 UTF-16 units.
   */
  export type LabelSpec = {
    x: number;
    y: number;
    text?: string;
    xloc?: Xloc;
    yloc?: "price" | "abovebar" | "belowbar";
    color?: Color;
    style?: LabelStyle;
    textcolor?: Color;
    size?: TextSize;
    textalign?: "left" | "center" | "right";
    tooltip?: string | null;
  };
  /**
   * Defaults: border and `bg` `#2962ff` (null draws none), border width 1 `solid`, `extend: "none"`, no text, text colour
   * `#000000`, size `auto`, centred both ways.
   */
  export type BoxSpec = {
    left: number;
    top: number;
    right: number;
    bottom: number;
    xloc?: Xloc;
    extend?: Extend;
    border_color?: Color | null;
    border_width?: 1 | 2 | 3 | 4;
    border_style?: Dash;
    bg?: Color | null;
    text?: string;
    text_color?: Color;
    text_size?: TextSize;
    text_halign?: "left" | "center" | "right";
    text_valign?: "top" | "center" | "bottom";
  };
  /** Up to 10,000 points joined in order, `closed` back to the first, `fill_color` inside. Defaults: straight, open, `#2962ff`, no fill, `solid`, width 1. */
  export type PolylineSpec = {
    points: { x: number; y: number }[];
    xloc?: Xloc;
    curved?: boolean;
    closed?: boolean;
    line_color?: Color | null;
    fill_color?: Color | null;
    line_style?: Dash;
    line_width?: 1 | 2 | 3 | 4;
  };
  export type LineRecord = Readonly<Required<LineSpec>>;
  export type LabelRecord = Readonly<Required<LabelSpec>>;
  export type BoxRecord = Readonly<Required<BoxSpec>>;
  export type PolylineRecord = Readonly<Required<PolylineSpec>>;
  /**
   * A drawing's handle: keep it in state. `get` is the record as written (x in its `xloc`); on a deleted or evicted drawing every
   * call does nothing and `get` returns null, so the handles whose `get` is not null are the live drawings. `set`
   * writes the fields given over the held record.
   */
  export interface Line {
    set(o: Partial<LineSpec>): void;
    get(): LineRecord | null;
    delete(): void;
  }
  export interface Label {
    set(o: Partial<LabelSpec>): void;
    get(): LabelRecord | null;
    delete(): void;
  }
  export interface Box {
    set(o: Partial<BoxSpec>): void;
    get(): BoxRecord | null;
    delete(): void;
  }
  /** A polyline has no setters. */
  export interface Polyline {
    get(): PolylineRecord | null;
    delete(): void;
  }
  export type Position =
    | "top_left"
    | "top_center"
    | "top_right"
    | "middle_left"
    | "middle_center"
    | "middle_right"
    | "bottom_left"
    | "bottom_center"
    | "bottom_right";
  /** `text` at most 40960 UTF-16 units. Defaults: colour `#363a45`, no `bg`, `center`, `normal`. */
  export type Cell = {
    text: string;
    color?: Color;
    bg?: Color | null;
    halign?: "left" | "center" | "right";
    size?: "tiny" | "small" | "normal" | "large" | "huge";
  };
  /** A table's handle, as a [`Line`]'s. `column` and `row` count from 0. */
  export interface Table {
    cell(column: number, row: number, c: Cell): void;
    /** Empties every cell. */
    clear(): void;
    delete(): void;
  }

  /**
   * Drawings and tables, called in `next` only. They are state: a tick's changes are undone at the next tick and redone
   * from the last close, a close keeps them. A bad value throws. A kind past its cap (the definition's `max_lines`,
   * `max_labels`, `max_boxes`, `max_polylines`) by 5 deletes its oldest down to the cap.
   */
  export const line: { new: (o: LineSpec) => Line };
  export const label: { new: (o: LabelSpec) => Label };
  export const box: { new: (o: BoxSpec) => Box };
  export const polyline: { new: (o: PolylineSpec) => Polyline };
  export const table: {
    /** One table per position: a new one at a held position replaces it. 1–20 columns, 1–100 rows. `frame_width` px of `frame` drawn outside the cells (default 0, none). */
    new: (position: Position, columns: number, rows: number, o?: { bg?: Color | null; frame?: Color | null; frame_width?: number; border?: Color | null }) => Table;
  };

  /** What a number counts, as a plugin column's `unit`; the window formats it: `price` as the chart prints prices, `usd` `shares` `contracts` `count` with K, M or B from a thousand, `percent` a number of percent (4 is 4%), `ratio` two places. */
  export type Unit = "price" | "usd" | "shares" | "contracts" | "ratio" | "percent" | "count";
  /** A pill's colour by meaning: `positive` and `negative` the chart's sign colours, `neutral` grey. */
  export type Tone = "positive" | "negative" | "neutral";
  /** `label` 1–64 UTF-16 units; `value` a number, NaN or ±Infinity drawn as "—"; `signed` prints "+" on zero and above (default false). */
  export type CardValue = { label: string; value: number; unit: Unit; signed?: boolean };
  /** 1–12 `values`, four to a row; `pill` text 1–32; `caption` 0–128, the card's head after the pill; `estimate` adds "estimate" to the head. */
  export type CardSpec = { values: CardValue[]; pill?: { text: string; tone: Tone } | null; caption?: string; estimate?: boolean };
  /** `label` 1–32, `sub` 0–32 (a second line under it); `value` NaN draws no bar. */
  export type BarsCategory = { label: string; sub?: string; value: number };
  /** 1–50 `categories` in order; `caption` 0–128 follows the strip's legend name; `estimate` adds "estimate" there. */
  export type BarsSpec = { categories: BarsCategory[]; unit: Unit; signed?: boolean; caption?: string; estimate?: boolean };
  /**
   * A card at one of the nine places, in `next` only and as state, like a table: a position holds one table or one card, and
   * a new one replaces what is there; `null` removes the card at `position`. Every figure is a number the window formats from
   * its `unit`: put numbers here, never `series.tostring` text. Fill it on `ctx.last`.
   */
  export function card(position: Position, c: CardSpec | null): void;
  /**
   * The binding's bars panel: one signed bar per category, drawn in its own pane, which it takes whole. Only a definition
   * with `pane: "own"` and no plots draws one. One a binding: a call replaces it, `null` removes it. State, as `card`.
   */
  export function bars(b: BarsSpec | null): void;

  /**
   * Comparison and formatting helpers. Comparisons treat values within 1e-10 as equal; NaN is na, so every
   * comparison with it is false except `ne`, which is true (IEEE). Test for na with `series.na(x)`, never `x != NaN`. Use these wherever a script compares floats, instead of `==`, `<` and the like.
   */
  export const series: {
    eq(a: number, b: number): boolean;
    ne(a: number, b: number): boolean;
    gt(a: number, b: number): boolean;
    ge(a: number, b: number): boolean;
    lt(a: number, b: number): boolean;
    le(a: number, b: number): boolean;
    /** Half away from zero; with `precision` (0–20) to that many decimals. */
    round(x: number, precision?: number): number;
    /**
     * A number or boolean as text. A pattern of `# 0 . , %` and spaces (`"#.##"`, `"0.00"`, `"#,###.#"`)
     * rounds half up on the magnitude, so -0.125 with `"#"` is `"0"`; `#` digits drop trailing zeros, `0` digits pad, and a `%`
     * multiplies by 100 (`"#.##%"` of 0.12345 is `12.35%`). No format is the shortest form with at most 10 decimals (1/3 is
     * `0.3333333333`). `"mintick"` pads to the tick's decimals (`mintick` defaults to `ctx.syminfo.mintick`, else 0.01: -0.5 is `-0.50`); `"percent"`
     * is that and `%`, not multiplied by 100; `"volume"` is an integer under 1000 (half away from zero), else `K M B T` with up to
     * 3 decimals (`1.235M`). No grouping separators unless the pattern has a comma. `""` groups thousands and keeps the shortest decimals (`"1,234.5"`);
     * `"."` rounds to a whole number and keeps the point (`"1235."`). A boolean is `"true"` or `"false"`.
     */
    tostring(x: number | boolean, format?: string, mintick?: number): string;
    /**
     * A template: `{n}` (a number as `tostring(x)`), `{n,number,<pattern>}`, which rounds half even on the binary value (2.25 and
     * 2.5 give `2.2` and `2`), and `{n,date,<pattern>}` / `{n,time,<pattern>}` over a time in UTC milliseconds (`bar.time * 1000`),
     * always in UTC, US English, never the exchange zone: `yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a` and
     * `'quoted'` text, any other letter throws (`D` day of year, `w` US week of the year: Sunday first, January 1 in week 1).
     * `{n,date}` is `MMM d, yyyy` (`Oct 23, 2026`) and `{n,time}` is `h:mm:ss a` (`11:55:00 PM`). Anything else in braces throws.
     */
    format(template: string, ...args: (number | string | boolean)[]): string;
    /** `y` where `x` is NaN. */
    nz(x: number, y?: number): number;
    /** Whether `x` is NaN. */
    na(x: number): boolean;
    /** `prev` where `x` is NaN. Keep the last non-na value in state: `s.last = series.fixnan(x, s.last)`, `s.last` NaN at first. */
    fixnan(x: number, prev: number): number;
  };

  type SetupValue<S> = S extends BoolInput ? boolean : S extends ChoiceInput<infer T> ? T : S extends TextInput ? string : number;
  type InputValue<S> = S extends AnchorInput ? Anchor : SetupValue<S>;
  type PerBar = SourceInput | AnchorInput;
  /** `setup`'s inputs: a source or anchor is per bar, so reading one in `setup` throws. */
  export type SetupInputs<I> = { readonly [K in keyof I as I[K] extends PerBar ? never : K]: SetupValue<I[K]> };
  export type Inputs<I> = { readonly [K in keyof I]: InputValue<I[K]> };
  /** What a function-form `data` sees: the resolved params, so a source is a word or `{ binding, plot }` and an anchor its period word. */
  export type DataInputs<I> = {
    readonly [K in keyof I]: I[K] extends SourceInput
      ? SourceWord | { binding: string; plot: string }
      : I[K] extends AnchorInput
        ? PeriodWord | "time"
        : SetupValue<I[K]>;
  };
  export type DataOf<D> = {
    readonly [K in keyof D]: D[K] extends EventsData<infer E> ? Events<E> : D[K] extends ProductData<infer P extends string> ? Product<P> : Series;
  };
  type PaintedOf<P> = { [K in keyof P as P[K] extends { colors: readonly Color[] } ? K : never]?: number };
  type ComputedOf<P> = { [K in keyof P as P[K] extends { colors: "computed" } ? K : never]?: Color | null };
  /**
   * What `next` may return: a number per output plot (NaN or absent is na), an `Ohlc` for a candle or bar. `levels` plots are not outputs.
   * `colors` holds each painted plot's and fill's palette slot for this bar, an index into its `colors`; absent, NaN or out of range draws nothing.
   * A computed one's is the bar's colour; absent or null draws nothing, and a malformed colour throws.
   */
  export type Outputs<P, F = {}> = {
    [K in keyof P as P[K] extends LevelsPlot ? never : K]?: P[K] extends { kind: "candle" | "bar" } ? Ohlc : number;
  } & { colors?: PaintedOf<P> & PaintedOf<F> & ComputedOf<P> & ComputedOf<F> };

  export interface Definition<
    I extends Record<string, InputSpec>,
    P extends Record<string, PlotSpec>,
    S extends object,
    D extends Record<string, DataSpec> = {},
    F extends Record<string, FillSpec> = {},
    R extends Outputs<P, F> | void = Outputs<P, F> | void,
  > {
    name: string;
    /** `own` is a pane of its own, `price` overlays the bars. */
    pane: "own" | "price";
    inputs?: I;
    /** Or a function of the inputs, evaluated once per instance: `({ inputs }) => ({ h: data.bars({ interval: inputs.tf }) })`. */
    data?: D | ((a: { inputs: DataInputs<I> }) => D);
    /** Absent or empty for a script that only draws. */
    plots?: P;
    /** Its fills, named in the plots' namespace. */
    fills?: F;
    /** Each kind's cap, 1–500 (polylines 1–100); default 50. */
    max_lines?: number;
    max_labels?: number;
    max_boxes?: number;
    max_polylines?: number;
    /** Runs once per instance, before the first bar. The returned state is plain data or `ta` handles. */
    setup(a: { inputs: SetupInputs<I> }): S;
    /**
     * Runs for every tick and every close, from the state committed by the bar before; a close commits it.
     * Mutate `s` freely. No `Math.random`, `Date.now`, `Date()` or argument-less `new Date()`, no module-level mutable state.
     */
    next(
      bar: Bar,
      s: S,
      a: { inputs: Inputs<I>; data: DataOf<D>; ctx: Ctx; log(message: unknown): void },
    ): R;
  }
  /** `R`'s keys that `O` does not name, each `never`: TypeScript checks no excess property on a returned literal, so `indicator` asks for none. */
  type Excess<R, O> = R extends unknown ? { [K in Exclude<keyof R, keyof O>]: never } : never;

  /** The argument of a test: `export default { "name"(t: T) { … } }` in a file importing only this module. */
  export interface T {
    /**
     * `time` and each plot's values, one per bar. Over `closes` (bars with open = high = low = close, volume 0, 900 s apart)
     * only source inputs are fed; a script with an anchor or `data` input runs on the fixture, `run()`.
     */
    run(params?: Record<string, unknown>, closes?: number[]): Record<string, number[]>;
    assert(ok: unknown, message: string): void;
    near(a: number, b: number, tol: number, message: string): void;
  }

  export function indicator<
    const I extends Record<string, InputSpec>,
    const P extends Record<string, PlotSpec>,
    S extends object,
    const D extends Record<string, DataSpec> = {},
    const F extends Record<string, FillSpec> = {},
    R extends Outputs<P, F> | void = Outputs<P, F> | void,
  >(d: Definition<I, P, S, D, F, R> & { next(...a: never[]): Excess<R, Outputs<P, F>> | void }): Definition<I, P, S, D, F, R>;
}
