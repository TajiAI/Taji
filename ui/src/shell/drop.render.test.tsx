// A pane dragged by its head, its title or a tab: past 4px `.drop` shows the zone and a ghost follows, release posts one move_pane, Escape or a release off every zone posts nothing and no pane mounts or unmounts; held on a layout's tab it picks that layout; ⌥ + an arrow on a head is the Move row.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, beforeEach, expect, jest, test } from "bun:test";
import type { Dir, LayoutNode, Node } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");

register([
  {
    id: "drop-stub",
    panes: [
      { kind: "chart", label: "Chart", Icon: () => <i />, bare: true, keep: true, Body: ({ paneId }) => <i data-pane={paneId} /> },
      { kind: "watchlist", label: "Watchlist", Icon: () => <i />, Body: ({ paneId }) => <i data-pane={paneId} /> },
      { kind: "ladder", label: "Ladder", Icon: () => <i />, Body: ({ paneId }) => <i data-pane={paneId} /> },
    ],
  },
]);
const { default: Canvas } = await import("./Canvas");
const { HOLD_MS } = await import("./dragPane");

const stack = (panes: number[], active = panes[0]!): Node => ({ stack: { panes, active } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
// The chart left (x 0-12), a ladder top right (y 0-12), the watchlist and a ladder as tabs bottom right.
const desk = (): LayoutNode => ({
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), split(11, "col", 12, stack([2]), stack([3, 4], 3))) } },
  panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "ladder" }, { paneId: 3, kind: "watchlist" }, { paneId: 4, kind: "ladder" }],
});

// 40 px a line across, 20 down: the head is 1.4 lines.
const realRect = Element.prototype.getBoundingClientRect;
const realFetch = globalThis.fetch;
let posts: { path: string; body: unknown }[] = [];
let moveStatus = 200;
let moveBody: unknown = { node: "desk/d/layout" };
/** The reads out: a test that needs one answered answers it. */
let reads: { path: string; answer: (response: Response) => void }[] = [];
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeAll(() => {
  Element.prototype.getBoundingClientRect = function () {
    if (this.matches('[data-eid="toolbar.layouts.2"]')) return { x: 1000, y: 0, left: 1000, top: 0, width: 100, height: 30, right: 1100, bottom: 30 } as DOMRect;
    return this.matches(".grid") ? ({ x: 0, y: 0, left: 0, top: 0, width: 960, height: 480, right: 960, bottom: 480 } as DOMRect) : realRect.call(this);
  };
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>((answer) => void reads.push({ path: String(url).replace("/read/", ""), answer }));
    const path = String(url).replace("/verb/", "");
    posts.push({ path, body: JSON.parse(String(init.body)) });
    const isMove = path.endsWith("/move_pane");
    return Promise.resolve(new Response(JSON.stringify(isMove ? moveBody : { node: "desk/d/layout" }), { status: isMove ? moveStatus : 200 }));
  }) as typeof fetch;
});
afterAll(() => {
  Element.prototype.getBoundingClientRect = realRect;
  globalThis.fetch = realFetch;
});
beforeEach(async () => {
  posts = [];
  reads = [];
  moveStatus = 200;
  moveBody = { node: "desk/d/layout" };
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  queryClient.setQueryData(["read", "desk/d/layout"], desk());
  await act(async () => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <Canvas deskId="d" maximized={false} onMaximize={null} />
      </QueryClientProvider>,
    );
  });
  const grid = host.querySelector(".grid") as HTMLElement;
  grid.setPointerCapture = () => {};
  grid.releasePointerCapture = () => {};
  grid.hasPointerCapture = () => true;
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  queryClient.clear();
});

