// The layout or desk drawn before stays under the shown one, so A, B, A keeps A's canvases: one element each, hidden, inert
// and told it is not shown. What a press brings shows while its verb is still held: a layout seen before, a dock app's frame,
// Maximize. A DOM over a fake kernel whose posts wait for `answer`.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { Dir, LayoutNode, LayoutRow, Node } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const reads: Record<string, unknown> = {};
let asked: string[] = [];
let posts: { path: string; answer: (status: number, body?: unknown) => void }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  const path = String(url).replace(/^\/(read|verb)\//, "");
  if (init?.method === "POST") return new Promise((land) => void posts.push({ path, answer: (status, body = {}) => land(new Response(JSON.stringify(body), { status })) }));
  asked.push(path);
  return path in reads ? Promise.resolve(new Response(JSON.stringify(reads[path]))) : new Promise(() => {});
}) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { keep, usePaneShown } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");
const Icon = () => <i />;
register([
  {
    id: "kept-stub",
    panes: [
      { kind: "chart", label: "Chart", Icon, bare: true, keep: true, Body: ({ paneId, active, onMaximize }) => <canvas data-of={paneId} data-shown={String(usePaneShown())} data-active={String(active)} onDoubleClick={() => onMaximize?.()} /> },
      { kind: "watchlist", label: "Watchlist", Icon, Body: ({ paneId }) => <i data-plain={paneId} /> },
      { kind: "ladder", label: "Ladder", Icon, Body: ({ paneId }) => <i data-plain={paneId} /> },
    ],
  },
]);
const { default: Canvas } = await import("./Canvas");
const { default: Dock } = await import("./Dock");
const { pickLayout } = await import("./LayoutTabs");

const stack = (id: number): Node => ({ stack: { panes: [id], active: id } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
/** A chart `id` beside a watchlist `id + 1`. */
const two = (id: number): LayoutNode => ({
  popup: null,
  chart_pane_id: id,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: id, root: split(id * 10, "row", 12, stack(id), stack(id + 1)) } },
  panes: [{ paneId: id, kind: "chart", symbol: "equity:SPY", timeframe: "D" }, { paneId: id + 1, kind: "watchlist" }],
});
const [A, B, C] = [two(1), two(3), two(5)];
const EMPTY: LayoutNode = { ...A, chart_pane_id: null, layout: { kind: "empty" }, panes: [] };
const rows = (active: number): LayoutRow[] => [[1, 2], [3, 4], [5, 6], []].map((panes, i) => ({ id: i + 1, name: `L${i + 1}`, active: active === i + 1, symbol: null, timeframe: null, panes }));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  for (const key of Object.keys(reads)) delete reads[key];
  asked = [];
  posts = [];
  queryClient.clear();
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

const put = (path: string, data: unknown) => void queryClient.setQueryData(["read", path], data);
/** A turn, so the cache's word reaches the page. */
const turn = () => act(async () => void (await new Promise((wake) => setTimeout(wake, 0))));
let maximized = 0;
async function draw(desk: string, dock = false) {
  await act(async () =>
    root.render(
      <QueryClientProvider client={queryClient}>
        <Canvas deskId={desk} maximized={false} onMaximize={() => void maximized++} />
        {dock && <Dock deskId={desk} onAgent={() => {}} />}
      </QueryClientProvider>,
    ),
  );
}
/** The kernel's layout of desk `d` now `node`, layout `id`. */
async function kernel(node: LayoutNode, id: number, desk = "d") {
  put(`desk/${desk}/layouts`, rows(id));
  put(`desk/${desk}/layout`, node);
  await turn();
}
const canvasOf = (id: number) => host.querySelector<HTMLCanvasElement>(`canvas[data-of="${id}"]`);
const paneOf = (id: number) => host.querySelector<HTMLElement>(`section.pane[data-pane-id="${id}"]`);
const shownPanes = () => [...host.querySelectorAll<HTMLElement>("section.pane:not([inert])")].map((pane) => Number(pane.dataset.paneId));
// Elements are compared as booleans: a failing diff of two would print the whole DOM.
const same = (a: Element | null, b: Element | null) => a !== null && a === b;

