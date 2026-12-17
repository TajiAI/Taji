import { afterAll, expect, test } from "bun:test";

// A hand-run animation frame: each `requestAnimationFrame` queues its callback until `step()` runs the queue.
const queued: (() => void)[] = [];
let asked = 0;
const real = globalThis.requestAnimationFrame;
Object.assign(globalThis, { requestAnimationFrame: (run: () => void) => (asked++, queued.push(run), asked) });
// The global outlives this file: left in place, every later file's frames would queue here and never run.
afterAll(() => void Object.assign(globalThis, { requestAnimationFrame: real }));
const step = () => queued.splice(0).forEach((run) => run());
const { schedule } = await import("./frame");

test("one frame runs its lanes in order, act then quote then indicator, under one requestAnimationFrame", () => {
  const ran: string[] = [];
  asked = 0;
  schedule("indicator", () => ran.push("indicator"));
  schedule("quote", () => ran.push("quote"));
  schedule("act", () => ran.push("act"));
  expect(asked).toBe(1);
  expect(ran).toEqual([]);
  step();
  expect(ran).toEqual(["act", "quote", "indicator"]);
});

test("a callback scheduled twice in one frame runs once", () => {
  let runs = 0;
  const wake = () => runs++;
  schedule("quote", wake);
  schedule("quote", wake);
  step();
  expect(runs).toBe(1);
});

test("a wake scheduled while a frame runs goes to the next frame", () => {
  const ran: string[] = [];
  const later = () => ran.push("later");
  schedule("act", () => {
    ran.push("first");
    schedule("act", later);
    schedule("indicator", () => ran.push("after"));
  });
  step();
  expect(ran).toEqual(["first"]);
  expect(queued.length).toBe(1);
  step();
  expect(ran).toEqual(["first", "later", "after"]);
});
