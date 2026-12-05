import { expect, test } from "bun:test";
import { escapeTip, focusShows, inside, place, tipOf, tipper } from "./Tip";

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

test("crossing a child of the pending or shown trigger neither restarts the wait nor re-fades", async () => {
  const shows: [string | null, boolean][] = [];
  const tip = tipper((el, cold) => shows.push([el ? (el as unknown as { id: string }).id : null, cold]), 40);
  const a = { id: "a" } as unknown as Element;
  const b = { id: "b" } as unknown as Element;
  tip.over(a);
  await wait(25);
  tip.over(a); // a child of `a`: the wait runs on
  await wait(25);
  expect(shows).toEqual([["a", true]]);
  tip.over(a); // a child again while shown: no second, cold show
  tip.over(b);
  expect(shows).toEqual([["a", true], ["b", false]]);
  tip.hide();
  tip.over(b);
  await wait(60);
  expect(shows).toEqual([["a", true], ["b", false], [null, false], ["b", true]]);
  tip.stop();
});

test("the tooltip timing: 500ms from nothing shown, the hide at once, and a sweep to the next control at once, unfaded", async () => {
  const shows: [string | null, boolean, number][] = [];
  const from = performance.now();
  const tip = tipper((el, cold) => shows.push([el ? (el as unknown as { id: string }).id : null, cold, performance.now() - from]));
  const a = { id: "a" } as unknown as Element;
  const b = { id: "b" } as unknown as Element;
  tip.over(a);
  expect(shows).toEqual([]);
  // Times are read off the shows, so a loaded box's late timer cannot fail it.
  while (!shows.length) await wait(20);
  expect(shows.map(([id, cold]) => [id, cold])).toEqual([["a", true]]);
  expect(shows[0]![2]).toBeGreaterThanOrEqual(499);
  tip.over(b);
  expect(shows.at(-1)!.slice(0, 2)).toEqual(["b", false]);
  tip.hide();
  expect(shows.at(-1)!.slice(0, 2)).toEqual([null, false]);
  const hidden = performance.now() - from;
  tip.over(a);
  expect(shows.length).toBe(3);
  while (shows.length < 4) await wait(20);
  expect(shows[3]!.slice(0, 2)).toEqual(["a", true]);
  expect(shows[3]![2] - hidden).toBeGreaterThanOrEqual(499);
  tip.stop();
});

test("a tip past the window's side moves in to 4px off it; one inside stays", () => {
  expect(inside(-40, 200, 1440)).toBe(44);
  expect(inside(1300, 1460, 1440)).toBe(-24);
  expect(inside(100, 300, 1440)).toBe(0);
});

test("a tip lands on a whole pixel: a trigger at a fractional x or y moves the box less than half a pixel", () => {
  expect(773.6875 + inside(773.6875, 943.6875, 1280)).toBe(774);
  expect(1053.5 + inside(1053.5, 1231.5, 1280)).toBe(1054);
  expect(-40.25 + inside(-40.25, 200, 1440)).toBe(4);
});

test("Escape hides a shown tip and is stopped; with none shown, or only pending, it passes untouched", () => {
  const shows: (string | null)[] = [];
  const tip = tipper((el) => shows.push(el ? (el as unknown as { id: string }).id : null), 5);
  const press = () => {
    const stopped: string[] = [];
    const event = { key: "Escape", stopImmediatePropagation: () => stopped.push("now") };
    return { stopped, took: escapeTip(tip, event as unknown as KeyboardEvent) };
  };
  expect(press().stopped).toEqual([]);
  tip.over({ id: "a" } as unknown as Element);
  expect(tip.showing()).toBe(false);
  expect(press().stopped).toEqual([]); // pending, not shown
  tip.stop();
  tip.hide();
  return new Promise<void>((done) => {
    const tip2 = tipper((el) => shows.push(el ? "shown" : null), 1);
    tip2.over({} as Element);
    setTimeout(() => {
      expect(tip2.showing()).toBe(true);
      const stopped: string[] = [];
      const other = { key: "a", stopImmediatePropagation: () => stopped.push("now") };
      expect(escapeTip(tip2, other as unknown as KeyboardEvent)).toBe(false);
      expect(stopped).toEqual([]);
      const esc = { key: "Escape", stopImmediatePropagation: () => stopped.push("now") };
      expect(escapeTip(tip2, esc as unknown as KeyboardEvent)).toBe(true);
      expect(stopped).toEqual(["now"]);
      expect(tip2.showing()).toBe(false);
      expect(shows.at(-1)).toBeNull();
      expect(escapeTip(tip2, esc as unknown as KeyboardEvent)).toBe(false);
      done();
    }, 20);
  });
});

