// The landing film's chapters 4 and 5, "Measured in the open" and "Understand your edge", on chapter 3's desk (`site-tools-built`):
// the call-wall study (`siteStudy.ts`) served at its desk node and drawn by stock `taji.card` panes, one part each: the head in
// the code card's place, then its distribution, nearest days, today against them and splits. The chart's replays are stock
// `taji.path_bands` and `taji.path_fan` over `get/taji.paths`, the rows the kernel would serve off the same run.
import type { Row } from "@taji/plugin";
import type { components } from "@taji/wire";
import { EQUITY, type Spec } from "@taji/kit/chart/instrument";
import type { LayoutNode, Node } from "@taji/kit/shell/layout";
import type { SplitCard, StudyRun, Tally } from "@taji/kit/state/study";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import { signed } from "../../../plugins/stock/ui/Distribution";
import type { Scene, Tree } from "./scenes";
import { day, NOW, takeaway, WALLS } from "./site";
import { CALL_WALL_BADGE, CARD, CHART } from "./siteLevels";
import { ID, N, paths, study } from "./siteStudy";

type Binding = { id: string; layer: string; name: string; product: string; query: string; style: Record<string, unknown> };
type On = { symbol: string; timeframe: string; rows: Row[]; spec: Spec };
type Pane = LayoutNode["panes"][number];

/** What `scenes.ts` lends: chapter 3's built desk (`site-tools-built`) and `layersChart`. */
export type EdgeKit = {
  desk: Scene;
  layered: (layers: Binding[], plugins: unknown[], products: Record<string, Record<string, unknown>[] | Record<string, unknown>>, on: On) => Tree;
};

const DESK = root.active;
/** Where the desk serves the film's study, as `GET /read/desk/<id>/studies/<sid>`. */
export const STUDY_NODE = `desk/${DESK}/studies/${ID}`;
const TITLE = "Call wall · session zones";

