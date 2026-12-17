// A live tick inside the drawn window is the engine's write alone: the pane commits no render for it, nor does any mark
// the camera places.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";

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
/** Renders of the marks the camera places (orders, events, alerts), each a `useCamera` caller. */
let placed = 0;
await mockModule<typeof import("./frames")>(Bun.resolveSync("./frames", import.meta.dir), (real) => ({
  useCamera: (...args: Parameters<typeof real.useCamera>) => (placed++, real.useCamera(...args)),
}));
const { default: Pane } = await import("./Pane");

const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url === "/read/desk/d/chart/1/view") return Response.json({ symbol: "SPY", timeframe: "5m" });
    // A paper row: the pane draws its orders overlay.
    if (url === "/read/ui") return Response.json({ stage: "paper" });
    if (url === "/read/link") return Response.json({ accounts: [{ id: "sim_paper_1", brokerage: "sim", alias: "Paper", tail: "1", live: false, bound: true, state: "bound", classes: ["equity"] }] });
    return new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const T0 = 1_791_878_400;
const bar = (i: number, c: number, closed: boolean) => ({ symbol: "SPY", timeframe: "5m", t: T0 + 300 * i, o: 100, h: 110, l: 90, c, v: 10, closed });
const lastTag = () => document.querySelector<HTMLElement>('[data-eid="pane.last"]')?.textContent;

test("a live tick inside the drawn window commits no render of the pane or of a mark the camera places, yet its last-price tag and legend follow it", async () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  await until(() => sent.some((ask) => ask.product === "bars" && ask.timeframe === "5m"));
  const id = sent.find((ask) => ask.product === "bars" && ask.timeframe === "5m")!.id;
  const history = Array.from({ length: 50 }, (_, i) => bar(i, 100 + (i % 5), true));
  await act(async () => {
    live().frame({ type: "rows", id, history: true, load: true }, barRows(history));
    live().frame({ type: "rows", id, history: true }, barRows([bar(50, 101, false)]));
  });
  await until(() => lastTag() === "101.00" && placed > 0);
  const renders = () => Number(document.querySelector<HTMLElement>(".chart")!.dataset.renders);
  const before = renders();
  expect(placed).toBeGreaterThan(0);
  placed = 0;
  for (const c of [101.5, 102, 102.5, 103, 101.2]) {
    await act(async () => live().frame({ type: "rows", id, history: false }, barRows([bar(50, c, false)])));
    await until(() => lastTag() === c.toFixed(2));
  }
  expect(renders()).toBe(before);
  expect(placed).toBe(0);
  // Nothing rendered, yet the last-price tag and the legend's close show the last tick.
  expect(lastTag()).toBe("101.20");
  expect(document.querySelector('[data-eid="pane.legend"]')!.textContent).toContain("C101.20");
  await act(async () => root.unmount());
});
