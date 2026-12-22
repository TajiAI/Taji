// The Table view (the `table` pane, opened from the plot menu's Table view): the pane's chart's bars and plots as a
// table, newest first. Read off the pane's published `Focused`, so it shows what the pane holds; a cell's click, or
// Enter or ⌘C on the lit cell, copies its value.
import { Dialog } from "@base-ui/react/dialog";
import { CircleCheck, CircleX, Download } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useState, useSyncExternalStore, type KeyboardEvent, type UIEvent } from "react";
import { stampOf } from "./axes";
import { changeWords, useFocused, type Focused, type Group } from "./focus";
import { intervalWord } from "@taji/kit/chart/interval";
import { volume } from "./marks";
import { Choice, Close } from "@taji/kit/chart/Sheet";
import "./tableview.css";
import Float from "@taji/kit/ui/Float";
import Said, { useSaid } from "@taji/kit/ui/Said";

/** Whether the clipboard took `text`: a rejected write, or no clipboard, is a failure. */
export async function copyText(text: string, clipboard: Pick<Clipboard, "writeText">): Promise<boolean> {
  try {
    await clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** A body row's height, and the rows drawn past the scrolled view each way. */
const ROW_H = 44;
const SPARE = 10;

/** The lit cell: bar `at` (newest last), cell `k` (0 is Date, then the columns). */
export type Lit = { at: number; k: number };

/** `lit` after `key` over `bars` bars and `cells` cells, with bars `lo`-`hi` on screen, or null for a key that is not a step: up is a newer
 *  bar, Home and End the row's ends. A row scrolled off screen first clamps to the ones on it, so a step never lands where rows are not drawn. */
export function stepCell(lit: Lit, key: string, { bars, cells, lo, hi }: { bars: number; cells: number; lo: number; hi: number }): Lit | null {
  const at = Math.min(hi, Math.max(lo, lit.at));
  const to = (dat: number, k: number) => ({ at: Math.min(bars - 1, Math.max(0, dat)), k: Math.min(cells - 1, Math.max(0, k)) });
  switch (key) {
    case "ArrowUp": return to(at + 1, lit.k);
    case "ArrowDown": return to(at - 1, lit.k);
    case "ArrowLeft": return to(at, lit.k - 1);
    case "ArrowRight": return to(at, lit.k + 1);
    case "Home": return to(at, 0);
    case "End": return to(at, cells - 1);
    default: return null;
  }
}

/** Whether `key` copies the lit cell: Enter, or ⌘C/Ctrl+C unless text is selected, which that copy is for. */
export function copiesLit({ key, metaKey, ctrlKey }: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey">, selected: boolean): boolean {
  return key === "Enter" || (key === "c" && (metaKey || ctrlKey) && !selected);
}

const cellId = ({ at, k }: Lit) => `tvt-${at}-${k}`;

const OHLC = [["o", "Open"], ["h", "High"], ["l", "Low"], ["c", "Close"]] as const;
const seriesOf = (f: Pick<Focused, "symbol" | "exchange">) => [f.symbol, f.exchange].filter(Boolean).join(" · ");
/** The Volume indicator, whose values are the bars' own. */
const bandedOf = (f: Pick<Focused, "groups">) => f.groups.find((group) => group.outputs[0]?.format === "volume");

type Column = { group: string; name: string; text: (at: number) => string };

/** The table's columns after Date: the series' OHLC, change and Vol, then the Volume indicator as the Vol, then each plot. */
export function columnsOf(f: Pick<Focused, "rows" | "groups" | "price" | "symbol" | "exchange">): { groups: { title: string; span: number }[]; columns: Column[] } {
  const { rows, price } = f;
  const series = seriesOf(f);
  const columns: Column[] = [
    ...OHLC.map(([key, name]) => ({ group: series, name, text: (at: number) => price(rows[at]![key]) })),
    { group: series, name: "Change", text: (at) => (at > 0 ? changeWords(rows[at]!.c, rows[at - 1]!.c, price) : "") },
    { group: series, name: "Vol", text: (at) => volume(rows[at]!.v) },
  ];
  const plots = (group: Group) => group.outputs.map((one) => ({ group: group.title, name: one.name, text: (at: number) => cell(one.v[at], one.format, price) }));
  const banded = bandedOf(f);
  if (banded) columns.push({ group: "Vol", name: "Volume", text: (at) => volume(rows[at]!.v) });
  for (const group of f.groups) if (group !== banded) columns.push(...plots(group));
  const groups: { title: string; span: number }[] = [];
  for (const column of columns) {
    const at = groups.at(-1);
    if (at && at.title === column.group) at.span++;
    else groups.push({ title: column.group, span: 1 });
  }
  return { groups, columns };
}

const cell = (v: number | null | undefined, format: "price" | "volume" | "value", price: (v: number) => string) =>
  typeof v !== "number" ? "" : format === "volume" ? volume(v) : format === "price" ? price(v) : v.toFixed(2);

/** Download data's time formats. */
export type TimeFormat = "iso" | "unix";
const FORMATS: { id: TimeFormat; name: string }[] = [
  { id: "iso", name: "ISO time" },
  { id: "unix", name: "UNIX timestamp" },
];

/** A difference without the binary noise a subtraction leaves: 0.03, not 0.030000000000001137. */
const exact = (v: number) => Number(v.toFixed(10));

/** Every row as CSV, oldest first, its time ISO 8601 or UNIX seconds in UTC and its values the raw numbers: what Download data saves. */
export function csvOf(f: Pick<Focused, "rows" | "groups" | "symbol" | "exchange">, format: TimeFormat): string {
  const { rows } = f;
  const series = seriesOf(f);
  const change = (at: number) => rows[at]!.c - rows[at - 1]!.c;
  const columns: { name: string; value: (at: number) => number | null | undefined }[] = [
    ...OHLC.map(([key, name]) => ({ name: `${series} ${name}`, value: (at: number) => rows[at]![key] })),
    { name: `${series} Change`, value: (at) => (at > 0 ? exact(change(at)) : null) },
    { name: `${series} Change %`, value: (at) => (at > 0 && rows[at - 1]!.c !== 0 ? exact((change(at) / rows[at - 1]!.c) * 100) : null) },
    { name: `${series} Volume`, value: (at) => rows[at]!.v },
    ...f.groups.filter((group) => group !== bandedOf(f)).flatMap((group) => group.outputs.map((one) => ({ name: one.name === group.title ? one.name : `${group.title} ${one.name}`, value: (at: number) => one.v[at] }))),
  ];
  const quote = (text: string) => (/[",\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text);
  const time = (t: number) => (format === "unix" ? String(t) : new Date(t * 1000).toISOString().replace(".000Z", "Z"));
  const lines = [["time", ...columns.map((one) => quote(one.name))], ...rows.map((row, at) => [time(row.t), ...columns.map((one) => one.value(at) ?? "")])];
  return `${lines.map((line) => line.join(",")).join("\n")}\n`;
}

const dateOf = (f: Pick<Focused, "rows" | "daily" | "zone">, at: number) => stampOf(f.rows[at]!.t, f.daily, f.zone).replace(/\s{2,}/, " ");

const WANT_MS = 5000;
let downloadWanted = false;
let downloadLapse: ReturnType<typeof setTimeout> | undefined;
const downloadWaiters = new Set<() => void>();

/** Ask the Table view's Download data dialog to open on mount (or now, if already open); lapses after `WANT_MS` if unclaimed. */
export function wantDownload(open = true): void {
  clearTimeout(downloadLapse);
  if (open) downloadLapse = setTimeout(() => wantDownload(false), WANT_MS);
  if (downloadWanted === open) return;
  downloadWanted = open;
  for (const wake of downloadWaiters) wake();
}

const onDownload = (wake: () => void) => {
  downloadWaiters.add(wake);
  return () => downloadWaiters.delete(wake);
};
const useWantedDownload = () =>
  useSyncExternalStore(
    onDownload,
    () => downloadWanted,
  );

/** The Download chart data: the chart, fixed with one on screen, and the time format, then the CSV. */
function DownloadData({ f }: { f: Focused }) {
  const asked = useWantedDownload();
  const [open, setOpen] = useState(asked);
  useEffect(() => {
    if (!asked) return;
    setOpen(true);
    wantDownload(false);
  }, [asked]);
  const [format, setFormat] = useState<TimeFormat>("iso");
  // The chart is named by its resolution: minutes bare, hours as minutes.
  const resolution = (tf: string) => {
    const [, n, unit] = /^(\d+)([mh])$/.exec(tf) ?? [];
    return n ? String(Number(n) * (unit === "h" ? 60 : 1)) : intervalWord(tf);
  };
  const chart = [[f.exchange, f.symbol].filter(Boolean).join(":"), f.timeframe && resolution(f.timeframe)].filter(Boolean).join(", ");
  const download = () => {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([csvOf(f, format)], { type: "text/csv" }));
    link.download = `${[f.symbol, f.timeframe].filter(Boolean).join("_").replace(/[^\w.-]+/g, "_")}.csv`;
    link.click();
    URL.revokeObjectURL(link.href);
  };
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Trigger className="tvt-download" data-eid="table.download">
        <Download size={18} strokeWidth={1.5} />
        <span>Download data</span>
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Popup className="sheet tvt-export" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid="table.export">
          <Close className="dlg-x tvt-export-x" />
          <Dialog.Title className="dlg-t" data-drag>Download chart data</Dialog.Title>
          <Dialog.Description className="tvt-export-text">All information from the selected chart, including the symbol & indicators will be saved to a CSV file.</Dialog.Description>
          <span className="tvt-export-l">Chart</span>
          <Choice label="Chart" value="chart" options={[{ id: "chart", name: chart }]} onChange={() => {}} disabled />
          <span className="tvt-export-l">Time format (UTC)</span>
          <Choice label="Time format (UTC)" value={format} options={FORMATS} onChange={setFormat} />
          <div className="tvt-export-foot">
            <Dialog.Close className="sh-btn" data-eid="table.export.cancel">
              Cancel
            </Dialog.Close>
            <Dialog.Close className="sh-btn sh-ok" data-eid="table.export.download" onClick={download}>
              Download
            </Dialog.Close>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export default function TableView({ chart }: { chart?: string | null }) {
  const focused = useFocused();
  const f = focused && (chart === undefined || (chart !== null && focused.chart === chart)) ? focused : null;
  const [top, setTop] = useState(0);
  const [height, setHeight] = useState(800);
  const [copiedOk, setCopiedOk] = useState(true);
  const [copied, sayCopied] = useSaid();
  const [lit, setLit] = useState<Lit | null>(null);
  /** Mounted with the focused chart's table. */
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  useEffect(() => {
    const el = scroller;
    if (!el) return;
    const sized = new ResizeObserver(() => setHeight(el.clientHeight));
    sized.observe(el);
    return () => sized.disconnect();
  }, [scroller]);
  // The sticky Date column covers the left of the scroller: a cell scrolled into view stops clear of it.
  useLayoutEffect(() => {
    const el = scroller;
    if (!lit || !el) return;
    el.style.scrollPaddingLeft = `${el.querySelector<HTMLElement>("th.tvt-date")?.offsetWidth ?? 0}px`;
    document.getElementById(cellId(lit))?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [lit, scroller]);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => sayCopied(null), 2500);
    return () => clearTimeout(timer);
  }, [copied, sayCopied]);
  if (!f) {
    return (
      <div className="chart-table" data-eid="table">
        {chart === null && (
          <div className="center">
            <span className="t-state">No chart</span>
          </div>
        )}
      </div>
    );
  }
  const { groups, columns } = columnsOf(f);
  const n = f.rows.length;
  // Newest first: the k-th body row is bar n-1-k.
  const first = Math.max(0, Math.floor(top / ROW_H) - SPARE);
  const last = Math.min(n, Math.ceil((top + height) / ROW_H) + SPARE);
  const copy = (text: string) => {
    if (!text) return;
    void copyText(text, navigator.clipboard).then((ok) => {
      setCopiedOk(ok);
      sayCopied(ok ? "Value copied to your clipboard" : "Copy failed");
    });
  };
  // The bars on screen, a row's worth of slack either way left to the scroll; with none lit yet, the top row's Date.
  const view = { bars: n, cells: columns.length + 1, lo: n - Math.min(n, Math.ceil((top + height) / ROW_H)), hi: n - 1 - Math.min(n - 1, Math.floor(top / ROW_H)) };
  const here: Lit = lit ? { at: Math.min(lit.at, n - 1), k: Math.min(lit.k, columns.length) } : { at: view.hi, k: 0 };
  const textOf = ({ at, k }: Lit) => (k === 0 ? dateOf(f, at) : columns[k - 1]!.text(at));
  const onKeyDown = (event: KeyboardEvent<HTMLTableElement>) => {
    if (copiesLit(event, !!getSelection()?.toString())) {
      event.preventDefault();
      copy(textOf(here));
      return;
    }
    const next = event.altKey || event.metaKey || event.ctrlKey ? null : stepCell(here, event.key, view);
    if (!next) return;
    event.preventDefault();
    setLit(next);
  };
  const lights = (at: number, k: number) => ({
    id: cellId({ at, k }),
    "data-lit": (here.at === at && here.k === k) || undefined,
    onClick: () => {
      setLit({ at, k });
      copy(textOf({ at, k }));
    },
  });
  const edge = new Set(columns.flatMap((one, k) => (k === 0 || columns[k - 1]!.group !== one.group ? [k] : [])));
  return (
    <div className="chart-table" data-eid="table">
      <div className="tvt-head">
        <div className="tvt-title">
          <span className="tvt-logo" aria-hidden>
            {f.symbol.slice(0, 1)}
          </span>
          <span className="tvt-name">{f.description ?? f.symbol}</span>
          <span className="tvt-word">• Table view</span>
        </div>
      </div>
      <div className="tvt-acts">
        <DownloadData f={f} />
      </div>
      <div className="tvt-scroll" ref={setScroller} onScroll={(event: UIEvent<HTMLDivElement>) => setTop(event.currentTarget.scrollTop)}>
        <table className="tvt-grid" role="grid" tabIndex={0} aria-label="Bars" aria-activedescendant={here.at >= n - last && here.at <= n - 1 - first ? cellId(here) : undefined} onKeyDown={onKeyDown}>
          <thead>
            <tr>
              <th className="tvt-date" rowSpan={2}>
                Date{f.timeframe ? ` · ${intervalWord(f.timeframe)}` : ""}
              </th>
              {groups.map((group) => (
                <th key={group.title} className="tvt-group" colSpan={group.span}>
                  {group.title.replace(/ \(.*$/, "")}
                  <span className="tvt-sub">{group.title.match(/ \((.*)\)$/)?.[1]?.replace(/,/g, "") ?? ""}</span>
                </th>
              ))}
            </tr>
            <tr>
              {columns.map((one, k) => (
                <th key={k} className="tvt-sub" data-edge={edge.has(k) || undefined}>
                  {one.name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {first > 0 && <tr className="tvt-gap" style={{ height: first * ROW_H }} />}
            {Array.from({ length: last - first }, (_, j) => {
              const at = n - 1 - (first + j);
              return (
                <tr key={at} data-eid="table.row">
                  <td className="tvt-date" {...lights(at, 0)}>
                    {dateOf(f, at)}
                  </td>
                  {columns.map((one, k) => {
                    return (
                      <td key={k} data-edge={edge.has(k) || undefined} {...lights(at, k + 1)}>
                        {one.text(at)}
                      </td>
                    );
                  })}
                </tr>
              );
            })}
            {last < n && <tr className="tvt-gap" style={{ height: (n - last) * ROW_H }} />}
          </tbody>
        </table>
      </div>
      <Said as="div" className="tvt-toast" data-eid="table.copied" data-bad={copied && !copiedOk ? true : undefined}>
        {copied ? (
          <Fragment key={copied.n}>
            {copiedOk ? <CircleCheck size={28} strokeWidth={1.5} /> : <CircleX size={28} strokeWidth={1.5} />}
            <span>{copied.text}</span>
          </Fragment>
        ) : null}
      </Said>
    </div>
  );
}
