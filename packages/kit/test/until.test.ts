import { expect, test } from "bun:test";
import { quiet, until } from "./until";

test("until takes at least one turn, then waits for its condition", async () => {
  let turns = 0;
  await until(() => true);
  await until(() => ++turns >= 3);
  expect(turns).toBe(3);
});

test("quiet ends once the state has held for the turns, and not before it stops moving", async () => {
  let reads = 0;
  await quiet(() => String(Math.min(reads++, 5)), 2);
  expect(reads).toBe(8);
});
