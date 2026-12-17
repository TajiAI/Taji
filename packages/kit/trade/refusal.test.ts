import { expect, test } from "bun:test";
import { refusalLine, said, words } from "./refusal";

test("the kernel's code and reason are the words", () => {
  const refused = { error: "bad_ask", reason: "stop is not a price" };
  expect(words(refused)).toBe("bad_ask: stop is not a price");
  expect(refusalLine(400, refused)).toBe("400 · bad_ask: stop is not a price");
  expect(refusalLine(409, { error: "flat", reason: "nothing is held on AAPL on alpaca_paper_0000107" })).toBe(
    "409 · flat: nothing is held on AAPL on alpaca_paper_0000107",
  );
  expect(words({ error: "no_route" })).toBe("no_route");
  // A `not_served` 501 may carry an empty reason: the code alone, no dangling colon.
  expect(refusalLine(501, { error: "not_served", product: "option_chains", skipped: [], reason: "" })).toBe("501 · not_served");
  expect(words({ error: "not_served", reason: "  " })).toBe("not_served");
});

test("a chart command's rejection reads as its violations' messages", () => {
  const body = {
    error: "bad_ask",
    reason: "a long needs stop < entry < target",
    command_kind: "chart.set_anchors",
    violations: [{ code: "cross_field_invariant", message: "a long needs stop < entry < target", pointer: "/anchors/payload" }],
  };
  expect(refusalLine(400, body)).toBe("400 · a long needs stop < entry < target");
});

test("a body the page cannot read is still what came", () => {
  expect(refusalLine(500, null)).toBe("500 · null");
  expect(refusalLine(422, { error: { code: 40310000 } })).toBe('422 · {"code":40310000}');
  expect(refusalLine(409, { reason: "not running" })).toBe('409 · {"reason":"not running"}');
});

test("the ticket says a refusal as a sentence: no status, no code word, no shouted chip", () => {
  expect(said({ error: "nothing_staged" })).toBe("Nothing staged");
  expect(said({ error: "not_working", reason: "0199a1b2 filled before its cancel" })).toBe("0199a1b2 filled before its cancel");
  expect(said({ error: "not_bound" })).toBe("Not bound");
  expect(said("REFUSED · qty must be positive")).toBe("Qty must be positive");
});

test("a string refusal's code word is sentence-cased without underscores", () => {
  expect(said("not_bound: no paper row trades crypto")).toBe("Not bound: no paper row trades crypto");
  expect(said("no_route")).toBe("No route");
});
