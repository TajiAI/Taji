import { afterEach, expect, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: OrderConfirm } = await import("./Confirm");

afterEach(() => document.body.replaceChildren());

test("the confirm's lines are the alert dialog's description, so a screen reader hears the order before the act", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <OrderConfirm open onClose={() => {}} onConfirm={() => {}} title="Send order" eid="t" keep="Keep" act="Send" tone="buy">
        <span>Buy 10 SPY</span>
      </OrderConfirm>,
    ),
  );
  const dialog = document.querySelector('[role="alertdialog"]')!;
  const described = document.getElementById(dialog.getAttribute("aria-describedby") ?? "");
  expect(described?.textContent).toBe("Buy 10 SPY");
  await act(async () => root.unmount());
});
