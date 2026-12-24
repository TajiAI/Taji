// The tick cue's direction, its fade, and reduced motion's held ink.
import { afterEach, expect, test } from "bun:test";
import { played, registerDom } from "../test/dom";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { MotionConfig } = await import("motion/react");
const { default: Tick } = await import("./Tick");

document.documentElement.style.setProperty("--dur-2", "40ms");

let root: ReturnType<typeof createRoot>;
const spare: ReturnType<typeof createRoot>[] = [];
/** Renders `values` in turn, each a commit, reduced motion `reduced`; the span. */
async function ticked(values: (number | null)[], reduced: "always" | "never") {
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  for (const value of values)
    await act(async () =>
      root.render(
        <MotionConfig reducedMotion={reduced}>
          <Tick value={value}>{String(value)}</Tick>
        </MotionConfig>,
      ),
    );
  return host.querySelector<HTMLElement>(".tick")!;
}
afterEach(async () => {
  await act(async () => [root, ...spare.splice(0)].forEach((one) => one.unmount()));
  document.body.innerHTML = "";
});

test("a first value and an unmoved one cue nothing; a rise cues up, a fall down", async () => {
  expect((await ticked([10], "never")).dataset.tick).toBeUndefined();
  await act(async () => root.unmount());
  expect((await ticked([10, 10], "never")).dataset.tick).toBeUndefined();
  await act(async () => root.unmount());
  expect((await ticked([10, 10.5], "never")).dataset.tick).toBe("up");
  await act(async () => root.unmount());
  expect((await ticked([10, 10.5, 10.25], "never")).dataset.tick).toBe("down");
});

test("the ink fades back to the figure's own colour", async () => {
  const span = await ticked([10, 11], "never");
  expect(span.dataset.tick).toBe("up");
  await played(() => span.style.getPropertyValue("--tick-k") === "0");
});

test("under reduced motion the ink holds, unfaded, until the next move", async () => {
  const span = await ticked([10, 11], "always");
  spare.push(root);
  // A fade started after the held one's would have ended first: its end is the marker.
  const fading = await ticked([10, 11], "never");
  await played(() => fading.style.getPropertyValue("--tick-k") === "0");
  expect([span.dataset.tick, span.style.getPropertyValue("--tick-k")]).toEqual(["up", "1"]);
});

test("a move to or from no value clears the cue: a dash has no direction", async () => {
  expect((await ticked([10, 11, null], "always")).dataset.tick).toBeUndefined();
  await act(async () => root.unmount());
  expect((await ticked([null, 11], "never")).dataset.tick).toBeUndefined();
});
