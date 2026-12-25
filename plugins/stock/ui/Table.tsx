// The `taji.table` pane (`engine/crates/taji/src/stock_panes.rs` `TableProps`): a product's rows, or a table the kernel
// stored (`GET /read/desk/<id>/tables/<tid>`), in the columns and formats its props name. A sort is the pane's props,
// posted whole through `layout/set_props`; a row's symbol sets the followed chart's; a cell's provider and times show on
// its focus or hover; the head says when the figures were computed. Sorting served rows is display: the kernel ranks.
// A stored table's column head opens a menu that adds the column to the watchlist; one a Desk custom computed says "yours".
import { Menu } from "@base-ui/react/menu";
import { AtSign, Ellipsis } from "lucide-react";
import { useEffect, useMemo, useRef } from "react";
import { act, fieldPatch, mention, setSymbol, Unserved, useDisplayTz, useNode, useProduct, useTicks, verb, type Patch, type PaneProps, type Product, type RowsBody } from "@taji/plugin";
import { asOfIn } from "@taji/kit/state/time";
import { namedItem, textOf } from "@taji/kit/state/item";
import { storedTableNode, type StoredTable } from "@taji/kit/state/study";
import KitTable, { type Columns, type Sort } from "@taji/kit/table/Table";
import { Button } from "@taji/kit/liquikit/button";
import IconAct from "@taji/kit/ui/IconAct";
import { MenuPop } from "@taji/kit/ui/Pop";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { said as sentence } from "@taji/kit/trade/refusal";
import Caveats from "./Caveats";
import "./table.css";

export type Format = "price" | "percent" | "ratio" | "int" | "date" | "time" | "dollars" | "text";
export type TableProps = {
  source: { product: string; words?: Record<string, string> } | { table: string };
  columns?: { column: string; label?: string; format?: Format }[];
  sort?: { column: string; dir: "asc" | "desc" } | null;
  line?: { product: string; words?: Record<string, string>; column: string } | null;
  title?: string | null;
};

/** A served column: `format` null prints a product's figure as served; `tool` the column a watchlist adds it as, null off a
 *  product; `origin` the Desk custom that computed it. */
type Served = { name: string; label: string; format: Format | null; fraction: boolean; how: string | null; tool: string | null; origin: StoredTable["columns"][number]["origin"] };
type Cell = { value: number | string; text: string; tip: string } | null;
type Row = { key: string; symbol: string | null; cells: Cell[] };
type Grid = { columns: Served[]; rows: Row[]; at: number | null };

/** The kernel's columns on every product row: stamps shown on focus, not columns. */
const STAMPS = new Set(["symbol", "knowable_utc", "recorded", "version", "stated"]);

/** `raw` as the props' object, or null where the pane holds none: the kernel holds props to the schema. */
export const propsOf = (raw: unknown): TableProps | null => (raw !== null && typeof raw === "object" && "source" in raw ? (raw as TableProps) : null);

/** A stored column's format by its unit: a fraction prints as a percent. */
function unitFormat(unit: string | null): Format {
  if (unit === "price" || unit === "usd") return "price";
  if (unit === "fraction" || unit === "percent") return "percent";
  if (unit === "count" || unit === "shares" || unit === "contracts") return "int";
  return "ratio";
}

