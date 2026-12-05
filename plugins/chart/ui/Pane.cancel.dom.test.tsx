// A gesture the browser cancels (pointercancel) ends where it is: the drawing being dragged out is dropped, not landed by
// the next release.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
// happy-dom has neither a layout nor these two: the pane reads its size off the box and the device box off the entry.
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Pane } = await import("./Pane");
const { setTool } = await import("./tool");

const posts: string[] = [];
// The drawing's posts alone: the pane tells its plot size (`set_width`) and the crosshair (`ui/cursor`) on timers, which a slow run sees inside either test.
const drawn = () => posts.filter((route) => route.endsWith("_annotation"));
const real = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (!url.startsWith("/verb/")) return new Response("{}", { status: 404 });
    posts.push(url.slice("/verb/".length));
    return Response.json({});
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

/** The pane mounted, with `tool` picked, and its pointer events fired at client (x, y). */
async function mount(tool: "trend" | "brush") {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const client = new QueryClient();
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const pane = document.querySelector<HTMLElement>(".chart")!;
  Object.assign(pane, { setPointerCapture: () => {} });
  await act(async () => setTool(tool));
  posts.length = 0;
  const fire = (type: string, x: number, y: number) => act(async () => void pane.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, pointerType: "mouse", clientX: x, clientY: y })));
  const settle = () => act(() => new Promise<void>((done) => setTimeout(done, 20)));
  return { fire, settle, unmount: () => act(async () => root.unmount()) };
}

for (const tool of ["trend", "brush"] as const) {
  test(`a ${tool} drag released lands the drawing`, async () => {
    const pane = await mount(tool);
    await pane.fire("pointerdown", 100, 100);
    await pane.fire("pointermove", 300, 300);
    await pane.fire("pointerup", 300, 300);
    await pane.settle();
    expect(drawn()).toEqual(["desk/d/chart/1/add_annotation"]);
    await pane.unmount();
  });

  test(`a ${tool} drag the browser cancels is dropped: a release after it lands nothing`, async () => {
    const pane = await mount(tool);
    await pane.fire("pointerdown", 100, 100);
    await pane.fire("pointermove", 300, 300);
    await pane.fire("pointercancel", 300, 300);
    await pane.fire("pointerup", 300, 300);
    await pane.settle();
    expect(drawn()).toEqual([]);
    await pane.unmount();
  });
}
