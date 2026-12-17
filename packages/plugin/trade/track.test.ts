import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
import { hold, setting } from "../state/settings";
import { TRACK_KEY, trackChoice, trackKey, trackPick, trackTerms, type Anchor, type TrackChip } from "./track";

const real = globalThis.fetch;
beforeAll(() => void (globalThis.fetch = (async () => Response.json({ key: "x" })) as unknown as typeof fetch));
afterAll(() => void (globalThis.fetch = real));
beforeEach(() => hold(TRACK_KEY, null));

const posted: unknown[] = [];
const edit = (patch: { track: Anchor | null }) => void posted.push(patch);
beforeEach(() => void (posted.length = 0));

const chips = (on?: Anchor): TrackChip[] => (["bid", "mid", "ask"] as const).map((value) => ({ label: value, value, on: value === on }));
const chord = (init: Partial<KeyboardEvent>) => {
  let prevented = false;
  const event = { key: "q", code: "KeyQ", altKey: true, ctrlKey: false, metaKey: false, shiftKey: false, ...init, preventDefault: () => void (prevented = true) } as KeyboardEvent;
  return { event, prevented: () => prevented };
};

test("the default is Mid, on", () => {
  expect(trackChoice()).toEqual({ anchor: "mid", on: true });
  expect(trackTerms()).toEqual({ track: "mid" });
});

test("a value that is not the stored shape reads as the default", () => {
  for (const bad of ["ask", 3, { anchor: "last", on: "yes" }, []]) {
    hold(TRACK_KEY, bad);
    expect(trackChoice()).toEqual({ anchor: "mid", on: true });
  }
  hold(TRACK_KEY, { anchor: "bid" });
  expect(trackChoice()).toEqual({ anchor: "bid", on: true });
});

test("a pick of ask posts it and keeps it; off posts null and keeps the anchor", () => {
  trackPick("ask", edit);
  expect(posted).toEqual([{ track: "ask" }]);
  expect(setting<unknown>(TRACK_KEY, null)).toEqual({ anchor: "ask", on: true });
  trackPick("off", edit);
  expect(posted).toEqual([{ track: "ask" }, { track: null }]);
  expect(setting<unknown>(TRACK_KEY, null)).toEqual({ anchor: "ask", on: false });
  expect(trackTerms()).toEqual({});
});

test("the chord toggles tracking both ways and keeps the choice", () => {
  hold(TRACK_KEY, { anchor: "bid", on: true });
  const off = chord({});
  expect(trackKey(off.event, chips("bid"), edit)).toBe(true);
  expect(off.prevented()).toBe(true);
  expect(posted).toEqual([{ track: null }]);
  expect(trackChoice()).toEqual({ anchor: "bid", on: false });
  expect(trackKey(chord({}).event, chips(), edit)).toBe(true);
  expect(posted).toEqual([{ track: null }, { track: "bid" }]);
  expect(trackChoice()).toEqual({ anchor: "bid", on: true });
});

test("another chord, or a ticket with no control, is left alone", () => {
  const other = chord({ altKey: false });
  expect(trackKey(other.event, chips("mid"), edit)).toBe(false);
  expect(other.prevented()).toBe(false);
  expect(trackKey(chord({ key: "w", code: "KeyW" }).event, chips("mid"), edit)).toBe(false);
  const bare = chord({});
  expect(trackKey(bare.event, [], edit)).toBe(false);
  expect(bare.prevented()).toBe(false);
  expect(posted).toEqual([]);
});
