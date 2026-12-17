// The landing film's call-wall study as `GET /read/desk/<id>/studies/<sid>` would serve it: NQZ26 crossing up through
// its call wall, judged six 5m bars on, 34 sessions. Hand-built, not computed: the storyboard's counts in the wire's
// shapes, its strings in `stat.rs`' words and its constants the `desk-study` fixture's; only the bands are computed off
// the hand-made lines, as a run takes them. `siteStudy.test.ts` holds it to what a run would serve.
import type { Row } from "@taji/plugin";
import type { Edge, Period, SplitCard, StudyCard, StudyRow, StudyRun, Tally } from "@taji/kit/state/study";
import fixture from "../../../engine/crates/taji/tests/fixtures/wire/desk-study.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import { prng, WALLS } from "./site";

export const ID = "0199a1b2-0000-7000-8000-0000000008a1";

const LEVELS = "taji-gex.levels";
const FLOOR = 30;
const BARS = 6;
/** NQ's dollars a point a contract. */
const MULTIPLIER = 20;
const FROM = -110;
const WIDTH = 10;
const COUNTS = [1, 1, 2, 2, 3, 3, 3, 2, 2, 1, 4, 1, 3, 2, 2, 1, 1];
const BASE = [0, 0, 0, 1, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 3, 2, 2];
/** The moves at `stat::QUANTILES` (10th, 25th, 50th, 75th, 90th), linear type 7, points. */
const QUANTILES = [-82, -62.5, -30, 12.5, 32];
/** The base's hits on the same n: the same six bars from each session open. */
const BASE_HITS = 17;
const HIGHS = [12, 6, 4, 3, 2, 2, 1, 1, 1, 2];
const LOWS = [3, 1, 1, 2, 2, 3, 3, 4, 5, 10];

/** Each session's touch: its date, its move six bars on (points), and its entry's minutes from 09:30 and its side of each split (net above 0, VIX 15 or over, the touch bar's delta above 0); after 11:00 is over 90. */
const PERIODS: [day: string, move: number, gamma: boolean, minute: number, vix: boolean, absorbed: boolean][] = [
  ["2026-01-12", -45, true, 45, false, true],
  ["2026-01-22", 15, false, 150, false, false],
  ["2026-02-02", -75, false, 45, true, true],
  ["2026-02-11", -5, true, 150, false, false],
  ["2026-02-20", 25, true, 45, true, false],
  ["2026-03-03", -85, true, 150, true, true],
  ["2026-03-12", -15, false, 45, false, false],
  ["2026-03-23", 5, false, 45, false, true],
  ["2026-04-01", -55, true, 150, false, true],
  ["2026-04-10", -105, false, 45, true, true],
  ["2026-04-21", 35, true, 150, false, false],
  ["2026-04-30", -5, true, 45, false, false],
  ["2026-05-11", -65, false, 150, false, true],
  ["2026-05-20", 15, false, 45, true, false],
  ["2026-05-28", -25, true, 245, true, true],
  ["2026-06-08", -45, true, 150, false, true],
  ["2026-06-17", -95, false, 45, true, true],
  ["2026-06-26", 45, true, 45, false, false],
  ["2026-07-09", 35, false, 225, true, false],
  ["2026-07-20", -35, true, 150, false, false],
  ["2026-07-29", -5, false, 45, false, false],
  ["2026-08-07", 25, false, 150, false, false],
  ["2026-08-21", -65, true, 240, false, true],
  ["2026-08-31", -75, true, 150, true, true],
  ["2026-09-10", 55, true, 150, true, false],
  ["2026-09-21", -45, false, 45, false, false],
  ["2026-10-02", -35, true, 230, true, true],
  ["2026-10-13", -85, true, 45, false, true],
  ["2026-10-22", 15, false, 45, false, true],
  ["2026-11-02", -25, false, 150, true, false],
  ["2026-11-09", -5, true, 45, false, false],
  ["2026-11-13", -55, true, 235, false, true],
  ["2026-11-18", -65, false, 45, true, true],
  ["2026-11-20", -55, true, 150, false, true],
];
/** The periods: the study's n. */
export const N = PERIODS.length;
/** The days most like today, nearest first: their date, features matched, and features (net, distance to the wall, time, VIX, gap, trend). */
const NEAR: [day: string, matched: number, features: number[]][] = [
  ["2026-11-13", 6, [2.1, 3.5, 235, 14.1, 0.0018, 0.0071]],
  ["2026-10-02", 6, [1.6, 2.25, 230, 15.3, 0.0024, 0.0064]],
  ["2026-08-21", 5, [1.9, 4.75, 240, 13.8, 0.0021, 0.0112]],
  ["2026-07-09", 5, [-0.8, 3, 225, 16.2, 0.0015, 0.0058]],
  ["2026-05-28", 5, [1.4, 2.5, 245, 15.6, 0.0027, 0.0069]],
];

