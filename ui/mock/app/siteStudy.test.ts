import { expect, test } from "bun:test";
import type { Period, StudyCard, StudyRow } from "@taji/kit/state/study";
import { tails } from "../../../plugins/stock/ui/Distribution";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import { day, NOW } from "./site";
import { ID, kept, N, paths as served, study } from "./siteStudy";

const rows = day();
const run = study(rows);
const card = run.card as StudyCard;
const row = card.rows[0] as StudyRow;
const distribution = row.distribution!;
const paths = row.paths!;
const P = rows.at(-1)!.c;
const end = paths.span[0]! + paths.span[1]!;

/** Linear (R type 7) quantile of sorted `xs` at `p`, as `stat.rs` takes it. */
function type7(xs: number[], p: number) {
  const h = (xs.length - 1) * p;
  const lo = Math.floor(h);
  return xs[lo]! + (h - lo) * (xs[Math.min(lo + 1, xs.length - 1)]! - xs[lo]!);
}

test("the moves' bins hold every period, beside the base's on as many bins", () => {
  expect(distribution.counts.reduce((a, b) => a + b, 0)).toBe(row.all.n);
  expect(distribution.base.length).toBe(distribution.counts.length);
});

test("the quantiles are linear type 7 over the periods' moves, and the tails count 9 and 9", () => {
  const moves = paths.lines!.map((line) => line.returns[end]! * P).sort((a, b) => a - b);
  [0.1, 0.25, 0.5, 0.75, 0.9].forEach((p, i) => expect(distribution.quantiles[i]!).toBeCloseTo(type7(moves, p), 6));
  expect(tails(distribution)).toEqual({ below: { edge: -60, count: 9 }, above: { edge: 10, count: 9 } });
});

test("each split's sides share out the whole: 34 periods, 24 hits", () => {
  expect(card.splits!.length).toBe(4);
  for (const split of card.splits!) {
    expect(split.rows.map((side) => side.above)).toEqual([true, false]);
    expect(split.rows.reduce((a, side) => a + side.all.n, 0)).toBe(row.all.n);
    expect(split.rows.reduce((a, side) => a + side.all.hits, 0)).toBe(row.all.hits);
  }
  expect([row.all.n, row.all.hits]).toEqual([34, 24]);
  const absorbed = card.splits!.find((split) => split.sides[0] === "Buying absorbed")!;
  expect(absorbed.rows.map((side) => [side.all.hits, side.all.n])).toEqual([[16, 18], [8, 16]]);
});

test("a line per period, and the bands' counts recount from the lines' ends", () => {
  expect(paths.lines!.length).toBe(paths.n);
  const ends = paths.lines!.map((line) => line.returns[end]!);
  const q = paths.quantiles![end]!;
  const within = (lo: number, hi: number) => ends.filter((v) => v >= lo && v <= hi).length;
  expect(paths.inside).toEqual([within(q[1]!, q[3]!), within(q[0]!, q[4]!)]);
});

test("highs and lows count every event across ten tenths", () => {
  for (const tenths of [paths.highs, paths.lows]) {
    expect(tenths.length).toBe(10);
    expect(tenths.reduce((a, b) => a + b, 0)).toBe(paths.events);
  }
});

test("today's percentile is the share of lines at or under it at its offset", () => {
  const today = paths.today!;
  const at = paths.span[0]! + today.offset;
  expect(today.percentile).toBe(paths.lines!.filter((line) => line.returns[at]! <= today.ret).length / paths.lines!.length);
});

test("the nearest days are counted periods on distinct sessions, ranked by features matched, hit when they fell", () => {
  const near = card.near!;
  const ats = new Set(paths.lines!.map((line) => line.at));
  expect(near.days.every((one) => ats.has(one.at))).toBe(true);
  expect(new Set(near.days.map((one) => one.open_utc)).size).toBe(near.days.length);
  near.days.slice(1).forEach((one, i) => expect(one.matched).toBeLessThanOrEqual(near.days[i]!.matched));
  expect(near.days.every((one) => one.hit === one.points < 0)).toBe(true);
});

test("kept keeps the study's id and counts what came since", () => {
  const at = rows.at(-1)!.t - 120;
  const was = kept(run, at);
  expect([was.id, was.kept_utc]).toEqual([ID, at]);
  expect(was.card!.since_kept).toEqual({ n: 0, hits: 0, lead: "since kept on 2026-12-09: no touch of the wall yet, watching" });
});

test("each offset's quantiles are type 7 over the lines' returns there, and every line ends exactly at its move", () => {
  paths.quantiles!.forEach((q, k) => {
    const at = paths.lines!.map((line) => line.returns[k]!).sort((a, b) => a - b);
    [0.1, 0.25, 0.5, 0.75, 0.9].forEach((p, i) => expect(q[i]!).toBeCloseTo(type7(at, p), 12));
  });
  const cases = card.splits![0]!.rows.flatMap((side) => (side.finding.state === "insufficient" ? side.finding.cases : []));
  const ret = new Map(cases.map((one) => [one.at, one.ret]));
  expect(ret.size).toBe(N);
  for (const line of paths.lines!) expect(line.returns[end]).toBe(ret.get(line.at)!);
});

const rowsOut = served(run, NOW);
const last = rowsOut.at(-1)!;

test("get/taji.paths: a row each 5 minutes from today's entry, knowable when the study ran, the kernel's columns", () => {
  expect(rowsOut.length).toBe(7);
  expect(rowsOut.map((one) => one.ts_utc)).toEqual(Array.from({ length: 7 }, (_, k) => paths.today!.at + 300 * k));
  expect(rowsOut.every((one) => one.knowable_utc === NOW)).toBe(true);
  const declared = root.plugins.find((row) => row.id === "taji")!.products.find((one) => one.product === "taji.paths")!;
  const keys = Object.keys(last).filter((key) => !["knowable_utc", "recorded", "version"].includes(key));
  expect(keys).toEqual(declared.columns.map((column) => column.name));
});

test("the nearest days' lines lead, and the inner band's count recounts from the last row", () => {
  const days = card.near!.days;
  expect([last.near, last.lines.length]).toEqual([5, N]);
  days.forEach((one, j) => expect(last.lines[j]!).toBeCloseTo(P + one.points, 6));
  expect(last.inside).toBe(16);
  expect(last.lines.filter((v) => v >= last.p25 && v <= last.p75).length).toBe(16);
});

test("each edge is the short off its periods: wins fell, points the mean fall, dollars at NQ's 20 a point, the mean fall in return", () => {
  const sides = card.splits!.flatMap((split) => split.rows);
  const cases = (side: (typeof sides)[number]) => (side.finding.state === "insufficient" ? side.finding.cases : []);
  type Tallied = [StudyRow | (typeof sides)[number], Period[]];
  const tallied: Tallied[] = [[row, card.splits![0]!.rows.flatMap(cases)], ...sides.map((side): Tallied => [side, cases(side)])];
  for (const [one, periods] of tallied) {
    const points = -periods.reduce((a, p) => a + p.points, 0) / periods.length;
    expect(one.edge).toEqual({ side: "short", wins: periods.filter((p) => p.points < 0).length, points, usd: points * 20, ret: expect.any(Number) });
    expect(one.edge!.ret).toBeCloseTo(-periods.reduce((a, p) => a + p.ret, 0) / periods.length, 12);
  }
  expect([row.edge!.wins, Math.round(row.edge!.usd!)]).toEqual([24, 529]);
});
