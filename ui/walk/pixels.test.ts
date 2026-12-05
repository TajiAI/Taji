import { describe, expect, test } from "bun:test";
import { distinctColours, NOT_BLANK } from "./pixels";

/** `n` pixels of one colour, as a screenshot of a cleared canvas would be. */
const flat = (n: number, rgba: [number, number, number, number]) =>
  Uint8Array.from(Array.from({ length: n }, () => rgba).flat());

describe("distinctColours", () => {
  test("a flat fill is one colour, however many pixels", () => {
    expect(distinctColours(flat(1000, [13, 12, 11, 255]))).toBe(1);
    expect(distinctColours(flat(1000, [13, 12, 11, 255]))).toBeLessThan(NOT_BLANK);
  });

  test("alpha alone is a different colour", () => {
    expect(distinctColours([0, 0, 0, 255, 0, 0, 0, 0])).toBe(2);
  });

  test("a drawn strip counts every shade", () => {
    const shades = Array.from({ length: 40 }, (_, i) => [i * 6, 90, 40, 255]).flat();
    expect(distinctColours(shades)).toBe(40);
    expect(distinctColours(shades)).toBeGreaterThan(NOT_BLANK);
  });

  test("the cap stops a busy image early", () => {
    const many = Array.from({ length: 300 }, (_, i) => [i, i, i, 255]).flat();
    expect(distinctColours(many, 16)).toBe(16);
  });

  test("a trailing partial pixel is not counted", () => {
    expect(distinctColours([1, 2, 3, 255, 9, 9])).toBe(1);
  });
});
