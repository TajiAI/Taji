// The Financials' Dividends tab: the cash dividends of the last five years by ex-date (`get/corporate_actions`), as bars
// and as a table, every amount the kernel's.
import { useMemo } from "react";
import { dividendsOf, type Dividend } from "@taji/kit/calendar/rows";
import { dayWords } from "@taji/kit/filings/rows";
import { Chart, figure } from "@taji/kit/financials/Chart";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import Table, { type Columns } from "@taji/kit/table/Table";
import { useRows } from "@taji/plugin";
import Empty from "./Empty";
import { Block, fiveYears, monthOf } from "./parts";

/** The actions the tab reads: five years back to now, the widest span the kernel answers. */
export const dividendsAsk = (item: string) => `${symbolsWord(item)}&from=${fiveYears().from}`;

const day = (key: "paid" | "recorded" | "declared", header: string): Columns<Dividend>[number] => ({ id: key, header, cell: ({ row }) => (row.original[key] ? dayWords(row.original[key]) : "—"), meta: { width: "128px" } });

const COLUMNS: Columns<Dividend> = [
  { id: "date", header: "Ex-date", cell: ({ row }) => dayWords(row.original.date), meta: { width: "128px" } },
  {
    id: "amount",
    header: "Amount",
    cell: ({ row }) => (
      <>
        {figure(row.original.amount, "share")}
        {row.original.currency && <span className="t3"> {row.original.currency}</span>}
      </>
    ),
    meta: { width: "128px", n: true },
  },
  day("paid", "Paid"),
  day("recorded", "Record"),
  day("declared", "Declared"),
];

// A regular and a special dividend may share a day: a row's place tells them apart.
const placed = (row: Dividend, i: number) => `${row.date}|${i}`;

export default function Dividends({ item }: { item: string }) {
  const answer = useRows("corporate_actions", dividendsAsk(item));
  const byDate = useMemo(() => (dividendsOf(answer.data) ?? []).sort((a, b) => a.date.localeCompare(b.date)), [answer.data]);
  const rows = useMemo(() => [...byDate].reverse(), [byDate]);
  if (answer.error && !rows.length) return <Empty item={item} label="Dividends" product="corporate_actions" error={answer.error} eid="financials.unserved" />;
  if (!answer.pending && !rows.length)
    return (
      <p className="fo-none" data-eid="financials.dividends.none">
        No dividends from {textOf(item)} in the last five years.
      </p>
    );
  return (
    <div className="fn-stack">
      <Block title="Dividends per share" eid="financials.dividends.amounts" pending={answer.pending}>
        {answer.pending ? <div className="fn-plot-empty" /> : <Chart periods={byDate.map((row) => monthOf(row.date))} series={[{ name: "Amount", color: 0, unit: "share", values: byDate.map((row) => row.amount) }]} eid="financials.dividends.chart" />}
      </Block>
      <Block title="Payments" eid="financials.dividends.payments" pending={answer.pending}>
        <Table columns={COLUMNS} rows={rows} rowKey={placed} empty={null} label="Dividends" />
      </Block>
    </div>
  );
}
