import { afterEach, beforeEach, expect, jest, mock, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { turn } from "@taji/kit/test/until";

import { dayQuotesArrow, type DayJson } from "../test/data";
import { install, live, sent, sockets } from "./market.fake";
import { reopen } from "./reopen.fake";
const { useQuote } = await import("./data");
const { watchQuote } = await import("./quotes");
const { socketGet } = await import("./get");

const stops: (() => void)[] = [];
beforeEach(install);
afterEach(async () => {
  jest.useRealTimers();
  for (const stop of stops.splice(0)) stop();
  await turn();
  sent.length = 0;
});

const book = (bid: string, ask: string, extra: Partial<DayJson> = {}): DayJson => ({
  symbol: "AAPL",
  last: "185.22",
  as_of: 1_790_000_000,
  prev_close: null,
  change: null,
  change_pct: null,
  session: "regular",
  session_change: null,
  session_change_pct: null,
  next: null,
  bid,
  ask,
  bid_size: "300",
  ask_size: "200",
  ...extra,
});
const rows = (id: string, day: DayJson) => live().frame({ type: "rows", id, history: false }, dayQuotesArrow([day]));
/** What `useQuote` hands a surface right now. */
const seen = () => {
  let quote: ReturnType<typeof useQuote> | undefined;
  const Probe = () => ((quote = useQuote("equity:AAPL", true)), null);
  renderToStaticMarkup(<Probe />);
  return quote!;
};

test("useQuote is the stream's book: a socket get seeds it before any row, each row replaces it, no HTTP read", async () => {
  stops.push(watchQuote("equity:AAPL", true));
  await turn();
  const stream = sent.find((one) => one.type === "stream")!;
  const get = sent.find((one) => one.type === "get")!;
  expect(get).toEqual({ type: "get", id: get.id, product: "quotes", query: "symbols=equity%3AAAPL" });
  expect(seen().bid).toBeNull();
  live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([book("185.21", "185.23")]));
  expect([seen().bid, seen().ask, seen().bidSize]).toEqual([185.21, 185.23, 300]);
  rows(stream.id, book("185.30", "185.32"));
  expect([seen().bid, seen().ask]).toEqual([185.3, 185.32]);
  // A seed answered after a streamed row is older.
  live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([book("1", "2")]));
  expect(seen().bid).toBe(185.3);
});

test("a quote is delayed where its row says so or the stream's status does, and no longer once it says live", async () => {
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  const stream = sent.find((one) => one.type === "stream")!;
  rows(stream.id, book("185.21", "185.23"));
  expect(seen().delayed).toBeUndefined();
  live().frame({ type: "status", id: stream.id, symbol: "AAPL", provider: "massive", liveness: "delayed", delay_s: 900 });
  expect([seen().delayed, seen().delay]).toEqual([true, { provider: "massive", delay_s: 900 }]);
  live().frame({ type: "status", id: stream.id, symbol: "AAPL", provider: "massive", liveness: "live", delay_s: null });
  expect([seen().delayed, seen().delay]).toEqual([undefined, undefined]);
  rows(stream.id, book("185.21", "185.23", { delayed: true }));
  expect(seen().delayed).toBe(true);
  expect(seen().delay?.delay_s).toBeNull();
  // A row that says how late is how late, where no status does.
  rows(stream.id, book("185.21", "185.23", { delayed: true, delay_s: 600 }));
  expect(seen().delay).toEqual({ provider: "alpaca", delay_s: 600 });
});

const reopened = async () => {
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
};

test("a feed that is disconnected or failed shows no book, not the last one as live; its next row shows again", async () => {
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  const stream = sent.find((one) => one.type === "stream")!;
  rows(stream.id, book("185.21", "185.23"));
  live().frame({ type: "status", id: stream.id, symbol: "AAPL", provider: "alpaca", liveness: "disconnected", delay_s: null });
  expect([seen().bid, seen().ask]).toEqual([null, null]);
  rows(stream.id, book("185.30", "185.32"));
  expect(seen().bid).toBe(185.3);
  live().frame({ type: "status", id: stream.id, symbol: "AAPL", provider: "failed", liveness: "live", error: "pipeline died" });
  expect(seen().bid).toBeNull();
});

test("a closed socket leaves no book shown as live; its reopened stream frames again", async () => {
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  rows(sent.find((one) => one.type === "stream")!.id, book("185.21", "185.23"));
  expect(seen().bid).toBe(185.21);
  sent.length = 0;
  await reopened();
  expect(seen().bid).toBeNull();
  const again = sent.find((one) => one.type === "stream")!;
  rows(again.id, book("185.40", "185.42"));
  expect(seen().bid).toBe(185.4);
});

test("a refused stream keeps what only the seed stated, whichever frame comes first; a reopen seeds afresh, not the old get", async () => {
  for (const seedFirst of [true, false]) {
    stops.push(watchQuote("equity:AAPL", true));
    await turn();
    const stream = sent.find((one) => one.type === "stream")!;
    const get = sent.find((one) => one.type === "get")!;
    const answer = () => live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([book("185.21", "185.23")]));
    const refuse = () => live().frame({ type: "error", id: stream.id, status: 501, error: { error: "not_served" } });
    if (seedFirst) (answer(), refuse());
    else (refuse(), answer());
    expect(seen().bid).toBe(185.21);
    sent.length = 0;
    await reopened();
    const fresh = sent.filter((one) => one.type === "get");
    expect(fresh.length).toBe(1);
    expect(fresh[0]!.id).toBe(get.id);
    stops.pop()!();
    await turn();
    sent.length = 0;
  }
});

