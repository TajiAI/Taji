// The Financials' Dividends tab: the cash dividends of the last five years and those declared ahead, by ex-date
// (`get/corporate_actions`), as bars and as a table, every amount the kernel's; Details draws the last of the bars.
import { useMemo } from "react";
import { addDays, dividendsOf, type Dividend } from "@taji/kit/calendar/rows";
import { dayWords } from "@taji/kit/filings/rows";
import { Chart, figure } from "@taji/kit/financials/Chart";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import Table, { type Columns } from "@taji/kit/table/Table";
import { Unserved, useRows } from "@taji/plugin";
import Empty from "./Empty";
import { Block, fiveYears, monthOf, Reading } from "./parts";

/** The actions of five years through today, the widest span the kernel answers in one read. */
export function paidAsk(item: string): string {
  const { from, today } = fiveYears();
  return `${symbolsWord(item)}&from=${from}&to=${today}`;
}
/** Those dated ahead: a dividend is declared weeks before its ex-date. */
export function aheadAsk(item: string): string {
  const { today } = fiveYears();
  return `${symbolsWord(item)}&from=${addDays(today, 1)}&to=${addDays(today, 120)}`;
}

const day = (key: "paid" | "recorded" | "declared", header: string): Columns<Dividend>[number] => ({ id: key, header, cell: ({ row }) => (row.original[key] ? dayWords(row.original[key]) : "—"), meta: { width: "128px" } });

const columns = (today: string): Columns<Dividend> => [
  {
    id: "date",
    header: "Ex-date",
    cell: ({ row }) => (
      <span className="fn-who">
        <span>{dayWords(row.original.date)}</span>
        {row.original.date > today && <b className="fn-next">Upcoming</b>}
      </span>
    ),
    meta: { width: "124px" },
  },
  {
    id: "amount",
    header: "Amount",
    cell: ({ row }) => (
      <>
        {figure(row.original.amount, "share")}
        {row.original.currency && <span className="t3"> {row.original.currency}</span>}
      </>
    ),
    meta: { width: "116px", n: true },
  },
  day("paid", "Paid"),
  day("recorded", "Record"),
  day("declared", "Declared"),
];

// A regular and a special dividend may share a day: a row's place tells them apart.
const placed = (row: Dividend, i: number) => `${row.date}|${i}`;

/** `item`'s dividends, the oldest first; `error` where the past ones were refused, `aheadError` those declared ahead, none read before. */
export function useDividends(item: string): { rows: Dividend[]; pending: boolean; error: Error | null; aheadError: Error | null } {
  const [paid, ahead] = [useRows("corporate_actions", paidAsk(item)), useRows("corporate_actions", aheadAsk(item))];
  const rows = useMemo(() => [paid.data, ahead.data].flatMap((one) => dividendsOf(one) ?? []).sort((a, b) => a.date.localeCompare(b.date)), [paid.data, ahead.data]);
  return { rows, pending: paid.pending || ahead.pending, error: paid.data === undefined ? paid.error : null, aheadError: ahead.data === undefined ? ahead.error : null };
}

/** The dividends as bars, the last `shown` at a time. */
export const Amounts = ({ rows, shown }: { rows: Dividend[]; shown?: number }) => (
  <Chart periods={rows.map((row) => monthOf(row.date))} series={[{ name: "Amount", color: 0, unit: "share", values: rows.map((row) => row.amount) }]} shown={shown} eid="financials.dividends.chart" />
);

export const NoDividends = ({ item, eid }: { item: string; eid?: string }) => (
  <p className="fo-none" data-eid={eid}>
    No dividends from {textOf(item)} in the last five years.
  </p>
);

/** The past ones refused: why, beside any declared ahead, which another read answered. */
export const PastUnread = ({ error }: { error: Error }) => <Unserved label="The last five years of dividends" product="corporate_actions" error={error} />;

/** Those declared ahead refused: why, beside the past ones. */
export const AheadUnread = ({ error }: { error: Error }) => <Unserved label="Dividends declared ahead" product="corporate_actions" error={error} />;

export default function Dividends({ item }: { item: string }) {
  const { today } = fiveYears();
  const { rows, pending, error, aheadError } = useDividends(item);
  const latest = useMemo(() => [...rows].reverse(), [rows]);
  const heads = useMemo(() => columns(today), [today]);
  if (error && !rows.length) return <Empty item={item} label="Dividends" product="corporate_actions" error={error} eid="financials.unserved" />;
  const aheadUnread = !pending && aheadError && <AheadUnread error={aheadError} />;
  if (!pending && !rows.length)
    return (
      <>
        <NoDividends item={item} eid="financials.dividends.none" />
        {aheadUnread}
      </>
    );
  return (
    <div className="fn-stack">
      <Block title="Dividends per share" eid="financials.dividends.amounts" pending={pending}>
        {pending ? <div className="fn-plot-empty" /> : error ? <PastUnread error={error} /> : <Amounts rows={rows} />}
      </Block>
      <Block title="Payments" eid="financials.dividends.payments" pending={pending}>
        {aheadUnread}
        <Table columns={heads} rows={pending ? [] : latest} rowKey={placed} empty={<Reading what="the dividends" />} label="Dividends" />
      </Block>
    </div>
  );
}
