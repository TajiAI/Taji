// The one record table: @tanstack/react-table for the model, table.css for every
// rule a table wears. A column states its width, its cell classes and whether
// it is a number; the rest is the pattern.
import { tableFeatures, useTable, type RowData, type TableOptions } from "@tanstack/react-table";
import { Fragment, type HTMLAttributes, type ReactNode } from "react";
import { useScrollRegion } from "../ui/scrollRegion";
import "./table.css";

/** `n` right-aligns the column. */
export type Meta = { width?: string; td?: string; n?: boolean };
export const features = tableFeatures({ columnMeta: {} as Meta });
export type Columns<T extends RowData> = TableOptions<typeof features, T>["columns"];
type RowProps = HTMLAttributes<HTMLTableRowElement> & Record<`data-${string}`, string>;

export default function Table<Row extends RowData>({
  columns,
  rows,
  rowKey,
  dense,
  empty,
  selected,
  onRow,
  picks,
  rowProps,
  before,
  after,
  group,
  groupHead,
  label,
}: {
  columns: Columns<Row>;
  rows: Row[];
  rowKey: (row: Row, index: number) => string;
  dense?: boolean;
  empty: ReactNode;
  /** The `rowKey` of the selected row. */
  selected?: string | null;
  onRow?: (row: Row) => void;
  /** Whether `onRow` acts on a row; unset, it acts on every row. */
  picks?: (row: Row) => boolean;
  rowProps?: (row: Row) => RowProps;
  /** A line over a row, outside the data: the chain's spot. */
  before?: (row: Row) => ReactNode;
  /** A row's own answer, on its own line under it. */
  after?: (row: Row) => ReactNode;
  /** A group word per row: each run of equal words opens under its own label; undefined opens none. */
  group?: (row: Row) => string | undefined;
  /** What a group's head row shows in place of its word: a mark beside a name. */
  groupHead?: (row: Row) => ReactNode;
  /** Accessible name for the scrollable table region. */
  label?: string;
}) {
  const table = useTable<typeof features, Row>({ features, columns, data: rows, getRowId: rowKey });
  const classes = (meta: Meta | undefined) => [meta?.n ? "n" : "", meta?.td ?? ""].join(" ").trim() || undefined;
  const scroll = useScrollRegion<HTMLDivElement>(label);

  return (
    <div className={dense ? "tbl dense" : "tbl"} {...scroll}>
      <table>
        <colgroup>
          {table.getAllLeafColumns().map((column) => (
            <col key={column.id} style={{ width: column.columnDef.meta?.width }} />
          ))}
        </colgroup>
        <thead>
          {table.getHeaderGroups().map((group) => (
            <tr key={group.id}>
              {group.headers.map((header) => (
                <th
                  key={header.id}
                  scope={!header.isPlaceholder && header.subHeaders.length > 0 ? "colgroup" : "col"}
                  colSpan={header.colSpan}
                  className={header.column.columnDef.meta?.n ? "n" : undefined}
                >
                  {header.isPlaceholder ? null : <table.FlexRender header={header} />}
                </th>
              ))}
            </tr>
          ))}
        </thead>
        <tbody>
          {rows.length === 0 ? (
            <tr className="none">
              <td colSpan={table.getAllLeafColumns().length}>{empty}</td>
            </tr>
          ) : (
            table.getRowModel().rows.map((row, i, all) => {
              const own = rowProps?.(row.original);
              const act = onRow && (picks?.(row.original) ?? true) ? () => onRow(row.original) : undefined;
              const word = group?.(row.original);
              return (
                <Fragment key={row.id}>
                  {word !== undefined && (i === 0 || group!(all[i - 1]!.original) !== word) && (
                    <tr>
                      <th scope="colgroup" colSpan={table.getAllLeafColumns().length}>
                        <span className="pin">{groupHead ? groupHead(row.original) : word}</span>
                      </th>
                    </tr>
                  )}
                  {before?.(row.original)}
                  <tr
                    {...own}
                    className={[own?.className, act ? "pick" : ""].join(" ").trim() || undefined}
                    aria-current={(selected != null && row.id === selected) || undefined}
                    onClick={act}
                  >
                    {row.getAllCells().map((cell, c) => (
                      <td key={cell.id} className={classes(cell.column.columnDef.meta)}>
                        {act && c === 0 ? (
                          <button type="button" className="row-go">
                            <table.FlexRender cell={cell} />
                          </button>
                        ) : (
                          <table.FlexRender cell={cell} />
                        )}
                      </td>
                    ))}
                  </tr>
                  {after?.(row.original)}
                </Fragment>
              );
            })
          )}
        </tbody>
      </table>
    </div>
  );
}
