import { expect, test } from "bun:test";
import { chatAskOf, placed, type Rect } from "../src/agent";

const MAIN: Rect = { x: 0, y: 25, width: 1440, height: 875 };
const SECOND: Rect = { x: 1440, y: 0, width: 1920, height: 1080 };
/** Electron's `getDisplayMatching`: the display most overlapped, else the nearest, here by left edge. */
const on = (r: Rect) => (r.x >= SECOND.x ? SECOND : MAIN);

test("kept bounds on a display that exists are reused as kept", () => {
  const kept = { x: 2000, y: 100, width: 500, height: 800 };
  expect(placed(kept, on, MAIN)).toEqual(kept);
});

test("kept bounds on a display since unplugged fall back to the default, centred on the main window's display", () => {
  expect(placed({ x: 4000, y: 100, width: 500, height: 800 }, on, MAIN)).toEqual({ x: 500, y: 83, width: 440, height: 760 });
});

test("nothing kept, a malformed value or one under the minimum width takes the default", () => {
  const fallback = placed(null, on, MAIN);
  expect(fallback).toEqual({ x: 500, y: 83, width: 440, height: 760 });
  for (const kept of [undefined, "x", { x: 0, y: 0, width: 500 }, { x: 0, y: 30, width: Number.NaN, height: 500 }, { x: 0, y: 30, width: 200, height: 500 }]) {
    expect(placed(kept, on, MAIN)).toEqual(fallback);
  }
});

test("the default fits a display smaller than it", () => {
  expect(placed(null, on, { x: 0, y: 0, width: 400, height: 600 })).toEqual({ x: 0, y: 0, width: 400, height: 600 });
});

test("chatAskOf accepts a session or fresh ask and drops extra members", () => {
  expect(chatAskOf({ desk: "desk-1", agent: "claude_code:v1.2", session: "s_1.2:3-4", extra: 1, beside: true })).toEqual({
    desk: "desk-1",
    agent: "claude_code:v1.2",
    session: "s_1.2:3-4",
  });
  expect(chatAskOf({ desk: "d", agent: "a", fresh: true, extra: "x" })).toEqual({ desk: "d", agent: "a", fresh: true });
  expect(chatAskOf({ desk: "d", agent: "a", session: "s", fresh: true })).toEqual({ desk: "d", agent: "a", session: "s" });
  const max = "a".repeat(128);
  expect(chatAskOf({ desk: max, agent: max, session: max })).toEqual({ desk: max, agent: max, session: max });
});

test("chatAskOf rejects missing, malformed or overlong fields", () => {
  const over = "a".repeat(129);
  for (const bad of [
    null,
    undefined,
    "desk",
    42,
    {},
    { desk: "d", agent: "a" },
    { desk: "d", agent: "a", fresh: false },
    { desk: "d", agent: "a", fresh: 1 },
    { desk: "", agent: "a", fresh: true },
    { desk: "d", agent: "", fresh: true },
    { desk: "d", agent: "a", session: "" },
    { desk: over, agent: "a", fresh: true },
    { desk: "d", agent: over, fresh: true },
    { desk: "d", agent: "a", session: over },
    { desk: "d/1", agent: "a", fresh: true },
    { desk: "d", agent: "a b", fresh: true },
    { desk: "d", agent: "a", session: "s?x=1" },
    { desk: 1, agent: "a", fresh: true },
  ]) {
    expect(chatAskOf(bad)).toBeNull();
  }
});
