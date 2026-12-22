// The Stock Screener pane: the screen's head, the filter pills, the view bar and the table; a pane 720px wide or more
// (its full view, as Maximize gives) shows the column sets as a row of buttons, a narrower one as a menu. Rows come from the kernel's
// `get/screener` (`rows.ts`), else the empty state; its pills and sort are the read's words, which the kernel runs. A row click sets the
// focused chart's symbol. Like the Watchlist, its table is its own, not `table/Table`.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import {
  ArrowDown,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  Columns3,
  Ellipsis,
  Plus,
  RefreshCw,
  Settings,
  SlidersHorizontal,
  Table2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { act, keepPane, keepPaneOwn, onSettings, paneSetting, setSymbol, SourceMark, invalidate, Unserved, useNode, useRows } from "@taji/plugin";
import { Check, Section, SettingsShell } from "@taji/kit/chart/Sheet";
import { rowAct } from "@taji/kit/shell/keys";
import { Button } from "@taji/kit/liquikit/button";
import { classOf } from "@taji/kit/state/item";
import Card from "@taji/kit/ui/Card";
import Logo from "@taji/kit/ui/Logo";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { sortLine } from "@taji/kit/ui/sortLine";
import { Dropdown, Updown } from "@taji/kit/ui/Select";
import { FIELDS, GROUPS, PILLS, SETS, type Field, type Group } from "@taji/kit/screener/fields";
import { amountOf, COLUMNS, compactOf, rowsOf, screenWords, shown, sorts, type Filter, type Row, type Value } from "@taji/kit/screener/rows";
import "@taji/kit/ui/page.css";
import "./screener.css";
import { QUERY, readOf } from "./query";
import Float from "@taji/kit/ui/Float";
import { MenuPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import IconAct from "@taji/kit/ui/IconAct";
import Act from "@taji/kit/ui/Act";

const LATER = "Comes with live screener data";
/** The tabs of a wide pane; the rest under More. */
const TABBED = 11;

type Settings = { name: boolean; logo: boolean; type: boolean; currency: boolean };
const DEFAULTS: Settings = { name: false, logo: true, type: false, currency: true };
type ScreenerSort = { field: string; dir: "asc" | "desc" };
type ScreenerState = { set: string; sort: ScreenerSort; filters: Filter[]; settings: Settings };

const DEFAULT_SORT: ScreenerSort = { field: "chg", dir: "desc" };
const defaultFilters = (): Filter[] => PILLS.map((field) => ({ field, op: FIELDS[field]!.kind === "text" ? "=" : ">", value: null }));

function shaped(raw: unknown): ScreenerState | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  if (typeof r.set !== "string" || !SETS.some(([name]) => name === r.set)) return null;
  const sort = r.sort as Record<string, unknown> | undefined;
  if (!sort || typeof sort !== "object" || typeof sort.field !== "string" || (sort.field !== "symbol" && !Object.hasOwn(FIELDS, sort.field)) || (sort.dir !== "asc" && sort.dir !== "desc")) return null;
  if (!Array.isArray(r.filters) || !r.filters.every((f) => {
    if (!f || typeof f !== "object") return false;
    const one = f as Record<string, unknown>;
    return typeof one.field === "string" && Object.hasOwn(FIELDS, one.field) && (one.op === "<" || one.op === ">" || one.op === "=") && (one.value === null || typeof one.value === "string" || typeof one.value === "number");
  })) return null;
  const s = r.settings as Record<string, unknown> | undefined;
  if (!s || typeof s !== "object" || typeof s.name !== "boolean" || typeof s.logo !== "boolean" || typeof s.type !== "boolean" || typeof s.currency !== "boolean") return null;
  return { set: r.set, sort: sorts(sort.field) ? { field: sort.field, dir: sort.dir } : DEFAULT_SORT, filters: r.filters as Filter[], settings: { name: s.name, logo: s.logo, type: s.type, currency: s.currency } };
}

function Cell({ field, v, currency }: { field: Field; v: Value; currency: boolean }) {
  const { text, unit, tone } = shown(field, v);
  return (
    <td className={field.kind === "text" || field.kind === "date" ? "scr-td scr-word" : "scr-td"} data-tone={tone}>
      {text}
      {unit && currency && <span className="scr-unit">{unit}</span>}
    </td>
  );
}

