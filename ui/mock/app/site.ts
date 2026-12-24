// The landing film's first chapters. "Build any desk": five tools' screenshots attached to one question, then the NQ desk the
// agent builds from them, each pane badged with the tool it came from (`site/overlay.ts`), Flow not connected, then streaming.
// Every pane is a stock one; the tools are PNG stand-ins (`site/shots.json`), not screenshots. "Bring any data": over that desk, what it reads
// (the product's Plan sheet), Unusual Whales linked through the stock link sheet, Flow streaming.
import type { Row } from "@taji/plugin";
import type { components } from "@taji/wire";
import type { LayoutNode, Node } from "@taji/kit/shell/layout";
import linkForms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import pluginRows from "../../../engine/crates/taji/tests/fixtures/wire/plugins.json";
import shots from "./site/shots.json";
import type { FlowsNode, Hand } from "../../src/link/flows";
import { ratioOf } from "../../../plugins/chart/ui/scale";
import { RIGHT_PAD } from "../../../plugins/chart/ui/timescale";
import type { Scene, Tree } from "./scenes";

/** What `scenes.ts` lends: the NQZ26 5m desk (`futuresScene`), the footprint scene (`footprintScene`, for its plugin
 *  row and binding), `quoteBody`, a Claude Code chat's start answer, and the Robinhood book. */
export type SiteKit = {
  futures: Tree;
  footprint: Tree;
  quote: (symbol: string, cls: string, trade: { price: string; size: string }, book: { bid: string; ask: string; bid_size: string; ask_size: string } | null, at?: number) => Tree;
  start: { status: number; body: { session: string } };
  book: { id: string; tree: Tree };
};

/** The film's clock: Wed 9 Dec 2026, 13:18:00 ET. */
export const NOW = Date.UTC(2026, 11, 9, 18, 18) / 1000;
export const WINDOW = { width: 1440, height: 900 };
/** The layout's name once the agent has built it. */
export const MINE = "◆ My Desk";
const PRIOR_CLOSE = 21_236;
/** The price frame a chart of the day holds, 440 points about the bars' middle: the chart centres a `ratio`-locked frame on its fit of the bars, so the frame is set where the chart will put it. */
export function frame(rows: Row[]): [number, number] {
  const mid = (Math.min(...rows.map((one) => one.l)) + Math.max(...rows.map((one) => one.h))) / 2;
  return [mid - 220, mid + 220];
}

/** The five tools, in the order they are attached and read; `pane` the desk's pane each one became, `rows` the two parts its source card ticks. */
const TOOLS = [
  { name: "TradingView", pane: 1, rows: ["Chart layout · 14 parts", "Drawing tools · 110"] },
  { name: "Thinkorswim", pane: 2, rows: ["Active Trader ladder", "45 hotkeys"] },
  { name: "OpenMarket", pane: 4, rows: ["Footprint · bid × ask", "Order book heatmap"] },
  { name: "Unusual Whales", pane: 3, rows: ["Options flow tape", "Sweeps and blocks"] },
  { name: "Robinhood Legend", pane: 5, rows: ["Order ticket", "Buying power, curve"] },
] as const;

/** A seeded uniform in [0, 1). */
export function prng(seed: number) {
  let s = seed;
  return () => ((s = (s * 16807) % 2147483647) - 1) / 2147483646;
}

/** The five stand-ins as the wire carries an image: PNG, base64, in `TOOLS` order. */
const SHOTS = TOOLS.map((tool) => ({ name: tool.name, ...shots[tool.name] }));

/** A shot as the composer and a source card draw it. */
const src = (shot: (typeof SHOTS)[number]) => `data:${shot.mimeType};base64,${shot.data}`;

const QUESTION = "I juggle these five apps to trade NQ. Make them one desk.";
export const ANSWER = "Five tools, one desk: five panes, every read checked.";

export type Frame = [string, unknown];
/** The frames an agent's chat sends on `session`, as `Scene.chats` holds them. */
export function said(session: string) {
  const update = (body: object): Frame => ["update", { sessionId: session, update: body }];
  return {
    asked: (text: string, images?: { mimeType: string; data: string }[]): Frame => ["prompt", { text, mentions: [], ...(images && { images }) }],
    /** Every entry completed; with `running`, the last in progress. */
    plan: (entries: readonly string[], running = false): Frame =>
      update({ sessionUpdate: "plan", entries: entries.map((content, i) => ({ content, status: running && i === entries.length - 1 ? "in_progress" : "completed", priority: "medium" })) }),
    called: (id: string, tool: string, input: object, answer?: object): [Frame, Frame] => {
      const name = `mcp__taji__${tool}`;
      return [
        update({ sessionUpdate: "tool_call", toolCallId: id, title: `taji: ${tool}`, status: "pending", rawInput: input, _meta: { claudeCode: { toolName: name } } }),
        update({ sessionUpdate: "tool_call_update", toolCallId: id, status: "completed", content: [{ type: "content", content: { type: "text", text: JSON.stringify(answer ?? {}) } }] }),
      ];
    },
    answered: (text?: string): Frame[] => [...(text === undefined ? [] : [update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text } })]), ["done", { stopReason: "end_turn" }]],
  };
}

/** A `read/agent` hand working on `session`. */
export const busyHand = (session: string): Hand => ({ session, agent: "claude", name: "Claude Code", state: "working", why: null, last: null, flow: null });

const DESK = root.active;
const CHART = `desk/${DESK}/chart/1`;

