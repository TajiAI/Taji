import { expect, test } from "bun:test";
import { flaggedLists } from "@taji/kit/desk/flags";

test("a colour's list is listed while it holds a symbol, Red always", () => {
  const lists = (flags: Parameters<typeof flaggedLists>[0]) => flaggedLists(flags).map((one) => `${one.list} ${one.count}`);
  expect(lists({})).toEqual(["Red list 0"]);
  expect(lists({ SPY: "blue", NVDA: "blue", AAPL: "pink" })).toEqual(["Red list 0", "Blue list 2", "Pink list 1"]);
  expect(lists({ AAPL: "red", MSFT: "red" })).toEqual(["Red list 2"]);
});
