import { afterEach, beforeEach, expect, jest, test } from "bun:test";
import { Bool, Decimal, makeData, makeVector, Table, TimestampMicrosecond, Uint64, Utf8, tableToIPC, vectorFromArray } from "apache-arrow";

import { install, live, sent } from "./market.fake";
import { reopen } from "./reopen.fake";
const { feedBars, getBars, subscribeBars } = await import("./bars");
const tick = () => new Promise((wake) => setTimeout(wake, 0));

const stops: (() => void)[] = [];
beforeEach(install);
afterEach(() => {
  jest.useRealTimers();
  for (const stop of stops.splice(0)) stop();
  sent.length = 0;
});

/** Decimal128(38, 10) cells off their mantissas. */
function decimals(mantissas: bigint[]) {
  const words = new Uint32Array(mantissas.length * 4);
  mantissas.forEach((m, i) => {
    const bits = BigInt.asUintN(128, m);
    for (let w = 0; w < 4; w++) words[i * 4 + w] = Number((bits >> BigInt(32 * w)) & 0xffff_ffffn);
  });
  return makeVector(makeData({ type: new Decimal(10, 38, 128), length: mantissas.length, data: words }));
}

/** One bars batch as the kernel encodes it: `[t, close, volume, closed]` rows, the close and volume Decimal128(38, 10) mantissas. */
function batch(rows: [number, bigint, bigint, boolean][]): Uint8Array {
  const prices = () => decimals(rows.map(([, m]) => m));
  return tableToIPC(
    new Table({
      symbol: vectorFromArray(rows.map(() => "AAPL"), new Utf8()),
      start_dt: makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: rows.length, data: BigInt64Array.from(rows.map(([t]) => BigInt(t) * 1_000_000n)) })),
      open: prices(),
      high: prices(),
      low: prices(),
      close: prices(),
      volume: decimals(rows.map(([, , v]) => v)),
      closed: vectorFromArray(rows.map(([, , , closed]) => closed), new Bool()),
    }),
    "stream",
  );
}

/** One `get/bars` Arrow page as a `get` answers it: `[t, open, high, low, close, volume]` rows (at most 4 places), prices and volume Decimal128(38, 10), no `closed`, on the `split-spinoff` basis. */
function page(rows: [number, number, number, number, number, number][]): Uint8Array {
  const cells = (k: number) => decimals(rows.map((row) => BigInt(Math.round(row[k]! * 1e4)) * 1_000_000n));
  const stamps = (shift: number) =>
    makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: rows.length, data: BigInt64Array.from(rows.map(([t]) => BigInt(t + shift) * 1_000_000n)) }));
  const table = new Table({
    symbol: vectorFromArray(rows.map(() => "AAPL"), new Utf8()),
    provider: vectorFromArray(rows.map(() => "alpaca"), new Utf8()),
    start_dt: stamps(0),
    knowable: stamps(300),
    open: cells(1),
    high: cells(2),
    low: cells(3),
    close: cells(4),
    volume: cells(5),
    vwap: cells(4),
  });
  table.schema.metadata.set("adjustment", "split-spinoff");
  return tableToIPC(table, "stream");
}

test("one subscription per wire, however many panes hear it, and the last one leaving unsubscribes", async () => {
  stops.push(subscribeBars("AAPL", "1m", undefined, undefined, undefined, () => {}));
  await tick();
  sent.length = 0;
  stops.push(subscribeBars("equity:MSFT", "1m", undefined, undefined, undefined, () => {}));
  const second = subscribeBars("equity:MSFT", "1m", undefined, undefined, undefined, () => {});
  expect(sent).toEqual([{ type: "stream", id: expect.any(String), product: "bars", symbols: ["equity:MSFT"], timeframe: "1m", session: "regular" } as never]);
  second();
  expect(sent).toHaveLength(1);
  stops.splice(0).forEach((stop) => stop());
  expect(sent.slice(1).map((ask) => ask.type)).toEqual(["unsubscribe", "unsubscribe"]);
  expect(sent[2].id).toBe(sent[0].id);
});

