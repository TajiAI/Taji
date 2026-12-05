// The phone's sheet: its drag's snaps, Back, `held`, and the keyboard's inset.
import { afterEach, expect, test } from "bun:test";
import { registerDom } from "../test/dom";

registerDom();
const { act, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: PhoneSheet } = await import("./Sheet");
type Height = import("./Sheet").Height;

// The layout happy-dom has none of, on a 390x844 screen: half 400, full 800, the sheet docked to the foot at its
// dragged height, else its own.
const [VW, VH, HALF, FULL] = [390, 844, 400, 800];
const rect = (top: number, height: number) => ({ left: 0, right: VW, width: VW, top, bottom: top + height, height, x: 0, y: top }) as DOMRect;
HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
  if (this.matches(".ks-probe")) return rect(0, this.dataset.h === "full" ? FULL : HALF);
  if (this.matches("dialog")) {
    const h = parseFloat(this.style.height) || (this.dataset.h === "full" ? FULL : HALF);
    return rect(VH - h, h);
  }
  return rect(0, 0);
};

// happy-dom has no visual viewport: this one is the layout's until a test moves it.
const view = Object.assign(new EventTarget(), { height: VH, offsetTop: 0 });
Object.defineProperty(globalThis, "visualViewport", { value: view, configurable: true });
Object.defineProperty(globalThis, "innerHeight", { value: VH, configurable: true });

let unmount = () => {};
afterEach(() => unmount());

function open({ held = false, height: first = "half" as Height } = {}) {
  const said: string[] = [];
  function Harness() {
    const [shown, setShown] = useState(true);
    const [height, setHeight] = useState<Height>(first);
    return (
      <PhoneSheet
        open={shown}
        height={height}
        held={held}
        title="Ticket"
        onHeight={(next) => (said.push(next), setHeight(next))}
        onClose={() => (said.push("close"), setShown(false))}
      >
        <p className="body">Ten AAPL at 185.00</p>
        <input aria-label="Quantity" />
      </PhoneSheet>
    );
  }
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  act(() => root.render(<Harness />));
  unmount = () => {
    act(() => root.unmount());
    host.remove();
    unmount = () => {};
  };
  return { said, dialog: host.querySelector("dialog")! };
}

/** A pointer event at `y` (and `x`), stamped `t` ms. */
function pointer(type: string, y: number, t: number, x = VW / 2) {
  const event = new PointerEvent(type, { bubbles: true, clientX: x, clientY: y, pointerId: 1, button: 0 });
  Object.defineProperty(event, "timeStamp", { value: t });
  return event;
}
/** A press on `from`, moved through `path` ([y, t] each), released at the last. */
function drag(from: Element, y: number, path: [number, number][]) {
  act(() => void from.dispatchEvent(pointer("pointerdown", y, 0)));
  for (const [at, t] of path) act(() => void document.dispatchEvent(pointer("pointermove", at, t)));
  const [end, t] = path.at(-1)!;
  act(() => void document.dispatchEvent(pointer("pointerup", end, t)));
}
const grabber = (dialog: Element) => dialog.querySelector('[data-eid="ph.sheet.grabber"]')!;

test("a slow drag up past the middle of half and full snaps full; one down from half shuts it", () => {
  const up = open();
  // From 400 to 700 over a second and more: no flick, past (400 + 800) / 2.
  drag(grabber(up.dialog), 444, [[400, 100], [144, 1100]]);
  expect(up.said).toEqual(["full"]);
  expect(up.dialog.style.height).toBe("");
  unmount();
  const down = open();
  drag(grabber(down.dialog), 444, [[500, 100], [744, 1100]]);
  expect(down.said).toEqual(["close"]);
  expect(down.dialog.open).toBe(false);
});

test("a flick follows its direction: up from half to full short of the middle, down from full to half", () => {
  const up = open();
  drag(up.dialog.querySelector(".ks-head")!, 444, [[436, 100], [424, 110]]);
  expect(up.said).toEqual(["full"]);
  unmount();
  const down = open({ height: "full" });
  drag(grabber(down.dialog), 44, [[52, 100], [64, 110]]);
  expect(down.said).toEqual(["half"]);
});