/** 09:30 New York on `day`, UTC seconds: EDT from 8 March to 1 November 2026. */
const open = (day: string) => Date.parse(`${day}T${day >= "2026-03-08" && day < "2026-11-01" ? "13" : "14"}:30:00Z`) / 1000;
const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);
const ceil5 = (n: number) => Math.ceil(n / 5);
const count = (periods: Period[]): Tally => ({ n: periods.length, hits: periods.filter((p) => p.hit).length, test: null });
/** The short the hit implies (it closes below the wall), as `stat::edge` builds it off the same periods. */
function edge(periods: Period[]): Edge {
  const points = -sum(periods.map((p) => p.points)) / periods.length;
  return { side: "short", wins: periods.filter((p) => p.points < 0).length, points, usd: points * MULTIPLIER, ret: -sum(periods.map((p) => p.ret)) / periods.length };
}
const lead = (t: Tally) => `closed back under the call wall ${t.hits} of ${t.n} times`;

/** Linear (R type 7) quantile of sorted `xs` at `p`, as `stat.rs` takes it. */
function type7(xs: number[], p: number) {
  const h = (xs.length - 1) * p;
  const lo = Math.floor(h);
  return xs[lo]! + (h - lo) * (xs[Math.min(lo + 1, xs.length - 1)]! - xs[lo]!);
}

/** A day's distance to the wall each 5 minutes for `bars` bars: up from 240 under at today's pace, a last climb to the wall at `touch` minutes, then out to `out` over the six bars. */
function dayline(seed: number, touch: number, out: number, bars = 78): number[][] {
  const r = prng(seed);
  return Array.from({ length: bars }, (_, k) => {
    const m = 5 * k;
    const v = m < touch ? Math.max(-240 + 0.72 * m, 3.4 * (m - touch)) + (r() - 0.5) * 18 : out * Math.min(1, (m - touch) / (5 * BARS)) + (r() - 0.5) * 10;
    return [m, Math.round(v)];
  });
}

