// The landing film's third chapter, "Evolve your trading": on My Desk (`site.ts`'s built desk) the trader asks whether their
// levels hold, and the agent opens a second layout, NQ day trading: NQZ26 5m under the book's heatmap, the footprint, VWAP's
// bands and three dealer-gamma levels; Strikes' gamma, today's tape, the call-wall card it wrote, Order flow, the levels' distances, its answer.
// Every pane is a stock one (`taji.profile`, `calendar`, `taji.card`, `taji.table`, `taji.levels`), each reading made-up nodes keyed at its
// exact ask, typed as the kernel, `taji-gex`, `taji-orderflow` and `taji.sessions` serve them. Mock only: no kernel figure.
import type { Row } from "@taji/plugin";
import { earningsAnswer, economicAnswer } from "@taji/plugin/test/data";
import type { components } from "@taji/wire";
import { addDays, stampIn } from "@taji/kit/calendar/rows";
import { EQUITY, type Spec } from "@taji/kit/chart/instrument";
import type { LayoutNode, Node } from "@taji/kit/shell/layout";
import WIRE_CATALOG from "../../../engine/crates/taji/tests/fixtures/wire/catalog.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import pluginRows from "../../../engine/crates/taji/tests/fixtures/wire/plugins.json";
import type { LevelsProps } from "../../../plugins/stock/ui/Levels";
import type { ProfileProps } from "../../../plugins/stock/ui/Profile";
import { linesOf } from "../../../plugins/stock/ui/Source";
import type { TableProps } from "../../../plugins/stock/ui/Table";
import type { CalendarProps } from "../../../plugins/calendar/ui/Today";
import { SOURCE } from "./site/zones";
import type { Scene, Tree } from "./scenes";
import { chartAs, day, dayPrints, dayView, type Frame, footprintRows, frame, MINE, NOW, priceAt, prng, said, spanOf, takeaway, WALLS, WINDOW } from "./site";

type Binding = { id: string; layer: string; name: string; product: string; query: string; style: Record<string, unknown> };
type Bound = { id: string; name: string; definition: string; params: Record<string, unknown>; color: string | null; series: { name: string; kind: "line"; v: (number | null)[] }[] };
type On = { symbol: string; timeframe: string; rows: Row[]; spec: Spec };

/** What `scenes.ts` lends: scene 1's desk with Flow streaming (`site-desk-flow`), `layersChart`, `boundScene`, and the
 *  `taji-orderflow` (with the footprint) and `taji-gex` plugin rows. */
export type LevelsKit = {
  desk: Scene;
  layered: (layers: Binding[], plugins: unknown[], products: Record<string, Record<string, unknown>[] | Record<string, unknown>>, on: On) => Tree;
  bound: (bound: (rows: Row[]) => Bound[], tree: Tree) => Tree;
  plugins: unknown[];
};

export const LEVELS_QUESTION = "Do my levels actually hold?";
export const LEVELS_ANSWER = [
  "Your lines are close. The real levels are where dealer gamma and resting orders stack up.",
  "",
  "- **Call wall** 21,480 · 1,240 offered there",
  "- **Put wall** 21,150 · 980 bid there",
  "",
  "Warsh speaks in 42 min. Next: do they hold?",
].join("\n");
/** The line count of the call-wall script the card shows, as its foot counts it. */
export const ZONES_LINES = linesOf(SOURCE).length;
/** The turn's statuses. */
export const LEVELS_PLAN = ["Opened a desk for it · 5 tested parts", "Read the tape · CPI beat, NVDA miss", `Wrote Session zones · ${ZONES_LINES} lines`];

