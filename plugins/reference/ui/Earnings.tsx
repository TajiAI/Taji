// The Financials' Earnings tab: each quarter's EPS and revenue beside what analysts expected, the next report first
// (`get/earnings`), and the company's earnings calls (`get/transcripts`), each opening its transcript; every figure and
// surprise the kernel's. Details draws the last of the bars.
import { useMemo, useState } from "react";
import { addDays, earningsOf, isAhead, type Earning } from "@taji/kit/calendar/rows";
import { dayWords, rowsOf } from "@taji/kit/filings/rows";
import { Chart, figure, type Unit } from "@taji/kit/financials/Chart";
import { signedPct } from "@taji/kit/financials/rows";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import Table, { type Columns } from "@taji/kit/table/Table";
import { Unserved, useRows } from "@taji/plugin";
import Empty from "./Empty";
import { Block, broke, fiveYears, monthOf, Reading } from "./parts";
import Transcript, { callName, type Call } from "./Transcript";

/** The reports the tab reads: five years back, and ahead through the next quarter, where an upcoming one is dated. */
export function reportsAsk(item: string): string {
  const { from, today } = fiveYears();
  return `${symbolsWord(item)}&from=${from}&to=${addDays(today, 120)}`;
}

/** The next report first, any after it, then the reported ones, the latest first. */
export function inOrder(rows: Earning[], today: string): Earning[] {
  const [ahead, past] = [rows.filter((row) => isAhead(row, today)), rows.filter((row) => !isAhead(row, today))];
  return [...ahead.sort((a, b) => a.date.localeCompare(b.date)), ...past.sort((a, b) => b.date.localeCompare(a.date))];
}

/** Each row's label under the chart: its fiscal period (`Q3 '26`) where every row states one, else the month it reports in. */
export const quarterWords = (rows: Earning[]): string[] =>
  rows.every((row) => row.fiscalPeriod !== null && row.fiscalYear !== null) ? rows.map((row) => `${row.fiscalPeriod} '${String(row.fiscalYear).slice(-2)}`) : rows.map((row) => monthOf(row.date));

const SESSION = { pre: "Before the open", post: "After the close" };

function Surprise({ by, pct, unit }: { by: number | null; pct: number | null; unit: Unit }) {
  if (by === null) return "—";
  return (
    <span className={by > 0 ? "fn-up" : by < 0 ? "fn-down" : undefined}>
      {by > 0 && "+"}
      {figure(by, unit)}
      {pct !== null && ` (${signedPct(pct)})`}
    </span>
  );
}

const columns = (today: string): Columns<Earning> => [
  {
    id: "date",
    header: "Report",
    cell: ({ row: { original: row } }) => (
      <span className="fn-who">
        <span>{dayWords(row.date)}</span>
        <span className="t3">
          {[row.fiscalPeriod, row.fiscalYear].filter((one) => one !== null).join(" ")} {isAhead(row, today) && <b className="fn-next">Upcoming</b>}
        </span>
      </span>
    ),
    meta: { width: "144px" },
  },
  { id: "eps", header: "EPS reported", cell: ({ row }) => figure(row.original.epsActual, "price"), meta: { width: "124px", n: true } },
  { id: "eps_estimate", header: "EPS estimated", cell: ({ row }) => figure(row.original.epsEstimate, "price"), meta: { width: "136px", n: true } },
  { id: "eps_surprise", header: "EPS surprise", cell: ({ row }) => <Surprise by={row.original.epsSurprise} pct={row.original.epsSurprisePct} unit="price" />, meta: { width: "148px", n: true } },
  { id: "revenue", header: "Revenue reported", cell: ({ row }) => figure(row.original.revenueActual), meta: { width: "160px", n: true } },
  { id: "revenue_estimate", header: "Revenue estimated", cell: ({ row }) => figure(row.original.revenueEstimate), meta: { width: "168px", n: true } },
  { id: "revenue_surprise", header: "Revenue surprise", cell: ({ row }) => <Surprise by={row.original.revenueSurprise} pct={row.original.revenueSurprisePct} unit="money" />, meta: { width: "172px", n: true } },
  { id: "session", header: "Time", cell: ({ row }) => (row.original.session ? SESSION[row.original.session] : "—"), meta: { width: "148px" } },
];

