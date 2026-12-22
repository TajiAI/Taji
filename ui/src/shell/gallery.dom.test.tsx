// The Add pane gallery in a DOM: Taji's section then a plugin's, tagged Development; the marks of what the canvas holds;
// a card's Preview, else its letter; the popup's kind ringed; search by label and plugin name; one tab stop; a click
// posting `add_pane {kind}` alone and a refusal said in the kernel's words; Get more plugins opening the Plugins sheet.
import { answered, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");
const posted: { path: string; body: unknown }[] = [];
let answer = { status: 200, body: {} as unknown };
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  const path = String(url);
  if (!path.startsWith("/verb/")) {
    const body = READS[path.replace("/read/", "")];
    return new Response(JSON.stringify(body ?? { error: "not_found" }), { status: body === undefined ? 404 : 200 });
  }
  posted.push({ path, body: init?.body ? JSON.parse(String(init.body)) : null });
  return new Response(JSON.stringify(answer.body), { status: answer.status });
}) as unknown as typeof fetch;
let more = 0;
mock.module("./apps/store", () => ({ openApps: () => void more++ }));

const stack = (id: number) => ({ stack: { panes: [id], active: id } });
const READS: Record<string, unknown> = {
  "desk/d1/layout": {
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    layout: { kind: "tree", value: { focused: 1, root: { split: { id: 9, dir: "row", at: 12, a: stack(1), b: { split: { id: 10, dir: "col", at: 12, a: stack(2), b: stack(3) } } } } } },
    panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "chart" }, { paneId: 3, kind: "watchlist" }],
  },
  plugins: [{ id: "solo", source: "dev", enabled: true, claims: [], verbs: [], ui: { frame: "", name: "Solo", panes: [{ kind: "solo.hello", label: "Hello", icon: null }], items: [], reads: [] } }],
};

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");
const Body = () => null;
const Icon = () => createElement("i");
const Preview = () => createElement("svg", { "data-preview": "" });
const LABELS: Record<string, string> = { ladder: "Ladder", watchlist: "Watchlist", chart: "Chart" };
register([{ id: "gallery-stub", panes: ["ladder", "watchlist", "chart", "solo.hello"].map((kind) => ({ kind, label: LABELS[kind] ?? "Hello", Icon, Body, ...(kind === "chart" && { Preview }) })) }]);
const { default: Gallery, cardTo, sectionsOf } = await import("./Gallery");

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(async () => {
  queryClient.clear();
  document.body.innerHTML = "";
  posted.length = 0;
  answer = { status: 200, body: {} };
  more = 0;
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Gallery, { deskId: "d1" }))));
  await answered(queryClient);
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const cards = () => [...document.querySelectorAll<HTMLElement>(".gal-card")];
const type = async (text: string) =>
  act(async () => {
    const input = find("gallery.search") as HTMLInputElement;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

test("Taji's kinds in their order, then the plugin's section tagged Development; each kind's count on this layout", () => {
  expect([...document.querySelectorAll("[data-eid^='gallery.sec.']")].map((sec) => sec.getAttribute("data-eid"))).toEqual(["gallery.sec.taji", "gallery.sec.solo"]);
  expect(find("gallery.sec.solo")!.querySelector("h3")!.textContent).toBe("SoloDevelopment");
  expect(cards().map((card) => card.getAttribute("aria-label"))).toEqual(["Add Chart, 2 on this layout, pinned to the dock", "Add Watchlist, on this layout, pinned to the dock", "Add Ladder", "Add Hello"]);
  expect(find("gallery.card.chart.placed")!.textContent).toBe("2 on this layout");
  expect(find("gallery.card.watchlist.placed")!.textContent).toBe("On this layout");
  expect(find("gallery.card.ladder.placed")).toBeNull();
  expect(find("gallery.card.chart")!.hasAttribute("disabled")).toBe(false);
});

test("a kind whose plugin is off is in no section, Taji's included", () => {
  const plugin = (READS.plugins as object[])[0]!;
  const panes = ["chart", "solo.hello"].map((kind) => ({ kind, label: kind, Icon, Body }));
  const sections = sectionsOf(panes, [{ ...plugin, enabled: false } as never]);
  expect(sections.map((sec) => [sec.id, sec.panes.map((pane) => pane.kind)])).toEqual([["taji", ["chart"]]]);
  const written = (head: number | null) => sectionsOf(panes, [{ ...plugin, enabled: true, source: "written", written: { head } } as never]).length;
  expect([written(1), written(null)]).toEqual([2, 1]);
});

test("a card's well holds its pane's Preview, else its Icon; a pinned kind wears the pin", () => {
  expect(find("gallery.card.chart")!.querySelector(".gal-well > [data-preview]")).not.toBeNull();
  expect(find("gallery.card.watchlist")!.querySelector(".gal-well [data-preview]")).toBeNull();
  expect(find("gallery.card.watchlist")!.querySelector(".gal-well .gal-icon > i")).not.toBeNull();
  expect(["chart", "watchlist", "ladder"].map((kind) => find(`gallery.card.${kind}.pinned`) !== null)).toEqual([true, true, false]);
});

test("a card's menu: Open as popup opens the kind as the popup; Pin to dock keeps it at the pins' end", async () => {
  await act(async () => void find("gallery.card.ladder")!.closest(".gal-cell")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  expect(find("gallery.card.ladder.menu.pin")!.textContent).toBe("Pin to dock");
  await act(async () => find("gallery.card.ladder.menu.popup")!.click());
  await until(() => posted.length > 0);
  expect(posted).toEqual([{ path: "/verb/desk/d1/layout/popup", body: { kind: "ladder" } }]);
  posted.length = 0;
  await act(async () => void find("gallery.card.ladder")!.closest(".gal-cell")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  await act(async () => find("gallery.card.ladder.menu.pin")!.click());
  expect(find("gallery.card.ladder.pinned")).not.toBeNull();
  expect(posted.map((one) => one.body)).toEqual([{ key: "taji.dock.pins", value: ["chart", "watchlist", "book", "ladder"] }]);
});

test("a layout whose popup is a watchlist rings the Watchlist card's well alone, counted in no mark and not disabled", async () => {
  expect(document.querySelectorAll(".gal-well[data-popup]")).toHaveLength(0);
  const layout = READS["desk/d1/layout"] as { panes: { paneId: number; kind: string }[] };
  await act(async () => void queryClient.setQueryData(["read", "desk/d1/layout"], { ...layout, popup: 4, panes: [...layout.panes, { paneId: 4, kind: "watchlist" }] }));
  await until(() => document.querySelector(".gal-well[data-popup]") !== null);
  expect([...document.querySelectorAll(".gal-well[data-popup]")].map((well) => well.closest<HTMLElement>(".gal-card")!.dataset.eid)).toEqual(["gallery.card.watchlist"]);
  expect(find("gallery.card.watchlist.placed")!.textContent).toBe("On this layout");
  expect(find("gallery.card.watchlist")!.hasAttribute("disabled")).toBe(false);
});

test("the search keeps the panes whose label or plugin name holds it, else says none matches", async () => {
  await type("sol");
  expect(cards().map((card) => card.dataset.eid)).toEqual(["gallery.card.solo.hello"]);
  await type("watch");
  expect(cards().map((card) => card.dataset.eid)).toEqual(["gallery.card.watchlist"]);
  expect(find("gallery.none")).toBeNull();
  await type("zzz");
  expect(cards()).toHaveLength(0);
  expect(find("gallery.none")!.textContent).toBe("No pane matches zzz");
});

test("the cards are one tab stop that ArrowDown from the search enters, and a focused card holds it", async () => {
  expect(cards().filter((card) => card.tabIndex === 0)).toHaveLength(1);
  await act(async () => void find("gallery.search")!.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true })));
  expect(document.activeElement).toBe(cards()[0]!);
  await act(async () => void cards()[2]!.focus());
  expect(cards().map((card) => card.tabIndex)).toEqual([-1, -1, 0, -1]);
});

test("arrows move by the cards' boxes: across a row, to the nearest card a row away, ↑ from the top to the search", () => {
  const boxes = [{ left: 0, top: 0 }, { left: 250, top: 0 }, { left: 0, top: 130 }, { left: 0, top: 300 }];
  expect(cardTo(boxes, 0, "ArrowRight")).toBe(1);
  expect(cardTo(boxes, 1, "ArrowDown")).toBe(2);
  expect(cardTo(boxes, 2, "ArrowDown")).toBe(3);
  expect(cardTo(boxes, 3, "ArrowDown")).toBe(3);
  expect(cardTo(boxes, 1, "ArrowUp")).toBe("search");
  expect(cardTo(boxes, 3, "ArrowUp")).toBe(2);
  expect(cardTo(boxes, 0, "End")).toBe(3);
  expect(cardTo(boxes, 0, "Enter")).toBeNull();
});

test("a click posts add_pane with the kind alone; a refusal is the kernel's sentence in gallery.said", async () => {
  await act(async () => cards()[2]!.click());
  expect(posted).toEqual([{ path: "/verb/desk/d1/layout/add_pane", body: { kind: "ladder" } }]);
  answer = { status: 409, body: { error: "no_room", reason: "a pane there would sit under its least size" } };
  await act(async () => cards()[0]!.click());
  await until(() => find("gallery.said") !== null);
  expect(find("gallery.said")!.textContent).toBe("A pane there would sit under its least size");
});

test("Get more plugins opens the Plugins sheet", async () => {
  await act(async () => find("gallery.more")!.click());
  expect(more).toBe(1);
});
