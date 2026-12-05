import { afterEach, beforeEach, expect, jest, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";

import { install, live, sent } from "./market.fake";
import { reopen } from "./reopen.fake";
const { markNote, marksNote, positionsOf, usePositions, watchPositions } = await import("./positions");
const { subscribeBars } = await import("./bars");
const tick = () => new Promise((wake) => setTimeout(wake, 0));

const stops: (() => void)[] = [];
beforeEach(install);
afterEach(async () => {
  jest.useRealTimers();
  for (const stop of stops.splice(0)) stop();
  await tick();
  sent.length = 0;
});

const ACCT = "alpaca_paper_0000107";
const aapl = (unrealized: string, pct: string) => ({
  id: `${ACCT}/AAPL`,
  body: { account: ACCT, symbol: "AAPL", item: "equity:AAPL", net: "100", basis: "182.10", mark: "185.22", unrealized, day_pnl: unrealized, pct, ticks: "312", pnl_per_point: "100", tick: "0.01", as_of: "2026-09-30T14:35:00Z", liveness: "live" as const, unconfirmed: false, desk_id: null, option: null, owner: null, stopped: "0", stops: [], venue_held: false },
});
const totals = (unrealized: string) => ({ id: `${ACCT}/*`, body: { unrealized, day: { realized: "0", unrealized, pnl: unrealized } } });
const rows = (id: string, ...rows: object[]) => live().frame({ type: "rows", id, view: "positions", rows });

/** Watches `ACCT` and answers the stream's first frame with `first`; the stream's id. */
async function watched(...first: object[]): Promise<string> {
  stops.push(watchPositions(ACCT));
  await tick();
  const ask = sent.find((one) => one.product === "positions")!;
  expect(ask).toEqual({ type: "stream", id: ask.id, product: "positions", accounts: [ACCT] });
  rows(ask.id, ...first);
  return ask.id;
}

test("nothing is shown until the kernel's first frame; then its rows and totals as served", async () => {
  stops.push(watchPositions(ACCT));
  expect(positionsOf(ACCT)).toBeUndefined();
  stops.pop()!();
  await tick();
  sent.length = 0;
  const id = await watched(aapl("312.00", "1.71"), totals("312.00"));
  const shown = positionsOf(ACCT)!;
  expect(shown.rows).toEqual([aapl("312.00", "1.71").body]);
  expect(shown.totals).toEqual(totals("312.00").body);
  // A mark's frame carries the row and totals it touched; each replaces its own.
  rows(id, aapl("0.1000000001", "0.01"), totals("0.1000000001"));
  expect(positionsOf(ACCT)!.rows[0]!.unrealized).toBe("0.1000000001");
  expect(positionsOf(ACCT)!.totals!.unrealized).toBe("0.1000000001");
});

test("a row sent with a null body is gone; the others stay", async () => {
  const msft = { id: `${ACCT}/MSFT`, body: { ...aapl("1", "1").body, symbol: "MSFT", mark: null, unrealized: null, pct: null, ticks: null } };
  const id = await watched(aapl("312.00", "1.71"), msft, totals("312.00"));
  expect(positionsOf(ACCT)!.rows.map((row) => row.symbol)).toEqual(["AAPL", "MSFT"]);
  expect(positionsOf(ACCT)!.rows[1]!.mark).toBeNull();
  rows(id, { id: `${ACCT}/AAPL`, body: null }, totals("0"));
  expect(positionsOf(ACCT)!.rows.map((row) => row.symbol)).toEqual(["MSFT"]);
});

test("two readers share one stream, unsubscribed when the last stops", async () => {
  await watched(totals("0"));
  stops.push(watchPositions(ACCT));
  expect(sent.filter((one) => one.type === "stream")).toHaveLength(1);
  const [first, second] = stops.splice(0);
  first!();
  await tick();
  expect(sent.some((one) => one.type === "unsubscribe")).toBe(false);
  second!();
  await tick();
  expect(sent.filter((one) => one.type === "unsubscribe")).toHaveLength(1);
  expect(positionsOf(ACCT)).toBeUndefined();
});

test("a reopened socket streams again and its first frame replaces every row", async () => {
  await watched(aapl("312.00", "1.71"), totals("312.00"));
  sent.length = 0;
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
  const again = sent.find((one) => one.type === "stream")!;
  expect(again.accounts).toEqual([ACCT]);
  // Closed while the socket was down: the new stream's first frame no longer holds it.
  rows(again.id, totals("0"));
  expect(positionsOf(ACCT)!.rows).toEqual([]);
  expect(positionsOf(ACCT)!.totals!.unrealized).toBe("0");
});

test("a closed socket marks every shown row's mark stale, keeping its figures; the reopened stream's first frame replaces them", async () => {
  const id = await watched(aapl("312.00", "1.71"), totals("312.00"));
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  const shown = positionsOf(ACCT)!;
  expect(shown.rows.map((row) => [row.unrealized, row.liveness])).toEqual([["312.00", "stale"]]);
  expect(shown.totals).toEqual(totals("312.00").body);
  expect(marksNote(shown.rows)!.liveness).toBe("stale");
  await reopen();
  const again = sent.filter((one) => one.type === "stream").at(-1)!;
  expect(again.id).toBe(id);
  rows(id, aapl("313.00", "1.72"), totals("313.00"));
  expect(positionsOf(ACCT)!.rows.map((row) => row.liveness)).toEqual(["live"]);
});

test("the hook reads each account in the order asked, undefined for one not yet heard", async () => {
  await watched(aapl("312.00", "1.71"), totals("312.00"));
  function Shown() {
    const [one, other] = usePositions([ACCT, "taji_sim"]);
    return <>{`${one?.rows.map((row) => `${row.symbol} ${row.pct}`).join()} ${one?.totals?.unrealized} ${other === undefined}`}</>;
  }
  expect(renderToStaticMarkup(<Shown />)).toBe("AAPL 1.71 312.00 true");
});

test("a refused stream drops the rows it had shown, and asks again on the next open", async () => {
  const id = await watched(aapl("312.00", "1.71"), totals("312.00"));
  live().frame({ type: "error", id, status: 404, error: `no account ${ACCT}` });
  expect(positionsOf(ACCT)).toBeUndefined();
  sent.length = 0;
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
  expect(sent.filter((one) => one.type === "stream" && one.product === "positions").map((one) => one.accounts)).toEqual([[ACCT]]);
});

test("one reopen of the shared socket streams both the bars and the positions again", async () => {
  stops.push(subscribeBars("AAPL", "5m", undefined, undefined, undefined, () => {}));
  await watched(totals("0"));
  sent.length = 0;
  jest.useFakeTimers();
  live().onclose?.({ code: 1006 });
  await reopen();
  const streamed = sent.filter((one) => one.type === "stream").map((one) => `${one.product} ${one.symbols ?? one.accounts}`);
  expect(streamed.sort()).toEqual(["bars AAPL", `positions ${ACCT}`]);
});

test("a row's mark liveness is kept as served; a delayed or stale mark is noted, a live one is not", async () => {
  const stale = { id: `${ACCT}/MSFT`, body: { ...aapl("-4.00", "-0.10").body, symbol: "MSFT", liveness: "stale" as const, as_of: "2026-09-30T13:00:00Z" } };
  await watched(aapl("312.00", "1.71"), stale, totals("308.00"));
  const [live_, msft] = positionsOf(ACCT)!.rows;
  expect([live_!.liveness, msft!.liveness]).toEqual(["live", "stale"]);
  expect(markNote(live_!)).toBeNull();
  // A null liveness is a mark of unknown age, not a live one: `book()` sends null for spot and venue marks, and the
  // window notes none rather than mark most rows.
  expect(markNote({ liveness: null })).toBeNull();
  expect(markNote({ liveness: "delayed" })).toEqual({ liveness: "delayed", chip: "delay", letter: "D", words: "Delayed mark: this P&L is not real-time" });
  expect(markNote(msft!)).toEqual({ liveness: "stale", chip: "problem", letter: "!", words: "Stale mark: no live price, this P&L is off the last one held" });
  // A sum over rows is as live as its least live row: stale over delayed over live.
  expect(marksNote([live_!])).toBeNull();
  expect(marksNote([live_!, { liveness: "delayed" }])!.liveness).toBe("delayed");
  expect(marksNote([{ liveness: "delayed" }, msft!, live_!])!.liveness).toBe("stale");
});
