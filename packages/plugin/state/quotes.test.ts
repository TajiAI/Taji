import { afterEach, beforeEach, expect, jest, test } from "bun:test";
import { turn } from "@taji/kit/test/until";

import { dayQuotesArrow, type DayJson } from "../test/data";
import { mockModule } from "@taji/kit/test/mockModule";
import { install, live, sent } from "./market.fake";
import { reopen } from "./reopen.fake";
import { held, hold } from "./timers.fake";

/** One hook mounted outside React: its hooks by call order, effects run after each render, and a store's wake rendering
 *  again only when its snapshot moved, as React does; `wakes` counts the store's calls of the wake. */
type Slot = { deps?: unknown[]; value?: unknown; cleanup?: (() => void) | void; sub?: unknown; unsub?: () => void; snap?: () => unknown };
type Harness = { slots: Slot[]; at: number; effects: (() => void)[]; render: () => void };
let current: Harness | null = null;
const same = (a: unknown[] | undefined, b: unknown[]) => a !== undefined && a.length === b.length && a.every((one, i) => Object.is(one, b[i]));
const slot = () => (current!.slots[current!.at++] ??= {});
await mockModule<typeof import("react")>("react", () => ({
  useMemo: (make: () => unknown, deps: unknown[]) => {
    const one = slot();
    if (!same(one.deps, deps)) [one.deps, one.value] = [deps, make()];
    return one.value;
  },
  useCallback: (fn: unknown, deps: unknown[]) => {
    const one = slot();
    if (!same(one.deps, deps)) [one.deps, one.value] = [deps, fn];
    return one.value;
  },
  useEffect: (effect: () => (() => void) | void, deps: unknown[]) => {
    const one = slot();
    if (same(one.deps, deps)) return;
    one.deps = deps;
    current!.effects.push(() => {
      if (one.cleanup) one.cleanup();
      one.cleanup = effect();
    });
  },
  useSyncExternalStore: (sub: (wake: () => void) => () => void, snap: () => unknown) => {
    const one = slot();
    const harness = current!;
    one.snap = snap;
    one.value = snap();
    if (one.sub !== sub) {
      one.unsub?.();
      one.sub = sub;
      one.unsub = sub(() => {
        mounted.get(harness)!.wakes++;
        if (!Object.is(one.snap!(), one.value)) harness.render();
      });
    }
    return one.value;
  },
}));
const mounted = new Map<Harness, { wakes: number; renders: number }>();
function mount<T>(hook: () => T) {
  const seen = { wakes: 0, renders: 0, out: undefined as T };
  const harness: Harness = {
    slots: [],
    at: 0,
    effects: [],
    render: () => {
      [current, harness.at] = [harness, 0];
      seen.renders++;
      seen.out = hook();
      current = null;
      for (const run of harness.effects.splice(0)) run();
    },
  };
  mounted.set(harness, seen);
  harness.render();
  stops.push(() => {
    for (const one of harness.slots) (one.cleanup?.(), one.unsub?.());
    mounted.delete(harness);
  });
  return Object.assign(seen, { render: harness.render });
}

const { quoteOf, useDayQuote, useQuotes, useStreamedQuote, watchQuote, watchQuotes } = await import("./quotes");

const stops: (() => void)[] = [];
beforeEach(install);
afterEach(async () => {
  jest.useRealTimers();
  for (const stop of stops.splice(0)) stop();
  await turn();
  sent.length = 0;
});

const day = (change: string | null, session: string, symbol = "equity:AAPL"): DayJson & { provider: string } => ({
  symbol,
  provider: "alpaca",
  last: "254.63",
  as_of: 1_790_000_000,
  prev_close: "250.3",
  change,
  change_pct: change === null ? null : "1.7299",
  session_close: session === "post" ? "254.38" : null,
  session,
  session_change: session === "post" ? "0.25" : null,
  session_change_pct: session === "post" ? "0.0982" : null,
  next: { session: "closed", at: 1_790_014_400 },
});
const day0 = (ticker: string) => day("4.33", "regular", `equity:${ticker}`);
/** The kernel's tick frame: `{type: "rows", id, history: false}` over the quotes Arrow. */
const rows = (id: string, ...days: DayJson[]) => live().frame({ type: "rows", id, history: false }, dayQuotesArrow(days));

