// The desk's watchlist: the kernel's `desk/<id>/watchlist` under a
// head of the list's switcher, + and ⋯. Rows are symbols and `###` sections; a
// column head sorts the view alone, ascending then descending, and the ↺ at the
// head's end returns the kept order. A flagged row's tab unflags it; a row hovered shows a grey one that flags it. A row click (or ↓/Space, ↑/⇧Space with the list focused, wrapping at the ends)
// picks it and charts it on the focused pane; ⇧↓/⇧↑ and ⌘A widen the selection,
// Esc clears it, and Delete, ⌥↵ (flag) and the row menu's acts take the whole
// selection. ⇧W opens the Watchlists dialog, whose star puts a list in the
// favourites strip under the title. Upload list… reads the `.txt` into a new list
// (`listfile.ts`), Download list writes one; the head's table button opens the
// Advanced view. A hotlist picked in the dialog shows read-only in the list's
// place, in its provider's rank, under a locked title whose menu's Make a copy…
// turns its rows into a Desk list and whose recent lists return to one; it never
// writes the Desk itself. A pick is the desk's (`picked.ts`), which the Details pane reads; in the right bar the list
// sits over the picked symbol's details, or Symbol notes, split by a draggable rule. On the phone (`useCompact`) a row is
// two lines, the symbol and its last over its name and change %, with no column heads; its ⋯ opens the row menu in the
// sheet, ending in the row's Remove, and a section's × stands as a 44px button. Columns added off a product or a stored
// table follow the figures in the order served, under the kernel's labels, a null cell empty; the column menu removes
// each, and an added cell's tip names its column, the table it reads and its stamps.
import { Menu } from "@base-ui/react/menu";
import { useQuery } from "@tanstack/react-query";
import { AlarmClockPlus, ArrowDown, ArrowUp, Brush, ChartColumn, ChevronLeft, ChevronRight, CirclePlus, Copy, Download, Ellipsis, FolderOpen, ListPlus, Lock, Pencil, Plus, RotateCcw, Rows2, SquarePen, Table2, Upload, X } from "lucide-react";
import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { flushSync } from "react-dom";
import { DASH, percent } from "@taji/kit/book/rows";
import { setSymbol, setView, type DockProps, type LinkNode, act as actOn, detailsOf, getProduct, getRows, keep, onSettings, QUOTED, providerName, Refused, setting, SourceMark, TAJI, useDayQuote, useDisplayTz, useNode, useQuotes, useRowsEach, type DayQuote } from "@taji/plugin";
import { queryClient, SymbolSearch, send } from "@taji/plugin/window";
import {
  fmtPrice,
  occOption,
  precision,
  specOf,
  type WireSpec,
} from "@taji/kit/chart/instrument";
import { readWords } from "@taji/kit/chart/alerts";
import { useCompact } from "@taji/kit/shell/compact";
import { enter } from "@taji/kit/shell/keys";
import { keysOf, keyText, useKeymap } from "@taji/kit/shell/keymap";
import type { ShortcutId } from "@taji/kit/shell/shortcuts";
import { useHeld } from "@taji/kit/table/held";
import { decimalNumber } from "@taji/kit/state/arrow";
import { priceOf } from "@taji/kit/state/quote";
import { asOfIn } from "@taji/kit/state/time";
import { classOf, symbolsWord, textOf } from "@taji/kit/state/item";
import { refusalLine } from "@taji/kit/trade/refusal";
import DelayedChip, { OffChip } from "@taji/kit/ui/DelayedChip";
import { feedLines } from "@taji/kit/chart/feed";
import { useProviders } from "@taji/kit/link/forms";
import Act from "@taji/kit/ui/Act";
import Logo from "@taji/kit/ui/Logo";
import Tick from "@taji/kit/ui/Tick";
import { arrived, pick as pickOne, usePicked } from "./picked";
import { openNotes } from "./SymbolNotes";
import Advanced from "./advanced/Advanced";
import { FLAGS, FlagTab, type Flag } from "@taji/kit/desk/flags";
import { download, fileName, formatList, listName, parseList, uploadLine, type Listing } from "@taji/kit/desk/listfile";
import { hotRows, queryOf, unservedLine } from "./hotlists";
import Watchlists, { type Hot } from "./Watchlists";
import "./desk.css";
import Float from "@taji/kit/ui/Float";
import PhoneSheet from "@taji/kit/ui/Sheet";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { sortLine } from "@taji/kit/ui/sortLine";
import { Updown } from "@taji/kit/ui/Select";
import { Unserved } from "@taji/plugin";
import { compact } from "@taji/kit/desk/figures";
import type { WatchColumn, WatchRow } from "@taji/kit/desk/rows";

/** The kernel's listings whose symbol is exactly `ticker`, every class: what an uploaded row is. */
const listedAs = (ticker: string) =>
  getProduct<{ rows?: Listing[] }>("search", `search=${encodeURIComponent(ticker)}&exact=1`).then((answer) => answer.rows ?? []);

/** A figure's column, drawn off `COLUMNS`. */
export type Column = "last" | "change" | "change_pct" | "volume" | "ext";
type Added = Exclude<WatchColumn, Column>;
const isFigure = (column: WatchColumn): column is Column => typeof column === "string";

export type SectionRow = { symbol: string; section: string };
export type Row = WatchRow | SectionRow;
/** The figures the kernel sends as exact decimal strings. */
type Figure = "last" | "prev_close" | "change" | "change_pct" | "volume" | "session_close" | "ext_change" | "ext_change_pct";
type WireRow =
  | (Omit<WatchRow, "instrument" | Figure> & { instrument: WireSpec | null } & Record<Figure, string | null>)
  | SectionRow;
export type WatchNode = {
  name: string;
  /** Every list, the active first; `symbols` its symbol rows. */
  lists: { name: string; symbols: number }[];
  /** The Desk's flag per symbol, across every list. */
  flags: Record<string, Flag>;
  /** The figures in their standard order, then the added columns in the order added. */
  columns: WatchColumn[];
  logo: boolean;
  show: "symbol" | "name";
  rows: Row[];
  /** Set by a pick this window holds no rows of: the kernel's answer brings them. */
  loading?: true;
};
/** `col` is `symbol` or a drawn column's `id`. */
export type Sort = { col: string; dir: 1 | -1 } | null;

export const isSection = (row: Row): row is SectionRow => "section" in row;

/** The row under the kernel's day (`stream quotes`): the stream's last and its figures where it states a last, else
 *  the node's own, and why the stream is not live where it is not. Chg is the regular session's, beside its close in
 *  Last (`priceOf`), Ext the extended move, as the kernel states each. A day stating no change (its previous daily bar not served yet) leaves the
 *  node's change. */
export function withDay(row: WatchRow, day: DayQuote | undefined): WatchRow {
  const off = {
    ...(day?.refused !== undefined ? { refused: day.refused, ...(day.refused_code ? { refused_code: day.refused_code } : {}) } : {}),
    ...(day?.lapsed !== undefined ? { lapsed: day.lapsed } : {}),
  };
  if (!day || day.last === null) return { ...row, ...off };
  const changed = day.change !== null;
  return {
    ...row,
    ...off,
    last: decimalNumber(day.last),
    prev_close: changed ? decimalNumber(day.prev_close) : row.prev_close,
    change: changed ? decimalNumber(day.change) : row.change,
    change_pct: changed ? decimalNumber(day.change_pct) : row.change_pct,
    session_close: changed ? decimalNumber(day.session_close) : row.session_close,
    ext_change: decimalNumber(day.session_change),
    ext_change_pct: decimalNumber(day.session_change_pct),
    session: day.session,
    ...(day.delayed ? { delayed: true as const, delay: day.delay } : {}),
  };
}

/** Why the row is not live, in the user's words: its refusal (each provider by name; where nothing linked serves it,
 *  where to link one), else its lapse. */
export const offWords = (row: WatchRow): string =>
  row.refused ? feedLines(row.refused, row.refused_code, textOf(row.symbol), "live prices").join(" ") : (row.lapsed ?? "");

/** The quoted rows' streams, one per item: `equity:ES` and `future:ES` are two instruments. */
export function quoteAsks(rows: Row[]): string[] {
  return [...new Set(rows.flatMap((row) => (!isSection(row) && QUOTED.has(row.class) ? [row.symbol] : [])))];
}

/** The list read: the node, `null` while it loads or where it was refused, and the refusal beside it. */
export type WatchRead = { list: WatchNode | null; error: Error | null };

/** The node with each row's instrument read; `list` `null` while it loads or where `error` refused it. */
function useWatchNode(deskId: string | null): WatchRead {
  const { data: node, error } = useNode<Omit<WatchNode, "rows"> & { rows: WireRow[] }>(
    deskId ? `desk/${deskId}/watchlist` : null,
  );
  const decoded = useMemo(
    () =>
      node
        ? {
            ...node,
            rows: node.rows.map((row) =>
              "section" in row
                ? row
                : {
                    ...row,
                    instrument: specOf(row.instrument),
                    last: decimalNumber(row.last),
                    prev_close: decimalNumber(row.prev_close),
                    change: decimalNumber(row.change),
                    change_pct: decimalNumber(row.change_pct),
                    volume: decimalNumber(row.volume),
                    session_close: decimalNumber(row.session_close),
                    ext_change: decimalNumber(row.ext_change),
                    ext_change_pct: decimalNumber(row.ext_change_pct),
                  },
            ),
          }
        : null,
    [node],
  );
  return { list: decoded, error };
}

/** `list` under the kernel's day, a new node on every tick of its symbols; `quoted` false reads no day and is `list`. */
function useDays(list: WatchNode | null, quoted: boolean): WatchNode | null {
  const asks = quoteAsks(list?.rows ?? []);
  const days = useQuotes(quoted ? asks : []);
  return useMemo(() => {
    if (!list || !quoted) return list;
    // `days` is a new array whenever a day or the symbols move, so `asks` is read with it.
    const dayOf = new Map(asks.map((ask, i) => [ask, days[i]]));
    return { ...list, rows: list.rows.map((row) => (isSection(row) ? row : withDay(row, dayOf.get(row.symbol)))) };
  }, [list, days, quoted]);
}