test("the click a drag's release leaves on the grabber is no tap of it, however late; the next tap and a key's click are", () => {
  const { said, dialog } = open();
  const click = (detail: number) => act(() => void grabber(dialog).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, detail })));
  drag(grabber(dialog), 444, [[400, 100], [144, 1100]]);
  // A busy phone delivers the release's click a quarter second on.
  click(1);
  expect(said).toEqual(["full"]);
  // Enter on the grabber, with no press before it.
  click(0);
  expect(said).toEqual(["full", "half"]);
  // A drag released off the head leaves no click; the tap after it is its own.
  drag(grabber(dialog), 444, [[400, 100], [144, 1100]]);
  act(() => void grabber(dialog).dispatchEvent(pointer("pointerdown", 44, 2000)));
  act(() => void document.dispatchEvent(pointer("pointerup", 44, 2050)));
  click(1);
  expect(said).toEqual(["full", "half", "full", "half"]);
});

test("a drag that starts in the body moves nothing: the body scrolls itself", () => {
  const { said, dialog } = open();
  act(() => void dialog.querySelector(".body")!.dispatchEvent(pointer("pointerdown", 600, 0)));
  act(() => void document.dispatchEvent(pointer("pointermove", 300, 100)));
  expect(dialog.style.height).toBe("");
  act(() => void document.dispatchEvent(pointer("pointerup", 300, 1000)));
  expect(said).toEqual([]);
});

test("opening pushes one history entry, one over the sheet under it, and Back closes the sheet", () => {
  history.replaceState({ sheet: 1 }, "");
  const { said, dialog } = open();
  expect(dialog.open).toBe(true);
  expect(history.state).toEqual({ sheet: 2 });
  act(() => {
    history.replaceState(null, "");
    dispatchEvent(new PopStateEvent("popstate", { state: null }));
  });
  expect(said).toEqual(["close"]);
  expect(dialog.open).toBe(false);
});

test("held, an outside tap and Esc leave it open; not held, an outside tap closes it", () => {
  const held = open({ held: true });
  expect(held.dialog.getAttribute("closedby")).toBe("none");
  act(() => {
    held.dialog.dispatchEvent(pointer("pointerdown", 100, 0));
    held.dialog.dispatchEvent(pointer("pointerup", 100, 50));
  });
  const esc = new Event("cancel", { cancelable: true });
  act(() => void held.dialog.dispatchEvent(esc));
  expect(esc.defaultPrevented).toBe(true);
  // A drag down past what would shut it puts it back at half.
  drag(grabber(held.dialog), 444, [[500, 100], [744, 1100]]);
  expect(held.said).toEqual(["half"]);
  expect(held.dialog.open).toBe(true);
  unmount();
  const free = open();
  expect(free.dialog.getAttribute("closedby")).toBe("any");
  act(() => {
    free.dialog.dispatchEvent(pointer("pointerdown", 100, 0));
    free.dialog.dispatchEvent(pointer("pointerup", 100, 50));
  });
  expect(free.said).toEqual(["close"]);
});

test("--kb is what the visual viewport leaves at the foot while the sheet is open", () => {
  const root = document.documentElement;
  open();
  expect(root.style.getPropertyValue("--kb")).toBe("0px");
  act(() => {
    view.height = VH - 336;
    view.dispatchEvent(new Event("resize"));
  });
  expect(root.style.getPropertyValue("--kb")).toBe("336px");
  // Scrolled by the browser to keep the field in view, the viewport's top moves and the keyboard does not.
  act(() => {
    view.height = VH - 336 - 40;
    view.offsetTop = 40;
    view.dispatchEvent(new Event("scroll"));
  });
  expect(root.style.getPropertyValue("--kb")).toBe("336px");
  unmount();
  expect(root.style.getPropertyValue("--kb")).toBe("");
});
