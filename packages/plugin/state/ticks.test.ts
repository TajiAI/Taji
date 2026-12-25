import { afterEach, beforeEach, expect, test } from "bun:test";
import { turn } from "@taji/kit/test/until";

import { chainsArrow, ROW_ARROWS } from "../test/data";
import { install, live, sent, sockets } from "./market.fake";
import { held, hold } from "./timers.fake";
const { heldRows, ticksOf, watchTicks } = await import("./ticks");

const stops: (() => void)[] = [];
let release: () => void;
beforeEach(() => {
  install();
  release = hold();
});
afterEach(async () => {
  for (const stop of stops.splice(0)) stop();
  await turn();
  sent.length = 0;
  release();
});

const book = (...prices: string[]) => ROW_ARROWS["get/depth"]({ rows: prices.map((price, level) => ({ symbol: "SPY", side: "bid", level, price, size: "1" })) });
const prints = (...prices: string[]) => ROW_ARROWS["get/trades"]({ rows: prices.map((price) => ({ symbol: "SPY", price, size: "1" })) });
const prices = (rows: Record<string, unknown>[]) => rows.map((row) => row.price);

test("a book is the newest frame whole; the tape is its newest print", () => {
  const rows = (...values: string[]) => values.map((price) => ({ price }));
  expect(heldRows("depth", rows("1", "2"), rows("0"))).toEqual(rows("1", "2"));
  expect(heldRows("trades", rows("1", "2", "3"), rows("0"))).toEqual(rows("3"));
});

const contract = (occ: string, bid: string) => ({ contract: occ, root: "SPY", expiry: "2026-11-20", strike: occ.slice(-3), right: "Call", bid });
const chain = (...rows: ReturnType<typeof contract>[]) => chainsArrow({ parts: [{ symbol: "equity:SPY", rows: { rows } }] });

test("a chains stream asks its expiry once, and holds each contract's newest row across frames", async () => {
  stops.push(watchTicks("chains", "equity:SPY", { expiry: "2026-11-20" }), watchTicks("chains", "equity:SPY", { expiry: "2026-11-20" }));
  await turn();
  const asks = sent.filter((one) => one.type === "stream");
  expect(asks.map((one) => [one.product, one.symbols, one.expiry])).toEqual([["chains", ["equity:SPY"], "2026-11-20"]]);
  const id = asks[0]!.id;
  live().frame({ type: "rows", id, history: false }, chain(contract("SPY261120C600", "1.10")));
  live().frame({ type: "rows", id, history: false }, chain(contract("SPY261120C601", "0.8")));
  live().frame({ type: "rows", id, history: false }, chain(contract("SPY261120C600", "1.25")));
  const held = ticksOf("chains", "equity:SPY", { expiry: "2026-11-20" }).rows;
  expect(held.map((row) => [row.contract, row.bid])).toEqual([["SPY261120C600", "1.25"], ["SPY261120C601", "0.8"]]);
  expect(ticksOf("chains", "equity:SPY", { expiry: "2026-11-27" }).rows).toEqual([]);
});

test("a chains stream sends its strikes, and a different pair is its own stream", async () => {
  stops.push(watchTicks("chains", "equity:SPY", { expiry: "2026-11-20", strike_min: "7400", strike_max: "7420" }), watchTicks("chains", "equity:SPY", { expiry: "2026-11-20" }));
  await turn();
  expect(sent.filter((one) => one.type === "stream").map((one) => [one.expiry, one.strike_min, one.strike_max])).toEqual([["2026-11-20", "7400", "7420"], ["2026-11-20", undefined, undefined]]);
});

test("a lapsed chain holds no rows and names its lapse", async () => {
  stops.push(watchTicks("chains", "equity:SPY", { expiry: "2026-11-20" }));
  await turn();
  const id = sent.find((one) => one.type === "stream")!.id;
  live().frame({ type: "rows", id, history: false }, chain(contract("SPY261120C600", "1.10")));
  live().frame({ type: "status", id, symbol: "SPY", provider: "tradestation", liveness: "disconnected", error: "upstream closed" });
  expect(ticksOf("chains", "equity:SPY", { expiry: "2026-11-20" })).toEqual({ rows: [], lapsed: "upstream closed", delay: null, scope: null });
});

