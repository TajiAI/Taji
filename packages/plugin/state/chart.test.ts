import { afterEach, beforeEach, expect, test } from "bun:test";
import { Bool, Decimal, makeData, makeVector, Table, TimestampMicrosecond, Utf8, tableToIPC, vectorFromArray } from "apache-arrow";
import { turn } from "@taji/kit/test/until";

import { install, live, sent } from "./market.fake";
const { joinPair, joinSpan, joinStyled, settled, watchView } = await import("./chart");

const leaves: (() => void)[] = [];
beforeEach(install);
afterEach(() => {
  for (const leave of leaves.splice(0)) leave();
  sent.length = 0;
});

/** `n` Decimal128(38, 10) cells of 1. */
function ones(n: number) {
  const words = new Uint32Array(n * 4);
  const bits = 10_000_000_000n;
  for (let i = 0; i < n; i++) for (let w = 0; w < 4; w++) words[i * 4 + w] = Number((bits >> BigInt(32 * w)) & 0xffff_ffffn);
  return makeVector(makeData({ type: new Decimal(10, 38, 128), length: n, data: words }));
}

/** A closed bars batch as the kernel encodes it, its rows stamped `times` (seconds). */
function batch(times: number[]): Uint8Array {
  const n = times.length;
  return tableToIPC(
    new Table({
      symbol: vectorFromArray(times.map(() => "SPY"), new Utf8()),
      start_dt: makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: n, data: BigInt64Array.from(times.map((t) => BigInt(t) * 1_000_000n)) })),
      open: ones(n),
      high: ones(n),
      low: ones(n),
      close: ones(n),
      volume: ones(n),
      closed: vectorFromArray(times.map(() => true), new Bool()),
    }),
    "stream",
  );
}

/** One row at `t` as the kernel encodes a forming (`closed` false) or closed bar. */
function batchOf(t: number, closed: boolean): Uint8Array {
  return tableToIPC(
    new Table({
      symbol: vectorFromArray(["SPY"], new Utf8()),
      start_dt: makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: 1, data: BigInt64Array.from([BigInt(t) * 1_000_000n]) })),
      open: ones(1),
      high: ones(1),
      low: ones(1),
      close: ones(1),
      volume: ones(1),
      closed: vectorFromArray([closed], new Bool()),
    }),
    "stream",
  );
}

const fives = (from: number, count: number) => Array.from({ length: count }, (_, i) => from + 300 * i);

/**
 * A history past 4,096 rows reaches a joiner as frames oldest first (`wire/ws.rs` `drain`), each next one newer:
 * the pane holds them all, not the last frame alone; a history frame inside the held span merges by bucket.
 */
test("a history's frames accumulate, and a frame inside the held span merges in place", async () => {
  const pair = joinPair("SPY", "5m", undefined, "extended", undefined, () => {});
  leaves.push(pair.leave);
  await turn();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const first = fives(1_791_878_400, 4_096);
  const second = fives(first.at(-1)! + 300, 10);
  live().frame({ type: "rows", id, history: true, load: true }, batch(first));
  live().frame({ type: "rows", id, history: true }, batch(second));
  expect(pair.node()!.rows!.length).toBe(4_106);
  live().frame({ type: "rows", id, history: true }, batch([first[100]!, first[101]!]));
  expect(pair.node()!.rows!.map((row) => row.t)).toEqual([...first, ...second]);
});