test("live rows reach the wire's listeners as numbers, and history rows do not", async () => {
  const heard: unknown[] = [];
  stops.push(subscribeBars("AAPL", "5m", undefined, undefined, undefined, (bar) => heard.push(bar)));
  await tick();
  const id = sent.find((ask) => ask.timeframe === "5m")!.id;
  live().frame({ type: "rows", id, history: true }, batch([[1_700_000_000, 1n, 1n, true]]));
  expect(heard).toEqual([]);
  live().frame({ type: "rows", id, history: false }, batch([[1_700_000_300, 1_875_000_000_000n, 12_000_000_000_000n, false]]));
  expect(heard).toEqual([{ symbol: "AAPL", timeframe: "5m", t: 1_700_000_300, o: 187.5, h: 187.5, l: 187.5, c: 187.5, v: 1200, closed: false }]);
  live().frame({ type: "rows", id: "elsewhere", history: false }, batch([[1_700_000_600, 1n, 1n, true]]));
  expect(heard).toHaveLength(1);
});

test("every open streams each wire again, from its feeds' first held bar", async () => {
  stops.push(subscribeBars("AAPL", "1m", undefined, undefined, undefined, () => {}));
  stops.push(feedBars("MSFT", "D", undefined, undefined, undefined, { history: () => {}, live: () => {}, status: () => {}, from: () => 1_700_000_000 }));
  await tick();
  sent.length = 0;
  jest.useFakeTimers();
  live().onclose?.({ code: 1000 });
  await reopen();
  expect(sent.map((msg) => [msg.type, msg.symbols?.[0], msg.timeframe, msg.from])).toEqual([
    ["stream", "AAPL", "1m", undefined],
    ["stream", "MSFT", "D", 1_700_000_000],
  ]);
});

test("a feed joining a heard wire streams it again, so its history comes", async () => {
  stops.push(subscribeBars("NVDA", "5m", undefined, undefined, undefined, () => {}));
  await tick();
  sent.length = 0;
  stops.push(feedBars("NVDA", "5m", undefined, undefined, undefined, { history: () => {}, live: () => {}, status: () => {}, from: () => undefined }));
  expect(sent.map((msg) => [msg.type, msg.symbols?.[0]])).toEqual([["stream", "NVDA"]]);
});

test("a pane's live ticks and its rows on ADJ share one wire", async () => {
  stops.push(feedBars("KO", "D", "split-dividend-spinoff", undefined, undefined, { history: () => {}, live: () => {}, status: () => {}, from: () => undefined }));
  stops.push(subscribeBars("KO", "D", "split-dividend-spinoff", undefined, undefined, () => {}));
  await tick();
  expect(sent.filter((ask) => ask.type === "stream" && ask.symbols?.[0] === "KO").map((ask) => ask.adjustment ?? "none")).toStrictEqual(["split-dividend-spinoff"]);
});

test("a view's session rides its stream and a pair in another session is another wire", async () => {
  stops.push(subscribeBars("SPY", "5m", undefined, "extended", undefined, () => {}));
  stops.push(subscribeBars("SPY", "5m", undefined, "regular", undefined, () => {}));
  await tick();
  expect(sent.filter((ask) => ask.type === "stream" && ask.symbols?.[0] === "SPY").map((ask) => ask.session)).toEqual(["extended", "regular"]);
});

test("a stream naming no session sends the kernel's default for every class but an equity, whose ask must name one: regular at every timeframe", async () => {
  for (const timeframe of ["5m", "D"]) {
    stops.push(subscribeBars("equity:SPY", timeframe, undefined, undefined, undefined, () => {}));
    stops.push(subscribeBars("future:ESZ26", timeframe, undefined, undefined, undefined, () => {}));
  }
  stops.push(feedBars("future:ESZ26", "30m", undefined, undefined, undefined, { history: () => {}, live: () => {}, status: () => {}, from: () => undefined }));
  stops.push(subscribeBars("crypto:BTC/USD", "5m", undefined, undefined, undefined, () => {}));
  await tick();
  const asks = sent.filter((ask) => ask.type === "stream");
  expect(asks.map((ask) => [ask.symbols?.[0], ask.timeframe, "session" in ask ? ask.session : "none"])).toEqual([
    ["equity:SPY", "5m", "regular"],
    ["future:ESZ26", "5m", "none"],
    ["equity:SPY", "D", "regular"],
    ["future:ESZ26", "D", "none"],
    ["future:ESZ26", "30m", "none"],
    ["crypto:BTC/USD", "5m", "none"],
  ]);
});

