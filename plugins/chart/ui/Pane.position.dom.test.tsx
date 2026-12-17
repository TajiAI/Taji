// A position drawing's tick counts come off the same tick the price axis labels on, so a ladder's instrument (no single `tick`) still counts them.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
// happy-dom has no 2d context: the axis measures its labels' ink on one.
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");

const T0 = 1_791_878_400;
/** A future whose ladder has two rungs: a quarter point to 10,000, a half above. */
const instrument = { item: "ESZ26", class: "future", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.25" }, { from: "10000", increment: "0.5" }] } };
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url === "/read/desk/d/chart/1/view") return Response.json({ symbol: "ESZ26", timeframe: "1m", instrument });
    if (url === "/read/desk/d/chart/1/objects") return Response.json([{ id: "p", kind: "position", node: "desk/d/chart/1/objects/p" }]);
    if (url === "/read/desk/d/chart/1/objects/p")
      return Response.json({ primitive: { kind: "position", payload: { side: "long", entry: { price: 5000, time: T0 + 120 }, end: { time: T0 + 300 }, stop: 4997, target: 5004 } } });
    return new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const bar = (i: number) => ({ symbol: "ESZ26", timeframe: "1m", t: T0 + 60 * i, o: 5000, h: 5001, l: 4999.5, c: 5000, v: 10, closed: true });

test("a position's tags count ticks on the ladder's tick the axis labels on, though the instrument has no single tick", async () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const asked = () => sent.findLast((ask) => ask.product === "bars" && ask.timeframe === "1m");
  await until(() => asked() !== undefined);
  const id = asked()!.id;
  await act(async () => live().frame({ type: "rows", id, history: true, load: true }, barRows(Array.from({ length: 8 }, (_, i) => bar(i)))));
  await until(() => document.querySelector('[data-eid="pane.position.tag"]') !== null);
  const tags = [...document.querySelectorAll('[data-eid="pane.position.tag"]')].map((tag) => tag.textContent);
  expect(tags.some((text) => text?.includes("16 ticks"))).toBe(true);
  expect(tags.some((text) => text?.includes("12 ticks"))).toBe(true);
  await act(async () => root.unmount());
});