/** The node with each row's instrument read and the kernel's day over it; `list` `null` while it loads or is refused. */
export function useWatchlist(deskId: string | null): WatchRead {
  const { list, error } = useWatchNode(deskId);
  return { list: useDays(list, true), error };
}

const MINUS = "−";
/** A rise carries no sign, its colour says it. */
const sign = (n: number) => (n < 0 ? MINUS : "");
export const hue = (n: number | null) =>
  n === null || n === 0 ? undefined : n < 0 ? "down" : "up";

/** Every figure of a row prints at one precision: its tick's where the kernel states one, else cents
 *  for a price of a dollar and over (BTC's `50,000.10`, not the quote's `50,000.0955`) and its own decimals under. */
export function digits(row: WatchRow): number {
  const prices = [row.last, row.prev_close].filter(
    (n): n is number => n !== null,
  );
  if (row.instrument.tick === null && prices.every((n) => n >= 1)) return 2;
  return precision(
    prices.map((n) => ({ o: n, h: n, l: n, c: n })),
    row.instrument,
  );
}

export const signed = (row: WatchRow, n: number | null) =>
  n === null
    ? DASH
    : sign(n) + fmtPrice(Math.abs(n), row.instrument, digits(row));

/** The row ↓ (`step` 1) or ↑ (-1) lands on from `at` of `count`, wrapping at the ends as it does; from none (-1), the first or the last. */
export const stepTo = (at: number, step: 1 | -1, count: number) =>
  at === -1 ? (step === 1 ? 0 : count - 1) : (at + step + count) % count;

/** An option reads by its short name, an index without its `$` (`SPX`); every other symbol as it is spelled. */
function label(row: WatchRow): string {
  const text = textOf(row.symbol);
  const option = row.class === "option" ? occOption(text) : null;
  return option ? option.short : row.class === "index" ? text.replace(/^\$/, "") : text;
}

/** A column as drawn: its key (`columnId`), the head's word, the cell with its tip, and its flex basis; a `held`
 *  one never shrinks. */
type Drawn = {
  id: string;
  head: string;
  cell: (row: WatchRow) => { text: string; hue?: string; tip?: string };
  basis: number;
  held?: true;
  /** An added column's: its cell carries its stamps. */
  added?: true;
};

/** The figures in their order, each with the menu's word. The kept set is the list's: `fitting` draws those that leave
 *  Symbol `SYMBOL_MIN` at the pane's width, the rest leave in `LEAVES` order. Head and row share one flex rule: each
 *  grows alike from its basis and, too narrow, the rest shrink by their bases less padding. The bases are the 75, 70,
 *  60 trimmed to what `50,000.10`, `556.25` and `0.70%` need, the rest to Symbol's 90 (desk.css). */
const COLUMNS: (Drawn & { id: Column; item: string })[] = [
  {
    id: "last",
    head: "Last",
    item: "Last",
    cell: (row) => {
      const price = priceOf(row);
      return { text: price === null ? DASH : fmtPrice(price, row.instrument, digits(row)) };
    },
    basis: 73,
  },
  {
    id: "change",
    head: "Chg",
    item: "Change",
    cell: (row) => ({ text: signed(row, row.change), hue: hue(row.change) }),
    basis: 56,
  },
  {
    id: "change_pct",
    head: "Chg%",
    item: "Change %",
    cell: (row) => ({
      text: percent(row.change_pct),
      hue: hue(row.change_pct),
    }),
    basis: 52,
    held: true,
  },
  {
    id: "volume",
    head: "Vol",
    item: "Volume",
    cell: (row) => ({ text: compact(row.volume) ?? DASH }),
    basis: 60,
    held: true,
  },
  {
    id: "ext",
    head: "Ext",
    item: "Extended hours",
    cell: (row) => ({
      text: percent(row.ext_change_pct),
      hue: hue(row.ext_change_pct),
    }),
    basis: 50,
  },
];

const figure = (id: Column) => COLUMNS.find((col) => col.id === id)!;

/** The room Symbol keeps for `tickers`: the logo (18), its gap (6), the cell's padding (8) and the longest, 8.7px a
 *  character, of three to a pair's seven (`BTC/USD`). */
export const symbolRoom = (tickers: string[]): number => 32 + Math.ceil(8.7 * Math.min(7, Math.max(3, ...tickers.map((one) => one.length))));
const SYMBOL_MIN = symbolRoom([]);
/** The order figures leave a narrow pane in; Last never does. */
const LEAVES: Column[] = ["ext", "change", "volume", "change_pct"];
/** An added column's basis: what `1,234.56` needs. */
const ADDED_BASIS = 64;
const ADDED = new Intl.NumberFormat("en-US", { maximumFractionDigits: 2 });

/** A served column's key: a figure's word, an added column's what it reads, its label aside. */
export const columnId = (column: WatchColumn): string =>
  isFigure(column)
    ? column
    : "product" in column
      ? `${column.product.name}.${column.product.column}${JSON.stringify(column.product.words ?? {})}`
      : `${column.tool.table}.${column.tool.column}`;

const basisOf = (column: WatchColumn) => (isFigure(column) ? figure(column).basis : ADDED_BASIS);

/** `on` less the columns a pane `width` wide cannot hold beside Symbol's `room` (the row's 16px lead
 *  included): the added columns leave first, the last added first, then the figures in `LEAVES` order; an unmeasured
 *  width (0) keeps all. */
export function fitting(on: WatchColumn[], width: number, room = SYMBOL_MIN): WatchColumn[] {
  if (width <= 0) return on;
  const need = (set: WatchColumn[]) => 16 + room + set.reduce((sum, one) => sum + basisOf(one), 0);
  let shown = on;
  for (const gone of [...on.filter((one) => !isFigure(one)).reverse(), ...LEAVES]) {
    if (need(shown) <= width) break;
    shown = shown.filter((one) => one !== gone);
  }
  return shown;
}

/** `column`, the `at`th added, drawn off the row's `added` cell: its refusal where its read was refused, else empty for
 *  none; its tip its label, the table a tool column reads, and the cell's provider and knowable time or the refusal's
 *  words. */
function addedDrawn(column: Added, at: number, asOf: (t: number) => string): Drawn {
  const label = readWords(column);
  const table = "tool" in column ? `Table ${column.tool.table}` : null;
  return {
    id: columnId(column),
    head: label,
    basis: ADDED_BASIS,
    added: true,
    cell: (row) => {
      const cell = row.added[at] ?? null;
      const refused = cell ? null : (row.added_refused?.[at] ?? null);
      const stamps = cell ? [cell.provider && cell.provider !== TAJI ? `From ${providerName(cell.provider)}` : "Worked out by Taji", `Known at ${asOf(cell.at_utc)}`] : [refused];
      const tip = [label, table, ...stamps].filter(Boolean).join("\n");
      return refused ? { text: "Unavailable", hue: "refused", tip } : { text: cell ? ADDED.format(cell.value) : "", tip };
    },
  };
}

/** The columns of `served` that `fit` keeps: the figures in their order, then the added ones in the order served. */
function drawnOf(served: WatchColumn[], fit: WatchColumn[], asOf: (t: number) => string): Drawn[] {
  const kept = new Set(fit.map(columnId));
  const added = served.filter((one): one is Added => !isFigure(one));
  return [
    ...COLUMNS.filter((col) => kept.has(col.id)),
    ...added.flatMap((column, at) => (kept.has(columnId(column)) ? [addedDrawn(column, at, asOf)] : [])),
  ];
}

const flex = (col: Drawn): CSSProperties => ({ flex: `1 ${col.held ? 0 : 1} ${col.basis}px` });

/** The columns of `on` that fit the width of the element `measured` is the ref of, measured as it mounts and on every
 *  resize. The width is a ref and the set is state kept while it holds the same columns: the list renders again only when
 *  the pane crosses a threshold, not on each pixel of a split drag, and a row, which holds its columns as a prop, only
 *  when the set changes. The set is read from the true width whenever `on` changes. */
function useShown(on: WatchColumn[], room = SYMBOL_MIN): [WatchColumn[], (el: HTMLElement | null) => (() => void) | undefined] {
  const width = useRef(0);
  const latest = useRef({ on, room });
  latest.current = { on, room };
  const [shown, setShown] = useState(on);
  const show = useCallback((set: WatchColumn[]) => setShown((was) => (was.length === set.length && was.every((one, i) => columnId(one) === columnId(set[i]!)) ? was : set)), []);
  const measured = useCallback(
    (el: HTMLElement | null) => {
      if (!el) return;
      const measure = (next: number) => {
        width.current = next;
        show(fitting(latest.current.on, next, latest.current.room));
      };
      measure(el.getBoundingClientRect().width);
      const watch = new ResizeObserver(([entry]) => measure(entry!.contentRect.width));
      watch.observe(el);
      return () => watch.disconnect();
    },
    [show],
  );
  useLayoutEffect(() => show(fitting(on, width.current, room)), [show, on, room]);
  return [shown, measured];
}

/** The raw value `col` sorts `row` on: an added column's is its cell's in the row's `added`, at its place among `columns`'. */
function key(row: WatchRow, col: string, columns: WatchColumn[]): string | number | null {
  if (col === "symbol") return textOf(row.symbol);
  if (col === "ext") return row.ext_change_pct;
  if (col === "last") return priceOf(row);
  if (COLUMNS.some((one) => one.id === col)) return row[col as Exclude<Column, "ext" | "last">];
  const at = columns.filter((one) => !isFigure(one)).findIndex((one) => columnId(one) === col);
  return row.added[at]?.value ?? null;
}

/** `rows` as shown: each section's symbols sorted by `sort` under it (nulls last), the kept order where `sort` is null;
 *  `columns` the served ones an added column's sort finds its cells by. */
