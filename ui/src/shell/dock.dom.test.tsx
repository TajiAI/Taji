// The dock in a DOM: the registered pins, then the kinds held and not pinned; a dot for a kind in the canvas, a ring for
// the popup's; a click is `openKind` (the popup of the kind closes, a placed kind is focused, any other opens as the
// popup after the popup of another kind closes); All panes opens the gallery.
import { answered, registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, test } from "bun:test";

registerDom("http://localhost/app/");
const asked: string[] = [];
const posted: { path: string; body: unknown }[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  const path = String(url);
  if (!path.startsWith("/verb/")) {
    const body = READS[path.replace("/read/", "")];
    return new Response(JSON.stringify(body ?? { error: "not_found" }), { status: body === undefined ? 404 : 200 });
  }
  posted.push({ path: path.replace("/verb/desk/d1/layout/", ""), body: init?.body ? JSON.parse(String(init.body)) : null });
  return new Response("{}", { status: 200 });
}) as unknown as typeof fetch;

const stack = (id: number) => ({ stack: { panes: [id], active: id } });
const LAYOUT = {
  popup: null as number | null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: 1, root: { split: { id: 9, dir: "row", at: 12, a: stack(1), b: stack(3) } } } },
  panes: [{ paneId: 1, kind: "chart" }, { paneId: 3, kind: "watchlist" }],
};
const READS: Record<string, unknown> = { "desk/d1/layout": LAYOUT, plugins: [] };

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");
const Icon = () => createElement("i");
const Body = () => null;
register([{ id: "dock-stub", panes: ["chart", "watchlist", "ladder", "agent", "solo.hello"].map((kind) => ({ kind, label: kind, Icon, Body })) }]);
const { default: Dock } = await import("./Dock");
const { openKind } = await import("./layout");
const { keep } = await import("@taji/plugin");

let root: ReturnType<typeof createRoot> | null = null;
const settle = () => answered(queryClient);
const withPopup = async (kind: string) => {
  await act(async () => {
    queryClient.setQueryData(["read", "desk/d1/layout"], { ...LAYOUT, popup: 4, panes: [...LAYOUT.panes, { paneId: 4, kind }] });
    await new Promise((done) => setTimeout(done, 0));
  });
  posted.length = 0;
};
beforeEach(async () => {
  await act(async () => {
    for (const key of ["taji.dock.pins", "taji.dock.hide", "taji.dock.edge", "taji.dock.size", "taji.agent"]) keep(key, null);
  });
  queryClient.clear();
  document.body.innerHTML = "";
  posted.length = 0;
  asked.length = 0;
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Dock, { deskId: "d1", onAgent: () => void asked.push("agent") }))));
  await settle();
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const apps = (group: string) => [...(find(group)?.querySelectorAll<HTMLElement>(".dock-app") ?? [])].map((app) => app.dataset.eid);

test("a vertical toolbar: the registered pins (book has no plugin), no open group while every held kind is pinned, All panes last", () => {
  expect(find("dock")!.getAttribute("role")).toBe("toolbar");
  expect(find("dock")!.getAttribute("aria-orientation")).toBe("vertical");
  expect(apps("dock.pins")).toEqual(["dock.app.chart", "dock.app.watchlist"]);
  expect(find("dock.open")).toBeNull();
  expect([...find("dock")!.querySelectorAll(".dock-app")].at(-1)!.getAttribute("data-eid")).toBe("dock.library");
  expect(["chart", "watchlist"].map((kind) => find(`dock.app.${kind}`)!.querySelector(".dock-dot") !== null)).toEqual([true, true]);
});

test("the popup's kind, not pinned, joins the open group, ringed and without a dot; its click closes it", async () => {
  await withPopup("ladder");
  expect(apps("dock.open")).toEqual(["dock.app.ladder"]);
  expect(find("dock.app.ladder")!.hasAttribute("data-popup")).toBe(true);
  expect(find("dock.app.ladder")!.querySelector(".dock-dot")).toBeNull();
  expect(find("dock.app.ladder")!.getAttribute("aria-label")).toBe("ladder, open as the popup");
  await act(async () => find("dock.app.ladder")!.click());
  await settle();
  expect(posted).toEqual([{ path: "close_pane", body: { pane_id: 4 } }]);
});

test("a placed kind's click asks the kernel's popup, which focuses it, leaving the popup of another kind open", async () => {
  await withPopup("ladder");
  await act(async () => find("dock.app.chart")!.click());
  await settle();
  expect(posted).toEqual([{ path: "popup", body: { kind: "chart" } }]);
});

test("a kind neither placed nor the popup: the popup of another kind closes first, then it opens as the popup", async () => {
  await withPopup("ladder");
  await act(async () => void (await openKind("d1", "solo.hello", queryClient.getQueryData(["read", "desk/d1/layout"]))));
  await settle();
  expect(posted).toEqual([
    { path: "close_pane", body: { pane_id: 4 } },
    { path: "popup", body: { kind: "solo.hello" } },
  ]);
});