/** A pill's applied value in words: `50 M USD`, `6%`, `Finance`. */
function said(field: Field, value: Value): string {
  if (typeof value === "string" || value === null) return shown(field, value).text;
  const figure = compactOf(value);
  return field.kind === "chg" || field.kind === "pct" ? `${figure}%` : field.kind === "usd" || field.kind === "big" ? `${figure} USD` : figure;
}

function Pill({ filter, rows, onChange, onClear }: { filter: Filter; rows: Row[]; onChange: (next: Filter) => void; onClear: () => void }) {
  const field = FIELDS[filter.field]!;
  const [open, setOpen] = useState(false);
  const [op, setOp] = useState(filter.op);
  const [text, setText] = useState("");
  const words = field.kind === "text" ? [...new Set(rows.map((row) => row.values[field.id]).filter((v): v is string => typeof v === "string"))].sort() : [];
  const typed = field.kind === "date" ? (/^\d{4}-\d{2}-\d{2}$/.test(text) ? text : null) : amountOf(text);
  const apply = (value: Value) => {
    onChange({ ...filter, op: field.kind === "text" ? "=" : op, value });
    setOpen(false);
  };
  const on = filter.value !== null;
  return (
    <span className="select split scr-pill" data-on={on || undefined} data-eid={`screener.pill.${field.id}`}>
      <Popover.Root
        open={open}
        onOpenChange={(next) => {
          if (next) {
            setOp(filter.op);
            setText(typeof filter.value === "string" && field.kind === "date" ? filter.value : typeof filter.value === "number" ? String(filter.value) : "");
          }
          setOpen(next);
        }}
      >
        <PopoverTrigger className="scr-pill-main">
          <span className={on ? "ink2" : undefined}>{field.head}</span>
          {on && filter.op === ">" && <ChevronRight size={16} strokeWidth={2} aria-label="above" />}
          {on && filter.op === "<" && <ChevronLeft size={16} strokeWidth={2} aria-label="below" />}
          {on && <span className="trunc">{said(field, filter.value)}</span>}
          <Updown />
        </PopoverTrigger>
        <Popover.Portal>
          <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4}>
            <Popover.Popup className="scr-pop scr-test" render={(props) => <Float {...props} />} data-eid="screener.pill.popup">
              <div className="scr-pop-title">
                {field.head}
                {field.sub && <span className="scr-pop-sub">{field.sub}</span>}
              </div>
              {field.kind === "text" ? (
                words.map((word) => (
                  <button type="button" key={word} className="scr-item" aria-pressed={filter.value === word} onClick={() => apply(word)}>
                    {word}
                  </button>
                ))
              ) : (
                <form
                  className="scr-test-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (typed !== null) apply(typed);
                  }}
                >
                  <div className="scr-ops" role="radiogroup">
                    {(["<", ">"] as const).map((one) => (
                      <button type="button" key={one} role="radio" className="scr-op" aria-checked={op === one} onClick={() => setOp(one)}>
                        {field.kind === "date" ? (one === ">" ? "After" : "Before") : one === ">" ? "Above" : "Below"}
                      </button>
                    ))}
                  </div>
                  <input
                    className="scr-field"
                    type={field.kind === "date" ? "date" : "text"}
                    inputMode={field.kind === "date" ? undefined : "decimal"}
                    placeholder={field.kind === "big" || field.kind === "vol" ? "50M" : "0"}
                    aria-label={`${field.head} value`}
                    value={text}
                    onChange={(event) => setText(event.target.value)}
                    autoFocus
                  />
                  <Act type="submit" className="scr-btn" disabled={typed === null || !Object.hasOwn(COLUMNS, field.id)} title={Object.hasOwn(COLUMNS, field.id) ? undefined : LATER}>
                    Apply
                  </Act>
                </form>
              )}
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
      {on && (
        <button type="button" className="scr-pill-x" aria-label={`Clear ${field.head}`} data-tip="Clear" onClick={onClear}>
          <X size={16} strokeWidth={1.75} />
        </button>
      )}
    </span>
  );
}

