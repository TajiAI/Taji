import { expect, test } from "bun:test";
import { crashedIfStillHung, GRACE, stopFrames } from "../src/hung";

/** A page's contents with its events said by hand, and a clock that fires a timer when told. */
function page() {
  const heard: Record<string, () => void> = {};
  const timers = new Map<number, () => void>();
  let next = 0;
  const contents = {
    crashed: 0,
    destroyed: false,
    isDestroyed: () => contents.destroyed,
    on: (event: "unresponsive" | "responsive", listener: () => void) => void (heard[event] = listener),
    forcefullyCrashRenderer: () => void contents.crashed++,
  };
  const clock = {
    set: (fn: () => void, ms: number) => (expect(ms).toBe(GRACE), timers.set(++next, fn), next),
    clear: (id: number) => void timers.delete(id),
  };
  crashedIfStillHung(contents, clock);
  return { contents, heard, timers, pass: () => timers.forEach((fn, id) => (timers.delete(id), fn())) };
}

test("a renderer still hung after the grace period is crashed, which the window's crash handler recovers", () => {
  const hung = page();
  hung.heard.unresponsive?.();
  expect(hung.contents.crashed).toBe(0);
  hung.pass();
  expect(hung.contents.crashed).toBe(1);
});

test("a renderer that answers within the grace period is left alone", () => {
  const slow = page();
  slow.heard.unresponsive?.();
  slow.heard.responsive?.();
  slow.pass();
  expect(slow.contents.crashed).toBe(0);
});

test("a second hang event does not stack a second crash", () => {
  const hung = page();
  hung.heard.unresponsive?.();
  hung.heard.unresponsive?.();
  hung.pass();
  expect(hung.contents.crashed).toBe(1);
});

test("a window closed while its renderer hung crashes nothing", () => {
  const closed = page();
  closed.heard.unresponsive?.();
  closed.contents.destroyed = true;
  closed.pass();
  expect(closed.contents.crashed).toBe(0);
});

test("a page that hangs again after being crashed and reloaded is crashed again", () => {
  const hung = page();
  hung.heard.unresponsive?.();
  hung.pass();
  hung.heard.unresponsive?.();
  hung.pass();
  expect(hung.contents.crashed).toBe(2);
});

test("a stop kills the processes of that plugin's frames alone, never the page's, and names the plugins they held", () => {
  const killed: number[] = [];
  const frames = [
    { url: "http://127.0.0.1:7790/app/", osProcessId: 10 },
    { url: "http://loop.localhost:7790/plugin/loop/frame", osProcessId: 21 },
    { url: "http://loop.localhost:7790/plugin/loop/layer/band", osProcessId: 21 },
    { url: "http://tick.localhost:7790/plugin/tick/frame", osProcessId: 22 },
    { url: "http://127.0.0.1:7790/plugin/loop/frame", osProcessId: 10 },
    { url: "http://a_b.localhost:7790/plugin/a_b/frame", osProcessId: 23 },
  ];
  expect(stopFrames(frames, 10, "loop", (pid) => killed.push(pid))).toEqual(["loop"]);
  expect(killed).toEqual([21]);
  expect(stopFrames(frames, 10, "a_b", (pid) => killed.push(pid))).toEqual(["a_b"]);
  expect(stopFrames([...frames, { url: "http://loop.localhost:7790/plugin/tick/frame", osProcessId: 21 }], 10, "loop", (pid) => killed.push(pid))).toEqual(["loop", "tick"]);
  expect(stopFrames(frames, 10, "nobody", (pid) => killed.push(pid))).toEqual([]);
  expect(stopFrames(frames, 10, { id: "loop" }, (pid) => killed.push(pid))).toEqual([]);
  expect(killed).toEqual([21, 23, 21]);
});
