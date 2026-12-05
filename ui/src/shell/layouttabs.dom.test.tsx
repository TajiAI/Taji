// The top bar's layout tabs in a DOM: a tablist of the desk's layouts, a pick on click, a rename in place, a remove that asks
// and is absent on the last layout, Sync switches on the active tab alone, and `+` posting one `layouts/add` with no menu.
import { press, registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { LayoutRow } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const resized: ResizeObserverCallback[] = [];
globalThis.ResizeObserver = class {
  constructor(callback: ResizeObserverCallback) {
    resized.push(callback);
  }
  observe() {}
  disconnect() {}
  unobserve() {}
} as unknown as typeof ResizeObserver;
const posted: { path: string; body: unknown }[] = [];
let reads: Record<string, unknown> = {};
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  const path = String(url);
  if (!path.startsWith("/verb/")) {
    const body = reads[path.replace("/read/", "")];
    return new Response(JSON.stringify(body ?? { error: "not_found" }), { status: body === undefined ? 404 : 200 });
  }
  posted.push({ path, body: init?.body ? JSON.parse(String(init.body)) : null });
  return new Response(JSON.stringify({}), { status: 200 });
}) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { register } = await import("@taji/plugin/host");
const { default: LayoutTabs } = await import("./LayoutTabs");
const { setKeymap } = await import("@taji/kit/shell/keymap");
const { SHORTCUTS } = await import("@taji/kit/shell/shortcuts");
let downloads = 0;
register([{ id: "stub", commands: { "chart.downloadData@1": () => void downloads++ } }]);

const row = (id: number, name: string, active = false): LayoutRow => ({ id, name, active, symbol: "AAPL", timeframe: "D" }) as LayoutRow;
const THREE = [row(1, "Stock trading"), row(2, "Options", true), row(3, "Futures")];

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  posted.length = 0;
  resized.length = 0;
  reads = {};
  downloads = 0;
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