export function arranged(rows: Row[], sort: Sort, columns: WatchColumn[] = []): Row[] {
  if (!sort) return rows;
  const blocks: Row[][] = [[]];
  for (const row of rows)
    isSection(row) ? blocks.push([row]) : blocks.at(-1)!.push(row);
  const order = (a: WatchRow, b: WatchRow) => {
    const [p, q] = [key(a, sort.col, columns), key(b, sort.col, columns)];
    if (p === null || q === null) return p === q ? 0 : p === null ? 1 : -1;
    return (p < q ? -1 : p > q ? 1 : 0) * sort.dir;
  };
  return blocks.flatMap((block) => {
    const [head, ...rest] =
      block[0] && isSection(block[0])
        ? [block[0], ...block.slice(1)]
        : [null, ...block];
    const sorted = (rest as WatchRow[]).sort(order);
    return head ? [head, ...sorted] : sorted;
  });
}

/** A head's next sort: ascending, then descending and back; only ↺ returns the kept order. */
export const nextSort = (sort: Sort, col: string): Sort =>
  sort?.col === col && sort.dir === 1 ? { col, dir: -1 } : { col, dir: 1 };

/** Flags `symbol` in the list `node` (null unflags), shown before the kernel answers and taken back if it refuses. */
export function flagRow(node: string, symbol: string, flag: Flag | null) {
  return actOn(`${node}/flag`, { symbol, flag }, [
    {
      key: node,
      field: ["flags", symbol],
      apply: (prior) => {
        const flags = (prior as { flags?: Record<string, Flag> } | undefined)?.flags;
        if (!flags) return prior;
        const next = { ...flags };
        if (flag) next[symbol] = flag;
        else delete next[symbol];
        return { ...(prior as object), flags: next };
      },
    },
  ]);
}

const same = (a: unknown, b: unknown) =>
  a === b || (Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((one, i) => one === b[i])) || JSON.stringify(a) === JSON.stringify(b);

/** Writes `field` of the list `node`'s read as `next(was)`; the node itself where unread or already so. */
const listPatch = <K extends keyof WatchNode>(node: string, field: K, next: (node: WatchNode) => WatchNode[K]) => ({
  key: node,
  field: [field],
  apply: (prior: unknown) => {
    const was = prior as WatchNode | undefined;
    if (!was || !Array.isArray(was.rows)) return prior;
    const now = next(was);
    return same(now, was[field]) ? prior : { ...was, [field]: now };
  },
});

/** Removes `symbol`'s row from the list `node` before the kernel answers; a refusal puts the rows back. */
export const removeRow = (node: string, symbol: string) =>
  actOn(`${node}/remove`, { symbol }, [listPatch(node, "rows", (was) => was.rows.filter((row) => row.symbol !== symbol))]);

/** The row a symbol just added shows until the kernel's: its name and class, and no figure but what its own stream brings. */
const pendingRow = (symbol: string, added: number) => ({
  symbol,
  class: classOf(symbol),
  instrument: null,
  last: null,
  prev_close: null,
  change: null,
  change_pct: null,
  volume: null,
  session_close: null,
  ext_change: null,
  ext_change_pct: null,
  source: null,
  refused: null,
  added: Array<null>(added).fill(null),
});

/** Lists `symbol` (or a `###` section) at `at`, else the end, of the list `list`, else the active one, shown there before the kernel answers. */
export const addRow = (node: string, symbol: string, { at, list }: { at?: number; list?: string } = {}) =>
  actOn(`${node}/add`, { symbol, at, list }, [
    listPatch(node, "rows", (was) => {
      if ((list !== undefined && list !== was.name) || was.rows.some((row) => row.symbol === symbol)) return was.rows;
      const row = symbol.startsWith("###") ? { symbol, section: symbol.slice(3) } : pendingRow(symbol, was.columns.filter((one) => !isFigure(one)).length);
      return was.rows.toSpliced(at ?? was.rows.length, 0, row as unknown as Row);
    }),
  ]);

/** Each list's rows as this window last left it, with the columns their added cells stand under. */
const left = new Map<string, Pick<WatchNode, "columns" | "rows">>();

/** Makes the list `name` active before the kernel answers: its rows as last left here, else none and `loading`, never the old list's. */
export function pickList(node: string, name: string) {
  const shown = queryClient.getQueryData<WatchNode>(["read", node]);
  if (shown?.rows && !shown.loading) left.set(`${node}/${shown.name}`, { columns: shown.columns, rows: shown.rows });
  const kept = left.get(`${node}/${name}`);
  const rows = kept && same(kept.columns, shown?.columns) ? kept.rows : null;
  return actOn(`${node}/pick`, { name }, [
    // `name` last: the others tell the list left by it.
    listPatch(node, "rows", (was) => (was.name === name ? was.rows : (rows ?? []))),
    listPatch(node, "loading", (was) => (was.name === name ? was.loading : rows ? undefined : true)),
    listPatch(node, "lists", (was) => {
      const [from, to] = [was.name, name].map((one) => was.lists.filter((list) => list.name === one));
      return was.name === name ? was.lists : [...to!, ...was.lists.filter((list) => list.name !== was.name && list.name !== name), ...from!];
    }),
    listPatch(node, "name", () => name),
  ]);
}

/** Shows `columns` before the kernel answers, each row's added cells moved with their columns, so none stands under another's head. */
export const setColumns = (node: string, columns: WatchColumn[]) =>
  actOn(`${node}/set`, { columns }, [
    listPatch(node, "rows", (was) => {
      const ids = (on: WatchColumn[]) => on.filter((one) => !isFigure(one)).map(columnId);
      const [from, to] = [ids(was.columns), ids(columns)];
      if (same(from, to)) return was.rows;
      const moved = <T,>(cells: (T | null)[]) => to.map((id) => cells[from.indexOf(id)] ?? null);
      return was.rows.map((row) => (isSection(row) ? row : { ...row, added: moved(row.added), ...(row.added_refused && { added_refused: moved(row.added_refused) }) }));
    }),
    listPatch(node, "columns", () => columns),
  ]);

/** Shows the logos, or each row by its name, before the kernel answers. */
export const setDisplay = (node: string, patch: Partial<Pick<WatchNode, "logo" | "show">>) =>
  actOn(`${node}/set`, patch, (Object.keys(patch) as ("logo" | "show")[]).map((field) => listPatch(node, field, () => patch[field]!)));

/** Clears every flag of the Desk before the kernel answers. */
export const unflagAll = (node: string) => actOn(`${node}/unflag_all`, {}, [listPatch(node, "flags", () => ({}))]);

/** Empties the list `node` before the kernel answers. */
export const clearRows = (node: string) => actOn(`${node}/clear`, {}, [listPatch(node, "rows", () => [])]);

/** Renames the list `target` (else the active one) before the kernel answers. */
export const renameList = (node: string, name: string, target?: string) => {
  const mine = (was: WatchNode) => target === undefined || target === was.name;
  return actOn(`${node}/rename`, { name, list: target }, [
    // `lists` first: it finds the active list by the `name` the next patch changes.
    listPatch(node, "lists", (was) => was.lists.map((one) => (one.name === (target ?? was.name) ? { ...one, name } : one))),
    listPatch(node, "name", (was) => (mine(was) ? name : was.name)),
  ]);
};

/** The Flag/Unflag (⌥↵): unflags a selection all flagged, else flags it `last`, the colour last picked. */
export const toggled = (flags: (Flag | null)[], last: Flag): Flag | null =>
  flags.length > 0 && flags.every(Boolean) ? null : last;

/** The swatch last picked in this window (the Desk keeps none), red until one is: the colour Flag/Unflag sets. */
let lastFlag: Flag = "red";

type Naming = {
  /** `hotcopy` is the hotlist menu's Make a copy…, of the hotlist's rows. */
  kind: "rename" | "create" | "section" | "copy" | "hotcopy";
  at?: number;
  /** The list a rename or copy names; the active one where absent. */
  list?: string;
};
const NAMING: Record<Naming["kind"], string> = {
  rename: "List name",
  create: "New list name",
  section: "Section name",
  copy: "Copy's name",
  hotcopy: "Copy's name",
};
const NO_ALERTS = "Alerts on a whole list aren't built yet";
const NO_FINANCIALS = "Financials aren't opened from the watchlist yet";
const READ_ONLY = "A hotlist is its provider's ranking: make a copy to edit it";
const NOTHING_TO_COPY = "This hotlist holds no rows to copy";
/** A hotlist is asked again this often; the kernel answers off its cache inside the scan's window. */
const HOT_MS = 60_000;
/** The menu lists five. */
const RECENTS = 5;
const RECENT = "taji.watchlists.recent";

/** The list names each desk showed, the latest first. */
function used(deskId: string): string[] {
  return setting<Record<string, string[]>>(RECENT, {})[deskId] ?? [];
}

function use(deskId: string, name: string): void {
  const all = setting<Record<string, string[]>>(RECENT, {});
  if (all[deskId]?.[0] === name) return;
  keep(RECENT, { ...all, [deskId]: [name, ...(all[deskId] ?? []).filter((one) => one !== name)] });
}

const FAVORITES = "taji.watchlist.favorites";
const NO_FAVORITES: Record<string, string[]> = {};
/** The stars once the list `name` is removed: its star goes with it. */
export const unstarred = (starred: string[], name: string): string[] => starred.filter((one) => one !== name);

/** The stars once `from` is renamed `to`: its star moves to the new name, held once. A star already on `to` is stale (a
 *  list removed elsewhere, by the agent), and never passes to the renamed list. */
export function restarred(starred: string[], from: string, to: string): string[] {
  return starred.includes(from) ? [...new Set(starred.map((one) => (one === from ? to : one)))] : unstarred(starred, to);
}

