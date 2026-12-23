import { expect, test } from "bun:test";
import { draftRefusal } from "./door";

test("a refused draft is the kernel's reason in one sentence: no status, no code, no inner tag", () => {
  expect(draftRefusal(409, { error: "declined", reason: "refused: no net quote: config: no linked provider quotes option" })).toBe("No net quote: no linked provider quotes option.");
  expect(draftRefusal(400, { error: "bad_ask", reason: "qty is above zero" })).toBe("Qty is above zero.");
  expect(draftRefusal(500, null)).toBe("Taji gave no reason");
});
