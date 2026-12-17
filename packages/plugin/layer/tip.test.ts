import { expect, jest, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";
import { DWELL_MS, cellText, columnsOf, keeps, magnitude, tipLines, unitText } from "./index";

registerDom();
const { act, createElement, useLayoutEffect, useRef } = await import("react");
const { createRoot } = await import("react-dom/client");
const { useTipHold } = await import("./hold");
const { closeTopmost } = await import("../ui/overlays");

const OPEN = Date.UTC(2026, 8, 29, 13, 30) / 1000;

test("the tooltip formats each column by its unit, marks an estimated one est., and reads a list at the nearest strike", () => {
  const price = (v: number) => v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const levels = columnsOf([{ ts_utc: OPEN, spot: "5000.40", flip: "4990.5", net: 4.32e9, max_pain: null }], ["ts_utc", "spot", "flip", "net", "max_pain"], []);
  const cols = { units: { spot: "price", flip: "price", max_pain: "price" } as const, estimated: new Set(["flip", "net"]), names: ["ts_utc", "spot", "flip", "net", "max_pain"], shape: "values" as const };
  expect(tipLines(levels, 0, 0, cols, price)).toEqual([
    { name: "Spot", text: "5,000.40", est: false },
    { name: "Flip", text: "4,990.50", est: true },
    { name: "Net", text: "4.32B", est: true },
    { name: "Max pain", text: "—", est: false },
  ]);
  const usd = tipLines(columnsOf([{ v: -1.5e6 }], ["v"], []), 0, 0, { units: { v: "usd" }, estimated: new Set(), names: ["v"], shape: "values" }, price);
  expect(usd[0]!.text).toBe("−$1.50M");
  const strikes = columnsOf([{ ts_utc: OPEN, price: ["5950", "6000", "6050"], value: [-2e9, 1e9, 3e9] }], ["ts_utc"], ["price", "value"]);
  expect(tipLines(strikes, 0, 6004, { units: { price: "price" }, estimated: new Set(["value"]), names: ["ts_utc", "price", "value"], shape: "profile" }, price)).toEqual([
    { name: "Price", text: "6,000.00", est: false },
    { name: "Value", text: "1B", est: true },
  ]);
});

test("a cells tooltip reads Price and Size only: no served key the manifest does not declare, nor the cell's geometry or the legend's note", () => {
  const price = (v: number) => v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const cells = columnsOf([{ ts_utc: OPEN, knowable_utc: OPEN, span_ms: 1000, step: 0.25, levels: 10, venues: "CME", price: ["4999.25"], value: [125] }], ["ts_utc", "knowable_utc", "span_ms", "step", "levels"], ["price", "value"]);
  const cols = { units: { price: "price" } as const, estimated: new Set<string>(), names: ["ts_utc", "span_ms", "step", "levels", "venues", "price", "value"], shape: "cells" as const };
  expect(tipLines(cells, 0, 4999.25, cols, price)).toEqual([
    { name: "Price", text: "4,999.25", est: false },
    { name: "Size", text: "125", est: false },
  ]);
});

test("a marks tooltip names the aggressor Buy, Sell or Unknown, keeping est.", () => {
  const price = (v: number) => v.toFixed(2);
  const prints = columnsOf([{ ts_ms: OPEN * 1000, price: 4999.25, size: 12, side: 1 }, { ts_ms: OPEN * 1000, price: 4999.25, size: 3, side: -1 }, { ts_ms: OPEN * 1000, price: 4999.25, size: 1, side: 0 }], ["ts_ms", "price", "size", "side"], []);
  const cols = { units: { price: "price" } as const, estimated: new Set(["side"]), names: ["ts_ms", "price", "size", "side"], shape: "marks" as const };
  expect(tipLines(prints, 0, 0, cols, price)).toEqual([
    { name: "Price", text: "4999.25", est: false },
    { name: "Size", text: "12", est: false },
    { name: "Side", text: "Buy", est: true },
  ]);
  expect(tipLines(prints, 1, 0, cols, price)[2]!.text).toBe("Sell");
  expect(tipLines(prints, 2, 0, cols, price)[2]!.text).toBe("Unknown");
});

test("a cell with no unit trims its fraction's zeros; one with a unit is as before", () => {
  const price = (v: number) => v.toFixed(2);
  expect([125, 2000, 1.8e9, 0.35, 10, -1.5e6].map((v) => cellText(v, undefined, price))).toEqual(["125", "2K", "1.8B", "0.35", "10", "−1.5M"]);
  expect(cellText(10, "usd", price)).toBe("$10.00");
  expect(cellText(2000, "usd", price)).toBe("$2.00K");
  expect(cellText(10, "ratio", price)).toBe("10.00");
});

test("places shortens the K, M, B fraction only: 1,070 prints 1.07K, 1.1K, 1K; 999 and a price ignore it", () => {
  const price = (v: number) => v.toFixed(2);
  expect(([2, 1, 0] as const).map((p) => unitText(1070, "contracts", false, price, p))).toEqual([{ text: "1.07", suffix: "K" }, { text: "1.1", suffix: "K" }, { text: "1", suffix: "K" }]);
  expect(([2, 1, 0] as const).map((p) => cellText(1070, "contracts", price, false, p))).toEqual(["1.07K", "1.1K", "1K"]);
  expect(([2, 1, 0] as const).map((p) => cellText(1070, undefined, price, false, p))).toEqual(["1.07K", "1.1K", "1K"]);
  expect(([2, 1, 0] as const).map((p) => cellText(999, "contracts", price, false, p))).toEqual(["999", "999", "999"]);
  expect(([2, 1, 0] as const).map((p) => cellText(4998.25, "price", price, false, p))).toEqual(["4998.25", "4998.25", "4998.25"]);
});

test("a figure that rounds up to the next rung prints on it: 999,600 is 1M at 0 places and 999,950 1.0M at 1, never 1000K", () => {
  const price = (v: number) => v.toFixed(2);
  expect(([2, 1, 0] as const).map((p) => cellText(999_600, "shares", price, false, p))).toEqual(["999.60K", "999.6K", "1M"]);
  expect(cellText(999_950, "shares", price, false, 1)).toBe("1.0M");
  expect(cellText(999_999_999_999, "shares", price, false, 0)).toBe("1000B");
});

test("magnitude is the K, M, B ladder from a thousand", () => {
  expect(magnitude(999)).toEqual({ size: 1, suffix: "", word: "" });
  expect(magnitude(1000)).toEqual({ size: 1e3, suffix: "K", word: "thousands" });
  expect(magnitude(2.5e6)).toEqual({ size: 1e6, suffix: "M", word: "millions" });
  expect(magnitude(1e9)).toEqual({ size: 1e9, suffix: "B", word: "billions" });
});

test("unitText prints a missing number as a dash and signs by value and `signed`", () => {
  const text = (v: number | null, unit: Parameters<typeof unitText>[1], signed = false) => unitText(v, unit, signed, String);
  for (const unit of ["price", "usd", "shares", "contracts", "ratio", "percent", "count"] as const)
    for (const missing of [null, Number.NaN, Number.POSITIVE_INFINITY]) expect(text(missing, unit)).toEqual({ text: "—", suffix: "" });
  expect(text(5, "count", true)).toEqual({ text: "+5", suffix: "" });
  expect(text(0, "count", true)).toEqual({ text: "+0", suffix: "" });
  expect(text(0, "count")).toEqual({ text: "0", suffix: "" });
  expect(text(-5, "count", true)).toEqual({ text: "−5", suffix: "" });
  expect(text(-5, "count")).toEqual({ text: "−5", suffix: "" });
});

test("unitText: the compact units step to K at 1,000, usd keeps cents below it and the rest round", () => {
  const text = (v: number, unit: Parameters<typeof unitText>[1], signed = false) => unitText(v, unit, signed, String);
  expect(text(999, "usd")).toEqual({ text: "999.00", suffix: "" });
  expect(text(1000, "usd")).toEqual({ text: "1.00", suffix: "K" });
  expect(text(999.4, "shares")).toEqual({ text: "999", suffix: "" });
  expect(text(1000, "shares")).toEqual({ text: "1.00", suffix: "K" });
  expect(text(12_345, "contracts")).toEqual({ text: "12.35", suffix: "K" });
  expect(text(4_320_000_000, "usd", true)).toEqual({ text: "+4.32", suffix: "B" });
  expect(text(-2_500_000, "count")).toEqual({ text: "−2.50", suffix: "M" });
});

test("unitText: percent is a number of percent, ratio two places, a price at the host's precision (an ES ask of 5,000.50 beside a bid of 5,000.25)", () => {
  const price = (v: number) => v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const text = (v: number, unit: Parameters<typeof unitText>[1], signed = false) => unitText(v, unit, signed, price);
  expect(text(4, "percent")).toEqual({ text: "4.00%", suffix: "" });
  expect(text(-0.256, "percent", true)).toEqual({ text: "−0.26%", suffix: "" });
  expect(text(1.5, "ratio", true)).toEqual({ text: "+1.50", suffix: "" });
  expect(text(6000, "price")).toEqual({ text: "6,000.00", suffix: "" });
  expect(text(4990.5, "price")).toEqual({ text: "4,990.50", suffix: "" });
  expect(text(4990.25, "price", true)).toEqual({ text: "+4,990.25", suffix: "" });
  expect(text(-6000, "price")).toEqual({ text: "−6,000.00", suffix: "" });
});

test("a string cell prints as written and an empty one as a dash", () => {
  expect(cellText("Technology", undefined, String)).toBe("Technology");
  expect(cellText("Technology", "price", String)).toBe("Technology");
  expect(cellText("", undefined, String)).toBe("—");
});

test("a signed percent prints +1.23%, −1.23% and 0.00%; unsigned, no plus", () => {
  expect(cellText(1.234, "percent", String, true)).toBe("+1.23%");
  expect(cellText(-1.234, "percent", String, true)).toBe("−1.23%");
  expect(cellText(0, "percent", String, true)).toBe("0.00%");
  expect(cellText(1.234, "percent", String)).toBe("1.23%");
  expect(cellText(Number.NaN, "percent", String, true)).toBe("—");
});

test("a column named signed prints its sign in the tooltip; others do not", () => {
  const rows = columnsOf([{ change_pct: 1.234, weight: 6.5 }], ["change_pct", "weight"], []);
  const cols = { units: { change_pct: "percent", weight: "percent" } as const, estimated: new Set<string>(), names: ["change_pct", "weight"], shape: null, signed: ["change_pct"] };
  expect(tipLines(rows, 0, 0, cols, String).map((line) => line.text)).toEqual(["+1.23%", "6.50%"]);
});

test("a string column's tooltip line prints its cell, a list column's still its element", () => {
  const rows = columnsOf([{ name: "Apple Inc.", sector: "", price: ["1", "2"] }], [], ["price"], ["name", "sector"]);
  const cols = { units: {}, estimated: new Set<string>(), names: ["name", "sector", "price"], shape: null };
  expect(tipLines(rows, 0, 2, cols, String)).toEqual([
    { name: "Name", text: "Apple Inc.", est: false },
    { name: "Sector", text: "—", est: false },
    { name: "Price", text: "2", est: false },
  ]);
});

test("keeps: a pinned tooltip holds inside the box spanning its pin point and its rect, padded 8px, and nowhere else", () => {
  const pin = { x: 100, y: 100 };
  const tip = { x: 112, y: 112, w: 80, h: 40 };
  expect(keeps(pin, tip, { x: 106, y: 106 })).toBe(true);
  expect(keeps(pin, tip, { x: 150, y: 130 })).toBe(true);
  expect(keeps(pin, tip, { x: 92, y: 92 })).toBe(true);
  expect(keeps(pin, tip, { x: 200, y: 160 })).toBe(true);
  expect(keeps(pin, tip, { x: 91, y: 100 })).toBe(false);
  expect(keeps(pin, tip, { x: 150, y: 161 })).toBe(false);
  expect(keeps(pin, tip, { x: 201, y: 130 })).toBe(false);
});

test("useTipHold: a pointer still for DWELL_MS pins the tip until it leaves the kept box; Esc (the overlay stack's topmost) hides it until the item changes", async () => {
  jest.useFakeTimers();
  let hold!: ReturnType<typeof useTipHold>;
  function Probe() {
    const el = useRef<HTMLDivElement>(null);
    hold = useTipHold(el, true);
    useLayoutEffect(() => void Object.assign(el.current!, { getBoundingClientRect: () => ({ left: 112, top: 112, width: 80, height: 40 }) as DOMRect }), []);
    return createElement("div", { ref: el });
  }
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  try {
    await act(async () => root.render(createElement(Probe)));
    const move = (item: number | null, x: number, y: number) => act(async () => void hold.move(item, { x, y }));
    await move(1, 100, 100);
    await act(async () => void jest.advanceTimersByTime(DWELL_MS - 1));
    expect(hold.pinned).toBe(false);
    await act(async () => void jest.advanceTimersByTime(1));
    expect(hold.pinned).toBe(true);
    expect(hold.move(2, { x: 150, y: 130 })).toBe(true);
    await move(2, 300, 300);
    expect(hold.pinned).toBe(false);

    await act(async () => void closeTopmost());
    expect(hold.hidden).toBe(true);
    await move(2, 310, 300);
    await act(async () => void jest.advanceTimersByTime(DWELL_MS));
    expect([hold.hidden, hold.pinned]).toEqual([true, false]);
    await move(3, 320, 300);
    expect(hold.hidden).toBe(false);
    await act(async () => void closeTopmost());
    await act(async () => hold.leave());
    expect(hold.hidden).toBe(false);
  } finally {
    await act(async () => root.unmount());
    jest.useRealTimers();
  }
});