/** Each desk's lists starred in the Watchlists dialog, in the order starred: the widget's favourites strip. */
const favoritesNow = () => setting(FAVORITES, NO_FAVORITES);
const useFavorites = () => useSyncExternalStore(onSettings, favoritesNow, favoritesNow);

/** A row's 15px gutter: its flag's ribbon, in a hotlist too; unflagged, the grey one its click flags wherever the
 *  active list holds the symbol (a hotlist's symbol listed nowhere the kernel's flag refuses). */
export const gutterOf = (flag: Flag | null, hot: boolean, held: boolean): "flag" | "ghost" | null =>
  flag ? "flag" : !hot || held ? "ghost" : null;

/** The active list (`names[0]`), then the latest shown, then the kernel's order. */
export function recentLists(names: string[], order: string[]): string[] {
  const rank = (name: string) =>
    name === names[0]
      ? -1
      : order.includes(name)
        ? order.indexOf(name)
        : order.length + names.indexOf(name);
  return names.toSorted((a, b) => rank(a) - rank(b)).slice(0, RECENTS);
}

export default function Watchlist({
  deskId,
  chart,
}: DockProps) {
  const node = deskId ? `desk/${deskId}/watchlist` : null;
  const [sort, setSort] = useState<Sort>(null);
  const [advanced, setAdvanced] = useState(false);
  const { list: plain, error } = useWatchNode(deskId);
  // Each row reads its own day (`SymbolRow`); only a sort on a figure and the Advanced view read every row's per tick.
  const list = useDays(plain, advanced || (sort !== null && COLUMNS.some((col) => col.id === sort.col)));
  const view = useNode<{ symbol: string | null; compare?: string[] }>(
    chart ? `${chart}/view` : null,
  ).data;
  const shown = view?.symbol ?? null;
  const [adding, setAdding] = useState(false);
  const [naming, setNaming] = useState<Naming | null>(null);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    symbol: string;
  } | null>(null);
  const compact = useCompact() === "compact";
  /** The row whose ⋯ sheet is up, kept while it closes so its items stay put; `drill` the submenu's word shown in it. */
  const [sheet, setSheet] = useState<{ symbol: string; open: boolean; drill: string | null } | null>(null);
  // A widened selection (⇧↓/⇧↑, ⌘A; Esc empties it); `null` is the picked row alone.
  const [chosen, setChosen] = useState<string[] | null>(null);
  const [edge, setEdge] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const [said, setSaid] = useSaid();
  const [sortSaid, setSortSaid] = useSaid();
  const [hot, setHot] = useState<Hot | null>(null);
  const hotQuery = hot ? queryOf(hot.list, hot.pill) : null;
  const hotRead = useQuery({
    queryKey: ["screener", hotQuery],
    queryFn: ({ signal }) => getRows("screener", hotQuery!, signal),
    enabled: hotQuery !== null,
    refetchInterval: HOT_MS,
  });
  // A failed poll keeps the last answer's rows (`hotStale` says so).
  const hotList = useMemo(() => (hot ? hotRows(hotRead.data, hot.list) : null), [hot, hotRead.data]);
  const file = useRef<HTMLInputElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const room = symbolRoom((hotList ?? list?.rows ?? []).flatMap((row) => (isSection(row) ? [] : [label(row)])));
  const [fit, measured] = useShown(list?.columns ?? NO_COLUMNS, room);
  const zone = useDisplayTz();
  // A hotlist shows the list's columns, as it does; a figure its scan leaves out is a dash, an added column empty.
  const cols = useMemo(() => drawnOf(list?.columns ?? NO_COLUMNS, fit, asOfIn(zone)), [list?.columns, fit, zone]);
  const holdGrid = useCallback(
    (el: HTMLDivElement | null) => {
      grid.current = el;
      const stop = measured(el);
      return () => {
        grid.current = null;
        stop?.();
      };
    },
    [measured],
  );
  const gridId = useId();
  const allFavorites = useFavorites();
  const link = useNode<LinkNode>("link").data;
  useEffect(() => {
    if (deskId && list) use(deskId, list.name);
  }, [deskId, list?.name]);
  const asked = list && (compact || list.show === "name") ? list.rows.filter((row): row is WatchRow => !isSection(row)) : [];
  const details = useRowsEach(asked.map((row) => ({ product: "details", query: symbolsWord(row.symbol) })));
  const names = new Map(asked.map((row, i) => [row.symbol, detailsOf(details[i]?.data)?.name ?? null]));

  const order = useMemo(
    () => (hot ? arranged(hotList ?? [], sort, list?.columns) : list ? arranged(list.rows, sort, list.columns) : []),
    [hot, hotList, list, sort],
  );
  // The order is taken when a head is clicked and held until the next click (`useHeld`). The key names the list too, so
  // another list (the picker's, or the agent's `pick`) starts fresh.
  const { rows, stale, click } = useHeld(
    order,
    sort ? `${hot?.list ?? list?.name}/${sort.col}/${sort.dir}` : null,
    (row) => row.symbol,
    isSection,
  );
  const symbols = rows.filter((row): row is WatchRow => !isSection(row));
  const listed = (symbol: string | null) =>
    symbol !== null && symbols.some((row) => row.symbol === symbol);
  const pickedNow = usePicked(deskId, chart);
  // A row is selected once picked, never for being charted.
  const selected = listed(pickedNow) ? pickedNow : null;
  const selection = (chosen ?? (selected ? [selected] : [])).filter(listed);
  // The grid keeps the keyboard and names its picked row as the one assistive tech reads, in view while the grid has the focus.
  const activeAt = rows.findIndex((row) => !isSection(row) && row.symbol === selected);
  const active = activeAt < 0 ? undefined : `${gridId}-${activeAt}`;
  useEffect(() => {
    if (active && document.activeElement === grid.current) document.getElementById(active)?.scrollIntoView({ block: "nearest" });
  }, [active]);
  /** The rows' acts as this render has them: a `SymbolRow` holds `rowActs`, one object, and so never a stale closure. */
  const acts = useRef<RowActs>(null!);
  const rowActs = useMemo<RowActs>(
    () => ({
      pick: (symbol) => acts.current.pick(symbol),
      menu: (event, symbol) => acts.current.menu(event, symbol),
      flag: (symbol) => acts.current.flag(symbol),
      remove: (symbol) => acts.current.remove(symbol),
      more: (symbol) => acts.current.more(symbol),
    }),
    [],
  );

  if (deskId === null || node === null) {
    return (
      <div className="center" data-eid="watchlist">
        No desk
      </div>
    );
  }
  if (!list) return <Held error={error} />;

  const pick = (symbol: string) => {
    setChosen(null);
    setEdge(null);
    pickOne(deskId, chart, symbol, shown);
    if (!chart || symbol === shown) return;
    void send(setSymbol(chart, symbol), { worded: true }).then((answer) => (answer.status === 200 ? arrived(deskId, chart, symbol) : setSaid(refusal(answer))));
  };
  /** An answer's refusal line, null on a 200. */
  const refusal = (answer: { status: number; body: unknown }) => (answer.status === 200 ? null : refusalLine(answer.status, answer.body));
  /** Posts `watchlist/<name>`, an act that shows once the kernel answers; a refusal comes back as its line. */
  const post = async (name: "create" | "copy" | "delete", body: object) => refusal(await send({ path: `${node}/${name}`, body }, { worded: true }));
  const picking = (name: string) => pickList(node, name).then(refusal);
  const say = (refused: Promise<string | null>) => void refused.then(setSaid);
  const starred = allFavorites[deskId] ?? [];
  const favorites = starred.filter((name) => list.lists.some((one) => one.name === name));
  /** Read when it lands: a rename or a remove changes the stars after its answer. */
  const keepFavorites = (change: (names: string[]) => string[]) => {
    const all = favoritesNow();
    const was = all[deskId] ?? [];
    const now = change(was);
    if (now.join("\n") !== was.join("\n")) keep(FAVORITES, { ...all, [deskId]: now });
  };
  const favor = (name: string) => keepFavorites((names) => (names.includes(name) ? unstarred(names, name) : [...names, name]));
  const remove = (symbol: string) => say(removeRow(node, symbol).then(refusal));
  /** The grid's Remove: the focused row goes, so the pick passes to the row that takes its place (else the one before, in
   *  the order shown) and the grid keeps the focus, as `flag` does. */
  const drop = (targets: string[]) => {
    const at = symbols.findIndex((row) => row.symbol === selected);
    if (at >= 0 && targets.includes(selected!)) {
      const kept = symbols.filter((row) => !targets.includes(row.symbol));
      const next = kept.find((row) => symbols.indexOf(row) > at) ?? kept.at(-1);
      if (next) pick(next.symbol);
    }
    targets.forEach(remove);
    grid.current?.focus();
  };
  const flagOf = (symbol: string): Flag | null => list.flags[symbol] ?? null;
  /** The active Desk list's symbols, a hotlist shown over it or not. */
  const inList = new Set(list.rows.flatMap((row) => (isSection(row) ? [] : [row.symbol])));
  const flagAll = (targets: string[], flag: Flag | null) =>
    say(Promise.all(targets.map((symbol) => flagRow(node, symbol, flag).then(refusal))).then((all) => all.find(Boolean) ?? null));
  const toggleFlag = (targets: string[]) =>
    flagAll(targets, toggled(targets.map(flagOf), lastFlag));
  /** Adds `targets` to the list `name`, the active one staying; each refusal (a symbol already there) is said. */
  const addTo = async (name: string, targets: string[]) => {
    const refused: string[] = [];
    for (const symbol of targets) {
      const why = refusal(await addRow(node, symbol, { list: name }));
      if (why) refused.push(`${textOf(symbol)}: ${why}`);
    }
    setSaid(refused.join("; ") || null);
  };
  const set = (patch: Parameters<typeof setDisplay>[1]) => say(setDisplay(node, patch).then(refusal));
  const show = (columns: WatchColumn[]) => say(setColumns(node, columns).then(refusal));
  const toggle = (col: Column) => show(list.columns.includes(col) ? list.columns.filter((one) => one !== col) : [...list.columns, col]);
  const addedColumns = list.columns.filter((one): one is Added => !isFigure(one));
  /** Posts the served columns less `column`; a sort on it ends. */
  const unadd = (column: Added) => {
    if (sort?.col === columnId(column)) setSort(null);
    show(list.columns.filter((one) => one !== column));
  };
  const compare = (targets: string[]) => {
    if (!chart) return;
    void send(
      setView(chart, {
        compare: [
          ...(view?.compare ?? []).filter((one) => !targets.includes(one)),
          ...targets,
        ].slice(-3),
      }),
    );
  };
  /** A created list is made active: the hotlist shown gives way to it. */
  const leaveHot = () => {
    setHot(null);
    setSort(null);
  };
  const named = (text: string) => {
    const name = text.trim();
    if (name && naming)
      say(
        naming.kind === "section"
          ? addRow(node, `###${name}`, { at: naming.at ?? 0 }).then(refusal)
          : naming.kind === "hotcopy"
            ? copyHot(name)
            : naming.kind === "create"
              ? post("create", { name }).then((refused) => (refused || leaveHot(), refused))
              : naming.kind === "rename"
                ? renamed(naming.list, name)
                : post(naming.kind, { name, list: naming.list }),
      );
    setNaming(null);
  };
  /** A rename (of `target`, else the active list) carries the list's star to its new name (`restarred`). */
  const renamed = (target: string | undefined, name: string) =>
    renameList(node, name, target).then(refusal).then((refused) => {
      const from = target ?? list.name;
      if (!refused) keepFavorites((names) => restarred(names, from, name));
      return refused;
    });
  /** Make a copy… of a hotlist: a Desk list of its rows in their rank (`create` makes it active, then an `add` each). */
  const copyHot = async (name: string) => {
    const rows = hotList ?? [];
    const refused = await post("create", { name });
    if (refused) return refused;
    leaveHot();
    const skipped: string[] = [];
    for (const row of rows) {
      const why = refusal(await addRow(node, row.symbol, { list: name }));
      if (why) skipped.push(`${textOf(row.symbol)}: ${why}`);
    }
    return skipped.join("; ") || null;
  };
  /** The Upload list…: the file's rows as a new list named after it, made active (`create`, then an `add` each). */
  const upload = async (picked: File) => {
    const read = await parseList(await picked.text(), picked.size, listedAs);
    if ("refused" in read) return setSaid(`${read.refused.title}: ${read.refused.text}`);
    if (read.items.length === 0) return setSaid(uploadLine(read.skipped));
    const name = listName(picked.name);
    const skipped = [...read.skipped];
    let landed = 0;
    try {
      const refused = await post("create", { name });
      if (refused) return setSaid(`${name}: ${refused}`);
      leaveHot();
      for (const symbol of read.items) {
        const why = refusal(await addRow(node, symbol, { list: name }));
        if (why) skipped.push(`${textOf(symbol)}: ${why}`);
        else landed += 1;
      }
      setSaid(uploadLine(skipped));
    } catch (error) {
      setSaid(uploadLine(skipped, { landed, of: read.items.length, why: (error as Error).message }));
    }
  };
  const save = () => download(fileName(list.name), formatList(list.rows));
  const recents = recentLists(
    list.lists.map((one) => one.name),
    used(deskId),
  );

  // The pitch: a 31px row every 30px, a 37px section every 36px, each overlapping the next by its rule.
  const pitch = compact ? undefined : {
    gridTemplateRows: rows
      .map((row) => (isSection(row) ? "36px" : "30px"))
      .join(" "),
  };
  acts.current = {
    pick,
    menu: (event, symbol) => {
      event.preventDefault();
      if (!hot) setMenu({ x: event.clientX, y: event.clientY, symbol });
    },
    flag: (symbol) => {
      flagAll([symbol], flagOf(symbol) ? null : lastFlag);
      grid.current?.focus();
    },
    remove: (symbol) => drop([symbol]),
    more: (symbol) => setSheet({ symbol, open: true, drill: null }),
  };
  // A figure's sort reads the days here; a row is still handed its plain row and reads its own.
  const plainOf = list === plain ? null : new Map(plain!.rows.map((row) => [row.symbol, row]));
  const nameOf = (row: WatchRow) => names.get(row.symbol) ?? null;

  // The Watchlist keys (its shortcuts dialog): ↓/Space and ↑/⇧Space step, ⇧↓/⇧↑ widen, ⌘A all, Esc none,
  // ⌥↵ flag, ⇧W the Watchlists dialog.
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    const { key, shiftKey: shift, altKey: alt } = event;
    const command = event.metaKey || event.ctrlKey;
    // Esc and ⇧W need no row; the rest step through them.
    if (key === "Escape") {
      setChosen([]);
      setEdge(null);
      return event.preventDefault();
    }
    if (shift && !command && !alt && key.toLowerCase() === "w") {
      setOpening(true);
      return event.preventDefault();
    }
    if (symbols.length === 0) return;
    const index = (symbol: string | null) =>
      symbols.findIndex((row) => row.symbol === symbol);
    const at = index(selected ?? shown);
    const near = (from: number, step: 1 | -1) =>
      from === -1
        ? step === 1
          ? 0
          : symbols.length - 1
        : Math.min(Math.max(from + step, 0), symbols.length - 1);
    const arrow = key === "ArrowDown" || key === "ArrowUp";
    const down = key === "ArrowDown" || (key === " " && !shift);
    const up = key === "ArrowUp" || (key === " " && shift);
    if (shift && arrow) {
      const anchor = at === -1 ? 0 : at;
      const end = near(
        edge === null ? anchor : index(edge),
        key === "ArrowDown" ? 1 : -1,
      );
      setEdge(symbols[end]!.symbol);
      setChosen(
        symbols
          .slice(Math.min(anchor, end), Math.max(anchor, end) + 1)
          .map((row) => row.symbol),
      );
    } else if (down || up) pick(symbols[stepTo(at, down ? 1 : -1, symbols.length)]!.symbol);
    else if (hot) return;
    else if (key === "Enter" && alt) toggleFlag(selection);
    else if (command && key.toLowerCase() === "a")
      setChosen(symbols.map((row) => row.symbol));
    else if (key === "Delete" || key === "Backspace") drop(selection);
    else return;
    event.preventDefault();
  };

  /** The row menu on `symbol` in groups, one list for the window's right-click menu and the phone's ⋯ sheet; its acts
   *  take the selection where `symbol` is in it. */
  const rowEntries = (symbol: string): RowEntry[][] => {
    const targets = selection.includes(symbol) ? selection : [symbol];
    const flag = flagOf(symbol);
    const others = list.lists.slice(1).map((one) => one.name);
    return [
      [
        { word: `Flag/Unflag ${textOf(symbol)}`, keys: "listFlag", run: () => toggleFlag(targets) },
        {
          swatches: FLAGS.map(({ id }) => ({
            flag: id,
            on: id === flag,
            run: () => {
              lastFlag = id;
              flagAll(targets, id);
            },
          })),
        },
        { word: "Unflag all symbols", run: () => say(unflagAll(node).then(refusal)) },
      ],
      [
        {
          word: `Add ${textOf(symbol)} to watchlist`,
          icon: <ListPlus size={18} strokeWidth={1.5} />,
          sub: others.map((name) => ({ word: name, run: () => void addTo(name, targets) })),
          why: others.length === 0 ? "There is no other list" : undefined,
        },
        { word: `Add ${textOf(symbol)} to compare`, icon: <CirclePlus size={18} strokeWidth={1.5} />, off: !chart, run: () => compare(targets) },
        { word: `Add note for ${textOf(symbol)}`, icon: <SquarePen size={18} strokeWidth={1.5} />, run: () => openNotes(symbol) },
      ],
      [{ word: "Financials…", icon: <ChartColumn size={18} strokeWidth={1.5} />, off: true, why: NO_FINANCIALS, run: () => {} }],
      [
        {
          word: "Add section",
          icon: <Rows2 size={18} strokeWidth={1.5} />,
          run: () => setNaming({ kind: "section", at: list.rows.findIndex((row) => row.symbol === symbol) }),
        },
        { word: "Add symbol", icon: <Plus size={18} strokeWidth={1.5} />, run: () => setAdding(true) },
      ],
    ];
  };

  const rowMenu = (symbol: string) =>
    rowEntries(symbol).map((group, i) => (
      <Fragment key={i}>
        {i > 0 && <Sep />}
        {group.map((one) =>
          "swatches" in one ? (
            <div key="swatches" className="wl-sws" role="group">
              {one.swatches.map((sw) => (
                <Menu.Item
                  key={sw.flag}
                  className="wl-sw"
                  aria-label={`Set ${sw.flag} flag`}
                  data-on={sw.on}
                  style={{ color: `var(--flag-${sw.flag})` }}
                  onClick={sw.run}
                >
                  <i />
                </Menu.Item>
              ))}
            </div>
          ) : "sub" in one ? (
            <Menu.SubmenuRoot key={one.word}>
              <Menu.SubmenuTrigger className="ctx wl-mi" disabled={one.sub.length === 0} data-tip={one.why}>
                <span className="ic">{one.icon}</span>
                <span className="lb wl-ml">{one.word}</span>
                <ChevronRight className="wl-sub" size={18} strokeWidth={1.5} />
              </Menu.SubmenuTrigger>
              <Menu.Portal>
                <Menu.Positioner className="presets-layer" side="left" align="start">
                  <Menu.Popup className="ctxmenu wl-menu" render={(props) => <Float {...props} />} data-eid="watchlist.row.lists">
                    <div className="ctxbox">
                      {one.sub.map((item) => (
                        <Item key={item.word} onClick={item.run}>
                          {item.word}
                        </Item>
                      ))}
                    </div>
                  </Menu.Popup>
                </Menu.Positioner>
              </Menu.Portal>
            </Menu.SubmenuRoot>
          ) : (
            <Item key={one.word} icon={one.icon} keys={one.keys} disabled={one.off} title={one.why} onClick={one.run}>
              {one.word}
            </Item>
          ),
        )}
      </Fragment>
    ));

  /** The ⋯ sheet's body: the row menu's groups, a 48px row each act, a submenu a row that drills into its items, then
   *  Remove, the row's ×, which the phone does not draw. */
  const sheetBody = (open: { symbol: string; drill: string | null }) => {
    const groups = rowEntries(open.symbol);
    const drilled = groups.flat().find((one): one is RowSub => "sub" in one && one.word === open.drill);
    // The modal sheet leaves the page inert: it closes first, so a field the act opens takes the focus.
    const close = (run: () => void) => () => {
      flushSync(() => setSheet({ ...open, open: false }));
      run();
    };
    const button = (one: RowAct) => (
      <button key={one.word} type="button" className={one.danger ? "wl-sheet-item wl-danger" : "wl-sheet-item"} disabled={one.off} data-tip={one.why} onClick={close(one.run)}>
        <span className="ic">{one.icon}</span>
        {one.word}
      </button>
    );
    if (drilled)
      return (
        <div className="wl-sheet-group" role="group" aria-label={drilled.word}>
          <button type="button" className="wl-sheet-item" onClick={() => setSheet({ ...open, open: true, drill: null })}>
            <span className="ic">
              <ChevronLeft size={18} strokeWidth={1.5} />
            </span>
            Back
          </button>
          {drilled.sub.map(button)}
        </div>
      );
    const remove: RowEntry[][] = hot ? [] : [[{ word: `Remove ${textOf(open.symbol)}`, run: () => drop([open.symbol]), danger: true }]];
    return [...groups, ...remove].map((group, i) => (
      <div key={i} className="wl-sheet-group" role="group">
        {group.map((one) =>
          "swatches" in one ? (
            <div key="swatches" className="wl-sheet-sws">
              {one.swatches.map((sw) => (
                <button
                  key={sw.flag}
                  type="button"
                  className="wl-sw"
                  aria-label={`Set ${sw.flag} flag`}
                  data-on={sw.on}
                  style={{ color: `var(--flag-${sw.flag})` }}
                  onClick={close(sw.run)}
                >
                  <i />
                </button>
              ))}
            </div>
          ) : "sub" in one ? (
            <button
              key={one.word}
              type="button"
              className="wl-sheet-item"
              disabled={one.sub.length === 0}
              data-tip={one.why}
              onClick={() => setSheet({ ...open, open: true, drill: one.word })}
            >
              <span className="ic">{one.icon}</span>
              {one.word}
              <ChevronRight className="wl-sub" size={18} strokeWidth={1.5} />
            </button>
          ) : (
            button(one)
          ),
        )}
      </div>
    ));
  };

  const hotWhy = !hot || !hotRead.error
    ? null
    : hotRead.error instanceof Refused
      ? (hotRead.error.body as { error?: unknown } | null)?.error === "not_served"
        ? unservedLine(link)
        : refusalLine(hotRead.error.status, hotRead.error.body)
      : hotRead.error.message;
  const hotSaid = !hot || hotList ? null : (hotWhy ?? (hotRead.data === undefined ? null : "The provider listed no symbols"));
  const hotStale = hotList && hotWhy ? `Not refreshed since ${asOfIn(zone)(hotRead.dataUpdatedAt / 1000)}. ${hotWhy}` : null;
  const title = hot ? `${hot.pill}, ${hot.list}` : list.name;
  const head = (
    <div className="wl-head" data-eid="watchlist.head">
      {naming ? (
        <input
          className="wl-name-field"
          data-eid="watchlist.name"
          aria-label={NAMING[naming.kind]}
          placeholder={NAMING[naming.kind]}
          defaultValue={
            naming.kind === "rename"
              ? (naming.list ?? list.name)
              : naming.kind === "copy" || naming.kind === "hotcopy"
                ? `${naming.list ?? list.name} copy`
                : ""
          }
          autoFocus
          maxLength={128}
          onKeyDown={(event) => {
            if (enter(event)) named(event.currentTarget.value);
            if (event.key === "Escape") setNaming(null);
          }}
          onBlur={() => setNaming(null)}
        />
      ) : (
        <Menu.Root>
          <Menu.Trigger
            className="select"
            data-eid="watchlist.lists"
            aria-label={`Watchlists, ${title}`}
          >
            <span className="wl-title select-v">{title}</span>
            {hot && <Lock className="wl-lock" size={14} strokeWidth={1.75} aria-label="Read-only" />}
            <Updown />
          </Menu.Trigger>
          <Menu.Portal>
            <Menu.Positioner
              className="presets-layer"
              side="bottom"
              align="start"
              sideOffset={2}
            >
              <Menu.Popup
                className="ctxmenu wl-menu wl-lists" render={(props) => <Float {...props} />}
                data-eid="watchlist.lists.menu"
              >
                <div className="ctxbox">
                  {!hot && (
                    <>
                      <Item
                        icon={<AlarmClockPlus size={18} strokeWidth={1.5} />}
                        disabled
                        title={NO_ALERTS}
                        onClick={() => {}}
                      >
                        Add alert on the list…
                      </Item>
                    </>
                  )}
                  <Item
                    icon={<Copy size={18} strokeWidth={1.5} />}
                    disabled={!!hot && !hotList?.length}
                    title={hot && !hotList?.length ? NOTHING_TO_COPY : undefined}
                    onClick={() => setNaming({ kind: hot ? "hotcopy" : "copy", list: title })}
                  >
                    Make a copy…
                  </Item>
                  <Item
                    icon={<Pencil size={18} strokeWidth={1.5} />}
                    disabled={!!hot}
                    title={hot ? READ_ONLY : undefined}
                    onClick={() => setNaming({ kind: "rename" })}
                  >
                    Rename
                  </Item>
                  <Item
                    icon={<Rows2 size={18} strokeWidth={1.5} />}
                    disabled={!!hot}
                    title={hot ? READ_ONLY : undefined}
                    onClick={() => setNaming({ kind: "section", at: 0 })}
                  >
                    Add section
                  </Item>
                  <Item
                    icon={<Brush size={18} strokeWidth={1.5} />}
                    disabled={!!hot}
                    title={hot ? READ_ONLY : undefined}
                    onClick={() => say(clearRows(node).then(refusal))}
                  >
                    Clear list
                  </Item>
                  <Sep />
                  <Item
                    icon={<ListPlus size={18} strokeWidth={1.5} />}
                    onClick={() => setNaming({ kind: "create" })}
                  >
                    Create new list…
                  </Item>
                  <Item
                    icon={<Upload size={18} strokeWidth={1.5} />}
                    onClick={() => file.current?.click()}
                  >
                    Upload list…
                  </Item>
                  {!hot && (
                    <Item
                      icon={<Download size={18} strokeWidth={1.5} />}
                      onClick={save}
                    >
                      Download list
                    </Item>
                  )}
                  <Sep />
                  <Title>Recently used</Title>
                  {hot && (
                    <Menu.Item className="ctx wl-mi wl-recent" data-on>
                      <span className="lb wl-ml">{title}</span>
                    </Menu.Item>
                  )}
                  {recents.map((name) => (
                    <Menu.Item
                      key={name}
                      className="ctx wl-mi wl-recent"
                      data-on={!hot && name === list.name}
                      onClick={() => {
                        if (hot) {
                          setHot(null);
                          setSort(null);
                        }
                        if (name !== list.name) say(picking(name));
                      }}
                    >
                      <span className="lb wl-ml">{name}</span>
                    </Menu.Item>
                  ))}
                  <Sep />
                  <Item
                    icon={<FolderOpen size={18} strokeWidth={1.5} />}
                    keys="watchlists"
                    onClick={() => setOpening(true)}
                  >
                    Open list…
                  </Item>
                </div>
              </Menu.Popup>
            </Menu.Positioner>
          </Menu.Portal>
        </Menu.Root>
      )}
      {!hot && (
        <>
          <button
            type="button"
            className="wl-btn"
            data-eid="watchlist.add"
            aria-label="Add symbol"
            data-tip="Add symbol"
            onClick={() => setAdding(true)}
          >
            <Plus size={22} strokeWidth={1.5} />
          </button>
          <button
            type="button"
            className="wl-btn"
            data-eid="watchlist.advanced"
            aria-label="Advanced view"
            data-tip="Advanced view"
            onClick={() => setAdvanced(true)}
          >
            <Table2 size={22} strokeWidth={1.5} />
          </button>
        </>
      )}
      <Menu.Root>
        <Menu.Trigger
          className="wl-btn"
          data-eid="watchlist.more"
          aria-label="Watchlist settings"
          data-tip="Watchlist settings"
        >
          <Ellipsis size={22} strokeWidth={1.5} />
        </Menu.Trigger>
        <Menu.Portal>
          <Menu.Positioner
            className="presets-layer"
            side="bottom"
            align="end"
            sideOffset={2}
          >
            <Menu.Popup
              className="ctxmenu wl-menu" render={(props) => <Float {...props} />}
              data-eid="watchlist.more.menu"
            >
              <div className="ctxbox">
                <Title>Customize columns</Title>
                {COLUMNS.map((col) => (
                  <Menu.CheckboxItem
                    key={col.id}
                    className="ctx wl-mi"
                    checked={list.columns.includes(col.id)}
                    disabled={!!hot}
                    data-tip={hot ? READ_ONLY : undefined}
                    onCheckedChange={() => toggle(col.id)}
                  >
                    <span className="ic">
                      <i
                        className="wl-box"
                        data-on={list.columns.includes(col.id)}
                      />
                    </span>
                    <span className="wl-ml">{col.item}</span>
                  </Menu.CheckboxItem>
                ))}
                {addedColumns.map((column) => (
                  <Item key={columnId(column)} eid="watchlist.column.remove" icon={<X size={18} strokeWidth={1.5} />} disabled={!!hot} title={hot ? READ_ONLY : undefined} onClick={() => unadd(column)}>
                    {`Remove ${readWords(column)}`}
                  </Item>
                ))}
                <Sep />
                <Title>Symbol display</Title>
                <Menu.CheckboxItem
                  className="ctx wl-mi"
                  checked={list.logo}
                  onCheckedChange={() => set({ logo: !list.logo })}
                >
                  <span className="ic">
                    <i className="wl-box" data-on={list.logo} />
                  </span>
                  <span className="wl-ml">Logo</span>
                </Menu.CheckboxItem>
                <Menu.RadioGroup
                  value={list.show}
                  onValueChange={(show: WatchNode["show"]) => set({ show })}
                >
                  {(["symbol", "name"] as const).map((show) => (
                    <Menu.RadioItem
                      key={show}
                      className="ctx wl-mi"
                      value={show}
                      closeOnClick={false}
                    >
                      <span className="ic">
                        <i className="wl-radio" data-on={list.show === show} />
                      </span>
                      <span className="wl-ml">
                        {show === "symbol" ? "Symbol" : "Name"}
                      </span>
                    </Menu.RadioItem>
                  ))}
                </Menu.RadioGroup>
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
    </div>
  );

  const header = (
    <Heads
      columns={cols}
      flagged={!hot}
      sort={sort}
      stale={stale}
      onSort={(id, head) => {
        // A held head re-sorts in the same direction, so the sort it says is the next either way.
        const next = sort?.col === id && stale ? sort : nextSort(sort, id);
        setSortSaid(sortLine(head, next!.dir === 1 ? "ascending" : "descending"));
        click(sort?.col === id, () => setSort(next));
      }}
    >
      {sort && (
        <span className="wl-unsort-cell" role="gridcell">
          <button
            type="button"
            className="wl-unsort"
            data-eid="watchlist.unsort"
            aria-label="Return to custom watchlist order"
            data-tip="Return to custom watchlist order"
            onClick={() => setSort(null)}
          >
            <RotateCcw size={14} strokeWidth={1.75} />
          </button>
        </span>
      )}
    </Heads>
  );

  // The favourites strip under the title: a 22px disc per starred list holding its initial, the current one lit.
  const strip = favorites.length > 0 && (
    <div className="wl-favs" role="toolbar" aria-label="Favorite lists" data-eid="watchlist.favorites">
      {favorites.map((name) => (
        <button
          key={name}
          type="button"
          className="wl-fav"
          aria-label={name}
          aria-current={!hot && name === list.name ? "true" : undefined}
          data-tip={name}
          onClick={() => {
            if (hot) leaveHot();
            if (name !== list.name) say(picking(name));
          }}
        >
          <i>{[...name][0]!.toUpperCase()}</i>
        </button>
      ))}
    </div>
  );

  return (
    <div data-eid="watchlist" className="wl" data-compact={compact || undefined}>
      {head}
      {strip}
      <SymbolSearch
        chart={chart ?? ""}
        item={null}
        open={adding ? { key: "", n: 1 } : null}
        onClose={() => setAdding(false)}
        onPick={(item) => addRow(node, item)}
        add={symbols.map((row) => row.symbol)}
        onRemove={remove}
        onGo={pick}
      />
      <Said as="p" className="wl-said" data-eid="watchlist.hot.stale">
        {hotStale}
      </Said>
      <div
        className="wl-grid"
        role="grid"
        aria-multiselectable
        aria-label={title}
        aria-activedescendant={active}
        ref={holdGrid}
        style={{ "--wl-symbol": `${room}px` } as CSSProperties}
        tabIndex={0}
        onKeyDown={onKey}
      >
        {!compact && header}
        <div className="wl-list" data-eid="watchlist.list" style={pitch}>
          {hotSaid && (
            <div className="wl-empty" role="row" data-eid="watchlist.hot.said">
              <div role="gridcell" aria-live="polite">
                {hotSaid}
              </div>
            </div>
          )}
          {!hot && list.loading && (
            <div role="row">
              <div role="gridcell">
                <p className="pending-line" role="status" data-eid="watchlist.loading">
                  Loading {list.name}
                </p>
              </div>
            </div>
          )}
          {!hot && rows.length === 0 && !list.loading && (
            <div className="wl-empty" role="row" data-eid="watchlist.empty">
              <div role="gridcell">
                <p>Add a symbol to follow it.</p>
                <Act eid="watchlist.empty.add" onClick={() => setAdding(true)}>
                  Add symbol
                </Act>
              </div>
            </div>
          )}
          {rows.map((row, at) =>
            isSection(row) ? (
              <div
                key={row.symbol}
                className="wl-sec"
                data-eid="watchlist.section"
                role="row"
              >
                <span className="wl-sec-label" role="gridcell">{row.section}</span>
                <span role="gridcell">
                  <button
                    type="button"
                    tabIndex={-1}
                    className="wl-x"
                    aria-label={`Remove section ${row.section}`}
                    data-tip="Remove section"
                    onClick={() => drop([row.symbol])}
                  >
                    <X size={16} strokeWidth={1.75} />
                  </button>
                </span>
              </div>
            ) : (
              <SymbolRow
                key={row.symbol}
                id={`${gridId}-${at}`}
                row={hot ? row : ((plainOf?.get(row.symbol) as WatchRow | undefined) ?? row)}
                live={!hot}
                selected={selection.includes(row.symbol)}
                hot={!!hot}
                flag={flagOf(row.symbol)}
                listed={inList.has(row.symbol)}
                logo={list.logo}
                name={!compact && list.show === "name" ? (nameOf(row) ?? label(row)) : label(row)}
                title={compact ? nameOf(row) : null}
                compact={compact}
                columns={cols}
                acts={rowActs}
              />
            ),
          )}
        </div>
      </div>
      <Foot product={hot ? "screener" : "quotes"} by={hot ? [hotList && hotRead.data?.provider] : list.rows.map((row) => (isSection(row) ? null : row.source))} />
      <Menu.Root
        open={menu !== null}
        onOpenChange={(open) => !open && setMenu(null)}
      >
        {/* Without a trigger the menu has no tree node: Add to watchlist ›'s submenu opening reads as a sibling's and closes it. */}
        <Menu.Trigger hidden />
        <Menu.Portal>
          <Menu.Positioner
            className="presets-layer"
            anchor={menu ? at(menu) : null}
            side="bottom"
            align="start"
            // The menu slides along the window's edge, flush, rather than flipping to the pointer's left.
            collisionAvoidance={{ align: "shift" }}
            collisionPadding={0}
          >
            <Menu.Popup
              className="ctxmenu wl-rowmenu" render={(props) => <Float {...props} />}
              data-eid="watchlist.row.menu"
            >
              {menu && <div className="ctxbox">{rowMenu(menu.symbol)}</div>}
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      {compact && sheet && (
        <PhoneSheet open={sheet.open} height="hug" onHeight={() => {}} onClose={() => setSheet({ ...sheet, open: false })} title={textOf(sheet.symbol)}>
          <div className="wl-sheet" data-eid="watchlist.rowsheet">
            {sheetBody(sheet)}
          </div>
        </PhoneSheet>
      )}
      <Said as="p" className="refusal wl-said" said={said} />
      <Said className="said-unseen" said={sortSaid} />
      <input
        ref={file}
        type="file"
        accept=".txt,text/plain"
        hidden
        data-eid="watchlist.upload"
        onChange={(event) => {
          const picked = event.currentTarget.files?.[0];
          event.currentTarget.value = "";
          if (picked) void upload(picked);
        }}
      />
      {advanced && (
        <Advanced
          list={list}
          chart={chart}
          onPick={(name) => say(picking(name))}
          onDownload={save}
          onClose={() => setAdvanced(false)}
        />
      )}
      {opening && (
        <Watchlists
          list={list}
          hot={hot}
          favorites={favorites}
          onFavorite={favor}
          onPick={async (name) => {
            setHot(null);
            return name === list.name ? null : picking(name);
          }}
          onHot={(next) => {
            setHot(next);
            setSort(null);
          }}
          onRename={(name) => {
            setOpening(false);
            setNaming({ kind: "rename", list: name });
          }}
          onCopy={(name) => {
            setOpening(false);
            setNaming({ kind: "copy", list: name });
          }}
          onRemove={(name) =>
            post("delete", { name }).then((refused) => {
              if (!refused) keepFavorites((names) => unstarred(names, name));
              return refused;
            })
          }
          onClose={() => setOpening(false)}
        />
      )}
    </div>
  );
}

