// The live orb's frame loop: live runs it, reduced motion and the unreachable link paint one still frame, a hidden page
// stops it. The canvas's 2D context records the colours each frame paints.
import { registerDom } from "@taji/kit/test/dom";
import { beforeEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");

let reduced = false;
const onMotion: (() => void)[] = [];
window.matchMedia = ((media: string) => ({
  media,
  get matches() {
    return media.includes("reduced-motion") && reduced;
  },
  addEventListener: (_: string, on: () => void) => onMotion.push(on),
  removeEventListener() {},
})) as unknown as typeof window.matchMedia;

let painted = 0;
let colours: string[] = [];
const gradient = { addColorStop: (_: number, colour: string) => colours.push(colour) };
const context = new Proxy({} as Record<string, unknown>, {
  get: (_, key) =>
    key === "fill" ? () => painted++ : key === "createLinearGradient" ? () => gradient : key === "createImageData" ? (w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4) }) : () => {},
  set: () => true,
});
HTMLCanvasElement.prototype.getContext = (() => context) as never;

let next = 0;
const frames = new Map<number, FrameRequestCallback>();
window.requestAnimationFrame = (frame) => (frames.set(++next, frame), next);
window.cancelAnimationFrame = (id) => void frames.delete(id);

let hidden = false;
Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { LiveOrb } = await import("./Orb");

beforeEach(() => {
  painted = 0;
  colours = [];
  frames.clear();
  hidden = false;
});

async function mount() {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  return { root, render: (node: React.ReactNode) => act(async () => root.render(node)) };
}

test("live runs the frame loop and held stops it", async () => {
  const { root, render } = await mount();
  await render(<LiveOrb size={56} live />);
  expect(frames.size).toBe(1);
  await render(<LiveOrb size={56} live={false} />);
  expect(frames.size).toBe(0);
  await render(<LiveOrb size={56} live working />);
  expect(frames.size).toBe(1);
  await act(async () => root.unmount());
  expect(frames.size).toBe(0);
});

test("a hidden page stops the loop and a shown one starts it again", async () => {
  const { root, render } = await mount();
  await render(<LiveOrb size={56} live />);
  hidden = true;
  document.dispatchEvent(new Event("visibilitychange"));
  expect(frames.size).toBe(0);
  hidden = false;
  document.dispatchEvent(new Event("visibilitychange"));
  expect(frames.size).toBe(1);
  await act(async () => root.unmount());
});

test("the unreachable link paints one still grey frame", async () => {
  const { root, render } = await mount();
  await render(<LiveOrb size={56} live link />);
  expect(frames.size).toBe(0);
  expect(painted).toBeGreaterThan(0);
  // the ribbons' stops, after the body's five
  const ribbons = colours.slice(5).map((one) => one.match(/\d+/g)!.slice(0, 3));
  expect(ribbons.length).toBeGreaterThan(0);
  for (const [r, g, b] of ribbons) expect([g, b]).toEqual([r, r]);
  await act(async () => root.unmount());
});

test("under reduced motion the orb paints one frame and starts no loop", async () => {
  reduced = true;
  for (const on of onMotion) on();
  const { root, render } = await mount();
  await render(<LiveOrb size={56} live working />);
  expect(frames.size).toBe(0);
  expect(painted).toBeGreaterThan(0);
  await act(async () => root.unmount());
});
