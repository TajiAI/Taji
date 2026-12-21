// A product's rows as a table that sorts, for a pane that lays out parts. `taji.table` (`plugins/stock/ui/Table.tsx`) is the window's
// alone: it reads and posts under `desk/`, which a frame may not.
import { useState } from "react";
import KitTable, { type Columns, type Sort } from "@taji/kit/table/Table";
import { decimalNumber, textOf, useDisplayTz } from "../../index";
import { printed, type Format } from "./figures";
import { servedBy, showOnChart, useSource, Waiting, type Column, type Row, type Source } from "./parts";
import "./listing.css";

/** The kernel's stamps on every row: a cell's tip, no columns of a product's own. */
const STAMPS = ["symbol", "knowable_utc", "recorded", "version", "stated"];

/** `of`'s rows in `columns` (none: every one served), a head's click sorting them and a row's moving the chart. `sort` is the first
 *  sort or, with an `onSort` to hold it, the sort; `onShow` takes a clicked row's symbol instead. */
export function Listing({ of, columns, sort: given = null, onSort, onShow = showOnChart }: { of: Source; columns: Column[]; sort?: Sort | null; onSort?: (to: Sort | null) => void; onShow?: (symbol: string) => unknown }) {
  const zone = useDisplayTz();
  const [own, setOwn] = useState<Sort | null>(given);
  const { data, error, pending } = useSource(of);
  if (!data) return <Waiting label="The table" of={of} error={error} pending={pending} />;
  const names = Object.keys(data.rows[0] ?? {}).filter((name) => !STAMPS.includes(name));
  const led = data.rows.some((row) => row.symbol);
  const wanted: Column[] = columns.length ? columns.filter(({ column }) => !led || column !== "symbol") : names.map((column) => ({ column, format: column.endsWith("_utc") ? ("date" as Format) : undefined }));
  const by = servedBy(data);
  const tipOf = (row: Row) => {
    const [as, known] = [printed(row.ts_utc, "date", zone), printed(row.knowable_utc, "date", zone)];
    return [by && `From ${by}`, as && `As of ${as}`, known && `Known at ${known}`].filter(Boolean).join("\n");
  };
  const cells = wanted.map(
    ({ column, label, format }, i): Columns<Row>[number] => ({
      // A column named twice sorts by its first.
      id: wanted.findIndex((one) => one.column === column) === i ? column : `${column}#${i}`,
      header: label ?? column,
      accessorFn: (row) => decimalNumber(row[column]) ?? printed(row[column], format, zone),
      cell: ({ row }) => {
        const text = printed(row.original[column], format, zone);
        return text === null ? null : (
          <span tabIndex={0} data-tip={tipOf(row.original)}>
            {text}
          </span>
        );
      },
      meta: { n: decimalNumber(data.rows[0]?.[column]) !== null },
    }),
  );
  const symbols: Columns<Row> = led ? [{ id: "symbol", header: "Symbol", accessorFn: (row) => String(row.symbol ?? ""), cell: ({ row }) => textOf(String(row.original.symbol ?? "")) }] : [];
  return (
    <div className="listing">
      <KitTable<Row>
        dense
        label="Table rows"
        columns={[...symbols, ...cells]}
        rows={data.rows}
        rowKey={(row, i) => `${row.symbol}@${i}`}
        empty="No rows"
        picks={(row) => String(row.symbol ?? "").includes(":")}
        onRow={(row) => void onShow(String(row.symbol))}
        sort={onSort ? given : own}
        onSort={(to) => (onSort ?? setOwn)(to && { ...to, id: to.id.split("#")[0]! })}
      />
    </div>
  );
}
