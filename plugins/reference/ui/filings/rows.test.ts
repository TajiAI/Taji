import { expect, test } from "bun:test";
import { tableFromIPC } from "apache-arrow";
import { ROW_ARROWS } from "@taji/plugin/test";
import { rowsBodyOf } from "@taji/plugin";
import { flagsOf, groupEvents, rowsOf, titleOf, totalOf, type Filing } from "@taji/kit/filings/rows";

test("a search's rows and its summary.total, off the kernel's Arrow and metadata", () => {
  const hit = { accession: "0000000001-25-000001", cik: "320193", symbols: ["AAPL"], filed: "2025-10-31", form: "10-K", snippet_hit: "tariff" };
  const answer = rowsBodyOf(tableFromIPC(ROW_ARROWS["get/filings"]({ rows: [hit], summary: { "": { total: 3854 } } })));
  expect(rowsOf<Filing>(answer)[0]).toMatchObject({ ...hit, items: [], flags: [], event_kind: null, period: null });
  expect(totalOf(answer)).toBe(3854);
  expect(totalOf(rowsBodyOf(tableFromIPC(ROW_ARROWS["get/filings"]({ rows: [hit] }))))).toBeNull();
});

test("a title that only restates the form reads as the form's name; an event's flags are each item once", () => {
  const filing = (form: string, title: string | null, flags: string[] = []) => ({ form, title, flags }) as Filing;
  expect([filing("10-Q", "10-Q"), filing("4", "FORM 4"), filing("8-K", null), filing("8-K", "Earnings release")].map(titleOf)).toEqual(["Quarterly report", "Insider transaction", "Current report", "Earnings release"]);
  expect(flagsOf([filing("8-K", null, ["5.02"]), filing("8-K", null, ["5.02"]), filing("8-K", null, ["4.02"])])).toEqual(["5.02", "4.02"]);
});

test("events group by the kernel's event_id: three same-titled 8-Ks are three cards, a report and its release one", () => {
  const row = (accession: string, form: string, filed: string, kind: Filing["event_kind"], id: string | null) =>
    ({ accession, form, filed, event_kind: kind, event_title: kind && "Departure of Directors", event_id: id }) as Filing;
  const rows = [
    row("o3", "8-K", "2025-09-10", "corporate", "o3"),
    row("o2", "8-K", "2024-09-10", "corporate", "o2"),
    row("o1", "8-K", "2023-09-10", "corporate", "o1"),
    row("q", "10-Q", "2026-01-30", "earnings", "c:Q1"),
    row("q8", "8-K", "2026-01-29", "earnings", "c:Q1"),
    row("f4", "4", "2025-07-30", null, null),
  ];
  expect(groupEvents(rows, "").map((one) => one.filings.map((filing) => filing.accession))).toEqual([["o3"], ["o2"], ["o1"], ["q", "q8"]]);
  expect(groupEvents(rows, "earnings").map((one) => one.id)).toEqual(["c:Q1"]);
});