test("one stream per product and item however many read it, unsubscribed when the last stops", async () => {
  stops.push(watchTicks("depth", "equity:SPY"), watchTicks("depth", "equity:SPY"), watchTicks("trades", "equity:SPY"));
  await turn();
  const asks = sent.filter((one) => one.type === "stream");
  expect(asks.map((one) => [one.product, one.symbols])).toEqual([["depth", ["equity:SPY"]], ["trades", ["equity:SPY"]]]);
  stops.splice(0, 1)[0]!();
  await turn();
  expect(sent.some((one) => one.type === "unsubscribe")).toBe(false);
  stops.splice(0, 1)[0]!();
  await turn();
  expect(sent.filter((one) => one.type === "unsubscribe")).toEqual([{ type: "unsubscribe", id: asks[0]!.id }]);
});

test("a different ticks is a different held stream: the ask carries it, each unsubscribes on its own, and the frames stay apart", async () => {
  const one = watchTicks("depth", "equity:SPY", { ticks: 1 });
  stops.push(watchTicks("depth", "equity:SPY", { ticks: 5 }), watchTicks("depth", "equity:SPY", { ticks: 5 }));
  await turn();
  const asks = sent.filter((ask) => ask.type === "stream");
  expect(asks.map((ask) => [ask.product, ask.ticks])).toEqual([["depth", 1], ["depth", 5]]);
  live().frame({ type: "rows", id: asks[0]!.id, history: false }, book("1"));
  live().frame({ type: "rows", id: asks[1]!.id, history: false }, book("5"));
  expect([prices(ticksOf("depth", "equity:SPY", { ticks: 1 }).rows), prices(ticksOf("depth", "equity:SPY", { ticks: 5 }).rows)]).toEqual([["1"], ["5"]]);
  one();
  await turn();
  expect(sent.filter((ask) => ask.type === "unsubscribe")).toEqual([{ type: "unsubscribe", id: asks[0]!.id }]);
});

test("frames: the newest book replaces the last, a print is the tape's newest, another stream's frame is not this one's", async () => {
  stops.push(watchTicks("depth", "equity:SPY"), watchTicks("trades", "equity:SPY"));
  await turn();
  const [depth, trades] = sent.filter((one) => one.type === "stream").map((one) => one.id);
  live().frame({ type: "rows", id: depth, history: false }, book("1", "2"));
  live().frame({ type: "rows", id: depth, history: false }, book("3"));
  live().frame({ type: "rows", id: trades, history: false }, prints("5", "6"));
  expect([prices(ticksOf("depth", "equity:SPY").rows), prices(ticksOf("trades", "equity:SPY").rows)]).toEqual([["3"], ["6"]]);
  live().frame({ type: "rows", id: "other", history: false }, book("9"));
  expect(prices(ticksOf("depth", "equity:SPY").rows)).toEqual(["3"]);
});

test("a lapsed feed's book is gone and its lapse named, the tape keeps its print; the stream is asked again under a fresh id after a second, and its fresh book shows", async () => {
  stops.push(watchTicks("depth", "equity:SPY"), watchTicks("trades", "equity:SPY"));
  await turn();
  const [depth, trades] = sent.filter((one) => one.type === "stream").map((one) => one.id);
  live().frame({ type: "rows", id: depth, history: false }, book("3"));
  live().frame({ type: "rows", id: trades, history: false }, prints("6"));
  live().frame({ type: "status", id: depth, symbol: "SPY", provider: "alpaca", liveness: "disconnected", error: "upstream closed" });
  live().frame({ type: "status", id: trades, symbol: "SPY", provider: "alpaca", liveness: "disconnected", error: "upstream closed" });
  expect(ticksOf("depth", "equity:SPY")).toEqual({ rows: [], lapsed: "upstream closed", delay: null, scope: null });
  expect(prices(ticksOf("trades", "equity:SPY").rows)).toEqual(["6"]);
  expect(held.map((one) => one.ms)).toEqual([1000, 1000]);
  sent.length = 0;
  held[0]!.fn();
  const [gone, again] = [sent.find((one) => one.type === "unsubscribe"), sent.find((one) => one.type === "stream")];
  expect([gone?.id, again?.product, again?.symbols]).toEqual([depth, "depth", ["equity:SPY"]]);
  expect(again!.id).not.toBe(depth);
  // The lapse stays shown until the fresh stream frames; the old id's frames are no longer heard.
  live().frame({ type: "rows", id: depth, history: false }, book("9"));
  expect(ticksOf("depth", "equity:SPY")).toEqual({ rows: [], lapsed: "upstream closed", delay: null, scope: null });
  live().frame({ type: "rows", id: again!.id, history: false }, book("4"));
  expect(ticksOf("depth", "equity:SPY")).toEqual({ rows: expect.anything(), lapsed: null, delay: null, scope: null });
  expect(prices(ticksOf("depth", "equity:SPY").rows)).toEqual(["4"]);
});