const CALLS: Columns<Call> = [
  { id: "call", header: "Call", cell: ({ row }) => callName(row.original), meta: { width: "240px" } },
  { id: "date", header: "Date", cell: ({ row }) => (row.original.date ? dayWords(row.original.date) : "—"), meta: { width: "140px" } },
];

// One quarter may hold two rows, and one day two reports: a row's place tells them apart.
const placed = (row: Earning, i: number) => `${row.date}|${i}`;
const callKey = (row: Call, i: number) => `${callName(row)}|${row.date}|${i}`;

/** `item`'s reports, the oldest first. */
export function useReports(item: string): { rows: Earning[]; pending: boolean; error: Error | null } {
  const { data, pending, error } = useRows("earnings", reportsAsk(item));
  return { rows: useMemo(() => (earningsOf(data) ?? []).sort((a, b) => a.date.localeCompare(b.date)), [data]), pending, error };
}

/** Each report's EPS beside what was expected, the last `shown` at a time. */
export const PerShare = ({ rows, shown }: { rows: Earning[]; shown?: number }) => (
  <Chart
    periods={quarterWords(rows)}
    series={[
      { name: "Reported", color: 0, unit: "price", values: rows.map((row) => row.epsActual) },
      { name: "Estimated", color: 1, unit: "price", values: rows.map((row) => row.epsEstimate) },
    ]}
    shown={shown}
    eid="financials.earnings.chart"
  />
);

/** No report drawn: why none was served, or that the company made none. */
export const NoReports = ({ item, error }: { item: string; error: Error | null }) =>
  error ? <Unserved label="Earnings" product="earnings" error={error} /> : <p className="fo-none">No earnings reported by {textOf(item)} in the last five years.</p>;

export default function Earnings({ item }: { item: string }) {
  const { today } = fiveYears();
  const answer = useReports(item);
  const listed = useRows("transcripts", symbolsWord(item));
  const [open, setOpen] = useState<Call | null>(null);
  const rows = useMemo(() => inOrder(answer.rows, today), [answer.rows, today]);
  const heads = useMemo(() => columns(today), [today]);
  const calls = rowsOf<Call>(listed.data);
  if (!rows.length && !calls.length && answer.error && listed.error && !broke(answer.error) && !broke(listed.error))
    return <Empty item={item} label="Earnings" product="earnings" error={answer.error} eid="financials.unserved" />;
  return (
    <div className="fn-stack">
      <Block title="Earnings per share" eid="financials.earnings.eps" pending={answer.pending}>
        {rows.length ? <PerShare rows={answer.rows} /> : answer.pending ? <div className="fn-plot-empty" /> : <NoReports item={item} error={answer.error} />}
      </Block>
      {(rows.length > 0 || answer.pending) && (
        <Block title="Reports" eid="financials.earnings.reports" pending={answer.pending}>
          <Table columns={heads} rows={rows} rowKey={placed} empty={<Reading what="the reports" />} label="Earnings reports" />
        </Block>
      )}
      <Block title="Calls" eid="financials.earnings.calls" pending={listed.pending}>
        {calls.length || listed.pending ? (
          <Table columns={CALLS} rows={calls} rowKey={callKey} onRow={setOpen} picks={(row) => row.fiscal_year !== null && row.fiscal_quarter !== null} empty={<Reading what="the calls" />} label="Earnings calls" />
        ) : listed.error ? (
          <Unserved label="An earnings call's transcript" product="transcripts" error={listed.error} />
        ) : (
          <p className="fo-none">No earnings calls held for {textOf(item)}.</p>
        )}
      </Block>
      {open && <Transcript item={item} call={open} onClose={() => setOpen(null)} />}
    </div>
  );
}
