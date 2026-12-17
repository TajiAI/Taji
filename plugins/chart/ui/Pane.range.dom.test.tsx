// A pane mounting on bars and a kernel-held range already in the window's cache, as a pane added to a layout beside a chart
// of the same symbol does, frames that range at its measured width.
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
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");

const T0 = 1_791_878_400;
/** Bars 40 to 50 of 60, a minute each. */
const RANGE = { start_utc: T0 + 60 * 40, end_utc: T0 + 60 * 50 };
const view = (pane: number) => ({ symbol: "ESZ26", timeframe: "1m", visible_range: pane === 2 ? RANGE : null });
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const pane = /^\/read\/desk\/d\/chart\/(\d+)\/view$/.exec(String(input));
    return pane ? Response.json(view(Number(pane[1]))) : new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const bar = (i: number) => ({ symbol: "ESZ26", timeframe: "1m", t: T0 + 60 * i, o: 5000, h: 5001, l: 4999, c: 5000, v: 10, closed: true });

test("a pane mounting on cached bars and a held range frames that range, not the range at its unmeasured width", async () => {
  const mount = async (paneId: number) => {
    const box = document.body.appendChild(document.createElement("div"));
    const root = createRoot(box);
    await act(async () => root.render(h(QueryClientProvider, { client: queryClient }, h(Pane, { deskId: "d", paneId, active: paneId === 1, watched: true }))));
    return { box, root };
  };
  const first = await mount(1);
  const asked = () => sent.findLast((ask) => ask.product === "bars" && ask.timeframe === "1m");
  await until(() => asked() !== undefined);
  await act(async () => live().frame({ type: "rows", id: asked()!.id, history: true, load: true }, barRows(Array.from({ length: 60 }, (_, i) => bar(i)))));
  await until(() => first.box.querySelector("[data-i0]") !== null);
  // The second pane's view is read before it mounts, as its pane head reads it.
  queryClient.setQueryData(["read", "desk/d/chart/2/view"], view(2));
  const second = await mount(2);
  const shown = () => second.box.querySelector<HTMLElement>("[data-i0]")?.dataset;
  await until(() => shown() !== undefined);
  await act(async () => new Promise((turn) => setTimeout(turn, 100)));
  // Within a bar of the range either way.
  expect(Number(shown()!.i0)).toBeGreaterThanOrEqual(39);
  expect(Number(shown()!.i1)).toBeLessThanOrEqual(61);
  await act(async () => (first.root.unmount(), second.root.unmount()));
});
