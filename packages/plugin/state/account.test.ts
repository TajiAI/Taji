import { expect, test } from "bun:test";
import { bookAccount, bookPick, chooseBook, picked, routeBook, routedFor, stageBook, stageState, type AccountRow } from "./account";

const row = (id: string, brokerage: string, bound = true, live = false): AccountRow => ({
  id,
  brokerage,
  arm: live ? "live" : brokerage === "sim" ? "sim" : "paper",
  live,
  alias: id,
  tail: "",
  state: bound ? "bound" : "unbound",
  bound,
  settling: false,
  approved: true,
  approvals: live,
  kind: "",
  reason: null,
  classes: ["equity"],
  record: brokerage,
  linked_at: "",
  allocated_usd: "0",
  strategies: [],
});

const rows = [
  row("taji_sim", "sim"),
  row("alpaca_paper_999000008", "alpaca"),
  row("tradestation_sim_999000009", "tradestation"),
  row("robinhood-agentic_live_999000007", "robinhood-agentic", true, true),
];

test("the page's book: the chosen bound row, else the first bound venue row, else sim", () => {
  expect(bookAccount(rows, "tradestation_sim_999000009", "paper")?.id).toBe("tradestation_sim_999000009");
  expect(bookAccount(rows, null, "paper")?.id).toBe("alpaca_paper_999000008");
  expect(bookAccount(rows, "taji_sim", "paper")?.id).toBe("taji_sim");
  expect(bookAccount(rows, "gone", "paper")?.id).toBe("alpaca_paper_999000008");
  // A choice that is no longer bound falls back by the rule.
  const relinked = [row("taji_sim", "sim"), row("alpaca_paper_999000008", "alpaca", false)];
  expect(bookAccount(relinked, "alpaca_paper_999000008", "paper")?.id).toBe("taji_sim");
  expect(bookAccount([], "taji_sim", "paper")).toBe(null);
});

test("the stage filters first: a row of the other stage is never the book", () => {
  expect(bookAccount(rows, "robinhood-agentic_live_999000007", "paper")?.id).toBe("alpaca_paper_999000008");
  expect(bookAccount(rows, null, "live")?.id).toBe("robinhood-agentic_live_999000007");
  expect(bookAccount(rows, "alpaca_paper_999000008", "live")?.id).toBe("robinhood-agentic_live_999000007");
  expect(bookAccount([row("taji_sim", "sim")], null, "live")).toBe(null);
});

test("all answers the rule's row; orders route intelligently over two or more rows unless one is picked", () => {
  expect(bookAccount(rows, "all", "paper")?.id).toBe("alpaca_paper_999000008");
  expect(bookPick(rows, null, "paper")).toBe("all");
  expect(bookPick(rows, "taji_sim", "paper")).toBe("taji_sim");
  // One row: no All, whatever was asked.
  expect(bookPick(rows, "all", "live")).toBe("robinhood-agentic_live_999000007");
  expect(bookPick(rows, null, "live")).toBe("robinhood-agentic_live_999000007");
  expect(bookPick([row("taji_sim", "sim")], null, "live")).toBe(null);
});

test("given a class, the book is among the rows that trade it", () => {
  const futures = { ...row("tradestation_paper_0000120", "tradestation"), classes: ["future"] };
  const both = [futures, row("taji_sim", "sim")];
  expect(bookAccount(both, "tradestation_paper_0000120", "paper", "equity")?.id).toBe("taji_sim");
  expect(bookAccount(both, "tradestation_paper_0000120", "paper", "future")?.id).toBe("tradestation_paper_0000120");
});

test("a draft staged under all moves the book to its row and leaves routing intelligent; a single pick follows it", () => {
  chooseBook("all", "paper");
  stageBook("tradestation_sim_999000009", "paper");
  const now = picked("paper");
  expect(bookPick(rows, now.pick, "paper")).toBe("all");
  expect(bookAccount(rows, now.book, "paper")?.id).toBe("tradestation_sim_999000009");
  expect(picked("live").book).toBe(null);
  chooseBook("taji_sim", "paper");
  stageBook("alpaca_paper_999000008", "paper");
  expect(picked("paper")).toEqual({ book: "alpaca_paper_999000008", pick: "alpaca_paper_999000008" });
  chooseBook(null, "paper");
});

test("a pick drops the drafted row: back on all, the book is the rule's again", () => {
  chooseBook("all", "paper");
  stageBook("tradestation_sim_999000009", "paper");
  chooseBook("taji_sim", "paper");
  chooseBook("all", "paper");
  expect(bookAccount(rows, picked("paper").book, "paper")?.id).toBe("alpaca_paper_999000008");
  chooseBook(null, "paper");
});

test("the stage's rows read as one: bound while any is, else connecting, locked, failed", () => {
  const as = (id: string, brokerage: string, state: AccountRow["state"], live = false): AccountRow => ({ ...row(id, brokerage, state === "bound", live), state });
  const waiting = [as("taji_sim", "sim", "connecting"), as("alpaca_paper_999000008", "alpaca", "locked"), as("alpaca_live_999000009", "alpaca", "failed", true)];
  expect(stageState(waiting, "paper")).toBe("connecting");
  expect(stageState(waiting, "paper", "alpaca")).toBe("locked");
  expect(stageState(waiting, "live")).toBe("failed");
  expect(stageState([...waiting, as("ibkr_live_999000007", "ibkr", "bound", true)], "live")).toBe("bound");
  expect(stageState(waiting, "live", "ibkr")).toBe(null);
  expect(stageState(waiting, null)).toBe(null);
});

test("the router's answer holds for the draft it weighed in its stage, and a pick drops it", () => {
  chooseBook("all", "paper");
  expect(routedFor("AAPL|Buy|limit|day|0", "paper")).toBeNull();
  routeBook("AAPL|Buy|limit|day|0", "alpaca_paper_999000008", "paper");
  expect(routedFor("AAPL|Buy|limit|day|0", "paper")).toBe("alpaca_paper_999000008");
  expect(routedFor("AAPL|Sell|limit|day|0", "paper")).toBeNull();
  expect(routedFor("AAPL|Buy|limit|day|0", "live")).toBeNull();
  chooseBook("tradestation_sim_999000009", "paper");
  expect(routedFor("AAPL|Buy|limit|day|0", "paper")).toBeNull();
  chooseBook(null, "paper");
});