/** The status frame's `older` reaches the pane's node; a load short of its ask is settled only once older history ends. */
test("publish maps older, and settled holds a load until it reaches its start or older history ends", async () => {
  const pair = joinPair("SPY", "5m", undefined, "extended", undefined, () => {});
  leaves.push(pair.leave);
  await turn();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const rows = fives(1_791_878_400, 10);
  live().frame({ type: "rows", id, history: true, load: true }, batch(rows));
  const status = { type: "status", id, provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "extended", adjusted: true, error: null, code: null };
  live().frame(status);
  expect(pair.node()!.older).toBeNull();
  expect(settled({ from: rows[0]! }, pair.node())).toBe(true);
  expect(settled({ from: rows[0]! - 300 }, pair.node())).toBe(false);
  expect(settled({ from: rows[0]! }, undefined)).toBe(false);
  live().frame({ ...status, older: "none" });
  expect(pair.node()!.older).toBe("none");
  expect(settled({ from: rows[0]! - 300 }, pair.node())).toBe(true);
  live().frame({ ...status, older: "refused", older_error: "Alpaca refused" });
  expect(pair.node()!.older).toBe("refused");
  expect(pair.node()!.older_error).toBe("Alpaca refused");
  expect(settled({ from: rows[0]! - 300 }, pair.node())).toBe(true);
});

/** A surface reading a pane's bars renders a load once, not once a frame: the pair holds each frame at once, the wake waits for the next frame. */
test("a view's watcher wakes once for a load's history frames, after the pair holds them all", async () => {
  let woke = 0;
  leaves.push(watchView({ symbol: "SPY", timeframe: "5m", session: "extended" }, () => woke++));
  const pair = joinPair("SPY", "5m", undefined, "extended", undefined, () => {});
  leaves.push(pair.leave);
  await turn();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const first = fives(1_791_878_400, 4_096);
  live().frame({ type: "rows", id, history: true, load: true }, batch(first));
  live().frame({ type: "rows", id, history: true }, batch(fives(first.at(-1)! + 300, 10)));
  expect([woke, pair.node()!.rows!.length]).toEqual([0, 4_106]);
  await turn();
  expect(woke).toBe(1);
});

/** A cold load's live rows reach the socket before its history (`wire/ws.rs` `drain`): a pane draws nothing of them until the history or status frame, so it never frames a lone forming bar as the series. */
test("a live frame before the first history or status frame wakes no reader and leaves no node", async () => {
  let woke = 0;
  const pair = joinPair("SPY", "D", undefined, undefined, undefined, () => woke++);
  leaves.push(pair.leave);
  await turn();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const [a, b] = fives(1_791_878_400, 2);
  live().frame({ type: "rows", id, history: false }, batchOf(b!, false));
  expect([woke, pair.node()]).toEqual([0, undefined]);
  live().frame({ type: "rows", id, history: true, load: true }, batch([a!, b!]));
  expect([woke, pair.node()!.rows!.map((row) => row.t)]).toEqual([1, [a, b]]);
});

/** A live tick rewrites the last row in place: no reader wakes and the node stays; a new bar or a bar's close rebuilds it, and only a history frame moves the epoch. */
test("a live tick wakes no reader; a new bar or a bar's close wakes every one; a history frame moves the epoch", async () => {
  let woke = 0;
  const pair = joinPair("SPY", "5m", undefined, "extended", undefined, () => woke++);
  leaves.push(pair.leave);
  await turn();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const [a, b] = fives(1_791_878_400, 2);
  live().frame({ type: "rows", id, history: true, load: true }, batch([a!]));
  live().frame({ type: "rows", id, history: true }, batchOf(b!, false));
  const held = pair.node();
  expect([woke, held!.epoch]).toEqual([2, 2]);

  const forming = (t: number, closed: boolean) => live().frame({ type: "rows", id, history: false }, batchOf(t, closed));
  forming(b!, false);
  forming(b!, false);
  expect(woke).toBe(2);
  expect(pair.node()).toBe(held);

  forming(b!, true);
  expect(woke).toBe(3);
  forming(b! + 300, false);
  expect(woke).toBe(4);
  expect(pair.node()!.extent!.last_utc).toBe(b! + 300);
  expect(pair.node()!.epoch).toBe(2);

  live().frame({ type: "rows", id, history: true }, batch([b! + 600]));
  expect(pair.node()!.epoch).toBe(3);
});

