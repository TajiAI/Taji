// A note's sketch scaled into its box with arrows at interior turns, the note at its place (hidden until placed), and
// bars drawing each share.
import { mountIn, registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import type { components } from "@taji/wire";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
// happy-dom's Web Animations reject a cancelled one's `finished`, which nothing awaits: motion's own frame loop instead.
delete (Element.prototype as { animate?: unknown }).animate;

const { Bars, Note, sketchOf } = await import("./Note");

type Fact = components["schemas"]["TakeawayFact"];

const GAMMA = [0, 19, -18, 13, -12, 8, -6, 4, -2, 1];
const WALL = [6, 12, 20, 26, 34, 42, 44, 39, 32, 35, 29, 26];

test("the gamma path: a sell arrow over its first peak, a buy arrow under its first trough, a base at its start", () => {
  const { sell, buy, base, level } = sketchOf({ path: GAMMA, level: null });
  expect(sell!.x).toBeCloseTo(15.56, 2);
  expect([sell!.from, sell!.to]).toEqual([3, 9]);
  expect(buy!.x).toBeCloseTo(27.11, 2);
  expect([buy!.from, buy!.to]).toEqual([53, 47]);
  expect(base!).toBeCloseTo(28.43, 2);
  expect(level).toBeNull();
});

test("the wall path: its level at the top, the sell arrow under its 7th point clear of the level, no buy or base", () => {
  const { points, sell, buy, base, level } = sketchOf({ path: WALL, level: 45 });
  expect(level).toBe(12);
  expect(sell!.x).toBe(points[6]![0]);
  expect(sell!.from).toBeCloseTo(15.82, 2);
  expect(sell!.to).toBeCloseTo(21.82, 2);
  expect(buy).toBeNull();
  expect(base).toBeNull();
});

test("a flat path and a two-value path draw no arrows", () => {
  const flat = sketchOf({ path: [3, 3, 3, 3], level: null });
  expect(flat.points.every(([, y]) => y === 28)).toBe(true);
  for (const drawn of [flat, sketchOf({ path: [1, 2], level: null })]) expect([drawn.sell, drawn.buy]).toEqual([null, null]);
});

const NOTE: Fact = {
  tone: "up",
  label: "Positive gamma",
  value: "Dealers sell rallies and buy dips, so moves stall.",
  to: [{ pane: 2, price: null }],
  note: true,
  bars: [],
  sketch: { path: GAMMA, level: null },
};

test("a placed note is a labelled note at its place, its caret and edge set, its sketch drawn", async () => {
  const host = await mountIn(<Note fact={NOTE} place={{ left: 816, top: 418, edge: "bottom", caret: 24 }} onRef={() => {}} />);
  const note = host.querySelector<HTMLElement>('[data-eid="agent.takeaway.note"]')!;
  expect(note.getAttribute("role")).toBe("note");
  expect(note.getAttribute("aria-label")).toBe("Positive gamma");
  expect(note.dataset.edge).toBe("bottom");
  expect([note.style.left, note.style.top]).toEqual(["816px", "418px"]);
  expect(note.style.getPropertyValue("--caret")).toBe("24px");
  expect(note.style.visibility).not.toBe("hidden");
  expect(note.querySelector("svg.ta-sketch")?.getAttribute("aria-hidden")).toBe("true");
  expect(note.textContent).toContain("Dealers sell rallies");
});

test("an unplaced note is hidden", async () => {
  const host = await mountIn(<Note fact={NOTE} place={null} onRef={() => {}} />);
  expect(host.querySelector<HTMLElement>('[data-eid="agent.takeaway.note"]')!.style.visibility).toBe("hidden");
});

test("a bar reads its hits of its cases, its track filled to the share", async () => {
  const host = await mountIn(<Bars bars={[{ tone: "up", label: "γ+ days", hits: 15, of: 19 }]} />);
  expect(host.querySelector(".ta-bars")!.textContent).toContain("15 of 19");
  const fill = host.querySelector<HTMLElement>(".ta-track i")!;
  expect(fill.closest(".ta-track")!.getAttribute("aria-hidden")).toBe("true");
  expect(parseFloat(fill.style.getPropertyValue("--share"))).toBeCloseTo(78.95, 2);
});
