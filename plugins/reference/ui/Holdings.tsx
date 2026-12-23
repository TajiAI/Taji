// What a fund holds (`get/constituents` of its symbol), the largest first: the Financials' Holdings tab, and the ten
// largest in Details. Every figure is the kernel's; a bar is a weight beside the largest's.
import { useMemo } from "react";
import { rowsOf } from "@taji/kit/filings/rows";
import { figure } from "@taji/kit/financials/Chart";
import { signedPct } from "@taji/kit/financials/rows";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import { decimalNumber } from "@taji/kit/state/arrow";
import { itemOf, symbolsWord } from "@taji/kit/state/item";
import Table, { type Columns } from "@taji/kit/table/Table";
import { setSymbol, Unserved, useRows, type RowsBody } from "@taji/plugin";
import { send } from "@taji/plugin/window";
import { Reading } from "./parts";

/** A `get/constituents` row (`taji_brokerage::reference` `constituents`): its weight in percent, `sources` whose each column is. */
export type Holding = { symbol: string; name: string | null; sector: string | null; weight: string | null; last: string | null; change_pct: string | null; delayed?: boolean | null; sources?: { column: string; provider: string }[] | null };

const MOST = 100;
export const holdingsAsk = (item: string, limit = MOST) => `${symbolsWord(item)}&limit=${limit}`;

/** `answer` with its rows naming who gave their weights and prices, as a page's foot reads them. */
export function holdingsBy(answer: RowsBody | undefined): Partial<RowsBody> | undefined {
  const priced = ["weight", "last", "change_pct"];
  return answer && { ...answer, rows: rowsOf<Holding>(answer).flatMap((row) => (row.sources ?? []).filter((one) => priced.includes(one.column))) };
}

export const NoHoldings = ({ error, eid }: { error: unknown; eid?: string }) => <Unserved label="Holdings" product="constituents" error={error} eid={eid} />;

type Weighed = Holding & { of: number | null; share: number };

/** Each holding with its weight as a number (`of`) and its share of the largest one's in percent, a bar's width. */
export function weighed(rows: Holding[]): Weighed[] {
  const weights = rows.map((row) => decimalNumber(row.weight));
  const most = Math.max(0, ...weights.map((one) => one ?? 0));
  return rows.map((row, i) => ({ ...row, of: weights[i]!, share: most ? Math.max(0, ((weights[i] ?? 0) / most) * 100) : 0 }));
}

const Bar = ({ share }: { share: number }) => (
  <span className="fo-bar">
    <i style={{ width: `${share}%` }} />
  </span>
);

/** `late`: a holding whose price is a delayed one. */
const columns = (late: Weighed | undefined): Columns<Weighed> => [
  { id: "symbol", header: "Symbol", cell: ({ row }) => row.original.symbol, meta: { width: "92px" } },
  {
    id: "weight",
    header: "Weight",
    cell: ({ row }) => (
      <span className="fn-weight">
        <Bar share={row.original.share} />
        {figure(row.original.of, "pct")}
      </span>
    ),
    meta: { width: "176px", n: true },
  },
  { id: "name", header: "Name", cell: ({ row }) => row.original.name ?? "—", meta: { width: "240px" } },
  {
    id: "last",
    header: "Last",
    cell: ({ row }) => figure(decimalNumber(row.original.last), "price"),
    meta: { width: "104px", n: true, aside: late && <DelayedChip eid="financials.holdings.delayed" delay={{ provider: late.sources?.find((one) => one.column === "last")?.provider ?? null, delay_s: null }} short /> },
  },
  {
    id: "change",
    header: "Change",
    cell: ({ row }) => {
      const pct = decimalNumber(row.original.change_pct);
      return <span className={pct === null || pct === 0 ? undefined : pct > 0 ? "fn-up" : "fn-down"}>{signedPct(pct)}</span>;
    },
    meta: { width: "96px", n: true },
  },
  { id: "sector", header: "Sector", cell: ({ row }) => row.original.sector ?? "—", meta: { width: "196px" } },
];

// A fund may list one symbol twice: a row's place tells them apart.
const placed = (row: Holding, i: number) => `${row.symbol}|${i}`;

/** `item`'s `limit` largest holdings, each weighed. */
export function useHoldings(item: string, limit?: number): { rows: Weighed[]; pending: boolean; error: Error | null } {
  const { data, pending, error } = useRows("constituents", holdingsAsk(item, limit));
  return { rows: useMemo(() => weighed(rowsOf<Holding>(data)), [data]), pending, error };
}

/** The Holdings tab; a press on one shows it on `chart`, where the pane follows one. */
export default function Holdings({ item, chart }: { item: string; chart: string | null }) {
  const { rows, pending, error } = useHoldings(item);
  const heads = useMemo(() => columns(rows.find((row) => row.delayed)), [rows]);
  if (!pending && !rows.length) return <NoHoldings error={error} eid="financials.unserved" />;
  return (
    <>
      <Table columns={heads} rows={rows} rowKey={placed} onRow={chart ? (row) => void send(setSymbol(chart, itemOf("equity", row.symbol))) : undefined} empty={<Reading what="the holdings" />} label="Holdings" />
      {rows.length === MOST && <p className="fo-count">The {MOST} largest holdings.</p>}
    </>
  );
}

/** Details' section of a fund: `rows` each its symbol, a bar and its weight. */
export function Largest({ rows, pending }: { rows: Weighed[]; pending: boolean }) {
  return (
    <ul className="ds-held" data-pending={pending || undefined}>
      {rows.map((row, i) => (
        <li key={placed(row, i)}>
          <span data-tip={row.name ?? undefined}>{row.symbol}</span>
          <Bar share={row.share} />
          <b>{figure(row.of, "pct")}</b>
        </li>
      ))}
    </ul>
  );
}