const DESK = root.active;
export const [CHART, MACRO, CARD, LEVELS, STRIKES, FLOW] = [6, 7, 8, 9, 10, 11];
const TICK = 0.25;
const [PRIOR_HIGH, PRIOR_LOW, PRIOR_CLOSE] = [21_341.25, 21_188.5, 21_236];
const GEX_ASK = "symbols=future:NQZ26&lens=gamma&expiries=all&units=usd&rate_pct=4";
const NQ = "future:NQZ26";
const UNTESTED: components["schemas"]["Badge"] = { tested: false, text: "untested", study: null, at_utc: null };
/** Where the desk serves the call wall's badge, as `GET /read/desk/<id>/badge?…` the Levels pane asks it. */
export const CALL_WALL_BADGE = `desk/${DESK}/badge?product=taji-gex.levels&column=call_wall`;
const ORDERFLOW_ASK = "symbols=future:NQZ26";
/** The New York day of the film and the span its today view reads, as `Today.tsx` words it. */
const YORK = stampIn(NOW * 1000, "America/New_York").slice(0, 10);
const TODAY_SPAN = `from=${addDays(YORK, -1)}&to=${addDays(YORK, 1)}`;
const etUtc = (date: string, hm: string) => Date.parse(`${date}T${hm}:00-05:00`) / 1000;