const withAgent = async (extra: Record<string, unknown>) => {
  await act(async () => {
    queryClient.setQueryData(["read", "desk/d1/layout"], { ...LAYOUT, ...extra });
    await new Promise((done) => setTimeout(done, 0));
  });
  posted.length = 0;
};

test("the Agent app with no agent pane drawn hands its click to the float's toggle, posting nothing; its ring follows the float", async () => {
  await act(async () => keep("taji.dock.pins", ["chart", "watchlist", "agent"]));
  posted.length = 0;
  await act(async () => find("dock.app.agent")!.click());
  await act(async () => find("dock.app.agent")!.click());
  await settle();
  expect(asked).toEqual(["agent", "agent"]);
  expect(posted).toEqual([]);
  expect(find("dock.app.agent")!.hasAttribute("data-popup")).toBe(false);
  await act(async () => keep("taji.agent", "float"));
  expect(find("dock.app.agent")!.hasAttribute("data-popup")).toBe(true);
  await act(async () => keep("taji.agent", ""));
});

test("with an agent pane drawn, the Agent app's click focuses that pane and leaves the float alone", async () => {
  await withAgent({ panes: [...LAYOUT.panes, { paneId: 5, kind: "agent" }], layout: { kind: "tree", value: { focused: 1, root: { split: { id: 9, dir: "row", at: 12, a: stack(1), b: stack(5) } } } } });
  await act(async () => find("dock.app.agent")!.click());
  await settle();
  expect(posted).toEqual([{ path: "focus_pane", body: { pane_id: 5 } }]);
  expect(asked).toEqual([]);
  await act(async () => keep("taji.agent", "float"));
  expect(find("dock.app.agent")!.hasAttribute("data-popup")).toBe(false);
  await act(async () => keep("taji.agent", ""));
});

test("All panes opens the gallery", async () => {
  await act(async () => find("dock.library")!.click());
  await settle();
  expect(find("gallery")).not.toBeNull();
});

const menuOf = async (kind: string) => {
  await act(async () => void find(`dock.app.${kind}`)!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  await settle();
};

test("an app's menu: Pin to dock or Unpin, Add to canvas, and Close in this layout only for a placed kind", async () => {
  await menuOf("watchlist");
  expect([...find("dock.app.watchlist.menu")!.querySelectorAll('[role="menuitem"]')].map((row) => row.textContent)).toEqual(["Unpin", "Add to canvas", "Close in this layout"]);
  await act(async () => find("dock.app.watchlist.close")!.click());
  await settle();
  expect(posted).toEqual([{ path: "close_pane", body: { pane_id: 3 } }]);
  posted.length = 0;
  await withPopup("ladder");
  await menuOf("ladder");
  expect([...find("dock.app.ladder.menu")!.querySelectorAll('[role="menuitem"]')].map((row) => row.textContent)).toEqual(["Pin to dock", "Add to canvas"]);
  await act(async () => find("dock.app.ladder.add")!.click());
  await settle();
  expect(posted).toEqual([{ path: "add_pane", body: { kind: "ladder" } }]);
});

test("a pin's place is before the first app whose middle lies below the pointer, else the end; pinBefore moves a pin there", async () => {
  const { pinPlace } = await import("./dragPane");
  const { pinBefore, pins } = await import("./layout");
  const apps = [{ kind: "chart", start: 0, size: 36 }, { kind: "watchlist", start: 44, size: 36 }];
  expect([10, 20, 70, 90].map((y) => pinPlace(apps, y))).toEqual(["chart", "watchlist", null, null]);
  await act(async () => void pinBefore("watchlist", "chart"));
  expect(pins()).toEqual(["watchlist", "chart", "book"]);
  await act(async () => void pinBefore("ladder", "book"));
  expect(pins()).toEqual(["watchlist", "chart", "ladder", "book"]);
  await act(async () => void pinBefore("watchlist", null));
  expect(pins()).toEqual(["chart", "ladder", "book", "watchlist"]);
});

const shown = () => find("dock")!.closest(".dock-rail")!.hasAttribute("data-shown");
const wait = (ms: number) => act(async () => void (await new Promise((done) => setTimeout(done, ms))));
/** The hiding's rest and leave timers on a fake clock, so a loaded run cannot pass a window between two checks. */
const timed = (run: (advance: (ms: number) => Promise<void>) => Promise<void>) => async () => {
  jest.useFakeTimers();
  try {
    await run((ms) => act(async () => void jest.advanceTimersByTime(ms)));
  } finally {
    jest.useRealTimers();
  }
};

/** A grid beside the dock: 1000x480 at the page's origin, its `.drop` preview inside. */
function grid() {
  const el = document.body.appendChild(document.createElement("div"));
  el.dataset.eid = "grid";
  el.innerHTML = '<div class="drop" hidden></div>';
  el.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 480);
  el.setPointerCapture = () => {};
  el.hasPointerCapture = () => false;
  return el;
}
const pointer = (type: string, x: number, y: number) => act(() => void dispatchEvent(new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, bubbles: true })));

