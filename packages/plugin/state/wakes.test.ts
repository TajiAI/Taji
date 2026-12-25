import { afterEach, beforeEach, expect, test } from "bun:test";
import { turn } from "@taji/kit/test/until";

import { mockModule } from "@taji/kit/test/mockModule";
import { ROW_ARROWS } from "../test/data";
import { install, live, sent } from "./market.fake";

// `useSyncExternalStore` as a store sees it: subscribed once per render, its wakes counted by the reader that asked.
let reader = "";
const wakes: Record<string, number> = {};
await mockModule<typeof import("react")>("react", () => ({
  useEffect: (effect: () => void) => void effect(),
  useMemo: (make: () => unknown) => make(),
  useCallback: (fn: unknown) => fn,
  // Outside a pane.
  useContext: () => null,
  useId: () => reader,
  useSyncExternalStore: (subscribe: (wake: () => void) => () => void, snapshot: () => unknown) => {
    const name = reader;
    stops.push(subscribe(() => (wakes[name] = (wakes[name] ?? 0) + 1)));
    return snapshot();
  },
}));
const { useTicks } = await import("./ticks");
const { usePositions } = await import("./positions");
const as = <T>(name: string, read: () => T): T => ((reader = name), read());

const stops: (() => void)[] = [];
beforeEach(() => {
  install();
  for (const name of Object.keys(wakes)) delete wakes[name];
});
afterEach(async () => {
  for (const stop of stops.splice(0)) stop();
  await turn();
  sent.length = 0;
});

const book = (price: string) => ROW_ARROWS["get/depth"]({ rows: [{ symbol: "SPY", side: "bid", level: 0, price, size: "1" }] });

test("a tick wakes its readers in the next frame, once for a burst, and no reader of another stream", async () => {
  as("spy", () => useTicks("depth", "equity:SPY"));
  as("qqq", () => useTicks("depth", "equity:QQQ"));
  await turn();
  const id = sent.find((one) => one.symbols?.[0] === "equity:SPY")!.id;
  live().frame({ type: "rows", id, history: false }, book("1"));
  live().frame({ type: "rows", id, history: false }, book("2"));
  expect(wakes).toEqual({});
  await turn();
  expect(wakes).toEqual({ spy: 1 });
});

test("a positions frame wakes only its own account's readers", async () => {
  as("a", () => usePositions(["acct_a"]));
  as("b", () => usePositions(["acct_b"]));
  await turn();
  const id = sent.find((one) => one.accounts?.[0] === "acct_a")!.id;
  live().frame({ type: "rows", id, view: "positions", rows: [{ id: "acct_a/*", body: { unrealized: "1", day: { realized: "0", unrealized: "1", pnl: "1" } } }] });
  await turn();
  expect(wakes).toEqual({ a: 1 });
});
