// `@taji/indicators`, the module a script imports, and behind `globalThis.__taji`
// the driver the lane calls. One copy per definition's context.

type Bounds = { min?: number; max?: number };
type SourceWord = "open" | "high" | "low" | "close" | "volume" | "hl2" | "hlc3" | "ohlc4" | "hlcc4";
type PeriodWord = "session" | "week" | "month" | "quarter" | "year" | "decade" | "century";
// How the dialog draws an input; `active` names a bool input; `confirm` has the window pick a time or price on the chart.
type Dialog = { title?: string; group?: string; inline?: string; tooltip?: string; active?: string; confirm?: boolean };
type InputSpec = Dialog &
  (
    | { kind: "int" | "float"; default: number; min?: number; max?: number }
    | { kind: "bool"; default: boolean }
    | { kind: "choice"; default: string; options: string[] }
    | { kind: "source"; default: SourceWord }
    | { kind: "anchor"; default: PeriodWord | "time"; at?: string }
    | { kind: "time" | "price"; default?: number }
    | { kind: "text" | "color" | "session" | "interval" | "symbol"; default: string }
  );
type EventWord = "dividends" | "splits" | "earnings";
type Word = number | boolean | string;
type DataSpec =
  | { kind: "bars"; interval?: string; symbol?: string; depth?: number; asof?: "close" | "open" }
  | { kind: "events"; event: EventWord }
  | { kind: "product"; product: string; words?: Record<string, Word>; symbol?: string; asof?: "close" | "open" };
// `colors: "computed"`: `next` returns the bar's colour itself under `colors`, served as RGBA.
type Colors = string[] | "computed";
type Look = { title?: string; color?: string; colors?: Colors; width?: number; unit?: string };
type StyledKind =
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
type PlotSpec =
  | ({ kind: StyledKind } & Look)
  | ({ kind: "char"; char: string; at: "above" | "below" | "value" } & Look)
  | { kind: "marker"; shape: "triangle-up" | "triangle-down" | "circle"; at: "above" | "below" }
  | { kind: "levels"; values: number[] };
// A fill's edge: a plot's name, or a number, the script's level of that value where it has one.
type Edge = string | number;
type FillSpec = { a: Edge; b: Edge; title?: string; color?: string; colors?: Colors; alpha?: number };
type Inputs = Readonly<Record<string, any>>;
type Data = Readonly<Record<string, any>>;
export type Bar = {
  time: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
  hl2: number;
  hlc3: number;
  ohlc4: number;
  session: { date: number; phase: number };
};
export type Syminfo = {
  readonly tickerid: string | null;
  readonly type: string | null;
  readonly currency: string | null;
  readonly mintick: number | null;
  readonly pointvalue: number | null;
  readonly timezone: string | null;
  readonly session: string | null;
};
export type Ctx = { index: number; first: boolean; closed: boolean; live: boolean; last: boolean; syminfo: Syminfo };
export type Definition<S = any> = {
  name: string;
  pane: "own" | "price";
  inputs?: Record<string, InputSpec>;
  data?: Record<string, DataSpec> | ((a: { inputs: Inputs }) => Record<string, DataSpec>);
  plots?: Record<string, PlotSpec>;
  fills?: Record<string, FillSpec>;
  max_lines?: number;
  max_labels?: number;
  max_boxes?: number;
  max_polylines?: number;
  setup(a: { inputs: Inputs }): S;
  next(bar: Bar, state: S, a: { inputs: Inputs; data: Data; ctx: Ctx; log(message: unknown): void }): Record<string, unknown> | undefined;
};

// Captured before any script runs: a script shares this context's globals.
const { create, entries, freeze, getPrototypeOf, keys, defineProperty, is } = Object;
const ObjectPrototype = Object.prototype;
const { isArray } = Array;
const { isFinite: finite, isInteger: integer } = Number;
const { parse, stringify } = JSON;
const { apply, construct } = Reflect;
const { abs, floor, round } = Math;
const weakHas = WeakSet.prototype.has;
const weakAdd = WeakSet.prototype.add;
const arrayShift = Array.prototype.shift;
const F64 = Float64Array;
const EMPTY = new F64(0);
const MapCtor = Map;
const { get: mapGet, set: mapSet, delete: mapDelete, forEach: mapForEach, keys: mapKeys } = Map.prototype;
const mapSize = Object.getOwnPropertyDescriptor(Map.prototype, "size")!.get!;
const mapIterNext = getPrototypeOf(new Map().keys()).next;
const strLower = String.prototype.toLowerCase;
const { Instance: WasmInstance, Module: WasmModule } = WebAssembly;
const Str = String;
const Err = Error;
const TypeErr = TypeError;
const RangeErr = RangeError;

// Before any author module evaluates: a script's values come from its bars alone.
const banned = (name: string) => () => {
  throw new Err(`not deterministic: ${name}`);
};
Math.random = banned("Math.random");
Date.now = banned("Date.now");
const DateProxy = new Proxy(Date, {
  apply() {
    throw new Err("not deterministic: Date()");
  },
  construct(target, args, newTarget) {
    if (args.length === 0) throw new Err("not deterministic: new Date()");
    return construct(target, args, newTarget);
  },
});
Date.prototype.constructor = DateProxy;
(globalThis as any).Date = DateProxy;
// V8 reserves wasm memory and resizable buffers itself, outside the lane's buffer allocator and its cap:
// `ta`'s memory, under its module's maximum, is the only wasm memory, and a script's buffers are fixed-length.
delete (globalThis as any).WebAssembly;
const fixedLength = (name: string, ctor: any) => {
  const proxy = new Proxy(ctor, {
    construct(target, args, newTarget) {
      if (args[1] !== undefined) throw new Err(`not supported: resizable ${name}`);
      return construct(target, [args[0]], newTarget);
    },
  });
  ctor.prototype.constructor = proxy;
  (globalThis as any)[name] = proxy;
};
fixedLength("ArrayBuffer", ArrayBuffer);
fixedLength("SharedArrayBuffer", SharedArrayBuffer);

const defined = new WeakSet<object>();

export function indicator<S>(def: Definition<S>): Definition<S> {
  apply(weakAdd, defined, [def]);
  return def;
}

const dialog = (o: Dialog) => ({ title: o.title, group: o.group, inline: o.inline, tooltip: o.tooltip, active: o.active, confirm: o.confirm });
const text = (kind: "text" | "color" | "session" | "interval" | "symbol") => (d: string, o: Dialog = {}): InputSpec => ({
  kind,
  default: d,
  ...dialog(o),
});

export const input = {
  int: (d: number, o: Bounds & Dialog = {}): InputSpec => ({ kind: "int", default: d, min: o.min, max: o.max, ...dialog(o) }),
  float: (d: number, o: Bounds & Dialog = {}): InputSpec => ({ kind: "float", default: d, min: o.min, max: o.max, ...dialog(o) }),
  bool: (d: boolean, o: Dialog = {}): InputSpec => ({ kind: "bool", default: d, ...dialog(o) }),
  choice: (d: string, o: { options: string[] } & Dialog): InputSpec => ({ kind: "choice", default: d, options: o.options, ...dialog(o) }),
  source: (d: SourceWord = "close", o: Dialog = {}): InputSpec => ({ kind: "source", default: d, ...dialog(o) }),
  anchor: (d: PeriodWord | "time" = "session", o: { at?: string } & Dialog = {}): InputSpec => ({ kind: "anchor", default: d, at: o.at, ...dialog(o) }),
  // UTC milliseconds; no default only with `confirm`.
  time: (d?: number, o: Dialog = {}): InputSpec => ({ kind: "time", default: d, ...dialog(o) }),
  price: (d?: number, o: Dialog = {}): InputSpec => ({ kind: "price", default: d, ...dialog(o) }),
  text: text("text"),
  color: text("color"),
  session: text("session"),
  interval: text("interval"),
  symbol: text("symbol"),
};

export const data = {
  bars: (o: { interval?: string; symbol?: string; depth?: number; asof?: "close" | "open" } = {}): DataSpec => ({
    kind: "bars",
    interval: o.interval,
    symbol: o.symbol,
    depth: o.depth,
    asof: o.asof,
  }),
  events: (event: EventWord): DataSpec => ({ kind: "events", event }),
  product: (product: string, words: Record<string, Word> = {}, o: { symbol?: string; asof?: "close" | "open" } = {}): DataSpec => ({
    kind: "product",
    product,
    words,
    symbol: o.symbol,
    asof: o.asof,
  }),
};

// The manifest's `colors` and `computed`. An empty palette would serialize as no palette: refuse it rather than drop it.
function palette(what: string, colors: Colors | undefined): { colors?: string[]; computed?: true } {
  if (colors === "computed") return { computed: true };
  if (isArray(colors) && colors.length === 0) throw new RangeErr(`${what}: colors needs 1 to 8 colours`);
  return { colors };
}

const styled =
  (kind: StyledKind) =>
  (o: Look = {}): PlotSpec => ({ kind, title: o.title, color: o.color, ...palette(`plot.${kind}`, o.colors), width: o.width, unit: o.unit });

// Each kind's value: a line style's, a mark's or a column's the number drawn; `char` places its glyph; `arrow` points up for a
// positive value and down for a negative, longer the larger; `candle` and `bar` take `{ open, high, low, close }`; `bgcolor` and
// `barcolor` colour their bar's pane background or its bar on the price wherever their value is a number.
export const plot = {
  line: styled("line"),
  line_breaks: styled("line_breaks"),
  step: styled("step"),
  step_breaks: styled("step_breaks"),
  step_diamonds: styled("step_diamonds"),
  histogram: styled("histogram"),
  cross: styled("cross"),
  area: styled("area"),
  area_breaks: styled("area_breaks"),
  columns: styled("columns"),
  circles: styled("circles"),
  arrow: styled("arrow"),
  candle: styled("candle"),
  bar: styled("bar"),
  bgcolor: styled("bgcolor"),
  barcolor: styled("barcolor"),
  char: (char: string, o: Look & { at?: "above" | "below" | "value" } = {}): PlotSpec => ({
    kind: "char",
    char,
    at: o.at ?? "above",
    title: o.title,
    color: o.color,
    ...palette("plot.char", o.colors),
    width: o.width,
    unit: o.unit,
  }),
  marker: (o: { shape: "triangle-up" | "triangle-down" | "circle"; at: "above" | "below" }): PlotSpec => ({
    kind: "marker",
    shape: o.shape,
    at: o.at,
  }),
  levels: (values: number[]): PlotSpec => ({ kind: "levels", values }),
};

const HEX = "0123456789abcdef";

function hexByte(n: number): string {
  return HEX[n >> 4] + HEX[n & 15];
}

// `transp`: 0 opaque, 100 clear; opaque drops the alpha byte.
function withAlpha(rgb: string, transp: number): string {
  if (!(transp >= 0 && transp <= 100)) throw new RangeErr(`color: transp ${transp} outside 0..100`);
  return transp === 0 ? rgb : rgb + hexByte(round(((100 - transp) * 255) / 100));
}

