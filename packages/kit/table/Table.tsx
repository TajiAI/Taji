// The one record table: @tanstack/react-table for the model, table.css for every
// rule a table wears. A column states its width, its cell classes and whether
// it is a number; the rest is the pattern. A column with an `accessorFn` sorts: its head is a button, ascending,
// then descending, then the rows as served, on the raw values the accessor returns (nulls last), display only.
import { tableFeatures, useTable, type RowData, type TableOptions } from "@tanstack/react-table";
import { ArrowDown, ArrowUp } from "lucide-react";
import { Fragment, useMemo, useState, type HTMLAttributes, type ReactNode } from "react";
import { useScrollRegion } from "../ui/scrollRegion";
import Said, { useSaid } from "../ui/Said";
import { sortLine } from "../ui/sortLine";
import "./table.css";

/** `n` right-aligns the column; `lead` comes before the head's words and `aside` after them, outside its sort button: a
 *  menu, a caption; `tip` is what more a sorting head says of itself, a sum's formula. */
export type Meta = { width?: string; td?: string; n?: boolean; lead?: ReactNode; aside?: ReactNode; tip?: string };
export const features = tableFeatures({ columnMeta: {} as Meta });
export type Columns<T extends RowData> = TableOptions<typeof features, T>["columns"];
type RowProps = HTMLAttributes<HTMLTableRowElement> & Record<`data-${string}`, string>;
/** The column sorted by, its `id`; `dir` 1 ascending, -1 descending. */
export type Sort = { id: string; dir: 1 | -1 };
type Raw = number | string | null | undefined;
type RawOf<Row> = (row: Row, index: number) => Raw;
const rawOf = <Row extends RowData>(def: Columns<Row>[number]) => ("accessorFn" in def ? (def.accessorFn as RawOf<Row>) : undefined);

/** `rows` ordered by `raw` in `dir`: numbers by value, text by `localeCompare`, a null last either way; a tie keeps its served place. */
function sorted<Row>(rows: Row[], raw: RawOf<Row>, dir: 1 | -1): Row[] {
  const keyed = rows.map((row, i) => ({ row, key: raw(row, i) }));
  const order = (a: Raw, b: Raw) => (typeof a === "string" || typeof b === "string" ? String(a).localeCompare(String(b)) : Number(a) - Number(b));
  keyed.sort((a, b) => (a.key == null || b.key == null ? Number(a.key == null) - Number(b.key == null) : order(a.key, b.key) * dir));
  return keyed.map(({ row }) => row);
}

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
  still,
  sort,
  onSort,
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
  /** The box never scrolls (its CSS shows overflow): no tab stop or region, whatever it measures. */
  still?: boolean;
  /** The sort when the caller holds it (null none); unset, the table holds its own. */
  sort?: Sort | null;
  onSort?: (to: Sort | null) => void;
}) {
  const [own, setOwn] = useState<Sort | null>(null);
  const [said, say] = useSaid();
  const by = sort === undefined ? own : sort;
  const column = by && columns.find((one) => one.id === by.id);
  const raw = column && rawOf<Row>(column);
  const shown = useMemo(() => (by && raw ? sorted(rows, raw, by.dir) : rows), [rows, by, raw]);
  const table = useTable<typeof features, Row>({ features, columns, data: shown, getRowId: rowKey });
  const sortBy = (id: string, name: string) => {
    const to: Sort | null = by?.id !== id ? { id, dir: 1 } : by.dir === 1 ? { id, dir: -1 } : null;
    setOwn(to);
    onSort?.(to);
    say(sortLine(name, to ? (to.dir === 1 ? "ascending" : "descending") : null));
  };
  const sortable = columns.some((column) => rawOf<Row>(column));
  const classes = (meta: Meta | undefined) => [meta?.n ? "n" : "", meta?.td ?? ""].join(" ").trim() || undefined;
  const scroll = useScrollRegion<HTMLDivElement>(label);

  return (
    <div className={dense ? "tbl dense" : "tbl"} {...(still ? { ref: scroll.ref } : scroll)}>
      {sortable && <Said as="p" className="said-unseen" said={said} />}
      <table>
        <colgroup>
          {table.getAllLeafColumns().map((column) => (
            <col key={column.id} style={{ width: column.columnDef.meta?.width }} />
          ))}
        </colgroup>
        <thead>
          {table.getHeaderGroups().map((group) => (
            <tr key={group.id}>
              {group.headers.map((header) => {
                const head = header.isPlaceholder ? null : <table.FlexRender header={header} />;
                const id = header.column.id;
                const dir = by?.id === id ? by.dir : null;
                return (
                  <th
                    key={header.id}
                    scope={!header.isPlaceholder && header.subHeaders.length > 0 ? "colgroup" : "col"}
                    colSpan={header.colSpan}
                    className={header.column.columnDef.meta?.n ? "n" : undefined}
                    aria-sort={dir === null ? undefined : dir === 1 ? "ascending" : "descending"}
                  >
                    {head && header.column.columnDef.meta?.lead}
                    {head && rawOf<Row>(header.column.columnDef) ? (
                      <button type="button" className="th-sort" data-tip={header.column.columnDef.meta?.tip} aria-description={header.column.columnDef.meta?.tip} onClick={() => sortBy(id, typeof header.column.columnDef.header === "string" ? header.column.columnDef.header : id)}>
                        <span>{head}</span>
                        {dir !== null && (dir === 1 ? <ArrowUp size={14} strokeWidth={1.75} aria-hidden /> : <ArrowDown size={14} strokeWidth={1.75} aria-hidden />)}
                      </button>
                    ) : (
                      head
                    )}
                    {head && header.column.columnDef.meta?.aside}
                  </th>
                );
              })}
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
