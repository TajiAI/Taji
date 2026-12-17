import { expect, test } from "bun:test";
import { presets } from "./AlertDialog";

const NY = "America/New_York";
const utc = (...p: [number, number, number, number, number]) => Date.UTC(...p) / 1000;
const named = (zone: string, now: number, name: string) => presets(zone, now).find((p) => p.name === name)!.utc;

test("1 month from Jan 31 clamps to Feb 28, at the same wall time", () => {
  expect(named(NY, utc(2026, 0, 31, 15, 0), "1 month")).toBe(utc(2026, 1, 28, 15, 0));
  expect(named(NY, utc(2028, 0, 31, 15, 0), "1 month")).toBe(utc(2028, 1, 29, 15, 0));
  expect(named(NY, utc(2026, 11, 15, 15, 0), "1 month")).toBe(utc(2027, 0, 15, 15, 0));
});

test("1 week is seven calendar days at the same wall time across a DST change", () => {
  // Fri 2026-03-06 12:00 EST is 17:00Z; the next Fri 12:00 is EDT, 16:00Z.
  expect(named(NY, utc(2026, 2, 6, 17, 0), "1 week")).toBe(utc(2026, 2, 13, 16, 0));
  expect(named(NY, utc(2026, 9, 28, 16, 0), "1 week")).toBe(utc(2026, 10, 4, 17, 0));
});
