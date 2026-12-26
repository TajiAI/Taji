import { registerDom } from "../test/dom";
import { afterEach, expect, jest, test } from "bun:test";

registerDom();
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Tip } = await import("./Tip");

afterEach(() => jest.useRealTimers());

/** The tip's 500 ms delay, run out on the fake clock. */
const delay = () => jest.advanceTimersByTime(500);

test("a shown tip describes its trigger, after any description it had, and hiding it restores the trigger's own", async () => {
  jest.useFakeTimers();
  document.body.innerHTML = '<button data-tip="Cut">a</button><button data-tip="Save" aria-describedby="note">b</button><p id="note">n</p>';
  const [plain, noted] = [...document.querySelectorAll("button")] as HTMLButtonElement[];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  const hover = async (el: Element) => {
    await act(async () => {
      el.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
      delay();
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
  jest.useFakeTimers();
  document.body.innerHTML =
    '<button data-tip="Alerts" aria-label="alerts ">a</button><button data-tip="Save">save</button><span id="l">Undo</span><button data-tip="Undo" aria-labelledby="l">u</button><button data-tip="Alpaca · bound" aria-label="Connections">c</button>';
  const [named, texted, labelled, other] = [...document.querySelectorAll("button")] as HTMLButtonElement[];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  const hover = async (el: Element) =>
    act(async () => {
      el.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
      delay();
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

test("a trigger whose words went while the tip waited shows none, and Escape is left to the page", async () => {
  jest.useFakeTimers();
  document.body.innerHTML = '<button data-tip="No live last price">Sell Mkt</button>';
  const button = document.querySelector("button")!;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  await act(async () => {
    button.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
    button.removeAttribute("data-tip");
    delay();
  });
  expect(document.querySelector('[role="tooltip"]')).toBeNull();
  const heard: string[] = [];
  const hear = (event: KeyboardEvent) => heard.push(event.key);
  document.addEventListener("keydown", hear);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  document.removeEventListener("keydown", hear);
  expect(heard).toEqual(["Escape"]);
  await act(async () => root.unmount());
});

test("no tip shows while a button is held: a dragged row's words stay off beside its ghost", async () => {
  jest.useFakeTimers();
  document.body.innerHTML = '<button data-tip="Desk one">a</button>';
  const row = document.querySelector("button")!;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  await act(async () => {
    row.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, buttons: 1 }));
    // Captured by the drag, the pointer is over the row it pressed.
    row.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, buttons: 1 }));
    delay();
  });
  expect(document.querySelector('[role="tooltip"]')).toBeNull();
  await act(async () => root.unmount());
});

test("a shown tip stays while the pointer moves onto it, and a press on it does not hide it (WCAG 1.4.13 hoverable)", async () => {
  jest.useFakeTimers();
  document.body.innerHTML = '<button data-tip="Why not">a</button>';
  const button = document.querySelector("button")!;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  await act(async () => {
    button.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
    delay();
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

test("a tap on a data-tip-tap mark shows its tip at once, a finger having no hover, and the next press hides it", async () => {
  document.body.innerHTML = '<span data-tip="Delayed data: Yahoo Finance is 10 min delayed" data-tip-tap tabindex="0">D</span><button>b</button>';
  const mark = document.querySelector("span")!;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(createElement(Tip)));
  await act(async () => {
    mark.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, buttons: 1, pointerType: "touch" }));
    mark.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, buttons: 1, pointerType: "touch" }));
    mark.dispatchEvent(new PointerEvent("pointerout", { bubbles: true, pointerType: "touch" }));
    mark.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  expect(document.querySelector('[role="tooltip"]')?.textContent).toBe("Delayed data: Yahoo Finance is 10 min delayed");
  await act(async () => document.querySelector("button")!.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerType: "touch" })));
  expect(document.querySelector('[role="tooltip"]:not([data-leaving])')).toBeNull();
  await act(async () => root.unmount());
});
