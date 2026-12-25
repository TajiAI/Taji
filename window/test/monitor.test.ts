import { expect, test } from "bun:test";
import type { Rect } from "../src/agent";
import { MAX_OPEN, monitorAskOf, monitors, placed, type MonitorWindow } from "../src/monitor";

const MAIN: Rect = { x: 0, y: 25, width: 1440, height: 875 };
const SECOND: Rect = { x: 1440, y: 0, width: 1920, height: 1080 };
const on = (r: Rect) => (r.x >= SECOND.x ? SECOND : MAIN);
const DEFAULT = { x: 550, y: 343, width: 340, height: 240 };

/** A window whose `closed` fires when the test says, as Electron's does after `close()` returns. */
function fake() {
  const closed: (() => void)[] = [];
  const window = {
    closes: 0,
    onTop: true,
    on: (_event: "closed", listener: () => void) => void closed.push(listener),
    close: () => void window.closes++,
    setAlwaysOnTop: (onTop: boolean) => void (window.onTop = onTop),
    gone: () => closed.forEach((listener) => listener()),
  } satisfies MonitorWindow & Record<string, unknown>;
  return window;
}
const ask = (pane: number) => ({ desk: "d", pane, title: `Pane ${pane}` });

test("monitorAskOf keeps desk, pane and title, drops extra members and clips the title", () => {
  expect(monitorAskOf({ desk: "desk-1", pane: 7, title: "SPY", extra: 1 })).toEqual({ desk: "desk-1", pane: 7, title: "SPY" });
  expect(monitorAskOf({ desk: "d", pane: 0, title: "a".repeat(200) })?.title).toBe("a".repeat(128));
});

test("monitorAskOf rejects missing or malformed fields", () => {
  for (const bad of [
    null,
    "desk",
    {},
    { desk: "d", pane: 1 },
    { desk: "d", title: "t" },
    { pane: 1, title: "t" },
    { desk: "", pane: 1, title: "t" },
    { desk: "d/1", pane: 1, title: "t" },
    { desk: "a".repeat(129), pane: 1, title: "t" },
    { desk: "d", pane: "1", title: "t" },
    { desk: "d", pane: 1.5, title: "t" },
    { desk: "d", pane: -1, title: "t" },
    { desk: "d", pane: 1, title: "" },
    { desk: "d", pane: 1, title: 4 },
  ]) {
    expect(monitorAskOf(bad)).toBeNull();
  }
});

test("kept bounds on a display that exists are reused, else the compact default is centred", () => {
  const kept = { x: 2000, y: 100, width: 260, height: 160 };
  expect(placed(kept, on, MAIN, [])).toEqual(kept);
  for (const bad of [null, "x", { x: 4000, y: 100, width: 340, height: 240 }, { x: 0, y: 30, width: 259, height: 240 }, { x: 0, y: 30, width: 340, height: 159 }, { x: 0, y: 30, width: Number.NaN, height: 240 }]) {
    expect(placed(bad, on, MAIN, [])).toEqual(DEFAULT);
  }
  expect(placed(null, on, { x: 0, y: 0, width: 300, height: 200 }, [])).toEqual({ x: 0, y: 0, width: 300, height: 200 });
});

test("a window opens clear of those already where it would, on its display", () => {
  const at = (kept: Rect | null, open: Rect[]) => {
    const { x, y } = placed(kept, on, MAIN, open);
    return [x, y];
  };
  const kept = { x: 100, y: 100, width: 340, height: 240 };
  const by = (d: number) => ({ ...kept, x: 100 + d, y: 100 + d });
  expect(at(kept, [])).toEqual([100, 100]);
  expect(at(kept, [kept])).toEqual([124, 124]);
  expect(at(kept, [by(24), kept, by(48)])).toEqual([172, 172]);
  // The middle one closed: its place is free.
  expect(at(kept, [kept, by(48)])).toEqual([124, 124]);
  // A display scaled by a fraction gives a window back a pixel off.
  expect(at(kept, [by(1)])).toEqual([124, 124]);
  expect(at(kept, [{ ...kept, x: 600 }])).toEqual([100, 100]);
  expect(at(null, [DEFAULT])).toEqual([574, 367]);
  const corner = { ...kept, x: SECOND.x + SECOND.width - 340, y: SECOND.y + SECOND.height - 240 };
  expect(at(corner, [corner])).toEqual([corner.x - 24, corner.y - 24]);
});

test("a pane holds one window, and a fifth pane is refused without one being made", () => {
  const held = monitors<ReturnType<typeof fake>>();
  const first = held.open(ask(1), fake)!;
  expect(first.opened).toBe(true);
  expect(held.open(ask(1), fake)).toEqual({ window: first.window, opened: false });
  for (let pane = 2; pane <= MAX_OPEN; pane++) held.open(ask(pane), fake);
  let made = 0;
  expect(held.open(ask(MAX_OPEN + 1), () => (made++, fake()))).toBeNull();
  expect(made).toBe(0);
  expect(held.open(ask(1), fake)?.opened).toBe(false);
  first.window.gone();
  expect(held.open(ask(MAX_OPEN + 1), fake)?.opened).toBe(true);
});

test("setOnTop toggles its pane's window on a boolean alone", () => {
  const held = monitors<ReturnType<typeof fake>>();
  const { window } = held.open(ask(1), fake)!;
  held.setOnTop(1, false);
  expect(window.onTop).toBe(false);
  held.setOnTop(1, "true");
  held.setOnTop(2, true);
  expect(window.onTop).toBe(false);
  held.setOnTop(1, true);
  expect(window.onTop).toBe(true);
});

test("closeAll closes each window once and forgets it at once", () => {
  const held = monitors<ReturnType<typeof fake>>();
  const [a, b] = [held.open(ask(1), fake)!.window, held.open(ask(2), fake)!.window];
  expect(held.list()).toEqual([ask(1), ask(2)]);
  held.closeAll();
  expect([a.closes, b.closes, held.get(1)]).toEqual([1, 1, null]);
  // The pane popped out again before the first window's `closed`: that event leaves the new one held.
  const again = held.open(ask(1), fake)!.window;
  a.gone();
  expect(held.get(1)).toBe(again);
  held.closeAll();
  held.closeAll();
  expect([a.closes, b.closes, again.closes]).toEqual([1, 1, 1]);
  expect(held.list()).toEqual([]);
});
