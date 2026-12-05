import { expect, test } from "bun:test";
import { COVERAGE } from "./coverage";

const mark = (view: "orders" | "data", group: string, row: string, cls: string) =>
  COVERAGE[view].groups.find((g) => g.label === group)?.rows.find((r) => r.label === row)?.marks[COVERAGE[view].classes.indexOf(cls)];

test("the union marks what some provider offers and nothing else", () => {
  expect(mark("orders", "Protection", "Bracket", "Equities")).toBe(true);
  expect(mark("orders", "Sizing", "Fractional", "Futures")).not.toBe(true);
  expect(mark("data", "History", "Minute bars", "Equities")).toBe(true);
});

test("a view drops a class it marks nowhere", () => {
  expect(COVERAGE.orders.classes).not.toContain("Index");
  expect(COVERAGE.data.classes).toContain("Index");
});

test("every row and every column of a view is marked somewhere", () => {
  for (const { classes, groups } of Object.values(COVERAGE)) {
    expect(groups.length).toBeGreaterThan(0);
    for (const group of groups) {
      expect(group.rows.length).toBeGreaterThan(0);
      for (const row of group.rows) {
        expect(row.marks.length).toBe(classes.length);
        expect(row.marks).toContain(true);
      }
    }
    classes.forEach((_, i) => expect(groups.some((g) => g.rows.some((r) => r.marks[i]))).toBe(true));
  }
});