const grid = () => host.querySelector(".grid") as HTMLElement;
const dropEl = () => host.querySelector(".drop") as HTMLElement;
const ghost = () => document.querySelector(".drop-ghost");
const headOf = (id: number) => host.querySelector(`section.pane[data-pane-id="${id}"] [data-eid="pane.head"]`) as HTMLElement;
const tabOf = (id: number) => host.querySelector(`[data-eid="pane.tab"][data-pane="${id}"]`) as HTMLElement;
const pointer = (type: string, x: number, y: number) => Object.assign(new Event(type, { bubbles: true, cancelable: true }), { button: 0, pointerId: 1, clientX: x, clientY: y });
const fire = (el: Element, event: Event) => act(async () => void el.dispatchEvent(event));
const press = (el: Element, x: number, y: number) => fire(el, pointer("pointerdown", x, y));
const move = (x: number, y: number) => fire(grid(), pointer("pointermove", x, y));
const release = (x: number, y: number) => fire(grid(), pointer("pointerup", x, y));
const escape = () => fire(document.body, new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
// A press also focuses its pane (`focus_pane`); what a drag adds is its move_pane.
const moves = () => posts.filter((post) => post.path.endsWith("/move_pane"));
// A post is on the wire when its drop returns: a turn lets the answer land, and a post that should not be made show.
const settle = () => act(async () => void (await new Promise((wake) => setTimeout(wake, 0))));

// Over the chart (pane 1, 480 x 480 px): the tab band, the left and right thirds, and the top and bottom of the middle.
const gap = "var(--frame-gap)";
const ZONES = [
  { zone: "tab", at: [200, 10], style: { left: `calc(0% + ${gap} / 2)`, top: `calc(0% + ${gap} / 2)`, width: `calc(50% - ${gap})`, height: "28px" } },
  { zone: "left", at: [40, 200], style: { left: `calc(0% + ${gap} / 2)`, top: `calc(0% + ${gap} / 2)`, width: `calc(25% - ${gap})`, height: `calc(100% - ${gap})` } },
  { zone: "right", at: [440, 200], style: { left: `calc(25% + ${gap} / 2)`, top: `calc(0% + ${gap} / 2)`, width: `calc(25% - ${gap})`, height: `calc(100% - ${gap})` } },
  { zone: "above", at: [240, 100], style: { left: `calc(0% + ${gap} / 2)`, top: `calc(0% + ${gap} / 2)`, width: `calc(50% - ${gap})`, height: `calc(50% - ${gap})` } },
  { zone: "below", at: [240, 300], style: { left: `calc(0% + ${gap} / 2)`, top: `calc(50% + ${gap} / 2)`, width: `calc(50% - ${gap})`, height: `calc(50% - ${gap})` } },
] as const;

test("past 4px a ghost follows and .drop sits on each zone's rectangle; under 4px nothing shows", async () => {
  await press(headOf(2), 600, 100);
  await move(603, 102);
  expect(ghost()).toBeNull();
  expect(dropEl().hidden).toBe(true);
  for (const { zone, at, style } of ZONES) {
    await move(at[0], at[1]);
    expect(ghost()?.textContent).toBe("Ladder");
    expect(dropEl().hidden).toBe(false);
    expect({ zone, ...Object.fromEntries(Object.keys(style).map((k) => [k, dropEl().style[k as "left"]])) }).toEqual({ zone, ...style });
  }
  await release(240, 300);
});

test("release posts one move_pane: right of the target's active pane, and a tab in it", async () => {
  await press(headOf(2), 600, 100);
  await move(440, 200);
  await release(440, 200);
  await settle();
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 2, position: "right", anchor_pane_id: 1 } }]);
  expect(ghost()).toBeNull();

  posts = [];
  await press(tabOf(4), 800, 260);
  await move(200, 10);
  await release(200, 10);
  await settle();
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 4, position: "tab", anchor_pane_id: 1 } }]);
});

test("a dropped pane's preview stays through its post and the reread until the layout lands, never cleared by a press after it", async () => {
  await press(headOf(2), 600, 100);
  await move(440, 200);
  await release(440, 200);
  const at = `calc(25% + ${gap} / 2)`;
  expect([dropEl().hidden, dropEl().style.left]).toEqual([false, at]);
  await settle();
  expect(moves().length).toBe(1);
  await press(headOf(1), 100, 10);
  await release(100, 10);
  expect([dropEl().hidden, dropEl().style.left]).toEqual([false, at]);
  await act(async () => {
    for (const read of reads.filter((one) => one.path === "desk/d/layout")) read.answer(new Response(JSON.stringify(desk())));
  });
  await until(() => dropEl().hidden === true);
  expect(dropEl().hidden).toBe(true);
});

test("a refused drop's preview goes with the refusal", async () => {
  moveStatus = 409;
  moveBody = { error: "no_room", reason: "a pane there would sit under its least size" };
  await press(headOf(2), 600, 100);
  await move(440, 200);
  await release(440, 200);
  await until(() => dropEl().hidden === true);
  expect(dropEl().hidden).toBe(true);
});