// A pane's rows (`state/chart.ts`).

const { joinPair, joinView } = await import("./chart");
const { unpinned } = await import("../../../plugins/chart/ui/acts");

/** Joins the pair and answers the id its stream went out under. */
async function joined(symbol: string, timeframe: string) {
  let woke = 0;
  const pair = joinPair(symbol, timeframe, undefined, undefined, undefined, () => woke++);
  stops.push(pair.leave);
  await tick();
  const id = sent.findLast((ask) => ask.type === "stream" && ask.symbols?.[0] === symbol && ask.timeframe === timeframe)!.id;
  return { pair, id, woke: () => woke };
}
const closes = (rows: { t: number; c: number }[] | undefined) => rows?.map(({ t, c }) => [t, c]);

test("a pane holds nothing until its first frame; a new load's history replaces its rows", async () => {
  const { pair, id, woke } = await joined("AAPL", "1m");
  expect(pair.node()).toBeUndefined();
  live().frame({ type: "rows", id, history: true, load: true }, batch([[60, 1n, 1n, true], [120, 2n, 1n, true]]));
  expect(closes(pair.node()?.rows)).toEqual([[60, 1e-10], [120, 2e-10]]);
  live().frame({ type: "rows", id, history: true, load: true }, batch([[120, 3n, 1n, true], [180, 4n, 1n, false]]));
  expect(closes(pair.node()?.rows)).toEqual([[120, 3e-10], [180, 4e-10]]);
  expect(pair.node()?.rows?.at(-1)?.closed).toBe(false);
  expect(pair.node()?.rows?.[0]).not.toHaveProperty("closed");
  expect(woke()).toBe(2);
});

test("a new load not wholly older than the held rows replaces them, overlap and all: no two vendors' bars mixed", async () => {
  const { pair, id } = await joined("AAPL", "15m");
  live().frame({ type: "rows", id, history: true, load: true }, batch([[3600, 1n, 1n, true], [4500, 1n, 1n, true]]));
  live().frame({ type: "rows", id, history: true, load: true }, batch([[2700, 2n, 1n, true], [3600, 2n, 1n, true]]));
  expect(closes(pair.node()?.rows)).toEqual([[2700, 2e-10], [3600, 2e-10]]);
});

test("a history frame of the same load merges by bucket, its rows replacing theirs", async () => {
  const { pair, id } = await joined("AAPL", "30m");
  live().frame({ type: "rows", id, history: true, load: true }, batch([[3600, 1n, 1n, true], [5400, 1n, 1n, true]]));
  live().frame({ type: "rows", id, history: true }, batch([[1800, 2n, 1n, true], [3600, 2n, 1n, true]]));
  expect(closes(pair.node()?.rows)).toEqual([[1800, 2e-10], [3600, 2e-10], [5400, 1e-10]]);
});

test("a history frame wholly older than the held rows is a pan-back: it goes in front", async () => {
  const { pair, id } = await joined("AAPL", "5m");
  live().frame({ type: "rows", id, history: true }, batch([[3000, 1n, 1n, true], [3300, 1n, 1n, true]]));
  live().frame({ type: "rows", id, history: true }, batch([[2400, 1n, 1n, true], [2700, 1n, 1n, true]]));
  expect(pair.node()?.rows?.map((row) => row.t)).toEqual([2400, 2700, 3000, 3300]);
  expect(pair.node()?.extent).toEqual({ first_utc: 2400, last_utc: 3300 });
  expect(pair.node()?.count).toBe(4);
});

test("a live row replaces its bar or goes in order", async () => {
  const { pair, id } = await joined("MSFT", "1m");
  live().frame({ type: "rows", id, history: true }, batch([[60, 1n, 1n, true], [120, 2n, 1n, false]]));
  live().frame({ type: "rows", id, history: false }, batch([[120, 5n, 1n, true], [180, 6n, 1n, false]]));
  expect(closes(pair.node()?.rows)).toEqual([[60, 1e-10], [120, 5e-10], [180, 6e-10]]);
  expect(pair.node()?.extent).toEqual({ first_utc: 60, last_utc: 180 });
  expect(pair.node()?.count).toBe(3);
});

