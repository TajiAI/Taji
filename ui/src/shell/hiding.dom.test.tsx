// One Hiding hook: a 150 ms rest in its strip shows the surface, a hold keeps it, and it leaves 300 ms after nothing does.
import { registerDom } from "@taji/kit/test/dom";
import { expect, jest, test } from "bun:test";

registerDom("http://localhost/app/");
const { act, useRef } = await import("react");
const { createRoot } = await import("react-dom/client");
const { atFoot, DOCK_HIDE, useHiding } = await import("./hiding");

// A key hidden by default.
const KEY = DOCK_HIDE;
function Probe({ held }: { held: boolean }) {
  const root = useRef<HTMLDivElement>(null);
  const hiding = useHiding({ key: KEY, root, held, strip: (canvas, x, y) => atFoot(canvas, x, y) });
  return <div ref={root} data-eid="probe" data-shown={hiding.shown || undefined} {...hiding.over} />;
}
/** The rest and leave timers on a fake clock: the waits are the clock's to give, so a loaded run cannot pass a window between two checks. */
const timed = (run: (wait: (ms: number) => Promise<void>) => Promise<void>) => async () => {
  jest.useFakeTimers();
  try {
    await run((ms) => act(async () => void jest.advanceTimersByTime(ms)));
  } finally {
    jest.useRealTimers();
  }
};
const move = (x: number, y: number) => dispatchEvent(new PointerEvent("pointermove", { clientX: x, clientY: y, pointerId: 1, bubbles: true }));

test("a rest of 150 ms in the strip shows it, a hold keeps it, and it leaves 300 ms after nothing holds it", timed(async (wait) => {
  const host = document.body.appendChild(document.createElement("div"));
  host.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 600);
  const root = createRoot(host.appendChild(document.createElement("div")));
  host.firstElementChild!.getBoundingClientRect = host.getBoundingClientRect;
  const shown = () => host.querySelector("[data-eid=probe]")!.hasAttribute("data-shown");
  await act(async () => root.render(<Probe held={false} />));
  expect(shown()).toBe(false);
  move(500, 598);
  await wait(60);
  expect(shown()).toBe(false);
  await wait(120);
  expect(shown()).toBe(true);
  await act(async () => root.render(<Probe held />));
  move(500, 300);
  await wait(400);
  expect(shown()).toBe(true);
  await act(async () => root.render(<Probe held={false} />));
  await wait(200);
  expect(shown()).toBe(true);
  await wait(200);
  expect(shown()).toBe(false);
  await act(async () => root.unmount());
  host.remove();
}));

test("mounted with nothing shown, it arms no leave, whose timer would land as an update between a test's acts", async () => {
  jest.useFakeTimers();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host.appendChild(document.createElement("div")));
  try {
    // A sync act: an async one leaves a timer of React's own.
    act(() => root.render(<Probe held={false} />));
    expect(jest.getTimerCount()).toBe(0);
  } finally {
    await act(async () => root.unmount());
    host.remove();
    jest.useRealTimers();
  }
});

function Chip({ chip }: { chip: boolean }) {
  const root = useRef<HTMLDivElement>(null);
  const hiding = useHiding({ key: KEY, root, strip: (canvas, x, y) => atFoot(canvas, x, y) });
  return (
    <div ref={root} data-eid="probe" data-shown={hiding.shown || undefined} {...hiding.over}>
      {chip && <button data-eid="chip">×</button>}
    </div>
  );
}

test("a focused control that unmounts holds it no longer: it leaves 300 ms after the pointer does", timed(async (wait) => {
  const host = document.body.appendChild(document.createElement("div"));
  host.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 600);
  const root = createRoot(host.appendChild(document.createElement("div")));
  host.firstElementChild!.getBoundingClientRect = host.getBoundingClientRect;
  const shown = () => host.querySelector("[data-eid=probe]")!.hasAttribute("data-shown");
  await act(async () => root.render(<Chip chip />));
  move(500, 598);
  await wait(200);
  expect(shown()).toBe(true);
  await act(async () => (host.querySelector("[data-eid=chip]") as HTMLButtonElement).focus());
  await act(async () => root.render(<Chip chip={false} />));
  move(500, 300);
  await wait(400);
  expect(shown()).toBe(false);
  await act(async () => root.unmount());
  host.remove();
}));

test("a press outside hides it 300 ms later, though the pointer never left it by a move; a press inside does not", timed(async (wait) => {
  const host = document.body.appendChild(document.createElement("div"));
  host.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 600);
  const root = createRoot(host.appendChild(document.createElement("div")));
  host.firstElementChild!.getBoundingClientRect = host.getBoundingClientRect;
  const probe = () => host.querySelector("[data-eid=probe]")!;
  const press = (at: Element) => at.dispatchEvent(new PointerEvent("pointerdown", { pointerId: 1, bubbles: true }));
  await act(async () => root.render(<Chip chip />));
  move(500, 598);
  await wait(200);
  probe().dispatchEvent(new PointerEvent("pointerover", { pointerId: 1, bubbles: true }));
  probe().dispatchEvent(new PointerEvent("pointerenter", { pointerId: 1 }));
  press(host.querySelector("[data-eid=chip]")!);
  await wait(400);
  expect(probe().hasAttribute("data-shown")).toBe(true);
  await act(async () => root.render(<Chip chip={false} />));
  press(document.body);
  await wait(400);
  expect(probe().hasAttribute("data-shown")).toBe(false);
  await act(async () => root.unmount());
  host.remove();
}));

test("the foot's strip is the canvas's bottom 4px, across its width", () => {
  const canvas = new DOMRect(100, 0, 1000, 600);
  expect([atFoot(canvas, 300, 597), atFoot(canvas, 300, 595), atFoot(canvas, 1200, 598)]).toEqual([true, false, false]);
});
