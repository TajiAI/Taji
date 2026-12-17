import { expect, test } from "bun:test";
import { haptic } from "../src/haptic";

function tapped(ours: boolean, kind: unknown) {
  const taps: number[] = [];
  return { done: haptic(ours, kind, (p) => void taps.push(p)), taps };
}

test("each kind the page may ask taps its own pattern", () => {
  expect(tapped(true, "generic")).toEqual({ done: true, taps: [0] });
  expect(tapped(true, "alignment")).toEqual({ done: true, taps: [1] });
  expect(tapped(true, "level")).toEqual({ done: true, taps: [2] });
});

test("an ask from a frame that is not Taji's page taps nothing", () => {
  expect(tapped(false, "alignment")).toEqual({ done: false, taps: [] });
});

test("a kind the page may not ask taps nothing", () => {
  for (const kind of ["", "toString", "__proto__", "ALIGNMENT", 1, null, undefined, {}]) {
    expect(tapped(true, kind)).toEqual({ done: false, taps: [] });
  }
});
