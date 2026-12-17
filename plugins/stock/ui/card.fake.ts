// Three synthetic path studies the card's tests and scenes draw: `ABOVE` at the floor's far side (64 periods, quantiles and
// end returns in 1% bins), `UNDER` short of it (23 periods, each case singly), `STATED` as `ABOVE` on a source's own times. Every figure is made up, shaped as the kernel serves it.
import type { Spec, StudyRun } from "@taji/kit/state/study";

const FIXED = "This reports what happened in the past and is not advice. Each event is judged at its bar's close, so a live alert can fire inside a bar where this study counts nothing.";
const SURVIVORSHIP = "Symbols delisted since are not in the sample.";
const utc = (y: number, m: number, d: number) => Date.UTC(y, m - 1, d) / 1000;
const round = (v: number) => Math.round(v * 10_000) / 10_000;
const Z = [-1.28, -0.67, 0, 0.67, 1.28];

/** `[before, after]` = `[5, 20]`: drifting into the entry, then a median of +1.1% at 20 days out. */
const quantiles = Array.from({ length: 26 }, (_, i) => {
  const k = i - 5;
  if (k < 0) return Z.map((z) => round(0.004 * -k + z * 0.008 * Math.sqrt(-k)));
  return Z.map((z) => round(0.011 * (k / 20) + z * 0.039 * Math.sqrt(k / 20)));
});

/** The periods' mean return: the card shows it only as the edge's EV, never the finding's. */
export const MEAN = 0.0137;

export const ABOVE: StudyRun & { spec: Spec } = {
  id: "st-above",
  state: "done",
  done: 1,
  of: 1,
  elapsed_ms: null,
  reason: null,
  kept_utc: null,
  due: "close",
  refused: null,
  spec: { events: { product: "taji.sessions", symbols: ["equity:AAPL"], timeframe: "D", where: {} }, measure: { path: { span: [5, 20] } }, horizons: [20], hit: null, benchmark: null, from_utc: null, to_utc: null, revises: null, threshold: null },
  card: {
    since_kept: null,
    symbols: ["equity:AAPL"],
    timeframe: "D",
    bar: "day",
    from_utc: utc(2016, 1, 4),
    to_utc: utc(2026, 9, 29),
    variant: 1,
    variants: 1,
    on_focus: 0,
    by_symbol: [],
    rows: [
      {
        horizon: { bars: 20 },
        events: 71,
        days: 66,
        all: { n: 64, hits: 41, interval: [0.5182, 0.7471], test: { base_hits: 33, p: 0.031, bar: 0.05, verdict: "more_often" } },
        recent: { n: 13, hits: 9, interval: [0.4237, 0.8732], test: null },
        rest: { n: 51, hits: 32, interval: [0.4903, 0.7468], test: { base_hits: 26, p: 0.12, bar: 0.05, verdict: "usual" } },
        finding: { state: "rate", base: 0.52, mean: MEAN, quantiles: quantiles[25]!, median_abs: 0.027 },
        lead: "up 41 of 64 times; any 20 days, 33 of 64",
        verdict: "more often than usual",
        edge: { side: "long", wins: 41, points: 3.42, usd: 342, ret: MEAN },
        paths: {
          span: [5, 20],
          n: 64,
          quantiles,
          events: 71,
          highs: [4, 5, 6, 6, 7, 8, 8, 9, 9, 9],
          lows: [14, 11, 9, 7, 7, 6, 5, 5, 4, 3],
          cases: [],
          today: { symbol: "equity:AAPL", at: utc(2026, 9, 25), offset: 3, price: 187.4, ret: 0.012, through_utc: utc(2026, 9, 29), percentile: 0.62 },
        },
        distribution: { unit: "percent", width: 1, from: -8, counts: [1, 1, 2, 2, 3, 4, 5, 6, 7, 8, 7, 5, 4, 3, 2, 2, 1, 0, 1], base: [1, 2, 2, 3, 3, 3, 4, 4, 4, 5, 4, 4, 4, 3, 3, 3, 2, 2, 2], below: 3, above: 3, quantiles: [-3.89, -1.51, 1.1, 3.71, 6.09] },
      },
    ],
    gaps: [],
    assumed: [
      { param: "hit", value: "up" },
      { param: "from_utc", value: utc(2016, 1, 1) },
    ],
    listed: null,
    narrowed: null,
    not_point_in_time: null,
    stated: null,
    costs: "Before costs.",
    survivorship: SURVIVORSHIP,
    fixed: FIXED,
    sources: { providers: [], tools: [] },
  },
};

