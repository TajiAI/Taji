// A text drawing's editor keeps what was typed when it is left by a click, as on Enter; Escape discards it, and an empty one
// is dropped.
import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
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
const { barRows, install, live, sent } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");
const { setTool } = await import("./tool");

const VIEW = { symbol: "SPY", timeframe: "1m", visible_range: null };
/** The words of each drawing posted. */
const words: string[] = [];
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url === "/read/desk/d/chart/1/view") return Response.json(VIEW);
    if (!url.startsWith("/verb/")) return new Response("{}", { status: 404 });
    if (url.endsWith("_annotation")) words.push(String(init!.body).match(/"(?:label|text)":"([^"]*)"/)?.[1] ?? "none");
    return Response.json({});
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});
beforeEach(() => void (words.length = 0));

/** The pane with `tool`'s editor open and `typed` in it. */
async function typing(tool: "text" | "note", typed: string) {
  sent.length = 0;
  queryClient.setQueryData(["read", "desk/d/chart/1/view"], VIEW);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client: queryClient }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const stream = () => sent.find((ask) => ask.type === "stream" && ask.product === "bars" && ask.timeframe === "1m");
  await until(() => stream() !== undefined);
  const bars = [100, 101, 102].map((c, k) => ({ symbol: "SPY", timeframe: "1m", t: 1_797_860_100 + 60 * k, o: c, h: c, l: c, c, v: 10, closed: true }));
  await act(async () => live().frame({ type: "rows", id: stream()!.id, history: true, load: true }, barRows(bars)));
  const pane = document.querySelector<HTMLElement>(".chart")!;
  Object.assign(pane, { setPointerCapture: () => {} });
  await act(async () => setTool(tool));
  const fire = (type: string) => act(async () => void pane.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, pointerType: "mouse", clientX: 200, clientY: 200 })));
  await fire("pointerdown");
  await fire("pointerup");
  await fire("click");
  const editor = () => document.querySelector<HTMLInputElement | HTMLTextAreaElement>('[data-eid="pane.text.edit"]');
  await until(() => editor() !== null);
  await act(async () => {
    editor()!.focus();
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(editor()!), "value")!.set!.call(editor()!, typed);
    editor()!.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return {
    leave: () => act(async () => editor()!.blur()),
    key: (key: string) => act(async () => void editor()!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }))),
    done: async () => {
      expect(editor()).toBeNull();
      await act(async () => root.unmount());
    },
  };
}

for (const tool of ["text", "note"] as const)
  test(`a ${tool} left by a click keeps its words, as Enter does, once; Escape and an empty one post nothing`, async () => {
    const typed = async (text: string, end: (one: Awaited<ReturnType<typeof typing>>) => Promise<unknown>) => {
      const one = await typing(tool, text);
      await end(one);
      await one.done();
    };
    await typed("left", (one) => one.leave());
    await typed("entered", (one) => one.key("Enter"));
    await typed("dropped", (one) => one.key("Escape"));
    await typed("  ", (one) => one.leave());
    expect(words).toEqual(["left", "entered"]);
  });