test("live frames keep the history array a pane rebuilds on: a tick updates its last row, a new bar appends to it", async () => {
  const { pair, id, woke } = await joined("ORCL", "1m");
  live().frame({ type: "rows", id, history: true }, batch([[60, 1n, 1n, true], [120, 2n, 1n, false]]));
  const history = pair.node()!.rows;
  for (const m of [3n, 4n, 5n]) live().frame({ type: "rows", id, history: false }, batch([[120, m, 1n, false]]));
  expect(pair.node()!.rows).toBe(history);
  expect(closes(pair.node()?.rows)).toEqual([[60, 1e-10], [120, 5e-10]]);
  // The ticks wake no plain reader; the bar closing and the next forming does.
  expect(woke()).toBe(1);
  live().frame({ type: "rows", id, history: false }, batch([[120, 6n, 1n, true], [180, 7n, 1n, false]]));
  expect(woke()).toBe(2);
  expect(pair.node()!.rows).toBe(history);
  expect(closes(pair.node()?.rows)).toEqual([[60, 1e-10], [120, 6e-10], [180, 7e-10]]);
  expect([pair.node()?.count, pair.node()?.extent?.last_utc]).toEqual([3, 180]);
});

test("a late close after the next bar formed replaces its row in place; a stale forming frame never reopens one", async () => {
  const { pair, id } = await joined("META", "1m");
  live().frame({ type: "rows", id, history: true }, batch([[60, 1n, 1n, true]]));
  const history = pair.node()!.rows;
  // forming N, forming N+1, N's close late, forming N+1, N+1's close.
  for (const row of [[120, 2n, 1n, false], [180, 3n, 1n, false], [120, 4n, 1n, true], [180, 5n, 1n, false], [180, 6n, 1n, true]] as const) {
    live().frame({ type: "rows", id, history: false }, batch([[...row]]));
  }
  expect(pair.node()!.rows).toBe(history);
  expect(pair.node()!.rows!.map(({ t, c, closed }) => [t, c, closed])).toEqual([
    [60, 1e-10, undefined],
    [120, 4e-10, undefined],
    [180, 6e-10, undefined],
  ]);
  live().frame({ type: "rows", id, history: false }, batch([[120, 7n, 1n, false], [180, 8n, 1n, false]]));
  expect(closes(pair.node()?.rows)).toEqual([[60, 1e-10], [120, 4e-10], [180, 6e-10]]);
});

test("an intraday status's prev_close, the kernel's decimal text, is the pane's previous close; a later status moves it", async () => {
  const { pair, id } = await joined("AAPL", "5m");
  const said = (prev_close: string | null) => live().frame({ type: "status", id, symbol: "AAPL", provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "regular", adjusted: true, prev_close, error: null });
  said("344.17");
  expect(pair.node()?.prev_close).toBe(344.17);
  said(null);
  expect(pair.node()?.prev_close).toBeNull();
});

test("a closed socket marks each pane's feed disconnected, keeping the facts it had; the next status says live again", async () => {
  const { pair, id } = await joined("AAPL", "5m");
  const said = (liveness: string) => live().frame({ type: "status", id, symbol: "AAPL", provider: "alpaca", liveness, delay_s: null, last_tick_utc: 1_700_000_000, session: "regular", adjusted: true, error: null });
  said("live");
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  expect(pair.node()).toMatchObject({ liveness: "disconnected", source: "alpaca", last_tick_utc: 1_700_000_000 });
  await reopen();
  said("live");
  expect(pair.node()?.liveness).toBe("live");
});

