import { expect, test } from "bun:test";
import wireCoverage from "../../engine/crates/taji/tests/fixtures/wire/data-coverage-equity.json";
import wireFreshness from "../../engine/crates/taji/tests/fixtures/wire/data-freshness-equity.json";
import wireLayouts from "../../engine/crates/taji/tests/fixtures/wire/desk-layouts.json";
import type { LayoutRow } from "@taji/kit/shell/layout";
import { COVERAGE, FRESHNESS } from "./fixtures";

const keys = (o: object) => Object.keys(o).sort();
const same = (mock: object[], wire: object[]) => {
  const want = keys(wire[0]!);
  for (const one of mock) expect(keys(one)).toEqual(want);
};

test("the mock's coverage has the kernel's keys", () => {
  for (const cov of Object.values(COVERAGE)) {
    expect(keys(cov)).toEqual(keys(wireCoverage));
    same(cov.rows, wireCoverage.rows);
    same(cov.rows.flatMap((r) => r.sources), wireCoverage.rows.flatMap((r) => r.sources as object[]));
    same(cov.rows.flatMap((r) => r.extend), wireCoverage.rows.flatMap((r) => r.extend));
  }
});

test("the mock's freshness has the kernel's keys", () => {
  expect(keys(FRESHNESS)).toEqual(keys(wireFreshness));
  same(FRESHNESS.rows, wireFreshness.rows);
  same(FRESHNESS.rows.flatMap((r) => r.sources), wireFreshness.rows.flatMap((r) => r.sources));
});

test("the strip reads the kernel's layout rows, one active", () => {
  const rows: LayoutRow[] = wireLayouts;
  expect(rows.filter((row) => row.active)).toHaveLength(1);
});