/** A deterministic walk per case: `[before, after]` = `[3, 10]`, every return from the entry close. */
function walk(seed: number): number[] {
  let s = seed;
  const step = () => ((s = (s * 1_103_515_245 + 12_345) % 2_147_483_648) / 2_147_483_648 - 0.47) * 0.022;
  const after = [0];
  for (let k = 1; k <= 10; k++) after.push(after[k - 1]! + step());
  const before = [0];
  for (let k = 1; k <= 3; k++) before.push(before[k - 1]! - step());
  return [...before.slice(1).reverse(), ...after].map(round);
}

const ENTRIES = Array.from({ length: 23 }, (_, i) => utc(2019, 2, 4) + i * 7 * 86_400 * 13);
const CASES = ENTRIES.map((at, i) => ({ at, returns: walk(i + 7) }));

export const UNDER: StudyRun & { spec: Spec } = {
  id: "st-under",
  state: "done",
  done: 2,
  of: 2,
  elapsed_ms: null,
  reason: null,
  kept_utc: null,
  due: "close",
  refused: null,
  spec: { events: { product: "taji.sessions", symbols: ["equity:AMD", "equity:QRX"], timeframe: "D", where: {} }, measure: { path: { span: [3, 10] } }, horizons: [10], hit: null, benchmark: null, from_utc: null, to_utc: null, revises: null, threshold: null },
  card: {
    since_kept: null,
    symbols: ["equity:AMD"],
    timeframe: "D",
    bar: "day",
    from_utc: utc(2019, 1, 2),
    to_utc: utc(2026, 9, 29),
    variant: 2,
    variants: 2,
    on_focus: 1,
    by_symbol: [],
    rows: [
      {
        horizon: { bars: 10 },
        events: 23,
        days: 23,
        all: { n: 23, hits: CASES.filter((one) => one.returns.at(-1)! > 0).length, interval: [0.4489, 0.8119], test: null },
        recent: { n: 5, hits: 3, interval: [0.2307, 0.8824], test: null },
        rest: { n: 18, hits: 11, interval: [0.3862, 0.7969], test: null },
        finding: { state: "insufficient", cases: CASES.map(({ at, returns }) => ({ at, events: 1, hit: returns.at(-1)! > 0, ret: returns.at(-1)!, points: 0 })) },
        lead: `up ${CASES.filter((one) => one.returns.at(-1)! > 0).length} of 23 times`,
        verdict: "insufficient: 23 separate periods, under 30",
        edge: null,
        paths: {
          span: [3, 10],
          n: 23,
          quantiles: null,
          events: 23,
          highs: [2, 2, 3, 2, 2, 3, 2, 3, 2, 2],
          lows: [4, 3, 2, 2, 2, 2, 2, 2, 2, 2],
          cases: CASES.map(({ at, returns }, i) => ({ symbol: "equity:AMD", at, returns, against: 0.01, favour: 0.02, drawdown: 0.015, high: 1 + (i % 10), low: 1 + ((i * 3) % 10), to_regain: null, to_trough: 2 })),
          today: null,
        },
      },
    ],
    gaps: [{ symbol: "equity:QRX", why: "too few bars: 41, the span needs 14 and a year before", tried: [{ provider: "yahoo", why: "empty" }], need: { product: "bars", span: "history" }, would: ["massive"] }],
    assumed: [{ param: "hit", value: "up" }],
    listed: null,
    narrowed: null,
    not_point_in_time: null,
    stated: null,
    costs: "Before costs.",
    survivorship: SURVIVORSHIP,
    fixed: FIXED,
    sources: { providers: [], tools: [] },
  },
};

/** `ABOVE` kept, over rows a networked source stated the times of: the kernel's sentence, then the count since Keep. */
export const STATED: StudyRun & { spec: Spec } = {
  ...ABOVE,
  id: "st-stated",
  kept_utc: utc(2026, 9, 1),
  card: {
    ...ABOVE.card!,
    since_kept: { n: 5, hits: 3, lead: "since kept on 2026-09-01: up 3 of 5 times" },
    stated: "On the source's own times, which Taji cannot check.",
  },
};
