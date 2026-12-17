// A pane drawing a heatmap fits 25 of its rows past the bars, where the book rests; under Scale price chart only, the bars alone.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom();
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
// happy-dom has no 2d context: the axis measures its labels' ink on one.
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h, useEffect } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
type Layers = typeof import("./PluginLayers");
/** The pane's view as its layers would read it; the layers stand for one heatmap of 0.25 rows drawn. */
let frame: Parameters<Layers["useLayers"]>[0]["frame"] = () => null;
await mockModule<Layers>(Bun.resolveSync("./PluginLayers", import.meta.dir), () => ({
  useLayers: (p: Parameters<Layers["useLayers"]>[0]) => {
    frame = p.frame;
    useEffect(() => p.onRasterStep(0.25), []);
    return [];
  },
}));
const { default: Pane } = await import("./Pane");

let priceOnly = false;
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url === "/read/desk/d/chart/1/view") return Response.json({ symbol: "ESZ26", timeframe: "1m", settings: { scale_price_only: priceOnly } });
    return new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const T0 = 1_791_878_400;
const bar = (i: number) => ({ symbol: "ESZ26", timeframe: "1m", t: T0 + 60 * i, o: 5000, h: i === 3 ? 5003.25 : 5001, l: i === 1 ? 4998.5 : 4999.5, c: 5000, v: 10, closed: true });

/** The legend's bottom edge, px down the pane (happy-dom lays nothing out). */
let legendBottom = 0;
const rect = HTMLElement.prototype.getBoundingClientRect;
HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
  return this.matches(".pane-hud > .legend") ? ({ ...rect.call(this).toJSON(), bottom: legendBottom } as DOMRect) : rect.call(this);
};

/** The price range a pane over bars spanning 4998.50–5003.25 fits, and its price area's height in px. */
async function fitted(): Promise<[number, number, number]> {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const from = sent.length;
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const asked = () => sent.slice(from).findLast((ask) => ask.product === "bars" && ask.timeframe === "1m");
  await until(() => asked() !== undefined);
  const id = asked()!.id;
  await act(async () => live().frame({ type: "rows", id, history: true, load: true }, barRows(Array.from({ length: 8 }, (_, i) => bar(i)))));
  await until(() => document.querySelector("[data-last-x]") !== null);
  const { view, lod } = frame()!;
  await act(async () => root.unmount());
  return [view.y0, view.y1, (view.y1 - view.y0) / lod.pricePerPx];
}

test("a pane drawing a heatmap of 0.25 rows over bars spanning 4998.50–5003.25 fits at least 4992.25–5009.50", async () => {
  priceOnly = false;
  const [y0, y1] = await fitted();
  expect(y0).toBeLessThanOrEqual(4992.25);
  expect(y1).toBeGreaterThanOrEqual(5009.5);
});

test("under Scale price chart only the same pane fits the bars alone", async () => {
  priceOnly = true;
  const [y0, y1] = await fitted();
  expect(y0).toBeGreaterThan(4992.25);
  expect(y1).toBeLessThan(5009.5);
});

test("a legend taller than the fit's 10% keeps the bars' high 8 px under it", async () => {
  priceOnly = true;
  legendBottom = 120;
  const [y0, y1, h] = await fitted();
  legendBottom = 0;
  expect(120 / h).toBeGreaterThan(0.1);
  expect(((y1 - 5003.25) / (y1 - y0)) * h).toBeGreaterThanOrEqual(128 - 1e-6);
});
