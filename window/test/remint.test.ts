import { expect, spyOn, test } from "bun:test";
import { latest, remint } from "../src/remint";

function pages(fail?: string) {
  const said: string[] = [];
  const mark = (name: string) => () => {
    said.push(name);
    if (name === fail) throw new Error("boom");
  };
  return {
    said,
    pages: { main: async () => void said.push("main"), agent: mark("agent"), sounder: mark("sounder"), capturer: mark("capturer"), hear: mark("hear") },
  };
}

test("a Restart re-mints the main page first, then the Agent, sounder and capturer, and restarts hear", async () => {
  const run = pages();
  await remint(run.pages);
  expect(run.said[0]).toBe("main");
  expect(run.said.slice(1).sort()).toEqual(["agent", "capturer", "hear", "sounder"]);
});

test("a page that fails to re-mint leaves the others re-minted", async () => {
  const error = spyOn(console, "error").mockImplementation(() => {});
  const run = pages("agent");
  await remint(run.pages);
  expect(run.said.sort()).toEqual(["agent", "capturer", "hear", "main", "sounder"]);
  error.mockRestore();
});

test("hear does not hold the Restart: a loop that never ends is started, not awaited", async () => {
  const run = pages();
  await remint({ ...run.pages, hear: () => new Promise(() => {}) });
  expect(run.said).toContain("capturer");
});

test("a started loop is the only live one: starting it again hangs up the first's socket", () => {
  const signals: AbortSignal[] = [];
  const start = latest(async (signal) => void signals.push(signal));
  start();
  expect(signals[0]?.aborted).toBe(false);
  start();
  expect(signals.map((s) => s.aborted)).toEqual([true, false]);
});
