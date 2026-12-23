import { afterEach, expect, jest, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

if (!("document" in globalThis)) registerDom();
const { act, createElement, useEffect } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Toast } = await import("@base-ui/react/toast");
const { default: ToastStack } = await import("@taji/kit/ui/ToastStack");
const { bindShell } = await import("@taji/plugin/test");
const { autoTimeframe, ring } = await import("./toasts");

afterEach(() => jest.useRealTimers());

test("a long sound strikes until it is stopped", () => {
  jest.useFakeTimers();
  let struck = 0;
  const stop = ring(1, 3, () => struck++, 10);
  jest.advanceTimersByTime(25);
  expect(struck).toBe(3);
  stop();
  jest.advanceTimersByTime(60);
  expect(struck).toBe(3);
});

test("a sound played once strikes once", () => {
  jest.useFakeTimers();
  let struck = 0;
  ring(1, 0, () => struck++, 10);
  jest.advanceTimersByTime(40);
  expect(struck).toBe(1);
});

test("a drag on a toast's words does not start its swipe-to-dismiss", () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  function Probe() {
    const toast = Toast.useToastManager();
    useEffect(() => {
      toast.add({
        data: { eid: "notice" },
        title: createElement("span", { className: "nt-head" }, "Limit order rejected on TSLA"),
        description: createElement("span", { className: "nt-words" }, "insufficient buying power"),
      });
    }, []);
    return createElement(ToastStack, { container: host });
  }
  act(() => root.render(createElement(Toast.Provider, null, createElement(Probe))));
  const toastEl = host.querySelector(".toast")!;
  const words = host.querySelector(".nt-words")!;
  expect(host.querySelector(".toast-body")?.hasAttribute("data-swipe-ignore")).toBe(true);
  act(() => {
    words.dispatchEvent(new PointerEvent("pointerdown", { button: 0, clientX: 100, clientY: 100, pointerId: 1, bubbles: true }));
    words.dispatchEvent(new PointerEvent("pointermove", { clientX: 140, clientY: 60, pointerId: 1, bubbles: true }));
  });
  expect(toastEl.hasAttribute("data-swiping")).toBe(false);
  act(() => root.unmount());
  host.remove();
});

test("a fire's toast names the ticker, not the kernel's item", async () => {
  const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
  const { default: AlertFires } = await import("./toasts");
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  const watch = { id: "w1", symbol: "equity:SPY", price: 500, message: "SPY crossing 500", notify: { toast: true, sound: false, sound_secs: 0 }, fires: [] as { at_utc: number }[] };
  client.setQueryData(["read", "desk/d/watches"], [watch]);
  const tree = () => createElement(QueryClientProvider, { client }, createElement(Toast.Provider, null, createElement(AlertFires, { deskId: "d", chart: null }), createElement(ToastStack, { container: host })));
  await act(async () => root.render(tree()));
  await act(async () => client.setQueryData(["read", "desk/d/watches"], [{ ...watch, fires: [{ at_utc: 1 }] }]));
  await until(() => host.querySelector(".af-tick") !== null);
  expect(host.querySelector(".af-tick")?.textContent).toBe("SPY");
  act(() => root.unmount());
  host.remove();
});

test("an auto timeframe the kernel refuses says why", async () => {
  const said: string[] = [];
  const unbind = bindShell({ say: (note) => void said.push(note) });
  const real = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL) => (String(input).startsWith("/verb/") ? Response.json({ error: "held", reason: "The chart is gone" }, { status: 409 }) : Response.json({}))) as typeof fetch;
  try {
    await autoTimeframe("desk/d/chart/1");
    expect(said).toEqual(["held: The chart is gone"]);
  } finally {
    globalThis.fetch = real;
    unbind();
  }
});