async function mount(rows: LayoutRow[]) {
  reads = { "desk/d1/layout": { sync: { symbol: true, interval: false, crosshair: true, time: false, date_range: false } } };
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Toolbar.Root, null, createElement(LayoutTabs, { deskId: "d1", rows })))));
  await act(async () => void (await new Promise((done) => setTimeout(done, 0))));
}
const find = <T extends Element = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);
const key = async (el: Element, name: string) => act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
const menuOf = async (id: number) => act(async () => void find(`toolbar.layouts.${id}`)!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
const verbs = () => posted.map((one) => one.path.replace("/verb/desk/d1/", ""));

test("one tab per layout in a labelled tablist, the active one selected and the only one in the tab order", async () => {
  await mount(THREE);
  const list = find("toolbar.layouts")!;
  expect([list.getAttribute("role"), list.getAttribute("aria-label")]).toEqual(["tablist", "Layouts"]);
  const tabs = [...list.querySelectorAll('[role="tab"]')];
  expect(tabs.map((tab) => [tab.textContent, tab.getAttribute("aria-selected"), tab.getAttribute("tabindex")])).toEqual([
    ["Stock trading", "false", "-1"],
    ["Options", "true", "0"],
    ["Futures", "false", "-1"],
  ]);
  // A tablist owns only tabs: each tab's ⋯ is hidden from assistive tech, the tab's ArrowDown its way in.
  expect([...list.querySelectorAll("button:not([role='tab'])")].every((one) => one.closest("[aria-hidden='true']"))).toBe(true);
});

test("with a tab's menu open, the tablist holds only tabs and hidden subtrees, and nothing in it owns the popup", async () => {
  await mount(THREE);
  await menuOf(2);
  expect(find("toolbar.layouts.2.actions")).not.toBeNull();
  const list = find("toolbar.layouts")!;
  // Outside a tab or a hidden subtree, only bare layout boxes: no role, no aria, nothing focusable.
  const loose = [...list.querySelectorAll("*")].filter((el) => !el.closest('[role="tab"], [aria-hidden="true"]'));
  const named = (el: Element) => [el.tagName, ...[...el.attributes].map((one) => one.name)].join(" ");
  expect(loose.filter((el) => el.tagName !== "DIV" || el.hasAttribute("role") || el.hasAttribute("tabindex") || [...el.attributes].some((one) => one.name.startsWith("aria-"))).map(named)).toEqual([]);
  expect(list.querySelectorAll("[aria-owns]").length).toBe(0);
});

test("each tab says it has a menu and which key opens it, and the key is a row of the shortcut sheet", async () => {
  await mount(THREE);
  const tabs = [...document.querySelectorAll('[role="tab"]')];
  expect(tabs.map((tab) => [tab.getAttribute("aria-haspopup"), tab.getAttribute("aria-keyshortcuts")])).toEqual(tabs.map(() => ["menu", "ArrowDown"]));
  expect(SHORTCUTS.layoutMenu.keys).toBe("↓");
});

test("ArrowDown on a tab opens its menu, and Escape returns focus to the tab", async () => {
  await mount(THREE);
  const tab = find("toolbar.layouts.2")!;
  await act(async () => tab.focus());
  await key(tab, "ArrowDown");
  expect(find("toolbar.layouts.2.actions")).not.toBeNull();
  await key(document.activeElement ?? document.body, "Escape");
  await act(async () => void (await new Promise((done) => setTimeout(done, 20))));
  expect(document.activeElement).toBe(tab);
});

test("a click on another tab posts layouts/pick; on the active one, nothing", async () => {
  await mount(THREE);
  await press(find("toolbar.layouts.2")!);
  expect(posted).toEqual([]);
  await press(find("toolbar.layouts.3")!);
  expect(posted).toEqual([{ path: "/verb/desk/d1/layouts/pick", body: { id: 3 } }]);
});

test("a double click renames in place: Enter posts layouts/rename, Escape restores the tab, focused, and posts nothing", async () => {
  await mount(THREE);
  await act(async () => void find("toolbar.layouts.3")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  let field = find<HTMLInputElement>("toolbar.layouts.3.field")!;
  expect(field.getAttribute("aria-label")).toBe("Layout name");
  // A tablist owns only tabs: the field is outside it, over the tab it names.
  expect(find("toolbar.layouts")!.contains(field)).toBe(false);
  expect(find("toolbar.layouts.3")!.closest(".lt-tab")!.hasAttribute("data-naming")).toBe(true);
  await key(field, "Escape");
  expect(find("toolbar.layouts.3")!.textContent).toBe("Futures");
  expect(document.activeElement).toBe(find("toolbar.layouts.3"));
  expect(find("toolbar.layouts.3.field")).toBeNull();
  expect(posted).toEqual([]);

  await act(async () => void find("toolbar.layouts.3")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  field = find<HTMLInputElement>("toolbar.layouts.3.field")!;
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  await act(async () => {
    set.call(field, "  Macro ");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await key(field, "Enter");
  expect(posted).toEqual([{ path: "/verb/desk/d1/layouts/rename", body: { id: 3, name: "Macro" } }]);
});

test("Remove is in a tab's menu with another layout beside it, asks first, and is absent on the last layout", async () => {
  await mount(THREE);
  await menuOf(1);
  await press(find("toolbar.layouts.1.remove")!);
  expect(posted).toEqual([]);
  expect(document.body.textContent).toContain("Remove Stock trading?");
  await press(find("toolbar.layouts.1.go")!);
  expect(posted).toEqual([{ path: "/verb/desk/d1/layouts/remove", body: { id: 1 } }]);

  await act(async () => root!.unmount());
  document.body.innerHTML = "";
  await mount([row(1, "Stock trading", true)]);
  await menuOf(1);
  expect(find("toolbar.layouts.1.actions")).not.toBeNull();
  expect(find("toolbar.layouts.1.rename")).not.toBeNull();
  expect(find("toolbar.layouts.1.remove")).toBeNull();
});

test("Duplicate on another tab picks it, then posts layouts/copy", async () => {
  await mount(THREE);
  await menuOf(3);
  await press(find("toolbar.layouts.3.copy")!);
  expect(verbs()).toEqual(["layouts/pick", "layouts/copy"]);
  expect(posted[1]!.body).toEqual({});
});

test("the five Sync switches are on the active tab's menu alone, and one posts layout/set_sync", async () => {
  await mount(THREE);
  await menuOf(1);
  expect(find("toolbar.layouts.1.sync.symbol")).toBeNull();
  await act(async () => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await menuOf(2);
  const switches = [...document.querySelectorAll('[data-eid^="toolbar.layouts.2.sync."]')];
  expect(switches.map((one) => [one.getAttribute("data-eid")!.split(".").at(-1), one.getAttribute("aria-checked")])).toEqual([
    ["symbol", "true"],
    ["interval", "false"],
    ["crosshair", "true"],
    ["time", "false"],
    ["date_range", "false"],
  ]);
  await press(find("toolbar.layouts.2.sync.interval")!);
  expect(posted).toEqual([{ path: "/verb/desk/d1/layout/set_sync", body: { interval: true } }]);
});

test("`+` posts a single layouts/add {} and opens no menu", async () => {
  await mount(THREE);
  await press(find("toolbar.layouts.add")!);
  expect(posted).toEqual([{ path: "/verb/desk/d1/layouts/add", body: {} }]);
  expect(document.querySelector('[role="menu"]')).toBeNull();
});

test("`+`'s hint follows the live keymap with no remount, and is absent once the row is cleared", async () => {
  await mount(THREE);
  const add = find("toolbar.layouts.add")!;
  expect(add.dataset.tipKeys).toBe("⌘ T");
  await act(async () => setKeymap({ newLayout: "⌘ ⇧ J" }));
  expect(find("toolbar.layouts.add")).toBe(add);
  expect(add.dataset.tipKeys).toBe("⌘ ⇧ J");
  await act(async () => setKeymap({ newLayout: null }));
  expect(add.dataset.tipKeys).toBeUndefined();
  await act(async () => setKeymap({}));
  expect(add.dataset.tipKeys).toBe("⌘ T");
});

test("Download chart data runs the command from the active tab's menu and is absent on another tab", async () => {
  await mount(THREE);
  await menuOf(1);
  expect(find("toolbar.layouts.1.download")).toBeNull();
  await act(async () => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await menuOf(2);
  const rows = [...document.querySelectorAll('[data-eid^="toolbar.layouts.2."]')].map((el) => el.getAttribute("data-eid"));
  expect(rows.indexOf("toolbar.layouts.2.download")).toBe(rows.indexOf("toolbar.layouts.2.copy") + 1);
  await press(find("toolbar.layouts.2.download")!);
  expect(downloads).toBe(1);
});

const orders = () => posted.filter((one) => one.path === "/verb/desk/d1/layouts/order").map((one) => (one.body as { ids: number[] }).ids);

test("a tab's menu moves it left or right, the row absent at the end it cannot go, and posts the whole order once", async () => {
  await mount(THREE);
  await menuOf(1);
  expect([find("toolbar.layouts.1.left"), find("toolbar.layouts.1.right")].map((one) => one !== null)).toEqual([false, true]);
  await press(find("toolbar.layouts.1.right")!);
  expect(orders()).toEqual([[2, 1, 3]]);
  await menuOf(3);
  expect([find("toolbar.layouts.3.left"), find("toolbar.layouts.3.right")].map((one) => one !== null)).toEqual([true, false]);
  await press(find("toolbar.layouts.3.left")!);
  expect(orders().at(-1)).toEqual([1, 3, 2]);
});

// A tab is 100px wide in a row from x 0, so a tab's middle is 50, 150 and 250.
const realRect = Element.prototype.getBoundingClientRect;
const box = (x: number, width: number) => ({ x, y: 0, left: x, top: 0, width, height: 30, right: x + width, bottom: 30 }) as DOMRect;
const pointer = (type: string, x: number) => act(async () => void window.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: 0, pointerId: 1, isPrimary: true, bubbles: true })));
async function lift(id: number, x: number) {
  Element.prototype.getBoundingClientRect = function (this: Element) {
    return this.matches(".lt-tab") ? box([...document.querySelectorAll(".lt-tab")].indexOf(this) * 100, 100) : realRect.call(this);
  };
  HTMLElement.prototype.setPointerCapture = () => {};
  HTMLElement.prototype.releasePointerCapture = () => {};
  HTMLElement.prototype.hasPointerCapture = () => false;
  await act(async () => void find(`toolbar.layouts.${id}`)!.dispatchEvent(new PointerEvent("pointerdown", { clientX: x, clientY: 0, pointerId: 1, isPrimary: true, button: 0, bubbles: true })));
}
afterEach(() => void (Element.prototype.getBoundingClientRect = realRect));

test("a tab dragged to a new place shows the line there and the drop posts one order with it moved; Escape posts nothing", async () => {
  await mount(THREE);
  await lift(3, 250);
  await pointer("pointermove", 120);
  const line = find("reorder.line")!;
  expect([line.getAttribute("data-axis"), line.style.left]).toEqual(["x", "100px"]);
  await pointer("pointerup", 120);
  expect(find("reorder.line")).toBeNull();
  expect(orders()).toEqual([[1, 3, 2]]);

  await lift(1, 50);
  await pointer("pointermove", 260);
  await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await pointer("pointerup", 260);
  expect(orders()).toEqual([[1, 3, 2]]);
});

test("tabs that outrun the strip scroll in whole tabs, a chevron at each end where more lies past it", async () => {
  await mount(THREE);
  const list = find("toolbar.layouts")!;
  const at = (el: Element, props: Record<string, number>) => Object.entries(props).forEach(([name, value]) => Object.defineProperty(el, name, { value, configurable: true }));
  // Three 90px tabs in a 150px strip.
  at(list, { clientWidth: 150, scrollWidth: 270 });
  list.querySelectorAll(".lt-tab").forEach((tab, i) => at(tab, { offsetLeft: i * 90, offsetWidth: 90 }));
  const scrolled = (to: number) => act(async () => (list.scrollLeft = to, void list.dispatchEvent(new Event("scroll"))));
  const chevrons = () => [find("toolbar.layouts.before") !== null, find("toolbar.layouts.after") !== null];

  await scrolled(0);
  expect(chevrons()).toEqual([false, true]);
  await press(find("toolbar.layouts.after")!);
  expect(list.scrollLeft).toBe(90);
  await scrolled(90);
  expect(chevrons()).toEqual([true, true]);
  expect(list.hasAttribute("data-cut")).toBe(false);
  await press(find("toolbar.layouts.after")!);
  expect(list.scrollLeft).toBe(180);
  await scrolled(120);
  await press(find("toolbar.layouts.before")!);
  expect(list.scrollLeft).toBe(90);
  await scrolled(0);
  expect(chevrons()).toEqual([false, true]);
  // At the strip's end, short of the last tab's start: no chevron after, and the cut tab before fades.
  await scrolled(120);
  expect(chevrons()).toEqual([true, false]);
  expect(list.hasAttribute("data-cut")).toBe(true);
});

test("an active tab wider than the strip keeps its start in view, and the chevrons it toggles settle", async () => {
  await mount(THREE);
  const list = find("toolbar.layouts")!;
  const at = (el: Element, props: Record<string, number>) => Object.entries(props).forEach(([name, value]) => Object.defineProperty(el, name, { value, configurable: true }));
  // Tabs of 123, 148 (Options, active) and 85px in a 168px box less 18px for each chevron shown: the 148px tab fits only with one.
  at(list, { scrollWidth: 356 });
  Object.defineProperty(list, "clientWidth", { configurable: true, get: () => 168 - 18 * ["before", "after"].filter((end) => find(`toolbar.layouts.${end}`)).length });
  list.querySelectorAll(".lt-tab").forEach((tab, i) => at(tab, { offsetLeft: [0, 123, 271][i]!, offsetWidth: [123, 148, 85][i]! }));
  list.scrollLeft = 123;
  const state = () => JSON.stringify([list.scrollLeft, list.clientWidth, find("toolbar.layouts.before") !== null, find("toolbar.layouts.after") !== null]);
  // Each pass is a frame: the observer answers a resize the last one made.
  let last = "";
  let frames = 0;
  while (state() !== last && frames < 20) {
    last = state();
    await act(async () => void resized.forEach((callback) => callback([], {} as ResizeObserver)));
    frames++;
  }
  expect(frames).toBeLessThan(5);
  expect(list.scrollLeft).toBe(123);
});
