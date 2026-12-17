import { afterEach, expect, jest, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
const { act, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Sash } = await import("./Sash");
const { default: Tip } = await import("../shell/Tip");

afterEach(() => jest.useRealTimers());

test("Sash moves with arrows, resets on Enter/Space/double-click, cancels drag on Escape, and lets non-drag Escape propagate", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const sizes: number[] = [];
  const previews: (number | null)[] = [];
  let resets = 0;
  let parentEscapes = 0;
  let parentKeys = 0;
  let parentPresses = 0;

  function Harness({ customReset }: { customReset?: boolean }) {
    const [size, setSize] = useState(480);
    return (
      <div onKeyDown={(event) => (event.key === "Escape" ? parentEscapes++ : parentKeys++)} onPointerDown={() => parentPresses++}>
        <Sash
          size={size}
          min={360}
          max={700}
          defaultSize={500}
          controls="pane-1"
          name="Watchlist width"
          onDrag={(px) => previews.push(px)}
          onSize={(px) => {
            sizes.push(px);
            setSize(px);
          }}
          onReset={
            customReset
              ? () => {
                  resets++;
                  setSize(500);
                }
              : undefined
          }
        />
        <div id="pane-1" />
      </div>
    );
  }

  const root = createRoot(host);
  await act(async () => root.render(<Harness />));
  const sash = host.querySelector('[role="separator"]') as HTMLElement;
  sash.setPointerCapture = () => {};
  sash.releasePointerCapture = () => {};
  sash.hasPointerCapture = () => true;

  sash.focus();
  expect(document.activeElement).toBe(sash);

  const key = async (k: string, shiftKey = false) => {
    const event = new KeyboardEvent("keydown", { key: k, shiftKey, bubbles: true, cancelable: true });
    await act(async () => {
      sash.dispatchEvent(event);
    });
    return event;
  };

  await key("ArrowLeft");
  expect(sash.getAttribute("aria-valuenow")).toBe("496");
  await key("ArrowRight", true);
  expect(sash.getAttribute("aria-valuenow")).toBe("432");
  await key("Enter");
  expect(sash.getAttribute("aria-valuenow")).toBe("500");
  await key("ArrowLeft");
  await key(" ");
  expect(sash.getAttribute("aria-valuenow")).toBe("500");

  await act(async () => {
    sash.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
  });
  expect(sizes.at(-1)).toBe(500);

  // Escape on a focused, non-dragging sash is not defaultPrevented and still propagates.
  const idleEsc = await key("Escape");
  expect(idleEsc.defaultPrevented).toBe(false);
  expect(parentEscapes).toBe(1);

  // Pointer drag + Escape ends the drag, restores pre-drag preview, and stops Escape from propagating.
  await act(async () => {
    sash.dispatchEvent(Object.assign(new Event("pointerdown", { bubbles: true, cancelable: true }), { button: 0, clientX: 500, clientY: 0, pointerId: 1 }));
    sash.dispatchEvent(Object.assign(new Event("pointermove", { bubbles: true }), { clientX: 450, clientY: 0, pointerId: 1 }));
  });
  expect(previews.at(-1)).toBe(550);
  expect(sash.getAttribute("aria-valuenow")).toBe("550");
  const dragEsc = await key("Escape");
  expect(dragEsc.defaultPrevented).toBe(true);
  expect(parentEscapes).toBe(1);
  expect(previews.at(-1)).toBeNull();
  expect(sash.getAttribute("aria-valuenow")).toBe("500");

  // A consumed key and the press that starts a drag stop at the sash; the drag marks it `data-drag` until it ends.
  parentKeys = 0;
  parentPresses = 0;
  await key("ArrowLeft");
  await key("Enter");
  await key("Tab");
  expect(parentKeys).toBe(1);
  await act(async () => {
    sash.dispatchEvent(Object.assign(new Event("pointerdown", { bubbles: true, cancelable: true }), { button: 0, clientX: 500, clientY: 0, pointerId: 2 }));
  });
  expect(parentPresses).toBe(0);
  expect(sash.hasAttribute("data-drag")).toBe(true);
  await act(async () => {
    sash.dispatchEvent(new Event("lostpointercapture", { bubbles: true }));
  });
  expect(sash.hasAttribute("data-drag")).toBe(false);

  // A drag that moves and comes back to where it began ends its preview without sizing anything.
  const sized = sizes.length;
  await act(async () => {
    sash.dispatchEvent(Object.assign(new Event("pointerdown", { bubbles: true, cancelable: true }), { button: 0, clientX: 500, clientY: 0, pointerId: 3 }));
    sash.dispatchEvent(Object.assign(new Event("pointermove", { bubbles: true }), { clientX: 460, clientY: 0, pointerId: 3 }));
    sash.dispatchEvent(Object.assign(new Event("pointermove", { bubbles: true }), { clientX: 500, clientY: 0, pointerId: 3 }));
    sash.dispatchEvent(new Event("lostpointercapture", { bubbles: true }));
  });
  expect(previews.at(-1)).toBeNull();
  expect(sizes.length).toBe(sized);

  // Optional onReset overrides defaultSize assignment when resetting.
  await act(async () => root.render(<Harness customReset />));
  await key("ArrowLeft");
  await key("Enter");
  expect(resets).toBe(1);
  await act(async () => root.unmount());
  host.remove();
});

test("a pointerdown on a rendered Sash hides a shown tip", async () => {
  jest.useFakeTimers();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <>
        <button data-tip="Details">Info</button>
        <Sash size={300} min={200} max={500} defaultSize={300} controls="pane-1" name="Pane width" onSize={() => {}} />
        <Tip />
      </>,
    ),
  );
  const trigger = host.querySelector("button")!;
  const sash = host.querySelector('[role="separator"]') as HTMLElement;
  sash.setPointerCapture = () => {};
  sash.releasePointerCapture = () => {};
  sash.hasPointerCapture = () => true;

  await act(async () => {
    trigger.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
    jest.advanceTimersByTime(500);
  });
  expect(document.querySelector('[role="tooltip"]:not([data-leaving])')).not.toBeNull();
  expect(trigger.hasAttribute("aria-describedby")).toBe(true);

  await act(async () => {
    sash.dispatchEvent(Object.assign(new PointerEvent("pointerdown", { bubbles: true, cancelable: true }), { button: 0, clientX: 300, clientY: 0, pointerId: 1 }));
  });
  expect(document.querySelector('[role="tooltip"]:not([data-leaving])')).toBeNull();
  expect(trigger.hasAttribute("aria-describedby")).toBe(false);

  await act(async () => root.unmount());
  host.remove();
});
