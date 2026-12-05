import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import type { StackPane } from "@taji/kit/chart/view";

registerDom();
const { act, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: PaneSash } = await import("./PaneSash");
const { layoutPanes, resolve } = await import("./panes");

const PLOT = 601;

test("a pane separator is named for the pane below it, controls the plot, and an arrow trades the two panes' height", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const posted: StackPane[][] = [];
  function Plot() {
    const [stack, setStack] = useState(() => resolve([], [{ id: "rsi", pane: "subplot" }]));
    return (
      <div id="plot">
        <PaneSash stack={stack} k={0} plotH={PLOT} top={0} controls="plot" names={["Price", "RSI"]} onDrag={() => {}} onSize={(next) => (posted.push(next), setStack(next))} />
      </div>
    );
  }
  const root = createRoot(host);
  await act(async () => root.render(<Plot />));
  const sash = host.querySelector<HTMLElement>('[role="separator"][aria-label="RSI pane height"]')!;
  expect(sash).not.toBeNull();
  expect(sash.getAttribute("aria-orientation")).toBe("horizontal");
  expect(document.getElementById(sash.getAttribute("aria-controls")!)?.id).toBe("plot");
  // The price at 2 over RSI at 1: RSI's 200 of the 600 past the separator, its default too.
  expect(sash.getAttribute("aria-valuenow")).toBe("200");
  await act(async () => {
    sash.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", bubbles: true, cancelable: true }));
  });
  expect(sash.getAttribute("aria-valuenow")).toBe("216");
  expect(layoutPanes(posted.at(-1)!, PLOT).map((band) => band.h)).toEqual([384, 216]);
  await act(async () => {
    sash.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  });
  expect(sash.getAttribute("aria-valuenow")).toBe("200");
  await act(async () => root.unmount());
  host.remove();
});