// Between plots `a` and `b` (names), or a plot or level and a number; `colors` a palette `next` picks from under the fill's
// own name in `colors`, or `"computed"`, `alpha` (absent 1) scaling a colour without its own.
export function fill(a: Edge, b: Edge, o: { title?: string; color?: string; colors?: Colors; alpha?: number } = {}): FillSpec {
  return { a, b, title: o.title, color: o.color, ...palette("fill", o.colors), alpha: o.alpha } as FillSpec;
}

const byte = (w: string, at: number) => HEX.indexOf(w[at]) * 16 + HEX.indexOf(w[at + 1]);

// A colour word's bytes: red, green, blue and alpha (255 for `#rrggbb`).
function bytes(what: string, c: unknown): [number, number, number, number] {
  const w = hexWord(what, c);
  return [byte(w, 1), byte(w, 3), byte(w, 5), w.length === 9 ? byte(w, 7) : 255];
}

// An na colour reads as clear black: r, g, b 0 and t 100.
function channel(what: string, k: number, c: unknown): number {
  return c === null || c === undefined ? 0 : bytes(what, c)[k];
}

// A gradient end's bytes, an na colour clear black.
function end(c: unknown): [number, number, number, number] {
  return c === null || c === undefined ? [0, 0, 0, 0] : bytes("color.from_gradient", c);
}

// A computed colour as served: `0xRRGGBBAA`, NaN where `next` gave none.
function rgba(r: any, name: string): number {
  const c = r == null ? undefined : r[name];
  if (c === undefined || c === null) return NaN;
  const b = bytes(`colors.${name}`, c);
  return ((b[0] * 256 + b[1]) * 256 + b[2]) * 256 + b[3];
}

export const color = {
  rgb(r: number, g: number, b: number, transp: number = 0): string {
    const cs = [r, g, b];
    let rgb = "#";
    for (let i = 0; i < 3; i++) {
      const c = cs[i];
      if (!(c >= 0 && c <= 255)) throw new RangeErr(`color.rgb: channel ${c} outside 0..255`);
      rgb += hexByte(round(c));
    }
    return withAlpha(rgb, transp);
  },
  new(c: string, transp: number): string {
    const lower = typeof c === "string" ? c.toLowerCase() : "";
    let ok = (lower.length === 7 || lower.length === 9) && lower[0] === "#";
    for (let i = 1; ok && i < lower.length; i++) ok = HEX.indexOf(lower[i]) >= 0;
    if (!ok) throw new TypeErr(`color.new: ${c} is not #rrggbb or #rrggbbaa`);
    return withAlpha(lower.slice(0, 7), transp);
  },
  // Where `value` sits from `bottom_value` to `top_value`, clamped, interpolates the
  // alpha and the alpha-premultiplied channels, each floored; at or beyond an end, that colour. An na colour is clear black,
  // so an na bottom keeps the top's channels as alpha rises from 0. An na `value` or bound, or a clear result, is na.
  // A flat range (`bottom_value == top_value`) is clear black, `#00000000`, for every `value` and colour.
  from_gradient(
    value: number,
    bottom_value: number,
    top_value: number,
    bottom_color: string | null,
    top_color: string | null,
  ): string | null {
    if (bottom_value === top_value && value === value) return "#00000000";
    const lo = end(bottom_color);
    const hi = end(top_color);
    const f = (value - bottom_value) / (top_value - bottom_value);
    if (f !== f) return null;
    if (f <= 0 || f >= 1) {
      const c = f <= 0 ? bottom_color : top_color;
      return c === null || c === undefined ? null : hexWord("color.from_gradient", c);
    }
    const a = lo[3] + (hi[3] - lo[3]) * f;
    if (a === 0) return null;
    let w = "#";
    for (let k = 0; k < 3; k++) {
      const pl = (lo[k] * lo[3]) / 255;
      const ph = (hi[k] * hi[3]) / 255;
      w += hexByte(floor((pl + (ph - pl) * f) / (a / 255)));
    }
    return floor(a) === 255 ? w : w + hexByte(floor(a));
  },
  r: (c: string | null): number => channel("color.r", 0, c),
  g: (c: string | null): number => channel("color.g", 1, c),
  b: (c: string | null): number => channel("color.b", 2, c),
  // The transparency, 0 opaque to 100 clear, off the alpha byte to the nearest integer: 50 reads back 50.
  t: (c: string | null): number => round(((255 - channel("color.t", 3, c)) * 100) / 255),
};

let ta_wasm: any;
// The wasm instance being driven, whether its `setup` or `next` is running, and the bar `next` reads.
let cur = -1;
let inSetup = false;
let inNext = false;
let at: number | null = null;
// The instance whose `next` is running, the only one a drawing call reaches.
let drawing: Inst | null = null;

// The `syminfo` of the instance being driven: the host hands it over before each history, null fields for a field it does not know.
const SYMINFO_KEYS = ["tickerid", "type", "currency", "mintick", "pointvalue", "timezone", "session"] as const;
function syminfoOf(given: Record<string, unknown> | null): Syminfo {
  const out: Record<string, unknown> = {};
  for (let k = 0; k < SYMINFO_KEYS.length; k++) {
    const v = given === null ? undefined : given[SYMINFO_KEYS[k]];
    out[SYMINFO_KEYS[k]] = v === undefined ? null : v;
  }
  return freeze(out) as Syminfo;
}
const NO_SYMINFO = syminfoOf(null);
let curInfo: Syminfo = NO_SYMINFO;

// Every entry point first: a terminated run skips `finally`.
function enter() {
  curInfo = NO_SYMINFO;
  cur = -1;
  inSetup = false;
  inNext = false;
  at = null;
  drawing = null;
}

// An immutable handle: the primitive's state lives in wasm, committed and restored there.
class Prim {
  h: number;
  cross: boolean;
  constructor(h: number, cross: boolean) {
    this.h = h;
    this.cross = cross;
  }
  next(x: number, y: number = NaN): any {
    const v = ta_wasm.prim_next(cur, this.h, x, y);
    return this.cross ? v === 1 : v;
  }
}

function prim(name: string, kind: number, length: number, cross = false): Prim {
  if (!inSetup) throw new Err(`ta.${name} in setup only`);
  const h = ta_wasm.prim_new(cur, kind, length);
  if (h < 0) throw new RangeErr(`ta.${name}: length 1..100000, at most 4096 per instance and 32 MiB across the script's instances`);
  return new Prim(h, cross);
}

export const ta = {
  sma: (n: number): Prim => prim("sma", 0, n),
  ema: (n: number): Prim => prim("ema", 1, n),
  rma: (n: number): Prim => prim("rma", 2, n),
  rsi: (n: number): Prim => prim("rsi", 3, n),
  change: (n: number = 1): Prim => prim("change", 4, n),
  crossUp: (): Prim => prim("crossUp", 5, 0, true),
  crossDown: (): Prim => prim("crossDown", 6, 0, true),
};

const NEAR = 1e-10;
const eq = (a: number, b: number) => a === b || abs(a - b) <= NEAR;

type Pattern = { prefix: string; suffix: string; percent: boolean; minInt: number; group: number; minFrac: number; maxFrac: number; point: boolean };