/** A live row landing between held rows rebuilds the node with new rows: a reader comparing their identity (Ladder, BottomBar) hears it. */
test("a live close inserted between held rows gives the node new rows", async () => {
  const pair = joinPair("SPY", "5m", undefined, "extended", undefined, () => {});
  leaves.push(pair.leave);
  await turn();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const [a, b, c] = fives(1_791_878_400, 3);
  live().frame({ type: "rows", id, history: true, load: true }, batch([a!, c!]));
  const before = pair.node()!.rows;
  live().frame({ type: "rows", id, history: false }, batchOf(b!, true));
  expect(pair.node()!.rows!.map((row) => row.t)).toEqual([a, b, c]);
  expect(pair.node()!.rows).not.toBe(before);
});

/** A frozen pane's store read over a hole is refused `fetch_first` with the spans the store lacks: the node carries them as gaps, as a stream's status does. */
test("a frozen pane over a hole carries the refusal's gaps", async () => {
  const span = joinSpan("SPY", "5m", { from: 1_791_878_400, to: 1_791_900_000 }, () => {});
  leaves.push(span.leave);
  await turn();
  const id = sent.find((ask) => ask.type === "get")!.id;
  const gap = { product: "bars", provider: "alpaca", symbol: "equity:SPY", timeframe: "5m", from: 1_791_880_000, to: 1_791_890_000, session: "extended" };
  live().frame({ type: "error", id, status: 409, error: { error: "fetch_first", provider: "alpaca", from: gap.from, to: gap.to, gaps: [gap], reason: "the store does not hold 1 span(s) of this read" } });
  expect(span.node()!.gaps).toEqual([[gap.from, gap.to]]);
  expect(span.node()!.code).toBe("fetch_first");
});

/** The pair `symbol`'s `5m`, joined, with the id its stream was asked under. */
async function joined(symbol: string) {
  sent.length = 0;
  const pair = joinPair(symbol, "5m", undefined, "extended", undefined, () => {});
  await turn();
  return { pair, id: sent.find((ask) => ask.type === "stream")!.id };
}

test("a series left and joined again holds its rows before any frame, claiming no liveness, on a new subscription whose load replaces them", async () => {
  const rows = fives(1_791_878_400, 3);
  const first = await joined("equity:AAPL");
  live().frame({ type: "rows", id: first.id, history: true, load: true }, batch(rows));
  live().frame({ type: "status", id: first.id, provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "extended", adjusted: true, error: null, code: null });
  sent.length = 0;
  first.pair.leave();
  expect(sent).toEqual([{ type: "unsubscribe", id: first.id }]);

  const back = joinPair("equity:AAPL", "5m", undefined, "extended", undefined, () => {});
  leaves.push(back.leave);
  expect(back.node()?.rows?.map((row) => row.t)).toEqual(rows);
  expect([back.node()?.liveness, back.node()?.whole]).toEqual([null, true]);
  const again = sent.find((ask) => ask.type === "stream")!.id;
  expect(again).not.toBe(first.id);
  const epoch = back.node()!.epoch;
  live().frame({ type: "rows", id: again, history: true, load: true }, batch([rows[2]!]));
  expect(back.node()?.rows?.map((row) => row.t)).toEqual([rows[2]!]);
  expect(back.node()!.epoch).not.toBe(epoch);
});

const REFUSED = { type: "status", symbol: "equity:AAPL", provider: "failed", liveness: "disconnected", delay_s: null, last_tick_utc: null, session: null, adjusted: null, error: "not linked", code: "not_served" };