/** Under the list, each provider `by` names; its names whole in a tip where the pane cuts them. */
function Foot({ product, by }: { product: string; by: (string | null | undefined)[] }) {
  useProviders();
  const names = [...new Set(by.flatMap((one) => (one ? [providerName(one)] : [])))];
  if (names.length === 0) return null;
  return (
    <div className="wl-foot" data-eid="watchlist.foot" data-tip={names.join(", ")} data-tip-cut>
      <SourceMark eid="watchlist.source" product={product} by={by} />
    </div>
  );
}

/** The column heads: the flag's grey marker where the list flags, then Symbol's head and each column's, a click sorting;
 *  a head's words cut to its width carry them whole in a tip. */
function Heads({
  columns,
  flagged,
  sort,
  stale = false,
  onSort,
  disabled = false,
  children,
}: {
  columns: Drawn[];
  flagged: boolean;
  sort: Sort;
  /** The sorted head's rows are held out of their true order. */
  stale?: boolean;
  onSort?: (id: string, head: string) => void;
  disabled?: boolean;
  children?: React.ReactNode;
}) {
  return (
    <div className="wl-cols" role="row" data-eid="watchlist.cols">
      {flagged && <FlagTab flag={null} className="wl-flag" />}
      {[null, ...columns].map((col) => {
        const [id, head] = col ? [col.id, col.head] : ["symbol", "Symbol"];
        return (
          <div
            key={id}
            className="wl-col"
            data-col={id}
            style={col ? flex(col) : undefined}
            role="columnheader"
            aria-sort={sort?.col === id ? (sort.dir === 1 ? "ascending" : "descending") : undefined}
          >
            <button
              type="button"
              className="wl-colname"
              disabled={disabled}
              data-held={stale && sort?.col === id ? "" : undefined}
              data-tip={stale && sort?.col === id ? "Held as sorted: click to re-sort" : undefined}
              onClick={() => onSort?.(id, head)}
            >
              {sort?.col === id &&
                (sort.dir === 1 ? (
                  <ArrowUp size={14} strokeWidth={1.75} />
                ) : (
                  <ArrowDown size={14} strokeWidth={1.75} />
                ))}
              <span className="wl-colword" data-tip={head} data-tip-cut>
                {head}
              </span>
            </button>
          </div>
        );
      })}
      {children}
    </div>
  );
}

