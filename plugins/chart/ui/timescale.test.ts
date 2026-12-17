import { expect, test } from "bun:test";
import { indexOf, timeAt } from "./frame";
import { DEFAULT_SPACING, MIN_SPACING, RIGHT_PAD, rangeFrame, TimeScale } from "./timescale";

const PLOT = 1000;
const FRAME = PLOT / DEFAULT_SPACING;
const scale = (count: number, w = PLOT) => {
  const time = new TimeScale();
  time.size(w, count);
  return time;
};

// The Alt+R at both plot widths: 6 px a bar, the last bar 63 px in.
for (const w of [1435, 935]) {
  test(`at a ${w} px plot the default frame is 6 px a bar, the last bar 63 px in from the right edge`, () => {
    const time = scale(2000, w);
    expect(Math.abs(time.spacing - 6)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(w - time.x(1999) - 63)).toBeLessThanOrEqual(0.5);
  });
}

test("a history shorter than the default frame starts at the left edge", () => {
  const time = scale(50);
  expect(time.window()[0]).toBe(0);
  expect(time.window()[1]).toBeCloseTo(49 + RIGHT_PAD, 9);
});

test("the default frame leaves RIGHT_PAD bars of empty after the last bar, which is whole", () => {
  const time = scale(500);
  const [i0, i1] = time.window();
  expect(i1 - i0).toBeCloseTo(FRAME, 9);
  expect(i1 - 499).toBeCloseTo(RIGHT_PAD, 9);
  expect(time.x(499) + time.spacing / 2).toBeLessThanOrEqual(PLOT);
  expect(PLOT - time.x(499)).toBeCloseTo(RIGHT_PAD * time.spacing, 6);
});

for (const factor of [1, 4]) {
  test(`at zoom ${factor} the pan reaches the last bar at the left edge and no further`, () => {
    const time = scale(500);
    time.zoom(factor, PLOT);
    time.scroll(-1e9);
    expect(time.x(499)).toBeGreaterThanOrEqual(0);
    expect(time.x(499)).toBeCloseTo(time.spacing / 2, 6);
    // Any pan short of the limit is the user's own.
    const at = time.window()[0];
    time.scroll(10);
    expect(time.window()[0]).toBeCloseTo(at - 10 / time.spacing, 9);
  });
}

test("on a short history the pan stops one default window of empty before the first bar", () => {
  const time = scale(50);
  time.scroll(1e9);
  expect(time.window()[0]).toBeCloseTo(-(49 + RIGHT_PAD), 6);
});

for (const factor of [1, 4]) {
  test(`at zoom ${factor} on 32,500 bars the pan reaches bar 0 and stops one window before it`, () => {
    const time = scale(32_500);
    time.zoom(factor, PLOT);
    time.frame(0, time.w / time.spacing);
    expect(time.window()[0]).toBeCloseTo(0, 6);
    time.scroll(1e9);
    expect(time.window()[0]).toBeCloseTo(-FRAME, 6);
  });
}

test("a frame is the window it names, and a drag moves it by the pointer's travel in bars", () => {
  const time = scale(500);
  time.frame(100.5, 300);
  expect(time.window()[0]).toBeCloseTo(100.5, 9);
  expect(time.window()[1]).toBeCloseTo(300, 9);
  time.startScroll(400);
  time.scrollTo(400 + 10 * time.spacing);
  time.scrollTo(400 + 20 * time.spacing);
  time.endScroll();
  expect(time.window()[0]).toBeCloseTo(80.5, 9);
  // Over once ended.
  time.scrollTo(0);
  expect(time.window()[0]).toBeCloseTo(80.5, 9);
});

test("a zoom keeps the bar under its point; about the right edge the right edge holds", () => {
  const time = scale(500);
  const under = time.index(300);
  time.zoom(1.5, 300);
  expect(time.index(300)).toBeCloseTo(under, 9);
  const right = time.window()[1];
  time.zoom(0.5, PLOT);
  expect(time.window()[1]).toBeCloseTo(right, 9);
});

test("a bar stays half a pixel to half the plot wide", () => {
  const time = scale(32_500);
  time.zoom(1e-6, PLOT);
  expect(time.spacing).toBe(MIN_SPACING);
  time.zoom(1e6, PLOT);
  expect(time.spacing).toBe(PLOT / 2);
});

test("the time axis dragged keeps the bar under the pointer and the right edge", () => {
  const time = scale(500);
  const [spacing, right] = [time.spacing, time.window()[1]];
  time.startScale(PLOT - 400);
  time.scaleTo(PLOT - 500);
  expect(time.spacing).toBeCloseTo(spacing * 1.25, 9);
  expect(time.window()[1]).toBeCloseTo(right, 9);
  time.scaleTo(PLOT - 200);
  time.endScale();
  expect(time.spacing).toBeCloseTo(spacing * 0.5, 9);
});

