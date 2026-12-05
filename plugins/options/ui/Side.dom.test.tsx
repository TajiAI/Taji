import { afterEach, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
type Watcher = { fire: () => void };
const watchers: Watcher[] = [];
globalThis.ResizeObserver = class {
  #entry: Watcher;
  constructor(cb: ResizeObserverCallback) {
    this.#entry = { fire: () => cb([], this as unknown as ResizeObserver) };
    watchers.push(this.#entry);
  }
  observe() {}
  unobserve() {}
  disconnect() {
    const i = watchers.indexOf(this.#entry);
    if (i >= 0) watchers.splice(i, 1);
  }
} as unknown as typeof ResizeObserver;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Side } = await import("./parts");

afterEach(() => {
  watchers.length = 0;
  document.body.innerHTML = "";
});

test("a side that overflows is a named keyboard stop, takes the shared offset as it mounts, and is plain while its columns fit", async () => {
  const taken: (HTMLDivElement | null)[] = [];
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Side side="put" label="Puts" take={(node) => void taken.push(node)} order={2}><span /></Side>));
  const side = host.querySelector<HTMLDivElement>(".ox-sx.put")!;
  expect(taken).toEqual([side]);
  expect(side.style.order).toBe("2");
  expect(side.hasAttribute("tabindex")).toBe(false);

  for (const [key, value] of Object.entries({ clientWidth: 200, scrollWidth: 300, clientHeight: 40, scrollHeight: 40 })) Object.defineProperty(side, key, { configurable: true, value });
  await act(async () => {
    for (const watcher of watchers) watcher.fire();
  });
  expect(side.getAttribute("tabindex")).toBe("0");
  expect(side.getAttribute("role")).toBe("region");
  expect(side.getAttribute("aria-label")).toBe("Puts");

  await act(async () => root.unmount());
});
