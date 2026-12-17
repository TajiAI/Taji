// The landing's coverage table: per class, every capability some provider offers, off the kernel's coverage fixture.
// An unmeasured mark is not a claim, so only `yes` marks a cell.
import fixture from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import { HISTORY, LIVE, REFERENCE } from "../connections/data";
import { CLASSES, FACETS, LABEL, caps, type CoverageNode, type DataRow } from "../connections/model";

export type CoverageRow = { label: string; marks: boolean[] };
export type CoverageGroup = { label: string; rows: CoverageRow[] };
/** One tab: the classes some row marks, and the groups over them. */
export type CoverageView = { classes: string[]; groups: CoverageGroup[] };

export function coverage(node: CoverageNode): { orders: CoverageView; data: CoverageView } {
  const all = caps(node);
  const ordered = (cls: string, type: string) => all.find((cap) => cap.id === `${cls}.${type}`)?.marks ?? {};
  const served = (cls: string, has: (row: DataRow) => boolean) =>
    node.data.some((row) => row.class === cls && row.offered_data !== null && has(row));

  const facets = [...new Set(Object.values(FACETS).flatMap((groups) => groups.map(([name]) => name)))];
  type Group = [string, [string, (cls: string) => boolean][]];
  const orders = facets.map((facet): Group => {
    const types = [...new Set(Object.values(FACETS).flatMap((groups) => groups.find(([name]) => name === facet)?.[1] ?? []))];
    return [facet, types.map((type) => [LABEL[type] ?? type, (cls) => Object.values(ordered(cls, type)).includes("yes")])];
  });
  const data: Group[] = [
    ["History", HISTORY.map(([label, product, interval]) => [label, (cls) =>
      served(cls, (row) => row.offered_data!.history.includes(product) && (interval === null || row.intervals.includes(interval)))])],
    ["Live", LIVE.map(([label, product]) => [label, (cls) =>
      served(cls, (row) => row.offered_data!.live.includes(product) || row.offered_data!.realtime.includes(product))])],
    ["Reference", REFERENCE.map(([label, product]) => [label, (cls) => served(cls, (row) => row.offered_data!.history.includes(product))])],
  ];
  const view = (groups: Group[]): CoverageView => {
    const marked = groups.map(([label, rows]) => ({ label, rows: rows.map(([row, has]) => ({ label: row, marks: CLASSES.map((c) => has(c.id)) })) }));
    const columns = CLASSES.map((_, i) => marked.some((group) => group.rows.some((row) => row.marks[i])));
    return {
      classes: CLASSES.filter((_, i) => columns[i]).map((c) => c.name),
      groups: marked
        .map(({ label, rows }) => ({
          label,
          rows: rows.filter((row) => row.marks.includes(true)).map((row) => ({ label: row.label, marks: row.marks.filter((_, i) => columns[i]) })),
        }))
        .filter((group) => group.rows.length > 0),
    };
  };
  return { orders: view(orders), data: view(data) };
}

export const COVERAGE = coverage(fixture as unknown as CoverageNode);