test("Escape, a release off every pane, and a pane's own stack post nothing", async () => {
  await press(headOf(2), 600, 100);
  await move(440, 200);
  expect(dropEl().hidden).toBe(false);
  await escape();
  expect(ghost()).toBeNull();
  expect(dropEl().hidden).toBe(true);
  await release(440, 200);

  await press(headOf(2), 600, 100);
  await move(1500, 200);
  expect(dropEl().hidden).toBe(true);
  await release(1500, 200);

  // Alone in its stack: no zone over itself.
  await press(headOf(2), 600, 100);
  await move(700, 100);
  expect(dropEl().hidden).toBe(true);
  await release(700, 100);

  // One of two tabs: its stack's side zones apply, its head does not.
  await press(tabOf(4), 800, 260);
  await move(800, 10 + 240);
  expect(dropEl().hidden).toBe(true);
  await move(920, 400);
  expect(dropEl().style.left).toBe(`calc(75% + ${gap} / 2)`);
  await release(920, 400);
  await settle();
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 4, position: "right", anchor_pane_id: 3 } }]);
});

test("a drag adds and removes no child of .grid, and every pane is the element it was", async () => {
  const before = [...grid().children];
  const seen: MutationRecord[] = [];
  const observer = new MutationObserver((list) => seen.push(...list));
  observer.observe(grid(), { childList: true });
  await press(headOf(2), 600, 100);
  for (const { at } of ZONES) await move(at[0], at[1]);
  await release(240, 300);
  await settle();
  seen.push(...observer.takeRecords());
  observer.disconnect();
  expect(seen).toEqual([]);
  expect([...grid().children]).toEqual(before);
});

test("a press on a control of the head is the control's, not a drag", async () => {
  await press(host.querySelector('section.pane[data-pane-id="1"] [data-eid="pane.close"]')!, 100, 10);
  await move(300, 300);
  expect(ghost()).toBeNull();
});

test("⌥ + ArrowRight on a head or a tab is the Move right row's post, and none at an edge", async () => {
  const key = (el: Element, k: string) => fire(el, new KeyboardEvent("keydown", { key: k, altKey: true, bubbles: true, cancelable: true }));
  await key(headOf(1), "ArrowRight");
  await settle();
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 1, position: "right", anchor_pane_id: 2 } }]);

  posts = [];
  await key(tabOf(4), "ArrowLeft");
  await settle();
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 4, position: "left", anchor_pane_id: 1 } }]);

  posts = [];
  await key(headOf(1), "ArrowLeft");
  await key(headOf(1), "ArrowUp");
  await fire(headOf(1), new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true }));
  await settle();
  expect(moves()).toEqual([]);
});

test("two columns: dragging A onto B's right third previews 12-24 (after A leaves), not 18-24", async () => {
  queryClient.setQueryData(["read", "desk/d/layout"], {
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } },
    panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "ladder" }],
  });
  await settle();

  await press(headOf(1), 200, 10);
  await move(880, 200);
  expect(dropEl().hidden).toBe(false);
  expect(dropEl().style.left).toBe(`calc(50% + ${gap} / 2)`);
  expect(dropEl().style.width).toBe(`calc(50% - ${gap})`);
  await escape();
});

test("a refused drag move (409) shows the kernel's sentence, not its code, on the dragged pane's head and clears on a 200 action", async () => {
  moveStatus = 409;
  moveBody = { error: "no_room", reason: "a pane there would sit under its least size" };

  await press(headOf(2), 600, 100);
  await move(440, 200);
  await release(440, 200);

  const said = () => host.querySelector('section.pane[data-pane-id="2"] .ph-said')?.textContent ?? null;
  await until(() => said() !== null);
  expect(said()).toBe("A pane there would sit under its least size");

  moveStatus = 200;
  moveBody = { node: "desk/d/layout" };
  await press(headOf(2), 600, 100);
  await move(440, 200);
  await release(440, 200);
  await settle();
  expect(said()).toBeNull();
});

test("a single pane's title is a handle: a press on it drags the pane as a tab does", async () => {
  await press(host.querySelector('section.pane[data-pane-id="2"] [data-eid="pane.kind"]')!, 600, 100);
  await move(440, 200);
  await release(440, 200);
  await settle();
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 2, position: "right", anchor_pane_id: 1 } }]);
});

test("a chart's head drags by its free area: a press beside its tools moves the pane", async () => {
  await press(headOf(1).querySelector('[data-eid="pane.tools"]')!, 100, 10);
  await move(900, 100);
  await release(900, 100);
  await settle();
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 1, position: "right", anchor_pane_id: 2 } }]);
});