// A subset of Java's DecimalFormat: `# 0 . , %` and spaces; `%` and spaces only around the number. A `.` with no digits after
// it keeps the point (`"."` gives `1235.`).
function parsePattern(what: string, p: string): Pattern {
  const m = /^([ %]*)([#0,]*)(?:\.([0#]*))?([ %]*)$/.exec(p);
  if (m === null) throw new RangeErr(`${what}: pattern ${p} is not made of # 0 . , % and spaces`);
  const ints = m[2];
  const fracs = m[3] ?? "";
  if (fracs.length > 20) throw new RangeErr(`${what}: pattern ${p} has more than 20 decimals`);
  const comma = ints.lastIndexOf(",");
  return {
    prefix: m[1],
    suffix: m[4],
    percent: (m[1] + m[4]).indexOf("%") >= 0,
    minInt: ints.split("0").length - 1,
    group: comma < 0 ? 0 : ints.length - comma - 1,
    minFrac: fracs.split("0").length - 1,
    maxFrac: fracs.length,
    point: m[3] === "",
  };
}

// `str.tostring(x, "")`: grouped by thousands, the shortest decimals (1234.5 gives `1,234.5`).
const GROUPED: Pattern = { prefix: "", suffix: "", percent: false, minInt: 1, group: 3, minFrac: 0, maxFrac: 10, point: false };

// `v` >= 0 to `p` places as digit strings, on `v`'s exact binary value. `even` breaks an exact tie to the even digit, else up.
function digits(v: number, p: number, even: boolean): [string, string] {
  if (v >= 1e21) return [BigInt(v).toString(), "0".repeat(p)];
  const full = v.toFixed(p + 30);
  const dot = full.indexOf(".");
  let head = full.slice(0, dot) + full.slice(dot + 1, dot + 1 + p);
  const tail = full.slice(dot + 1 + p);
  const half = tail.charCodeAt(0) - 48;
  const up = half > 5 || (half === 5 && (/[1-9]/.test(tail.slice(1)) || !even || (head.charCodeAt(head.length - 1) & 1) === 1));
  let n = BigInt(head);
  if (up) n += 1n;
  head = n.toString().padStart(p + 1, "0");
  return [head.slice(0, head.length - p), head.slice(head.length - p)];
}

function patterned(x: number, pat: Pattern, even: boolean): string {
  if (x !== x) return "NaN";
  if (!finite(x)) return x < 0 ? "-Infinity" : "Infinity";
  let [ip, fp] = digits(pat.percent ? abs(x) * 100 : abs(x), pat.maxFrac, even);
  const nonzero = /[1-9]/.test(ip + fp);
  let end = fp.length;
  while (end > pat.minFrac && fp.charCodeAt(end - 1) === 48) end--;
  fp = fp.slice(0, end);
  ip = ip.replace(/^0+(?=.)/, "").padStart(pat.minInt, "0");
  if (pat.group > 0) ip = ip.replace(new RegExp(`\\B(?=(\\d{${pat.group}})+$)`, "g"), ",");
  return (x < 0 && nonzero ? "-" : "") + pat.prefix + ip + (fp === "" ? (pat.point ? "." : "") : "." + fp) + pat.suffix;
}

// The default: the shortest form, at most 10 decimals (`E` for 1e21 and up).
function shortest(x: number): string {
  if (x !== x) return "NaN";
  if (!finite(x)) return x < 0 ? "-Infinity" : "Infinity";
  const v = abs(x);
  if (v >= 1e21) return (x < 0 ? "-" : "") + Str(v).replace("e+", "E");
  let s = Str(v);
  const dot = s.indexOf(".");
  if (s.indexOf("e") >= 0 || (dot >= 0 && s.length - dot - 1 > 10)) s = v.toFixed(10).replace(/\.?0+$/, "");
  return (x < 0 && s !== "0" ? "-" : "") + s;
}

const VOLUME = [[1e12, "T"], [1e9, "B"], [1e6, "M"], [1e3, "K"]] as const;

// `format.mintick`'s digits: the tick's decimals (0.25 gives 2).
function tickDigits(tick: number): number {
  if (!(tick > 0 && finite(tick))) throw new RangeErr(`series.tostring: mintick ${tick} is not a positive number`);
  const s = shortest(tick);
  const dot = s.indexOf(".");
  return dot < 0 ? 0 : s.length - dot - 1;
}

// A pattern rounds half up on the magnitude, as `str.tostring` does; `str.format` rounds half even.
// `"mintick"` and `"percent"` pad to `mintick`'s decimals: the script's own, else the chart symbol's, else SPY's 0.01;
// `"percent"` is not multiplied.
function tostring(x: number | boolean, format?: string, mintick: number = curInfo.mintick ?? 0.01): string {
  const what = "series.tostring";
  if (typeof x === "boolean") return Str(x);
  if (typeof x !== "number") throw new TypeErr(`${what}: ${typeof x} is not a number`);
  if (format === undefined) return shortest(x);
  if (format === "") return patterned(x, GROUPED, false);
  if (format === "mintick" || format === "percent") {
    const d = tickDigits(mintick);
    const n = patterned(x, parsePattern(what, d === 0 ? "0" : "0." + "0".repeat(d)), false);
    return format === "percent" && x === x ? n + "%" : n;
  }
  if (format === "volume") {
    for (let i = 0; i < VOLUME.length; i++) {
      if (abs(x) >= VOLUME[i][0]) return patterned(x / VOLUME[i][0], parsePattern(what, "#.###"), false) + VOLUME[i][1];
    }
    return patterned(x, parsePattern(what, "#"), false);
  }
  return patterned(x, parsePattern(what, format), false);
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const BEFORE = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

// `{n,date,<pattern>}` and `{n,time,<pattern>}` over a time (UTC milliseconds), always in UTC, US English: a subset of
// Java's SimpleDateFormat, `yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a`, other letters refused,
// `'…'` quoted text. `w` is the US week of the year: weeks start Sunday, and the week holding January 1 is week 1.
function stamp(what: string, ms: number, p: string): string {
  if (!finite(ms)) throw new RangeErr(`${what}: ${ms} is not a time`);
  const days = floor(ms / 86400000);
  const rem = ms - days * 86400000;
  const z = days + 719468;
  const era = floor(z / 146097);
  const doe = z - era * 146097;
  const yoe = floor((doe - floor(doe / 1460) + floor(doe / 36524) - floor(doe / 146096)) / 365);
  const doy = doe - (365 * yoe + floor(yoe / 4) - floor(yoe / 100));
  const mp = floor((5 * doy + 2) / 153);
  const d = doy - floor((153 * mp + 2) / 5) + 1;
  const m = mp < 10 ? mp + 3 : mp - 9;
  const y = yoe + era * 400 + (m <= 2 ? 1 : 0);
  const leap = y % 4 === 0 && (y % 100 !== 0 || y % 400 === 0);
  const yday = BEFORE[m - 1] + d + (m > 2 && leap ? 1 : 0);
  const dow = (((days + 4) % 7) + 7) % 7;
  const week = yday + 6 - dow > (leap ? 366 : 365) ? 1 : floor((yday - 1 + ((dow - yday + 1) % 7 + 7) % 7) / 7) + 1;
  const hour = floor(rem / 3600000);
  const fields: Record<string, number> = { y, M: m, d, D: yday, w: week, H: hour, h: hour % 12 === 0 ? 12 : hour % 12, m: floor(rem / 60000) % 60, s: floor(rem / 1000) % 60, S: rem % 1000 };
  let out = "";
  for (let i = 0; i < p.length; ) {
    const c = p[i];
    if (c === "'" && p[i + 1] === "'") {
      out += "'";
      i += 2;
    } else if (c === "'") {
      for (i++; ; i++) {
        if (i >= p.length) throw new RangeErr(`${what}: pattern ${p} has an unclosed quote`);
        if (p[i] !== "'") out += p[i];
        else if (p[i + 1] === "'") out += "'", i++;
        else break;
      }
      i++;
    } else if (/[A-Za-z]/.test(c)) {
      let n = 1;
      while (p[i + n] === c) n++;
      if (c === "E" ? n < 3 || n > 4 : c === "a" ? n !== 1 : c === "M" ? n > 4 : c === "y" ? n < 2 || n > 4 : c === "S" ? n !== 3 : c === "D" ? n > 3 : fields[c] === undefined || n > 2) {
        throw new RangeErr(`${what}: pattern ${p} has ${c.repeat(n)}, outside yyyy yyy yy MMMM MMM MM M dd d D EEEE EEE w HH H hh h mm m ss s SSS a`);
      }
      if (c === "E") out += n === 3 ? DAYS[dow].slice(0, 3) : DAYS[dow];
      else if (c === "a") out += hour < 12 ? "AM" : "PM";
      else if (c === "M" && n >= 3) out += n === 3 ? MONTHS[m - 1].slice(0, 3) : MONTHS[m - 1];
      else out += Str(c === "y" && n === 2 ? y % 100 : fields[c]).padStart(n, "0");
      i += n;
    } else {
      out += c;
      i++;
    }
  }
  return out;
}

function format(template: string, ...args: (number | string | boolean)[]): string {
  return template.replace(/\{([^{}]*)\}/g, (all: string, inner: string) => {
    const m = /^(\d+)(?:,(number|date|time)(?:,(.*))?)?$/.exec(inner);
    if (m === null) throw new RangeErr(`series.format: ${all} is not {n}, {n,number,pattern}, {n,date[,pattern]} or {n,time[,pattern]}`);
    const n = +m[1];
    if (n >= args.length) throw new RangeErr(`series.format: ${all} has no argument ${n}`);
    const a = args[n];
    if (m[2] !== undefined) {
      if (typeof a !== "number") throw new TypeErr(`series.format: ${all} needs a number`);
      if (m[2] === "number") {
        if (m[3] === undefined) throw new RangeErr(`series.format: ${all} needs a pattern`);
        return patterned(a, parsePattern("series.format", m[3]), true);
      }
      return stamp("series.format", a, m[3] ?? (m[2] === "date" ? "MMM d, yyyy" : "h:mm:ss a"));
    }
    return typeof a === "number" ? shortest(a) : Str(a);
  });
}

function roundTo(x: number, precision?: number): number {
  if (precision === undefined) return x < 0 ? -round(-x) : round(x);
  if (!(integer(precision) && precision >= 0 && precision <= 20)) throw new RangeErr(`series.round: precision ${precision} outside 0..20`);
  const f = 10 ** precision;
  if (abs(x) * f >= 2 ** 52) return x;
  return x < 0 ? -round(-x * f) / f : round(x * f) / f;
}

// Comparison operators and helpers: within 1e-10 is equal; na is NaN.
export const series = {
  eq,
  ne: (a: number, b: number) => !eq(a, b),
  gt: (a: number, b: number) => a > b && abs(a - b) > NEAR,
  ge: (a: number, b: number) => a > b || eq(a, b),
  lt: (a: number, b: number) => a < b && abs(a - b) > NEAR,
  le: (a: number, b: number) => a < b || eq(a, b),
  round: roundTo,
  tostring,
  format,
  nz: (x: number, y: number = 0) => (x !== x ? y : x),
  na: (x: number) => x !== x,
  // `fixnan`: `prev` is the last non-na value, kept by the caller in state (`s.last = series.fixnan(x, s.last)`, NaN at first).
  fixnan: (x: number, prev: number) => (x !== x ? prev : x),
};

function plainClone(v: any): any {
  if (typeof v === "function" || typeof v === "symbol") throw new TypeErr("state holds a " + typeof v);
  if (typeof v !== "object" || v === null || v instanceof Prim || v instanceof Mark || v instanceof Table) return v;
  if (isArray(v)) {
    const a = [];
    for (let i = 0; i < v.length; i++) a[i] = plainClone(v[i]);
    return a;
  }
  if (getPrototypeOf(v) !== ObjectPrototype) throw new TypeErr("state holds a class instance");
  const o: any = {};
  const ks = keys(v);
  for (let i = 0; i < ks.length; i++) o[ks[i]] = plainClone(v[ks[i]]);
  return o;
}

// Drawings and tables: frozen records in maps beside the plain state, committed and restored with it. A record keeps its x as
// written, in its `xloc`; `drawn` resolves a bar index to its bar's time.
type Xloc = "bar_index" | "bar_time";
type LineRec = Readonly<{ x1: number; y1: number; x2: number; y2: number; xloc: Xloc; extend: string; color: string; width: number; style: string }>;
type LabelRec = Readonly<{ x: number; y: number; xloc: Xloc; yloc: string; text: string; color: string; style: string; textcolor: string; size: string; textalign: string; tooltip: string | null }>;
type BoxRec = Readonly<{
  left: number;
  top: number;
  right: number;
  bottom: number;
  xloc: Xloc;
  extend: string;
  border_color: string | null;
  border_width: number;
  border_style: string;
  bg: string | null;
  text: string;
  text_color: string;
  text_size: string;
  text_halign: string;
  text_valign: string;
}>;
type Point = Readonly<{ x: number; y: number }>;
type PolylineRec = Readonly<{ points: readonly Point[]; xloc: Xloc; curved: boolean; closed: boolean; line_color: string | null; fill_color: string | null; line_style: string; line_width: number }>;
type CellRec = Readonly<{ text: string; color: string; bg: string | null; halign: string; size: string }>;
// `cells` is keyed `row * 20 + column`; a commit or restore copies it, never the cell records.
type TableRec = Readonly<{ id: number; position: string; columns: number; rows: number; bg: string | null; frame: string | null; frame_width: number; border: string | null; cells: Map<number, CellRec> }>;
// A card is held by position, beside the tables; the bars panel is one a binding. Their figures are numbers with a unit, which the
// window formats.
type CardRec = Readonly<{
  position: string;
  pill: Readonly<{ text: string; tone: string }> | null;
  caption: string;
  estimate: boolean;
  values: readonly Readonly<{ label: string; value: number; unit: string; signed: boolean }>[];
}>;
type BarsRec = Readonly<{ caption: string; unit: string; signed: boolean; estimate: boolean; categories: readonly Readonly<{ label: string; sub: string; value: number }>[] }>;
type Kind = "lines" | "labels" | "boxes" | "polylines";
type Draw = {
  lines: Map<number, LineRec>;
  labels: Map<number, LabelRec>;
  boxes: Map<number, BoxRec>;
  polylines: Map<number, PolylineRec>;
  tables: Map<string, TableRec>;
  cards: Map<string, CardRec>;
  bars: BarsRec | null;
  next: number;
};
type Caps = Readonly<Record<Kind, number>>;

const KINDS: Kind[] = ["lines", "labels", "boxes", "polylines"];
const NOUN: Record<Kind, string> = { lines: "line", labels: "label", boxes: "box", polylines: "polyline" };
const POSITIONS = ["top_left", "top_center", "top_right", "middle_left", "middle_center", "middle_right", "bottom_left", "bottom_center", "bottom_right"];
const DASHES = ["solid", "dashed", "dotted"];
const LINE_STYLES = ["solid", "dashed", "dotted", "arrow_left", "arrow_right", "arrow_both"];
const EXTENDS = ["none", "left", "right", "both"];
const XLOCS = ["bar_index", "bar_time"];
const YLOCS = ["price", "abovebar", "belowbar"];
// `label.style_*` without the prefix.
const LABEL_STYLES = [
  "none",
  "xcross",
  "cross",
  "triangleup",
  "triangledown",
  "flag",
  "circle",
  "arrowup",
  "arrowdown",
  "label_up",
  "label_down",
  "label_left",
  "label_right",
  "label_lower_left",
  "label_lower_right",
  "label_upper_left",
  "label_upper_right",
  "label_center",
  "square",
  "diamond",
  "text_outline",
];
const UNITS = ["price", "usd", "shares", "contracts", "ratio", "percent", "count"];
const TONES = ["positive", "negative", "neutral"];
const HALIGNS = ["left", "center", "right"];
const VALIGNS = ["top", "center", "bottom"];
const SIZES = ["tiny", "small", "normal", "large", "huge"];
const TEXT_SIZES = ["auto", ...SIZES];
// A kind's oldest are deleted down to its cap only once a new one passes the cap by this many (5 lines held up to 10,
// 100 polylines up to 105).
const SLACK = 5;
// The reach for `xloc.bar_index`: 500 bars ahead, 10,000 back.
const AHEAD = 500;
const BACK = 10000;

function emptyDraw(): Draw {
  return { lines: new MapCtor(), labels: new MapCtor(), boxes: new MapCtor(), polylines: new MapCtor(), tables: new MapCtor(), cards: new MapCtor(), bars: null, next: 0 };
}

function copyMap<K, V>(m: Map<K, V>, f: (v: V) => V): Map<K, V> {
  const c = new MapCtor<K, V>();
  apply(mapForEach, m, [(v: V, k: K) => apply(mapSet, c, [k, f(v)])]);
  return c;
}

const same = <V>(v: V) => v;

function copyDraw(d: Draw): Draw {
  return {
    lines: copyMap(d.lines, same),
    labels: copyMap(d.labels, same),
    boxes: copyMap(d.boxes, same),
    polylines: copyMap(d.polylines, same),
    tables: copyMap(d.tables, (t) => freeze({ ...t, cells: copyMap(t.cells, same) })),
    cards: copyMap(d.cards, same),
    bars: d.bars,
    next: d.next,
  };
}

function draws(what: string): Inst {
  if (!inNext || drawing === null) throw new Err(`${what} in next only`);
  return drawing;
}

function touched(inst: Inst) {
  inst.drawVer++;
  inst.drawOps = true;
}

function hexWord(what: string, c: unknown): string {
  const lower: string = typeof c === "string" ? apply(strLower, c, []) : "";
  let ok = (lower.length === 7 || lower.length === 9) && lower[0] === "#";
  for (let i = 1; ok && i < lower.length; i++) ok = (lower[i] >= "0" && lower[i] <= "9") || (lower[i] >= "a" && lower[i] <= "f");
  if (!ok) throw new TypeErr(`${what}: colour ${c} is not #rrggbb or #rrggbbaa`);
  return lower;
}

function optHex(what: string, c: unknown): string | null {
  return c === undefined || c === null ? null : hexWord(what, c);
}

function word(what: string, kind: string, w: unknown, words: string[]): string {
  for (let i = 0; i < words.length; i++) if (w === words[i]) return w;
  throw new RangeErr(`${what}: unknown ${kind} ${Str(w)}`);
}

function coord(what: string, name: string, x: unknown): number {
  if (typeof x !== "number" || !finite(x)) throw new RangeErr(`${what}: ${name} ${x} is not finite`);
  return x;
}

// A price, NaN (na) drawing nothing.
function price(what: string, name: string, y: unknown): number {
  return y === y ? coord(what, name, y) : (y as number);
}

// An x in `xloc`: a bar index within reach of bar `index`, or a time.
function xOf(what: string, name: string, x: unknown, xloc: string, index: number): number {
  if (xloc === "bar_time") return coord(what, name, x);
  if (!integer(x)) throw new RangeErr(`${what}: ${name} ${Str(x)} is not a bar index`);
  if ((x as number) > index + AHEAD) throw new RangeErr(`${what}: ${name} ${x} is more than ${AHEAD} bars past bar ${index}`);
  if ((x as number) < index - BACK) throw new RangeErr(`${what}: ${name} ${x} is more than ${BACK} bars before bar ${index}`);
  return x as number;
}

function width(what: string, name: string, w: unknown): number {
  if (!(integer(w) && (w as number) >= 1 && (w as number) <= 4)) throw new RangeErr(`${what}: ${name} ${Str(w)} outside 1..4`);
  return w as number;
}

// The one string limit: 40960 UTF-16 units, which `.length` counts as `str.length` does.
function textOf(what: string, t: unknown): string {
  const s = Str(t);
  if (s.length > 40960) throw new RangeErr(`${what}: String is too long (${s.length}), max allowed length is 40960.`);
  return s;
}

// `o`'s fields over `was` (or the defaults): each written field checked, an x also when `xloc` is written. `index` the bar the
// call runs on.
type Fields = { o: any; was: any; what: string; index: number };
const field = (f: Fields, k: string, d: unknown) => (f.o[k] === undefined ? (f.was ? f.was[k] : d) : f.o[k]);
function xs(f: Fields, names: string[]): Record<string, number> & { xloc: Xloc } {
  const xloc = word(f.what, "xloc", field(f, "xloc", "bar_index"), XLOCS) as Xloc;
  const out: any = { xloc };
  for (let i = 0; i < names.length; i++) {
    const k = names[i];
    const v = field(f, k, undefined);
    out[k] = f.was && f.o[k] === undefined && f.o.xloc === undefined ? v : xOf(f.what, k, v, xloc, f.index);
  }
  return out;
}

function lineRec(f: Fields): LineRec {
  const x = xs(f, ["x1", "x2"]);
  return freeze({
    x1: x.x1,
    y1: price(f.what, "y1", field(f, "y1", undefined)),
    x2: x.x2,
    y2: price(f.what, "y2", field(f, "y2", undefined)),
    xloc: x.xloc,
    extend: word(f.what, "extend", field(f, "extend", "none"), EXTENDS),
    color: hexWord(f.what, field(f, "color", "#2962ff")),
    width: width(f.what, "width", field(f, "width", 1)),
    style: word(f.what, "style", field(f, "style", "solid"), LINE_STYLES),
  });
}

// Label defaults: a blue `label_down` bubble, white text at `normal` size.
function labelRec(f: Fields): LabelRec {
  const x = xs(f, ["x"]);
  const tip = field(f, "tooltip", null);
  return freeze({
    x: x.x,
    y: price(f.what, "y", field(f, "y", undefined)),
    xloc: x.xloc,
    yloc: word(f.what, "yloc", field(f, "yloc", "price"), YLOCS),
    text: textOf(f.what, field(f, "text", "")),
    color: hexWord(f.what, field(f, "color", "#2962ff")),
    style: word(f.what, "style", field(f, "style", "label_down"), LABEL_STYLES),
    textcolor: hexWord(f.what, field(f, "textcolor", "#ffffff")),
    size: word(f.what, "size", field(f, "size", "normal"), TEXT_SIZES),
    textalign: word(f.what, "textalign", field(f, "textalign", "center"), HALIGNS),
    tooltip: tip === null ? null : textOf(f.what, tip),
  });
}

function boxRec(f: Fields): BoxRec {
  const x = xs(f, ["left", "right"]);
  return freeze({
    left: x.left,
    top: price(f.what, "top", field(f, "top", undefined)),
    right: x.right,
    bottom: price(f.what, "bottom", field(f, "bottom", undefined)),
    xloc: x.xloc,
    extend: word(f.what, "extend", field(f, "extend", "none"), EXTENDS),
    border_color: optHex(f.what, field(f, "border_color", "#2962ff")),
    border_width: width(f.what, "border_width", field(f, "border_width", 1)),
    border_style: word(f.what, "border_style", field(f, "border_style", "solid"), DASHES),
    bg: optHex(f.what, field(f, "bg", "#2962ff")),
    text: textOf(f.what, field(f, "text", "")),
    text_color: hexWord(f.what, field(f, "text_color", "#000000")),
    text_size: word(f.what, "text_size", field(f, "text_size", "auto"), TEXT_SIZES),
    text_halign: word(f.what, "text_halign", field(f, "text_halign", "center"), HALIGNS),
    text_valign: word(f.what, "text_valign", field(f, "text_valign", "center"), VALIGNS),
  });
}

function polylineRec(f: Fields): PolylineRec {
  const xloc = word(f.what, "xloc", field(f, "xloc", "bar_index"), XLOCS) as Xloc;
  const given = f.o.points;
  if (!isArray(given)) throw new TypeErr(`${f.what}: points is not an array`);
  if (given.length > 10000) throw new RangeErr(`${f.what}: more than 10000 points`);
  const points: Point[] = [];
  for (let i = 0; i < given.length; i++) {
    const p = given[i] ?? {};
    points[i] = freeze({ x: xOf(f.what, `points[${i}].x`, p.x, xloc, f.index), y: price(f.what, `points[${i}].y`, p.y) });
  }
  return freeze({
    points: freeze(points),
    xloc,
    curved: field(f, "curved", false) === true,
    closed: field(f, "closed", false) === true,
    line_color: optHex(f.what, field(f, "line_color", "#2962ff")),
    fill_color: optHex(f.what, field(f, "fill_color", null)),
    line_style: word(f.what, "line_style", field(f, "line_style", "solid"), DASHES),
    line_width: width(f.what, "line_width", field(f, "line_width", 1)),
  });
}

const RECS: Record<Kind, (f: Fields) => any> = { lines: lineRec, labels: labelRec, boxes: boxRec, polylines: polylineRec };

/** A drawing's handle: its id, resolved against the running instance's drawings of its kind. */
class Mark {
  id: number;
  kind: Kind;
  constructor(id: number, kind: Kind) {
    this.id = id;
    this.kind = kind;
    freeze(this);
  }
  get(): any {
    return apply(mapGet, draws(`${NOUN[this.kind]}.get`).draw[this.kind], [this.id]) ?? null;
  }
  delete() {
    const inst = draws(`${NOUN[this.kind]}.delete`);
    if (apply(mapDelete, inst.draw[this.kind], [this.id])) touched(inst);
  }
}

/** A line's, label's or box's handle: `set` writes the fields given over the held record. */
class Settable extends Mark {
  set(o: any) {
    const what = `${NOUN[this.kind]}.set`;
    const inst = draws(what);
    const m = inst.draw[this.kind];
    const was = apply(mapGet, m, [this.id]);
    if (!was) return;
    apply(mapSet, m, [this.id, RECS[this.kind]({ o: o ?? {}, was, what, index: inst.index })]);
    touched(inst);
  }
}

function tableOf(inst: Inst, id: number): TableRec | null {
  let found: TableRec | null = null;
  apply(mapForEach, inst.draw.tables, [(t: TableRec) => (t.id === id ? (found = t) : null)]);
  return found;
}

/** A table's handle, as [`Mark`]'s. */
class Table {
  id: number;
  constructor(id: number) {
    this.id = id;
    freeze(this);
  }
  cell(column: number, row: number, o: { text: unknown; color?: string; bg?: string | null; halign?: string; size?: string }) {
    const what = "table.cell";
    const inst = draws(what);
    const t = tableOf(inst, this.id);
    if (!t) return;
    if (!(integer(column) && column >= 0 && column < t.columns)) throw new RangeErr(`${what}: column ${column} outside 0..${t.columns - 1}`);
    if (!(integer(row) && row >= 0 && row < t.rows)) throw new RangeErr(`${what}: row ${row} outside 0..${t.rows - 1}`);
    o = o ?? { text: "" };
    const text = textOf(what, o.text);
    const cell = freeze({
      text,
      color: hexWord(what, o.color === undefined ? "#363a45" : o.color),
      bg: optHex(what, o.bg),
      halign: word(what, "halign", o.halign === undefined ? "center" : o.halign, HALIGNS),
      size: word(what, "size", o.size === undefined ? "normal" : o.size, SIZES),
    });
    apply(mapSet, t.cells, [row * 20 + column, cell]);
    touched(inst);
  }
  clear() {
    const inst = draws("table.clear");
    const t = tableOf(inst, this.id);
    if (!t) return;
    apply(mapSet, inst.draw.tables, [t.position, freeze({ ...t, cells: new MapCtor() })]);
    touched(inst);
  }
  delete() {
    const inst = draws("table.delete");
    const t = tableOf(inst, this.id);
    if (!t) return;
    apply(mapDelete, inst.draw.tables, [t.position]);
    touched(inst);
  }
}

// A new drawing of `kind`, the oldest of its kind deleted down to the cap once past it by `SLACK`.
function made(kind: Kind, o: unknown): number {
  const what = `${NOUN[kind]}.new`;
  const inst = draws(what);
  const rec = RECS[kind]({ o: o ?? {}, was: null, what, index: inst.index });
  const m = inst.draw[kind];
  const id = inst.draw.next++;
  apply(mapSet, m, [id, rec]);
  const cap = inst.caps[kind];
  if (apply(mapSize, m, []) > cap + SLACK) {
    while (apply(mapSize, m, []) > cap) apply(mapDelete, m, [apply(mapIterNext, apply(mapKeys, m, []), []).value]);
  }
  touched(inst);
  return id;
}

export const line = { new: (o: unknown) => new Settable(made("lines", o), "lines") };
export const label = { new: (o: unknown) => new Settable(made("labels", o), "labels") };
export const box = { new: (o: unknown) => new Settable(made("boxes", o), "boxes") };
export const polyline = { new: (o: unknown) => new Mark(made("polylines", o), "polylines") };

export const table = {
  new(position: string, columns: number, rows: number, o: { bg?: string | null; frame?: string | null; frame_width?: number; border?: string | null } = {}): Table {
    const what = "table.new";
    const inst = draws(what);
    word(what, "position", position, POSITIONS);
    if (!(integer(columns) && columns >= 1 && columns <= 20)) throw new RangeErr(`${what}: columns ${columns} outside 1..20`);
    if (!(integer(rows) && rows >= 1 && rows <= 100)) throw new RangeErr(`${what}: rows ${rows} outside 1..100`);
    o = o ?? {};
    const frameWidth = o.frame_width === undefined ? 0 : o.frame_width;
    if (!(integer(frameWidth) && frameWidth >= 0)) throw new RangeErr(`${what}: frame_width ${Str(frameWidth)} is not a whole number from 0`);
    const id = inst.draw.next++;
    const t: TableRec = freeze({ id, position, columns, rows, bg: optHex(what, o.bg), frame: optHex(what, o.frame), frame_width: frameWidth, border: optHex(what, o.border), cells: new MapCtor() });
    apply(mapDelete, inst.draw.cards, [position]);
    apply(mapSet, inst.draw.tables, [position, t]);
    touched(inst);
    return new Table(id);
  },
};

function flag(what: string, name: string, b: unknown): boolean {
  if (b === undefined) return false;
  if (typeof b !== "boolean") throw new TypeErr(`${what}: ${name} is true or false`);
  return b;
}

// `t` a string of `min` to `max` UTF-16 units.
function short(what: string, name: string, t: unknown, min: number, max: number): string {
  if (typeof t !== "string") throw new TypeErr(`${what}: ${name} is not text`);
  if (t.length < min || t.length > max) throw new RangeErr(`${what}: ${name} is ${min} to ${max} characters, not ${t.length}`);
  return t;
}

function listOf(what: string, name: string, l: unknown, max: number): any[] {
  if (!isArray(l)) throw new TypeErr(`${what}: ${name} is not an array`);
  if (l.length < 1 || l.length > max) throw new RangeErr(`${what}: ${name} holds 1 to ${max}, not ${l.length}`);
  return l;
}

function figure(what: string, name: string, v: unknown): number {
  if (typeof v !== "number") throw new TypeErr(`${what}: ${name} is not a number`);
  return v;
}

function specOf(what: string, c: unknown): any {
  if (typeof c !== "object" || c === null || isArray(c)) throw new TypeErr(`${what}: the spec is not an object`);
  return c;
}

export function card(position: string, c: unknown): void {
  const what = "card";
  const inst = draws(what);
  word(what, "position", position, POSITIONS);
  if (c === null) {
    if (apply(mapDelete, inst.draw.cards, [position])) touched(inst);
    return;
  }
  const o = specOf(what, c);
  const given = listOf(what, "values", o.values, 12);
  const values = [];
  for (let i = 0; i < given.length; i++) {
    const v = specOf(what, given[i]);
    const at = `values[${i}]`;
    values.push(
      freeze({
        label: short(what, `${at}.label`, v.label, 1, 64),
        value: figure(what, `${at}.value`, v.value),
        unit: word(what, "unit", v.unit, UNITS),
        signed: flag(what, `${at}.signed`, v.signed),
      }),
    );
  }
  let pill = null;
  if (o.pill !== undefined && o.pill !== null) {
    const p = specOf(what, o.pill);
    pill = freeze({ text: short(what, "pill.text", p.text, 1, 32), tone: word(what, "tone", p.tone, TONES) });
  }
  const rec: CardRec = freeze({
    position,
    pill,
    caption: o.caption === undefined ? "" : short(what, "caption", o.caption, 0, 128),
    estimate: flag(what, "estimate", o.estimate),
    values: freeze(values),
  });
  apply(mapDelete, inst.draw.tables, [position]);
  apply(mapSet, inst.draw.cards, [position, rec]);
  touched(inst);
}

export function bars(b: unknown): void {
  const what = "bars";
  const inst = draws(what);
  if (inst.def.pane !== "own") throw new RangeErr(`${what}: a bars panel draws in a pane of its own: set pane "own"`);
  if (keys(inst.def.plots ?? {}).length > 0) throw new RangeErr(`${what}: a definition with plots cannot draw a bars panel`);
  if (b === null) {
    if (inst.draw.bars !== null) touched(inst);
    inst.draw.bars = null;
    return;
  }
  const o = specOf(what, b);
  const given = listOf(what, "categories", o.categories, 50);
  const categories = [];
  for (let i = 0; i < given.length; i++) {
    const g = specOf(what, given[i]);
    const at = `categories[${i}]`;
    categories.push(
      freeze({
        label: short(what, `${at}.label`, g.label, 1, 32),
        sub: g.sub === undefined ? "" : short(what, `${at}.sub`, g.sub, 0, 32),
        value: figure(what, `${at}.value`, g.value),
      }),
    );
  }
  inst.draw.bars = freeze({
    caption: o.caption === undefined ? "" : short(what, "caption", o.caption, 0, 128),
    unit: word(what, "unit", o.unit, UNITS),
    signed: flag(what, "signed", o.signed),
    estimate: flag(what, "estimate", o.estimate),
    categories: freeze(categories),
  });
  touched(inst);
}

const json = (c: string | null) => (c === null ? "null" : stringify(c));
const num = (x: number) => (finite(x) ? Str(x) : "null");

// A record's x as served: its time, and `off` its bars off the series, positive past the last bar, negative before the first,
// NaN on or between bars. A bar index is its bar's time, else the last (first) bar's time on by the last (first) spacing per
// bar; a time is as written, its `off` that spacing's count. Sets `inst.ahead` on an x past the last bar.
function placeOf(inst: Inst, x: number, xloc: Xloc): [number, number] {
  const times = inst.times;
  const last = times.length - 1;
  if (last < 0) return [xloc === "bar_time" ? x : NaN, NaN];
  const [t0, tl] = [times[0], times[last]];
  const [first, end] = last < 1 ? [NaN, NaN] : [times[1] - t0, tl - times[last - 1]];
  const bars = xloc === "bar_index" ? (x > last ? x - last : x < 0 ? x : NaN) : x > tl ? (x - tl) / end : x < t0 ? (x - t0) / first : NaN;
  if (bars > 0 || (xloc === "bar_time" && x > tl)) inst.ahead = true;
  if (xloc === "bar_time") return [x, bars];
  return [x > last ? tl + bars * end : x < 0 ? t0 + x * first : times[x], bars];
}

// The wire's `drawings`: kinds in this order, each by creation; tables by position, cells by (row, column).
function drawn(inst: Inst): string {
  const d = inst.draw;
  inst.ahead = false;
  // Each x's time; its `off` under `key` in the record's `"off"`, present only when an x lies off the series. The window places
  // an `off` from the bar it counts from, `"first"` or `"last"`, each served while an `off` counts from it.
  let [off, before, past] = ["", false, false];
  const t = (x: number, xloc: Xloc, key: string) => {
    const [time, bars] = placeOf(inst, x, xloc);
    if (finite(bars)) {
      off += `${off ? "," : ""}"${key}":${Str(bars)}`;
      before ||= bars < 0;
      past ||= bars > 0;
    }
    return num(time);
  };
  const offs = () => {
    const o = off ? `,"off":{${off}}` : "";
    off = "";
    return o;
  };
  const each = <V>(m: Map<number, V>, f: (v: V) => string) => {
    let s = "";
    apply(mapForEach, m, [(v: V) => (s += (s ? "," : "") + f(v))]);
    return s;
  };
  let s = '{"lines":[';
  s += each(d.lines, (l) => `{"x1":${t(l.x1, l.xloc, "x1")},"y1":${num(l.y1)},"x2":${t(l.x2, l.xloc, "x2")},"y2":${num(l.y2)},"color":${json(l.color)},"width":${Str(l.width)},"style":${json(l.style)},"extend":${json(l.extend)}${offs()}}`);
  s += '],"labels":[';
  s += each(
    d.labels,
    (l) =>
      `{"x":${t(l.x, l.xloc, "x")},"y":${num(l.y)},"text":${stringify(l.text)},"yloc":${json(l.yloc)},"color":${json(l.color)},"style":${json(l.style)},"textcolor":${json(l.textcolor)},"size":${json(l.size)},"textalign":${json(l.textalign)},"tooltip":${json(l.tooltip)}${offs()}}`,
  );
  s += '],"boxes":[';
  s += each(
    d.boxes,
    (b) =>
      `{"left":${t(b.left, b.xloc, "left")},"top":${num(b.top)},"right":${t(b.right, b.xloc, "right")},"bottom":${num(b.bottom)},"border_color":${json(b.border_color)},"border_width":${Str(b.border_width)},"border_style":${json(b.border_style)},"extend":${json(b.extend)},"bg":${json(b.bg)},"text":${stringify(b.text)},"text_color":${json(b.text_color)},"text_size":${json(b.text_size)},"text_halign":${json(b.text_halign)},"text_valign":${json(b.text_valign)}${offs()}}`,
  );
  s += '],"polylines":[';
  s += each(d.polylines, (p) => {
    let pts = "";
    for (let i = 0; i < p.points.length; i++) pts += `${i ? "," : ""}[${t(p.points[i].x, p.xloc, Str(i))},${num(p.points[i].y)}]`;
    return `{"points":[${pts}],"curved":${Str(p.curved)},"closed":${Str(p.closed)},"line_color":${json(p.line_color)},"fill_color":${json(p.fill_color)},"line_style":${json(p.line_style)},"line_width":${Str(p.line_width)}${offs()}}`;
  });
  s += '],"tables":[';
  let sep = "";
  for (let p = 0; p < POSITIONS.length; p++) {
    const t = apply(mapGet, d.tables, [POSITIONS[p]]) as TableRec | undefined;
    if (!t) continue;
    s += `${sep}{"position":${json(t.position)},"columns":${Str(t.columns)},"rows":${Str(t.rows)},"bg":${json(t.bg)},"frame":${json(t.frame)},"frame_width":${Str(t.frame_width)},"border":${json(t.border)},"cells":[`;
    sep = ",";
    let csep = "";
    for (let r = 0; r < t.rows; r++) {
      for (let c = 0; c < t.columns; c++) {
        const cell = apply(mapGet, t.cells, [r * 20 + c]) as CellRec | undefined;
        if (!cell) continue;
        s += `${csep}{"column":${Str(c)},"row":${Str(r)},"text":${stringify(cell.text)},"color":${json(cell.color)},"bg":${json(cell.bg)},"halign":${json(cell.halign)},"size":${json(cell.size)}}`;
        csep = ",";
      }
    }
    s += "]}";
  }
  s += "]";
  sep = "";
  for (let p = 0; p < POSITIONS.length; p++) {
    const c = apply(mapGet, d.cards, [POSITIONS[p]]) as CardRec | undefined;
    if (!c) continue;
    s += `${sep ? "" : ',"cards":['}${sep}{"position":${json(c.position)},"pill":${c.pill ? `{"text":${stringify(c.pill.text)},"tone":${json(c.pill.tone)}}` : "null"},"caption":${stringify(c.caption)},"estimate":${Str(c.estimate)},"values":[`;
    sep = ",";
    for (let i = 0; i < c.values.length; i++) {
      const v = c.values[i];
      s += `${i ? "," : ""}{"label":${stringify(v.label)},"value":${num(v.value)},"unit":${json(v.unit)},"signed":${Str(v.signed)}}`;
    }
    s += "]}";
  }
  if (sep) s += "]";
  const b = d.bars;
  if (b) {
    s += `,"bars":{"caption":${stringify(b.caption)},"unit":${json(b.unit)},"signed":${Str(b.signed)},"estimate":${Str(b.estimate)},"categories":[`;
    for (let i = 0; i < b.categories.length; i++) {
      const g = b.categories[i];
      s += `${i ? "," : ""}{"label":${stringify(g.label)},"sub":${stringify(g.sub)},"value":${num(g.value)}}`;
    }
    s += "]}";
  }
  const times = inst.times;
  return `${s}${before ? `,"first":${Str(times[0])}` : ""}${past ? `,"last":${Str(times[times.length - 1])}` : ""}}`;
}

type Inst = {
  def: Definition;
  inputs: Inputs;
  data: Data;
  // The bar's feed columns, in the manifest's `feeds()` order.
  row: Float64Array;
  // Per anchor input and per `data` series: its offset in `row`, and its object as of the loaded row.
  anchorAt: number[];
  anchors: Readonly<{ starts: boolean; period_start: number }>[];
  lastAt: number[];
  lasts: Readonly<Record<string, number>>[];
  // Per `data` series: its intrabar count's offset in `row`; where its loaded intrabars start in `pool`, and their array
  // once read.
  countAt: number[];
  intraFrom: number[];
  intra: (readonly Readonly<Record<string, number>>[] | null)[];
  // The loaded row's intrabars, at `intraFrom`.
  pool: Float64Array;
  // Per `data.events` entry: its offset, its `.last` fields after `date`, and its `.last` as of the loaded row.
  eventAt: number[];
  eventFields: string[][];
  events: Readonly<Record<string, number>>[];
  // Per `data.product` entry: its name and offset in `row`, its columns (the host's `columns`), where its loaded rows
  // start in `pool` and their `.rows` once read, and its `.last` as of the loaded row and as of the last close.
  productNames: string[];
  productAt: number[];
  productCols: Cols[];
  productFrom: number[];
  productRows: (readonly ProductRow[] | null)[];
  productLast: ProductRow[];
  productClosed: ProductRow[];
  // A `.forming` was read since the last history.
  repaints: boolean;
  outs: readonly string[];
  // Each output's key in `next`'s return, and its part's (a candle's `open`…) or null.
  paths: readonly (readonly [string, string | null])[];
  // The painted plots' and fills' names, whose slot or computed colour (true) `next` returns under `colors`.
  paints: readonly (readonly [string, boolean])[];
  caps: Caps;
  // Each bar's time by index: a bar index's x served as a time.
  times: number[];
  // The last `drawings` resolved a bar index past the last bar, so a new bar moves it.
  ahead: boolean;
  wasm: number;
  state: any;
  committed: any;
  draw: Draw;
  drawCommitted: Draw;
  // Drawing ops since the last commit, which a restore discards.
  drawOps: boolean;
  // Bumped by every op and by a restore that discards ops; `drawings` answers when it moved.
  drawVer: number;
  drawSent: number;
  // `times.length` as of the last `drawings`.
  drawLen: number;
  dirty: boolean;
  index: number;
  logs: string[];
  syminfo: Syminfo;
};

const insts: Record<number, Inst> = create(null);
let nextId = 0;

function get(id: number): Inst {
  const inst = insts[id];
  if (!inst) throw new Err(`no instance ${id}`);
  return inst;
}

function perBar(name: string) {
  if (!inNext) throw new Err(`inputs.${name} is a per-bar value: read it in next`);
}

const NAN_BAR = freeze({ time: NaN, open: NaN, high: NaN, low: NaN, close: NaN, volume: NaN });

function barAt(row: Float64Array, o: number): Readonly<Record<string, number>> {
  return freeze({ time: row[o], open: row[o + 1], high: row[o + 2], low: row[o + 3], close: row[o + 4], volume: row[o + 5] });
}

function eventAt(fields: string[], row: Float64Array, o: number): Readonly<Record<string, number>> {
  const e: Record<string, number> = { date: row[o] };
  for (let f = 0; f < fields.length; f++) e[fields[f]] = row[o + 1 + f];
  return freeze(e);
}

// A product's served columns, `[name, kind]` in pool order; a row of them, a list a `Float64Array`.
type Cols = readonly (readonly [string, "number" | "bool" | "list"])[];
type ProductRow = Readonly<Record<string, number | boolean | Float64Array | null>>;

// Its every column NaN or null: `.last` before a row is knowable.
function noRow(cols: Cols): ProductRow {
  const r: Record<string, number | null> = {};
  for (let c = 0; c < cols.length; c++) r[cols[c][0]] = cols[c][1] === "number" ? NaN : null;
  return freeze(r);
}

// Where the row at `o` in `pool` ends.
function skipRow(cols: Cols, pool: Float64Array, o: number): number {
  for (let c = 0; c < cols.length; c++) {
    const n = pool[o];
    o += cols[c][1] === "list" && n === n ? 1 + n : 1;
  }
  return o;
}

function rowAt(cols: Cols, pool: Float64Array, o: number): ProductRow {
  const r: Record<string, number | boolean | Float64Array | null> = {};
  for (let c = 0; c < cols.length; c++) {
    const name = cols[c][0];
    const kind = cols[c][1];
    const v = pool[o++];
    if (kind === "number") r[name] = v;
    else if (v !== v) r[name] = null;
    else if (kind === "bool") r[name] = v === 1;
    else {
      const a = new F64(v);
      for (let i = 0; i < v; i++) a[i] = pool[o + i];
      r[name] = a;
      o += v;
    }
  }
  return freeze(r);
}

// `inputs` and `data` once per instance: their accessors read `inst.row`, so a bar allocates nothing
// but an anchor's or a `data` series' new object, or an `.at(k)`, `.forming` or `.intrabars` read.
// A layout entry is `[kind, name]`, a series' `["bars", name, depth, interval, symbol]`, an events entry's
// `["events", name, fields]`, a product entry's `["product", name]`.
function views(inst: Inst, params: Record<string, any>, layout: any[][]) {
  const data: Record<string, any> = {};
  let width = 0;
  for (let k = 0; k < layout.length; k++) {
    const kind = layout[k][0];
    const name = layout[k][1];
    const o = width;
    if (kind === "source") {
      defineProperty(params, name, {
        enumerable: true,
        get() {
          perBar(name);
          return inst.row[o];
        },
      });
      width += 1;
    } else if (kind === "anchor") {
      const j = inst.anchorAt.length;
      inst.anchorAt[j] = o;
      inst.anchors[j] = freeze({ starts: false, period_start: NaN });
      defineProperty(params, name, {
        enumerable: true,
        get() {
          perBar(name);
          return inst.anchors[j];
        },
      });
      width += 2;
    } else if (kind === "events") {
      const fields: string[] = layout[k][2];
      const j = inst.eventAt.length;
      inst.eventAt[j] = o;
      inst.eventFields[j] = fields;
      const none: Record<string, number> = { date: NaN };
      for (let f = 0; f < fields.length; f++) none[fields[f]] = NaN;
      inst.events[j] = freeze(none);
      data[name] = freeze({
        get last() {
          return inst.events[j];
        },
        get changed() {
          return inst.row[o + fields.length + 1] === 1;
        },
      });
      width += fields.length + 2;
    } else if (kind === "product") {
      const j = inst.productAt.length;
      inst.productNames[j] = name;
      inst.productAt[j] = o;
      inst.productCols[j] = [];
      inst.productFrom[j] = 0;
      inst.productRows[j] = null;
      inst.productLast[j] = inst.productClosed[j] = noRow([]);
      data[name] = freeze({
        get last() {
          return inst.productLast[j];
        },
        get changed() {
          return inst.row[o + 1] > 0;
        },
        get rows() {
          let a = inst.productRows[j];
          if (a === null) {
            const cols = inst.productCols[j];
            const n = inst.row[o];
            const held = inst.row[o + 1];
            const rows: ProductRow[] = [];
            let at = inst.productFrom[j];
            for (let i = 0; i < held; i++) {
              if (i >= held - n) rows[i - (held - n)] = rowAt(cols, inst.pool, at);
              at = skipRow(cols, inst.pool, at);
            }
            a = inst.productRows[j] = freeze(rows);
          }
          return a;
        },
      });
      width += 3;
    } else {
      const depth: number = layout[k][2];
      const what = (layout[k][3] ?? "the chart's interval") + (layout[k][4] == null ? "" : ` of ${layout[k][4]}`);
      const formingAt = o + 7 + 6 * (depth - 1);
      const countAt = formingAt + 7;
      const j = inst.lastAt.length;
      inst.lastAt[j] = o;
      inst.lasts[j] = NAN_BAR;
      inst.countAt[j] = countAt;
      inst.intraFrom[j] = 0;
      inst.intra[j] = null;
      // A finer series serves only `.intrabars`.
      const coarse = (read: string) => {
        if (inst.row[countAt] === inst.row[countAt]) throw new Err(`data.${name}.${read}: ${what} is finer than the interval it computes on: read data.${name}.intrabars`);
      };
      data[name] = freeze({
        get last() {
          coarse("last");
          return inst.lasts[j];
        },
        get changed() {
          coarse("changed");
          return inst.row[o + 6] === 1;
        },
        at(k: number) {
          coarse(`at(${k})`);
          if (!(integer(k) && k >= 0 && k < depth)) throw new RangeErr(`data.${name}.at(${k}): k outside 0..${depth - 1}; data.bars({ depth }) reaches further`);
          return k === 0 ? inst.lasts[j] : barAt(inst.row, o + 7 + 6 * (k - 1));
        },
        get forming() {
          coarse("forming");
          if (inst.row[formingAt + 6] !== 1) throw new Err(`data.${name}.forming: the chart's bars do not nest in ${what}`);
          inst.repaints = true;
          return barAt(inst.row, formingAt);
        },
        get intrabars() {
          const n = inst.row[countAt];
          if (n !== n) throw new Err(`data.${name}.intrabars: ${what} is not finer than the interval it computes on`);
          let a = inst.intra[j];
          if (a === null) {
            const bars: Readonly<Record<string, number>>[] = [];
            for (let i = 0; i < n; i++) bars[i] = barAt(inst.pool, inst.intraFrom[j] + 6 * i);
            a = inst.intra[j] = freeze(bars);
          }
          return a;
        },
      });
      width += 15 + 6 * (depth - 1);
    }
  }
  inst.inputs = freeze(params);
  inst.data = freeze(data);
  inst.row = new F64(width);
}

// A stored anchor, `last` or event keeps its values: one whose values moved gets a new object. The row's intrabars start
// at `at` in `pool`; answers where the next row's start.
function load(inst: Inst, pool: Float64Array, at: number): number {
  const row = inst.row;
  inst.pool = pool;
  for (let j = 0; j < inst.countAt.length; j++) {
    inst.intra[j] = null;
    const n = row[inst.countAt[j]];
    if (n !== n) continue;
    inst.intraFrom[j] = at;
    at += 6 * n;
  }
  for (let j = 0; j < inst.anchorAt.length; j++) {
    const o = inst.anchorAt[j];
    const a = inst.anchors[j];
    const starts = row[o] === 1;
    if (a.starts === starts && is(a.period_start, row[o + 1])) continue;
    inst.anchors[j] = freeze({ starts, period_start: row[o + 1] });
  }
  for (let j = 0; j < inst.lastAt.length; j++) {
    const o = inst.lastAt[j];
    const l = inst.lasts[j];
    if (is(l.time, row[o]) && is(l.open, row[o + 1]) && is(l.high, row[o + 2]) && is(l.low, row[o + 3]) && is(l.close, row[o + 4]) && is(l.volume, row[o + 5])) continue;
    inst.lasts[j] = barAt(row, o);
  }
  for (let j = 0; j < inst.eventAt.length; j++) {
    const o = inst.eventAt[j];
    const fields = inst.eventFields[j];
    const e = inst.events[j];
    let same = is(e.date, row[o]);
    for (let f = 0; same && f < fields.length; f++) same = is(e[fields[f]], row[o + 1 + f]);
    if (!same) inst.events[j] = eventAt(fields, row, o);
  }
  // A product's rows follow every intrabar; `.last` is its newest, else the last close's.
  for (let j = 0; j < inst.productAt.length; j++) {
    const cols = inst.productCols[j];
    const held = row[inst.productAt[j] + 1];
    inst.productFrom[j] = at;
    inst.productRows[j] = null;
    let newest = at;
    for (let i = 0; i < held; i++) {
      newest = at;
      at = skipRow(cols, pool, at);
    }
    inst.productLast[j] = held > 0 ? rowAt(cols, pool, newest) : inst.productClosed[j];
  }
  return at;
}

// The clone first: a refused state leaves wasm uncommitted too.
function commit(inst: Inst) {
  const c = plainClone(inst.state);
  ta_wasm.inst_commit(inst.wasm);
  inst.committed = c;
  inst.drawCommitted = copyDraw(inst.draw);
  inst.drawOps = false;
}

// The last run's drawings go before the script's `setup`, so a run refused at its commit holds none of them.
function setup(inst: Inst) {
  inst.index = 0;
  inst.logs = [];
  inst.draw = emptyDraw();
  inst.drawCommitted = emptyDraw();
  inst.drawOps = false;
  inst.drawVer++;
  inst.times = [];
  inst.repaints = false;
  for (let j = 0; j < inst.productAt.length; j++) inst.productLast[j] = inst.productClosed[j] = noRow(inst.productCols[j]);
  at = null;
  cur = inst.wasm;
  curInfo = inst.syminfo;
  inSetup = true;
  try {
    inst.state = inst.def.setup({ inputs: inst.inputs });
  } finally {
    inSetup = false;
  }
  commit(inst);
  inst.dirty = false;
}

// A tick (`closed` false) or a close, each from the committed state of the bar before.
function advance(inst: Inst, t: number, o: number, h: number, l: number, c: number, v: number, date: number, phase: number, closed: boolean, live: boolean, last: boolean, clone = true) {
  if (inst.dirty) {
    ta_wasm.inst_restore(inst.wasm);
    inst.state = plainClone(inst.committed);
    if (inst.drawOps) {
      inst.draw = copyDraw(inst.drawCommitted);
      inst.drawOps = false;
      inst.drawVer++;
    }
  }
  inst.dirty = true;
  const bar: Bar = {
    time: t,
    open: o,
    high: h,
    low: l,
    close: c,
    volume: v,
    hl2: (h + l) / 2,
    hlc3: (h + l + c) / 3,
    ohlc4: (o + h + l + c) / 4,
    session: { date, phase },
  };
  const ctx: Ctx = { index: inst.index, first: inst.index === 0, closed, live, last, syminfo: inst.syminfo };
  const logs = inst.logs;
  const log = (m: unknown) => {
    if (!closed) return;
    logs[logs.length] = Str(m);
    if (logs.length > 200) apply(arrayShift, logs, []);
  };
  cur = inst.wasm;
  curInfo = inst.syminfo;
  at = t;
  inst.times[inst.index] = t;
  inNext = true;
  drawing = inst;
  const r = inst.def.next(bar, inst.state, { inputs: inst.inputs, data: inst.data, ctx, log });
  inNext = false;
  drawing = null;
  if (closed) {
    for (let j = 0; j < inst.productAt.length; j++) inst.productClosed[j] = inst.productLast[j];
    if (clone) commit(inst);
    else {
      ta_wasm.inst_commit(inst.wasm);
      inst.drawOps = false;
    }
    inst.dirty = false;
    inst.index++;
  }
  return r;
}

// The test module `__taji.suite` loaded: its tests, the definition they run, and its bars.
let tests: Record<string, (t: typeof tester) => void> = create(null);
let testDef: Definition;
let testDefaults = "{}";
let testOuts = "[]";
// The defaults' layout.
let testFeeds = "[]";
let testPaints = "[]";
let testCaps = "{}";
// The host's `columns` for each `t.run`'s instance, as `taji.columns` takes them; null for none.
let testColumns: Record<string, Cols> | null = null;
let fixture: Float64Array[] = [];
// The layout and the fixture's feed columns for params as JSON, a function-form `data`'s entries under them as
// JSON (else null): `[layoutJson, ...columns]`.
let feedsFor: (paramsJson: string, dataJson: string | null) => [string, ...Float64Array[]];

function list(xs: Float64Array): number[] {
  const a: number[] = [];
  for (let i = 0; i < xs.length; i++) a[i] = xs[i];
  return a;
}

// o = h = l = c, volume 0, 900 s apart from the fixture's first bar; no session.
function fromCloses(closes: number[]): Float64Array[] {
  const n = closes.length;
  const t = new F64(n);
  const c = new F64(n);
  const nan = new F64(n);
  for (let i = 0; i < n; i++) {
    t[i] = fixture[0][0] + 900 * i;
    c[i] = closes[i];
    nan[i] = NaN;
  }
  return [t, c, c, c, c, new F64(n), nan, nan];
}

// Source inputs only: o = h = l = c, so a field word is the close, or 0 for volume.
function closeFeeds(params: Record<string, unknown>, cols: Float64Array[]): Float64Array[] {
  const layout: [string, string][] = parse(testFeeds);
  const feeds: Float64Array[] = [];
  for (let k = 0; k < layout.length; k++) {
    const [kind, name] = layout[k];
    if (kind !== "source") throw new Err("run(closes) cannot feed anchor or data inputs; run() on the fixture");
    const word = params[name];
    if (typeof word !== "string") throw new Err(`input ${name}: a test cannot read another indicator's plot`);
    feeds[k] = word === "volume" ? cols[5] : cols[4];
  }
  return feeds;
}

const tester = freeze({
  run(params: Record<string, unknown> = {}, closes?: number[]): Record<string, number[]> {
    const given = stringify({ ...parse(testDefaults), ...params });
    const cols = closes === undefined ? fixture : fromCloses(closes);
    let layout = testFeeds;
    let feeds: Float64Array[];
    if (closes === undefined) {
      const [l, ...f] = feedsFor(given, taji.data(testDef, given));
      layout = l;
      feeds = f;
    } else feeds = closeFeeds(parse(given), cols);
    const id = taji.instance(testDef, given, testOuts, layout, testPaints, testCaps);
    try {
      if (testColumns !== null) taji.columns(id, testColumns);
      const got = taji.history(id, cols[0], cols[1], cols[2], cols[3], cols[4], cols[5], cols[6], cols[7], feeds, false);
      const outs: string[] = parse(testOuts);
      const r: Record<string, number[]> = { time: list(cols[0]) };
      for (let k = 0; k < outs.length; k++) r[outs[k]] = list(got[k]);
      return r;
    } finally {
      taji.drop(id);
    }
  },
  assert(ok: unknown, message: string) {
    if (!ok) throw new Err(message);
  },
  near(a: number, b: number, tol: number, message: string) {
    if (!(abs(a - b) <= tol)) throw new Err(`${message}: ${a} vs ${b}`);
  },
});

function value(r: any, name: string): number {
  const x = r == null ? undefined : r[name];
  return typeof x === "number" ? x : NaN;
}

function output(r: any, path: readonly [string, string | null]): number {
  return path[1] === null ? value(r, path[0]) : value(r == null ? undefined : r[path[0]], path[1]);
}

// `ha.open` as `["ha", "open"]`: a candle's or bar's column reads its part of the plot's object.
function pathsOf(outs: readonly string[]): (readonly [string, string | null])[] {
  const paths: (readonly [string, string | null])[] = [];
  for (let k = 0; k < outs.length; k++) {
    const dot = outs[k].indexOf(".");
    paths[k] = freeze(dot < 0 ? [outs[k], null] : [outs[k].slice(0, dot), outs[k].slice(dot + 1)]);
  }
  return paths;
}

function slots(r: any): any {
  return r == null ? undefined : r.colors;
}

function colour(p: any, paint: readonly [string, boolean]): number {
  return paint[1] ? rgba(p, paint[0]) : value(p, paint[0]);
}

const taji = {
  get at(): number | null {
    return at;
  },
  manifest(def: any): string | null {
    enter();
    if (!apply(weakHas, defined, [def])) return null;
    const computed = typeof def.data === "function";
    return stringify({
      name: def.name,
      pane: def.pane,
      inputs: entries(def.inputs ?? {}),
      data: computed ? [] : entries(def.data ?? {}),
      computed: computed || undefined,
      plots: entries(def.plots ?? {}),
      fills: entries(def.fills ?? {}),
      max_lines: def.max_lines,
      max_labels: def.max_labels,
      max_boxes: def.max_boxes,
      max_polylines: def.max_polylines,
    });
  },
  // A function-form `data`'s entries under the resolved params, as JSON; null for a record.
  data(def: Definition, paramsJson: string): string | null {
    enter();
    if (typeof def.data !== "function") return null;
    const d = def.data({ inputs: freeze(parse(paramsJson)) });
    if (typeof d !== "object" || d === null || isArray(d)) throw new TypeErr("data: ({ inputs }) => ({ … }) returns a record of data.bars, data.events or data.product");
    return stringify(entries(d));
  },
  // `outsJson`, `feedsJson` (`[[kind, name], …]`), `paintsJson` and `capsJson` (each kind's cap) are the checked manifest's, never the live `def`.
  instance(def: Definition, paramsJson: string, outsJson: string, feedsJson: string, paintsJson: string, capsJson: string): number {
    enter();
    const inst: Inst = {
      def,
      inputs: {},
      data: {},
      row: new F64(0),
      anchorAt: [],
      anchors: [],
      lastAt: [],
      lasts: [],
      countAt: [],
      intraFrom: [],
      intra: [],
      pool: EMPTY,
      eventAt: [],
      eventFields: [],
      events: [],
      productNames: [],
      productAt: [],
      productCols: [],
      productFrom: [],
      productRows: [],
      productLast: [],
      productClosed: [],
      repaints: false,
      outs: freeze(parse(outsJson)),
      paths: freeze(pathsOf(parse(outsJson))),
      paints: freeze(parse(paintsJson)),
      caps: freeze(parse(capsJson)),
      times: [],
      ahead: false,
      wasm: ta_wasm.inst_new(),
      state: undefined,
      committed: undefined,
      draw: emptyDraw(),
      drawCommitted: emptyDraw(),
      drawOps: false,
      drawVer: 0,
      drawSent: 0,
      drawLen: 0,
      dirty: false,
      index: 0,
      logs: [],
      syminfo: NO_SYMINFO,
    };
    const id = nextId++;
    insts[id] = inst;
    try {
      views(inst, parse(paramsJson), parse(feedsJson));
      setup(inst);
    } catch (e) {
      taji.drop(id);
      throw e;
    }
    return id;
  },
  // The chart symbol's `ctx.syminfo` for the runs after it.
  syminfo(id: number, given: Record<string, unknown>) {
    enter();
    get(id).syminfo = syminfoOf(given);
  },
  // Each `data.product` entry's columns, `{ name: [[column, kind], …] }`, for the runs after it.
  columns(id: number, given: Record<string, Cols>) {
    enter();
    const inst = get(id);
    for (let j = 0; j < inst.productNames.length; j++) {
      const cols = given[inst.productNames[j]];
      inst.productCols[j] = freeze(isArray(cols) ? cols : []);
      inst.productLast[j] = inst.productClosed[j] = noRow(inst.productCols[j]);
    }
  },
  history(id: number, t: Float64Array, o: Float64Array, h: Float64Array, l: Float64Array, c: Float64Array, v: Float64Array, date: Float64Array, phase: Float64Array, feeds: Float64Array[], tailForming: boolean): Float64Array[] {
    enter();
    const inst = get(id);
    ta_wasm.inst_drop(inst.wasm);
    inst.wasm = ta_wasm.inst_new();
    setup(inst);
    const n = t.length;
    const outs = inst.outs;
    const paints = inst.paints;
    const cols: Float64Array[] = [];
    for (let k = 0; k < outs.length + paints.length; k++) cols[k] = new F64(n);
    // Nothing restores between a run's closes, so its plain state is cloned once, after the last.
    const last = tailForming ? n - 2 : n - 1;
    const row = inst.row;
    const pool = feeds.length > row.length ? feeds[row.length] : EMPTY;
    let at = 0;
    for (let i = 0; i < n; i++) {
      for (let j = 0; j < row.length; j++) row[j] = feeds[j][i];
      at = load(inst, pool, at);
      const closed = !(tailForming && i === n - 1);
      const r = advance(inst, t[i], o[i], h[i], l[i], c[i], v[i], date[i], phase[i], closed, false, i === n - 1, i === last);
      for (let k = 0; k < outs.length; k++) cols[k][i] = output(r, inst.paths[k]);
      const p = slots(r);
      for (let k = 0; k < paints.length; k++) cols[outs.length + k][i] = colour(p, paints[k]);
    }
    return cols;
  },
  step(id: number, t: number, o: number, h: number, l: number, c: number, v: number, date: number, phase: number, feed: Float64Array, closed: boolean): Float64Array {
    enter();
    const inst = get(id);
    for (let j = 0; j < inst.row.length; j++) inst.row[j] = feed[j];
    load(inst, feed, inst.row.length);
    const r = advance(inst, t, o, h, l, c, v, date, phase, closed, true, true);
    const outs = inst.outs;
    const paints = inst.paints;
    const row = new F64(outs.length + paints.length);
    for (let k = 0; k < outs.length; k++) row[k] = output(r, inst.paths[k]);
    const p = slots(r);
    for (let k = 0; k < paints.length; k++) row[outs.length + k] = colour(p, paints[k]);
    return row;
  },
  // The `drawings` JSON when it moved since the last call, else null.
  drawings(id: number): string | null {
    enter();
    const inst = get(id);
    if (inst.drawVer === inst.drawSent && !(inst.ahead && inst.times.length !== inst.drawLen)) return null;
    inst.drawSent = inst.drawVer;
    inst.drawLen = inst.times.length;
    return drawn(inst);
  },
  drop(id: number) {
    enter();
    const inst = insts[id];
    if (!inst) return;
    ta_wasm.inst_drop(inst.wasm);
    delete insts[id];
  },
  repaints(id: number): boolean {
    enter();
    return get(id).repaints;
  },
  // The `ta` instances held: one per live instance.
  live(): number {
    enter();
    return ta_wasm.inst_live();
  },
  logs(id: number): string[] {
    enter();
    return insts[id]?.logs ?? [];
  },
  outs(id: number): readonly string[] {
    enter();
    return get(id).outs;
  },
  suite(def: Definition, exported: unknown, defaultsJson: string, outsJson: string, feedsJson: string, paintsJson: string, capsJson: string, columnsJson: string, feedsForJson: typeof feedsFor, ...cols: Float64Array[]): string[] {
    enter();
    const shape = "default export: Record<string, (t) => void>";
    if (typeof exported !== "object" || exported === null) throw new TypeErr(shape);
    const names = keys(exported);
    for (let i = 0; i < names.length; i++) {
      if (typeof (exported as any)[names[i]] !== "function") throw new TypeErr(shape);
    }
    tests = exported as typeof tests;
    testDef = def;
    testDefaults = defaultsJson;
    testOuts = outsJson;
    testFeeds = feedsJson;
    testPaints = paintsJson;
    testCaps = capsJson;
    testColumns = parse(columnsJson);
    fixture = cols;
    feedsFor = feedsForJson;
    return names;
  },
  test(name: string): null {
    enter();
    tests[name](tester);
    return null;
  },
};

defineProperty(globalThis, "__taji", { value: freeze(taji) });
// Off `__taji`, which a script reads, so a script instantiates no module of its own: the lane takes this
// before any script evaluates. Also after a terminated job: every instance's `ta` state was the old module's.
defineProperty(globalThis, "__taji_load", {
  configurable: true,
  value(bytes: Uint8Array) {
    enter();
    const ids = keys(insts);
    for (let i = 0; i < ids.length; i++) delete insts[+ids[i]];
    ta_wasm = new WasmInstance(new WasmModule(bytes), {}).exports;
  },
});