test("a status frame fills the load's facts, and alone shows a pane with no rows", async () => {
  const { pair, id } = await joined("NVDA", "D");
  live().frame({ type: "status", id, symbol: "NVDA", provider: "alpaca", liveness: "delayed", delay_s: 900, last_tick_utc: 1_700_000_000, session: "regular", adjusted: true, error: null });
  expect(pair.node()).toEqual({
    rows: [],
    count: 0,
    extent: null,
    source: "alpaca",
    error: null,
    code: null,
    liveness: "delayed",
    delay_s: 900,
    last_tick_utc: 1_700_000_000,
    segments: [],
    gaps: [],
    draws: [],
    providers: [],
    session: "regular",
    adjusted: true,
    prev_close: null,
    older: null,
    older_error: null,
    whole: true,
    epoch: 0,
  });
  const draws = [{ provider: "alpaca", login: "0000121", limit: "data" }];
  const providers = [{ provider: "alpaca", serves: true, tier: "realtime", basis: "split" }, { provider: "massive", serves: false, tier: "realtime", basis: "split", reason: "not_linked" }];
  live().frame({ type: "status", id, symbol: "NVDA", provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "regular", adjusted: true, error: null, draws, providers, pin: "alpaca" });
  expect([pair.node()?.draws, pair.node()?.providers]).toEqual([draws, providers]);
  live().frame({ type: "status", id, symbol: "NVDA", provider: "failed", liveness: "disconnected", delay_s: null, last_tick_utc: null, session: null, adjusted: null, error: "No data for NVDA", code: "not_listed" });
  expect([pair.node()?.source, pair.node()?.error, pair.node()?.code]).toEqual(["failed", "No data for NVDA", "not_listed"]);
});

test("a pinned pair asks its provider, and the stream's refusal (422 not_linked) is its status: a pane clears its pin once on it", async () => {
  const pair = joinPair("SPY", "5m", undefined, undefined, "massive", () => {});
  stops.push(pair.leave);
  await tick();
  const ask = sent.findLast((one) => one.type === "stream" && one.symbols?.[0] === "SPY")!;
  expect(ask).toMatchObject({ product: "bars", timeframe: "5m", provider: "massive" });
  live().frame({ type: "error", id: ask.id, status: 422, error: { error: "not_linked", reason: "massive is not linked" } });
  expect([pair.node()?.code, pair.node()?.error, pair.node()?.rows]).toEqual(["not_linked", "massive is not linked", []]);
  const chart = "desk/d1/chart/1";
  const { path, body } = unpinned(chart, "massive", pair.node()?.code)!;
  expect({ path, body }).toEqual({ path: "desk/d1/chart/set_provider", body: { pane_id: 1, provider: null } });
  expect([unpinned(chart, null, "not_linked"), unpinned(chart, "massive", "not_served")]).toEqual([null, null]);
});

test("a load's rows are whole only once its status frame follows its history frames", async () => {
  const { pair, id } = await joined("AMD", "1m");
  live().frame({ type: "rows", id, history: true, load: true }, batch([[60, 1n, 1n, true]]));
  live().frame({ type: "rows", id, history: true }, batch([[120, 1n, 1n, true]]));
  expect([pair.node()?.count, pair.node()?.whole]).toEqual([2, false]);
  live().frame({ type: "status", id, symbol: "AMD", provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "regular", adjusted: true, error: null });
  expect(pair.node()?.whole).toBe(true);
});

test("a reopened socket streams from the first held bar, and its history replaces the rows", async () => {
  const { pair, id } = await joined("equity:TSLA", "1m");
  live().frame({ type: "rows", id, history: true }, batch([[600, 1n, 1n, true], [660, 1n, 1n, true]]));
  sent.length = 0;
  jest.useFakeTimers();
  live().onclose?.({ code: 1000 });
  await reopen();
  expect(sent.find((ask) => ask.symbols?.[0] === "equity:TSLA")).toEqual({ type: "stream", id, product: "bars", symbols: ["equity:TSLA"], timeframe: "1m", session: "regular", from: 600 } as never);
  live().frame({ type: "rows", id, history: true }, batch([[600, 2n, 1n, true], [660, 2n, 1n, true], [720, 2n, 1n, false]]));
  expect(pair.node()?.rows?.map((row) => row.t)).toEqual([600, 660, 720]);
});

test("a view change unsubscribes the old pair once its last reader leaves", async () => {
  const first = await joined("AMD", "5m");
  const other = joinPair("AMD", "5m", undefined, undefined, undefined, () => {});
  sent.length = 0;
  other.leave();
  expect(sent).toEqual([]);
  first.pair.leave();
  stops.splice(stops.indexOf(first.pair.leave), 1);
  expect(sent).toEqual([{ type: "unsubscribe", id: first.id }]);
  await joined("AMD", "1h");
  expect(sent.at(-1)).toMatchObject({ type: "stream", symbols: ["AMD"], timeframe: "1h" });
});