const number = (digits: number, signed = false) => new Intl.NumberFormat("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits, signDisplay: signed ? "exceptZero" : "auto" });
const PRICE = number(2);
const SMALL_PRICE = number(4);
const PERCENT = number(2, true);
const RATIO = number(2);
const INT = number(0);
const DOLLARS = new Intl.NumberFormat("en-US", { notation: "compact", style: "currency", currency: "USD", minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: "exceptZero" });
const clockIn = (zone: string) => new Intl.DateTimeFormat("en-US", { timeZone: zone, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });

/** `value` printed in `format`; a number of a `fraction` column is a share, ×100 as a percent. */
function shown(value: number | string, format: Format | null, fraction: boolean, asOf: (t: number) => string, clock: (t: number) => string): string {
  if (typeof value === "string" || format === "text" || format === null) return String(value);
  if (format === "price") return (Math.abs(value) < 1 ? SMALL_PRICE : PRICE).format(value);
  if (format === "percent") return `${PERCENT.format(fraction ? value * 100 : value)}%`;
  if (format === "int") return INT.format(value);
  if (format === "date") return asOf(value);
  if (format === "time") return clock(value);
  if (format === "dollars") return DOLLARS.format(value);
  return RATIO.format(value);
}

/** A served value as a figure where it is one: a decimal arrives as its exact text. */
function figureOf(value: unknown): number | string | null {
  if (value === null || value === undefined) return null;
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  const text = String(value);
  return text.trim() !== "" && Number.isFinite(Number(text)) ? Number(text) : text;
}

/** The tip a cell shows on focus: who served it, when it stood and was known, and how it was computed. */
const tipOf = (lines: (string | null)[]) => lines.filter(Boolean).join("\n");

/** `wanted` picked from `served` by name, in order; none wanted, every served column. A name not served draws empty. */
function picked(served: Served[], wanted: TableProps["columns"]): { column: Served; at: number }[] {
  if (!wanted?.length) return served.map((column, at) => ({ column, at }));
  return wanted.map(({ column: name, label, format }) => {
    const at = served.findIndex((one) => one.name === name);
    const base = served[at] ?? { name, label: name, format: null, fraction: false, how: null, tool: null, origin: null };
    return { column: { ...base, label: label ?? base.label, format: format ?? base.format }, at };
  });
}

function storedGrid(table: StoredTable, wanted: TableProps["columns"], asOf: (t: number) => string, clock: (t: number) => string): Grid {
  // A ranked table's score is its last column; the watchlist takes it as the row's place, `rank`.
  const last = table.columns.length - 1;
  const served = table.columns.map(({ name, label, unit, how, origin }, at) => ({
    name,
    label,
    format: unitFormat(unit),
    fraction: unit === "fraction",
    how,
    tool: table.rank && at === last ? "rank" : name,
    origin,
  }));
  const columns = picked(served, wanted);
  const rows = table.rows.map((row) => ({
    key: row.symbol,
    symbol: row.symbol,
    cells: columns.map(({ column, at }): Cell => {
      const cell = row.cells[at];
      if (!cell) return null;
      const tip = tipOf([cell.provider ? `From ${cell.provider}` : "Computed by Taji", `Known at ${asOf(cell.at_utc)}`, column.how, column.origin?.said ?? null]);
      return { value: cell.value, text: shown(cell.value, column.format, column.fraction, asOf, clock), tip };
    }),
  }));
  return { columns: columns.map(({ column }) => column), rows, at: table.computed_utc };
}

function productGrid(body: RowsBody, symbols: string | undefined, wanted: TableProps["columns"], asOf: (t: number) => string, clock: (t: number) => string): Grid {
  const names = Object.keys(body.rows[0] ?? {}).filter((name) => !STAMPS.has(name));
  const served = names.map((name) => ({ name, label: name, format: name.endsWith("_utc") ? ("date" as const) : null, fraction: false, how: body.model ?? null, tool: null, origin: null }));
  const columns = picked(served, wanted);
  const from = body.provider ? `From ${body.provider}` : body.computed_by ? `Computed by ${body.computed_by.plugin} ${body.computed_by.version}` : null;
  let at: number | null = null;
  const seen = new Map<string, number>();
  const rows = body.rows.map((row, i) => {
    const symbol = namedItem(row.symbol, symbols) ?? (typeof row.symbol === "string" ? row.symbol : null);
    const ts = typeof row.ts_utc === "number" ? row.ts_utc : null;
    const known = typeof row.knowable_utc === "number" ? row.knowable_utc : null;
    if (known !== null) at = Math.max(at ?? known, known);
    const stamp = [from, ts === null ? null : `As of ${asOf(ts)}`, known === null ? null : `Known at ${asOf(known)}`];
    const base = `${symbol ?? ""}@${ts ?? i}`;
    const nth = (seen.get(base) ?? 0) + 1;
    seen.set(base, nth);
    return {
      key: nth === 1 ? base : `${base}~${nth}`,
      symbol,
      cells: columns.map(({ column }): Cell => {
        const value = figureOf(row[column.name]);
        if (value === null) return null;
        const text = typeof row[column.name] === "string" && column.format === null ? String(row[column.name]) : shown(value, column.format, false, asOf, clock);
        return { value, text, tip: tipOf([...stamp, column.how]) };
      }),
    };
  });
  return { columns: columns.map(({ column }) => column), rows, at };
}

/** A row as the agent gets it (M3 decision 11): its symbol, then each column's shown text and stamps. */
export const rowText = (columns: Served[], row: Row): string =>
  JSON.stringify({ symbol: row.symbol, cells: columns.map((column, i) => ({ column: column.label, value: row.cells[i]?.text ?? null, stamps: row.cells[i]?.tip.split("\n") ?? null })) });

/** The pane's props with `sort` in place of its own, and the patches that paint them on the layout before the post. */
function sorted(deskId: string, paneId: number, props: TableProps, sort: TableProps["sort"]): { body: unknown; patches: Patch[] } {
  const next = { ...props, sort };
  const key = `desk/${deskId}/layout`;
  const swap = <T,>(match: (one: T) => boolean) => (was: unknown) => (Array.isArray(was) ? was.map((one: T) => (match(one) ? { ...one, props: next } : one)) : was);
  return {
    body: { pane: paneId, props: next },
    patches: [fieldPatch(key, "panes", swap<{ paneId: number }>((one) => one.paneId === paneId)), fieldPatch(key, "answers", swap<{ pane_id: number }>((one) => one.pane_id === paneId))],
  };
}

const isProduct = (source: TableProps["source"]): source is { product: string; words?: Record<string, string> } => "product" in source;

/** Adds `table`'s `column` to the watchlist's; a refusal comes back as the kernel's sentence. */
async function addToWatchlist(deskId: string, table: string, column: string): Promise<string | null> {
  const answer = await verb(`desk/${deskId}/watchlist/set`, { add: [{ tool: { table, column } }] });
  return answer.status === 200 ? null : sentence(answer.body);
}

/** A stored column head's menu: Add to watchlist. */
function HeadMenu({ label, onAdd }: { label: string; onAdd: () => void }) {
  return (
    <Menu.Root>
      <Menu.Trigger render={<Button variant="clear" icon size="small" className="stk-th-menu" />} aria-label={`${label} column menu`} data-tip="Column menu" data-eid="stock.table.column_menu">
        <Ellipsis size={16} strokeWidth={1.75} aria-hidden="true" />
      </Menu.Trigger>
      <MenuPop>
        <Menu.Item className="tb-item" data-eid="stock.table.add_to_watchlist" onClick={onAdd}>
          Add to watchlist
        </Menu.Item>
      </MenuPop>
    </Menu.Root>
  );
}

const lastOf = (values: number[]) => (values.length ? INT.format(values.at(-1)!) : "no data");

/** The line's figures: the column's served values in order, nulls dropped. */
const runOf = (body: RowsBody | undefined, column: string): number[] => (body?.rows ?? []).map((row) => figureOf(row[column])).filter((value): value is number => typeof value === "number");

/** `values` as an area and line over a 100×100 box, the newest value at the right edge; null under two points. */
function Line({ values, label }: { values: number[]; label: string }) {
  if (values.length < 2) return null;
  const [lo, hi] = [Math.min(...values), Math.max(...values)];
  const path = values.map((v, i) => `${i ? "L" : "M"}${((i / (values.length - 1)) * 100).toFixed(2)} ${(92 - (hi === lo ? 0.5 : (v - lo) / (hi - lo)) * 84).toFixed(2)}`).join("");
  return (
    <svg className="stk-line" viewBox="0 0 100 100" preserveAspectRatio="none" role="img" aria-label={label} data-eid="stock.table.line">
      <path className="stk-area" d={`${path}V100H0Z`} />
      <path className="stk-stroke" d={path} />
    </svg>
  );
}

const TAPE_REREAD_MS = 1000;

/** While shown, a live-only tape (a `marks` product no source reads with history) streams, since the kernel records it only
 *  then; each push rereads the table's GET, at most once a second: the kernel's read stays the only source of rows. */
function useTape(product: { product: string; words?: Record<string, string> } | null, reread: () => void): void {
  const listed = useNode(product ? "plugins" : null).data;
  const own = listed?.flatMap((plugin) => plugin.products ?? []).find((one) => one.product === product?.product);
  const live = own?.shape === "marks" && own.spans.length > 0 && !own.spans.includes("history");
  const { rows } = useTicks((product?.product ?? "") as Parameters<typeof useTicks>[0], live ? (product?.words?.symbols ?? null) : null);
  const again = useRef(reread);
  again.current = reread;
  const last = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    if (rows.length === 0) return;
    const go = () => {
      timer.current = undefined;
      last.current = Date.now();
      again.current();
    };
    const wait = last.current + TAPE_REREAD_MS - Date.now();
    if (wait <= 0) go();
    else timer.current ??= setTimeout(go, wait);
  }, [rows]);
  useEffect(() => () => clearTimeout(timer.current), []);
}

