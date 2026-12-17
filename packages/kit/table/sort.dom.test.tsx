import { mountIn, press, registerDom } from "../test/dom";
import { expect, test } from "bun:test";
import type { Columns, Sort } from "./Table";

registerDom();
const { createElement } = await import("react");
const { default: Table } = await import("./Table");

type Row = { symbol: string; last: number | null; name: string };
const ROWS: Row[] = [
  { symbol: "BBB", last: 9, name: "beta" },
  { symbol: "AAA", last: null, name: "Alpha" },
  { symbol: "CCC", last: 100, name: "gamma" },
  { symbol: "DDD", last: 20, name: "delta" },
];
const COLUMNS: Columns<Row> = [
  { id: "symbol", header: "Symbol", accessorFn: (row) => row.symbol, cell: ({ row }) => row.original.symbol },
  { id: "last", header: "Last", accessorFn: (row) => row.last, cell: ({ row }) => `$${row.original.last ?? ""}`, meta: { n: true } },
  { id: "name", header: "Name", cell: ({ row }) => row.original.name },
];

const draw = (extra: { sort?: Sort | null; onSort?: (to: Sort | null) => void } = {}) =>
  mountIn(createElement(Table<Row>, { columns: COLUMNS, rows: ROWS, rowKey: (row) => row.symbol, empty: "none", onRow: () => {}, ...extra }));
const heads = (host: HTMLElement) => Object.fromEntries([...host.querySelectorAll("th")].map((th) => [th.textContent, th]));
const order = (host: HTMLElement) => [...host.querySelectorAll("tbody tr")].map((tr) => tr.querySelector("td")!.textContent);

test("a head's clicks cycle aria-sort ascending, descending, none, and say so in one status line", async () => {
  const host = await draw();
  const last = heads(host)["Last"]!;
  const button = last.querySelector("button")!;
  expect(last.getAttribute("aria-sort")).toBeNull();
  const line = host.querySelector('[role="status"]')!;
  expect(host.querySelectorAll('[role="status"]').length).toBe(1);
  await press(button);
  expect(last.getAttribute("aria-sort")).toBe("ascending");
  expect(line.textContent).toBe("Sorted by Last, ascending");
  await press(button);
  expect(last.getAttribute("aria-sort")).toBe("descending");
  await press(button);
  expect(last.getAttribute("aria-sort")).toBeNull();
  expect(line.textContent).toBe("Unsorted");
  expect(order(host)).toEqual(["BBB", "AAA", "CCC", "DDD"]);
});

test("rows sort on raw values: 9 before 20 before 100, text apart from case, a null last either way; no sort on a column with no accessor", async () => {
  const host = await draw();
  const { Last, Symbol, Name } = heads(host);
  expect(Name!.querySelector("button")).toBeNull();
  await press(Last!.querySelector("button")!);
  expect(order(host)).toEqual(["BBB", "DDD", "CCC", "AAA"]);
  await press(Last!.querySelector("button")!);
  expect(order(host)).toEqual(["CCC", "DDD", "BBB", "AAA"]);
  await press(Symbol!.querySelector("button")!);
  expect(order(host)).toEqual(["AAA", "BBB", "CCC", "DDD"]);
  expect(Last!.getAttribute("aria-sort")).toBeNull();
  expect(Symbol!.getAttribute("aria-sort")).toBe("ascending");
});

test("a sort moves the same row nodes and keeps focus on the head's button", async () => {
  const host = await draw();
  const before = new Map([...host.querySelectorAll("tbody tr")].map((tr) => [tr.querySelector("td")!.textContent, tr]));
  const button = heads(host)["Last"]!.querySelector("button")!;
  button.focus();
  await press(button);
  expect(order(host)).toEqual(["BBB", "DDD", "CCC", "AAA"]);
  for (const tr of host.querySelectorAll("tbody tr")) expect(tr).toBe(before.get(tr.querySelector("td")!.textContent)!);
  expect(document.activeElement).toBe(button);
  expect(heads(host)["Last"]!.querySelector("button")).toBe(button);
});

test("a caller that holds the sort sees each change and draws the sort it is given", async () => {
  const seen: (Sort | null)[] = [];
  const host = await draw({ sort: { id: "last", dir: -1 }, onSort: (to) => seen.push(to) });
  expect(order(host)).toEqual(["CCC", "DDD", "BBB", "AAA"]);
  expect(heads(host)["Last"]!.getAttribute("aria-sort")).toBe("descending");
  await press(heads(host)["Last"]!.querySelector("button")!);
  expect(seen).toEqual([null]);
});
