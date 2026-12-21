// A sash per split of the tree, after the panes: a drag moves the line live under the kernel's clamp and posts one `resize` on release; an arrow posts one step.
import { registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type { Dir, LayoutNode, Node } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act, useEffect } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");

const mounts: Record<number, number> = {};
let bodies = 0;
register([
  {
    id: "sash-stub",
    panes: [
      {
        kind: "chart",
        label: "Chart",
        Icon: () => <i />,
        bare: true,
        keep: true,
        Body: ({ paneId }) => {
          bodies++;
          useEffect(() => {
            mounts[paneId] = (mounts[paneId] ?? 0) + 1;
          }, [paneId]);
          return <i data-pane={paneId} />;
        },
      },
    ],
  },
]);

const { default: Canvas } = await import("./Canvas");

const stack = (panes: number[]): Node => ({ stack: { panes, active: panes[0]! } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
// Split 11 (row, line 12) holds split 10 (col, line 10) on its left, so preorder is 11, 10 and id order 10, 11.
const tree = (): LayoutNode => ({
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: 1, root: split(11, "row", 12, split(10, "col", 10, stack([1]), stack([2])), stack([3])) } },
  panes: [1, 2, 3].map((paneId) => ({ paneId, kind: "chart" })),
});

// 40 px a line across, 20 down.
const realRect = Element.prototype.getBoundingClientRect;
const realFetch = globalThis.fetch;
let posts: { path: string; body: unknown }[] = [];
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeAll(() => {
  Element.prototype.getBoundingClientRect = function () {
    return this.matches(".grid") ? ({ x: 0, y: 0, left: 0, top: 0, width: 960, height: 480, right: 960, bottom: 480 } as DOMRect) : realRect.call(this);
  };
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    posts.push({ path: String(url).replace("/verb/", ""), body: JSON.parse(String(init.body)) });
    return Promise.resolve(new Response(JSON.stringify({ node: "desk/d/layout" }), { status: 200 }));
  }) as typeof fetch;
});
afterAll(() => {
  Element.prototype.getBoundingClientRect = realRect;
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  posts = [];
  for (const k of Object.keys(mounts)) delete mounts[Number(k)];
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  queryClient.clear();
});

async function draw(node: LayoutNode, maximized = false) {
  queryClient.setQueryData(["read", "desk/d/layout"], node);
  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <Canvas deskId="d" maximized={maximized} onMaximize={null} />
      </QueryClientProvider>,
    );
  });
}

const sashOf = (id: number) => {
  const el = host.querySelector(`[data-eid="split.${id}"]`) as HTMLElement;
  el.setPointerCapture = () => {};
  el.releasePointerCapture = () => {};
  el.hasPointerCapture = () => true;
  return el;
};
const pane = (id: number) => host.querySelector(`section.pane[data-pane-id="${id}"]`) as HTMLElement;
const pointer = (type: string, init: Record<string, number>) => Object.assign(new Event(type, { bubbles: true, cancelable: true }), { button: 0, pointerId: 1, ...init });
const press = (el: HTMLElement, x: number, y = 0) => act(async () => void el.dispatchEvent(pointer("pointerdown", { clientX: x, clientY: y })));
const move = (el: HTMLElement, x: number, y = 0) => act(async () => void el.dispatchEvent(pointer("pointermove", { clientX: x, clientY: y })));
const release = (el: HTMLElement) => act(async () => void el.dispatchEvent(new Event("lostpointercapture", { bubbles: true })));
const key = (el: HTMLElement, k: string, shiftKey = false) => act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key: k, shiftKey, bubbles: true, cancelable: true })));

test("a sash per split follows the panes in split-id order, keyed in the gap at the line, and the maximized canvas has none", async () => {
  await draw(tree());
  const grid = host.querySelector('[data-eid="grid"]')!;
  expect([...grid.children].map((el) => el.getAttribute("data-pane-id") ?? el.getAttribute("data-eid") ?? el.className)).toEqual(["1", "2", "3", "split.10", "split.11", "drop"]);
  const col = sashOf(11);
  expect(col.getAttribute("aria-orientation")).toBe("vertical");
  expect(col.style.left).toBe("calc(50% - calc(var(--frame-gap) + 8px) / 2)");
  expect(col.style.height).toBe("100%");
  const row = sashOf(10);
  expect(row.getAttribute("aria-orientation")).toBe("horizontal");
  expect(row.style.top).toBe(`calc(${(10 / 24) * 100}% - calc(var(--frame-gap) + 8px) / 2)`);
  expect(row.style.width).toBe(`${(12 / 24) * 100}%`);

  await draw(tree(), true);
  expect(host.querySelector('[role="separator"]')).toBeNull();
});

