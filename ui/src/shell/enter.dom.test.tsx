// A pane's entrance (enter.css): a pane not built wears its kind's skeleton; one built after the desk's first draw
// enters once, its body fresh and its rim run; the panes of the first draw do not; without motion the end state holds.
import { registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Dir, LayoutNode, Node } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
// motion's reduced-motion flag reads this query once and follows its change event.
const motion = { reduce: false, on: [] as ((e: { matches: boolean }) => void)[] };
window.matchMedia = ((media: string) => ({
  media,
  get matches() {
    return motion.reduce;
  },
  addEventListener: (_: string, fn: (e: { matches: boolean }) => void) => motion.on.push(fn),
  removeEventListener() {},
})) as unknown as typeof window.matchMedia;
const faded: HTMLElement[] = [];
HTMLElement.prototype.animate = function (this: HTMLElement, keyframes: unknown) {
  if (JSON.stringify(keyframes) === JSON.stringify([{ opacity: 0 }, { opacity: 1 }])) faded.push(this);
  return { complete() {}, cancel() {} } as unknown as Animation;
};
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { register } = await import("@taji/plugin/host");

register([
  {
    id: "enter-stub",
    panes: [
      { kind: "chart", label: "Chart", Icon: () => <i />, bare: true, Body: ({ paneId }) => <i data-eid="bare.body" data-pane={paneId} /> },
      { kind: "watchlist", label: "Watchlist", Icon: () => <i />, Body: ({ paneId }) => <i data-eid="plain.body" data-pane={paneId} /> },
    ],
  },
]);

const { default: Canvas } = await import("./Canvas");

const PATH = "desk/d/layout";
const stack = (panes: number[]): Node => ({ stack: { panes, active: panes[0]! } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
const base = { popup: null, chart_pane_id: 1, sync: { symbol: false, interval: false, crosshair: false } };
const two = { kind: "tree" as const, value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } };
const three = { kind: "tree" as const, value: { focused: 1, root: split(10, "row", 8, stack([1]), split(11, "row", 16, stack([2]), stack([3]))) } };

let client: InstanceType<typeof QueryClient>;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const realFetch = globalThis.fetch;

beforeAll(() => {
  globalThis.fetch = ((_: RequestInfo | URL) => new Promise<Response>(() => {})) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  faded.length = 0;
  client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function draw(node: LayoutNode, desk = "d") {
  client.setQueryData(["read", desk === "d" ? PATH : `desk/${desk}/layout`], node);
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <Canvas deskId={desk} maximized={false} onMaximize={null} />
      </QueryClientProvider>,
    );
  });
}

const pane = (id: number) => host.querySelector<HTMLElement>(`[data-pane-id="${id}"]`)!;
const entering = () => [...host.querySelectorAll<HTMLElement>(".pane[data-enter]")].map((one) => Number(one.dataset.paneId));
const bodyOf = (id: number) => pane(id).querySelector(":scope > :not(.pane-head)");

test("a pane not built wears its kind's skeleton with the kernel's sentence", async () => {
  await draw({ ...base, layout: two, panes: [{ paneId: 1, kind: "chart", state: "not_built", sentence: "Not built: no chart yet" }, { paneId: 2, kind: "watchlist", state: "not_built" }] });
  expect(pane(1).querySelector('[data-eid="pane.skeleton"]')?.getAttribute("data-kind")).toBe("chart");
  expect(pane(1).querySelector('[data-eid="pane.missing"]')?.textContent).toBe("Not built: no chart yet");
  expect(pane(2).querySelector('[data-eid="pane.skeleton"]')?.getAttribute("data-kind")).toBe("watchlist");
  expect(pane(2).querySelector('[data-eid="pane.missing"]')?.textContent).toBe("Not built");
});