test("a reopen seeds a stream again that has readers and no book, and the answer shows", async () => {
  stops.push(watchQuote("equity:AAPL", true));
  await turn();
  const first = sent.find((one) => one.type === "get")!;
  live().frame({ type: "rows", id: first.id, cursor: null }, dayQuotesArrow([book("185.21", "185.23")]));
  expect(seen().bid).toBe(185.21);
  sent.length = 0;
  await reopened();
  expect(seen().bid).toBeNull();
  const get = sent.find((one) => one.type === "get")!;
  expect(get).toEqual({ type: "get", id: get.id, product: "quotes", query: "symbols=equity%3AAAPL" });
  live().frame({ type: "rows", id: get.id, cursor: null }, dayQuotesArrow([book("185.40", "185.42")]));
  expect(seen().bid).toBe(185.4);
  // A stream with a book is not seeded at the next reopen.
  sent.length = 0;
  await reopened();
  expect(sent.filter((one) => one.type === "get").length).toBe(1);
});

test("a socket get answers its asker once, a refusal with its status and body, and is asked again after a reconnect", async () => {
  const answers: unknown[] = [];
  stops.push(socketGet("bars", "symbols=equity:AAPL&timeframe=5m", (table, refusal) => answers.push([table.numRows, refusal])));
  await turn();
  const get = sent.find((one) => one.type === "get")!;
  expect(get).toEqual({ type: "get", id: get.id, product: "bars", query: "symbols=equity:AAPL&timeframe=5m" });
  sent.length = 0;
  await reopened();
  expect(sent.find((one) => one.type === "get")).toEqual(get);
  live().frame({ type: "error", id: get.id, status: 501, error: { error: "not_served" } });
  expect(answers).toEqual([[0, { status: 501, body: { error: "not_served" } }]]);
  live().frame({ type: "rows", id: get.id, cursor: null });
  expect(answers.length).toBe(1);
});

test("a json frame resolves the ask with its body, an empty table beside it", async () => {
  const answers: unknown[] = [];
  stops.push(socketGet("statistics", "symbols=equity:AAPL", (table, refusal, json) => answers.push([table.numRows, refusal, json])));
  await turn();
  const get = sent.find((one) => one.type === "get" && one.product === "statistics")!;
  live().frame({ type: "json", id: get.id, body: { rows: [{ kind: "high" }] } });
  expect(answers).toEqual([[0, null, { body: { rows: [{ kind: "high" }] } }]]);
});

// Last: a close for the refused token is never reopened, for the page's whole life. It closes copies of `get` and
// `market` of its own, put back after, so the files run after this one keep the page's live socket.
test("a socket closed for good (its token refused) refuses its pending gets 401, and every get after, even from a module that joined late", async () => {
  const path = Bun.resolveSync("./market", import.meta.dir);
  const real = { ...(await import("./market")) };
  const own = await import("./market.ts?closing" as string);
  mock.module(path, () => own);
  try {
    const { socketGet } = (await import("./get.ts?closing" as string)) as typeof import("./get");
    const answers: unknown[] = [];
    socketGet("chains", "symbols=equity:AAPL", (_table, refusal) => answers.push(refusal?.status));
    await turn();
    const closing = live();
    closing.onclose?.({ code: 4401 });
    sockets.splice(sockets.indexOf(closing), 1);
    expect(answers).toEqual([401]);
    socketGet("bars", "symbols=equity:AAPL", (_table, refusal) => answers.push(refusal?.status));
    // A second copy of the module, as one that joins after the close.
    const late = (await import("./get.ts?late" as string)) as typeof import("./get");
    late.socketGet("bars", "symbols=equity:MSFT", (_table, refusal) => answers.push(refusal?.status));
    await turn();
    expect(answers).toEqual([401, 401, 401]);
  } finally {
    mock.module(path, () => real);
  }
});

test("a book is dated by the row's book_ts in seconds, and undated where the row states none", async () => {
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  const stream = sent.find((one) => one.type === "stream")!;
  rows(stream.id, book("185.21", "185.23"));
  expect(seen().bookAt).toBeUndefined();
  rows(stream.id, book("185.21", "185.23", { book_ts: 1_790_000_042 }));
  expect(seen().bookAt).toBe(1_790_000_042);
});

test("a quote is stale where the stream's status says so, with its book kept, and no longer once it says live", async () => {
  stops.push(watchQuote("equity:AAPL"));
  await turn();
  const stream = sent.find((one) => one.type === "stream")!;
  rows(stream.id, book("185.21", "185.23"));
  expect(seen().stale).toBeUndefined();
  live().frame({ type: "status", id: stream.id, symbol: "AAPL", provider: "alpaca", liveness: "stale", delay_s: null });
  expect([seen().stale, seen().bid]).toEqual([true, 185.21]);
  live().frame({ type: "status", id: stream.id, symbol: "AAPL", provider: "alpaca", liveness: "live", delay_s: null });
  expect(seen().stale).toBeUndefined();
});