test("a frozen view's rows are one get of its span, no stream, and the rows it answers", async () => {
  await tick();
  sent.length = 0;
  const pair = joinView({ symbol: "equity:AAPL", timeframe: "5m", window: { from: 1_700_000_000, to: 1_700_000_600 } }, () => {})!;
  stops.push(pair.leave);
  await tick();
  expect(sent.some((ask) => ask.type === "stream")).toBe(false);
  const get = sent.find((ask) => ask.type === "get")!;
  expect(Object.fromEntries(new URLSearchParams(get.query))).toEqual({
    symbols: "equity:AAPL",
    timeframe: "5m",
    from: "1700000000",
    to: "1700000600",
    store_only: "1",
    limit: "10000",
  });
  live().frame({ type: "rows", id: get.id, cursor: null }, page([[1_700_000_000, 186.1, 186.5, 185.75, 186.05, 16211], [1_700_000_300, 186.05, 186.2, 186, 186.15, 900]]));
  expect(pair.node()?.rows?.map(({ t, o, h, l, c, v }) => [t, o, h, l, c, v])).toEqual([
    [1_700_000_000, 186.1, 186.5, 185.75, 186.05, 16211],
    [1_700_000_300, 186.05, 186.2, 186, 186.15, 900],
  ]);
  expect([pair.node()?.count, pair.node()?.extent?.last_utc]).toEqual([2, 1_700_000_300]);
  const { source, liveness, session, adjusted, error } = pair.node()!;
  expect({ source, liveness, session, adjusted, error }).toEqual({ source: "alpaca", liveness: "historical", session: null, adjusted: true, error: null });
});

test("a bodiless rows answer to a get is no rows, not a throw", async () => {
  const heard: [unknown, unknown][] = [];
  stops.push(getBars("equity:AAPL", "5m", "symbols=equity:AAPL", (rows, error) => heard.push([rows, error])));
  await tick();
  live().frame({ type: "rows", id: sent.findLast((ask) => ask.type === "get")!.id, cursor: null });
  expect(heard).toEqual([[[], null]]);
});

test("a refused frozen get is the pane's error", async () => {
  const pair = joinView({ symbol: "equity:MSFT", timeframe: "5m", window: { from: 600, to: 1200 } }, () => {})!;
  stops.push(pair.leave);
  await tick();
  const get = sent.findLast((ask) => ask.type === "get")!;
  live().frame({ type: "error", id: get.id, status: 409, error: { error: "fetch_first", reason: "the store does not hold 1 span(s)" } });
  expect([pair.node()?.count, pair.node()?.error]).toEqual([0, "the store does not hold 1 span(s)"]);
});

test("a coin's fractional volume draws as its value, streamed or got", async () => {
  const heard: { v: number }[] = [];
  stops.push(subscribeBars("BTC/USD", "1m", undefined, undefined, undefined, (bar) => heard.push(bar)));
  await tick();
  const id = sent.findLast((ask) => ask.type === "stream" && ask.symbols?.[0] === "BTC/USD")!.id;
  live().frame({ type: "rows", id, history: false }, batch([[1_700_000_060, 1n, 5_000_000_000n, false]]));
  expect(heard.map(({ v }) => v)).toEqual([0.5]);
  const pair = joinView({ symbol: "BTC/USD", timeframe: "5m", window: { from: 1_700_000_000, to: 1_700_000_300 } }, () => {})!;
  stops.push(pair.leave);
  await tick();
  const get = sent.findLast((ask) => ask.type === "get")!;
  live().frame({ type: "rows", id: get.id, cursor: null }, page([[1_700_000_000, 1, 1, 1, 1, 0.0125]]));
  expect(pair.node()?.rows?.map(({ v }) => v)).toEqual([0.0125]);
});

// A pane's rows in a chart style (`state/chart.ts`).

const { foldStyled, joinStyled } = await import("./chart");

