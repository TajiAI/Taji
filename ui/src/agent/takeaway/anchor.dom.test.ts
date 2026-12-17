// The takeaway's anchors measured off the window's DOM: a pane's box, a level's mark (snapped to a chart tag within 6 px),
// null for what is not drawn, a row's ring kept inside its view; a ring's entrance; and `useMeasured`'s observers, made on first use, re-measuring on what can move an anchor.
import { mountIn, registerDom } from "@taji/kit/test/dom";
import { beforeEach, expect, test } from "bun:test";

registerDom();
let made = 0;
/** Each node's options as a browser holds them: observing a node again replaces them. */
const options = new Map<Node, MutationObserverInit>();
const Observer = globalThis.MutationObserver;
globalThis.MutationObserver = class extends Observer {
  constructor(told: MutationCallback) {
    super(told);
    made += 1;
  }
  override observe(node: Node, init?: MutationObserverInit) {
    options.set(node, init ?? {});
    super.observe(node, init);
  }
  override disconnect() {
    options.clear();
    super.disconnect();
  }
};
// happy-dom's Web Animations reject a cancelled one's `finished`, which nothing awaits: motion's own frame loop instead.
delete (Element.prototype as { animate?: unknown }).animate;
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

const { act, createElement: h } = await import("react");
const { measure, rowPast: past, target, useMeasured, watched } = await import("./anchor");
const { Rings } = await import("./pointing");
type Anchor = import("./anchor").Anchor;
type Box = import("./route").Box;

/** `el` drawn at `box()`, read each time it is measured. */
const at = (el: Element, box: () => Box) => {
  el.getBoundingClientRect = () => {
    const [x, y, width, height] = box();
    return { x, y, left: x, top: y, width, height, right: x + width, bottom: y + height, toJSON: () => ({}) };
  };
};
const one = <E extends Element>(selector: string) => document.querySelector<E & HTMLElement>(selector)!;

/** Chart pane 1 with a level mark at 21478 whose centre sits at its `top`, a tag at `tagY` (none when null), and pane 2. */
function desk(tagY: number | null = null) {
  document.body.innerHTML = `<div class="fr-center"><div class="grid">
    <div class="pane" data-pane-id="1"><div data-eid="pane.axis"><i data-eid="pane.anchor" data-price="21478" style="top:100px"></i></div></div>
    <div class="pane" data-pane-id="2"></div>
  </div></div>`;
  at(one(".pane[data-pane-id='1']"), () => [0, 0, 800, 500]);
  at(one(".pane[data-pane-id='2']"), () => [800, 0, 400, 500]);
  const mark = one<HTMLElement>('[data-eid="pane.anchor"]');
  at(mark, () => [740, Number.parseFloat(mark.style.top) - 9, 60, 18]);
  if (tagY !== null) {
    const tag = document.createElement("span");
    tag.dataset.eid = "pane.layer.tag";
    one('[data-eid="pane.axis"]').append(tag);
    at(tag, () => [744, tagY - 10, 52, 20]);
  }
}

let seen: (Box | null)[] = [];
function Probe({ anchors }: { anchors: Anchor[] }) {
  seen = useMeasured(anchors, target, measure, watched);
  return null;
}
/** `change` made inside `act`, so the re-render the observers' microtask causes lands in it. */
const changed = (change: () => void) => act(async () => change());

const PANE: Anchor = { pane: 1, price: null };
const LEVEL: Anchor = { pane: 1, price: 21478 };

beforeEach(() => desk());

test("no observer exists before the first useMeasured", async () => {
  expect(made).toBe(0);
  await mountIn(h(Probe, { anchors: [PANE] }));
  expect(made).toBeGreaterThan(0);
});

test("a pane's box", () => {
  expect(measure(PANE)).toEqual([0, 0, 800, 500]);
});

test("a level's box is its mark's", () => {
  expect(measure(LEVEL)).toEqual([740, 91, 60, 18]);
});

test("a level snaps to a tag whose centre is 5 px off, not to one 7 px off", () => {
  desk(105);
  expect(measure(LEVEL)).toEqual([744, 95, 52, 20]);
  desk(107);
  expect(measure(LEVEL)).toEqual([740, 91, 60, 18]);
});

test("a missing pane or mark measures null", () => {
  expect(measure({ pane: 9, price: null })).toBeNull();
  expect(measure({ pane: 1, price: 1 })).toBeNull();
  expect(measure({ pane: 2, price: 21478 })).toBeNull();
});

test("a pane gaining inert is measured again, as gone", async () => {
  await mountIn(h(Probe, { anchors: [PANE] }));
  expect(seen).toEqual([[0, 0, 800, 500]]);
  await changed(() => one(".pane[data-pane-id='1']").setAttribute("inert", ""));
  expect(seen).toEqual([null]);
});

