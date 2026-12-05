import { expect, test } from "bun:test";
import { Table } from "apache-arrow";
import { live, sent } from "./market.fake";
import { socketGet } from "./get";

test("a get the kernel never answers is refused no answer at its budget, and its id is dropped", async () => {
  const done: unknown[][] = [];
  socketGet("bars", "symbols=equity:AAPL", (...answer) => void done.push(answer), 20);
  await Bun.sleep(5);
  const id = sent.find((one) => one.type === "get")!.id;
  await Bun.sleep(40);
  expect(done).toHaveLength(1);
  expect(done[0]![0]).toBeInstanceOf(Table);
  expect(done[0]![1]).toEqual({ status: 0, body: { error: "no_answer", reason: "Taji did not answer" } });
  live().frame({ type: "json", id, body: {} });
  expect(done).toHaveLength(1);
});

test("a get answered in time is answered once, and a stopped get never lapses", async () => {
  const done: unknown[][] = [];
  socketGet("bars", "a", (...answer) => void done.push(answer), 20);
  const stopped = socketGet("bars", "b", (...answer) => void done.push(answer), 20);
  await Bun.sleep(5);
  const [first] = sent.filter((one) => one.type === "get" && one.query === "a");
  live().frame({ type: "json", id: first!.id, body: { ok: 1 } });
  stopped();
  await Bun.sleep(40);
  expect(done).toHaveLength(1);
  expect(done[0]![2]).toEqual({ body: { ok: 1 } });
});