test("an app dragged onto a pane's left third adds its kind there, the preview on that half while held; the dock leaves 300 ms after", timed(async (wait) => {
  const el = grid();
  await act(async () => void find("dock.app.watchlist")!.dispatchEvent(new PointerEvent("pointerdown", { clientX: 1100, clientY: 300, pointerId: 1, button: 0, bubbles: true })));
  pointer("pointermove", 100, 200);
  expect(el.querySelector<HTMLElement>(".drop")!.hidden).toBe(false);
  await act(async () => void pointer("pointerup", 100, 200));
  expect(shown()).toBe(true);
  await wait(300);
  expect(posted).toEqual([{ path: "add_pane", body: { kind: "watchlist", position: "left", anchor_pane_id: 1 } }]);
  expect(el.querySelector<HTMLElement>(".drop")!.hidden).toBe(true);
  expect(shown()).toBe(false);
  el.remove();
}));

test("an app dragged over the pins lands before the app under it; Escape lands nothing; the dock leaves 300 ms after", timed(async (wait) => {
  const el = grid();
  const dock = find("dock")!;
  dock.getBoundingClientRect = () => new DOMRect(1100, 100, 48, 300);
  find("dock.app.chart")!.getBoundingClientRect = () => new DOMRect(1106, 108, 36, 36);
  find("dock.app.watchlist")!.getBoundingClientRect = () => new DOMRect(1106, 152, 36, 36);
  await act(async () => void find("dock.app.watchlist")!.dispatchEvent(new PointerEvent("pointerdown", { clientX: 1120, clientY: 170, pointerId: 1, button: 0, bubbles: true })));
  pointer("pointermove", 1120, 110);
  expect(document.querySelector(".pin-at")).not.toBeNull();
  await act(async () => void pointer("pointerup", 1120, 110));
  const { pins } = await import("./layout");
  expect(pins()).toEqual(["watchlist", "chart", "book"]);
  expect(document.querySelector(".pin-at")).toBeNull();
  posted.length = 0;
  await act(async () => void find("dock.app.chart")!.dispatchEvent(new PointerEvent("pointerdown", { clientX: 1120, clientY: 120, pointerId: 1, button: 0, bubbles: true })));
  pointer("pointermove", 100, 200);
  act(() => void document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
  pointer("pointerup", 100, 200);
  await wait(300);
  expect(posted).toEqual([]);
  expect(shown()).toBe(false);
  el.remove();
}));

const { askDock } = await import("./Dock");

test("Hiding on by default: the dock is off the edge and inert until ⌘⌥B, which shows it with focus on its first app", async () => {
  expect(shown()).toBe(false);
  expect(find("dock")!.hasAttribute("inert")).toBe(true);
  await act(async () => askDock("focus"));
  await wait(30);
  expect(shown()).toBe(true);
  expect(find("dock")!.hasAttribute("inert")).toBe(false);
  expect((document.activeElement as HTMLElement | null)?.dataset.eid).toBe("dock.app.chart");
});

test("a 150 ms rest in the strip at the canvas's right edge shows it; leaving the strip hides it 300 ms later", timed(async (wait) => {
  find("dock")!.closest(".dock-rail")!.parentElement!.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 600);
  pointer("pointermove", 998, 300);
  await wait(60);
  expect(shown()).toBe(false);
  await wait(120);
  expect(shown()).toBe(true);
  pointer("pointermove", 500, 300);
  await wait(200);
  expect(shown()).toBe(true);
  await wait(150);
  expect(shown()).toBe(false);
}));

test("the hidden dock's tab at its edge shows it on the pointer's arrival, with no rest, and holds it while the pointer stays", timed(async (wait) => {
  find("dock")!.closest(".dock-rail")!.parentElement!.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 600);
  const tab = find("dock.handle")!;
  expect(tab.getAttribute("aria-label")).toBe("Show the dock");
  await act(async () => void tab.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerId: 1 })));
  await wait(10);
  expect(shown()).toBe(true);
  pointer("pointermove", 990, 300);
  await wait(400);
  expect(shown()).toBe(true);
  await act(async () => void tab.dispatchEvent(new PointerEvent("pointerout", { bubbles: true, pointerId: 1 })));
  pointer("pointermove", 500, 300);
  await wait(400);
  expect(shown()).toBe(false);
}));