test("a stream that keeps lapsing keeps one notice through its retries, which back off 1, 2 and 4 s; a frame resets them", async () => {
  stops.push(watchTicks("depth", "equity:SPY"));
  await turn();
  let id = sent.find((one) => one.type === "stream")!.id;
  const lapse = () => live().frame({ type: "status", id, symbol: "SPY", provider: "robinhood-agentic", liveness: "disconnected", error: "refused" });
  lapse();
  const notice = ticksOf("depth", "equity:SPY");
  expect(notice).toEqual({ rows: [], lapsed: "refused", delay: null, scope: null });
  for (const _ of [1, 2]) {
    sent.length = 0;
    held.at(-1)!.fn();
    id = sent.find((one) => one.type === "stream")!.id;
    // The fresh stream opens, then lapses again: the notice is never cleared or shown afresh.
    live().frame({ type: "status", id, symbol: "SPY", provider: "robinhood-agentic", liveness: "live" });
    expect(ticksOf("depth", "equity:SPY")).toBe(notice);
    lapse();
    expect(ticksOf("depth", "equity:SPY")).toBe(notice);
  }
  expect(held.map((one) => one.ms)).toEqual([1000, 2000, 4000]);
  sent.length = 0;
  held.at(-1)!.fn();
  id = sent.find((one) => one.type === "stream")!.id;
  live().frame({ type: "rows", id, history: false }, book("4"));
  expect(ticksOf("depth", "equity:SPY").lapsed).toBeNull();
  lapse();
  expect(held.at(-1)!.ms).toBe(1000);
});

test("a lapsed book whose last reader stopped is never asked again", async () => {
  const stop = watchTicks("depth", "equity:SPY");
  await turn();
  const id = sent.find((one) => one.type === "stream")!.id;
  live().frame({ type: "status", id, symbol: "SPY", provider: "ibkr", liveness: "disconnected", error: "ibkr: feed refused" });
  expect(held.map((one) => one.ms)).toEqual([1000]);
  stop();
  await turn();
  expect(held).toEqual([]);
});

test("a refusal or a failed feed shows no rows and no lapse, and is asked again after half a minute; a stop cancels the retry", async () => {
  stops.push(watchTicks("depth", "equity:SPY"), watchTicks("trades", "equity:SPY"));
  await turn();
  const [depth, trades] = sent.filter((one) => one.type === "stream").map((one) => one.id);
  live().frame({ type: "rows", id: depth, history: false }, book("3"));
  live().frame({ type: "rows", id: trades, history: false }, prints("6"));
  live().frame({ type: "error", id: depth, status: 501, error: { error: "not_served", reason: "alpaca: no depth for equity" } });
  live().frame({ type: "status", id: trades, symbol: "SPY", provider: "failed", error: "feed failed" });
  expect(ticksOf("depth", "equity:SPY")).toMatchObject({ rows: [], lapsed: null, delay: null, scope: null });
  expect(ticksOf("trades", "equity:SPY")).toMatchObject({ rows: [], lapsed: null, delay: null, scope: null });
  expect(held.map((one) => one.ms)).toEqual([30_000, 30_000]);
  sent.length = 0;
  held[0]!.fn();
  expect(sent.filter((one) => one.type === "stream").map((one) => [one.product, one.id !== depth])).toEqual([["depth", true]]);
});

test("a closed socket shows no rows; the reopened socket asks the same stream again under its id", async () => {
  stops.push(watchTicks("depth", "equity:SPY"));
  await turn();
  const ask = sent.find((one) => one.type === "stream")!;
  live().frame({ type: "rows", id: ask.id, history: false }, book("3"));
  live().onclose?.({ code: 1006 });
  expect(ticksOf("depth", "equity:SPY")).toEqual({ rows: [], lapsed: null, delay: null, scope: null });
  // The socket reopens after its retry second, a fresh one that auths and hellos.
  sent.length = 0;
  const before = sockets.length;
  for (const one of held.splice(0)) one.fn();
  await turn();
  expect(sockets.length).toBe(before + 1);
  expect(sent.filter((one) => one.type === "stream")).toEqual([ask]);
});