test("kept rows are marked kept until their own load's first history frame, a live row and a clean status before it included", async () => {
  const first = await joined("equity:AAPL");
  live().frame({ type: "rows", id: first.id, history: true, load: true }, batch([1_791_878_400]));
  expect(first.pair.node()?.kept).toBeUndefined();
  first.pair.leave();
  sent.length = 0;
  const back = joinPair("equity:AAPL", "5m", undefined, "extended", undefined, () => {});
  leaves.push(back.leave);
  const id = sent.find((ask) => ask.type === "stream")!.id;
  expect(back.node()?.kept).toBe(true);
  live().frame({ ...REFUSED, id, provider: "alpaca", liveness: "live", error: null, code: null });
  live().frame({ type: "rows", id, history: false }, batchOf(1_791_878_700, false));
  expect(back.node()?.kept).toBe(true);
  live().frame({ type: "rows", id, history: true, load: true }, batch([1_791_878_700]));
  expect(back.node()?.kept).toBeUndefined();
});

test("a load refused while its rows are kept drops them, bricks too, and says the refusal; one refused after its load keeps its rows", async () => {
  const first = await joined("equity:AAPL");
  live().frame({ type: "rows", id: first.id, history: true, load: true }, batch([1_791_878_400]));
  live().frame({ ...REFUSED, id: first.id });
  expect([first.pair.node()?.rows?.length, first.pair.node()?.error]).toEqual([1, "not linked"]);
  const view = { symbol: "equity:AAPL", timeframe: "5m", session: "extended" as const };
  const words = { style: "heikin" };
  const styled = joinStyled(view, words, () => {})!;
  await turn();
  live().frame({ type: "rows", id: sent.findLast((ask) => ask.type === "stream")!.id, history: true }, batch([1_791_878_400]));
  first.pair.leave();
  styled.leave();
  sent.length = 0;

  const back = joinPair("equity:AAPL", "5m", undefined, "extended", undefined, () => {});
  const id = sent.find((ask) => ask.type === "stream")!.id;
  const bricks = joinStyled(view, words, () => {})!;
  leaves.push(back.leave, bricks.leave);
  expect([back.node()?.rows?.length, bricks.node()?.rows.length]).toEqual([1, 1]);
  live().frame({ ...REFUSED, id });
  expect(back.node()).toMatchObject({ rows: [], error: "not linked", code: "not_served", whole: true });
  expect(back.node()?.kept).toBeUndefined();
  expect(bricks.node()?.rows).toEqual([]);
});

test("the last 8 left series are kept, the oldest left dropped first", async () => {
  const names = Array.from({ length: 9 }, (_, i) => `equity:KEPT${i}`);
  for (const name of names) {
    const { pair, id } = await joined(name);
    live().frame({ type: "rows", id, history: true, load: true }, batch([1_791_878_400]));
    pair.leave();
  }
  const held = names.map((name) => {
    const pair = joinPair(name, "5m", undefined, "extended", undefined, () => {});
    leaves.push(pair.leave);
    return pair.node()?.rows?.length ?? 0;
  });
  expect(held).toEqual([0, 1, 1, 1, 1, 1, 1, 1, 1]);
});

test("a styled series left and joined again holds its rows, and the load that replaces them is another epoch", async () => {
  const words = { style: "heikin" };
  const styled = joinStyled({ symbol: "equity:AAPL", timeframe: "5m" }, words, () => {})!;
  await turn();
  const id = sent.find((ask) => ask.type === "stream")!.id;
  live().frame({ type: "rows", id, history: true }, batch([1_791_878_400]));
  styled.leave();
  sent.length = 0;
  const back = joinStyled({ symbol: "equity:AAPL", timeframe: "5m" }, words, () => {})!;
  leaves.push(back.leave);
  expect(back.node()?.rows.map((row) => row.t)).toEqual([1_791_878_400]);
  const epoch = back.node()!.epoch;
  live().frame({ type: "rows", id: sent.find((ask) => ask.type === "stream")!.id, history: true }, batch([1_791_878_700]));
  expect(back.node()?.rows.map((row) => row.t)).toEqual([1_791_878_700]);
  expect(back.node()!.epoch).not.toBe(epoch);
});