test("keyboard focus shows a tip only outside pointer mode and when :focus-visible matches (a clicked text field matches it too)", () => {
  expect(focusShows("pointer", true)).toBe(false);
  expect(focusShows("pointer", false)).toBe(false);
  expect(focusShows(undefined, false)).toBe(false);
  expect(focusShows(undefined, true)).toBe(true);
});

test("a tip marked data-tip-cut shows only while its words are cut: a short dialog title has none, a long one its words", () => {
  const el = (cut: boolean | null, scroll: number, client: number) =>
    ({ hasAttribute: (name: string) => name === "data-tip-cut" && cut === true, scrollWidth: scroll, clientWidth: client }) as unknown as Element;
  const at = (trigger: Element | null) => ({ closest: () => trigger }) as unknown as Element;
  const short = el(true, 80, 80);
  const long = el(true, 420, 300);
  const plain = el(null, 80, 80);
  expect(tipOf(at(short))).toBeNull();
  expect(tipOf(at(long))).toBe(long);
  expect(tipOf(at(plain))).toBe(plain);
  expect(tipOf(null)).toBeNull();
});

const VIEW = { width: 1280, height: 800 };

test("a tip that would cross the left edge flips right of its trigger, then shifts down off the top: a left-edge tip leaves its trigger clear", () => {
  expect(place("left", { left: 5, top: 0, right: 89, bottom: 22 }, 69, 24, VIEW)).toEqual({ side: "right", x: 93, y: 4, ear: -5 });
});

test("a tip that would cross the right edge flips left, then rises off the foot", () => {
  expect(place("right", { left: 1240, top: 780, right: 1270, bottom: 800 }, 100, 24, VIEW)).toEqual({ side: "left", x: 1136, y: 772, ear: 6 });
});

test("a tip that would cross the top edge flips under, then moves in off the left", () => {
  expect(place("top", { left: 0, top: 5, right: 30, bottom: 27 }, 120, 24, VIEW)).toEqual({ side: "bottom", x: 4, y: 31, ear: -49 });
});

test("a tip that would cross the bottom edge flips above, then moves in off the left on a whole pixel", () => {
  const at = place("bottom", { left: 66, top: 770, right: 96.7, bottom: 794 }, 177, 24, VIEW);
  expect({ ...at, ear: Math.round(at.ear * 100) / 100 }).toEqual({ side: "top", x: 4, y: 742, ear: -11.15 });
});

test("a tip that fits keeps its side and only shifts: the right bar's last icon's tip rises inside the window", () => {
  expect(place("left", { left: 1235.5, top: 748, right: 1279.5, bottom: 792 }, 113, 60, VIEW)).toEqual({ side: "left", x: 1119, y: 736, ear: 4 });
});

test("a tip with no room on either side keeps its own and moves inside the window", () => {
  expect(place("left", { left: 20, top: 300, right: 1260, bottom: 320 }, 100, 24, VIEW)).toMatchObject({ side: "left", x: 4 });
  expect(place("top", { left: 600, top: 20, right: 620, bottom: 790 }, 100, 24, VIEW)).toMatchObject({ side: "top", y: 4 });
});
