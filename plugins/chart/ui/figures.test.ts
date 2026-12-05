import { expect, test } from "bun:test";
import { figureReads, fitOfValue, numberedDrawings, numberedProfile, type DrawingsRead, type ProfileRead } from "./figures";

// The kernel sends a figure's prices as decimal strings (v2w); the per-row volumes, rows and Pearson's r stay numbers.
const read: ProfileRead = { low: "95", row_height: "1", up: [1, 2, 3], down: [1, 0, 2], poc: 2, poc_price: "97.5", value_area: [1, 2], val: "96", vah: "98" };

test("chart/profile's decimal strings read as the numbers the pane places and prints", () => {
  const profile = numberedProfile(read)!;
  expect(profile.poc_price.toFixed(2)).toBe("97.50");
  expect([profile.low, profile.row_height, profile.val, profile.vah]).toEqual([95, 1, 96, 98]);
  expect([profile.up, profile.down, profile.poc, profile.value_area]).toEqual([[1, 2, 3], [1, 0, 2], 2, [1, 2]]);
  expect(numberedProfile(null)).toBeNull();
});

test("drawings/values' decimal strings read as numbers: a regression's ends, a VWAP's line, a profile's prices", () => {
  const node: DrawingsRead = {
    drawings: [
      { id: "r", tool: "regression_trend", from: 1, to: 2, base: ["10.5", "11"], upper: ["12", "12.5"], lower: ["9", "9.5"], pearson_r: 0.9 },
      { id: "v", tool: "anchored_vwap", from: 1, to: 2, t: [1, 2], v: [null, "10.25"] },
      { id: "p", tool: "fixed_range_volume_profile", from: 1, to: 2, profile: read },
      { id: "e", tool: "regression_trend", from: null, to: null, base: null, upper: null, lower: null, pearson_r: null },
    ],
  };
  const [regression, vwap, profile, empty] = numberedDrawings(node)!.drawings;
  expect([regression!.base, regression!.upper, regression!.lower, regression!.pearson_r]).toEqual([[10.5, 11], [12, 12.5], [9, 9.5], 0.9]);
  expect(vwap!.v).toEqual([null, 10.25]);
  expect(profile!.profile!.poc_price).toBe(97.5);
  expect(empty!.base).toBeNull();
  // Placed, a regression's lines are at its prices, not at their text.
  expect(fitOfValue(regression, (t) => t).fit.map((p) => p.price)).toEqual([10.5, 11, 12, 12.5, 9, 9.5]);
  expect(numberedDrawings(undefined)).toBeUndefined();
});

test("a price the kernel sends as null reads as no price, never as zero", () => {
  const holed = { ...read, poc_price: null } as unknown as ProfileRead;
  expect(numberedProfile(holed)).toBeNull();
  const node = { drawings: [{ id: "r", tool: "regression_trend", from: 1, to: 2, base: ["10.5", null], upper: [null, "12.5"], lower: ["9", "9.5"], pearson_r: 0.9 }] } as unknown as DrawingsRead;
  const [regression] = numberedDrawings(node)!.drawings;
  expect([regression!.base, regression!.upper, regression!.lower]).toEqual([null, null, [9, 9.5]]);
  const profiled = { drawings: [{ id: "p", tool: "fixed_range_volume_profile", from: 1, to: 2, profile: holed }] } as unknown as DrawingsRead;
  expect(numberedDrawings(profiled)!.drawings[0]!.profile).toBeNull();
});

test("a bar's close rereads the chart's drawing values and profiles, never the chart, its desk or another chart's", () => {
  const moved = figureReads("desk/d/chart/1");
  expect(["desk/d/chart/1/drawings/values", "desk/d/chart/1/profile?from=1&to=2"].every(moved)).toBe(true);
  expect(["desk/d", "desk", "desk/d/chart", "desk/d/chart/1", "desk/d/chart/1/drawings", "desk/d/chart/1/objects", "desk/d/chart/2/profile?from=1&to=2"].some(moved)).toBe(false);
});
