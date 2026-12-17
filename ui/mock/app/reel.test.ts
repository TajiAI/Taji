import { expect, test } from "bun:test";
import { frameNodes } from "./reel";

test("a node keyed with its read's query is framed at its bare path, as the kernel frames one", () => {
  const pushed: unknown[] = [];
  const w = { __tree: {} as Record<string, unknown>, __push: (_event: string, data: unknown) => pushed.push(data) };
  Object.assign(globalThis, { window: w });
  frameNodes({ "desk/d/badge?product=taji-gex.levels&column=call_wall": { tested: true } });
  expect(w.__tree).toEqual({ "desk/d/badge?product=taji-gex.levels&column=call_wall": { tested: true } });
  expect(pushed).toEqual([{ path: "desk/d/badge" }]);
});