/** Whole prices as Decimal128(38, 10) cells, a null where none. */
function nullable(values: (number | null)[]) {
  const words = new Uint32Array(values.length * 4);
  const valid = new Uint8Array(Math.ceil(values.length / 8));
  values.forEach((value, i) => {
    if (value === null) return;
    valid[i >> 3]! |= 1 << (i & 7);
    const bits = BigInt.asUintN(128, BigInt(value) * 10_000_000_000n);
    for (let w = 0; w < 4; w++) words[i * 4 + w] = Number((bits >> BigInt(32 * w)) & 0xffff_ffffn);
  });
  const nulls = values.filter((value) => value === null).length;
  return makeVector(makeData({ type: new Decimal(10, 38, 128), length: values.length, nullCount: nulls, nullBitmap: nulls > 0 ? valid : null, data: words }));
}

/** A styled batch as the kernel encodes a brick style's rows: `[n, t, open, close, up, back?]`, the prices whole. */
function bricks(rows: [number, number, number, number, boolean, number?][], closed = true): Uint8Array {
  const cells = (of: (row: (typeof rows)[number]) => number) => decimals(rows.map((row) => BigInt(of(row)) * 10_000_000_000n));
  const backs = rows.map(([, , , , , back]) => (back === undefined ? null : back));
  return tableToIPC(
    new Table({
      symbol: vectorFromArray(rows.map(() => "AAPL"), new Utf8()),
      n: vectorFromArray(rows.map(([n]) => BigInt(n)), new Uint64()),
      start_dt: makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: rows.length, data: BigInt64Array.from(rows.map(([, t]) => BigInt(t) * 1_000_000n)) })),
      open: cells(([, , o]) => o),
      high: cells(([, , o, c]) => Math.max(o, c)),
      low: cells(([, , o, c]) => Math.min(o, c)),
      close: cells(([, , , c]) => c),
      volume: cells(() => 1),
      closed: vectorFromArray(rows.map(() => closed), new Bool()),
      up: vectorFromArray(rows.map(([, , , , up]) => up), new Bool()),
      back: nullable(backs),
    }),
    "stream",
  );
}

test("a styled pane streams its style's words on the pair, apart from the time wire, and leaves it", async () => {
  sent.length = 0;
  let woke = 0;
  const styled = joinStyled({ symbol: "equity:AAPL", timeframe: "1m" }, { style: "point_figure", box: "0.5", reversal: 3, one_step_back: true }, () => woke++)!;
  await tick();
  const ask = sent.find((one) => one.type === "stream")!;
  expect(ask).toEqual({ type: "stream", id: ask.id, product: "bars", symbols: ["equity:AAPL"], timeframe: "1m", session: "regular", style: "point_figure", box: "0.5", reversal: 3, one_step_back: true } as never);
  live().frame({ type: "rows", id: ask.id, history: true }, bricks([[0, 60, 100, 103, true], [1, 120, 102, 104, true, 103]]));
  expect(styled.node()?.rows.map(({ t, o, c, up, back }) => [t, o, c, up, back])).toEqual([
    [60, 100, 103, true, undefined],
    [120, 102, 104, true, 103],
  ]);
  expect(woke).toBe(1);
  styled.leave();
  expect(sent.at(-1)).toEqual({ type: "unsubscribe", id: ask.id });
});

test("a brick history frame truncates at its first n and appends; a from frame truncates at n; an empty history empties", () => {
  const frame = (n: number, c: number, closed = true) => ({ symbol: "AAPL", timeframe: "1m", t: 60 * (n + 1), o: c - 1, h: c, l: c - 1, c, v: 1, closed, n, up: true });
  const first = foldStyled([], [frame(0, 1), frame(1, 2)], { history: true });
  // A 4,096-row history's next frame goes on from its first n.
  const chunked = foldStyled(first, [frame(2, 3), frame(3, 4)], { history: true });
  expect(chunked.map((row) => row.c)).toEqual([1, 2, 3, 4]);
  // A rebuild (an older reach) starts again at n 0.
  expect(foldStyled(chunked, [frame(0, 9)], { history: true }).map((row) => row.c)).toEqual([9]);
  // A live bar rewrites the rows from n: the forming brick, then the next.
  const live = foldStyled(chunked, [frame(3, 5, false), frame(4, 6, false)], { from: 3 });
  expect(live.map((row) => [row.c, row.closed])).toEqual([
    [1, undefined],
    [2, undefined],
    [3, undefined],
    [5, false],
    [6, false],
  ]);
  // A vanished projection: no rows, truncated only.
  expect(foldStyled(live, [], { from: 3 }).map((row) => row.c)).toEqual([1, 2, 3]);
  expect(foldStyled(live, [], { history: true })).toEqual([]);
  expect(live).not.toBe(chunked);
});

