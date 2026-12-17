// A dragged panel in a DOM: the window shrinking under it brings its head back in.
import { registerDom } from "../test/dom";
import { expect, test } from "bun:test";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { useDrag } = await import("./drag");

function Panel() {
  const drag = useDrag();
  return (
    <div ref={drag.ref}>
      <h2 data-drag="">Panel</h2>
    </div>
  );
}

test("a window that shrinks under a dragged head moves the panel back in", async () => {
  innerWidth = 1000;
  innerHeight = 800;
  const host = document.body.appendChild(document.createElement("div"));
  await act(async () => createRoot(host).render(<Panel />));
  const pane = host.firstElementChild as HTMLElement;
  const head = pane.querySelector("[data-drag]") as HTMLElement;
  // A 400x48 head at (300, 100) undragged, riding the pane's translate.
  head.getBoundingClientRect = () => {
    const [x = 0, y = 0] = pane.style.translate.split(" ").map((n) => parseFloat(n) || 0);
    return { left: 300 + x, top: 100 + y, right: 700 + x, bottom: 148 + y } as DOMRect;
  };
  head.setPointerCapture = () => {};
  const at = (type: string, x: number, y: number, target: Element = head) => target.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), { button: 0, clientX: x, clientY: y, pointerId: 1 }));
  at("pointerdown", 0, 0);
  at("pointermove", 200, 0);
  expect(pane.style.translate).toBe("200px 0px");

  innerWidth = 800;
  window.dispatchEvent(new Event("resize"));
  expect(pane.style.translate).toBe("100px 0px");
});

test("unmounting a panel takes its resize listener off the window", async () => {
  const live = new Set<unknown>();
  const [add, remove] = [window.addEventListener, window.removeEventListener];
  window.addEventListener = ((type: string, listener: unknown, ...rest: unknown[]) => {
    if (type === "resize") live.add(listener);
    return (add as (...args: unknown[]) => void).call(window, type, listener, ...rest);
  }) as typeof add;
  window.removeEventListener = ((type: string, listener: unknown, ...rest: unknown[]) => {
    if (type === "resize") live.delete(listener);
    return (remove as (...args: unknown[]) => void).call(window, type, listener, ...rest);
  }) as typeof remove;
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Panel />));
  expect(live.size).toBeGreaterThan(0);
  await act(async () => root.unmount());
  window.addEventListener = add;
  window.removeEventListener = remove;
  expect(live.size).toBe(0);
});

function InPane() {
  const drag = useDrag(true);
  return (
    <div ref={drag.ref}>
      <h2 data-drag="">Ticket</h2>
    </div>
  );
}

test("a panel dragged in its pane stops with its whole box at the pane's edge", async () => {
  innerWidth = 1000;
  innerHeight = 800;
  const host = document.body.appendChild(document.createElement("div"));
  // A 300x400 panel at (600, 100) in a 1000x600 pane at (0, 50), undragged.
  host.getBoundingClientRect = () => ({ left: 0, top: 50, right: 1000, bottom: 650, width: 1000, height: 600 }) as DOMRect;
  await act(async () => createRoot(host).render(<InPane />));
  const pane = host.firstElementChild as HTMLElement;
  Object.defineProperty(pane, "offsetParent", { value: host });
  const head = pane.querySelector("[data-drag]") as HTMLElement;
  const shift = () => pane.style.translate.split(" ").map((n) => parseFloat(n) || 0);
  pane.getBoundingClientRect = () => {
    const [x = 0, y = 0] = shift();
    return { left: 600 + x, top: 100 + y, right: 900 + x, bottom: 500 + y } as DOMRect;
  };
  head.getBoundingClientRect = () => {
    const [x = 0, y = 0] = shift();
    return { left: 600 + x, top: 100 + y, right: 900 + x, bottom: 136 + y } as DOMRect;
  };
  head.setPointerCapture = () => {};
  const at = (type: string, x: number, y: number) => head.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), { button: 0, clientX: x, clientY: y, pointerId: 1 }));
  at("pointerdown", 0, 0);
  at("pointermove", 400, 400);
  // The head alone would have gone 400 down; the panel's foot stops at the pane's.
  expect(pane.style.translate).toBe("100px 150px");
});
