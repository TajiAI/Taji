import { expect, test } from "bun:test";
import { itemOf, itemsIn, rowItem, symbolsWord, textOf } from "./item";

test("an item is its page's own class and the text, composed nowhere else", () => {
  expect(itemOf("equity", "BRK.B")).toBe("equity:BRK.B");
  expect(itemOf("option", "SPY261023P00490000")).toBe("option:SPY261023P00490000");
});

test("the text of an item is what follows its first colon, and its query word", () => {
  expect(textOf("index:$SPX")).toBe("$SPX");
  expect(textOf("spread:buy:1:SPY261023P00490000,sell:1:SPY261023P00495000")).toBe("buy:1:SPY261023P00490000,sell:1:SPY261023P00495000");
  expect(symbolsWord("continuous:@ES")).toBe("symbols=continuous%3A%40ES");
});

test("a symbols word is split at its commas, a leg staying in the spread before it", () => {
  const spread = "spread:buy:1:SPY261023P00490000,sell:1:SPY261023P00495000";
  expect(["equity:SPY", `equity:SPY,${spread},index:$SPX`, ""].map(itemsIn)).toEqual([["equity:SPY"], ["equity:SPY", spread, "index:$SPX"], []]);
  expect(rowItem(undefined, spread)).toBe(spread);
});