test("a symbol's day is the kernel's Arrow row as streamed, the newest replacing it; nothing before the first", async () => {
  stops.push(watchQuote("equity:AAPL"));
  expect(quoteOf("equity:AAPL")).toBeUndefined();
  await turn();
  const ask = sent.find((one) => one.product === "quotes")!;
  // Each item names its kind; `class` is never sent beside it.
  expect(ask).toEqual({ type: "stream", id: ask.id, product: "quotes", symbols: ["equity:AAPL"], session: "24h" } as never);
  rows(ask.id, day("4.33", "regular"));
  expect(quoteOf("equity:AAPL")).toEqual(day("4.33", "regular") as never);
  rows(ask.id, day("4.33", "post"));
  expect([quoteOf("equity:AAPL")!.session_close, quoteOf("equity:AAPL")!.session_change]).toEqual(["254.38", "0.25"]);
  // Another stream's frame, or a status, is not this one's day.
  rows("other", day(null, "closed"));
  live().frame({ type: "status", id: ask.id, symbol: "AAPL", provider: "alpaca", liveness: "live" });
  expect(quoteOf("equity:AAPL")!.change).toBe("4.33");
});

test("a refusal shows no day, only why; two readers share one stream, unsubscribed when the last stops", async () => {
  stops.push(watchQuote("equity:SPY"), watchQuote("equity:SPY"));
  await turn();
  const asks = sent.filter((one) => one.product === "quotes");
  expect(asks.length).toBe(1);
  rows(asks[0]!.id, day("1", "regular", "equity:SPY"));
  expect(quoteOf("equity:SPY")!.symbol).toBe("equity:SPY");
  live().frame({ type: "error", id: asks[0]!.id, status: 400, error: { error: "bad_ask" } });
  expect(quoteOf("equity:SPY")).toMatchObject({ last: null, change: null, refused: "bad_ask" });
  stops.pop()!();
  await turn();
  expect(sent.some((one) => one.type === "unsubscribe")).toBe(false);
  stops.pop()!();
  await turn();
  expect(sent.filter((one) => one.type === "unsubscribe")).toEqual([{ type: "unsubscribe", id: asks[0]!.id }]);
});

test("each stream asks its item and the kernel echoes the item's Display form: the stream's row is still that item's day", async () => {
  stops.push(watchQuote("continuous:@ES"), watchQuote("index:$SPX"), watchQuote("future:ESZ26"));
  await turn();
  const [es, spx, dated] = ["continuous:@ES", "index:$SPX", "future:ESZ26"].map((item) => sent.find((one) => one.product === "quotes" && one.symbols?.[0] === item)!);
  rows(es!.id, day("12.5", "regular", "continuous:@ES"));
  rows(spx!.id, day("-8.47", "regular", "index:$SPX"));
  rows(dated!.id, day("3", "regular", "future:ESZ26"));
  expect(quoteOf("continuous:@ES")!.change).toBe("12.5");
  expect(quoteOf("index:$SPX")!.change).toBe("-8.47");
  expect(quoteOf("future:ESZ26")!.change).toBe("3");
  // The day is the asked item's, as its readers key it.
  expect(quoteOf("index:$SPX")!.symbol).toBe("index:$SPX");
});

test("a seed answered after a fresher streamed row is dropped: the newer row stays shown", async () => {
  stops.push(watchQuote("equity:MSFT", true));
  await turn();
  const ask = sent.find((one) => one.type === "stream" && one.symbols?.[0] === "equity:MSFT")!;
  const get = sent.find((one) => one.type === "get")!;
  rows(ask.id, { ...day("3", "regular", "equity:MSFT"), last: "260" });
  live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([{ ...day("2", "regular", "equity:MSFT"), last: "258" }]));
  expect([quoteOf("equity:MSFT")!.last, quoteOf("equity:MSFT")!.change]).toEqual(["260", "3"]);
});

