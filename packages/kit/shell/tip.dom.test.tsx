import { registerDom } from "../test/dom";
import { expect, test } from "bun:test";

registerDom();
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Tip } = await import("./Tip");

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

test("a shown tip describes its trigger, after any description it had, and hiding it restores the trigger's own", async () => {
  document.body.innerHTML = '<button data-tip="Cut">a</button><button data-tip="Save" aria-describedby="note">b</button><p id="note">n</p>';
  const [plain, noted] = [...document.querySelectorAll("button")] as HTMLButtonElement[];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  const hover = async (el: Element) => {
    await act(async () => {
      el.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
      await wait(600);
    });
    return document.querySelector('[role="tooltip"]')!;
  };
  const tip = await hover(plain!);
  expect(tip.id).not.toBe("");
  expect(plain!.getAttribute("aria-describedby")).toBe(tip.id);
  await hover(noted!);
  expect(noted!.getAttribute("aria-describedby")).toBe(`note ${tip.id}`);
  expect(plain!.hasAttribute("aria-describedby")).toBe(false);
  await act(async () => document.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })));
  expect(noted!.getAttribute("aria-describedby")).toBe("note");
  await act(async () => root.unmount());
});

test("a tip whose words are its trigger's name describes nothing; one with other words describes it", async () => {
  document.body.innerHTML =
    '<button data-tip="Alerts" aria-label="alerts ">a</button><button data-tip="Save">save</button><span id="l">Undo</span><button data-tip="Undo" aria-labelledby="l">u</button><button data-tip="Alpaca · bound" aria-label="Connections">c</button>';
  const [named, texted, labelled, other] = [...document.querySelectorAll("button")] as HTMLButtonElement[];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  const hover = async (el: Element) =>
    act(async () => {
      el.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
      await wait(600);
    });
  for (const same of [named!, texted!, labelled!]) {
    await hover(same);
    expect(document.querySelector('[role="tooltip"]')).not.toBeNull();
    expect(same.hasAttribute("aria-describedby")).toBe(false);
  }
  await hover(other!);
  expect(other!.getAttribute("aria-describedby")).toBe(document.querySelector('[role="tooltip"]')!.id);
  await act(async () => root.unmount());
});

test("no tip shows while a button is held: a dragged row's words stay off beside its ghost", async () => {
  document.body.innerHTML = '<button data-tip="Desk one">a</button>';
  const row = document.querySelector("button")!;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  await act(async () => {
    row.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, buttons: 1 }));
    // Captured by the drag, the pointer is over the row it pressed.
    row.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, buttons: 1 }));
    await wait(600);
  });
  expect(document.querySelector('[role="tooltip"]')).toBeNull();
  await act(async () => root.unmount());
});

test("a shown tip stays while the pointer moves onto it, and a press on it does not hide it (WCAG 1.4.13 hoverable)", async () => {
  document.body.innerHTML = '<button data-tip="Why not">a</button>';
  const button = document.querySelector("button")!;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  await act(async () => {
    button.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
    await wait(600);
  });
  const tip = document.querySelector('[role="tooltip"]')!;
  await act(async () => {
    tip.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
    tip.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
  });
  expect(document.querySelector('[role="tooltip"]')?.hasAttribute("data-leaving")).toBe(false);
  expect(button.getAttribute("aria-describedby")).toBe(tip.id);
  await act(async () => document.body.dispatchEvent(new PointerEvent("pointerover", { bubbles: true })));
  expect(document.querySelector('[role="tooltip"]')?.hasAttribute("data-leaving") ?? true).toBe(true);
  await act(async () => root.unmount());
});