export default function StockTable({ deskId, chart, paneId, props: raw }: PaneProps) {
  const props = propsOf(raw);
  const source = props?.source ?? null;
  const product = source && isProduct(source) ? source : null;
  const stored = storedTableNode(deskId, props);
  const read = useProduct<RowsBody>((product?.product ?? "") as Product, product ? new URLSearchParams(product.words ?? {}).toString() : null);
  useTape(product, read.reread);
  const table = useNode<StoredTable>(stored);
  const line = props?.line ?? null;
  const open = useProduct<RowsBody>("taji.sessions" as Product, line ? new URLSearchParams({ symbols: line.words?.symbols ?? "", limit: "1" }).toString() : null);
  const from = open.data?.rows[0]?.ts_utc;
  const run = useProduct<RowsBody>((line?.product ?? "") as Product, line && typeof from === "number" ? new URLSearchParams({ ...line.words, every: "60", from: String(from), running: "1" }).toString() : null);
  const zone = useDisplayTz();
  const current = useNode<{ symbol: string | null }>(chart ? `${chart}/view` : null).data?.symbol ?? null;
  const asOf = useMemo(() => asOfIn(zone), [zone]);
  const clock = useMemo(() => {
    const format = clockIn(zone);
    return (t: number) => format.format(t * 1000);
  }, [zone]);
  const [said, say] = useSaid();
  const wanted = props?.columns;
  const grid = useMemo(
    () => (product ? (read.data ? productGrid(read.data, product.words?.symbols, wanted, asOf, clock) : null) : table.data ? storedGrid(table.data, wanted, asOf, clock) : null),
    [product, read.data, table.data, wanted, asOf, clock],
  );

  const { error, pending } = product ? read : table;
  const never = !product && table.data?.computed_utc === 0;
  if (!props || !grid || never) {
    return (
      <section className="stk" data-eid="stock.table">
        {props && error ? (
          <Unserved label="This table" product={product?.product ?? null} error={error} eid="stock.table.unserved" />
        ) : props && (pending || never) ? (
          <p className="pending-line" role="status" data-eid="stock.table.pending">
            {never ? "Not computed yet" : "Reading the table…"}
          </p>
        ) : (
          <p className="stk-empty" data-eid="stock.table.empty">
            No table yet: ask your agent for one
          </p>
        )}
      </section>
    );
  }

  const lead = grid.rows.some((row) => row.symbol !== null);
  const ids = grid.columns.map((column, i) => (grid.columns.findIndex((one) => one.name === column.name) === i && !(lead && column.name === "symbol") ? column.name : `${column.name}#${i}`));
  const columns: Columns<Row> = [
    ...(lead ? [{ id: "symbol", header: "Symbol", accessorFn: (row: Row) => row.symbol, cell: ({ row }: { row: { original: Row } }) => textOf(row.original.symbol ?? "") }] : []),
    ...grid.columns.map((column, i) => ({
      id: ids[i]!,
      header: column.label,
      accessorFn: (row: Row) => row.cells[i]?.value ?? null,
      cell: ({ row }: { row: { original: Row } }) => {
        const cell = row.original.cells[i];
        // A null cell draws empty: never a zero or a dash a figure could be mistaken for.
        return cell ? (
          <span className="stk-cell" tabIndex={0} data-tip={cell.tip}>
            {cell.text}
          </span>
        ) : null;
      },
      meta: {
        n: column.format !== "text" && column.format !== "date" && column.format !== "time",
        lead: deskId && source && !isProduct(source) && column.tool !== null && (
          <HeadMenu label={column.label} onAdd={() => void addToWatchlist(deskId, source.table, column.tool!).then(say)} />
        ),
        aside: column.origin && (
          <>
            {" "}
            <span className="stk-yours">{column.origin.origin}</span>
          </>
        ),
      },
    })),
    {
      id: "ask",
      header: () => <span className="said-unseen">Ask the agent</span>,
      cell: ({ row }: { row: { original: Row } }) => {
        const one = row.original;
        const name = one.symbol ? textOf(one.symbol) : one.key;
        return (
          <IconAct
            label={`Ask the agent about ${name}`}
            tip="Ask the agent about this row"
            eid="stock.table.ask"
            icon={AtSign}
            onClick={(event) => {
              event.stopPropagation();
              mention(`desk/${deskId}/layout/panes/${paneId}/rows/${one.key}`, `${name} · table row`, rowText(grid.columns, one));
            }}
          />
        );
      },
      meta: { width: "2.5rem" },
    },
  ] as Columns<Row>;
  const sort: Sort | null = props.sort ? { id: props.sort.column, dir: props.sort.dir === "asc" ? 1 : -1 } : null;
  const onSort = (to: Sort | null) => {
    if (!deskId) return;
    const post = sorted(deskId, paneId, props, to ? { column: to.id.split("#")[0]!, dir: to.dir === 1 ? "asc" : "desc" } : null);
    void act(`desk/${deskId}/layout/set_props`, post.body, post.patches);
  };
  const pick = (row: Row) => {
    if (!chart || !row.symbol || row.symbol === current) return;
    const post = setSymbol(chart, row.symbol);
    void act(post.path, post.body, post.patches ?? []);
  };
  const selected = grid.rows.find((row) => row.symbol !== null && row.symbol === current)?.key ?? null;
  const count = `${grid.rows.length} ${grid.rows.length === 1 ? "row" : "rows"}`;

  return (
    <section className="stk" data-eid="stock.table">
      <p className="stk-head" data-eid="stock.table.head">
        {count}
        {grid.at !== null && ` · ${product ? "Updated" : "Computed"} ${asOf(grid.at)}`}
      </p>
      <Said as="p" className="stk-said" said={said} />
      {line && <Line values={runOf(run.data, line.column)} label={`${line.column}, ${lastOf(runOf(run.data, line.column))}`} />}
      <KitTable<Row>
        dense
        label="Table rows"
        columns={columns}
        rows={grid.rows}
        rowKey={(row) => row.key}
        rowProps={(row) => ({ "data-row": (lead ? row.symbol : row.cells[0]?.text) ?? "" })}
        empty="No rows"
        selected={selected}
        onRow={pick}
        picks={(row) => row.symbol !== null && row.symbol.includes(":")}
        sort={sort}
        onSort={onSort}
      />
      {table.data && (table.data.gaps.length > 0 || table.data.assumed.length > 0) && (
        <div className="stk-caveats">
          <Caveats gaps={table.data.gaps} assumed={table.data.assumed} eid="stock.table" />
        </div>
      )}
    </section>
  );
}
