import { afterEach, expect, jest, test } from "bun:test";
import { live, sent } from "./market.fake";
import { socketGet } from "./get";

afterEach(() => void jest.useRealTimers());

test("a get the kernel works on for ten minutes is waited for, and answered once", async () => {
  jest.useFakeTimers();
  const done: unknown[][] = [];
  socketGet("fundamentals", "symbols=equity:AAPL", (...answer) => void done.push(answer));
  await Promise.resolve();
  const id = sent.find((one) => one.type === "get")!.id;
  jest.advanceTimersByTime(600_000);
  expect(done).toHaveLength(0);
  live().frame({ type: "json", id, body: { ok: 1 } });
  live().frame({ type: "json", id, body: { ok: 2 } });
  expect(done.map(([, refusal, json]) => [refusal, json])).toEqual([[null, { body: { ok: 1 } }]]);
});

test("a stopped get is never answered", async () => {
  const done: unknown[][] = [];
  const stop = socketGet("bars", "b", (...answer) => void done.push(answer));
  await Promise.resolve();
  const { id } = sent.find((one) => one.type === "get" && one.query === "b")!;
  stop();
  live().frame({ type: "json", id, body: {} });
  expect(done).toHaveLength(0);
});