/** The study over `rows`, the chart's session: today is its last bar, P its close. */
export function study(rows: Row[]): StudyRun {
  const last = rows.at(-1)!;
  const P = last.c;
  const periods = PERIODS.map(([day, move, gamma, minute, vix, absorbed]) => ({ day, move, gamma, absorbed, after: minute > 90, vix, at: open(day) + minute * 60 }));
  const period = (p: (typeof periods)[number]): Period => ({ at: p.at, events: 1, hit: p.move < 0, ret: p.move / P, points: p.move });
  const all = periods.map(period);
  const daysOf = (of: Period[]) => new Set(of.map((p) => Math.floor(p.at / 86_400))).size;
  const recent = all.length - ceil5(all.length);

  const splitRow = (above: boolean, of: Period[]): SplitCard["rows"][number] => {
    const tally = count(of);
    const cut = of.length - ceil5(of.length);
    return {
      above,
      all: tally,
      events: tally.n,
      days: daysOf(of),
      finding: { state: "insufficient", cases: of },
      horizon: { bars: BARS },
      lead: lead(tally),
      recent: count(of.slice(cut)),
      rest: count(of.slice(0, cut)),
      verdict: `insufficient: ${tally.n} separate periods, under ${FLOOR}`,
      edge: edge(of),
    };
  };
  const split = (sides: [string, string], by: (p: (typeof periods)[number]) => boolean): SplitCard => ({
    sides,
    rows: [splitRow(true, periods.filter(by).map(period)), splitRow(false, periods.filter((p) => !by(p)).map(period))],
  });

  const moves = periods.map((p) => p.move).sort((a, b) => a - b);
  // Each replay straight to its move plus a swing that is gone at the end, the mock fan's shape.
  const r = prng(5);
  const lines = periods.map((p) => {
    const w = (r() - 0.5) * 46;
    return { at: p.at, returns: Array.from({ length: BARS + 1 }, (_, k) => (k === BARS ? p.move : (p.move * k) / BARS + w * Math.sin((Math.PI * k) / BARS)) / P) };
  });
  const median = (xs: number[]) => (xs[(xs.length - 1) >> 1]! + xs[xs.length >> 1]!) / 2;
  const nearDays = NEAR.map(([day, matched, features], i) => {
    const p = periods.find((one) => one.day === day)!;
    return { at: p.at, open_utc: open(day), matched, features, points: p.move, hit: p.move < 0, line: dayline(31 + i, (p.at - open(day)) / 60, p.move) };
  });

  const run: StudyRun = {
    id: ID,
    state: "done",
    done: 1,
    of: 1,
    elapsed_ms: 1400,
    reason: null,
    kept_utc: null,
    due: "close",
    refused: null,
    spec: {
      events: {
        trigger: { symbol: "future:NQZ26", when: "crosses_up", of: "price", price: { product: { name: LEVELS, column: "call_wall" } }, interval: "5m", session: "regular" },
        symbols: null,
        timeframe: "5m",
      },
      measure: { path: { span: [0, BARS] } },
      hit: { touches: { level: { column: "call_wall" }, closes: "below" } },
      from_utc: open(PERIODS[0]![0]),
      to_utc: last.t + 300,
      bins: WIDTH,
      splits: [
        { of: { product: { name: LEVELS, column: "net" } }, above: 0, as: ["Positive gamma", "Negative gamma"] },
        { of: { product: { name: "taji-orderflow.delta", column: "delta" } }, above: 0, as: ["Buying absorbed", "Sellers led"] },
        { of: "time", above: 90, as: ["After 11:00", "Before 11:00"] },
        { of: { close: { symbol: "index:$VIX" } }, above: 15, as: ["VIX 15 or over", "VIX under 15"] },
      ],
      near: [
        { as: "regime", of: { product: { name: LEVELS, column: "net" } } },
        { as: "distance to the wall", of: { distance: { name: LEVELS, column: "call_wall" } } },
        { of: "time" },
        { as: "VIX", of: { close: { symbol: "index:$VIX" } } },
        { as: "overnight gap", of: "gap" },
        { as: "trend", of: { trend: 12 } },
      ],
      benchmark: null,
      horizons: null,
      revises: null,
      threshold: null,
    },
    card: {
      symbols: ["future:NQZ26"],
      timeframe: "5m",
      bar: "5m bar",
      from_utc: open(PERIODS[0]![0]),
      to_utc: last.t + 300,
      variant: 1,
      variants: 1,
      on_focus: 0,
      by_symbol: [],
      gaps: [],
      assumed: [],
      stated: null,
      listed: null,
      narrowed: null,
      not_point_in_time: null,
      since_kept: null,
      fixed: fixture.card.fixed,
      survivorship: fixture.card.survivorship,
      costs: fixture.card.costs,
      sources: fixture.card.sources,
      rows: [
        {
          horizon: { bars: BARS },
          events: all.length,
          days: daysOf(all),
          all: { n: all.length, hits: count(all).hits, test: { base_hits: BASE_HITS, p: 0.0243, bar: 0.05, verdict: "more_often" } },
          recent: count(all.slice(recent)),
          rest: count(all.slice(0, recent)),
          finding: {
            state: "rate",
            base: BASE_HITS / all.length,
            mean: sum(moves) / moves.length / P,
            quantiles: QUANTILES.map((q) => q / P),
            median_abs: median(moves.map(Math.abs).sort((a, b) => a - b)) / P,
          },
          lead: `${lead(count(all))} · at random, ${BASE_HITS} of ${all.length}`,
          verdict: "more often than usual",
          edge: edge(all),
          distribution: { unit: "price", from: FROM, width: WIDTH, counts: COUNTS, base: BASE, below: 0, above: 0, quantiles: QUANTILES },
          paths: {
            span: [0, BARS],
            n: all.length,
            events: all.length,
            cases: [],
            quantiles: Array.from({ length: BARS + 1 }, (_, k) => {
              const at = lines.map((line) => line.returns[k]!).sort((a, b) => a - b);
              return [0.1, 0.25, 0.5, 0.75, 0.9].map((q) => type7(at, q));
            }),
            lines,
            inside: [16, 26],
            highs: HIGHS,
            lows: LOWS,
            today: { symbol: "future:NQZ26", at: last.t, offset: 0, price: P, ret: 0, through_utc: last.t, percentile: 1 },
          },
        },
      ],
      splits: [
        split(["Positive gamma", "Negative gamma"], (p) => p.gamma),
        split(["Buying absorbed", "Sellers led"], (p) => p.absorbed),
        split(["After 11:00", "Before 11:00"], (p) => p.after),
        split(["VIX 15 or over", "VIX under 15"], (p) => p.vix),
      ],
      near: {
        on: ["regime", "distance to the wall", "time", "VIX", "overnight gap", "trend"],
        days: nearDays,
        today: {
          open_utc: rows[0]!.t,
          through_utc: last.t,
          features: [1.8, P - WALLS.call_wall, 225, 14.4, 0.0021, 0.0068],
          line: rows.map((row, k) => [5 * k, row.c - WALLS.call_wall]),
        },
      },
    },
  };
  return run;
}