test("a streamed book that states no price keeps the last one stated, whichever came first; the next price replaces it", async () => {
  stops.push(...["AAPL", "MSFT"].map((ticker) => watchQuote(`equity:${ticker}`, true)));
  await turn();
  const [aapl, msft] = sent.filter((one) => one.type === "stream").map((one) => one.id!);
  const booked = (ticker: string): DayJson => ({ ...day0(ticker), last: null, as_of: null, change: null, change_pct: null, session: "post" });
  rows(`${aapl}.get`, day0("AAPL"));
  rows(aapl!, booked("AAPL"));
  rows(msft!, booked("MSFT"));
  expect(quoteOf("equity:MSFT")).toMatchObject({ last: null });
  rows(`${msft}.get`, day0("MSFT"));
  for (const ticker of ["AAPL", "MSFT"]) expect(quoteOf(`equity:${ticker}`)).toMatchObject({ last: "254.63", as_of: 1_790_000_000, change: "4.33", session: "post" });
  rows(aapl!, { ...day0("AAPL"), last: "255.00" });
  expect(quoteOf("equity:AAPL")).toMatchObject({ last: "255", session: "regular" });
});

test("the watchlist's path seeds each symbol with a get, so a quiet or refused one still shows its last close", async () => {
  stops.push(watchQuotes(["equity:NVDA"]));
  await turn();
  const get = sent.find((one) => one.type === "get" && one.product === "quotes")!;
  expect(get).toEqual({ type: "get", id: get.id, product: "quotes", query: "symbols=equity%3ANVDA" });
});

test("a stream refusal does not drop the seed's answer", async () => {
  stops.push(watchQuote("equity:TSLA", true));
  await turn();
  const ask = sent.find((one) => one.type === "stream" && one.symbols?.[0] === "equity:TSLA")!;
  const get = sent.find((one) => one.type === "get")!;
  live().frame({ type: "error", id: ask.id, status: 400, error: { error: "no_stream" } });
  live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([day("4.33", "closed", "TSLA")]));
  expect(quoteOf("equity:TSLA")!.change).toBe("4.33");
});

test("a symbol nobody lists: its stream opens live and frames nothing, so the seed's refusal is its day, through a later status, until a row comes", async () => {
  stops.push(watchQuote("equity:ZLM", true));
  await turn();
  const ask = sent.find((one) => one.type === "stream" && one.symbols?.[0] === "equity:ZLM")!;
  const get = sent.find((one) => one.type === "get")!;
  live().frame({ type: "status", id: ask.id, symbol: "ZLM", provider: "yahoo", liveness: "live", delay_s: null });
  expect(quoteOf("equity:ZLM")).toBeUndefined();
  live().frame({ type: "error", id: get.id, status: 502, error: { error: "vendor", reason: "yahoo answered no quote for ZLM" } });
  expect(quoteOf("equity:ZLM")).toMatchObject({ last: null, refused: "yahoo answered no quote for ZLM", refused_code: "vendor" });
  live().frame({ type: "status", id: ask.id, symbol: "ZLM", provider: "yahoo", liveness: "stale", delay_s: null });
  expect(quoteOf("equity:ZLM")!.refused).toBe("yahoo answered no quote for ZLM");
  rows(ask.id, day("5", "regular", "ZLM"));
  expect(quoteOf("equity:ZLM")).toMatchObject({ change: "5" });
  expect(quoteOf("equity:ZLM")!.refused).toBeUndefined();
});

test("a stream not live says why beside the seed's day: a refusal and its tag, a failed status, a lapse; a row clears it", async () => {
  stops.push(watchQuote("equity:META", true));
  await turn();
  const ask = sent.find((one) => one.type === "stream" && one.symbols?.[0] === "equity:META")!;
  const get = sent.find((one) => one.type === "get")!;
  live().frame({ type: "error", id: ask.id, status: 501, error: { error: "not_served", reason: "tradovate: serves no equity quotes" } });
  expect(quoteOf("equity:META")).toMatchObject({ last: null, refused: "tradovate: serves no equity quotes", refused_code: "not_served" });
  live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([day("4.33", "regular", "META")]));
  expect(quoteOf("equity:META")).toMatchObject({ last: "254.63", refused: "tradovate: serves no equity quotes" });
  live().frame({ type: "status", id: ask.id, symbol: "META", provider: "failed", liveness: null, error: "massive: your plan does not stream quotes", code: null });
  expect(quoteOf("equity:META")!.refused).toBe("massive: your plan does not stream quotes");
  live().frame({ type: "status", id: ask.id, symbol: "META", provider: "alpaca", liveness: "disconnected", error: "the stream closed" });
  expect(quoteOf("equity:META")).toMatchObject({ lapsed: "the stream closed" });
  expect(quoteOf("equity:META")!.refused).toBeUndefined();
  rows(ask.id, day("5", "regular", "META"));
  expect(quoteOf("equity:META")).toMatchObject({ change: "5" });
  expect(quoteOf("equity:META")!.lapsed).toBeUndefined();
});

