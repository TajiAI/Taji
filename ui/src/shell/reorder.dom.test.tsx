// `useReorder` in a DOM: a reorder hands up the new order and the item moved; with `drop`, a pointer over a target marks it
// `data-drop` and draws no line, the release there hands the item to it, and leaving it puts the line back.
import { mountIn, registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");

const { act, createElement, useRef } = await import("react");
const { useReorder } = await import("./reorder");

const orders: [string[], string][] = [];
const drops: [string, string][] = [];

function List({ ids, drop }: { ids: string[]; drop: boolean }) {
  const list = useRef<HTMLUListElement>(null);
  const reorder = useReorder({
    list,
    axis: "y",
    items: "li",
    ids,
    label: (id) => id,
    onOrder: (next, moved) => orders.push([next, moved]),
    drop: drop ? { targets: ".bin", onDrop: (id, target) => drops.push([id, target.id]) } : undefined,
  });
  return createElement(
    "div",
    null,
    createElement("ul", { ref: list }, reorder.line, ...ids.map((id) => createElement("li", { key: id, id, onPointerDown: reorder.press(id) }, id))),
    createElement("div", { className: "bin", id: "bin" }),
  );
}

// An item is 20px tall from y 0; a point at or past y 500 is over the bin.
const realRect = Element.prototype.getBoundingClientRect;
Element.prototype.getBoundingClientRect = function (this: Element) {
  const at = this.tagName === "LI" ? [...this.parentElement!.querySelectorAll("li")].indexOf(this as HTMLLIElement) : -1;
  if (at < 0) return realRect.call(this);
  return { x: 0, y: at * 20, left: 0, top: at * 20, width: 100, height: 20, right: 100, bottom: at * 20 + 20 } as DOMRect;
};
document.elementFromPoint = (_x: number, y: number) => (y >= 500 ? document.getElementById("bin") : document.querySelector("li"));
HTMLElement.prototype.setPointerCapture = () => {};
HTMLElement.prototype.releasePointerCapture = () => {};
HTMLElement.prototype.hasPointerCapture = () => false;

afterEach(async () => {
  document.body.innerHTML = "";
  orders.length = 0;
  drops.length = 0;
});
const mount = (ids: string[], drop: boolean) => mountIn(createElement(List, { ids, drop }));
const pointer = (type: string, y: number, on: EventTarget = window) =>
  act(async () => void on.dispatchEvent(new PointerEvent(type, { clientX: 0, clientY: y, pointerId: 1, isPrimary: true, button: 0, bubbles: true })));
const line = () => document.querySelector<HTMLElement>('[data-eid="reorder.line"]');
const bin = () => document.getElementById("bin")!;

test("a reorder hands up the new order and the item moved", async () => {
  await mount(["a", "b", "c"], false);
  await pointer("pointerdown", 50, document.getElementById("c")!);
  await pointer("pointermove", 5);
  await pointer("pointerup", 5);
  expect(orders).toEqual([[["c", "a", "b"], "c"]]);
});

test("over a drop target: marked, no line; off it the line is back; released on it, the item is dropped and nothing ordered", async () => {
  await mount(["a", "b", "c"], true);
  await pointer("pointerdown", 50, document.getElementById("c")!);
  await pointer("pointermove", 600);
  expect([bin().hasAttribute("data-drop"), line()]).toEqual([true, null]);
  await pointer("pointermove", 5);
  expect([bin().hasAttribute("data-drop"), line() !== null]).toEqual([false, true]);
  await pointer("pointermove", 600);
  await pointer("pointerup", 600);
  expect([drops, orders, bin().hasAttribute("data-drop")]).toEqual([[["c", "bin"]], [], false]);
});

test("with a drop target, a list of one still lifts and drops", async () => {
  await mount(["a"], true);
  await pointer("pointerdown", 10, document.getElementById("a")!);
  await pointer("pointermove", 600);
  await pointer("pointerup", 600);
  expect(drops).toEqual([["a", "bin"]]);
});

test("Escape over a drop target clears its mark and drops nothing", async () => {
  await mount(["a", "b"], true);
  await pointer("pointerdown", 10, document.getElementById("a")!);
  await pointer("pointermove", 600);
  await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await pointer("pointerup", 600);
  expect([drops, bin().hasAttribute("data-drop")]).toEqual([[], false]);
});
