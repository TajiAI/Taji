import { expect, test } from "bun:test";
import { navShown } from "./NavBar";

test("the navigation bar shows within 100px of it, sideways and below, and 73px above", () => {
  const bar = { left: 382, right: 566, top: 580, bottom: 604 };
  for (const [x, y] of [[300, 600], [282, 507], [666, 704], [474, 592]]) expect(navShown(bar, x!, y!)).toBe(true);
  for (const [x, y] of [[281, 590], [667, 590], [474, 506], [474, 705]]) expect(navShown(bar, x!, y!)).toBe(false);
});