const stack = (pane: number): Node => ({ stack: { panes: [pane], active: pane } });
const split = (id: number, dir: "row" | "col", at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
const [DISTRIBUTION, SIMILAR, LIKE, ODDS_PANE] = [30, 31, 32, 33];

/** The film's study card: the `taji.card` pane showing its study's head. */
export const isHead = (pane: Pane) => (pane.props as { part?: string } | undefined)?.part === "head";
const of = (t: Tally) => `${t.hits} of ${t.n}`;
/** `of`, its hits the figure a fact bolds. */
const ofMarked = (t: Tally) => `**${t.hits}** of ${t.n}`;
const whole = (run: StudyRun) => run.card!.rows[0]!;
/** Whole signed dollars: `+$529`, `−$40`. */
const dollars = (v: number) => `${v < 0 ? "−" : "+"}$${Math.abs(Math.round(v)).toLocaleString("en-US")}`;
const side = (split: SplitCard, above: boolean) => split.rows.find((row) => row.above === above)!.all;

/** `tree` with `run` served, the call wall's badge as the kernel words it off the run's first row, and its head in the code
 *  card's place, badged `badge`. */
export function carded(tree: Tree, run: StudyRun, badge: components["schemas"]["Badge"]): Tree {
  const was = tree[`desk/${DESK}/layout`] as LayoutNode;
  const row = whole(run);
  return {
    ...tree,
    [STUDY_NODE]: run,
    [CALL_WALL_BADGE]: {
      tested: true,
      text: `tested on future:NQZ26, Crossing Up call_wall: ${row.lead}: ${row.verdict}`,
      short: of(row.all),
      study: ID,
      at_utc: badge.at_utc,
    } satisfies components["schemas"]["Badge"],
    [`desk/${DESK}/layout`]: {
      ...was,
      panes: was.panes.map((pane) => ((pane.props as { indicator?: string } | undefined)?.indicator ? { paneId: pane.paneId, kind: "taji.card", props: { study: ID, part: "head" }, title: TITLE, badge } : pane)),
    },
  };
}

/** The desk's tree, carded, with the study's bands and fan bound on its chart over its `get/taji.paths` rows, the nearest days lit or not. */
function tested(kit: EdgeKit, run: StudyRun, lit: boolean): Tree {
  const rows = day();
  const tree = carded(kit.desk.tree, run, { tested: true, text: `tested: ${of(whole(run).all)}`, study: ID, at_utc: rows.at(-1)!.t });
  const chart = `desk/${DESK}/chart/${(tree[`desk/${DESK}/layout`] as LayoutNode).chart_pane_id}`;
  const query = `symbols=future:NQZ26&study=${ID}`;
  const bindings: Binding[] = [
    { id: "0199a1b2-0000-7000-8000-0000000008a2", layer: "taji.path_bands", name: "Path bands", product: "taji.paths", query, style: { labels: false, path: "flat" } },
    { id: "0199a1b2-0000-7000-8000-0000000008a4", layer: "taji.path_fan", name: "Path fan", product: "taji.paths", query, style: lit ? {} : { lit: "" } },
  ];
  const layered = kit.layered(bindings, [], {}, { symbol: "NQZ26", timeframe: "5m", rows, spec: { ...EQUITY, class: "future", tick: 0.25, multiplier: 20 } });
  const bound = (layered[`desk/${DESK}/chart/1/series`] as { indicators: unknown[] }).indicators;
  const series = tree[`${chart}/series`] as { indicators: unknown[] };
  return {
    ...tree,
    "get/taji.paths": { rows: paths(run, NOW) },
    [`${chart}/series`]: { ...series, indicators: [...series.indicators, ...bound] },
    ...Object.fromEntries(bindings.map(({ id }) => [`${chart}/indicators/${id}`, layered[`desk/${DESK}/chart/1/indicators/${id}`]])),
  };
}

/** Chapter 5's layout, each a part of the one study: beside the chart, Distribution over Like today, their wide figures each in a
 *  short pane; along the bottom the card's head, no wider than the takeaway docked over it (420 px), the nearest days and the splits, which read as rows. */
function splitLayout(tree: Tree): LayoutNode {
  const was = tree[`desk/${DESK}/layout`] as LayoutNode;
  const chart = was.chart_pane_id!;
  const card = was.panes.find(isHead)!;
  const part = (paneId: number, part: string, label: string): Pane => ({ paneId, kind: "taji.card", props: { study: ID, part }, title: `${label} · ${TITLE}` });
  return {
    ...was,
    layout: {
      kind: "tree",
      value: {
        root: split(40, "col", 15, split(41, "row", 16, stack(chart), split(44, "col", 9, stack(DISTRIBUTION), stack(LIKE))), split(42, "row", 7, stack(card.paneId), split(43, "row", 14, stack(SIMILAR), stack(ODDS_PANE)))),
        focused: chart,
      },
    },
    panes: [
      was.panes.find((pane) => pane.paneId === chart)!,
      card,
      part(DISTRIBUTION, "distribution", "Distribution"),
      part(SIMILAR, "near", "Most similar days"),
      part(LIKE, "today", "Like today"),
      part(ODDS_PANE, "splits", "What moves the odds"),
    ],
  };
}

/** The verdict, at the wall the replays leave from, the chart and the card lit. */
function verdict(run: StudyRun) {
  const { all, edge } = whole(run);
  const gamma = run.card!.splits![0]!;
  return takeaway({
    tally: `${all.n} touches · 1 verdict`,
    headline: `Yes. At the wall, **${all.hits}** of **${all.n}** touches closed back under.`,
    facts: [
      { tone: "up", label: "γ+ days", value: `${ofMarked(side(gamma, true))} · too few to rate`, to: [{ pane: CHART, price: WALLS.call_wall }] },
      { tone: "accent", label: "Short at the wall", value: `**${Math.round((100 * edge!.wins) / all.n)}%** win rate · **${dollars(edge!.usd!)}** a contract, before costs` },
    ],
    aside: null,
    next: "Next: every day like today, side by side.",
    spotlight: [CHART, CARD],
  });
}

/** What the nearest days did, at Most similar days, the four parts lit, posted from `chat` with chapter 5's asks. */
function nearest(run: StudyRun, chat: components["schemas"]["ChatRef"]) {
  const { all, distribution } = whole(run);
  const { days } = run.card!.near!;
  return takeaway({
    tally: `${all.n} days · 1 split matters`,
    headline: "Most days like today turned back. The misses were **negative-gamma** days.",
    facts: [
      { tone: "accent", label: "Median", value: `**${signed(distribution!.quantiles[2]!)}** pts, 30 min later` },
      { tone: "ink", label: `${days.length} nearest`, value: `**${days.filter((one) => one.hit).length}** turned back`, to: [{ pane: SIMILAR, price: null }] },
    ],
    aside: null,
    next: null,
    asks: [...SPLITTING.asks],
    chat,
    spotlight: [DISTRIBUTION, SIMILAR, LIKE, ODDS_PANE],
  });
}

/** Why the wall held, posted from `chat` with the recount as its ask: the card says it and compares γ+ and γ− days in two bars,
 *  then positive gamma is pinned as a note over What moves the odds and the call wall under its level, each with its sketch. */
function explain(run: StudyRun, chat: components["schemas"]["ChatRef"]) {
  const gamma = run.card!.splits![0]!;
  return takeaway({
    tally: "2 ideas · from your desk",
    headline: "Why the wall held: dealers here hedge **against** the move, and the **call wall** is where that hedging is heaviest.",
    facts: [
      {
        tone: "ink",
        label: "How they meet",
        value: "Turned back at the wall",
        bars: [
          { tone: "up", label: "γ+ days", hits: side(gamma, true).hits, of: side(gamma, true).n },
          { tone: "down", label: "γ− days", hits: side(gamma, false).hits, of: side(gamma, false).n },
        ],
      },
      {
        tone: "up",
        label: "Positive gamma",
        value: "Dealers sell rallies and buy dips, so moves stall.",
        note: true,
        sketch: { path: [0, 19, -18, 13, -12, 8, -6, 4, -2, 1], level: null },
        to: [{ pane: ODDS_PANE, price: null }],
      },
      {
        tone: "accent",
        label: `Call wall · ${WALLS.call_wall.toLocaleString("en-US")}`,
        value: "Most call gamma. Hedging pushes back hardest here.",
        note: true,
        sketch: { path: [6, 12, 20, 26, 34, 42, 44, 39, 32, 35, 29, 26], level: 45 },
        to: [{ pane: CHART, price: WALLS.call_wall }],
      },
    ],
    next: null,
    asks: [...SPLITTING.explain.asks],
    chat,
    spotlight: [CHART, ODDS_PANE],
  });
}

/** Chapter 4's question and its statuses. */
export const TESTING = {
  ask: "Do they hold?",
  entries: [`Replayed ${N} touches since 12 Jan`, "No look-ahead: entry at the next bar"],
};

const ASKS = ["What's positive gamma, and the call wall?", "Try 15 minutes"];
const RECOUNT = "Positive-gamma days, alert me at the wall";
/** Chapter 5's question, its statuses, its asks (the first pressed), the explanation that ask starts (its status and its own
 *  ask, pressed next) and the recount that one starts (its question and status, which chapter 6 opens on). */
export const SPLITTING = {
  ask: "Show me every day like today",
  entries: [`Matched today on 6 things · ${N} days`, `Split the ${N} touches 4 ways`],
  asks: ASKS,
  explain: { entry: "Reading the regime and the walls", asks: [RECOUNT] },
  recount: { ask: RECOUNT, entry: "Recounting on positive-gamma days" },
};

/** Chapter 5's "Positive gamma" fact pinning that row of What moves the odds (`row`), as a chip with its connector: the pane's row in view, or, in a short pane scrolled down, out of view past its top edge. */
function pinned(kit: EdgeKit, run: StudyRun, five: Tree, scrolled: boolean): Scene {
  const chat = { session: kit.desk.chats![DESK]!.session, agent: "claude", name: "Claude Code" };
  const [gamma] = run.card!.splits!;
  const above = side(gamma!, true);
  const layout = splitLayout(five);
  const { root: tree } = (layout.layout as { value: { root: { split: { a: Node; b: Node } } } }).value;
  const short = scrolled ? { ...layout, layout: { ...layout.layout, value: { ...(layout.layout as { value: object }).value, root: split(45, "col", 18, tree.split.a, tree.split.b) } } } : layout;
  return {
    ...kit.desk,
    id: scrolled ? "site-edge-row-scrolled" : "site-edge-row",
    title: `Chapter 5's Positive gamma fact ringing its row of What moves the odds, its connector from the fact${scrolled ? ", the row scrolled out of its short pane: a strip at the pane's top edge reads the row, ringed" : ""}`,
    tree: {
      ...five,
      [`desk/${DESK}/layout`]: short,
      [`desk/${DESK}/takeaway`]: takeaway({
        tally: "4 splits · 1 matters",
        headline: "The wall held best on **positive-gamma** days.",
        facts: [
          { tone: "up", label: "Positive gamma", value: `${ofMarked(above)} turned back`, to: [{ pane: ODDS_PANE, price: null, row: "Positive gamma" }] },
          { tone: "ink", label: "Negative gamma", value: `${ofMarked(side(gamma!, false))} · too few to rate` },
        ],
        asks: [ASKS[0]!],
        chat,
        spotlight: [CHART, ODDS_PANE],
      }),
    },
    ...(scrolled && { scroll: { selector: `.pane[data-pane-id="${ODDS_PANE}"] .pane-body`, top: 400 } }),
  };
}

/** The two scenes, over `kit`, and the row pin's two. */
export function siteEdgeScenes(kit: EdgeKit): Scene[] {
  const run = study(day());
  const four = tested(kit, run, false);
  const five = tested(kit, run, true);
  const chat = { session: kit.desk.chats![DESK]!.session, agent: "claude", name: "Claude Code" };
  return [
    {
      ...kit.desk,
      id: "site-edge-tested",
      title: `The landing film's call wall, tested: NQ day trading with the 34 replays fanned from the last bar on the chart and the study card's head in the code's place, tested: ${of(whole(run).all)}`,
      tree: { ...four, [`desk/${DESK}/takeaway`]: verdict(run) },
    },
    {
      ...kit.desk,
      id: "site-edge-split",
      title: "The landing film's call wall, split: the chart with the five nearest days' replays, the card's head, then its Distribution, Most similar days, Like today and What moves the odds, each a part pane",
      tree: { ...five, [`desk/${DESK}/layout`]: splitLayout(five), [`desk/${DESK}/takeaway`]: nearest(run, chat) },
    },
    {
      ...kit.desk,
      id: "site-edge-explain",
      title: "The landing film's two terms explained: the split desk, the agent's card on why the wall held with its two bars, positive gamma pinned over What moves the odds and the call wall under its level, the recount as its ask",
      tree: { ...five, [`desk/${DESK}/layout`]: splitLayout(five), [`desk/${DESK}/takeaway`]: explain(run, chat) },
    },
    pinned(kit, run, five, false),
    pinned(kit, run, five, true),
  ];
}