test("a closed socket keeps each day's figures marked lapsed and clears the book, a quiet stream lapsed too; a row clears the mark", async () => {
  const book = mount(() => useStreamedQuote("equity:AAPL", true));
  stops.push(watchQuote("equity:MSFT"));
  await turn();
  rows(askOf("equity:AAPL").id, { ...day0("AAPL"), bid: "254.6", ask: "254.7" });
  await turn();
  expect(book.out).toMatchObject({ bid: 254.6, ask: 254.7 });
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  expect(quoteOf("equity:AAPL")).toEqual({ ...day0("AAPL"), lapsed: "disconnected" } as never);
  expect(quoteOf("equity:MSFT")).toMatchObject({ last: null, lapsed: "disconnected" });
  sent.length = 0;
  await reopen();
  expect(book.out).toBeUndefined();
  // A quiet symbol frames nothing till its next tick: the reopen states a seeded one again, held day or not.
  expect(sent.filter((one) => one.type === "get").map((one) => one.query)).toEqual(["symbols=equity%3AAAPL"]);
  rows(askOf("equity:AAPL").id, day0("AAPL"));
  await turn();
  expect(quoteOf("equity:AAPL")!.lapsed).toBeUndefined();
});

test("a price from before a lapse never stands beside a live book: a row of a book alone after it asks the quote again, whose answer shows", async () => {
  const booked: DayJson = { ...day0("AAPL"), last: null, as_of: null, change: null, change_pct: null, bid: "261.0", ask: "261.1" };
  const fresh: DayJson = { ...day0("AAPL"), last: "261.05", change: "10.75" };
  const lapse = (id: string) => live().frame({ type: "status", id, symbol: "AAPL", provider: "alpaca", liveness: "disconnected", error: "the stream closed" });
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  const { id } = askOf("equity:AAPL");
  const gets = () => sent.filter((one) => one.type === "get").length;
  rows(id, day0("AAPL"));
  lapse(id);
  expect(quoteOf("equity:AAPL")).toMatchObject({ last: "254.63", lapsed: "the stream closed" });
  rows(id, booked);
  expect(quoteOf("equity:AAPL")).toMatchObject({ last: null });
  expect(quoteOf("equity:AAPL")!.lapsed).toBeUndefined();
  expect(gets()).toBe(1);
  rows(id, booked);
  expect(gets()).toBe(1);
  rows(`${id}.get`, fresh);
  expect(quoteOf("equity:AAPL")).toMatchObject({ last: "261.05", change: "10.75" });

});

test("a socket reopened: the reread's price, answered before the stream's first row, is of after the lapse and stands beside its book", async () => {
  stops.push(watchQuote("equity:AAPL", true));
  await turn();
  rows(askOf("equity:AAPL").id, day0("AAPL"));
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  sent.length = 0;
  await reopen();
  const { id } = askOf("equity:AAPL");
  rows(`${id}.get`, { ...day0("AAPL"), last: "262.00" });
  rows(id, { ...day0("AAPL"), last: null, as_of: null, change: null, change_pct: null });
  expect(quoteOf("equity:AAPL")).toMatchObject({ last: "262" });
  expect(quoteOf("equity:AAPL")!.lapsed).toBeUndefined();
  expect(sent.filter((one) => one.type === "get")).toHaveLength(1);
});

test("a vendor's lapse keeps the last figures too, with its words, and no book", async () => {
  const book = mount(() => useStreamedQuote("equity:META", true));
  await turn();
  const { id } = askOf("equity:META");
  rows(id, { ...day0("META"), bid: "254.6", ask: "254.7" });
  live().frame({ type: "status", id, symbol: "META", provider: "alpaca", liveness: "disconnected", error: "the stream closed" });
  await turn();
  expect(quoteOf("equity:META")).toMatchObject({ last: "254.63", lapsed: "the stream closed" });
  expect(book.out).toBeUndefined();
});