test("layouts A, B, A: A's canvas is the one element, hidden, inert and quiet under B; a third layout drops the one before last", async () => {
  await kernel(A, 1);
  await draw("d");
  const first = canvasOf(1);
  await kernel(B, 2);
  expect(shownPanes()).toEqual([3, 4]);
  expect(same(canvasOf(1), first)).toBe(true);
  expect([paneOf(1)!.style.visibility, paneOf(1)!.hasAttribute("inert"), first!.dataset.shown, first!.dataset.active]).toEqual(["hidden", true, "false", "false"]);
  // No `keep`: nothing of it runs while it is away.
  expect(paneOf(2) === null).toBe(true);
  const second = canvasOf(3);
  await kernel(A, 1);
  expect(shownPanes()).toEqual([1, 2]);
  expect([same(canvasOf(1), first), same(canvasOf(3), second)]).toEqual([true, true]);
  expect([first!.dataset.shown, first!.dataset.active, second!.dataset.shown]).toEqual(["true", "true", "false"]);
  await kernel(C, 3);
  expect([same(canvasOf(1), first), canvasOf(3) === null]).toEqual([true, true]);
});

test("A is kept under an empty layout, at its size, and leaves with its layout's removal", async () => {
  await kernel(A, 1);
  await draw("d");
  const first = canvasOf(1);
  const at = paneOf(1)!.style.width;
  await kernel(EMPTY, 4);
  expect(host.querySelector('[data-eid="canvas.empty"]') === null).toBe(false);
  expect([same(canvasOf(1), first), paneOf(1)!.style.width === at, host.querySelector(".grid")!.hasAttribute("data-keeps")]).toEqual([true, true, true]);
  put("desk/d/layouts", rows(4).filter((row) => row.id !== 1));
  await turn();
  expect(canvasOf(1) === null).toBe(true);
});

test("a pane closed is not kept: the layout's last pane goes as it empties", async () => {
  await kernel(A, 1);
  await draw("d");
  put("desk/d/layout", EMPTY);
  await turn();
  expect(canvasOf(1) === null).toBe(true);
});

test("desks A, B, A: A's canvas is the one element, through B's first read, and A is drawn before its own answers again", async () => {
  await kernel(A, 1, "a");
  await draw("a");
  const first = canvasOf(1);
  await draw("b");
  expect(host.querySelector(".grid")!.hasAttribute("data-pending")).toBe(true);
  expect([same(canvasOf(1), first), paneOf(1)!.hasAttribute("inert")]).toEqual([true, true]);
  await kernel(B, 2, "b");
  expect(shownPanes()).toEqual([3, 4]);
  expect(same(canvasOf(1), first)).toBe(true);
  // Its read long gone from the cache, and not answered again.
  queryClient.removeQueries({ queryKey: ["read", "desk/a/layout"] });
  await draw("a");
  expect(shownPanes()).toEqual([1, 2]);
  expect([same(canvasOf(1), first), first!.dataset.shown]).toEqual([true, "true"]);
});

