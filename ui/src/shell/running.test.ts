import { expect, test } from "bun:test";
import { heldRefusal, quitSaid } from "./running";

test("only a 409 holds_exits is a refusal naming what Taji holds", () => {
  expect(heldRefusal(409, { error: "holds_exits", reason: "Taji holds 1 exit", held: ["AAPL stop 182.50 on rh-main"] })).toEqual(["AAPL stop 182.50 on rh-main"]);
  expect(heldRefusal(409, { error: "no_desk", reason: "no desk" })).toBeNull();
  expect(heldRefusal(200, { quit: true })).toBeNull();
  expect(heldRefusal(0, null)).toBeNull();
});

test("the confirm names them, one or many, and exits", () => {
  expect(quitSaid(["breakout on Alpaca paper"], [])).toBe(
    "breakout on Alpaca paper is running. It stops until Taji is open again and the vault is unlocked. It does not close positions.",
  );
  expect(quitSaid(["breakout on Alpaca paper", "breakout on TradeStation sim"], [])).toBe(
    "2 are running: breakout on Alpaca paper, breakout on TradeStation sim. They stop until Taji is open again and the vault is unlocked. They do not close positions.",
  );
  expect(quitSaid([], ["AAPL stop 182.50 on rh-main"])).toBe("Taji holds 1 exit: AAPL stop 182.50 on rh-main. It is not sent while Taji is closed. Positions stay open.");
  expect(quitSaid([], ["AAPL stop 182.50 on rh-main", "NVDA stop 90 on rh-main"])).toBe(
    "Taji holds 2 exits: AAPL stop 182.50 on rh-main, NVDA stop 90 on rh-main. They are not sent while Taji is closed. Positions stay open.",
  );
  expect(quitSaid(["breakout on Alpaca paper"], ["AAPL stop 182.50 on rh-main"])).toBe(
    "breakout on Alpaca paper is running. It stops until Taji is open again and the vault is unlocked. It does not close positions. Taji holds 1 exit: AAPL stop 182.50 on rh-main. It is not sent while Taji is closed. Positions stay open.",
  );
});
