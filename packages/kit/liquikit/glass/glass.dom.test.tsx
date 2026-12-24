// The glass's sync, asked between a commit and its effects.
import { expect, test } from "bun:test";
import { registerDom } from "../../test/dom";

registerDom();
// The frames motion's loop waits on, run when the test says: motion takes `requestAnimationFrame` as it loads.
const frames: FrameRequestCallback[] = [];
globalThis.requestAnimationFrame = (callback) => frames.push(callback);
const { act, useLayoutEffect } = await import("react");
const { createRoot } = await import("react-dom/client");
const { motionValue } = await import("motion/react");
const { Glass } = await import("./glass");
const { GlassPane } = await import("./glass-pane");
const { defaultLens } = await import("./presets");

const runFrames = () => {
  for (const callback of frames.splice(0)) callback(performance.now());
};

// An overlay that landed after a commit's layout effects and before its passive ones asked for a sync the passive cleanup
// then cancelled: the glass drew it only when something else woke the frame loop, so a page's look hung on that order.
test("a sync asked between a commit and its effects is drawn at the next frame", async () => {
  const tint = motionValue(0);
  const Asker = ({ to }: { to: number }) => {
    useLayoutEffect(() => tint.set(to), [to]);
    return null;
  };
  const draw = (saturate: number, to: number) => (
    <>
      <Glass width={200} height={100} x={0} y={0} lensWidth={200} lensHeight={100} lensRadius={12} lens={defaultLens} tintOpacity={tint} tintSaturate={saturate} />
      <Asker to={to} />
    </>
  );
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(draw(1, 0)));
  runFrames();
  // A new saturation is a new sync, so the glass's subscribing effect runs again after the tint is set.
  await act(async () => root.render(draw(2, 1)));
  runFrames();
  expect(host.querySelector<HTMLElement>(".glass__tint")!.style.opacity).toBe("1");
  await act(async () => root.unmount());
  host.remove();
});

// Every pane set a 900 ms timer to end a liveness it never had, so it updated itself long after it was drawn.
test("a pane at rest waits on no timer", async () => {
  const real = globalThis.setTimeout;
  const waits: (number | undefined)[] = [];
  globalThis.setTimeout = ((_: () => void, ms?: number) => waits.push(ms)) as unknown as typeof setTimeout;
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<GlassPane />));
  globalThis.setTimeout = real;
  expect(host.childElementCount).toBe(1);
  expect(waits).toEqual([]);
  await act(async () => root.unmount());
  host.remove();
});
