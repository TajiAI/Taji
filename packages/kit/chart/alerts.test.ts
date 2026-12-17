import { expect, test } from "bun:test";
import { conditionWords, defaultMessage, kindWords, plotWords, type Kind, type Watch } from "./alerts";

const product = (label?: string): Kind => ({ product: { name: "fake.levels", column: "call_wall", label } });
const tool = (label?: string): Kind => ({ tool: { table: "t1", column: "rank", label } });

test("a product operand is worded from its label, else its column", () => {
  expect(kindWords(product("Call wall"))).toBe("Call wall");
  expect(kindWords(product())).toBe("call_wall");
  expect(plotWords("crosses", "price", product("Call wall"), null)).toBe("Crossing Call wall");
  expect(defaultMessage("index:SPX", "crosses", product("Call wall"), null, { interval: "5m" })).toBe("index:SPX, 5m Crossing Call wall");
});

test("a tool operand is worded from its label, else its column", () => {
  expect(kindWords(tool("Momentum · Rank"))).toBe("Momentum · Rank");
  expect(kindWords(tool())).toBe("rank");
  expect(plotWords("below", tool("Momentum · Rank"), 3, null)).toBe("Momentum · Rank Less Than 3.00");
  expect(defaultMessage("equity:AAPL", "below", 3, null, { of: tool("Momentum · Rank"), interval: "5m" })).toBe("Momentum · Rank Less Than 3.00 on equity:AAPL");
});

test("a watch on a column reads its words after the symbol", () => {
  const watch = { symbol: "index:SPX", when: "crosses", price: product("Call wall"), upper: null, of: "price", interval: "5m" } as unknown as Watch;
  expect(conditionWords(watch)).toBe("5m Crossing Call wall");
});
