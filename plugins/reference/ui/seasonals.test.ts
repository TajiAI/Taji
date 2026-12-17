import { expect, test } from "bun:test";
import { Refused } from "@taji/plugin";
import { seasonalsPath, seasonalsView, type SeasonalsBody } from "./Seasonals";

test("the read is the kernel's route, one equity item", () => {
  expect(seasonalsPath("equity:BRK.B")).toBe("seasonals?symbols=equity%3ABRK.B");
});

test("the kernel's years draw as served: its order, its current year, each pct its decimal text", () => {
  const body: SeasonalsBody = {
    symbol: "AAPL",
    years: [
      { year: 2026, current: true, points: [[1 / 365, "0.000000"], [0.8, "25.000000"]] },
      { year: 2025, current: false, points: [[1 / 365, "0.000000"], [2 / 365, "-4.250000"]] },
    ],
  };
  expect(seasonalsView({ data: body, error: null })).toEqual({
    kind: "served",
    years: [
      { year: 2026, current: true, points: [[1 / 365, 0], [0.8, 25]] },
      { year: 2025, points: [[1 / 365, 0], [2 / 365, -4.25]] },
    ],
  });
});

test("a refusal is the empty state; none says so; an error is its message", () => {
  const refused = new Refused("seasonals?symbols=equity%3AAAPL", 409, { error: "fetch_first" });
  expect(seasonalsView({ data: undefined, error: null })).toBeNull();
  expect(seasonalsView({ data: undefined, error: refused })).toEqual({ kind: "refused", error: refused });
  expect(seasonalsView({ data: { symbol: "AAPL", years: [] }, error: null })).toEqual({ kind: "empty", line: "No daily bars" });
  expect(seasonalsView({ data: undefined, error: new Error("read seasonals: 500") })).toEqual({ kind: "error", line: "read seasonals: 500" });
});