const stack = (pane: number): Node => ({ stack: { panes: [pane], active: pane } });
const split = (id: number, dir: "row" | "col", at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
/** The chart's plot in px, as the 1440x900 window lays this layout out. */
const PLOT: [number, number] = [777, 398];

/** Strikes: NQ's options' gamma by strike, puts left and calls right, the gamma at each price over them crossing zero at the flip, the walls marked, the net and today's expiring gamma in the foot. */
const STRIKES_PROPS = {
  source: { product: "taji-gex.strikes", words: { symbols: NQ } },
  columns: ["puts", "calls"],
  marks: {
    product: "taji-gex.levels",
    words: { symbols: NQ },
    columns: [{ column: "call_wall" }, { column: "flip", label: "flip" }, { column: "put_wall" }],
    foot: { column: "net", label: "Net GEX", format: "dollars" },
    aside: { column: "same_day", label: "0DTE", format: "dollars" },
  },
  line: { product: "taji-gex.curve", words: { symbols: NQ }, column: "value" },
  title: "Strikes · gamma",
} satisfies ProfileProps;
/** Levels: the chart's walls and prior day high, each badged on its own column. */
const LEVELS_PROPS = {
  chart: CHART,
  levels: [
    { label: "Call wall", tone: "up", product: "taji-gex.levels", column: "call_wall" },
    { label: "Prior day high", tone: "muted", product: "taji.sessions", column: "prior_high" },
    { label: "Gamma flip", tone: "accent", product: "taji-gex.levels", column: "flip" },
    { label: "Put wall", tone: "down", product: "taji-gex.levels", column: "put_wall" },
  ],
  title: "Levels · distance",
} satisfies LevelsProps;
/** Order flow: the session's large prints under its cumulative delta. */
const FLOW_PROPS = {
  source: { product: "taji-orderflow.prints", words: { limit: "20", min_size: "350", symbols: NQ } },
  columns: [
    { column: "ts_utc", label: "Large prints", format: "time" },
    { column: "size", label: "size" },
    { column: "price", label: "price", format: "price" },
  ],
  sort: { column: "ts_utc", dir: "desc" },
  line: { product: "taji-orderflow.delta", words: { symbols: NQ }, column: "delta" },
  title: "Order flow · cumulative delta",
} satisfies TableProps;
/** Today's tape: the next release, the day's released rows and NVDA's earnings, and the gamma regime. */
const MACRO_PROPS = {
  view: "today",
  symbols: ["equity:NVDA"],
  regime: { product: "taji-gex.levels", words: { symbols: NQ }, column: "net" },
  title: "Today's tape",
} satisfies CalendarProps;
export const CARD_PROPS = { indicator: "session_zones@1", title: "Call wall · session zones" };
/** The script the agent wrote, as the Desk's catalog serves its row. */
const ZONES_ROW = {
  id: CARD_PROPS.indicator,
  kind: "indicator",
  title: CARD_PROPS.title,
  about: "",
  origin: "yours",
  needs: [],
  uses: [],
  readiness: [],
  indicator: {
    name: "session_zones",
    short: CARD_PROPS.title,
    category: "My scripts",
    pane: "overlay",
    defaults: { reach: 10 },
    plots: [
      { name: "wall", title: "Call wall", kind: "step", color: "#ef5350" },
      { name: "touch", title: "Touch", kind: "marker", color: "", shape: "triangle-down", at: "above" },
    ],
  },
  source: SOURCE,
  badge: UNTESTED,
} satisfies components["schemas"]["CatalogRow"];
/** The day's US calendar: CPI released at 08:30 ET, a beat (lower is better), and the Fed chair speaking at 14:00. */
const ECONOMIC = economicAnswer(
  [
    { event: "cpi.yoy", release: "cpi", title: "CPI YoY", country: "US", date: YORK, time_utc: etUtc(YORK, "08:30"), actual: "2.9", estimate: "3.1", prior: "3.0", unit: "percent", decimals: 1, headline: true, values: "yahoo", verdict: "beat" },
    { event: "us.warsh-speaks", title: "Warsh speaks", country: "US", date: YORK, time_utc: etUtc(YORK, "14:00"), actual: null, estimate: null, headline: false, values: "yahoo", verdict: null },
  ],
  ["yahoo"],
);
/** NVDA's report after yesterday's close: a miss. */
const EARNINGS = earningsAnswer([{ symbol: "NVDA", date: addDays(YORK, -1), timing: "amc", estimate: 0.85, actual: 0.81 }]);


/** `taji-gex.strikes` at the last bar: a strike every 10 points across the prices the chart shows, calls heaped at the call wall, puts at the put wall. */
function strikes(rows: Row[]): Record<string, unknown> {
  const [lo, hi] = frame(rows).map((p) => Math.round(p / 10) * 10) as [number, number];
  const price = Array.from({ length: (hi - lo) / 10 + 1 }, (_, i) => lo + i * 10);
  const at = rows.at(-1)!.t;
  const bump = (k: number, centre: number, width: number) => Math.exp(-(((k - centre) / width) ** 2));
  const calls = price.map((k) => (k > WALLS.flip ? 0.05 + 0.9 * bump(k, WALLS.call_wall, 46) : 0.04) * (k % 50 === 0 ? 1 : 0.55) * 1e9);
  const puts = price.map((k) => -(k <= WALLS.flip ? 0.05 + 0.75 * bump(k, WALLS.put_wall, 44) : 0.03) * (k % 50 === 0 ? 1 : 0.55) * 1e9);
  const value = price.map((_, i) => calls[i]! + puts[i]!);
  const none = price.map(() => 0);
  return { ts_utc: at, price: price.map(String), value, calls, puts, d0: value, d1_7: none, d8_30: none, d31_60: none, d61_120: none, d121: none };
}

/** The day's expected move off the prior close (mock: taji-gex serves none yet), its high 4 points under the call wall. */
const MOVE_FROM = PRIOR_CLOSE;
const MOVE = { move_low: MOVE_FROM - 240, move_high: MOVE_FROM + 240, move: 240 };

/** `taji-gex.curve` at the last bar: net gamma at each hypothetical spot over Strikes' prices, below zero under the flip and above it over. */
function curve(rows: Row[]): Record<string, unknown> {
  const price = (strikes(rows).price as string[]).map(Number);
  return { ts_utc: rows.at(-1)!.t, price: price.map(String), value: price.map((p) => 2.4e9 * Math.tanh((p - WALLS.flip) / 110)) };
}

/** `taji-orderflow.delta` folded a minute and run from the open (`running=1`) to the last bar: buyers ahead, climbing with the afternoon's rally. */
function cvd(rows: Row[]): { ts_utc: number; delta: number }[] {
  const r = prng(53);
  let delta = 0;
  return Array.from({ length: (rows.at(-1)!.t - rows[0]!.t) / 60 + 1 }, (_, m) => {
    delta += Math.round(9 + 30 * (m / 230) + (r() - 0.5) * 90);
    return { ts_utc: rows[0]!.t + m * 60, delta };
  });
}

/** VWAP from the first bar and its first band, a standard deviation of the typical price each way. */
function vwap(rows: Row[]): Bound {
  const vwapRow = (WIRE_CATALOG.rows as { id: string; indicator?: { defaults: Record<string, unknown> } }[]).find((one) => one.id === "vwap@1")!;
  let [pv, p2v, vol] = [0, 0, 0];
  const lines = rows.map((row) => {
    const p = (row.h + row.l + row.c) / 3;
    [pv, p2v, vol] = [pv + p * row.v, p2v + p * p * row.v, vol + row.v];
    const mean = pv / vol;
    return [mean, Math.sqrt(Math.max(p2v / vol - mean * mean, 0))] as const;
  });
  return {
    id: "0199a1b2-0000-7000-8000-0000000007a1",
    name: "VWAP",
    definition: "vwap@1",
    params: { ...vwapRow.indicator!.defaults, band_1: true },
    // Lighter than VWAP's default blue, which reads under 4.5:1 in the legend over the heatmap.
    color: "#6494f2",
    series: [
      { name: "vwap", kind: "line", v: lines.map(([mean]) => mean) },
      { name: "upper_1", kind: "line", v: lines.map(([mean, sd]) => mean + sd) },
      { name: "lower_1", kind: "line", v: lines.map(([mean, sd]) => mean - sd) },
    ],
  };
}

/** A level's resting size down its band, a point a row from two below it: a streak a few px tall, its rows each their own shade, white to red at the level. */
const BAND = [0.2, 0.5, 1, 0.8, 0.35];
/** Size resting all day at the walls (the call wall's 1,240 offered, the put wall's 980 bid) and, thinner, the flip; and blocks a few points
 *  past the trader's lines (`support?` bid, `resistance??` offered) from minute `from` to `to` of the day, while price is more than `PULL` points off. */
const RESTING = [
  { price: WALLS.call_wall, size: 1_240, from: 0, to: Infinity, pulled: false },
  { price: WALLS.put_wall, size: 980, from: 0, to: Infinity, pulled: false },
  { price: WALLS.flip, size: 420, from: 0, to: Infinity, pulled: false },
  { price: 21_216, size: 610, from: 0, to: 140, pulled: true },
  { price: 21_412, size: 380, from: 70, to: 165, pulled: true },
  { price: 21_425, size: 560, from: 150, to: Infinity, pulled: true },
];
const PULL = 12;
const [LOW, HIGH] = [21_030, 21_670];
/** A row's size steps to a new one (an add or a pull) on about one minute in `STEP`, and holds between: a line across the field, not noise. */
const STEP = 70;

/** The book a minute, a point a row from `LOW` to `HIGH`, past the chart's frame either way (`now`'s forming bar's so far). Each row keeps its own size, heavy-tailed, so
 *  some rows rest far more than their neighbours, and steps now and then; size thins away from price, none at it. `RESTING` adds its size on its side of price. */
function depth(rows: Row[], now?: number): Record<string, unknown>[] {
  const r = prng(29);
  const gauss = () => Math.sqrt(-2 * Math.log(1 - r())) * Math.cos(2 * Math.PI * r());
  const n = HIGH - LOW + 1;
  const own = Float64Array.from({ length: n }, () => Math.exp(0.8 * gauss()));
  const live = own.map((one) => one * Math.exp(0.3 * gauss()));
  const grade = Float64Array.from({ length: n }, () => 0.7 + 0.6 * r());
  const out: Record<string, unknown>[] = [];
  rows.forEach((bar, b) => {
    const minutes = Math.ceil(spanOf(bar, now) / 60);
    for (let m = 0; m < minutes; m++) {
      const minute = b * 5 + m;
      const mid = Math.round(bar.o + ((bar.c - bar.o) * (m + 0.5)) / minutes);
      const price: number[] = [];
      const value: number[] = [];
      for (let i = 0; i < n; i++) {
        const p = LOW + i;
        if (r() < 1 / STEP) live[i] = own[i]! * Math.exp(0.4 * gauss());
        const d = Math.abs(p - mid);
        let size = d === 0 ? 0 : 4 + 40 * live[i]! * Math.exp(-d / 60);
        for (const rest of RESTING) {
          const k = p - rest.price + 2;
          if (k < 0 || k >= BAND.length || minute < rest.from || minute >= rest.to || (rest.price > mid) !== (p > mid) || (rest.pulled && Math.abs(rest.price - mid) <= PULL)) continue;
          size += rest.size * BAND[k]! * grade[i]!;
        }
        price.push(p);
        value.push(Math.round(size));
      }
      const t = bar.t + m * 60;
      out.push({ ts_utc: t, ts_ms: t * 1000, span_ms: 60_000, step: 1, price, value });
    }
  });
  return out;
}


/** `taji-orderflow.bbo` every 10 s along each bar's path (`now`'s forming bar's so far): the bid the tick under it, the ask a tick over the bid. */
function bbo(rows: Row[], now?: number): Record<string, unknown>[] {
  return rows.flatMap((bar) =>
    Array.from({ length: Math.ceil(spanOf(bar, now) / 10) }, (_, k) => {
      const bid = Math.floor(priceAt(bar, k * 10, spanOf(bar, now)) / TICK) * TICK;
      return { ts_utc: bar.t + k * 10, bid, ask: bid + TICK };
    }),
  );
}

const LAYERS: Record<"heatmap" | "bubbles" | "walls" | "sameDay" | "absorbed" | "bbo", Binding> = {
  heatmap: { id: "0199a1b2-0000-7000-8000-0000000007c1", layer: "taji-orderflow.liquidity", name: "Liquidity", product: "taji-orderflow.depth", query: ORDERFLOW_ASK, style: {} },
  bubbles: { id: "0199a1b2-0000-7000-8000-0000000007c4", layer: "taji-orderflow.prints", name: "Prints", product: "taji-orderflow.prints", query: ORDERFLOW_ASK, style: {} },
  bbo: { id: "0199a1b2-0000-7000-8000-0000000007c5", layer: "taji-orderflow.bbo", name: "Best bid and ask", product: "taji-orderflow.bbo", query: ORDERFLOW_ASK, style: { labels: false } },
  walls: { id: "0199a1b2-0000-7000-8000-0000000007c3", layer: "taji-gex.walls", name: "GEX levels", product: "taji-gex.levels", query: GEX_ASK, style: { columns: "call_wall,flip,put_wall", emphasis: "flip", move: "move_low:move_high", used: "move_used" } },
  // Today's expiries alone: their call wall is the day's, at the same strike, so the chart reads one level two ways.
  sameDay: { id: "0199a1b2-0000-7000-8000-0000000007c6", layer: "taji-gex.walls", name: "GEX 0DTE", product: "taji-gex.levels", query: GEX_ASK.replace("expiries=all", "expiries=0dte"), style: { columns: "call_wall", names: "call_wall=0DTE wall" } },
  // The words in the kernel's own read for an absorption binding of `min_volume: 700`, the threshold `site/absorption.json` was read at.
  absorbed: { id: "0199a1b2-0000-7000-8000-0000000007c7", layer: "taji-orderflow.absorption", name: "Absorption", product: "taji-orderflow.absorption", query: `${ORDERFLOW_ASK}&min_volume=700&sd_minutes=10&sd_mult=2.0&window_s=5.0`, style: {} },
};


/** The walls without the expected-move bracket: once the trade is on the chart, its orders' tags hold the room past the last bar. */
const still = (walls: Binding): Binding => ({ ...walls, style: Object.fromEntries(Object.entries(walls.style).filter(([key]) => key !== "move" && key !== "used")) });

/** Which of the order-flow layers the chart draws under the GEX levels: the film's, or the book's heatmap with the trade bubbles over it, with or without the footprint. */
/** The NQ day trading layout over My Desk's tree: its charts, reads and panes over `rows`, the layout active beside My Desk; the chart's heatmap
 *  on the slate ramp's steel-blue floor (the lower cut at the 25th percentile, so most rows keep a shade; sizes by their square root) under rare
 *  hot walls, the best bid and ask stepped over it in place of the candles, and the prints' bubbles. */
export function nqDay(kit: LevelsKit, rows = day(), { marks = [], now }: { marks?: Record<string, unknown>[]; now?: number } = {}): Tree {
  // With the scene's clock `now`, the forming bar's tape is the tape so far.
  const prints = dayPrints(rows, now);
  // `taji-orderflow.absorption`'s marks once the film has shown the wall absorb: the plugin's own, `site/absorption.json`.
  const absorbed = marks.length > 0;
  const last = rows.at(-1)!.c;
  const nq: On = { symbol: "NQZ26", timeframe: "5m", rows, spec: { ...EQUITY, class: "future", tick: TICK, multiplier: 20 } };
  const products = {
    "taji-orderflow.depth": depth(rows, now),
    "taji-orderflow.footprint": footprintRows(rows, now),
    "taji-orderflow.prints": prints,
    "taji-orderflow.bbo": bbo(rows, now),
    ...(absorbed && { "taji-orderflow.absorption": marks }),
    "taji-gex.levels": rows.map((bar) => ({ ts_utc: bar.t, spot: bar.c, net: 1.84e9, ...WALLS, ...MOVE, move_used: Math.round(((bar.c - MOVE_FROM) / MOVE.move) * 100) })),
  };
  const heatmap = { ...LAYERS.heatmap, style: { ramp: "slate", scale: "sqrt", lower_percentile: 25 } };
  const layered = kit.layered([heatmap, LAYERS.bubbles, LAYERS.bbo, absorbed ? still(LAYERS.walls) : LAYERS.walls, LAYERS.sameDay, ...(absorbed ? [LAYERS.absorbed] : [])], kit.plugins, products, nq);
  const vwapBound = vwap(rows);
  const withVwap = kit.bound(() => [vwapBound], layered);
  const [series, view] = [`desk/${DESK}/chart/1/series`, `desk/${DESK}/chart/1/view`];
  const indicators = [...(layered[series] as { indicators: unknown[] }).indicators, ...(withVwap[series] as { indicators: unknown[] }).indicators];
  // Decimals served as their text: the walls Strikes marks and Levels lists, and Levels' prior day high, each on the chart's item.
  const walls = { rows: [{ ts_utc: rows.at(-1)!.t, spot: String(last), net: 1.84e9, same_day: 0.41e9, ...Object.fromEntries(Object.entries(WALLS).map(([name, price]) => [name, String(price)])) }] };
  const session = { ts_utc: rows[0]!.t, open: String(rows[0]!.o), prior_close: String(PRIOR_CLOSE), prior_high: String(PRIOR_HIGH), prior_low: String(PRIOR_LOW), week_high: null, week_low: null, month_high: null, month_low: null, swing_above: null, swing_below: null, gap_pct: ((rows[0]!.o - PRIOR_CLOSE) / PRIOR_CLOSE) * 100, gap_atr: null, outside: "inside", basis: "raw" };
  // The kernel holds one NQZ26 5m series, which My Desk's charts would serve first: here it is this day's, on this layout's charts.
  const deskTree = Object.fromEntries(Object.entries(kit.desk.tree).filter(([key]) => !key.startsWith(`desk/${DESK}/chart/`)));
  const was = deskTree[`desk/${DESK}/layout`] as LayoutNode;
  const layout: LayoutNode = {
    ...was,
    layout: { kind: "tree", value: { root: split(20, "col", 15, split(21, "row", 15, stack(CHART), split(22, "row", 18, stack(STRIKES), stack(MACRO))), split(23, "row", 10, stack(CARD), split(24, "row", 17, stack(FLOW), stack(LEVELS)))), focused: CHART } },
    chart_pane_id: CHART,
    panes: [
      { paneId: CHART, kind: "chart", symbol: "NQZ26", timeframe: "5m" },
      { paneId: STRIKES, kind: "taji.profile", props: STRIKES_PROPS, title: "Strikes · gamma" },
      { paneId: MACRO, kind: "calendar", props: MACRO_PROPS, title: "Today's tape" },
      { paneId: CARD, kind: "taji.card", props: CARD_PROPS, title: CARD_PROPS.title, badge: UNTESTED },
      { paneId: FLOW, kind: "taji.table", props: FLOW_PROPS, title: FLOW_PROPS.title },
      { paneId: LEVELS, kind: "taji.levels", props: LEVELS_PROPS, title: "Levels · distance" },
    ],
  };
  return {
    ...deskTree,
    ...chartAs(
      {
        ...withVwap,
        [series]: { ...(withVwap[series] as object), indicators, source: "databento" },
        [view]: { ...(withVwap[view] as { settings?: object }), ...dayView(rows, ...PLOT), settings: { ...(withVwap[view] as { settings?: object }).settings, bar_change: false, day_change: true, indicators_folded: true, body: false, border: false, wick: false } },
      },
      CHART,
    ),
    ...Object.fromEntries(Object.entries(layered).filter(([key]) => key.startsWith("get/taji-"))),
    [`get/taji-gex.strikes?symbols=${NQ}`]: { rows: [strikes(rows)] },
    [`get/taji-gex.curve?symbols=${NQ}`]: { rows: [curve(rows)] },
    [`get/taji-gex.levels?symbols=${NQ}`]: walls,
    [`get/taji.sessions?symbols=${NQ}`]: { rows: [session] },
    ...Object.fromEntries(LEVELS_PROPS.levels.map((one) => [`desk/${DESK}/badge?product=${one.product}&column=${one.column}`, UNTESTED])),
    // The bubbles read the day's prints; Order flow's table, those of 350 or more newest first, under the delta run from the session's open.
    [`get/taji-orderflow.prints?limit=20&min_size=350&symbols=${NQ}`]: { rows: prints.filter((one) => one.size >= 350).sort((x, y) => y.ts_ms - x.ts_ms).slice(0, 20) },
    [`get/taji.sessions?symbols=${NQ}&limit=1`]: { rows: [session] },
    [`get/taji-orderflow.delta?symbols=${NQ}&every=60&from=${session.ts_utc}&running=1`]: { rows: cvd(rows) },
    [`get/economic?${TODAY_SPAN}&countries=US`]: ECONOMIC,
    [`get/earnings?class=equity&${TODAY_SPAN}`]: EARNINGS,
    plugins: [...pluginRows, ...kit.plugins],
    catalog: withVwap.catalog,
    [`desk/${DESK}/catalog`]: [...((deskTree[`desk/${DESK}/catalog`] ?? withVwap.catalog) as object[]), ZONES_ROW],
    [`desk/${DESK}/layout`]: layout,
    [`desk/${DESK}/layouts`]: [
      { id: 1, name: MINE, active: false, symbol: "NQZ26", timeframe: "5m" },
      { id: 2, name: "NQ day trading", active: true, symbol: "NQZ26", timeframe: "5m" },
    ],
  };
}

/** The agent's second turn: the question, its statuses, the answer. */
function turn(session: string): Frame[] {
  const s = said(session);
  return [s.asked(LEVELS_QUESTION), s.plan(LEVELS_PLAN), ...s.answered(LEVELS_ANSWER)];
}

/** A wall ringed where it meets the chart's price axis and where Strikes marks it. */
const ringed = (price: number) => [
  { pane: CHART, price },
  { pane: STRIKES, price },
];

/** The answer, each wall's fact pointing at its level. */
const LEVELS_TAKEAWAY = takeaway({
  tally: "14 inputs · 2 matter",
  headline: "Your lines are close. The real levels are where dealer gamma and resting orders stack up.",
  facts: [
    { tone: "up", label: "Call wall", value: "**21,480** · 1,240 offered there", to: ringed(WALLS.call_wall) },
    { tone: "down", label: "Put wall", value: "**21,150** · 980 bid there", to: ringed(WALLS.put_wall) },
  ],
  next: "Warsh speaks in 42 min. Next: do they hold?",
});

/** The two scenes, over `kit`. */
export function siteLevelsScenes(kit: LevelsKit): Scene[] {
  const { desk } = kit;
  const chat = desk.chats![DESK]!;
  return [
    {
      ...desk,
      now: NOW,
      ...WINDOW,
      id: "site-tools-ask",
      title: "The landing film's levels, asked: My Desk, its one layout, with Do my levels actually hold? typed in the composer, unsent",
      film: { composer: { text: LEVELS_QUESTION } },
    },
    {
      ...desk,
      id: "site-tools-built",
      title: "The landing film's levels, built: NQ day trading beside My Desk, NQZ26 5m under the book's heatmap, the footprint, VWAP's bands, the call wall, gamma flip and put wall; today's tape of releases and earnings, the agent's call-wall script and Levels' distances",
      now: NOW,
      ...WINDOW,
      tree: { ...nqDay(kit), [`desk/${DESK}/takeaway`]: LEVELS_TAKEAWAY },
      chats: { [DESK]: { session: chat.session, frames: [...chat.frames, ...turn(chat.session)] } },
    },
  ];
}