test("a new bar scrolls a view showing the newest bar by one, so the margin stays RIGHT_PAD", () => {
  const time = scale(500);
  const [i0, i1] = time.window();
  time.append(1);
  expect(time.window()[0]).toBeCloseTo(i0 + 1, 9);
  expect(time.window()[1] - 500).toBeCloseTo(RIGHT_PAD, 9);
  expect(i1 + 1 - time.window()[1]).toBeCloseTo(0, 9);
  // Panned to the limit, the new bars take the old last bar's place at the left edge.
  time.scroll(-1e9);
  const [j0] = time.window();
  time.append(2);
  expect(time.window()[0]).toBeCloseTo(j0 + 2, 9);
});

test("a view scrolled back into history holds still when a new bar arrives", () => {
  const time = scale(500);
  time.frame(100, 300);
  time.append(1);
  expect(time.window()[0]).toBeCloseTo(100, 9);
  expect(time.window()[1]).toBeCloseTo(300, 9);
});

test("the view is the default frame until a zoom or a scroll, and again after a reset", () => {
  const time = scale(500);
  expect(time.isDefault()).toBe(true);
  time.zoom(1.25, PLOT);
  expect(time.isDefault()).toBe(false);
  time.reset();
  time.scrollBars(-20);
  expect(time.isDefault()).toBe(false);
  time.reset();
  expect(time.isDefault()).toBe(true);
});

test("a width change keeps the default frame default, its bar's width and right edge held", () => {
  const time = scale(500);
  const [spacing, right] = [time.spacing, time.window()[1]];
  time.size(PLOT - 100, 500);
  expect(time.spacing).toBeCloseTo(spacing, 9);
  expect(time.window()[1]).toBeCloseTo(right, 9);
  expect(time.isDefault()).toBe(true);
});

test("a width change on a history shorter than the default frame frames it again from bar 0, whatever the width it was framed at", () => {
  const time = scale(6, 618);
  time.size(606, 6);
  expect(time.window()[0]).toBeCloseTo(0, 9);
  expect(time.window()[1]).toBeCloseTo(5 + RIGHT_PAD, 9);
  expect(time.isDefault()).toBe(true);
});

test("to the latest puts the last bar RIGHT_PAD bars in from the right edge, its width kept", () => {
  const time = scale(500);
  time.frame(100, 300);
  time.toLatest();
  expect(time.window()[1]).toBeCloseTo(499 + RIGHT_PAD, 9);
  expect(time.window()[1] - time.window()[0]).toBeCloseTo(200, 9);
});

test("a wider plot keeps the right edge and the bar's width", () => {
  const time = scale(500);
  const [spacing, right] = [time.spacing, time.window()[1]];
  time.size(PLOT + 200, 500);
  expect(time.spacing).toBeCloseTo(spacing, 9);
  expect(time.window()[1]).toBeCloseTo(right, 9);
});

test("to the first bar scrolls as far back as the pan goes", () => {
  const time = scale(500);
  time.scrollBars(-Infinity);
  expect(time.window()[0]).toBeCloseTo(-FRAME, 9);
  expect(time.window()[1] - time.window()[0]).toBeCloseTo(FRAME, 9);
});

// The bars change under the view (older history in front, new bars behind, a symbol's pieces):
// the view is carried by time, not by index, so a render that frames nothing new never lands on the oldest bar.
const MIN = 60;
const minutes = (from: number, n: number) => Array.from({ length: n }, (_, k) => ({ t: (from + k) * MIN, o: 1, h: 1, l: 1, c: 1, v: 1 }));
const carried = (was: ReturnType<typeof minutes>, now: ReturnType<typeof minutes>) => (i: number) => indexOf(now, timeAt(was, i));
const FIRST = minutes(10_000, 375);
const OLDER = minutes(10_000 - 5760, 5760);
const NEWER = minutes(10_375, 3);

test("older history in front keeps a view at the latest on the last bar", () => {
  const time = scale(FIRST.length);
  const now = [...OLDER, ...FIRST];
  time.size(PLOT, now.length, carried(FIRST, now));
  expect(time.window()[1]).toBeCloseTo(now.length - 1 + RIGHT_PAD, 9);
  expect(time.spacing).toBeCloseTo(DEFAULT_SPACING, 9);
});

test("older history in front, then newer bars behind, keep a view back in history on its times", () => {
  const time = scale(FIRST.length);
  time.frame(100, 300);
  const [t0, t1] = time.window().map((i) => timeAt(FIRST, i));
  const front = [...OLDER, ...FIRST];
  time.size(PLOT, front.length, carried(FIRST, front));
  expect(timeAt(front, time.window()[0])).toBeCloseTo(t0!, 6);
  expect(timeAt(front, time.window()[1])).toBeCloseTo(t1!, 6);
  const back = [...front, ...NEWER];
  time.size(PLOT, back.length, carried(front, back));
  expect(timeAt(back, time.window()[0])).toBeCloseTo(t0!, 6);
  expect(timeAt(back, time.window()[1])).toBeCloseTo(t1!, 6);
});

test("newer bars behind, with older history in front in the same change, keep a view at the latest following", () => {
  const time = scale(FIRST.length);
  const now = [...OLDER, ...FIRST, ...NEWER];
  time.size(PLOT, now.length, carried(FIRST, now));
  expect(time.window()[1]).toBeCloseTo(now.length - 1 + RIGHT_PAD, 9);
});

