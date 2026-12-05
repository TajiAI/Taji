import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import type { Columns } from "../layer/contract";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Chart, treemap } = await import("./index");
const { closeTopmost } = await import("../ui/overlays");

// happy-dom lays nothing out: the plot reads its size from this observer.
globalThis.ResizeObserver = class {
  constructor(private seen: ResizeObserverCallback) {}
  observe() {
    this.seen([{ contentRect: { width: 400, height: 200 } } as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
};

type Row = { symbol: string; weight: number };
const rows = { length: 2, symbol: ["AAA", "BBB"], weight: Float64Array.from([3, 1]) } as Columns<Row>;

test("Esc with focus on the body closes a hovered tile's tip as the topmost overlay, and it stays hidden until another tile is hovered", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Chart label="Members" rows={rows} shapes={(size, tokens) => treemap(rows, { size: "weight" }, size, tokens)} />));
  const [a, b] = [...host.querySelectorAll(".chart-tile")];
  const hover = (tile: Element) => act(async () => void tile.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerType: "mouse", clientX: 10, clientY: 10 })));
  await hover(a!);
  expect(host.querySelector(".chart-tip")).not.toBeNull();
  expect(document.activeElement).toBe(document.body);
  // The window's and a frame's Esc is `closeTopmost()`: true says the tip was the topmost, so the page is not also left.
  let closed = false;
  await act(async () => void (closed = closeTopmost()));
  expect(closed).toBe(true);
  expect(host.querySelector(".chart-tip")).toBeNull();
  await hover(a!);
  expect(host.querySelector(".chart-tip")).toBeNull();
  await hover(b!);
  expect(host.querySelector(".chart-tip")).not.toBeNull();
  await act(async () => root.unmount());
  host.remove();
});