test("a mark's top moving is measured again", async () => {
  await mountIn(h(Probe, { anchors: [LEVEL] }));
  expect(seen).toEqual([[740, 91, 60, 18]]);
  await changed(() => {
    one<HTMLElement>('[data-eid="pane.anchor"]').style.top = "200px";
  });
  expect(seen).toEqual([[740, 191, 60, 18]]);
});

test("a missing pane appended to the grid is measured", async () => {
  await mountIn(h(Probe, { anchors: [{ pane: 3, price: null }] }));
  expect(seen).toEqual([null]);
  const pane = document.createElement("div");
  pane.className = "pane";
  pane.dataset.paneId = "3";
  at(pane, () => [0, 500, 1200, 300]);
  await changed(() => one(".grid").append(pane));
  expect(seen).toEqual([[0, 500, 1200, 300]]);
});

test("a level on a pane whose axis mounts after its read answers is measured, its pane measured beside it", async () => {
  one(".pane[data-pane-id='2']").innerHTML = "<div><section></section></div>";
  await mountIn(h(Probe, { anchors: [{ pane: 2, price: 21310 }, { pane: 2, price: null }] }));
  expect(seen).toEqual([null, [800, 0, 400, 500]]);
  expect(options.get(one(".pane[data-pane-id='2']"))?.subtree).toBe(true);
  await changed(() => {
    one(".pane[data-pane-id='2'] section").innerHTML = `<div data-eid="pane.axis"><i data-eid="pane.anchor" data-price="21310"></i></div>`;
    at(one('.pane[data-pane-id="2"] [data-eid="pane.anchor"]'), () => [1100, 50, 30, 16]);
  });
  expect(seen).toEqual([[1100, 50, 30, 16], [800, 0, 400, 500]]);
});

/** Pane 1 holding a scroller drawn at 0,100 800×300 with a row "Positive gamma" at `top`, 20 px tall. */
function rows(top: number) {
  document.body.innerHTML = `<div class="fr-center"><div class="grid">
    <div class="pane" data-pane-id="1"><div class="scroller" style="overflow-y:auto"><div data-row="Positive gamma"></div></div></div>
  </div></div>`;
  at(one(".pane[data-pane-id='1']"), () => [0, 0, 800, 500]);
  at(one(".scroller"), () => [0, 100, 800, 300]);
  at(one("[data-row]"), () => [10, top, 780, 20]);
}
const ROW: Anchor = { pane: 1, price: null, row: "Positive gamma" };

test("a row anchor targets the pane's [data-row] element and measures its box", () => {
  rows(150);
  expect(target(ROW)).toBe(one("[data-row]"));
  expect(measure(ROW)).toEqual([10, 150, 780, 20]);
});

test("a row scrolled out of its pane's view measures the edge strip it went past, and says which", () => {
  rows(40);
  expect(measure(ROW)).toEqual([8, 104, 784, 22]);
  expect(past(ROW)).toBe("up");
  rows(450);
  expect(measure(ROW)).toEqual([8, 374, 784, 22]);
  expect(past(ROW)).toBe("down");
});

test("a row whose ring would cross its view's edge, its centre still in, measures the strip it is going past", () => {
  rows(95);
  expect(measure(ROW)).toEqual([8, 104, 784, 22]);
  expect(past(ROW)).toBe("up");
  rows(102);
  expect(past(ROW)).toBe("up");
  rows(104);
  expect(measure(ROW)).toEqual([10, 104, 780, 20]);
  rows(377);
  expect(past(ROW)).toBe("down");
});

test("a row wider than its view measures its box cut by the view, a ring's outset in", () => {
  rows(150);
  at(one("[data-row]"), () => [-20, 150, 900, 20]);
  expect(measure(ROW)).toEqual([4, 150, 792, 20]);
});

test("a ring enters by a pixel outset, never a scale", async () => {
  const host = await mountIn(h(Rings, { tone: "up", boxes: [[100, 200, 300, 20]], glows: [null], eid: "ring" }));
  const ring = host.querySelector<HTMLElement>(".pt-ring")!;
  expect(ring.style.transform).not.toContain("scale");
  expect(ring.style.getPropertyValue("--out")).toBe("12px");
});

test("a row not in the pane measures null", () => {
  rows(150);
  expect(target({ pane: 1, price: null, row: "Negative gamma" })).toBeNull();
  expect(measure({ pane: 1, price: null, row: "Negative gamma" })).toBeNull();
  expect(past({ pane: 1, price: null, row: "Negative gamma" })).toBeNull();
});
