// The phone's chart touch (`press.ts`): a drag pans, a pinch zooms about its centre and its finger
// left behind pans on, a drag on the price axis scales it and a double tap there is Auto again, and a still press opens
// the menu its release leaves open.
import { afterEach, expect, jest, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import type { Pair, Press } from "./press";

registerDom();
const { act, createElement: h, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Menu } = await import("@base-ui/react/menu");
const { axisDrag, fingers, HOLD_MS, longPress, pinched, taps, track } = await import("./press");
const { TimeScale } = await import("./timescale");

const W = 400;
const touch = (type: string, pointerId: number, x: number, y = 300) => new PointerEvent(type, { bubbles: true, button: 0, pointerId, pointerType: "touch", clientX: x, clientY: y });
const at = (type: string, pointerId: number, x: number, y = 300) => dispatchEvent(touch(type, pointerId, x, y));
const scale = () => {
  const time = new TimeScale();
  time.size(W, 300);
  return time;
};

/** The phone's plot as `Pane.tsx` wires it, its plot from client x 0: a finger's pan, two fingers' pinch. */
function plot(time: InstanceType<typeof TimeScale>) {
  let pressing: (() => void) | null = null;
  const pan = (e: Press) => {
    time.startScroll(e.clientX);
    pressing = track(e, (m) => time.scrollTo(m.clientX), () => ((pressing = null), time.endScroll()));
  };
  const finger = fingers({ stop: () => pressing?.(), pinch: (was: Pair, now: Pair) => pinched(time, was, now, 0), pan });
  return (pointerId: number, x: number) => {
    const e = touch("pointerdown", pointerId, x);
    if (!finger(e)) pan(e);
  };
}

let gone: (() => void)[] = [];
afterEach(() => {
  jest.useRealTimers();
  gone.forEach((one) => one());
  gone = [];
});

test("a one-finger drag pans: the bar under the finger stays under it", () => {
  const time = scale();
  const press = plot(time);
  const bar = time.index(200);
  press(1, 200);
  at("pointermove", 1, 260);
  expect(time.index(260)).toBeCloseTo(bar, 6);
  at("pointerup", 1, 260);
  at("pointermove", 1, 300);
  expect(time.index(260)).toBeCloseTo(bar, 6);
});

test("two fingers pinch the bar's width about their centre, and the finger left behind pans on", () => {
  const time = scale();
  const press = plot(time);
  press(1, 150);
  press(2, 250);
  const [width, bar] = [time.spacing, time.index(200)];
  at("pointermove", 1, 100);
  at("pointermove", 2, 300);
  expect(time.spacing).toBeCloseTo(width * 2, 6);
  expect(time.index(200)).toBeCloseTo(bar, 6);
  at("pointerup", 2, 300);
  const left = time.index(100);
  at("pointermove", 1, 140);
  expect(time.index(140)).toBeCloseTo(left, 6);
  expect(time.spacing).toBeCloseTo(width * 2, 6);
  at("pointerup", 1, 140);
});

test("a drag on the price axis scales its prices, and a double tap returns it to auto", () => {
  const said: string[] = [];
  const windows: [number, number][] = [];
  const tapped = taps();
  const press = (y: number) =>
    axisDrag(touch("pointerdown", 1, 380, y), 0, 400, [100, 200], tapped, { scale: (w) => windows.push(w), auto: () => said.push("auto"), end: () => said.push("end") });
  press(200);
  at("pointermove", 1, 380, 150);
  at("pointerup", 1, 380, 150);
  expect(windows.length).toBeGreaterThan(0);
  const [lo, hi] = windows.at(-1)!;
  expect(hi - lo).not.toBeCloseTo(100, 3);
  expect((lo + hi) / 2).toBeCloseTo(150, 6);
  expect(said).toEqual(["end"]);
  for (const _ of [1, 2]) {
    press(200);
    at("pointerup", 1, 380, 200);
  }
  expect(said).toEqual(["end", "end", "end", "auto"]);
});

test("a still press of 500 ms opens the plot's menu, and the finger's release neither dismisses it nor picks from it", async () => {
  jest.useFakeTimers();
  const wait = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));
  let open: (now: boolean) => void = () => {};
  let picked = 0;
  function Plot() {
    const [shown, setShown] = useState(false);
    open = setShown;
    return h(
      "div",
      null,
      h("div", { className: "plot", style: { width: 400, height: 400 } }),
      h(
        Menu.Root,
        { open: shown, onOpenChange: setShown },
        h(Menu.Trigger, { hidden: true }),
        h(Menu.Portal, null, h(Menu.Positioner, null, h(Menu.Popup, { className: "pane-menu" }, h(Menu.Item, { onClick: () => picked++ }, "Reset chart view")))),
      ),
    );
  }
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(h(Plot)));
  gone.push(() => (act(() => root.unmount()), host.remove()));
  const plotEl = host.querySelector<HTMLElement>(".plot")!;
  const menu = () => document.querySelector(".pane-menu");

  // A finger that wanders is a pan, never the menu.
  const down = touch("pointerdown", 1, 100, 100);
  plotEl.dispatchEvent(down);
  longPress(down, () => open(true));
  at("pointermove", 1, 100, 100 + 8);
  await wait(HOLD_MS + 50);
  expect(menu()).toBeNull();
  at("pointerup", 1, 100, 108);

  const held = touch("pointerdown", 2, 100, 100);
  plotEl.dispatchEvent(held);
  longPress(held, () => open(true));
  at("pointermove", 2, 103, 104);
  await wait(HOLD_MS - 1);
  expect(menu()).toBeNull();
  await wait(1);
  expect(menu()).not.toBeNull();
  await act(async () => {
    plotEl.dispatchEvent(touch("pointerup", 2, 103, 104));
    menu()!.querySelector<HTMLElement>('[role="menuitem"]')!.click();
  });
  await wait(50);
  expect(menu()).not.toBeNull();
  expect(picked).toBe(0);
  // The next tap is the menu's.
  await act(async () => {
    document.dispatchEvent(touch("pointerdown", 3, 10, 10));
    menu()!.querySelector<HTMLElement>('[role="menuitem"]')!.click();
  });
  expect(picked).toBe(1);
});
