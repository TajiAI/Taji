import { afterEach, beforeEach, expect, jest, test } from "bun:test";
import { turn } from "@taji/kit/test/until";

import { dayQuotesArrow, type DayJson } from "../test/data";
import { mockModule } from "@taji/kit/test/mockModule";
import { install, live, sent } from "./market.fake";
import { reopen } from "./reopen.fake";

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

const day = (change: string | null, session: string, symbol = "equity:AAPL"): DayJson => ({
  symbol,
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
