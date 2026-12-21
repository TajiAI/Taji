// A popover's trigger opens on the press, as a menu's does; the click that ends the press leaves it open.
import { mountIn, press, registerDom, until } from "../test/dom";
import { expect, test } from "bun:test";

registerDom();
const { act } = await import("react");
const { Popover } = await import("@base-ui/react/popover");
const { PopoverPop, PopoverTrigger } = await import("./Pop");

const mouse = (target: Element, type: string, init: MouseEventInit = {}) => act(async () => void target.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, detail: 1, ...init })));
const shown = () => document.querySelector("[data-eid=pop]") !== null;
const frame = () => act(() => new Promise<void>((done) => requestAnimationFrame(() => setTimeout(done, 0))));

async function popover(disabled = false) {
  const clicks: string[] = [];
  const host = await mountIn(
    <div onClick={() => clicks.push("outside")}>
      <Popover.Root>
        <PopoverTrigger disabled={disabled} onClick={() => clicks.push("trigger")}>
          Open
        </PopoverTrigger>
        <PopoverPop data-eid="pop">Body</PopoverPop>
      </Popover.Root>
    </div>,
  );
  return { trigger: host.querySelector("button")!, clicks };
}

test("the primary button's press opens it before the release; the click after it neither shuts it nor counts twice", async () => {
  const { trigger, clicks } = await popover();
  await mouse(trigger, "mousedown");
  await frame();
  expect(shown()).toBe(true);
  await mouse(trigger, "mouseup");
  await mouse(trigger, "click");
  expect(shown()).toBe(true);
  expect(clicks).toEqual(["trigger", "outside"]);
  await mouse(trigger, "mousedown");
  await frame();
  await mouse(trigger, "click");
  await until(() => !shown());
});

test("a click that lands before the frame opens it once", async () => {
  const { trigger } = await popover();
  await act(async () => {
    trigger.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, detail: 1 }));
    trigger.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 }));
  });
  await frame();
  expect(shown()).toBe(true);
});

test("another button's press and a disabled trigger's open nothing; the keyboard's click opens and shuts it", async () => {
  const off = await popover(true);
  await mouse(off.trigger, "mousedown");
  await frame();
  expect(shown()).toBe(false);
  const { trigger } = await popover();
  await mouse(trigger, "mousedown", { button: 2 });
  await frame();
  expect(shown()).toBe(false);
  // Enter and Space on a button are its click, `detail` 0.
  await press(trigger);
  expect(shown()).toBe(true);
  await press(trigger);
  await until(() => !shown());
});

test("a press dragged off its trigger does not eat the keyboard's next click", async () => {
  const { trigger } = await popover();
  await mouse(trigger, "mousedown");
  await frame();
  expect(shown()).toBe(true);
  await press(trigger);
  await until(() => !shown());
});
