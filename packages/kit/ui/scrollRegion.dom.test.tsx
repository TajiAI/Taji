import { afterEach, expect, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
type Watcher = { target: Element[]; fire: () => void };
const watchers: Watcher[] = [];
globalThis.ResizeObserver = class {
  #entry: Watcher;
  constructor(cb: ResizeObserverCallback) {
    this.#entry = { target: [], fire: () => cb([], this as unknown as ResizeObserver) };
    watchers.push(this.#entry);
  }
  observe(el: Element) {
    this.#entry.target.push(el);
  }
  unobserve() {}
  disconnect() {
    const i = watchers.indexOf(this.#entry);
    if (i >= 0) watchers.splice(i, 1);
  }
} as unknown as typeof ResizeObserver;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { useScrollRegion } = await import("./scrollRegion");

function Box({ label }: { label?: string }) {
  const region = useScrollRegion(label);
  return (
    <div data-testid="box" {...region}>
      <div />
    </div>
  );
}

function setSize(el: HTMLElement, box: { clientWidth: number; scrollWidth: number; clientHeight: number; scrollHeight: number }) {
  for (const [key, value] of Object.entries(box)) {
    Object.defineProperty(el, key, { configurable: true, value });
  }
}

afterEach(() => {
  watchers.length = 0;
  document.body.innerHTML = "";
});

test("non-overflowing box has no tabIndex, role, or aria-label; overflowing named box gets all three, and ResizeObserver toggles them", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Box label="Executive compensation" />));
  const box = host.querySelector<HTMLElement>('[data-testid="box"]')!;
  // Starts non-overflowing (0 <= 0).
  expect(box.hasAttribute("tabindex")).toBe(false);
  expect(box.getAttribute("role")).toBeNull();
  expect(box.getAttribute("aria-label")).toBeNull();

  // Overflows horizontally -> gets tabIndex=0, role="region", aria-label.
  setSize(box, { clientWidth: 400, scrollWidth: 600, clientHeight: 200, scrollHeight: 200 });
  await act(async () => {
    for (const watcher of watchers) watcher.fire();
  });
  expect(box.getAttribute("tabindex")).toBe("0");
  expect(box.getAttribute("role")).toBe("region");
  expect(box.getAttribute("aria-label")).toBe("Executive compensation");

  // Fits again -> loses all three.
  setSize(box, { clientWidth: 700, scrollWidth: 600, clientHeight: 200, scrollHeight: 200 });
  await act(async () => {
    for (const watcher of watchers) watcher.fire();
  });
  expect(box.hasAttribute("tabindex")).toBe(false);
  expect(box.getAttribute("role")).toBeNull();
  expect(box.getAttribute("aria-label")).toBeNull();

  // Overflows vertically without a name -> tabIndex=0 only, no role and no aria-label.
  await act(async () => root.render(<Box />));
  setSize(box, { clientWidth: 700, scrollWidth: 600, clientHeight: 200, scrollHeight: 400 });
  await act(async () => {
    for (const watcher of watchers) watcher.fire();
  });
  expect(box.getAttribute("tabindex")).toBe("0");
  expect(box.getAttribute("role")).toBeNull();
  expect(box.getAttribute("aria-label")).toBeNull();

  await act(async () => root.unmount());
});
