import { registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Icons } = await import("../../plugins/chart/ui/LeftStrip");

const COLS = 9;
// happy-dom lays nothing out: a grid's cells stand COLS to a row, 38px apart.
Object.defineProperty(HTMLElement.prototype, "offsetTop", {
  configurable: true,
  get(this: HTMLElement) {
    return this.classList.contains("tl-cell") ? Math.floor([...this.parentElement!.children].indexOf(this) / COLS) * 38 : 0;
  },
});

const roots: ReturnType<typeof createRoot>[] = [];
const boxes: HTMLElement[] = [];
afterEach(async () => {
  for (const r of roots.splice(0)) await act(async () => r.unmount());
  for (const b of boxes.splice(0)) b.remove();
});

async function shown() {
  const host = document.body.appendChild(document.createElement("div"));
  boxes.push(host);
  const root = createRoot(host);
  roots.push(root);
  await act(async () => root.render(createElement(Icons, { pick: () => {} })));
  const cells = () => [...host.querySelectorAll<HTMLElement>(".tl-cell")];
  const press = async (key: string, ctrlKey = false) => {
    await act(async () => {
      document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey, bubbles: true, cancelable: true }));
    });
  };
  const at = () => cells().indexOf(document.activeElement as HTMLElement);
  // Indices, not elements: a failed match would print a thousand cells.
  const stops = () => cells().flatMap((cell, i) => (cell.tabIndex === 0 ? [i] : []));
  return { host, cells, press, stops, at };
}

test("the emoji grid is one Tab stop: the first cell, then the last focused", async () => {
  const { cells, press, stops, at } = await shown();
  expect(cells().length).toBeGreaterThan(1000);
  expect(stops()).toEqual([0]);
  await act(async () => cells()[0]!.focus());
  await press("ArrowRight");
  expect(at()).toBe(1);
  expect(stops()).toEqual([1]);
});

test("arrows move by cell and row, Home and End within a row, Ctrl+Home and Ctrl+End across the grid", async () => {
  const { host, cells, press, at } = await shown();
  await act(async () => cells()[COLS + 2]!.focus());
  await press("ArrowRight");
  expect(at()).toBe(COLS + 3);
  await press("ArrowLeft");
  expect(at()).toBe(COLS + 2);
  await press("ArrowDown");
  expect(at()).toBe(2 * COLS + 2);
  await press("ArrowUp");
  expect(at()).toBe(COLS + 2);
  await press("Home");
  expect(at()).toBe(COLS);
  await press("End");
  expect(at()).toBe(2 * COLS - 1);
  await press("End", true);
  expect(at()).toBe(cells().length - 1);
  await press("Home", true);
  expect(at()).toBe(0);
  await press("ArrowUp");
  expect(at()).toBe(0);
  // A grid's end leads to the next grid's start.
  const first = host.querySelectorAll(".tl-grid")[0]!.querySelectorAll(".tl-cell").length;
  await act(async () => cells()[first - 1]!.focus());
  await press("ArrowRight");
  expect(at()).toBe(first);
});

test("on the Icons tab, a short category's cell keeps its column across the grids' edge", async () => {
  const { host, cells, press, at } = await shown();
  const tab = [...host.querySelectorAll<HTMLElement>('[role="tab"]')].find((one) => one.textContent === "Icons")!;
  await act(async () => tab.click());
  const grids = [...host.querySelectorAll(".tl-grid")].map((grid) => grid.querySelectorAll(".tl-cell").length);
  const k = [...host.querySelectorAll(".tl-head")].findIndex((head) => head.textContent === "Nature");
  expect(grids[k]).toBeLessThan(COLS);
  const start = grids.slice(0, k).reduce((n, size) => n + size, 0);
  await act(async () => cells()[start + 3]!.focus());
  await press("ArrowUp");
  const before = grids[k - 1]!;
  const prev = start - before;
  expect(at()).toBe(prev + Math.min(before - 1 - ((before - 1) % COLS) + 3, before - 1));
});
