import { afterAll, beforeEach, expect, test } from "bun:test";
import { acted, drawn, measures } from "./perf";

type Entry = { name: string; entryType: "mark" | "measure"; startTime: number; duration: number };
let entries: Entry[] = [];
let clock = 0;
const real = globalThis.performance;
globalThis.performance = {
  now: () => clock,
  mark: (name: string) => entries.push({ name, entryType: "mark", startTime: clock, duration: 0 }),
  measure: (name: string, { start, end }: { start: number; end: number }) => {
    const entry: Entry = { name, entryType: "measure", startTime: start, duration: end - start };
    entries.push(entry);
    return entry;
  },
  getEntriesByName: (name: string, type?: string) => entries.filter((e) => e.name === name && (!type || e.entryType === type)),
} as unknown as Performance;
afterAll(() => {
  globalThis.performance = real;
});
beforeEach(() => {
  entries = [];
  clock = 0;
  for (const act of ["draw", "switch", "flag", null] as const) drawn(act);
  entries = [];
});

test("an act then its frame measures once", () => {
  clock = 10;
  acted("indicator_add");
  expect(drawn(null, 42)).toBe(32);
  expect(drawn(null, 50)).toBeNull();
  expect(measures().indicator_add).toEqual([32]);
});

test("a frame with nothing pending measures nothing", () => {
  expect(drawn(null, 5)).toBeNull();
  expect(Object.values(measures()).flat()).toEqual([]);
});

test("a second act before the frame replaces the first, which is never recorded", () => {
  clock = 1;
  acted("timeframe");
  clock = 20;
  acted("symbol");
  expect(drawn(null, 30)).toBe(10);
  expect(measures().timeframe).toEqual([]);
  expect(measures().symbol).toEqual([10]);
});

test("draw, switch and flag are measured acts", () => {
  for (const act of ["draw", "switch", "flag"] as const) {
    clock = 100;
    acted(act);
    expect(drawn(act, 116)).toBe(16);
  }
  expect([measures().draw, measures().switch, measures().flag]).toEqual([[16], [16], [16]]);
});

test("drawn(act) ends only its own act, and a rebuild frame never ends a named one", () => {
  clock = 5;
  acted("draw");
  expect(drawn(null, 10)).toBeNull();
  expect(drawn("switch", 12)).toBeNull();
  expect(drawn("draw", 21)).toBe(16);
  expect(measures().draw).toEqual([16]);
  clock = 30;
  acted("timeframe");
  expect(drawn("draw", 40)).toBeNull();
  expect(drawn(null, 44)).toBe(14);
});