test("a stream's why carries into its book: a seed answered after a lapse is still lapsed", async () => {
  const book = mount(() => useStreamedQuote("equity:META", true));
  await turn();
  const ask = sent.find((one) => one.type === "stream" && one.symbols?.[0] === "equity:META")!;
  const get = sent.find((one) => one.type === "get")!;
  live().frame({ type: "status", id: ask.id, symbol: "META", provider: "alpaca", liveness: "disconnected", error: "the stream closed" });
  live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([day("4.33", "regular", "META")]));
  await turn();
  expect(book.out).toMatchObject({ lapsed: "the stream closed" });
  rows(ask.id, day("5", "regular", "META"));
  await turn();
  expect(book.out!.lapsed).toBeUndefined();
});

/** `run` with the retry timers held. */
async function holding(run: () => Promise<void>) {
  const release = hold();
  try {
    await run();
  } finally {
    release();
  }
}
const MES = "future:MESH27";
const newest = () => sent.findLast((one) => one.type === "stream")!.id;
const lapse = (id: string) => live().frame({ type: "status", id, symbol: "MESH27", provider: "robinhood-agentic", liveness: "disconnected", error: "Robinhood's window closed" });

test("a lapsed quote is asked again under a fresh id, its figures and its lapse standing through every retry until a row, and is live again", async () => {
  await holding(async () => {
    const day = mount(() => useDayQuote(MES));
    await turn();
    const first = askOf(MES).id;
    rows(first, day0("MESH27"));
    lapse(first);
    await turn();
    const marked = { last: "254.63", lapsed: "Robinhood's window closed" };
    expect(day.out).toMatchObject(marked);
    const renders = day.renders;

    sent.length = 0;
    expect(held.map((one) => one.ms)).toEqual([1000]);
    held[0]!.fn();
    const second = newest();
    expect(sent.map((one) => [one.type, one.id])).toEqual([["unsubscribe", first], ["stream", second]]);
    // Its opening status is no row, a refusal while the feed comes back no news, and the old id is no longer heard.
    live().frame({ type: "status", id: second, symbol: "MESH27", provider: "robinhood-agentic", liveness: "live" });
    rows(first, { ...day0("MESH27"), change: "9" });
    lapse(second);
    held.at(-1)!.fn();
    live().frame({ type: "error", id: newest(), status: 501, error: { error: "not_served", reason: "Robinhood's window is starting" } });
    held.at(-1)!.fn();
    live().frame({ type: "status", id: newest(), symbol: "MESH27", provider: "failed", liveness: null, error: "no data" });
    expect(held.map((one) => one.ms)).toEqual([1000, 2000, 4000, 8000]);
    await turn();
    expect(day.out).toMatchObject(marked);
    expect(day.renders).toBe(renders);

    held.at(-1)!.fn();
    held.length = 0;
    rows(newest(), { ...day0("MESH27"), change: "5" });
    await turn();
    expect(day.out).toMatchObject({ change: "5" });
    expect(day.out!.lapsed).toBeUndefined();
    lapse(newest());
    expect(held.map((one) => one.ms)).toEqual([1000]);
    // A feed that only paused sends its next row on the same stream, which is then left alone.
    rows(newest(), day0("MESH27"));
    expect(held).toEqual([]);
    await turn();
  });
});

test("a quote refused with nothing shown is asked again in half a minute, its seed with it; its last reader gone, never", async () => {
  await holding(async () => {
    const stop = watchQuote(MES, true);
    await turn();
    live().frame({ type: "error", id: newest(), status: 501, error: { error: "not_served", reason: "Robinhood's window is starting" } });
    expect(quoteOf(MES)).toMatchObject({ last: null, refused: "Robinhood's window is starting" });
    expect(held.map((one) => one.ms)).toEqual([30_000]);
    sent.length = 0;
    held.pop()!.fn();
    expect(sent.map((one) => one.type)).toEqual(["unsubscribe", "stream", "get"]);
    live().frame({ type: "error", id: newest(), status: 501, error: { error: "not_served", reason: "still starting" } });
    expect(held).toHaveLength(1);
    stop();
    await turn();
    expect(held).toEqual([]);
  });
});

test("a socket reopened while a lapsed quote waits asks it once", async () => {
  await holding(async () => {
    stops.push(watchQuote(MES));
    await turn();
    rows(newest(), day0("MESH27"));
    lapse(newest());
    live().onclose?.({ code: 1006 });
    // The lapse's retry and the socket's own.
    expect(held).toHaveLength(2);
    sent.length = 0;
    held.pop()!.fn();
    await turn();
    expect(sent.filter((one) => one.type === "stream").map((one) => one.symbols)).toEqual([[MES]]);
    expect(held).toEqual([]);
  });
});

