import { expect, test } from "bun:test";
import book from "../../../engine/crates/taji/tests/fixtures/wire/trading-book.json";
import type { BookNode } from "@taji/plugin";
import { nameParts, stateWords } from "@taji/kit/book/AccountFace";
import { avgOf, holdings, kindWords, placedHoldings, placedWords, stopsWords, stopWords, tradesPath, whenWords } from "./model";

const LIVE = book as unknown as BookNode;
const desks = [{ id: "01994f5c-8f00-7000-8000-00000000cafe", name: "Momentum", active: true, notes: 0 }];

test("an account's kind in words: its stage, its kind and what it trades, past three classes multi-asset; the sim Taji's", () => {
  const [ibkr, robinhood, schwab, tradovate] = LIVE.accounts;
  expect(kindWords(schwab!)).toBe("Live · margin · equities, options");
  expect(kindWords(ibkr!)).toBe("Live · margin · multi-asset");
  expect(kindWords(tradovate!)).toBe("Live · futures");
  expect(kindWords(robinhood!)).toBe("Live · cash · equities, options, crypto");
  expect(kindWords({ live: false, kind: "", classes: ["equity"], brokerage: "sim" })).toBe("Paper · Taji's simulator");
});

test("a state is Linked, never Bound, and a delayed account says so", () => {
  expect(stateWords({ state: "bound", liveness: "live" }).word).toBe("Linked");
  expect(stateWords({ state: "bound", liveness: "delayed" }).word).toBe("Linked · delayed");
  expect(stateWords({ state: "locked", liveness: null }).word).toBe("Locked");
});

test("who placed it, in the user's words: a seat by its desk's name", () => {
  expect(placedWords("seat:01994f5c-8f00-7000-8000-00000000cafe/breakout", desks)).toBe("Momentum · breakout");
  expect(placedWords("seat:gone/orb", desks)).toBe("orb");
  expect(placedWords("human", desks)).toBe("You");
  expect(placedWords("agent:claude", desks)).toBe("Your agent");
  expect(placedWords("manual", desks)).toBe("You and your agent");
  expect(placedWords("venue", desks)).toBe("Outside Taji");
  expect(placedWords(null, desks)).toBe("Outside Taji");
});

test("a stop's cover and the stops a leg holds", () => {
  expect(stopWords("400", "600")).toBe("400 of 600");
  expect(stopWords("0", "200")).toBe("None");
  expect(stopWords("100", "-100")).toBe("100 of 100");
  expect(stopsWords([{ price: "209.5", qty: "400", held: "venue", order_id: "o" }])).toBe("STP 209.50, held at venue");
  expect(stopsWords([])).toBe("None");
});

test("the names: an alias carrying its tail adds none; an equity's average at two places, a future's as the wire has it", () => {
  expect(nameParts({ alias: "Schwab live ····999000011", brokerage: "schwab", tail: "999000011" })).toEqual({ name: "Schwab live ····999000011", tail: null });
  expect(nameParts({ alias: "Trading", brokerage: "schwab", tail: "999000011" })).toEqual({ name: "Trading", tail: "····999000011" });
  expect(avgOf("228.825", "equity:AAPL", "AAPL")).toBe("228.83");
  expect(avgOf("20812.25", "future:MNQZ26", "MNQZ26")).toBe("20,812.25");
  expect(avgOf(null, "equity:AAPL", "AAPL")).toBe("—");
});

test("today from the book's own day on, an earlier day by its date (ET)", () => {
  expect(whenWords(LIVE.since_utc + 9 * 3600 + 31 * 60, LIVE.since_utc)).toBe("09:31");
  expect(whenWords(LIVE.since_utc - 86_400 + 13 * 3600 + 2 * 60, LIVE.since_utc)).toBe("Nov 4 13:02");
});

test("the history's read starts the period's first day; all time names no from", () => {
  expect(tradesPath("live", "7", 1_000_000)).toBe(`trading/book/trades?stage=live&from=${1_000_000 - 6 * 86_400}`);
  expect(tradesPath("paper", "today", 1_000_000)).toBe("trading/book/trades?stage=paper&from=1000000");
  expect(tradesPath("paper", "all", 1_000_000)).toBe("trading/book/trades?stage=paper");
  expect(tradesPath("live", "all", 1_000_000, "schwab_live_999000011")).toBe("trading/book/trades?stage=live&account=schwab_live_999000011");
});

test("every leg once, in the accounts' order; a placer's legs are the book's own", () => {
  const legs = holdings(LIVE);
  expect(legs.length).toBe(LIVE.positions.reduce((n, p) => n + p.legs.length, 0));
  expect(legs.map((leg) => leg.account)).toEqual([...legs.map((leg) => leg.account)].sort());
  const manual = LIVE.placed.find((group) => group.by === "manual")!;
  expect(placedHoldings(LIVE, manual).map((leg) => `${leg.symbol}@${leg.account}`)).toEqual(manual.legs.map((leg) => `${leg.symbol}@${leg.account}`));
});
