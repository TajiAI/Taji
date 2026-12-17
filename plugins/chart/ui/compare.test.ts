import { expect, test } from "bun:test";
import { aligned, changeAt, rebased } from "./compare";

test("a compared row lands on the pane bar of its exact time; a bar without one is a gap", () => {
  const row = (t: number, c: number) => ({ t, o: c, h: c, l: c, c, v: 0 });
  expect(aligned([100, 200, 300, 400], [row(100, 10), row(250, 99), row(300, 12), row(400, NaN)])).toEqual([10, null, 12, null]);
});

test("the re-base puts both series at 0% on the base bar", () => {
  const main = 200;
  const line = rebased([null, 50, 55, 45], 1, main);
  expect(line).toEqual([null, 200, 220, 180]);
  // The percent axis reads `price / main − 1`: the compared line's own change.
  expect(line.map((p) => (p === null ? null : Number(((p / main - 1) * 100).toFixed(9))))).toEqual([null, 0, 10, -10]);
  expect(changeAt([null, 50, 55, 45], 1, 2)).toBeCloseTo(10);
});

test("no compared row on the base bar is no line, never a wrong one", () => {
  expect(rebased([50, null, 55], 1, 200)).toEqual([null, null, null]);
  expect(changeAt([50, null, 55], 1, 2)).toBeNull();
  expect(changeAt([50, 52, null], 1, 2)).toBeNull();
});

