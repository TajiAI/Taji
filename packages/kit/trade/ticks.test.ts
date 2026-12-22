import { expect, test } from "bun:test";
import { placeLine } from "./ticks";

test("the place button's second line reads as the ticket's", () => {
  expect(placeLine("1", "BTCUSD", "83,220.11", "limit")).toBe("1 BTCUSD @ 83,220.11 LIMIT");
  expect(placeLine("0.01", "BTCUSD", null, "market")).toBe("0.01 BTCUSD MARKET");
  expect(placeLine("1", "AAPL", "340.00", "stop_limit", "341.00")).toBe("1 AAPL STOP 340.00 LIMIT 341.00");
});
