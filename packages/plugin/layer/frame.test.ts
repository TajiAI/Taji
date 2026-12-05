// A custom builder over a real MessageChannel: the host's `frameBuilder` and the frame's `serveLayer` in one realm, the
// iframe and its window faked: its `postMessage` dispatches on this realm as the frame's window would hear it.
import { afterEach, beforeEach, expect, test } from "bun:test";
import { frameBuilder } from "./frame";
import type { Input, Shapes } from "./index";
import { serveLayer } from "./serve";

type FakeFrame = { attrs: Record<string, string>; src: string; hidden: boolean; removed: boolean; targets: string[]; load(): void };

const PARENT = { name: "the host window" };
let frames: FakeFrame[] = [];
const g = globalThis as Record<string, unknown>;

/** A message event as the frame's window dispatches it. */
const heard = (data: unknown, source: unknown, ports: MessagePort[] = []) => dispatchEvent(Object.assign(new Event("message"), { data, source, ports }));

beforeEach(() => {
  frames = [];
  g.parent = PARENT;
  g.document = {
    createElement(tag: string) {
      expect(tag).toBe("iframe");
      const loads: (() => void)[] = [];
      const frame: FakeFrame & Record<string, unknown> = {
        attrs: {},
        src: "",
        hidden: false,
        removed: false,
        targets: [],
        setAttribute: (k: string, v: string) => void (frame.attrs[k] = v),
        addEventListener: (type: string, on: () => void) => void (type === "load" && loads.push(on)),
        remove: () => void (frame.removed = true),
        contentWindow: {
          postMessage(data: unknown, target: string, transfer: MessagePort[]) {
            frame.targets.push(target);
            heard(data, PARENT, transfer);
          },
        },
        load: () => loads.forEach((on) => on()),
      };
      frames.push(frame);
      return frame;
    },
    body: { append() {} },
  };
});

afterEach(() => {
  delete g.document;
  delete g.parent;
});

const rows = { length: 2, price: Float64Array.of(6000, 6010) };
const input = (x1: number) => ({ rows, units: {}, view: { x0: 0, x1, y0: 0, y1: 1 }, lod: { msPerPx: 1, pricePerPx: 1 }, style: {}, tokens: { up: 1, down: 2, ink: 3, accent: 4, muted: 5 } }) as unknown as Input<never>;
const rect = (i: Input<never>, row = 0): Shapes => ({
  rects: { x0: Float64Array.of(0), x1: Float64Array.of(i.view.x1), y0: Float64Array.of(0), y1: Float64Array.of(1), rgba: Uint32Array.of(i.tokens.up), row: Uint32Array.of(row) },
});

test("a build crosses the port and back: the frame is hidden and sandboxed, its port posted to any origin, and the host listens on no window", async () => {
  serveLayer({ build: (i) => rect(i) });
  const listened: string[] = [];
  const add = globalThis.addEventListener;
  globalThis.addEventListener = ((type: string) => void listened.push(type)) as typeof add;
  const b = frameBuilder("/plugin/x/layer/a");
  const [f] = frames;
  expect([f!.attrs.sandbox, f!.src, f!.hidden]).toEqual(["allow-scripts", "/plugin/x/layer/a", true]);
  f!.load();
  expect(f!.targets).toEqual(["*"]);
  const shapes = await b.build(input(9));
  globalThis.addEventListener = add;
  expect(listened).toEqual([]);
  expect([...shapes.rects!.x1]).toEqual([9]);
  expect(shapes.rects!.x1).toBeInstanceOf(Float64Array);
  expect(b.lastMs).toBeGreaterThanOrEqual(0);
  b.dispose();
});

test("serveLayer takes only the parent's taji.layer message", async () => {
  const b = frameBuilder("/plugin/x/layer/b");
  serveLayer({ build: (i) => rect(i) });
  const stray = new MessageChannel();
  heard({ type: "taji.layer" }, { name: "another window" }, [stray.port2]);
  heard({ type: "other" }, PARENT, [new MessageChannel().port2]);
  frames[0]!.load();
  expect((await b.build(input(3))).rects!.x1[0]).toBe(3);
  stray.port1.close();
  b.dispose();
});

test("the frame's arrays are transferred; the host's rows are cloned and stay its own", async () => {
  let made: Shapes | null = null;
  const b = frameBuilder("/plugin/x/layer/c");
  serveLayer({ build: (i) => (made = rect(i)) });
  frames[0]!.load();
  await b.build(input(5));
  expect(made!.rects!.x0.byteLength).toBe(0);
  expect([...rows.price]).toEqual([6000, 6010]);
  b.dispose();
});

test("a newer input replaces a queued one: one build in flight, every waiter answered by the newest", async () => {
  const built: number[] = [];
  const b = frameBuilder("/plugin/x/layer/d");
  serveLayer({ build: (i) => (built.push(i.view.x1), rect(i)) });
  const early = [b.build(input(1)), b.build(input(2))];
  frames[0]!.load();
  const x1 = async (p: Promise<Shapes> | Shapes) => (await p).rects!.x1[0];
  expect(await Promise.all(early.map(x1))).toEqual([2, 2]);
  const later = [b.build(input(3)), b.build(input(4)), b.build(input(5))];
  expect(await Promise.all(later.map(x1))).toEqual([3, 5, 5]);
  expect(built).toEqual([2, 3, 5]);
  b.dispose();
});

test("the host checks every answer, and a builder's throw arrives as its message", async () => {
  const b = frameBuilder("/plugin/x/layer/e");
  serveLayer({
    build(i) {
      if (i.view.x1 === 0) throw new Error("no view");
      return rect(i, 7);
    },
  });
  frames[0]!.load();
  await expect(b.build(input(1))).rejects.toThrow("rects: row 7 is past the 2 rows served");
  await expect(b.build(input(0))).rejects.toThrow("no view");
  b.dispose();
});

test("panes drawing one layer share its frame; the last dispose removes it", async () => {
  const [one, two] = [frameBuilder("/plugin/x/layer/f"), frameBuilder("/plugin/x/layer/f")];
  serveLayer({ build: (i) => rect(i) });
  expect(frames).toHaveLength(1);
  frames[0]!.load();
  expect(await Promise.all([one.build(input(1)), two.build(input(2))].map(async (p) => (await p).rects!.x1[0]))).toEqual([1, 2]);
  one.dispose();
  expect(frames[0]!.removed).toBe(false);
  two.dispose();
  expect(frames[0]!.removed).toBe(true);
  frameBuilder("/plugin/x/layer/f").dispose();
  expect(frames).toHaveLength(2);
});

test("lastMs is the last build's round trip", async () => {
  const b = frameBuilder("/plugin/x/layer/g");
  serveLayer({
    build(i) {
      const until = performance.now() + 60;
      while (performance.now() < until);
      return rect(i);
    },
  });
  frames[0]!.load();
  await b.build(input(1));
  expect(b.lastMs).toBeGreaterThanOrEqual(50);
  b.dispose();
});
