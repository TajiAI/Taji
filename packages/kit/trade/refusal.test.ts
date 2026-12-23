import { expect, test } from "bun:test";
import { refusalLine, said } from "./refusal";

test("a refusal is drawn as one sentence of the kernel's own words: no status, no code, no wire JSON", () => {
  const refused = { error: "bad_ask", reason: "stop is not a price" };
  expect(said(refused)).toBe("Stop is not a price");
  expect(refusalLine(400, refused)).toBe("Stop is not a price");
  expect(refusalLine(409, { error: "flat", reason: "nothing is held on AAPL on alpaca_paper_0000107" })).toBe("Nothing is held on AAPL on alpaca_paper_0000107");
  expect(refusalLine(409, { error: "no_route" })).toBe("No route");
  expect(refusalLine(0, { error: "no_answer", reason: "Taji did not answer" })).toBe("Taji did not answer");
});

test("a blank reason is none: the code alone", () => {
  // A `not_served` 501 may carry an empty reason.
  expect(refusalLine(501, { error: "not_served", product: "option_chains", skipped: [], reason: "" })).toBe("Not served");
  expect(said({ error: "not_served", reason: "  " })).toBe("Not served");
});

test("a chart command's rejection reads as its violations' messages, which are its reason", () => {
  const body = {
    error: "bad_ask",
    reason: "a long needs stop < entry < target",
    command_kind: "chart.set_anchors",
    violations: [{ code: "cross_field_invariant", message: "a long needs stop < entry < target", pointer: "/anchors/payload" }],
  };
  expect(refusalLine(400, body)).toBe("A long needs stop < entry < target");
});

test("an answer with no words says that Taji gave none", () => {
  expect(refusalLine(500, null)).toBe("Taji gave no reason");
  expect(refusalLine(422, { error: { code: 40310000 } })).toBe("Taji gave no reason");
  expect(refusalLine(502, "")).toBe("Taji gave no reason");
});

test("a string refusal is said without its shouted chip, its code word sentence-cased without underscores", () => {
  expect(said("REFUSED · qty must be positive")).toBe("Qty must be positive");
  expect(said("not_bound: no paper row trades crypto")).toBe("Not bound: no paper row trades crypto");
  expect(said("no_route")).toBe("No route");
});