test("on the phone a desk drawn before fronts its focused pane alone until its read answers", async () => {
  const real = window.matchMedia;
  window.matchMedia = ((media: string) => ({ media, matches: media.startsWith("(max-width"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  try {
    await kernel(A, 1, "a");
    await draw("a");
    const first = canvasOf(1);
    await draw("b");
    expect(paneOf(1)!.style.width).toBe("calc(100% - var(--frame-gap))");
    queryClient.removeQueries({ queryKey: ["read", "desk/a/layout"] });
    await draw("a");
    expect(shownPanes()).toEqual([1]);
    expect(same(canvasOf(1), first)).toBe(true);
  } finally {
    window.matchMedia = real;
  }
});

test("a press on a layout seen before draws its grid while the pick is held, its unmounted chart waiting for the answer; a refusal restores the grid", async () => {
  await kernel(C, 3);
  await draw("d");
  await kernel(B, 2);
  await kernel(A, 1);
  // C, seen and not kept.
  await act(async () => void pickLayout("d", 3));
  await until(() => posts.length === 1);
  expect(posts[0]!.path).toBe("desk/d/layouts/pick");
  expect(shownPanes()).toEqual([5, 6]);
  expect(paneOf(5)!.querySelector('[data-eid="pane.head"]') === null).toBe(false);
  expect([canvasOf(5) === null, host.querySelector('[data-plain="6"]') === null]).toEqual([true, false]);
  await act(async () => posts[0]!.answer(200));
  await until(() => canvasOf(5) !== null);

  await act(async () => void pickLayout("d", 1));
  await until(() => posts.length === 2);
  expect(shownPanes()).toEqual([1, 2]);
  await act(async () => posts[1]!.answer(409, { error: "restore", reason: "it did not restore" }));
  await until(() => shownPanes()[0] === 5);
  expect(shownPanes()).toEqual([5, 6]);
});

test("a chart's read refused while its layout was away is asked again when the layout is back", async () => {
  await kernel(A, 1);
  await draw("d");
  await kernel(B, 2);
  const path = "desk/d/chart/1/view";
  queryClient.getQueryCache().build(queryClient, { queryKey: ["read", path], queryFn: () => fetch(`/read/${path}`).then((answer) => answer.json()) }).setState({ status: "error", error: new Error("no such pane") });
  const off = new (await import("@tanstack/react-query")).QueryObserver(queryClient, { queryKey: ["read", path], queryFn: () => fetch(`/read/${path}`).then((answer) => answer.json()), retryOnMount: false }).subscribe(() => {});
  expect(asked.includes(path)).toBe(false);
  await kernel(A, 1);
  expect(asked.includes(path)).toBe(true);
  off();
});

test("Maximize toggles with the press, the focus it posts still held", async () => {
  await kernel({ ...A, layout: { kind: "tree", value: { ...(A.layout as Extract<LayoutNode["layout"], { kind: "tree" }>).value, focused: 2 } } }, 1);
  await draw("d");
  maximized = 0;
  await act(async () => void canvasOf(1)!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  expect(maximized).toBe(1);
  await until(() => posts.length === 1);
  expect(posts[0]!.path).toBe("desk/d/layout/focus_pane");
});

/** The grid at 960 by 480 px, 40 a line across and 20 down, as `run` draws. */
async function sized(run: () => Promise<void>) {
  const real = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function () {
    return this.matches(".grid") ? ({ x: 0, y: 0, left: 0, top: 0, width: 960, height: 480, right: 960, bottom: 480 } as DOMRect) : real.call(this);
  };
  await act(async () => void keep("taji.dock.pins", ["chart", "ladder"]));
  posts = [];
  await run().finally(() => (Element.prototype.getBoundingClientRect = real));
}

test("a dock app's press draws its popup's frame and title at the kept rectangle while its post is held, gone with a refusal", () =>
  sized(async () => {
    const rect = { x: 40, y: 30, w: 300, h: 200 };
    await kernel({ ...A, popup_rect: rect } as LayoutNode, 1);
    await draw("d", true);
    const frame = () => host.querySelector<HTMLElement>('[data-eid="popup.opening"]');
    const press = () => act(async () => document.querySelector<HTMLElement>('[data-eid="dock.app.ladder"]')!.click());
    await press();
    expect(frame()?.textContent).toBe("Ladder");
    expect([frame()!.style.left, frame()!.style.top, frame()!.style.width, frame()!.style.height]).toEqual(["40px", "30px", "300px", "200px"]);
    expect(host.querySelector(".popup-glass") === null).toBe(false);
    expect(posts.map((post) => post.path)).toEqual(["desk/d/layout/popup"]);
    await act(async () => posts[0]!.answer(409, { error: "no_room", reason: "no room" }));
    await until(() => frame() === null);

    await press();
    await until(() => posts.length === 2);
    // The kernel's popup takes the frame's place.
    await kernel({ ...A, popup_rect: rect, popup: 9, panes: [...A.panes, { paneId: 9, kind: "ladder" }] } as LayoutNode, 1);
    expect([frame() === null, paneOf(9)!.style.left]).toEqual([true, "40px"]);
  }));

test("a dock app dropped on a pane keeps its preview while its add is held, and until the layout lands", () =>
  sized(async () => {
    await kernel(A, 1);
    await draw("d", true);
    const grid = host.querySelector<HTMLElement>(".grid")!;
    grid.setPointerCapture = () => {};
    grid.hasPointerCapture = () => false;
    const hidden = () => host.querySelector<HTMLElement>(".drop")!.hidden === true;
    const at = (type: string, on: EventTarget, x: number) => act(async () => void on.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: 200, pointerId: 1, button: 0, bubbles: true })));
    await at("pointerdown", document.querySelector('[data-eid="dock.app.ladder"]')!, 1100);
    await at("pointermove", window, 20);
    await at("pointerup", window, 20);
    expect(posts.map((post) => post.path)).toEqual(["desk/d/layout/add_pane"]);
    expect(hidden()).toBe(false);
    reads["desk/d/layout"] = A;
    await act(async () => posts[0]!.answer(200));
    await until(hidden);
    expect(hidden()).toBe(true);
  }));
