import { expect, test } from "bun:test";
import { instantOn, offsetOf, wallOf, wallToUtc, zonesFor } from "./zones";

const SUMMER = new Date("2026-09-30T19:45:00Z");

test("the offset word", () => {
  expect(offsetOf("America/New_York", SUMMER)).toBe("UTC-4");
  expect(offsetOf("Asia/Kolkata", SUMMER)).toBe("UTC+5:30");
  expect(offsetOf("UTC", SUMMER)).toBe("UTC");
});

test("the order: UTC, then west to east, a device zone by its city among them", () => {
  expect(zonesFor("America/Los_Angeles", SUMMER).map((z) => z.name)).toEqual([
    "UTC",
    "Los Angeles",
    "Chicago",
    "New York",
    "London",
    "Berlin",
    "Hong Kong",
    "Tokyo",
    "Sydney",
  ]);
  expect(zonesFor("America/New_York", SUMMER)).toHaveLength(8);
});

test("Go to's fields read and write the chart's zone, a DST edge on its own side", () => {
  const open = Date.UTC(2026, 9, 14, 13, 30) / 1000;
  expect(wallOf(open, "America/New_York")).toEqual({ date: "2026-10-14", time: "09:30" });
  expect(instantOn("2026-10-14", "09:30", "America/New_York")).toBe(open);
  // 20:30 ET is still the 14th in New York, the 15th in UTC.
  expect(wallOf(Date.UTC(2026, 9, 15, 0, 30) / 1000, "America/New_York").date).toBe("2026-10-14");
  expect(instantOn("2026-03-08", "03:30", "America/New_York")).toBe(Date.UTC(2026, 2, 8, 7, 30) / 1000);
  expect(instantOn("2026-03-07", "23:00", "America/New_York")).toBe(Date.UTC(2026, 2, 8, 4, 0) / 1000);
  expect(instantOn("2026-10-14", "09:30", "UTC")).toBe(Date.UTC(2026, 9, 14, 9, 30) / 1000);
  expect(instantOn("2026-1-14", "09:30", "UTC")).toBeNaN();
  expect(instantOn("2026-10-14", "9:3", "UTC")).toBeNaN();
});

test("a wall time on a DST day resolves on its own side; a skipped time lands after the gap, a repeated one is its first instance", () => {
  const ny = "America/New_York";
  const at = (...utc: [number, number, number, number, number]) => Date.UTC(...utc) / 1000;
  // Spring forward: 04:00 is EDT; 02:30 does not exist and lands at 03:30 EDT.
  expect(instantOn("2026-03-08", "04:00", ny)).toBe(at(2026, 2, 8, 8, 0));
  expect(instantOn("2026-03-08", "02:30", ny)).toBe(at(2026, 2, 8, 7, 30));
  // Fall back: 03:00 is EST; 01:30 happens twice and takes the EDT one.
  expect(instantOn("2026-11-01", "03:00", ny)).toBe(at(2026, 10, 1, 8, 0));
  expect(instantOn("2026-11-01", "01:30", ny)).toBe(at(2026, 10, 1, 5, 30));
  expect(wallToUtc(ny, 2026, 3, 8, 4, 0)).toBe(at(2026, 2, 8, 8, 0));
  expect(wallToUtc(ny, 2026, 11, 1, 3, 0)).toBe(at(2026, 10, 1, 8, 0));
  // An overflowing day or month rolls over the calendar.
  expect(wallToUtc(ny, 2026, 13, 1, 9, 30)).toBe(wallToUtc(ny, 2027, 1, 1, 9, 30));
});
