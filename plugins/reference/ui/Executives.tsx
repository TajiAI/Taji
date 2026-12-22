// The Financials' Executives tab: the proxy statements' summary compensation tables (`get/executive_comp`) by fiscal
// year, each executive's newest-filed row of a year, every figure the kernel's.
import { useMemo } from "react";
import { rowsOf } from "@taji/kit/filings/rows";
import { symbolsWord } from "@taji/kit/state/item";
import { useRows } from "@taji/plugin";
import Table, { type Columns } from "@taji/kit/table/Table";
import Empty from "./Empty";

/** A `get/executive_comp` row (`taji_brokerage::reference` `executive_comp`): dollars as exact text. */
export type Comp = {
  accession: string;
  symbol: string;
  knowable_utc: number;
  filed: string | null;
  year: number | null;
  name: string;
  title: string | null;
  salary: string | null;
  bonus: string | null;
  stock_awards: string | null;
  option_awards: string | null;
  non_equity: string | null;
  other: string | null;
  total: string | null;
};

const DOLLARS = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });

/** Whole dollars: `1,050,000`, `0` for a zero, `—` where the table states none. */
export function dollars(text: string | null): string {
  const n = text === null || text.trim() === "" ? NaN : Number(text);
  return Number.isFinite(n) ? DOLLARS.format(n) : "—";
}

/** Each executive's row of each year off the newest proxy stating it (a proxy restates two years before its own), newest year first. */
export function compOf(rows: Comp[]): Comp[] {
  const newest = new Map<string, Comp>();
  for (const row of rows) {
    const key = `${row.year}|${row.name}`;
    const was = newest.get(key);
    if (!was || was.knowable_utc <= row.knowable_utc) newest.set(key, row);
  }
  return [...newest.values()].sort((a, b) => (b.year ?? 0) - (a.year ?? 0));
}

const money = (key: keyof Comp & string, header: string): Columns<Comp>[number] => ({ id: key, header, cell: ({ row }) => dollars(row.original[key] as string | null), meta: { width: "132px", n: true } });

const COLUMNS: Columns<Comp> = [
  {
    id: "name",
    header: "Executive",
    cell: ({ row }) => (
      <span className="fn-who">
        {row.original.name}
        {row.original.title && <span className="t3">{row.original.title}</span>}
      </span>
    ),
  },
  money("salary", "Salary"),
  money("bonus", "Bonus"),
  money("stock_awards", "Stock awards"),
  money("option_awards", "Option awards"),
  money("non_equity", "Non-equity"),
  money("other", "Other"),
  money("total", "Total"),
];

const compKey = (row: Comp) => `${row.year}|${row.name}`;

export default function Executives({ item }: { item: string }) {
  const answer = useRows("executive_comp", symbolsWord(item));
  const rows = useMemo(() => compOf(rowsOf<Comp>(answer.data)), [answer.data]);
  // Its head over an empty row while the proxies are read.
  if (answer.pending) return <Table columns={COLUMNS} rows={[]} rowKey={compKey} empty={null} label="Executive compensation" />;
  if (!rows.length) return <Empty item={item} label="Executives" product="executive_comp" error={answer.error} eid="financials.unserved" />;
  return <Table columns={COLUMNS} rows={rows} rowKey={compKey} empty={null} label="Executive compensation" group={(row) => (row.year === null ? "Fiscal year unstated" : `Fiscal ${row.year}`)} />;
}