test("the panes of the desk's first draw do not enter; one turning built, or added built, enters once", async () => {
  await draw({ ...base, layout: two, panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "watchlist", state: "not_built" }] });
  expect(entering()).toEqual([]);
  const skeleton = bodyOf(2);

  await draw({ ...base, layout: two, panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "watchlist", state: "ready" }] });
  expect(entering()).toEqual([2]);
  // A fresh body, so its entry style (`@starting-style`) applies.
  const built = bodyOf(2);
  expect(built).not.toBe(skeleton);
  expect(built?.querySelector('[data-eid="plain.body"]')).not.toBeNull();

  // Once: a later frame keeps the same body and the same mark, so neither fade nor rim runs again.
  await draw({ ...base, layout: { ...two, value: { ...two.value, focused: 2 } }, panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "watchlist", state: "ready" }] });
  expect(bodyOf(2)).toBe(built);
  expect(entering()).toEqual([2]);

  await draw({ ...base, layout: three, panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "watchlist", state: "ready" }, { paneId: 3, kind: "watchlist" }] });
  expect(entering()).toEqual([2, 3]);
});

test("a layout switch fades the grid once and enters nothing; a layout shown again fades again; reduced motion does not fade", async () => {
  const at = (layout: typeof two, ids: number[]) => ({ ...base, layout, panes: ids.map((paneId) => ({ paneId, kind: "watchlist" })) });
  const other = { kind: "tree" as const, value: { focused: 5, root: split(20, "row", 12, stack([5]), stack([6])) } };
  await draw(at(two, [1, 2]));
  expect(faded).toEqual([]);
  await draw(at(other, [5, 6]));
  expect(entering()).toEqual([]);
  expect(faded).toEqual([host.querySelector('[data-eid="grid"]')!]);
  await draw(at(two, [1, 2]));
  expect(entering()).toEqual([]);
  expect(faded.length).toBe(2);

  motion.reduce = true;
  await act(async () => motion.on.forEach((fn) => fn({ matches: true })));
  // The hook reads the flag as a pane mounts.
  await act(async () => root.unmount());
  root = createRoot(host);
  await draw(at(two, [1, 2]));
  await draw(at(other, [5, 6]));
  expect(faded.length).toBe(2);
  motion.reduce = false;
  await act(async () => motion.on.forEach((fn) => fn({ matches: false })));
});

// Last: the page's first desks read is held for the page's life.
test("a desk made after the page first read its desks enters whole on its first draw, once; one it held does not", async () => {
  client.setQueryData(["read", "desks"], [{ id: "d", name: "Main", active: true }]);
  const built = { ...base, layout: two, panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "watchlist" }] };
  await draw(built);
  expect(entering()).toEqual([]);
  client.setQueryData(["read", "desks"], [{ id: "d", name: "Main", active: false }, { id: "n", name: "New", active: true }]);
  await draw(built, "n");
  expect(entering()).toEqual([1, 2]);
  await act(async () => root.unmount());
  root = createRoot(host);
  await draw(built, "n");
  expect(entering()).toEqual([]);
});

test("without motion the entrance keeps its end state: every animation and entry style is opted in", () => {
  const css = readFileSync(join(import.meta.dir, "enter.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const opted = /@media\s*\(prefers-reduced-motion:\s*no-preference\)\s*\{/g;
  expect(css.match(opted)?.length ?? 0).toBeGreaterThan(0);
  // Outside the opted-in blocks: no animation, transition or entry style, and the rim rests unseen.
  let rest = css;
  for (let at = rest.search(opted); at !== -1; at = rest.search(opted)) {
    let depth = 0;
    let end = rest.indexOf("{", at);
    for (; end < rest.length; end++) {
      if (rest[end] === "{") depth++;
      if (rest[end] === "}" && --depth === 0) break;
    }
    rest = rest.slice(0, at) + rest.slice(end + 1);
  }
  expect(rest).not.toMatch(/animation|transition|@starting-style/);
  expect(rest).toMatch(/\.pane\[data-enter\]::before\{[^}]*opacity:0/);
});