test("older history arriving mid-drag keeps the drag on its times", () => {
  const time = scale(FIRST.length);
  time.startScroll(500);
  time.scrollTo(560);
  const t1 = timeAt(FIRST, time.window()[1]);
  const now = [...OLDER, ...FIRST];
  time.size(PLOT, now.length, carried(FIRST, now));
  expect(timeAt(now, time.window()[1])).toBeCloseTo(t1, 6);
  // The pointer moves on: 60 px further is 10 bars further back from where it was, not from the old indices.
  time.scrollTo(620);
  expect(timeAt(now, time.window()[1])).toBeCloseTo(t1 - 10 * MIN, 6);
  time.endScroll();
});

test("a new bar closing mid-drag moves the drag's start with the window, so the next move does not snap back", () => {
  const time = scale(FIRST.length);
  time.startScroll(500);
  time.scrollTo(530);
  const [, right] = time.window();
  time.append(1);
  expect(time.window()[1]).toBeCloseTo(right + 1, 9);
  // 6 px more is one bar further back from where the window now is.
  time.scrollTo(536);
  expect(time.window()[1]).toBeCloseTo(right, 9);
  time.endScroll();
});

test("a frame given anchored keeps its room before bar 0 through a re-size, and a reset drops it", () => {
  const time = scale(28, 1010);
  time.frame(-63, 37.5, true);
  expect(time.window()[0]).toBeCloseTo(-63, 9);
  time.size(1010, 28);
  expect(time.window()[0]).toBeCloseTo(-63, 9);
  expect(time.window()[1]).toBeCloseTo(37.5, 9);
  time.reset();
  expect(time.window()[0]).toBe(0);
  time.frame(-63, 37.5);
  expect(time.window()[0]).toBeGreaterThan(-63);
});

test("a view holding room before bar 0 is not the default frame, so Reset chart view shows", () => {
  const time = scale(28, 1010);
  expect(time.isDefault()).toBe(true);
  time.frame(-63, 37.5, true);
  expect(time.isDefault()).toBe(false);
  // Framed back onto the default window with the room still held: a reset still changes the view.
  time.frame(0, 37.5);
  expect(time.isDefault()).toBe(false);
  time.reset();
  expect(time.isDefault()).toBe(true);
});

test("a dock pad wider than the right margin keeps the newest bar's whole slot that far from the right edge, at any bar's width", () => {
  const time = scale(500);
  // The newest bar's slot ends half a bar right of its centre.
  const clear = () => PLOT - (time.x(499) + time.spacing / 2);
  expect(time.pad(137)).toBe(true);
  expect(time.isDefault()).toBe(true);
  expect(time.spacing).toBeCloseTo(DEFAULT_SPACING, 9);
  expect(clear()).toBeCloseTo(137, 6);
  time.zoom(2, 500);
  time.scroll(300);
  time.toLatest();
  expect(clear()).toBeCloseTo(137, 6);
  // A footprint's width: 285 px a bar, where RIGHT_PAD's bars reach past the dock, the slot still clear of it.
  time.zoom(285 / time.spacing, 500);
  expect(time.spacing).toBeCloseTo(285, 6);
  time.toLatest();
  expect(clear()).toBeGreaterThanOrEqual(137);
  time.reset();
  expect(clear()).toBeCloseTo(137, 6);
});

test("a dock pad narrower than the right margin changes nothing", () => {
  const time = scale(500);
  time.pad(30);
  expect(PLOT - time.x(499)).toBeCloseTo(RIGHT_PAD * DEFAULT_SPACING, 6);
});

test("a pan may still move the bars under the dock; a view that is not the default keeps its frame when the pad changes", () => {
  const time = scale(500);
  time.pad(137);
  time.scroll(-200);
  expect(time.window()[1]).toBeGreaterThan(499 + 137 / DEFAULT_SPACING + 1);
  const [i0, i1] = time.window();
  expect(time.pad(0)).toBe(false);
  expect(time.window()).toEqual([i0, i1]);
});

test("removing the pad from the default frame returns the right margin", () => {
  const time = scale(500);
  time.pad(137);
  expect(time.pad(0)).toBe(true);
  expect(PLOT - time.x(499)).toBeCloseTo(RIGHT_PAD * DEFAULT_SPACING, 6);
});

test("a range framed from the first bar to a bar short of the last draws both end bars whole, centred on their slots", () => {
  const time = scale(500);
  time.frame(...rangeFrame(100, 400, 499));
  const half = time.spacing / 2;
  expect(time.x(100) - half).toBeCloseTo(0, 6);
  expect(PLOT - time.x(400) - half).toBeCloseTo(0, 6);
});

test("a range reaching the last bar keeps the default margin after it, the last bar whole", () => {
  const time = scale(500);
  time.frame(...rangeFrame(300, 499, 499));
  expect(time.window()[1]).toBeCloseTo(499 + RIGHT_PAD, 9);
  expect(PLOT - time.x(499) - time.spacing / 2).toBeGreaterThan(0);
});
