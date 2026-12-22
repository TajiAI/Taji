// A compared symbol's bars are read through the end of the chart's last bar, so its legend shows its newest close.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 1000 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
// happy-dom has no 2d context: the axis measures its labels' ink on one.
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");

const VIEW = { symbol: "SPY", timeframe: "1m", visible_range: null, compare: ["equity:QQQ"] };
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => (String(input) === "/read/desk/d/chart/1/view" ? Response.json(VIEW) : new Response("{}", { status: 404 }))) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const T = 1_797_860_100;
/** `symbol`'s three bars. */
const bars = (symbol: string) => [100, 101, 102].map((c, k) => ({ symbol, timeframe: "1m", t: T + 60 * k, o: c, h: c, l: c, c, v: 10, closed: true }));

/** The legend's change for QQQ on a SPY chart whose last bar is `closed`, over QQQ's bars closed by then; and the read's `to`. */
async function legend(closed: boolean) {
  sent.length = 0;
  queryClient.setQueryData(["read", "desk/d/chart/1/view"], VIEW);
  const box = document.body.appendChild(document.createElement("div"));
  const root = createRoot(box);
  await act(async () => root.render(h(QueryClientProvider, { client: queryClient }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const stream = () => sent.findLast((ask) => ask.type === "stream" && ask.product === "bars" && ask.timeframe === "1m");
  await until(() => stream() !== undefined);
  await act(async () => live().frame({ type: "rows", id: stream()!.id, history: true, load: true }, barRows(bars("SPY").map((bar, k) => (k === 2 ? { ...bar, closed } : bar)))));
  const read = () => sent.findLast((ask) => ask.type === "get" && ask.product === "bars" && String(ask.query).includes("QQQ"));
  await until(() => read() !== undefined);
  // The kernel serves the closed bars before `to`.
  const to = Number(new URLSearchParams(String(read()!.query)).get("to"));
  await act(async () => live().frame({ type: "rows", id: read()!.id }, barRows(bars("QQQ").filter((bar, k) => bar.t < to && (closed || k < 2)))));
  const value = () => box.querySelector('[data-eid="pane.compare.row"] .iv')?.textContent;
  await until(() => value() !== undefined);
  const shown = value();
  await act(async () => (root.unmount(), box.remove()));
  queryClient.clear();
  return [to, shown];
}

// Its change is on the second bar, the first the window shows whole.
test("a compared symbol's newest bar is read, and its legend says it", async () => {
  expect(await legend(true)).toEqual([T + 180, "+0.99%"]);
});

test("while the chart's last bar forms, which no read serves, the legend says the compared symbol's newest close", async () => {
  expect(await legend(false)).toEqual([T + 180, "+0.00%"]);
});