test("a Heikin Ashi history frame merges by bucket, as time bars; its live frame rewrites from n", () => {
  const bar = (t: number, c: number) => ({ symbol: "AAPL", timeframe: "1m", t, o: c, h: c, l: c, c, v: 1, closed: true });
  const held = foldStyled([], [bar(60, 1), bar(120, 2)], { history: true });
  expect(foldStyled(held, [bar(120, 3), bar(180, 4)], { history: true }).map(({ t, c }) => [t, c])).toEqual([
    [60, 1],
    [120, 3],
    [180, 4],
  ]);
  expect(foldStyled(held, [bar(120, 5)], { from: 1 }).map(({ t, c }) => [t, c])).toEqual([
    [60, 1],
    [120, 5],
  ]);
});

test("a style past the kernel's cap is its refusal, in the kernel's words, and no rows", async () => {
  sent.length = 0;
  const styled = joinStyled({ symbol: "equity:MSFT", timeframe: "1m" }, { style: "renko", box: "0.0001" }, () => {})!;
  stops.push(styled.leave);
  await tick();
  const id = sent.find((one) => one.type === "stream")!.id;
  live().frame({ type: "rows", id, history: true }, bricks([[0, 60, 100, 101, true]]));
  live().frame({ type: "error", id, status: 422, error: { error: "too_many_rows", reason: "box too small for this span: over 50000 rows" } });
  expect(styled.node()).toMatchObject({ rows: [], refused: "box too small for this span: over 50000 rows" });
});

test("a frozen styled pane is one styled get of its span", async () => {
  sent.length = 0;
  const styled = joinStyled({ symbol: "equity:AAPL", timeframe: "5m", window: { from: 600, to: 1200 } }, { style: "line_break", lines: 3 }, () => {})!;
  stops.push(styled.leave);
  await tick();
  expect(sent.some((ask) => ask.type === "stream")).toBe(false);
  const get = sent.find((ask) => ask.type === "get")!;
  expect(Object.fromEntries(new URLSearchParams(get.query))).toMatchObject({ symbols: "equity:AAPL", timeframe: "5m", from: "600", to: "1200", style: "line_break", lines: "3" });
  live().frame({ type: "rows", id: get.id, cursor: null }, bricks([[0, 600, 100, 102, true]]));
  expect(styled.node()?.rows.map(({ t, c, up }) => [t, c, up])).toEqual([[600, 102, true]]);
});

test("a reopened styled stream's first history frame replaces the held rows, so its next from-n frame lands on its own bar", async () => {
  sent.length = 0;
  const styled = joinStyled({ symbol: "equity:AMZN", timeframe: "1m" }, { style: "heikin" }, () => {})!;
  stops.push(styled.leave);
  await tick();
  const id = sent.find((one) => one.type === "stream")!.id;
  // A pan-back's older reach held: four bars.
  live().frame({ type: "rows", id, history: true }, batch([[60, 1n, 1n, true], [120, 2n, 1n, true], [180, 3n, 1n, true], [240, 4n, 1n, false]]));
  const epoch = styled.node()!.epoch;
  jest.useFakeTimers();
  live().onclose?.({ code: 1000 });
  await reopen();
  // The kernel's series afresh is its own reach: two bars, then a tick of the last from n 1.
  live().frame({ type: "rows", id, history: true }, batch([[180, 5n, 1n, true], [240, 6n, 1n, false]]));
  live().frame({ type: "rows", id, from: 1 }, batch([[240, 7n, 1n, false]]));
  expect(styled.node()?.rows.map((row) => row.t)).toEqual([180, 240]);
  // A tick in the same epoch says where it starts, for the pane to write in place.
  expect(styled.node()).toMatchObject({ epoch: epoch + 1, from: 1 });
});