/** The Add filter dialog: the groups and their counts, a group's rows in place, a search over every row. */
function AddFilter({ onAdd }: { onAdd: (field: string) => void }) {
  const [open, setOpen] = useState(false);
  const [group, setGroup] = useState<Group | null>(null);
  const [query, setQuery] = useState("");
  const all = Object.values(FIELDS);
  const found = query.trim().toLowerCase();
  const listed = found ? all.filter((one) => `${one.head} ${one.sub ?? ""}`.toLowerCase().includes(found)) : group ? all.filter((one) => one.group === group) : [];
  return (
    <Popover.Root
      open={open}
      onOpenChange={(next) => {
        if (next) {
          setGroup(null);
          setQuery("");
        }
        setOpen(next);
      }}
    >
      <PopoverTrigger render={<Button variant="clear" icon size="small" />} data-eid="screener.add" aria-label="Add filter" data-tip="Add filter">
        <Plus size={16} strokeWidth={1.75} />
      </PopoverTrigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4}>
          <Popover.Popup className="scr-pop scr-filters-pop" render={(props) => <Float {...props} />} data-eid="screener.add.dialog">
            <div className="scr-pop-title">
              {group && !found ? (
                <button type="button" className="scr-back" onClick={() => setGroup(null)}>
                  <ChevronLeft size={16} strokeWidth={1.5} />
                  {group}
                </button>
              ) : (
                "Filters"
              )}
            </div>
            <input className="scr-field scr-search" placeholder="Search" aria-label="Search filters" value={query} onChange={(event) => setQuery(event.target.value)} />
            <div className="scr-pop-list">
              {group === null && !found
                ? GROUPS.map((one) => (
                    <button type="button" key={one} className="scr-item" onClick={() => setGroup(one)}>
                      <span className="scr-grow">{one}</span>
                      <span className="scr-count">{all.filter((f) => f.group === one).length}</span>
                    </button>
                  ))
                : listed.map((one) => (
                    <button
                      type="button"
                      key={one.id}
                      className="scr-item"
                      onClick={() => {
                        onAdd(one.id);
                        setOpen(false);
                      }}
                    >
                      <span className="scr-grow">
                        {one.head}
                        {one.sub && <span className="scr-pop-sub">{one.sub}</span>}
                      </span>
                    </button>
                  ))}
            </div>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

function SettingsDialog({ settings, onChange }: { settings: Settings; onChange: (next: Settings) => void }) {
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<"general" | "table" | "charts" | "heatmap">("general");
  const [draft, setDraft] = useState(settings);
  const check = (key: keyof Settings, label: string) => <Check label={label} on={draft[key]} onChange={(on) => setDraft({ ...draft, [key]: on })} />;
  return (
    <SettingsShell
      open={open}
      onOpenChange={(next) => {
        if (next) setDraft(settings);
        setOpen(next);
      }}
      eid="screener.settings"
      title="Screener settings"
      className="scr-settings"
      rail
      tab={tab}
      onTab={setTab}
      trigger={
        <IconAct label="Screener settings" eid="screener.settings" icon={Settings} />
      }
      onOk={() => {
        onChange(draft);
        setOpen(false);
      }}
      tabs={[
        {
          id: "general",
          name: "General",
          icon: <SlidersHorizontal size={18} strokeWidth={1.5} />,
          body: (
            <>
              <Section name="Data" />
              <Check label="Auto-refresh" on={false} onChange={() => {}} disabled title={LATER} />
              <Check label="Convert financials" on={false} onChange={() => {}} disabled title={LATER} />
            </>
          ),
        },
        {
          id: "table",
          name: "Table",
          icon: <Table2 size={18} strokeWidth={1.5} />,
          body: (
            <>
              <Section name="Symbol column" />
              <Check label="Symbol" on onChange={() => {}} disabled title="The symbol always shows" />
              {check("name", "Name")}
              {check("logo", "Logo")}
              {check("type", "Symbol type")}
              <Section name="Shown values" />
              {check("currency", "Currency")}
            </>
          ),
        },
      ]}
    />
  );
}

/** Writes `set` onto `place`'s screener state, keeping its existing sort, filters and settings. */
export function writeScreenerSet(place: string, set: string): void {
  const current = shaped(paneSetting<unknown>("taji.screener", place, null));
  keepPane("taji.screener", place, {
    set,
    sort: current?.sort ?? DEFAULT_SORT,
    filters: current?.filters ?? defaultFilters(),
    settings: current?.settings ?? DEFAULTS,
  });
}

export default function Screener({ chart, place = "" }: { chart: string | null; place?: string }) {
  const symbol = useNode<{ symbol?: string | null }>(chart ? `${chart}/view` : null).data?.symbol ?? null;
  const [initial] = useState(() => shaped(paneSetting<unknown>("taji.screener", place, null)));
  const [set, setSet] = useState(initial?.set ?? SETS[0]![0]);
  const [sort, setSort] = useState<ScreenerSort>(initial?.sort ?? DEFAULT_SORT);
  const [filters, setFilters] = useState<Filter[]>(() => initial?.filters ?? defaultFilters());
  const [settings, setSettings] = useState<Settings>(initial?.settings ?? DEFAULTS);
  const kept = useRef({ set, sort, filters, settings });
  useEffect(() => {
    keepPaneOwn("taji.screener", place, kept.current);
  }, [place]);
  useEffect(
    () =>
      onSettings(() => {
        const next = shaped(paneSetting<unknown>("taji.screener", place, null));
        if (next && next.set !== kept.current.set) {
          kept.current = { ...kept.current, set: next.set };
          setSet(next.set);
        }
      }),
    [place],
  );
  useEffect(() => {
    const k = kept.current;
    if (k.set === set && k.sort === sort && k.filters === filters && k.settings === settings) return;
    kept.current = { set, sort, filters, settings };
    keepPane("taji.screener", place, kept.current);
  }, [place, set, sort, filters, settings]);
  const columns = SETS.find(([name]) => name === set)![1].map((id) => FIELDS[id]!);
  const query = QUERY + screenWords(filters, sort);
  const read = useRows("screener", query);
  const rows = useMemo(() => rowsOf(read.data) ?? [], [read.data]);
  const applied = filters.some((one) => one.value !== null);

  const put = (at: number, next: Filter | null) => setFilters(filters.map((one, i) => (i === at ? (next ?? { ...one, value: null }) : one)));
  const [sortSaid, setSortSaid] = useSaid();
  const sortBy = (field: string, name: string) => {
    const to = sort.field === field ? { field, dir: sort.dir === "desc" ? ("asc" as const) : ("desc" as const) } : { field, dir: "desc" as const };
    setSort(to);
    setSortSaid(sortLine(name, to.dir === "asc" ? "ascending" : "descending"));
  };
  // The chart's symbol, which the keys step from: a pick shows in it at once and a refusal takes it back.
  const current = symbol;
  const chartTo = (row: Row) => {
    if (!chart || row.item === current) return;
    const post = setSymbol(chart, row.item);
    void act(post.path, post.body, post.patches ?? []);
  };
  /** The screener keys, with the table focused: ↓ or Space the next row, ↑ or ⇧Space the previous, ⇧F Add filter. */
  const onKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.target !== event.currentTarget || event.metaKey || event.ctrlKey || event.altKey) return;
    const { key, shiftKey: shift, code } = event;
    if (shift && code === "KeyF") event.currentTarget.querySelector<HTMLElement>('[data-eid="screener.add"]')?.click();
    else if (key === "ArrowDown" || key === "ArrowUp" || key === " ") {
      const step = key === "ArrowUp" || (key === " " && shift) ? -1 : 1;
      if (key !== " " && shift) return;
      const at = rows.findIndex((row) => row.item === current);
      const next = rows[at === -1 ? (step === 1 ? 0 : rows.length - 1) : Math.min(Math.max(at + step, 0), rows.length - 1)];
      if (next) chartTo(next);
    } else return;
    event.preventDefault();
  };
  const head = (id: string, label: string, sub: string | undefined, cls: string) => (
    <th key={id} className={cls} aria-sort={sort.field === id ? (sort.dir === "asc" ? "ascending" : "descending") : undefined}>
      <button type="button" className="scr-th" disabled={!sorts(id)} data-tip={sorts(id) ? undefined : LATER} onClick={() => sortBy(id, label)}>
        {sort.field === id && (sort.dir === "asc" ? <ArrowUp size={14} strokeWidth={1.75} /> : <ArrowDown size={14} strokeWidth={1.75} />)}
        <span className="scr-th-words">
          <span>{label}</span>
          {sub && <span className="scr-th-sub">{sub}</span>}
        </span>
      </button>
    </th>
  );

  return (
    <section className="scr gpage" data-eid="screener" aria-label="Stock Screener" tabIndex={-1} onKeyDown={onKey}>
      <Said className="said-unseen" said={sortSaid} />
      <Card className="scr-card">
        <div className="scr-head">
          <SourceMark eid="screener.source" product="screener" by={read.error ? [] : [read.data?.provider]} />
          <span className="scr-fill" />
          <SettingsDialog settings={settings} onChange={setSettings} />
        </div>
        <div className="scr-filters" data-eid="screener.filters">
          {filters.map((filter, i) => (
            <Pill key={filter.field} filter={filter} rows={rows} onChange={(next) => put(i, next)} onClear={() => put(i, null)} />
          ))}
          <AddFilter
            onAdd={(field) => {
              if (!filters.some((one) => one.field === field)) setFilters([...filters, { field, op: FIELDS[field]!.kind === "text" ? "=" : ">", value: null }]);
            }}
          />
          <Menu.Root>
            <Menu.Trigger render={<Button variant="clear" icon size="small" />} aria-label="More filter actions" data-tip="More">
              <Ellipsis size={16} strokeWidth={1.75} />
            </Menu.Trigger>
            <MenuPop>
              <Menu.Item className="tb-item" disabled={!applied} onClick={() => setFilters(filters.map((one) => ({ ...one, value: null })))}>
                Reset all filters
              </Menu.Item>
            </MenuPop>
          </Menu.Root>
        </div>
        <div className="scr-views">
          <Dropdown
            eid="screener.view"
            caption="View type"
            label="View type"
            value="table"
            options={[
              { value: "table", label: <><Table2 size={16} strokeWidth={1.5} /> Table</> },
            ]}
            onValueChange={() => undefined}
          />
          <div className="scr-tabs" role="group" aria-label="Column sets" data-eid="screener.tabs">
              {SETS.slice(0, TABBED).map(([name]) => (
                <button type="button" key={name} className="scr-tab" aria-pressed={name === set} onClick={() => setSet(name)}>
                  {name}
                </button>
              ))}
              <Dropdown
                label="More column sets"
                value={set}
                face={SETS.slice(TABBED).some(([name]) => name === set) ? set : "More"}
                options={SETS.slice(TABBED).map(([name]) => ({ value: name, label: name }))}
                onValueChange={setSet}
              />
            </div>
          <span className="scr-sets">
            <Dropdown
              eid="screener.sets"
              listEid="screener.sets.menu"
              caption="Column sets"
              label="Column sets"
              value={set}
              face={
                <>
                  <Columns3 size={18} strokeWidth={1.5} /> {set}
                </>
              }
              options={SETS.map(([name]) => ({ value: name, label: name }))}
              onValueChange={setSet}
            />
          </span>
          <span className="scr-fill" />
          <IconAct label="Refresh" eid="screener.refresh" icon={RefreshCw} onClick={() => void invalidate(readOf(query))} />
        </div>
      </Card>

      <div className="scr-scroll">
        {!read.pending && (read.error || (!rows.length && !applied)) ? (
          <Unserved label="The screener" product="screener" error={read.error} eid="screener.unserved" />
        ) : (
          <table className="scr-table" data-eid="screener.table">
            <thead>
              <tr>
                <th className="scr-sym-h" aria-sort={sort.field === "symbol" ? (sort.dir === "asc" ? "ascending" : "descending") : undefined}>
                  <span className="scr-sym-h-in">
                    <button type="button" className="scr-th" onClick={() => sortBy("symbol", "Symbol")}>
                      {sort.field === "symbol" && (sort.dir === "asc" ? <ArrowUp size={14} strokeWidth={1.75} /> : <ArrowDown size={14} strokeWidth={1.75} />)}
                      <span className="scr-th-words scr-left">
                        <span>Symbol</span>
                        <span className="scr-th-sub">{rows.length}</span>
                      </span>
                    </button>
                  </span>
                </th>
                {columns.map((one) => head(one.id, one.head, one.sub, one.kind === "text" || one.kind === "date" ? "scr-word" : ""))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr key={row.item} className="scr-tr" data-on={row.item === current || undefined} data-eid={`screener.row.${row.symbol}`} onClick={() => chartTo(row)} {...rowAct(() => chartTo(row))}>
                  <td className="scr-sym">
                    <span className="scr-sym-in">
                      {settings.logo && <Logo symbol={row.symbol} cls={classOf(row.item)} size={24} />}
                      <span className="scr-chip">{row.symbol}</span>
                      {settings.name && row.name && <span className="scr-name">{row.name}</span>}
                      {settings.type && <span className="scr-type">stock</span>}
                    </span>
                  </td>
                  {columns.map((one) => (
                    <Cell key={one.id} field={one} v={row.values[one.id] ?? null} currency={settings.currency} />
                  ))}
                </tr>
              ))}
              {rows.length === 0 && !read.pending && (
                <tr>
                  <td className="scr-empty" colSpan={columns.length + 1}>
                    No symbols match these filters
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        )}
      </div>
    </section>
  );
}