type Takeaway = components["schemas"]["Takeaway"];
type ToolSources = components["schemas"]["ToolSources"];
type Fact = Takeaway["facts"][number];
type Posted = Omit<Fact, "to" | "note" | "bars" | "sketch"> & Partial<Pick<Fact, "to" | "note" | "bars" | "sketch">>;
/** The film desk's answer as the agent posts it to `desk/<id>/takeaway`, landed at `NOW`; a fact without `to` is a plain row. */
export const takeaway = ({ facts, ...rest }: Partial<Omit<Takeaway, "facts">> & { headline: string; facts: Posted[] }): Takeaway => ({
  desk: DESK,
  tally: null,
  aside: null,
  next: null,
  asks: [],
  chat: null,
  spotlight: [],
  at_utc: NOW,
  ...rest,
  facts: facts.map((fact) => ({ to: [], note: false, bars: [], sketch: null, ...fact })),
});
const FOOTPRINT = 4;
/** Chart 1's plot in px, as the 1440x900 window lays it out: alone (`site-desk-ask`), and on the built desk. */
const PLOT = { alone: [1330, 705] as [number, number], built: [565, 395] as [number, number] };
const stack = (pane: number): Node => ({ stack: { panes: [pane], active: pane } });
const split = (id: number, dir: "row" | "col", at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
const on = (p: number, tick = 0.25) => Number((Math.round(p / tick) * tick).toFixed(2));

/** NQZ26 5m from 09:30 ET to the bar forming at 13:15: the storyboard's path, down to 21,196 and up to 21,402.25. */
export function day(): Row[] {
  const path: [number, number][] = [[0, 21_240], [10, 21_196], [22, 21_292], [30, 21_262], [44, 21_352], [52, 21_328], [63, 21_402]];
  const n = 46;
  const r = prng(17);
  const start = Date.UTC(2026, 11, 9, 14, 30) / 1000;
  const at = (x: number) => {
    const k = path.findIndex(([px]) => px >= x);
    const [[x0, y0], [x1, y1]] = [path[Math.max(k - 1, 0)]!, path[k]!];
    return x1 === x0 ? y1 : y0 + ((y1 - y0) * (x - x0)) / (x1 - x0);
  };
  let open = 21_238;
  const rows = Array.from({ length: n - 1 }, (_, i): Row => {
    const c = i === n - 2 ? 21_396.25 : on(at((i * 63) / (n - 1)) + (r() - 0.5) * 14);
    const row = { t: start + i * 300, o: open, h: on(Math.max(open, c) + 1 + r() * 6), l: on(Math.min(open, c) - 1 - r() * 6), c, v: Math.round(4_000 + 9_000 * r()) };
    open = c;
    return row;
  });
  return [...rows, { t: start + (n - 1) * 300, o: 21_396.25, h: 21_404.5, l: 21_391, c: 21_402.25, v: 2_180, closed: false }];
}

/** A chart view's fields over the whole day in a `plotW`×`plotH` plot: from the first bar to the last, `frame` high, regular hours. */
export function dayView(rows: Row[], plotW: number, plotH: number) {
  return {
    visible_range: { start_utc: rows[0]!.t, end_utc: rows.at(-1)!.t },
    ratio: ratioOf(-0.5, rows.length - 1 + RIGHT_PAD, ...frame(rows), plotW, plotH),
    session: "regular",
  };
}

/** The trader's own lines, drawn by hand: a rising line under the morning's lows, `support?` and `resistance??`. */
function drawn(): Tree {
  const r = prng(41);
  // A hand's stroke: points along the line, each a little off it.
  const stroke = (from: [string, number], to: [string, number]) =>
    Array.from({ length: 14 }, (_, k) => ({ kind: "time_price", time: Math.round(etAt(from[0]) + ((etAt(to[0]) - etAt(from[0])) * k) / 13), price: from[1] + ((to[1] - from[1]) * k) / 13 + (r() - 0.5) * 2.5 }));
  return {
    [`${CHART}/objects`]: LINES.map(({ id }) => ({ id, kind: "drawing", node: `${CHART}/objects/${id}` })),
    ...Object.fromEntries(
      LINES.map(({ id, label, from, to }) => [`${CHART}/objects/${id}`, { label, primitive: { kind: "drawing", payload: { tool: "brush", points: stroke(from, to) } }, style: { color: 0xffe6e6e6, opacity: 0.85, width: 1, line_style: "solid" } }]),
    ),
  };
}

/** NQZ26's book about `last` at `at`: twenty levels a side a tick apart, its prints and its quote. */
export function book(kit: Pick<SiteKit, "quote">, last: number, at = NOW): Tree {
  const r = prng(21);
  const ns = (t: number) => String(t * 1e9);
  const level = (side: "bid" | "ask", k: number) => ({ symbol: "NQZ26", ts_event: ns(at), ts_init: ns(at), side, level: k, price: String(last + (side === "bid" ? -(k + 1) : k + 1) * 0.25), size: String(Math.round(4 + 30 * r() + (k % 4 === 3 ? 40 : 0))), count: null });
  const depth = [...Array.from({ length: 20 }, (_, k) => level("bid", k)), ...Array.from({ length: 20 }, (_, k) => level("ask", k))];
  const prints = Array.from({ length: 30 }, (_, i) => ({ symbol: "NQZ26", price: String(on(last + 0.25 * Math.round(1.6 * Math.sin(i * 1.7)))), size: String(1 + ((i * 7) % 9)), exchange: null, conditions: [], ts_event: ns(at - 2 * (29 - i)), ts_init: ns(at - 2 * (29 - i)), delayed: false }));
  const [bid, ask] = [depth[0]!, depth[20]!];
  return {
    "get/depth": { provider: "databento", rows: depth },
    "get/trades": { provider: "databento", rows: prints },
    "get/quotes": kit.quote("NQZ26", "future", { price: String(last), size: "2" }, { bid: bid.price, ask: ask.price, bid_size: bid.size, ask_size: ask.size }, at),
  };
}

/** The dealer-gamma levels of the day (`taji-gex.levels`): price stays between the walls, crossing the flip. */
export const WALLS = { call_wall: 21_480, flip: 21_310, put_wall: 21_150 };
/** The session's prints of 350 contracts or more, at Eastern wall-clock times: buyers lifting into the close of the rally. */
export const LARGE = [
  { at: [13, 16, 42], size: 412, price: 21_401.5 },
  { at: [13, 11, 7], size: 388, price: 21_396.25 },
  { at: [13, 0, 31], size: 357, price: 21_372.75 },
].map(({ at: [h, m, s], size, price }) => ({ ts_ms: Date.UTC(2026, 11, 9, h! + 5, m, s), price, size, side: 1 }));
/** The trader's three lines on chart 1, from and to Eastern `HH:MM` and price: drawn by hand off these (`drawn`), tested by the tape (`dayPrints`). */
const LINES: { id: string; label: string | null; from: [string, number]; to: [string, number] }[] = [
  { id: "0199a1b2-0000-7000-8000-0000000051d1", label: null, from: ["09:35", 21_185], to: ["11:40", 21_330] },
  { id: "0199a1b2-0000-7000-8000-0000000051d2", label: "support?", from: ["09:30", 21_224], to: ["13:10", 21_220] },
  { id: "0199a1b2-0000-7000-8000-0000000051d3", label: "resistance??", from: ["10:35", 21_418], to: ["13:15", 21_422] },
];
/** Eastern `HH:MM` on the film's day, UTC s. */
const etAt = (hm: string) => {
  const [h, m] = hm.split(":").map(Number);
  return Date.UTC(2026, 11, 9, h! + 5, m!) / 1000;
};

type Print = { ts_utc: number; ts_ms: number; price: number; size: number; side: number };
const ROW = 2.5;
/** A bar's footprint rows, 2.5 points apart from its low's row to its high. */
const rowsOf = (bar: Row) => Array.from({ length: Math.floor(bar.h / ROW) - Math.floor(bar.l / ROW) + 1 }, (_, k) => (Math.floor(bar.l / ROW) + k) * ROW);

/** A bar's path: open, the near extreme, the far one, close, walked evenly over its `span` s (`spanOf`). */
const pathOf = (bar: Row) => (bar.c >= bar.o ? [bar.o, bar.l, bar.h, bar.c] : [bar.o, bar.h, bar.l, bar.c]);

/** The seconds `bar`'s path walks: its 300, or, for the bar forming at the clock `now`, UTC s, the time it has traded so far. */
export const spanOf = (bar: Row, now = Infinity) => Math.min(300, now - bar.t);

/** Where the bar's path is `s` seconds into the bar. */
export function priceAt(bar: Row, s: number, span = 300): number {
  const path = pathOf(bar);
  const legs = path.slice(1).map((to, i) => Math.abs(to - path[i]!));
  let left = (Math.min(Math.max(s, 0), span - 1) / (span - 1)) * legs.reduce((a, d) => a + d, 0);
  for (let i = 0; i < legs.length; i++) {
    if (left <= legs[i]!) return path[i]! + Math.sign(path[i + 1]! - path[i]!) * left;
    left -= legs[i]!;
  }
  return bar.c;
}

/** When the bar's path first reaches `p`, UTC ms. */
function reach(bar: Row, p: number, span = 300): number {
  const path = pathOf(bar);
  const legs = path.slice(1).map((to, i) => Math.abs(to - path[i]!));
  const whole = legs.reduce((a, d) => a + d, 0) || 1;
  let run = 0;
  for (let i = 0; i < legs.length; i++) {
    const [from, to] = [path[i]!, path[i + 1]!];
    if ((p - from) * (p - to) <= 0) return Math.round((bar.t + ((span - 1) * (run + Math.abs(p - from))) / whole) * 1000);
    run += legs[i]!;
  }
  return (bar.t + span - 1) * 1000;
}

/** The levels traders watch at `t`, UTC s: the walls, the flip and each of the trader's lines where it runs. */
const levelsAt = (t: number) => [
  ...Object.values(WALLS),
  ...LINES.filter(({ from, to }) => etAt(from[0]) <= t && t <= etAt(to[0])).map(({ from, to }) => from[1] + ((to[1] - from[1]) * (t - etAt(from[0]))) / (etAt(to[0]) - etAt(from[0]))),
];

/**
 * The day's `taji-orderflow.prints`, oldest first. Each bar's thin flow: in every footprint row a buyers' and a sellers' print, one side
 * winning the row (the bar's side on most rows),
 * heaped about the bar's body, at the row's middle inside the bar, when the bar's path first reaches it. Its tail: where a bar comes within 4 points of a level
 * (`levelsAt`), two or three prints of 40 to 260 at the level (or the bar's extreme nearest it), by the side that won the bar;
 * where a bar reaches within 10 points under the call wall and closes under it, buyers absorbed: three prints of 8 to 16 bought
 * a few seconds apart in each of its rows there instead, and one of 380 to 640 bought at its high; where such a bar reaches the wall itself,
 * four lifts of 190, 230, 260 and 210 at the wall, 200 ms apart about its path's first touch of it, the stacked size
 * `taji-orderflow.absorption` marks; and `LARGE`'s three. With the clock `now`, UTC s, the forming bar's path walks to it (`spanOf`):
 * the tape so far.
 */
export function dayPrints(bars: Row[], now?: number): Print[] {
  const [r, tail] = [prng(5), prng(61)];
  const print = (ts_ms: number, price: number, size: number, side: number): Print => ({ ts_utc: Math.floor(ts_ms / 1000), ts_ms, price, size, side });
  const prints = bars.flatMap((bar) => {
    const span = spanOf(bar, now);
    const last = (bar.t + span - 1) * 1000;
    const price = rowsOf(bar);
    const up = bar.c >= bar.o;
    const sizes = price.map((p) => Math.round((3 + 24 * r()) * Math.exp(-(((p - (bar.o + bar.c) / 2) / (bar.h - bar.l + ROW)) ** 2) * 3)));
    // A row is won by one side, the bar's on most rows: the other trades at most a fifth of it.
    const won = sizes.map(() => (r() < 0.85) === up);
    const minor = sizes.map((v) => Math.round(v * 0.2 * r()));
    const buy = sizes.map((v, i) => (won[i] ? v : minor[i]!));
    const sell = sizes.map((v, i) => (won[i] ? minor[i]! : v));
    const thin = price.flatMap((row, i) => {
      // The row's middle, inside the bar: a price the row holds.
      const p = on(Math.min(bar.h, Math.max(bar.l, row + ROW / 2)));
      const at = reach(bar, p, span);
      return [print(at, p, buy[i]!, 1), print(at, p, sell[i]!, -1)].filter((one) => one.size > 0);
    });
    const wall = WALLS.call_wall;
    const absorbed = bar.h >= wall - 10 && bar.c < wall;
    const lifted = (absorbed ? price.filter((row) => row + ROW > wall - 10) : []).flatMap((row) => {
      const p = on(Math.min(bar.h, Math.max(bar.l, row + ROW / 2)));
      const at = reach(bar, p, span);
      // Small lifts a few seconds apart: heavy in the row's sum.
      return Array.from({ length: 3 }, (_, k) => print(Math.min(last, at + k * 4_000), p, Math.round(8 + 8 * tail()), 1));
    });
    // The lift Order flow's large prints show: a block bought into the wall that did not carry the bar through it.
    if (absorbed) lifted.push(print(reach(bar, on(bar.h), span), on(bar.h), Math.round(380 + 260 * tail()), 1));
    const tested = levelsAt(bar.t + 150).filter((level) => !(absorbed && level === wall) && level >= bar.l - 4 && level <= bar.h + 4);
    const heavy = tested.flatMap((level) => {
      const p = on(Math.min(bar.h, Math.max(bar.l, level)));
      const at = reach(bar, p, span);
      return Array.from({ length: 2 + Math.floor(2 * tail()) }, () =>
        print(Math.min(last, Math.max(bar.t * 1000, at + Math.round((tail() - 0.5) * 40_000))), p, Math.round(40 + 220 * tail() ** 3), bar.c >= level ? 1 : -1),
      );
    });
    const flow = [...thin, ...lifted, ...heavy];
    if (bar.h < wall || bar.c >= wall) return flow;
    // Centred on the touch: the path moves well under a tick in their 600 ms, so each trades at the wall.
    const touch = reach(bar, wall, span) - 300;
    return [...flow, ...[190, 230, 260, 210].map((size, k) => print(touch + 200 * k, wall, size, 1))];
  });
  const [from, to] = [bars[0]!.t * 1000, (bars.at(-1)!.t + spanOf(bars.at(-1)!, now)) * 1000];
  const large = LARGE.filter((one) => one.ts_ms >= from && one.ts_ms < to).map((one) => print(one.ts_ms, one.price, one.size, one.side));
  return [...prints, ...large].sort((x, y) => x.ts_ms - y.ts_ms);
}

/** `dayPrints` summed by bar, 2.5-point row and side: the `taji-orderflow.footprint` rows the chart folds, a row a bar. */
export function footprintRows(bars: Row[], now?: number): Record<string, unknown>[] {
  const prints = dayPrints(bars, now);
  const of = new Map(bars.map((bar, b) => [bar.t, b]));
  const sums = bars.map((bar) => ({ price: rowsOf(bar), buy: rowsOf(bar).map(() => 0), sell: rowsOf(bar).map(() => 0) }));
  for (const one of prints) {
    const cells = sums[of.get(one.ts_utc - (one.ts_utc % 300))!]!;
    const i = cells.price.indexOf(Math.floor(one.price / ROW) * ROW);
    if (one.side > 0) cells.buy[i]! += one.size;
    else cells.sell[i]! += one.size;
  }
  return bars.map((bar, b) => {
    const { price, buy, sell } = sums[b]!;
    return { ts_utc: bar.t, span_ms: 300_000, price, value: price.map((_, i) => buy[i]! + sell[i]!), buy, sell, unknown: price.map(() => 0), gap: 0 };
  });
}

/** A pane's nodes under chart 1 copied to chart `to`: its view, bars and objects. */
export const chartAs = (tree: Tree, to: number): Tree =>
  Object.fromEntries(
    Object.entries(tree)
      .filter(([key]) => key.startsWith(`desk/${DESK}/chart/1/`))
      .map(([key, value]) => [key.replace(`/chart/1/`, `/chart/${to}/`), value]),
  );

/** NQZ26 5m's footprint on chart `FOOTPRINT`: chart 1's bars without its drawings, the footprint bound, the view on the day's last eight closed bars. */
function footprint(kit: SiteKit, chart1: Tree, rows: Row[]): Tree {
  const chart = `desk/${DESK}/chart/${FOOTPRINT}`;
  const series = kit.footprint[`${CHART}/series`] as { indicators: { id: string; meta: { reads: { product: string; query: string }[] } }[] };
  const binding = { ...series.indicators[0]!, meta: { ...series.indicators[0]!.meta, reads: [{ product: "taji-orderflow.footprint", query: "symbols=future:NQZ26" }] } };
  // Short of the last bar: a window reaching it takes the default margin.
  const seen = rows.slice(-9, -1);
  return {
    ...chartAs(chart1, FOOTPRINT),
    [`${chart}/objects`]: [],
    [`${chart}/series`]: { ...(chart1[`${CHART}/series`] as object), indicators: [binding] },
    [`${chart}/indicators/${binding.id}`]: { ...(kit.footprint[`${CHART}/indicators/${binding.id}`] as object), node: `${chart}/indicators/${binding.id}` },
    [`${chart}/view`]: { ...(chart1[`${CHART}/view`] as object), visible_range: { start_utc: seen[0]!.t - 150, end_utc: seen.at(-1)!.t + 150 }, ratio: null },
    "get/taji-orderflow.footprint": { rows: footprintRows(rows) },
    // Added to the window's plugins, whose rows name each provider (Databento, not its slug `databento`).
    plugins: [...pluginRows, ...(kit.footprint.plugins as unknown[])],
  };
}

/** The storyboard's tape: contract, call, kind, premium in dollars. */
const TAPE = [
  ["QQQ 520C", true, "sweep", 1_240_000],
  ["NDX 21500C", true, "block", 880_000],
  ["QQQ 515P", false, "sweep", 412_000],
  ["QQQ 522C", true, "sweep", 2_060_000],
  ["NDX 21400P", false, "block", 655_000],
  ["QQQ 520C", true, "split", 390_000],
  ["QQQ 518C", true, "sweep", 1_710_000],
  ["QQQ 510P", false, "sweep", 305_000],
  ["NDX 21600C", true, "block", 1_120_000],
  ["QQQ 521C", true, "sweep", 498_000],
] as const;

const compact = (usd: number) => (usd >= 1e6 ? `$${(usd / 1e6).toFixed(2)}M` : `$${Math.round(usd / 1e3)}K`);
/** `ts` as Eastern (UTC-5 in December) HH:MM:SS. */
const eastern = (ts: number) => new Date((ts - 5 * 3600) * 1000).toISOString().slice(11, 19);

/** The `k`th print (cycling `TAPE`) at `ts`, as Flow's columns show it. */
export function print(ts: number, k: number): Record<string, unknown> {
  const [contract, call, kind, premium] = TAPE[k % TAPE.length]!;
  return { ts_utc: ts, time: eastern(ts), contract, call, kind, premium: compact(premium) };
}

/** The tape to just before `now`, a few seconds apart, newest first. */
const flow = (now: number) => TAPE.map((_, i) => print(now - 2 - 4 * i - (i % 3), i));

/** `futuresScene`'s desk on the film's day: chart 1 the day off Databento in a `plot` sized plot with the trader's lines and
 *  the day's change, the Robinhood book, the one layout tab `tab`. */
function base(kit: SiteKit, plot: [number, number], tab: string): Tree {
  const rows = day();
  const last = rows.at(-1)!.c;
  const [series, view] = [kit.futures[`${CHART}/series`] as Record<string, unknown>, kit.futures[`${CHART}/view`] as { settings?: object }];
  return {
    ...kit.futures,
    ...kit.book.tree,
    [`${CHART}/series`]: { ...series, rows, count: rows.length, extent: { first_utc: rows[0]!.t, last_utc: rows.at(-1)!.t }, source: "databento", indicators: [] },
    [`${CHART}/view`]: { ...view, bar_count: rows.length, ...dayView(rows, ...plot), settings: { ...view.settings, bar_change: false, day_change: true } },
    ...drawn(),
    "quotes/NQZ26": { symbol: "NQZ26", last: String(last), as_of: NOW, prev_close: String(PRIOR_CLOSE), change: (last - PRIOR_CLOSE).toFixed(2), change_pct: (((last - PRIOR_CLOSE) / PRIOR_CLOSE) * 100).toFixed(4), session: "regular", session_change: null, session_change_pct: null, next: null },
    "data/liveness": feeds(1),
    [`desk/${DESK}/layouts`]: [{ id: 1, name: tab, active: true, symbol: "NQZ26", timeframe: "5m" }],
  };
}

type Fed = components["schemas"]["Fed"];
/** What My Desk reads, as `data/hub` opens each: NQ's bars, NQ's 1-minute bars under the footprint, QQQ's under the flow, the rates' days. */
const FEEDS: Pick<Fed, "provider" | "symbol" | "timeframe">[] = [
  { provider: "databento", symbol: "NQZ26", timeframe: "5m" },
  { provider: "databento", symbol: "NQZ26", timeframe: "1m" },
  { provider: "schwab", symbol: "QQQ", timeframe: "1m" },
  { provider: "fred", symbol: "DGS10", timeframe: "D" },
];

/** `data/liveness` with My Desk's first `n` feeds open and live. */
export const feeds = (n: number): components["schemas"]["Liveness"] => ({
  state: "live",
  last_tick_utc: NOW,
  upstreams: FEEDS.slice(0, n).map((one) => ({ ...one, state: "live", last_tick_utc: NOW })),
  down: [],
});

type Link = components["schemas"]["Link"];
/** `link` as chapter 2 moves it: the sources My Desk reads, Unusual Whales once `uw`, Alpaca's paper and TradeStation's listed
 *  accounts bound, and Robinhood's (the book's account) once `robinhood`. */
export function readsLink(link: Link, uw: boolean, robinhood: boolean): Link {
  const on = { enabled: true, expired: false, tier: "plan" };
  const book = link.accounts.find((row) => row.brokerage === RH)!;
  const alpaca = root.link.accounts.find((row) => row.brokerage === "alpaca")! as Link["accounts"][number];
  const tradestation = { ...book, id: "tradestation_2290", brokerage: "tradestation", alias: "TradeStation ····2290", tail: "2290", record: "tradestation", classes: ["equity", "option", "future"] };
  const bound = (row: Link["accounts"][number], is: boolean) => ({ ...row, bound: is, state: is ? ("bound" as const) : ("unbound" as const) });
  return {
    ...link,
    accounts: [
      ...link.accounts.filter((row) => row.id !== alpaca.id && row.id !== tradestation.id).map((row) => (row.id === book.id ? bound(row, robinhood) : row)),
      bound(alpaca, true),
      bound(tradestation, true),
    ],
    data: { databento: on, schwab: on, fred: on, [UW]: uw ? on : null },
  };
}

/** Robinhood's form and the brokerage of the book's account: Connect on its row opens the link sheet for it. */
export const RH = "robinhood-agentic";
type Item = components["schemas"]["RecipeItem"];
const need = (product: string, asks: string[], would: string[], fresh: "realtime" | "delayed" | "close", back: string | null = null) => ({
  need: { product, span: "history", fresh, back },
  class: null,
  asks,
  would,
});
/** What My Desk reads, as `desks/new`'s `dry` plans it off `link`: its panes' reads, Flow's waiting on Unusual Whales until linked. */
export function readsPlan(link: unknown): components["schemas"]["DeskFounded"] {
  const uw = (link as Link).data[UW] != null;
  const pane = (n: number, id: string, title: string, sentence: string, needs: Item["needs"], state: Item["state"] = "ready"): Item => ({ path: `layouts[0].pane[${n}]`, kind: "pane", id, title, state, needs, sentence });
  const items = [
    pane(0, "chart", "Chart", "Ready: bars from Databento", [need("bars", ["databento"], [], "realtime", "10y")]),
    pane(1, "footprint", "Footprint", "Ready: trades from Databento", [need("trades", ["databento"], [], "realtime")]),
    pane(2, "ladder", "Ladder", "Ready: order book from Databento", [need("depth", ["databento"], [], "realtime")]),
    uw
      ? pane(3, "taji.table", "Flow", "Ready: option flow from Unusual Whales", [need("option_flow", [UW], [], "realtime")])
      : pane(3, "taji.table", "Flow", "Needs option flow: link Unusual Whales", [need("option_flow", [], [UW], "realtime")], "no_data"),
    pane(4, "strikes", "Strikes", "Ready: chains from Schwab", [need("chains", ["schwab"], [], "delayed")]),
    pane(5, "calendar", "Calendar", "Ready: economic series from FRED", [need("economic", ["fred"], [], "close", "10y")]),
  ];
  return { desk: null, path: null, recipe: null, text: null, items };
}

/** Unusual Whales: its plugin, form and provider id. A fixture row only, its plugin not yet built. */
export const UW = "unusual-whales";

/** The desk's book's day as the ticket's Today line reads it: three NQZ26 round trips closed today (ET hour and minute out,
 *  and the side), each over its bar closes, as the kernel's `analytics` states their running total. Stated, not as fills: a
 *  fill would draw its execution on the chart. */
const ROUND_TRIPS: { open: [number, number]; close: [number, number]; side: 1 | -1 }[] = [
  { open: [9, 45], close: [10, 10], side: 1 },
  { open: [11, 15], close: [11, 40], side: -1 },
  { open: [12, 30], close: [12, 55], side: 1 },
];

function closedToday(account: string, rows: Row[]): Tree {
  // 09:45 ET on the 9th is 14:45Z: EST is five hours behind.
  const at = ([h, m]: [number, number]) => Date.UTC(2026, 11, 9, h + 5, m) / 1000;
  const close = (t: number) => rows.find((row) => row.t === t)!.c;
  let total = 0;
  const curve = ROUND_TRIPS.map((trade) => {
    total += trade.side * (close(at(trade.close)) - close(at(trade.open))) * 20;
    return { at: at(trade.close), pnl: total.toFixed(2) };
  });
  const gains = curve.map((point, i) => Number(point.pnl) - Number(curve[i - 1]?.pnl ?? 0));
  const [wins, losses] = [gains.filter((g) => g > 0), gains.filter((g) => g < 0)];
  const sum = (xs: number[]) => xs.reduce((n, x) => n + x, 0);
  return {
    [`trading/${account}/analytics`]: {
      trades: curve.length,
      wins: wins.length,
      losses: losses.length,
      unpriced: 0,
      win_rate: ((wins.length * 100) / curve.length).toFixed(2),
      gross_profit: sum(wins).toFixed(2),
      gross_loss: sum(losses).toFixed(2),
      net: total.toFixed(2),
      fees: null,
      profit_factor: null,
      expectancy: (total / curve.length).toFixed(2),
      reward_risk: null,
      max_drawdown: "0",
      curve,
      drawdowns: [],
    },
  };
}

/** The built desk in the canvas's 24 lines: the chart over its footprint, the ladder, then Flow over the ticket; `flowing` Flow's prints, else Flow
 *  `no_data`, its pane row naming Unusual Whales as the provider that would serve it. */
function built(kit: SiteKit, flowing: boolean): Tree {
  const chart1 = base(kit, PLOT.built, MINE);
  const rows = (chart1[`${CHART}/series`] as { rows: Row[] }).rows;
  const was = kit.futures[`desk/${DESK}/layout`] as LayoutNode;
  const props = {
    source: { product: "option_flow", words: { symbols: "equity:QQQ,index:NDX", from: String(NOW - 3600) } },
    columns: [
      { column: "time", label: "Time", format: "text" },
      { column: "contract", label: "Contract", format: "text" },
      { column: "kind", label: "Kind", format: "text" },
      { column: "premium", label: "Premium", format: "text" },
    ],
    sort: null,
  };
  const layout: LayoutNode = {
    ...was,
    layout: {
      kind: "tree",
      value: { root: split(10, "row", 11, split(11, "col", 15, stack(1), stack(FOOTPRINT)), split(12, "row", 16, stack(2), split(13, "col", 13, stack(3), stack(5)))), focused: 1 },
    },
    chart_pane_id: 1,
    panes: ([
      ...was.panes,
      { paneId: 2, kind: "ladder" },
      {
        paneId: 3,
        kind: "taji.table",
        props,
        title: "Options flow · QQQ, NDX",
        ...(flowing ? { state: "ready", sentence: null } : { state: "no_data", sentence: "Needs option flow on equities: link Unusual Whales", would: [UW] }),
      },
      { paneId: FOOTPRINT, kind: "chart", symbol: "NQZ26", timeframe: "5m" },
      { paneId: 5, kind: "ticket", title: "Order ticket" },
    ] as LayoutNode["panes"]).map((pane) => ({ ...pane, from: TOOLS.find((tool) => tool.pane === pane.paneId)!.name })),
  };
  return {
    ...chart1,
    ...footprint(kit, chart1, rows),
    ...book(kit, rows.at(-1)!.c),
    ...closedToday(kit.book.id, rows),
    "trading/orders/future/route": { account: kit.book.id },
    [`desk/${DESK}/layout`]: layout,
    "get/option_flow": { provider: UW, rows: flowing ? flow(NOW) : [] },
  };
}

/** The question with its five images. */
const asked = (session: string) => said(session).asked(QUESTION, SHOTS.map(({ mimeType, data }) => ({ mimeType, data })));

/** The agent's turn: the question with its five images, the first chapter's statuses, the answer. */
function turn(session: string): Frame[] {
  const s = said(session);
  return [asked(session), s.plan(CH1), ...s.answered(ANSWER)];
}

/** Unusual Whales' key form, as `link/forms` would serve its plugin's: FRED's shape with its own words. */
const FRED = linkForms.forms.find((one) => one.form === "fred")!;
const UW_FORM = {
  ...FRED,
  form: UW,
  plugin: UW,
  title: "Unusual Whales",
  brief: {
    need: "An Unusual Whales API key from your account.",
    never: "Unusual Whales is data, not a brokerage: this key places no orders and reads no account.",
    reads: "Taji reads options flow only.",
    why: "Options flow: each large print on the names your desk watches.",
  },
  risk: null,
  sources: [["Get an API key", "https://unusualwhales.com/settings/api"]],
  steps: [],
  post: { route: "link/data/link", body: { provider: UW } },
};

const flowOf = (form: string, title: string, step: FlowsNode[string]["steps"][number], after: string, done: boolean): FlowsNode[string] => ({
  title,
  plugin: form,
  form,
  prompt: null,
  steps: [{ ...step, done }],
  carried: [],
  done,
  at: null,
  after: done ? after : null,
  after_open: null,
  can: null,
  hand: null,
});

/** The link sheet's reads for Unusual Whales and Robinhood: Unusual Whales' form among the served ones, each flow on its first step, or `done` with what follows. */
const linkFlows = (uw: boolean, robinhood: boolean): Tree => ({
  "link/forms": { forms: [...linkForms.forms, UW_FORM] },
  flows: {
    [UW]: flowOf(UW, "Unusual Whales", { id: "type", kind: "type", title: FRED.next, say: FRED.lede, open: null, fails: [], done: false, yours: false }, "Stored in the kernel. The app and your agent get the flow, never the key.", uw),
    [RH]: flowOf(RH, "Robinhood", { id: "sign_in", kind: "sign_in", title: "Sign in to Robinhood in Chrome", say: "Sign in on Robinhood's page in Chrome.", open: null, fails: [], done: false, yours: true }, "Your password and MFA stay in Chrome; Taji keeps the session token.", robinhood),
  } satisfies FlowsNode,
});

/** The second chapter's statuses. */
export const CH2 = [
  "Read what My Desk needs · 5 of 6 ready",
  "Wrote the Unusual Whales source · runs in the kernel",
  "Key stored in the kernel",
  "Linked Robinhood · you approve every order",
];
export const LINKED_ANSWER = "All six reads ready. Every row is kept as it was known at the time.\n\nSo no test can see the future.";

/** The first chapter's turn going on into the second: Flow focused, four sources connected, the fifth written and keyed, Robinhood linked, the answer. */
function wired(session: string): Frame[] {
  const s = said(session);
  return [
    ...turn(session).slice(0, -2),
    ...s.called("t2", "call", { route: `verb/desk/${DESK}/layout/focus_pane`, body: { pane_id: FLOW } }, { node: `desk/${DESK}/layout`, pane_ids: [] }),
    s.plan(CH2),
    ...s.answered(LINKED_ANSWER),
  ];
}

/** The first chapter's statuses. */
export const CH1 = [
  "TradingView: chart layout · 14 parts",
  "Thinkorswim: active trader ladder",
  "OpenMarket: footprint · bid × ask",
  "Unusual Whales: options flow tape",
  "Robinhood Legend: order ticket",
  "Dry run: 4 of 5 panes ready, Flow needs Unusual Whales",
  "Built My Desk",
];
/** The five screens as the composer shows them attached. */
const ATTACHED = SHOTS.map((shot) => ({ name: shot.name, src: src(shot) }));

/** The five tools as the agent posts them to `ui/sources`: each the question's image of that index, its two parts. */
export const sourcesOf = (session: string): ToolSources => ({
  desk: DESK,
  items: TOOLS.map((tool, image) => ({ name: tool.name, image, parts: [...tool.rows] })),
  chat: { session, agent: "claude", name: "Claude Code" },
  at_utc: NOW,
});
/** The agent's post of `SOURCES`, as its chat holds it. */
const sourcesCall = (session: string) => said(session).called("t0", "call", { route: "verb/ui/sources", body: sourcesOf(session) }, sourcesOf(session));

/** The kernel's `events` row for the agent's `desks/new`, as the strip reads it. */
const NEW_DESK = {
  seq: 2,
  at_utc: NOW,
  kind: "acted",
  title: "new desk",
  who: "agent",
  desk: DESK,
  words: null, order: null, side: null, qty: null, price: null, stop: null, was: null, instrument: null, source: null, sent_by: null, account: null, approval: null, venue: null, agent: null, call: null, node: null, undo: null, client: null, session: null,
};

const BUILT = takeaway({
  tally: "5 tools · 1 desk",
  headline: "Five tools, one desk: **five** panes, every read checked.",
  facts: [
    { tone: "ink", label: "Read", value: "**10** parts across 5 screenshots" },
    { tone: "up", label: "Checked", value: "**4** ready · Flow needs Unusual Whales" },
  ],
  next: "Next: what it needs to read.",
});

/** Flow, the pane Unusual Whales feeds. */
const FLOW = 3;
const LINKED = takeaway({
  tally: "6 of 6 ready",
  headline: "All **six** reads ready. Every row is kept as it was known at the time.",
  facts: [
    { tone: "down", label: "Unusual Whales", value: "**key** held by the kernel", to: [{ pane: FLOW, price: null }] },
    { tone: "up", label: "Brokerage", value: "**Robinhood** linked: you approve every order" },
  ],
  next: "So no test can see the future.",
  spotlight: [FLOW],
});

/** The eight scenes, over `kit`. */
export function siteScenes(kit: SiteKit): Scene[] {
  const session = kit.start.body.session;
  const agent = {
    url: "?view=desk",
    book: kit.book.id,
    seat: true as const,
    now: NOW,
    ...WINDOW,
    // The left bar closed for the desk's room; the float closed, its chat kept; the agent's acts unannounced (Sounds' Who),
    // as the working card and the readout already say them.
    settings: { "taji.bar": "closed", "taji.agent": "", "taji.agent.adapter": "claude", "taji.sounds": { who: { agent: false } } },
    answers: { "agent/start": kit.start },
  };
  const adapters = {
    "agent/adapters": [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }],
    [`agent/chats/${DESK}`]: [{ session, agent: "claude", title: null, at: null, pinned: false }],
  };
  const s = said(session);
  const busy = [busyHand(session)];
  const desk = (flowing: boolean): Tree => ({ ...built(kit, flowing), ...adapters });
  const alone = { ...base(kit, PLOT.alone, "Layout 1"), ...adapters };
  const linking = (tree: Tree, uw: boolean, robinhood: boolean): Tree => ({
    ...tree,
    link: readsLink(tree.link as Link, uw, robinhood),
    desks: (tree.desks as { name: string }[]).map((row) => ({ ...row, name: "My Desk" })),
    [`desk/${DESK}/recipe`]: { recipe: { name: "My Desk", layouts: [] }, left_out: [] },
    "trading/tradestation_2290/draft": null,
    "trading/tradestation_2290/ticket": { staged: false },
  });
  return [
    {
      id: "site-desk-ask",
      title: "The landing film's desk, asked: NQZ26 5m alone, five tools' screens attached in the composer and the ask to make them one desk typed, unsent",
      ...agent,
      tree: alone,
      chats: { [DESK]: { session, frames: [] } },
      film: { composer: { text: QUESTION, shots: ATTACHED } },
    },
    {
      id: "site-desk-open",
      title: "The landing film's desk, being read: NQZ26 5m alone, the five tools' cards on the working card over the thread's first three reads",
      ...agent,
      tree: { ...alone, "ui/sources": sourcesOf(session) },
      chats: { [DESK]: { session, frames: [asked(session), ...sourcesCall(session), s.plan(CH1.slice(0, 3))] } },
      hands: busy,
    },
    {
      id: "site-desk-built",
      title: "The landing film's desk, built: NQZ26's chart over its footprint, the ladder, Flow not connected over the ticket, each pane badged with its tool",
      ...agent,
      tree: { ...desk(false), ...linkFlows(false, false), [`desk/${DESK}/takeaway`]: BUILT, events: { seq: 1, rows: [] } },
      chats: { [DESK]: { session, frames: turn(session) } },
      frames: [{ event: "changed", path: "events", set: { events: { seq: 2, rows: [NEW_DESK] } } }],
    },
    {
      id: "site-desk-working",
      title: "The landing film's desk, being built: the agent's thread above the orb, its last status working, the readout saying 'new desk'",
      ...agent,
      tree: { ...desk(false), ...linkFlows(false, false), events: { seq: 1, rows: [] } },
      chats: { [DESK]: { session, frames: [asked(session), s.plan(CH1, true)] } },
      hands: busy,
      frames: [{ event: "changed", path: "events", set: { events: { seq: 2, rows: [NEW_DESK] } } }],
    },
    {
      id: "site-desk-flow",
      title: "The landing film's desk with its key linked: Flow streaming QQQ and NDX prints",
      ...agent,
      tree: desk(true),
      chats: { [DESK]: { session, frames: turn(session) } },
    },
    {
      id: "site-data-sheet",
      title: "The landing film's data: over the built desk, What My Desk reads, Flow waiting on Unusual Whales, Robinhood with Connect",
      ...agent,
      plan: readsPlan,
      tree: { ...linking(desk(false), false, false), ...linkFlows(false, false) },
      chats: { [DESK]: { session, frames: turn(session).slice(0, -2) } },
      hands: busy,
    },
    {
      id: "site-data-link",
      title: "Unusual Whales picked from the provider button filling Flow: the link sheet for it, its key pasted, masked",
      ...agent,
      tree: { ...desk(false), ...linkFlows(false, false) },
      chats: { [DESK]: { session, frames: turn(session) } },
      press: ["Unusual Whales", "Continue"],
      enter: { selector: '[data-eid="link.sheet.key"]', text: "uw_live_3f9a61c07d2e48b5a1e97f2c" },
    },
    {
      id: "site-data-linked",
      title: "Unusual Whales and Robinhood linked: all six reads ready, Flow streaming behind the sheet",
      ...agent,
      plan: readsPlan,
      tree: { ...linking(desk(true), true, true), ...linkFlows(true, true), "data/liveness": feeds(FEEDS.length), [`desk/${DESK}/takeaway`]: LINKED },
      chats: { [DESK]: { session, frames: wired(session) } },
    },
  ];
}
