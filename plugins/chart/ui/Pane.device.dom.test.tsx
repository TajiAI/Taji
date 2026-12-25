// The canvas's device-pixel box is the renderer's alone: a new one (the plot resized as its first bars land) renders no pane.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { quiet, registerDom, until } from "@taji/kit/test/dom";

registerDom();
type Box = { inlineSize: number; blockSize: number };
/** Each device-pixel observer's callback, called with the box Chromium would report. */
const devices: ((entries: { devicePixelContentBoxSize: Box[] }[]) => void)[] = [];
Object.assign(globalThis, {
  ResizeObserverEntry: class {
    get devicePixelContentBoxSize() {
      return [];
    }
  },
  ResizeObserver: class {
    constructor(private readonly heard: (entries: unknown[]) => void) {}
    observe(_: Element, options?: { box?: string }) {
      if (options?.box === "device-pixel-content-box") devices.push(this.heard);
    }
    unobserve() {}
    disconnect() {}
  },
});
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
// happy-dom has no 2d context: the axis measures its labels' ink on one.
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { install, sent } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");

const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) =>
    String(input) === "/read/desk/d/chart/1/view" ? Response.json({ symbol: "SPY", timeframe: "5m" }) : new Response("{}", { status: 404 })) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

test("a new device-pixel box of the canvas renders no pane", async () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const renders = () => Number(document.querySelector<HTMLElement>(".chart")!.dataset.renders);
  // The view is read and drawn once the pane asks for its bars.
  await until(() => sent.some((ask) => ask.product === "bars" && ask.timeframe === "5m"));
  // The renderer, made on its own time, lands as the pane's problem (happy-dom has no GL), which is a render.
  await until(() => document.querySelector(".chart > .problem") !== null);
  await quiet(() => String(renders()));
  expect(devices.length).toBeGreaterThan(0);
  const before = renders();
  for (const [w, h] of [
    [1600, 1000],
    [1532, 1000],
  ])
    await act(async () => devices.at(-1)!([{ devicePixelContentBoxSize: [{ inlineSize: w!, blockSize: h! }] }]));
  expect(renders()).toBe(before);
  await act(async () => root.unmount());
});
