// The small nodes a desk or page opens on outlive five minutes unread; a node that grows does not.
import { afterEach, expect, jest, test } from "bun:test";
import { mountIn, registerDom, until } from "@taji/kit/test/dom";

registerDom();
globalThis.fetch = (async () => Response.json({ n: 1 })) as unknown as typeof fetch;
const { act, createElement } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient, useNode, useNodes } = await import("./store");

afterEach(() => {
  jest.useRealTimers();
  queryClient.clear();
});

const LASTING = ["desks", "plugins", "data/coverage", "data/panels", "link/forms", "desk/d/layout", "desk/d/layouts", "desk/d/chart/2/view", "desk/d/chart/view"];
const PASSING = ["trading/a/orders", "desk/d/chart/2/drawings/values", "desk/d/chart/2/profile?from=1"];

test("a desk's nodes left for an hour are still there to draw; a book's are let go", async () => {
  const One = ({ path }: { path: string }) => (useNode(path), null);
  const Many = () => (useNodes(["desk/e/layout"]), null);
  let shown = true;
  let redraw = () => {};
  const { useState } = await import("react");
  const Page = () => {
    const [, set] = useState(0);
    redraw = () => set((n) => n + 1);
    return shown ? [...LASTING, ...PASSING].map((path) => createElement(One, { key: path, path })).concat(createElement(Many, { key: "many" }) as never) : null;
  };
  await mountIn(createElement(QueryClientProvider, { client: queryClient }, createElement(Page)));
  await until(() => queryClient.isFetching() === 0);
  jest.useFakeTimers();
  shown = false;
  act(() => redraw());
  jest.advanceTimersByTime(3_600_000);
  const held = queryClient.getQueryCache().getAll().map((query) => String(query.queryKey[1]));
  expect(held.sort()).toEqual([...LASTING, "desk/e/layout"].sort());
});