test("a drag moves the line live without posting, never remounts a pane, and posts one resize at the clamped line on release", async () => {
  await draw(tree());
  const grid = host.querySelector('[data-eid="grid"]')!;
  const records: MutationRecord[] = [];
  const observer = new MutationObserver((list) => records.push(...list));
  observer.observe(grid, { childList: true });
  const pane3 = pane(3);
  const sash = sashOf(11);

  await press(sash, 480);
  await move(sash, 360);
  expect(pane3.style.left).toBe("calc(37.5% + var(--frame-gap) / 2)");
  expect(posts).toEqual([]);
  await release(sash);
  expect(posts).toEqual([{ path: "desk/d/layout/resize", body: { split: 11, at: 9 } }]);
  expect(pane3.style.left).toBe("calc(37.5% + var(--frame-gap) / 2)");

  // Pulled past the neighbour's 3-line floor: the line the kernel's clamp holds.
  posts = [];
  await press(sash, 360);
  await move(sash, -4000);
  expect(pane3.style.left).toBe("calc(12.5% + var(--frame-gap) / 2)");
  await release(sash);
  expect(posts).toEqual([{ path: "desk/d/layout/resize", body: { split: 11, at: 3 } }]);

  records.push(...observer.takeRecords());
  expect(records).toEqual([]);
  expect(pane(3)).toBe(pane3);
  expect(mounts).toEqual({ 1: 1, 2: 1, 3: 1 });
  observer.disconnect();
});

test("a drag draws the pointer's own pixel, a hundred moves draw no pane's body, and the release snaps to the kernel's line", async () => {
  await draw(tree());
  const sash = sashOf(11);
  await press(sash, 480);
  bodies = 0;
  for (let x = 479; x >= 380; x--) await move(sash, x);
  await move(sash, 365);
  expect(bodies).toBe(0);
  const at = `${(365 / 960) * 100}%`;
  expect(pane(3).style.left).toBe(`calc(${at} + var(--frame-gap) / 2)`);
  expect(sash.style.left).toBe(`calc(${at} - calc(var(--frame-gap) + 8px) / 2)`);
  await release(sash);
  expect(posts).toEqual([{ path: "desk/d/layout/resize", body: { split: 11, at: 9 } }]);
  expect(pane(3).style.left).toBe("calc(37.5% + var(--frame-gap) / 2)");
});

test("Escape cancels a drag to the read's line and a release where it began posts nothing", async () => {
  await draw(tree());
  const sash = sashOf(11);
  await press(sash, 480);
  await move(sash, 360);
  await key(sash, "Escape");
  expect(pane(3).style.left).toBe("calc(50% + var(--frame-gap) / 2)");
  expect(posts).toEqual([]);

  await press(sash, 480);
  await move(sash, 400);
  await move(sash, 480);
  await release(sash);
  expect(posts).toEqual([]);
});

test("an arrow steps one line and posts it, Shift no more; a double-click, Enter or Space evens the split at its midpoint", async () => {
  await draw(tree());
  const sash = sashOf(11);
  await key(sash, "ArrowRight");
  expect(posts).toEqual([{ path: "desk/d/layout/resize", body: { split: 11, at: 13 } }]);
  await key(sash, "ArrowLeft", true);
  expect(posts.at(-1)).toEqual({ path: "desk/d/layout/resize", body: { split: 11, at: 12 } });
  expect(posts.length).toBe(2);

  const row = sashOf(10);
  await key(row, "ArrowDown");
  expect(posts.at(-1)).toEqual({ path: "desk/d/layout/resize", body: { split: 10, at: 11 } });

  posts = [];
  await act(async () => void row.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  expect(posts).toEqual([{ path: "desk/d/layout/resize", body: { split: 10, at: 12 } }]);
  await key(sash, "ArrowRight");
  await key(sash, "Enter");
  expect(posts.at(-1)).toEqual({ path: "desk/d/layout/resize", body: { split: 11, at: 12 } });
  // Even already: nothing to post.
  posts = [];
  await key(sash, " ");
  expect(posts).toEqual([]);
});

test("a double click evens a split at the middle of its own extent, not of the room its lines may move in", async () => {
  // Columns 0-6 | 6-14 | 14-24: the outer split's lines may move 9 to 21, its own extent is 0 to 24.
  await draw({ ...tree(), layout: { kind: "tree", value: { focused: 1, root: split(11, "row", 14, split(10, "row", 6, stack([1]), stack([2])), stack([3])) } } });
  const dbl = (el: HTMLElement) => act(async () => void el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  await dbl(sashOf(11));
  expect(posts.at(-1)).toEqual({ path: "desk/d/layout/resize", body: { split: 11, at: 12 } });
  // The inner split's extent is now 0 to 12; its middle, 6, is where it stands: nothing to post.
  posts = [];
  await dbl(sashOf(10));
  expect(posts).toEqual([]);
});