/** A new list's columns (the kernel's), the heads the frame draws before the list says its own. */
const FRESH: Column[] = ["last", "change", "change_pct", "ext"];
const NO_COLUMNS: WatchColumn[] = [];

/** The list's frame before its read answers: the head with no name and its acts held, the column heads over a loading line;
 *  a refusal says the kernel's words under them. */
function Held({ error }: { error: Error | null }) {
  const [fit, measured] = useShown(FRESH);
  const why = error ? "The watchlist could not be read" : "The watchlist is still loading";
  return (
    <div data-eid="watchlist" className="wl" data-pending={error ? undefined : ""}>
      <div className="wl-head" data-eid="watchlist.head">
        <button type="button" className="select" data-eid="watchlist.lists" aria-label="Watchlists" data-tip={why} disabled>
          <span className="wl-title select-v"></span>
          <Updown />
        </button>
        <button type="button" className="wl-btn" data-eid="watchlist.add" aria-label="Add symbol" data-tip={why} disabled>
          <Plus size={22} strokeWidth={1.5} />
        </button>
        <button type="button" className="wl-btn" data-eid="watchlist.advanced" aria-label="Advanced view" data-tip={why} disabled>
          <Table2 size={22} strokeWidth={1.5} />
        </button>
        <button type="button" className="wl-btn" data-eid="watchlist.more" aria-label="Watchlist settings" data-tip={why} disabled>
          <Ellipsis size={22} strokeWidth={1.5} />
        </button>
      </div>
      <div className="wl-grid" role="grid" aria-label="Watchlist" ref={measured}>
        <Heads columns={COLUMNS.filter((col) => fit.includes(col.id))} flagged sort={null} disabled />
        <div className="wl-list" data-eid="watchlist.list">
          <div role="row">
            <div role="gridcell">
              {error ? (
                <Unserved label="This watchlist" error={error} eid="watchlist.refused" />
              ) : (
                <p className="pending-line" role="status" data-eid="watchlist.loading">
                  Loading the watchlist
                </p>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

/** A row's acts on its symbol, the list's as of its latest render; `more` opens its ⋯ sheet. */
type RowActs = {
  pick: (symbol: string) => void;
  menu: (event: MouseEvent, symbol: string) => void;
  flag: (symbol: string) => void;
  remove: (symbol: string) => void;
  more: (symbol: string) => void;
};

/** A row menu's entry: an act, the flag colours, or a submenu of acts under one word (Add to watchlist). */
type RowAct = { word: string; run: () => void; icon?: ReactNode; keys?: ShortcutId; off?: boolean; why?: string; danger?: true };
type RowSub = { word: string; icon: ReactNode; sub: RowAct[]; why?: string };
type RowEntry = RowAct | RowSub | { swatches: { flag: Flag; on: boolean; run: () => void }[] };

/** One symbol's row, memoized: its own day (`useDayQuote`) re-renders it alone on a tick of its symbol; a hotlist's row
 *  (`live` false) is its scan's and reads none. */
const SymbolRow = memo(function SymbolRow({
  id,
  row: plain,
  live,
  selected,
  hot,
  flag,
  listed,
  logo,
  name,
  title,
  compact,
  columns,
  acts,
}: {
  id: string;
  row: WatchRow;
  live: boolean;
  selected: boolean;
  hot: boolean;
  flag: Flag | null;
  /** In the active Desk list, a hotlist shown over it or not. */
  listed: boolean;
  logo: boolean;
  name: string;
  /** The phone's second line: the symbol's name, where the kernel's details state one. */
  title: string | null;
  /** The phone's two-line row (`useCompact`). */
  compact: boolean;
  columns: Drawn[];
  acts: RowActs;
}) {
  useProviders();
  const day = useDayQuote(live && QUOTED.has(plain.class) ? plain.symbol : null);
  const row = useMemo(() => (live ? withDay(plain, day) : plain), [plain, live, day]);
  const chip =
    row.refused || row.lapsed ? (
      <OffChip eid="watchlist.off" lapsed={!row.refused} why={offWords(row)} short />
    ) : row.delayed ? (
      <DelayedChip eid="watchlist.delayed" delay={row.delay} short />
    ) : (
      row.source && <i className="wl-live" data-tip={`Live from ${providerName(row.source)}`} role="img" aria-label={`Live from ${providerName(row.source)}`} />
    );
  if (compact) {
    const last = figure("last").cell(row);
    const pct = figure("change_pct").cell(row);
    return (
      <div
        id={id}
        className="wl-line"
        role="row"
        aria-selected={selected}
        data-eid="watchlist.row"
        data-symbol={row.symbol}
        data-off={row.refused || row.lapsed ? true : undefined}
        onClick={() => acts.pick(row.symbol)}
      >
        {flag && <FlagTab flag={flag} className="wl-flag" />}
        <span className="wl-main" role="gridcell">
          <span className="wl-l1">
            <span className="wl-tk">
              <b>{name}</b>
              {chip}
            </span>
            <span className="wl-v">
              <Tick value={priceOf(row)}>{last.text}</Tick>
            </span>
          </span>
          <span className="wl-l2">
            <span className="wl-nm">{title}</span>
            <span className={pct.hue ? `wl-v ${pct.hue}` : "wl-v"}>{pct.text}</span>
          </span>
        </span>
        {!hot && (
          <span role="gridcell">
            <button
              type="button"
              className="wl-dots"
              data-eid="watchlist.row.more"
              aria-label={`More for ${textOf(row.symbol)}`}
              onClick={(event) => {
                event.stopPropagation();
                acts.more(row.symbol);
              }}
            >
              <Ellipsis size={20} strokeWidth={1.75} aria-hidden />
            </button>
          </span>
        )}
      </div>
    );
  }
  return (
    <div
      id={id}
      className="wl-row"
      role="row"
      aria-selected={selected}
      data-eid="watchlist.row"
      data-symbol={row.symbol}
      data-off={row.refused || row.lapsed ? true : undefined}
      onClick={() => acts.pick(row.symbol)}
      onContextMenu={(event) => acts.menu(event, row.symbol)}
    >
      {/* The gutter (`gutterOf`); no Tab stop of its own: the list keeps the focus, and Space steps the list. */}
      {gutterOf(flag, hot, listed) && (
        <span role="gridcell">
          <button
            type="button"
            tabIndex={-1}
            className={flag ? "wl-flag wl-unflag" : "wl-flag wl-unflag wl-ghost"}
            aria-label={`${flag ? "Unflag" : "Flag"} ${textOf(row.symbol)}`}
            onClick={(event) => {
              event.stopPropagation();
              acts.flag(row.symbol);
            }}
          >
            <FlagTab flag={flag} />
          </button>
        </span>
      )}
      <span className="wl-c" role="gridcell" data-col="symbol">
        {logo && <Logo symbol={textOf(row.symbol)} cls={row.class} size={18} />}
        <span className="wl-tk">{name}</span>
        {chip}
      </span>
      {columns.map((col) => {
        const { text, hue, tip } = col.cell(row);
        return (
          <span key={col.id} className="wl-c" role="gridcell" data-col={col.id} data-eid={col.added && "watchlist.added"} data-tip={tip} style={flex(col)}>
            <span className={hue ? `wl-v ${hue}` : "wl-v"}>{col.id === "last" ? <Tick value={priceOf(row)}>{text}</Tick> : text}</span>
          </span>
        );
      })}
      {!hot && (
        <span role="gridcell">
          <button
            type="button"
            tabIndex={-1}
            className="wl-x"
            aria-label={`Remove ${textOf(row.symbol)}`}
            data-tip={`Remove ${textOf(row.symbol)}`}
            onClick={(event) => {
              event.stopPropagation();
              acts.remove(row.symbol);
            }}
          >
            <X size={16} strokeWidth={1.75} />
          </button>
        </span>
      )}
    </div>
  );
});

const at = ({ x, y }: { x: number; y: number }) => ({
  getBoundingClientRect: () => DOMRect.fromRect({ x, y, width: 0, height: 0 }),
});

/** A menu row: a 36px icon cell, the words, then its key. */
function Item({
  icon,
  disabled,
  title,
  keys,
  eid,
  onClick,
  children,
}: {
  icon?: React.ReactNode;
  disabled?: boolean;
  title?: string;
  keys?: ShortcutId;
  eid?: string;
  onClick: () => void;
  children: React.ReactNode;
}) {
  useKeymap();
  const kb = keys && keysOf(keys);
  return (
    <Menu.Item
      className="ctx wl-mi"
      disabled={disabled}
      data-tip={title}
      data-eid={eid}
      onClick={onClick}
    >
      <span className="ic">{icon}</span>
      <span className="lb wl-ml">{children}</span>
      {kb && <span className="kb">{keyText(kb)}</span>}
    </Menu.Item>
  );
}

const Title = ({ children }: { children: string }) => (
  <div className="wl-mt">
    <span className="wl-ml">{children}</span>
  </div>
);

const Sep = () => (
  <Menu.Separator className="wl-sep">
    <i />
  </Menu.Separator>
);