test("⌥2 clicks the second app; the ground's menu turns Hiding off, the dock then shown in the flow", async () => {
  await act(async () => askDock(2));
  await settle();
  expect(posted).toEqual([{ path: "popup", body: { kind: "watchlist" } }]);
  await act(async () => void find("dock")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  await settle();
  expect(find("dock.menu.hide")!.textContent).toBe("Turn Hiding Off");
  await act(async () => find("dock.menu.hide")!.click());
  await settle();
  expect(find("dock")!.closest(".dock-rail")!.hasAttribute("data-hide")).toBe(false);
  expect(shown()).toBe(true);
});

const kept = async (key: string, value: unknown) => {
  const { keep } = await import("@taji/plugin");
  await act(async () => keep(key, value));
};
const ground = async () => {
  await act(async () => void find("dock")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  await settle();
};

test("the ground's menu: Position on screen and Size radio groups above Hiding; a pick keeps the setting and the rail follows", async () => {
  await ground();
  const menu = find("dock.menu")!;
  expect([...menu.querySelectorAll('[role="menuitemradio"]')].map((row) => row.getAttribute("data-eid"))).toEqual([
    "dock.menu.edge.left", "dock.menu.edge.bottom", "dock.menu.edge.right", "dock.menu.size.small", "dock.menu.size.medium", "dock.menu.size.large",
  ]);
  expect(find("dock.menu.edge.right")!.getAttribute("aria-checked")).toBe("true");
  expect(find("dock.menu.size.medium")!.getAttribute("aria-checked")).toBe("true");
  expect(find("dock.menu.edge.left")!.compareDocumentPosition(find("dock.menu.hide")!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await act(async () => find("dock.menu.edge.bottom")!.click());
  await settle();
  const rail = find("dock")!.closest<HTMLElement>(".dock-rail")!;
  expect(rail.dataset.edge).toBe("bottom");
  expect((await import("@taji/plugin")).setting("taji.dock.edge", "right")).toBe("bottom");
  await ground();
  await act(async () => find("dock.menu.size.large")!.click());
  await settle();
  expect(rail.dataset.size).toBe("large");
});

test("at the bottom the dock is a horizontal toolbar; an unknown edge or size is the default", async () => {
  await kept("taji.dock.edge", "bottom");
  expect(find("dock")!.getAttribute("aria-orientation")).toBe("horizontal");
  expect(find("dock")!.closest<HTMLElement>(".dock-rail")!.dataset.edge).toBe("bottom");
  await kept("taji.dock.edge", "top");
  await kept("taji.dock.size", "huge");
  const rail = find("dock")!.closest<HTMLElement>(".dock-rail")!;
  expect([rail.dataset.edge, rail.dataset.size, find("dock")!.getAttribute("aria-orientation")]).toEqual(["right", "medium", "vertical"]);
});

test("the reveal strip follows the edge: the canvas's foot at the bottom, its left edge (and the frame's gap beyond) at the left", async () => {
  find("dock")!.closest(".dock-rail")!.parentElement!.getBoundingClientRect = () => new DOMRect(100, 0, 1000, 600);
  await kept("taji.dock.edge", "bottom");
  pointer("pointermove", 1200, 598);
  await wait(200);
  expect(shown()).toBe(false);
  pointer("pointermove", 800, 598);
  await wait(200);
  expect(shown()).toBe(true);
  pointer("pointermove", 500, 300);
  await wait(400);
  expect(shown()).toBe(false);
  await kept("taji.dock.edge", "left");
  pointer("pointermove", 50, 300);
  await wait(200);
  expect(shown()).toBe(false);
  pointer("pointermove", 94, 300);
  await wait(200);
  expect(shown()).toBe(true);
});

test("over a bottom dock's pins the line stands down the row, before the app whose middle lies right of the pointer", async () => {
  await kept("taji.dock.edge", "bottom");
  const el = grid();
  find("dock")!.getBoundingClientRect = () => new DOMRect(400, 500, 200, 48);
  find("dock.app.chart")!.getBoundingClientRect = () => new DOMRect(408, 506, 36, 36);
  find("dock.app.watchlist")!.getBoundingClientRect = () => new DOMRect(452, 506, 36, 36);
  await act(async () => void find("dock.app.watchlist")!.dispatchEvent(new PointerEvent("pointerdown", { clientX: 470, clientY: 520, pointerId: 1, button: 0, bubbles: true })));
  pointer("pointermove", 410, 520);
  const line = document.querySelector<HTMLElement>(".pin-at")!;
  expect([line.style.left, line.style.top, line.style.width, line.style.height]).toEqual(["403px", "506px", "2px", "36px"]);
  await act(async () => void pointer("pointerup", 410, 520));
  expect((await import("./layout")).pins()).toEqual(["watchlist", "chart", "book"]);
  el.remove();
});
