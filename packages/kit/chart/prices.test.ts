import { expect, test } from "bun:test";
import { mountIn, registerDom } from "../test/dom";

registerDom();
const { act, createElement } = await import("react");
const { publishPrices, pricesNow, usePrices, yOf } = await import("./prices");

test("a published window is heard by its symbol alone, and null clears it", async () => {
  const seen: (number | null)[] = [];
  function Reader() {
    seen.push(usePrices("future:NQZ26")?.p1 ?? null);
    return null;
  }
  await mountIn(createElement(Reader));
  await act(async () => {
    publishPrices("future:NQZ26", { p0: 21000, p1: 21500, top: 100, bottom: 500 });
    publishPrices("equity:SPY", { p0: 1, p1: 2, top: 0, bottom: 10 });
  });
  expect(seen.at(-1)).toBe(21500);
  expect(pricesNow("equity:SPY")?.p1).toBe(2);
  await act(async () => publishPrices("future:NQZ26", null));
  expect(seen.at(-1)).toBeNull();
  expect(pricesNow("future:NQZ26")).toBeNull();
});

test("a price maps linearly between the window's bottom and top", () => {
  const w = { p0: 21000, p1: 21500, top: 100, bottom: 500 };
  expect(yOf(w, 21000)).toBe(500);
  expect(yOf(w, 21500)).toBe(100);
  expect(yOf(w, 21250)).toBe(300);
});