/** The one stream asked for `item`. */
const askOf = (item: string) => sent.find((one) => one.type === "stream" && one.symbols?.[0] === item)!;

test("a rows frame wakes only its own symbol's readers: AAPL's once, MSFT's none", async () => {
  const aapl = mount(() => useQuotes(["equity:AAPL"]));
  const msft = mount(() => useQuotes(["equity:MSFT"]));
  const day = mount(() => useDayQuote("equity:MSFT"));
  const book = mount(() => useStreamedQuote("equity:MSFT", true));
  await turn();
  rows(askOf("equity:AAPL").id, day0("AAPL"));
  await turn();
  expect([aapl.wakes, aapl.renders]).toEqual([1, 2]);
  expect(aapl.out[0]!.change).toBe("4.33");
  expect([msft.wakes, day.wakes, book.wakes]).toEqual([0, 0, 0]);
  rows(askOf("equity:MSFT").id, day0("MSFT"));
  await turn();
  expect([msft.wakes, day.wakes, book.wakes]).toEqual([1, 1, 1]);
  expect(day.out).toBe(quoteOf("equity:MSFT"));
  expect(aapl.wakes).toBe(1);
});

test("two frames in one task wake their reader once, with the newer day", async () => {
  const aapl = mount(() => useQuotes(["equity:AAPL"]));
  await turn();
  const id = askOf("equity:AAPL").id;
  rows(id, day0("AAPL"));
  rows(id, { ...day0("AAPL"), change: "5" });
  expect(aapl.wakes).toBe(0);
  await turn();
  expect([aapl.wakes, aapl.renders]).toEqual([1, 2]);
  expect(aapl.out[0]!.change).toBe("5");
});

test("useQuotes([]) is never woken: ten frames of a watched symbol leave it at its one render", async () => {
  const none = mount(() => useQuotes([]));
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  const id = askOf("equity:AAPL").id;
  for (let i = 0; i < 10; i++) {
    rows(id, { ...day0("AAPL"), change: String(i) });
    await turn();
  }
  expect([none.wakes, none.renders]).toEqual([0, 1]);
  expect(none.out).toEqual([]);
});

test("useQuotes' array keeps its identity across another symbol's tick, and moves on its own", async () => {
  const aapl = mount(() => useQuotes(["equity:AAPL"]));
  stops.push(watchQuote("equity:MSFT"));
  await turn();
  rows(askOf("equity:AAPL").id, day0("AAPL"));
  await turn();
  const held = aapl.out;
  rows(askOf("equity:MSFT").id, day0("MSFT"));
  await turn();
  aapl.render();
  expect(aapl.out).toBe(held);
  rows(askOf("equity:AAPL").id, { ...day0("AAPL"), change: "6" });
  await turn();
  expect(aapl.out).not.toBe(held);
  expect(aapl.out[0]!.change).toBe("6");
});

test("a frame that moves only the book wakes the book's reader and leaves the day's identity: no row renders for it", async () => {
  const row = mount(() => useDayQuote("equity:AAPL"));
  const list = mount(() => useQuotes(["equity:AAPL"]));
  const book = mount(() => useStreamedQuote("equity:AAPL", true));
  await turn();
  const { id } = askOf("equity:AAPL");
  rows(id, { ...day0("AAPL"), bid: "254.6", ask: "254.7" });
  await turn();
  const [day, days] = [row.out, list.out];
  const renders = [row.renders, list.renders, book.renders];
  rows(id, { ...day0("AAPL"), bid: "254.61", ask: "254.7" });
  await turn();
  expect(book.out).toMatchObject({ bid: 254.61 });
  expect(row.out).toBe(day!);
  expect(list.out).toBe(days);
  expect([row.renders, list.renders, book.renders]).toEqual([renders[0]!, renders[1]!, renders[2]! + 1]);
});

test("the window's own socket closed: a book alone after it never shows the price from before as live", async () => {
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  rows(askOf("equity:AAPL").id, day0("AAPL"));
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
  rows(askOf("equity:AAPL").id, { ...day0("AAPL"), last: null, as_of: null, change: null, change_pct: null, bid: "261.0", ask: "261.1" });
  expect(quoteOf("equity:AAPL")).toMatchObject({ last: null });
});
