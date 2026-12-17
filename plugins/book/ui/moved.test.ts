import { expect, test } from "bun:test";
import { flattenMoved, type Flattening } from "./SymbolScope";
import { movedWords } from "./Trading";

test("a confirm closed by a move names what moved: the stage, or its account leaving the stage", () => {
  expect(movedWords("Close position", "live")).toBe("Not sent: the stage changed to Live while Close position was open");
  expect(movedWords("Cancel order", null)).toBe("Not sent: the stage is loading while Cancel order was open");
  expect(movedWords("Reverse position", "paper", "alpaca_paper_0000107")).toBe("Not sent: alpaca_paper_0000107 is no longer linked while Reverse position was open");
  expect(movedWords("Close position", "paper", null, "AAPL")).toBe("Not sent: the AAPL position changed while Close position was open");
});

test("Flatten's confirm is frozen as it opens: a leg that changes under it closes it unsent with Not sent: …", () => {
  const asked: Flattening = {
    stage: "live",
    item: "equity:AMD",
    symbol: "AMD",
    legs: [
      { account: "ibkr_live_999000010", symbol: "AMD", net: "200", basis: "101.00" },
      { account: "schwab_live_999000011", symbol: "AMD", net: "400", basis: "98.00" },
    ],
  };
  const now = (legs: [string, string][], stage: "live" | "paper" | null = "live", item = "equity:AMD") => ({ stage, item, legs: legs.map(([account, net]) => ({ account, net })) });
  const held: [string, string][] = [
    ["ibkr_live_999000010", "200"],
    ["schwab_live_999000011", "400"],
  ];
  // Nothing open, or nothing moved: it stays open.
  expect(flattenMoved(null, now([]))).toBeNull();
  expect(flattenMoved(asked, now(held))).toBeNull();
  const words = "Not sent: the AMD position changed while Flatten was open";
  // A leg's size, a leg gone, a leg come: what it would close is no longer what it showed.
  expect(flattenMoved(asked, now([["ibkr_live_999000010", "200"], ["schwab_live_999000011", "300"]]))).toBe(words);
  expect(flattenMoved(asked, now([["schwab_live_999000011", "400"]]))).toBe(words);
  expect(flattenMoved(asked, now([...held, ["tradovate_live_77", "100"]]))).toBe(words);
  // The stage or the charted symbol moved under it.
  expect(flattenMoved(asked, now(held, "paper"))).toBe(words);
  expect(flattenMoved(asked, now(held, null))).toBe(words);
  expect(flattenMoved(asked, now(held, "live", "equity:NVDA"))).toBe(words);
});
