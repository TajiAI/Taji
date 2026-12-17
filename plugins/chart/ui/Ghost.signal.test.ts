import { expect, test } from "bun:test";
import type { ReactElement } from "react";
import { mockModule } from "@taji/kit/test/mockModule";

/** Components mounted outside React: each store's wake renders its own component again when its snapshot moved, as React does, and nothing else. */
type Slot = { sub?: unknown; unsub?: () => void; snap?: () => unknown; value?: unknown };
let current: { slots: Slot[]; at: number; render: () => void } | null = null;
const react = await mockModule<typeof import("react")>("react", () => ({
  useSyncExternalStore: (sub: (wake: () => void) => () => void, snap: () => unknown) => {
    const harness = current!;
    const one = (harness.slots[harness.at++] ??= {});
    one.snap = snap;
    one.value = snap();
    if (one.sub !== sub) {
      one.unsub?.();
      one.sub = sub;
      one.unsub = sub(() => {
        if (!Object.is(one.snap!(), one.value)) harness.render();
      });
    }
    return one.value;
  },
}));
function mount(component: () => ReactElement | null) {
  const seen = { renders: 0, out: null as ReactElement | null };
  const harness = {
    slots: [] as Slot[],
    at: 0,
    render: () => {
      [current, harness.at] = [harness, 0];
      seen.renders++;
      seen.out = component();
      current = null;
    },
  };
  harness.render();
  return seen;
}

const { createElement } = react;
const { renderToStaticMarkup } = await import("react-dom/server");
const { signal } = await import("./frames");
const { default: Ghost } = await import("./Ghost");
type Props = Parameters<typeof Ghost>[0];
/** The component `memo` wraps, rendered by the harness as React would render it. */
const inner = (Ghost as unknown as { type: (props: Props) => ReactElement | null }).type;
const markup = (out: ReactElement | null) => (out ? renderToStaticMarkup(createElement("svg", null, out)) : "");

const band = { top: 0, h: 400 };
const edge = { i0: 0, i1: 80, p0: 0, p1: 400 };
const line = (i: number, price: number) => ({ kind: "trendline", a: { i: 1, price: 10 }, b: { i, price } }) as never;

test("a stroke re-renders a gesture's ghost, where the pointer now has it; a pane render with the same props passes it by", () => {
  // Memoized: the pane's renders at a gesture's start, a landed point and its end leave a ghost whose props held.
  expect((Ghost as unknown as { $$typeof: symbol; compare: unknown }).$$typeof).toBe(Symbol.for("react.memo"));
  expect((Ghost as unknown as { compare: unknown }).compare).toBeNull();
  const [camera, stroke] = [signal(), signal()];
  const view = { current: { x: (i: number) => i * 10, y: (p: number) => p, w: 800, band, edge: () => edge } };
  const gesture = { shape: line(2, 20) };
  const props: Props = { shape: () => gesture.shape, view, camera, stroke };
  const ghost = mount(() => inner(props));
  expect(markup(ghost.out)).toContain('x2="20" y2="20"');
  gesture.shape = line(5, 30);
  stroke.fire();
  expect(ghost.renders).toBe(2);
  expect(markup(ghost.out)).toContain('x2="50" y2="30"');
});

test("a camera frame moves every ghost with the scales it reads off the view, a still one too; a stroke leaves a still one", () => {
  const [camera, stroke] = [signal(), signal()];
  const view = { current: { x: (i: number) => i * 10, y: (p: number) => p, w: 800, band, edge: () => edge } };
  const ghost = mount(() => inner({ shape: line(2, 20), view, camera, stroke }));
  stroke.fire();
  expect(ghost.renders).toBe(1);
  // A tick fit the price again mid-drag: the camera fires with the scales moved under the ghost.
  view.current = { ...view.current, y: (p: number) => 2 * p };
  camera.fire();
  expect(ghost.renders).toBe(2);
  expect(markup(ghost.out)).toContain('x2="20" y2="40"');
});