/** `run` kept at `at`: the same study, its count since then (none yet) on the card. */
export function kept(run: StudyRun, at: number): StudyRun {
  return {
    ...run,
    kept_utc: at,
    card: run.card && { ...run.card, since_kept: { n: 0, hits: 0, lead: `since kept on ${new Date(at * 1000).toISOString().slice(0, 10)}: no touch of the wall yet, watching` } },
  };
}

/** A `taji.paths` row as the kernel's `path_bands.rs` serves it. */
export type PathsRow = {
  ts_utc: number;
  p10: number;
  p25: number;
  median: number;
  p75: number;
  p90: number;
  n: number;
  inside: number;
  lines: number[];
  near: number;
  knowable_utc: number;
  recorded: boolean;
  version: string;
};

const VERSION = root.plugins.find((row) => row.id === "taji")!.version;

/** `get/taji.paths` off `run` studied at `at`, as `path_bands::served` builds it: a row each bar from today's entry, the nearest days' lines first. */
export function paths(run: StudyRun, at: number): PathsRow[] {
  const card = run.card as StudyCard;
  const p = (card.rows[0] as StudyRow).paths!;
  const today = p.today!;
  const [before, after] = p.span as [number, number];
  const all = p.lines ?? [];
  const nearest = (card.near?.days ?? []).flatMap((day) => all.filter((line) => line.at === day.at).slice(0, 1));
  const ordered = [...nearest, ...all.filter((line) => !nearest.some((one) => one.at === line.at))];
  return Array.from({ length: after + 1 }, (_, k) => {
    const [p10, p25, median, p75, p90] = p.quantiles![before + k]!.map((q) => today.price * (1 + q)) as [number, number, number, number, number];
    return {
      ts_utc: today.at + 300 * k,
      p10,
      p25,
      median,
      p75,
      p90,
      n: p.n,
      inside: p.inside![0]!,
      lines: ordered.map((line) => today.price * (1 + line.returns[before + k]!)),
      near: nearest.length,
      knowable_utc: at,
      recorded: false,
      version: VERSION,
    };
  });
}
