import { afterEach, expect, test } from "bun:test";
import { heard } from "@taji/plugin/test";
import { answerCaptures, captured, MAX_EDGE, paneBox, serial } from "./capture";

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
afterEach(() => void (globalThis.fetch = realFetch));

test("outside Taji's window the frame is answered with a ui/captured no_window post", async () => {
  posts.length = 0;
  globalThis.fetch = (async (url: string, init: { body: string }) => {
    posts.push({ url, body: JSON.parse(init.body) });
    return new Response(null, { status: 204 });
  }) as unknown as typeof fetch;
  const stop = answerCaptures();
  heard("changed", { type: "changed", path: "ui/capture", record: { id: "h", of: "window", pane: null } });
  heard("changed", { type: "changed", path: "desks" });
  await new Promise((wake) => setTimeout(wake, 10));
  stop();
  expect(posts).toEqual([{ url: "/verb/ui/captured", body: { id: "h", error: "no_window" } }]);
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
  await new Promise((wake) => setTimeout(wake, 10));
  expect(sent).toEqual([{ id: "bad", error: "no_window" }, { id: "late", png: "UE5H" }, { id: "good", png: "UE5H" }]);
});