test("a drop on another layout's tab is move_pane {layout} with no anchor, and a drop on the layout the pane is in posts nothing", async () => {
  const bar = document.body.appendChild(document.createElement("div"));
  bar.dataset.eid = "toolbar.layouts";
  bar.innerHTML = '<button role="tab" data-eid="toolbar.layouts.2"></button><button role="tab" data-eid="toolbar.layouts.1"></button>';
  queryClient.setQueryData(["read", "desk/d/layouts"], [
    { id: 1, name: "One", active: true, symbol: null, timeframe: null, panes: [1, 2, 3, 4] },
    { id: 2, name: "Two", active: false, symbol: null, timeframe: null, panes: [7] },
  ]);
  await settle();
  const [two, one] = [...bar.children] as HTMLElement[];
  one.getBoundingClientRect = () => ({ x: 1200, y: 0, left: 1200, top: 0, width: 100, height: 30, right: 1300, bottom: 30 }) as DOMRect;

  await press(tabOf(3), 800, 260);
  await move(1050, 15);
  expect(two.hasAttribute("data-drag-over")).toBe(true);
  expect(dropEl().hidden).toBe(true);
  await release(1050, 15);
  await settle();
  expect(two.hasAttribute("data-drag-over")).toBe(false);
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 3, position: "right", layout: 2 } }]);

  posts = [];
  await press(tabOf(3), 800, 260);
  await move(1250, 15);
  await release(1250, 15);
  await settle();
  expect(moves()).toEqual([]);
  bar.remove();
});

test("held 500 ms on another layout's tab it is picked once; a drop on that tab or in its canvas is then the one move_pane naming it, and Escape posts none", async () => {
  const bar = document.body.appendChild(document.createElement("div"));
  bar.dataset.eid = "toolbar.layouts";
  bar.innerHTML = '<button role="tab" data-eid="toolbar.layouts.2"></button>';
  queryClient.setQueryData(["read", "desk/d/layouts"], [
    { id: 1, name: "One", active: true, symbol: null, timeframe: null, panes: [1, 2, 3, 4] },
    { id: 2, name: "Two", active: false, symbol: null, timeframe: null, panes: [7] },
  ]);
  await settle();
  const picks = () => posts.filter((post) => post.path.endsWith("/layouts/pick"));
  const rows = () =>
    queryClient.setQueryData(["read", "desk/d/layouts"], [
      { id: 1, name: "One", active: true, symbol: null, timeframe: null, panes: [1, 2, 3, 4] },
      { id: 2, name: "Two", active: false, symbol: null, timeframe: null, panes: [7] },
    ]);
  // The tab's hold timer on a fake clock: not picked a tick short of HOLD_MS, picked at it.
  const held = async () => {
    jest.useFakeTimers();
    try {
      await move(1050, 15);
      await act(async () => jest.advanceTimersByTime(HOLD_MS - 1));
      expect(picks()).toEqual([]);
      await act(async () => jest.advanceTimersByTime(1));
      // Bun's real clock stays stuck while a fake timer is pending.
      await act(async () => jest.runOnlyPendingTimers());
    } finally {
      jest.useRealTimers();
    }
    // The pick's answer redraws the canvas: inside act, not after it.
    await until(() => picks().length === 1);
  };

  // Released on the held tab.
  await press(headOf(2), 600, 100);
  await held();
  await new Promise((wake) => setTimeout(wake, 0));
  expect(picks()).toEqual([{ path: "desk/d/layouts/pick", body: { id: 2 } }]);
  await release(1050, 15);
  await new Promise((wake) => setTimeout(wake, 0));
  await settle();
  expect(picks().length).toBe(1);
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 2, position: "right", layout: 2 } }]);

  // Moved on into the canvas: the kernel's answer is layout 2, one chart, under the drag.
  posts = [];
  rows();
  await settle();
  await press(headOf(2), 600, 100);
  await held();
  queryClient.setQueryData(["read", "desk/d/layout"], { ...desk(), panes: [{ paneId: 7, kind: "chart" }], layout: { kind: "tree", value: { focused: 7, root: stack([7]) } } });
  await settle();
  await move(480, 400);
  await release(480, 400);
  await settle();
  expect(picks().length).toBe(1);
  expect(moves()).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 2, position: "below", anchor_pane_id: 7, layout: 2 } }]);

  // Escape after a hold leaves the pane where it was.
  posts = [];
  rows();
  queryClient.setQueryData(["read", "desk/d/layout"], desk());
  await settle();
  await press(headOf(2), 600, 100);
  await held();
  await escape();
  await release(1050, 15);
  await settle();
  expect(moves()).toEqual([]);
  bar.remove();
});
