// A product's rows as a table that sorts, for a pane that lays out parts. `taji.table` (`plugins/stock/ui/Table.tsx`) is the window's
// alone: it reads and posts under `desk/`, which a frame may not.
import { useState } from "react";
import { namedItem, rowItem } from "@taji/kit/state/item";
import KitTable, { type Columns, type Sort } from "@taji/kit/table/Table";
import { decimalNumber, textOf, useDisplayTz, useRows, useTape } from "../../index";
import { columnText, printed, wordsOf, type Format } from "./figures";
import { Drawn, showOnChart, useSource, Waiting, whoseOf, type Column, type Row, type Source } from "./parts";
import "./listing.css";

/** The kernel's stamps on every row: a cell's tip, no columns of a product's own. */
const STAMPS = ["symbol", "knowable_utc", "knowable", "recorded", "version", "stated"];

/** `of`'s rows in `columns` (none: every one served), a head's click sorting them and a row's moving the chart. `sort` is the first
 *  sort or, with an `onSort` to hold it, the sort; `onShow` takes a clicked row's symbol instead. */
export function Listing({ of, columns, sort: given = null, onSort, onShow = showOnChart }: { of: Source; columns: Column[]; sort?: Sort | null; onSort?: (to: Sort | null) => void; onShow?: (symbol: string) => unknown }) {
  const zone = useDisplayTz();
  const [own, setOwn] = useState<Sort | null>(given);
  const { data, error, pending, held } = useSource(of);
  useTape(of, useRows(of.product as Parameters<typeof useRows>[0], new URLSearchParams(of.words).toString()).reread);
  if (!data?.rows.length) return <Waiting label="The table" of={of} error={error} pending={pending} />;
  const names = Object.keys(data.rows[0] ?? {}).filter((name) => !STAMPS.includes(name));
  const named = data.rows.some((row) => row.symbol);
  // The one symbol asked is said by whoever asked it: a column of it says nothing.
  const asked = of.words?.symbols;
  const led = named && !(asked && !asked.includes(",") && data.rows.every((row) => textOf(String(row.symbol ?? "")) === textOf(asked)));
  const wanted: Column[] = columns.length ? columns.filter(({ column }) => !named || column !== "symbol") : names.map((column) => ({ column, format: /_(utc|dt)$/.test(column) ? ("date" as Format) : undefined }));
  const texts = wanted.map(({ column, format }) => columnText(data.rows, column, format, zone));
  const tipOf = (row: Row) => {
    const [as, known] = [printed(row.ts_utc, "date", zone), printed(row.knowable_utc, "date", zone)];
    return [as && `As of ${as}`, known && `Known at ${known}`].filter(Boolean).join("\n");
  };
  const cells = wanted.map(
    ({ column, label, format }, i): Columns<Row>[number] => ({
      // A column named twice sorts by its first.
      id: wanted.findIndex((one) => one.column === column) === i ? column : `${column}#${i}`,
      header: label ?? wordsOf(column),
      // Text sorts as served: a day's words would sort by their month's name.
      accessorFn: (row) => decimalNumber(row[column]) ?? printed(row[column], "text", zone),
      cell: ({ row }) => {
        const text = texts[i]!(row.original[column], { ...data.fields?.[column], item: rowItem(row.original.symbol, asked) });
        return text === null ? null : (
          <span tabIndex={0} data-tip={tipOf(row.original)}>
            {text}
          </span>
        );
      },
      meta: { n: format !== "date" && decimalNumber(data.rows[0]?.[column]) !== null, tip: data.fields?.[column]?.calc },
    }),
  );
  const symbols: Columns<Row> = led ? [{ id: "symbol", header: "Symbol", accessorFn: (row) => String(row.symbol ?? ""), cell: ({ row }) => textOf(String(row.original.symbol ?? "")) }] : [];
  return (
    <Drawn held={held} whose={whoseOf(data)}>
      <div className="listing">
        <KitTable<Row>
          dense
          label="Table rows"
          columns={[...symbols, ...cells]}
          rows={data.rows}
          rowKey={(row, i) => `${row.symbol}@${i}`}
          empty="No rows"
          picks={(row) => namedItem(row.symbol, asked) !== undefined}
          onRow={(row) => void onShow(namedItem(row.symbol, asked)!)}
          sort={onSort ? given : own}
          onSort={(to) => (onSort ?? setOwn)(to && { ...to, id: to.id.split("#")[0]! })}
        />
      </div>
    </Drawn>
  );
}
