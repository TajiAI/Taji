import { afterEach, expect, jest, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import { heard } from "@taji/plugin/test";
import { answerCaptures, captured, entering, MAX_EDGE, paneBox, ready, serial, told } from "./capture";

test("a pane under a page is not shown: no rectangle, so the page's pixels are never sent as the pane", () => {
  const pane = (id: string, inert: boolean) => ({
    dataset: { paneId: id },
    closest: (selector: string) => (selector === "[inert]" && inert ? {} : null),
    getBoundingClientRect: () => ({ x: 1.4, y: 2, width: 30, height: 40 }),
  });
  expect(paneBox([pane("1", false)], "1")).toEqual({ x: 1, y: 2, width: 30, height: 40 });
  expect(paneBox([pane("1", true)], "1")).toBeNull();
  expect(paneBox([pane("1", false)], "2")).toBeNull();
});

test("a pane is not taken as drawn while its body fades in: a shot mid-entrance is of dimmed pixels", async () => {
  let frames = 0;
  const next = async () => void frames++;
  const fading = 9;
  const pane = { children: [{ getAnimations: () => [] }, { getAnimations: () => (frames < fading ? [{}] : []) }] };
  const still = { x: 0, y: 0, width: 5, height: 5 };
  expect(await ready(() => still, () => entering(pane), next)).toEqual(still);
  expect(frames).toBe(fading + 2);
  expect(entering(null)).toBe(false);
});

test("a pane is taken as drawn once its rectangle holds for three frames with nothing loading; one not drawn is null at once", async () => {
  const sizes = [10, 20, 30, 30, 30, 30, 99].map((width) => ({ x: 0, y: 0, width, height: 5 }));
  let frames = 0;
  const next = async () => void frames++;
  expect(await ready(() => sizes[Math.min(frames, 6)]!, () => false, next)).toEqual({ x: 0, y: 0, width: 30, height: 5 });
  expect(frames).toBe(5);
  frames = 0;
  let busy = 6;
  const still = { x: 0, y: 0, width: 5, height: 5 };
  expect(await ready(() => still, () => frames < busy, next)).toEqual(still);
  expect(frames).toBe(busy + 2);
  frames = 0;
  expect(await ready(() => null, () => false, next)).toBeNull();
  expect(frames).toBe(0);
});

const rect = { x: 1, y: 2, width: 30, height: 40 };
const boxes: Record<string, typeof rect> = { "1": rect, "2": { x: 5, y: 6, width: 70, height: 80 } };
const box = (pane: string) => boxes[pane] ?? null;
const focused = () => 2;
const shots: unknown[][] = [];
const shot = async (...args: unknown[]) => (shots.push(args), "UE5H");

test("the window is the whole page, a named pane its rectangle, else the focused pane's", async () => {
  shots.length = 0;
  const window = await captured({ id: "a", of: "window", pane: "1" }, shot, box, focused);
  const named = await captured({ id: "b", of: "pane", pane: "1" }, shot, box, focused);
  const focus = await captured({ id: "c", of: "pane", pane: null }, shot, box, focused);
  expect(window).toEqual({ id: "a", png: "UE5H" });
  expect(named).toEqual({ id: "b", png: "UE5H" });
  expect(focus).toEqual({ id: "c", png: "UE5H" });
  expect(shots).toEqual([
    [null, { maxEdge: MAX_EDGE }],
    [rect, { maxEdge: MAX_EDGE }],
    [boxes["2"], { maxEdge: MAX_EDGE }],
  ]);
});

test("a pane not drawn is no_pane, and no shot is taken", async () => {
  shots.length = 0;
  expect(await captured({ id: "d", of: "pane", pane: "9" }, shot, box, focused)).toEqual({ id: "d", error: "no_pane" });
  expect(await captured({ id: "e", of: "pane", pane: null }, shot, box, () => null)).toEqual({ id: "e", error: "no_pane" });
  expect(shots).toEqual([]);
});

test("the window refusing the shot, or no window, is no_window", async () => {
  expect(await captured({ id: "f", of: "window", pane: null }, async () => null, box, focused)).toEqual({ id: "f", error: "no_window" });
  expect(await captured({ id: "g", of: "window", pane: null }, undefined, box, focused)).toEqual({ id: "g", error: "no_window" });
});

// No `taji` bridge on this window: not Electron.
Object.assign(globalThis, { window: globalThis });
const posts: { url: string; body: unknown }[] = [];
const realFetch = globalThis.fetch;
afterEach(() => {
  jest.useRealTimers();
  globalThis.fetch = realFetch;
});

test("outside Taji's window the frame is answered with a ui/captured no_window post", async () => {
  posts.length = 0;
  globalThis.fetch = (async (url: string, init: { body: string }) => {
    posts.push({ url, body: JSON.parse(init.body) });
    return new Response(null, { status: 204 });
  }) as unknown as typeof fetch;
  const stop = answerCaptures();
  heard("changed", { type: "changed", path: "ui/capture", record: { id: "h", of: "window", pane: null } });
  heard("changed", { type: "changed", path: "desks" });
  // The asks are answered in order: the second's post is the mark that a post for `desks` would have come before it.
  heard("changed", { type: "changed", path: "ui/capture", record: { id: "i", of: "window", pane: null } });
  await until(() => posts.length >= 2);
  stop();
  expect(posts).toEqual([
    { url: "/verb/ui/captured", body: { id: "h", error: "no_window" } },
    { url: "/verb/ui/captured", body: { id: "i", error: "no_window" } },
  ]);
});

test("one ask that fails is answered no_window and the next is still taken: the queue never stays rejected", async () => {
  const sent: unknown[] = [];
  const take = serial(
    async (ask: { id: string }) => {
      if (ask.id === "bad") throw new Error("layout read failed");
      return { id: ask.id, png: "UE5H" };
    },
    async (body) => {
      sent.push(body);
      if ((body as { id: string }).id === "late") throw new Error("404 capture");
    },
  );
  take({ id: "bad" });
  take({ id: "late" });
  take({ id: "good" });
  await until(() => sent.length === 3);
  expect(sent).toEqual([{ id: "bad", error: "no_window" }, { id: "late", png: "UE5H" }, { id: "good", png: "UE5H" }]);
});

test("a page without taji.frames answers a text ask no_window, even one that can take a snapshot", async () => {
  posts.length = 0;
  Object.assign(globalThis, { taji: { snapshot: { png: async () => "UE5H" } } });
  globalThis.fetch = (async (url: string, init: { body: string }) => {
    posts.push({ url, body: JSON.parse(init.body) });
    return new Response(null, { status: 204 });
  }) as unknown as typeof fetch;
  const stop = answerCaptures();
  heard("changed", { type: "changed", path: "ui/capture", record: { id: "t", of: "pane", pane: "1", as: "text" } });
  await until(() => posts.length >= 1);
  stop();
  delete (globalThis as { taji?: unknown }).taji;
  expect(posts).toEqual([{ url: "/verb/ui/captured", body: { id: "t", error: "no_window" } }]);
});

test("the window is held awake through each answer, hidden or not, and let go after one that fails", async () => {
  posts.length = 0;
  const said: unknown[] = [];
  let shots = 0;
  const png = async () => {
    said.push("shot");
    if (shots++ === 0) throw new Error("no pixels");
    return "UE5H";
  };
  Object.assign(globalThis, {
    taji: { snapshot: { png, awake: async (on: boolean) => void said.push(on) } },
    document: { querySelectorAll: () => [] },
    requestAnimationFrame: (next: () => void) => queueMicrotask(next),
  });
  globalThis.fetch = (async (url: string, init: { body: string }) => {
    posts.push({ url, body: JSON.parse(init.body) });
    return new Response(null, { status: 204 });
  }) as unknown as typeof fetch;
  const stop = answerCaptures();
  for (const id of ["one", "two"]) heard("changed", { type: "changed", path: "ui/capture", record: { id, of: "window", pane: null, as: "png" } });
  await until(() => posts.length >= 2);
  stop();
  for (const name of ["taji", "document", "requestAnimationFrame"]) delete (globalThis as Record<string, unknown>)[name];
  expect(said).toEqual([true, "shot", false, true, "shot", false]);
  expect(posts.map((post) => post.body)).toEqual([{ id: "one", error: "no_window" }, { id: "two", png: "UE5H" }]);
});

const drawn = { text: "AAPL\t190.10", labels: ["open 189"], truncated: false, drawn_by: { plugin: "scan", source: "written" as const } };
const framedPane = { querySelector: (selector: string) => (selector === "iframe.framed" ? {} : null) } as unknown as HTMLElement;
const paneOf = async (pane: string) => (pane === "1" ? framedPane : null);

test("in Taji's window a framed pane's text is its frame's answer; a pane not drawn is no_pane", async () => {
  const asked: unknown[] = [];
  const of = async (frame: HTMLIFrameElement) => (asked.push(frame), drawn);
  expect(await told({ id: "u", of: "pane", pane: "1", as: "text" }, true, paneOf, focused, of)).toEqual({ id: "u", rendered: drawn });
  expect(asked).toEqual([{}]);
  expect(await told({ id: "v", of: "pane", pane: "9", as: "text" }, true, paneOf, focused, of)).toEqual({ id: "v", error: "no_pane" });
  expect(await told({ id: "w", of: "pane", pane: "1", as: "text" }, false, paneOf, focused, of)).toEqual({ id: "w", error: "no_window" });
});

test("a frame that never answers rendered fails its ask, naming the pane, after the wait; the error is posted and the next ask still taken", async () => {
  jest.useFakeTimers();
  let asked = 0;
  const never = () => (asked++, new Promise<never>(() => undefined));
  const turn = () => new Promise((settled) => setImmediate(settled));
  const taken = async (count: number) => {
    while (asked < count) await turn();
  };
  const failed = told({ id: "x", of: "pane", pane: "1", as: "text" }, true, paneOf, focused, never, 20).catch(String);
  await taken(1);
  jest.advanceTimersByTime(20);
  expect(await failed).toContain("pane 1");
  const sent: unknown[] = [];
  const take = serial((ask: { id: string; of: "pane"; pane: string; as: "text" }) => told(ask, true, paneOf, focused, never, 20), (body) => sent.push(body));
  take({ id: "y", of: "pane", pane: "1", as: "text" });
  take({ id: "z", of: "pane", pane: "9", as: "text" });
  await taken(2);
  jest.advanceTimersByTime(19);
  await turn();
  expect(sent).toEqual([]);
  jest.advanceTimersByTime(1);
  jest.useRealTimers();
  await until(() => sent.length === 2);
  expect(sent).toEqual([{ id: "y", error: "no_window" }, { id: "z", error: "no_pane" }]);
});
