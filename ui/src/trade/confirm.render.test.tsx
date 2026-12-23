// The order confirm over an order post whose answer is lost, and the re-reads too: dead while it is out, kept or
// Escaped once its budget is.
import { expect, jest, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

// Base UI picks its layout effect when it loads, so the DOM is registered before the confirm is imported.
if (!("document" in globalThis)) registerDom();
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: OrderConfirm } = await import("@taji/kit/trade/Confirm");
const { QueryObserver } = await import("@tanstack/react-query");
const { read } = await import("@taji/plugin");
const { queryClient, send } = await import("@taji/plugin/window");
const { closePosition } = await import("@taji/plugin/window");

for (const how of ["Keep", "Escape"] as const) {
  test(`a confirm whose close never answers can be closed by ${how} once the budget is out, and not before`, async () => {
    // The budget is the test's clock: on the wall's, a runner slower than the budget saw it out before the first look.
    jest.useFakeTimers();
    globalThis.fetch = ((_url: string, init?: RequestInit) => new Promise<Response>((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason)))) as typeof fetch;
    // A watched read of the account's orders, which the unknown answer re-reads and which never lands either.
    queryClient.setQueryData(["read", "trading/taji_sim/orders"], {});
    const unwatch = new QueryObserver(queryClient, { queryKey: ["read", "trading/taji_sim/orders"], queryFn: () => read("trading/taji_sim/orders") }).subscribe(() => {});
    let closed = 0;
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    await act(async () =>
      root.render(
        <OrderConfirm open onClose={() => closed++} onConfirm={async () => void (await send(closePosition("taji_sim", "AAPL", false, "100"), { answerMs: 20 }))} title="Close position" eid="cf" keep="Cancel" act="Close position" tone="danger">
          AAPL
        </OrderConfirm>,
      ),
    );
    const keep = () => document.querySelector<HTMLButtonElement>('[data-eid="cf.keep"]')!;
    const close = () => (how === "Keep" ? keep().click() : keep().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="cf.confirm"]')!.click());
    expect(keep().disabled).toBe(true);
    await act(async () => close());
    expect(closed).toBe(0);
    await act(async () => jest.advanceTimersByTime(60));
    expect(keep().disabled).toBe(false);
    await act(async () => close());
    expect(closed).toBe(1);
    await act(async () => root.unmount());
    unwatch();
    queryClient.clear();
    jest.useRealTimers();
  });
}