test("a depth frame's scope is held with its book, none where the frame states none, and a lapse drops it", async () => {
  stops.push(watchTicks("depth", "equity:SPY"));
  await turn();
  const id = sent.find((one) => one.type === "stream")!.id;
  live().frame({ type: "rows", id, history: false }, book("3"));
  expect(ticksOf("depth", "equity:SPY").scope).toBeNull();
  live().frame({ type: "rows", id, history: false, scope: { levels: null, venues: ["XNAS"] } }, book("3"));
  expect(ticksOf("depth", "equity:SPY").scope).toEqual({ levels: null, venues: ["XNAS"] });
  live().frame({ type: "rows", id, history: false, scope: { levels: 10, venues: null } }, book("4"));
  expect(ticksOf("depth", "equity:SPY").scope).toEqual({ levels: 10, venues: null });
  live().frame({ type: "status", id, symbol: "SPY", provider: "alpaca", liveness: "disconnected", error: "upstream closed" });
  expect(ticksOf("depth", "equity:SPY").scope).toBeNull();
});

test("two providers of one item's book are two streams, each asked of its own; who serves is said live as well as late, and a lapse names none", async () => {
  stops.push(watchTicks("depth", "equity:SPY", { ticks: 1, provider: "one" }), watchTicks("depth", "equity:SPY", { ticks: 1, provider: "two" }));
  await turn();
  const asks = sent.filter((one) => one.type === "stream");
  expect(asks.map((one) => [one.ticks, one.provider])).toEqual([[1, "one"], [1, "two"]]);
  const of = (provider: string) => ticksOf("depth", "equity:SPY", { ticks: 1, provider });
  const status = (at: number, rest: object) => live().frame({ type: "status", id: asks[at]!.id, symbol: "SPY", ...rest });
  status(0, { provider: "one", liveness: "live" });
  status(1, { provider: "two", liveness: "delayed", delay_s: 900 });
  expect([of("one").provider, of("one").delay, of("two").provider, of("two").delay]).toEqual(["one", null, "two", { provider: "two", delay_s: 900 }]);
  live().frame({ type: "rows", id: asks[0]!.id, history: false }, book("3"));
  expect([of("one").provider, prices(of("one").rows), of("two").rows]).toEqual(["one", ["3"], []]);
  status(0, { provider: "one", liveness: "disconnected", error: "upstream closed" });
  expect([of("one").provider, of("one").lapsed]).toEqual([undefined, "upstream closed"]);
});

test("a stream says what refused it over no rows, one of a named provider as one on Auto, through each refused retry, until it is taken", async () => {
  const pinned = { provider: "one" };
  const of = () => ticksOf("depth", "equity:SPY", pinned);
  const id = () => sent.findLast((one) => one.type === "stream" && one.provider === "one")!.id;
  stops.push(watchTicks("depth", "equity:SPY", pinned), watchTicks("depth", "equity:SPY"));
  await turn();
  const auto = sent.find((one) => one.type === "stream" && one.provider === undefined)!.id;
  const error = { error: "not_served", reason: "one: serves no equity depth" };
  live().frame({ type: "rows", id: id(), history: false }, book("3"));
  live().frame({ type: "error", id: id(), status: 501, error });
  live().frame({ type: "error", id: auto, status: 501, error });
  const refused = of();
  expect([refused.rows, refused.provider, refused.refused?.status, refused.refused?.body]).toEqual([[], undefined, 501, error]);
  expect(ticksOf("depth", "equity:SPY").refused?.body).toEqual(error);
  held[0]!.fn();
  live().frame({ type: "error", id: id(), status: 501, error });
  expect(of()).toBe(refused);
  // A symbol refused after the stream opened is a status, which states a code and no HTTP status.
  live().frame({ type: "status", id: id(), symbol: "SPY", provider: "failed", error: "one is not linked", code: "not_linked" });
  expect([of().refused?.status, of().refused?.body]).toEqual([422, { error: "not_linked", reason: "one is not linked" }]);
  live().frame({ type: "status", id: id(), symbol: "SPY", provider: "one", liveness: "live" });
  expect([of().refused, of().provider]).toEqual([undefined, "one"]);
});
