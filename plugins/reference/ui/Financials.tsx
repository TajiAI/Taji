// The Financials pane (the toolbar's Financials, the details' sections menu and More financials open it): a
// symbol's statements (a period's filing in a right drawer, Latest or As first reported), statistics, dividends,
// earnings, segments and executives' pay.
import { Tabs } from "@base-ui/react/tabs";
import { ChevronDown, ChevronRight, FileText, Search, Share } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { named } from "@taji/kit/link/forms";
import { rowsOf, type Filing } from "@taji/kit/filings/rows";
import { Overlay, Viewer } from "./filings/Viewer";
import { classOf, symbolsWord, textOf } from "@taji/kit/state/item";
import { TAJI, Unserved, useOverlay, useProduct, useRows, type DetailsRow, type PaneProps, type RowsBody } from "@taji/plugin";
import { openPane } from "@taji/plugin/window";
import Flip from "@taji/kit/ui/Flip";
import Card from "@taji/kit/ui/Card";
import TabBar from "@taji/kit/ui/TabBar";
import PageHead from "@taji/kit/ui/PageHead";
import { Chart, figure, hue, type Series, type Unit, Waterfall } from "@taji/kit/financials/Chart";
import Empty from "./Empty";
import Executives from "./Executives";
import Foot from "./Foot";
import "./financials.css";
import Float from "@taji/kit/ui/Float";
import { financialsOf, signedPct, statementOf, statisticsOf, type Basis, type Financials as FinancialsData, type Line, type Pair, type Restated, type Table, type Vintage } from "@taji/kit/financials/rows";
import IconAct from "@taji/kit/ui/IconAct";
import { useScrollRegion } from "@taji/kit/ui/scrollRegion";
import { TABS, type Tab } from "@taji/kit/financials/rows";
import { subjectStore, usePaneSubject } from "./subject";

const financialsSubject = subjectStore<{ item: string; tab: Tab }>(() => openPane("financials"));

/** The Financials on the equity `item` at `tab`; an item opens/focuses the pane. */
export function showFinancials(item: string | null, tab: Tab = "Overview"): void {
  financialsSubject.show(item ? { item, tab } : null);
}

const asked = (item: string, kind: string) => `${symbolsWord(item)}&kind=${kind}`;

/** One `get/fundamentals` kind's read; `error` the refusal where it was refused. */
export type Answer = { data: unknown; pending: boolean; error: Error | null };

/** `symbol`'s financials off `get/fundamentals` (its income statement); `error` the refusal where it was refused. */
export type Read = FinancialsData & { pending: boolean; error: Error | null };

export function useFinancials(item: string): Read {
  const answer = useProduct<unknown>("fundamentals", asked(item, "income"));
  const read = useMemo(() => financialsOf(answer.data ?? null), [answer.data]);
  return { ...read, pending: answer.pending, error: answer.error };
}

type Period = "annual" | "quarterly";

/** The Annual | Quarterly segment. */
export function PeriodPick({ period, onPeriod, eid }: { period: Period; onPeriod: (period: Period) => void; eid: string }) {
  return (
    <span className="fn-seg" role="radiogroup" aria-label="Period" data-eid={eid}>
      {(["annual", "quarterly"] as const).map((one) => (
        <button key={one} type="button" role="radio" aria-checked={period === one} onClick={() => onPeriod(one)}>
          {one === "annual" ? "Annual" : "Quarterly"}
        </button>
      ))}
    </span>
  );
}

function usePeriod(): [Period, (period: Period) => void] {
  return useState<Period>("annual");
}

/** Revenue and net income bars and the kernel's net margin line, each only where the statement holds it: a served
 *  statement may lack a line, and it is left out. */
export function performance(table: Table): Series[] {
  const n = table.periods.length;
  const of = (name: string) => table.lines.find((one) => one.name === name)?.values.slice(0, n);
  const [revenue, net, margin] = [of("Total revenue"), of("Net income"), table.margin?.slice(0, n)];
  return [
    ...(revenue ? [{ name: "Revenue", color: 0, values: revenue }] : []),
    ...(net ? [{ name: "Net income", color: 1, values: net }] : []),
    ...(margin ? [{ name: "Net margin %", color: 2, unit: "pct" as const, line: true as const, values: margin }] : []),
  ];
}

const chartOf = (table: Table): Series[] =>
  table.lines.filter((one) => one.color !== undefined && !one.group).map((one) => ({ name: one.name, color: one.color!, values: one.values.slice(0, table.periods.length), unit: one.unit }));

/** A figure, naming its provider, or Taji where the kernel worked it out, on hover (the window's tooltip, `packages/kit/shell/Tip.tsx`). */
function Cell({ v, line, provider }: { v: number | null; line: Line; provider: string | null }) {
  const tip = v !== null && provider ? (provider === TAJI ? "Worked out by Taji" : `From ${named(provider)}`) : undefined;
  return (
    <span data-tip={tip} data-tip-side={tip && "top"} data-eid={tip && "financials.cell"}>
      {figure(v, line.unit)}
    </span>
  );
}

/** A filing's acceptance as its New York day. */
const FILED = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric", timeZone: "America/New_York" });

const said = (word: string, one: Vintage, unit: Unit | undefined) => (
  <span>
    {word} <b>{figure(one.value, unit)}</b>, filed {FILED.format(one.known * 1000)}
    {one.accession && <span className="fn-acc">Accession {one.accession}</span>}
  </span>
);

/** A restated cell's note: the line as first reported and as restated, each with its filing. Above the cell where the
 *  table has room, else beside it, so it never covers the row below. */
function Note({ restated, unit }: { restated: Restated; unit: Unit | undefined }) {
  const ref = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState<"above" | "beside">();
  useLayoutEffect(() => {
    const note = ref.current!;
    const top = note.closest(".fn-td")!.getBoundingClientRect().top - note.closest(".fn-table")!.getBoundingClientRect().top;
    setAt(top >= note.offsetHeight + 8 ? "above" : "beside");
  }, []);
  return (
    <Float ref={ref} className="fn-note" role="tooltip" data-at={at} data-eid="financials.restated">
      {said("First reported", restated.first, unit)}
      {said("Restated", restated.latest, unit)}
    </Float>
  );
}

/** The statement table: Metrics and its currency, a column per period (and the last column), highlighted rows
 *  for the charted lines with their YoY growth under them, chevron rows that open their parts; a restated cell's dot
 *  opens its note, and `onFiling` a document icon on each period head naming its filing. */
export function FinTable({ table, eid, label, tinted = true, onFiling, pending }: { table: Table; eid: string; label: string; tinted?: boolean; onFiling?: (i: number) => void; pending?: boolean }) {
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [note, setNote] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  // An open note closes on Esc and on a press outside it (its dot toggles it).
  useOverlay(() => setNote(null), note !== null);
  useEffect(() => {
    if (note === null) return;
    const away = (event: PointerEvent) => {
      if (!(event.target as Element).closest(".fn-note, .fn-restated")) setNote(null);
    };
    document.addEventListener("pointerdown", away, { capture: true });
    return () => document.removeEventListener("pointerdown", away, { capture: true });
  }, [note]);
  // A table opens on its latest periods, the earlier ones scrolled off to the left.
  const opened = useRef<Table | null>(null);
  useLayoutEffect(() => {
    if (opened.current === table || !box.current) return;
    opened.current = table;
    box.current.scrollLeft = box.current.scrollWidth;
  });
  const cols = table.periods.length + (table.last ? 1 : 0);
  const row = (line: Line, depth: number): ReactNode => {
    if (line.group)
      return (
        <div key={line.name} className="fn-tr fn-group" role="row">
          <span className="fn-th" role="rowheader">
            {line.name}
          </span>
          {Array.from({ length: cols }, (_, i) => (
            <span key={i} role="cell" />
          ))}
        </div>
      );
    const lit = tinted && line.color !== undefined;
    const yoy = line.growth ?? null;
    const opened = open.has(line.name);
    return (
      <Fragment key={line.name}>
        <div className="fn-tr" role="row" data-lit={lit || undefined} data-grow={yoy ? true : undefined} style={lit ? { ["--bar" as string]: hue(line.color!) } : undefined}>
          <span className="fn-th" role="rowheader" style={{ paddingLeft: 16 + depth * 16 }}>
            {line.children ? (
              <button
                type="button"
                className="fn-open"
                aria-expanded={opened}
                onClick={() => setOpen((was) => new Set(was.has(line.name) ? [...was].filter((one) => one !== line.name) : [...was, line.name]))}
              >
                {opened ? <ChevronDown size={14} strokeWidth={1.75} /> : <ChevronRight size={14} strokeWidth={1.75} />}
                <span className="fn-name">{line.name}</span>
              </button>
            ) : (
              <span className="fn-name">{line.name}</span>
            )}
            {yoy && <em>YoY growth</em>}
          </span>
          {Array.from({ length: cols }, (_, i) => {
            const was = line.restated?.[i];
            const key = `${line.name}|${table.periods[i] ?? table.last}`;
            return (
              <span key={i} className="fn-td" role="cell">
                <span className="fn-cell">
                  {was && (
                    <button type="button" className="fn-restated" aria-label={`Restated: ${line.name} ${table.periods[i] ?? table.last}`} aria-expanded={note === key} onClick={() => setNote(note === key ? null : key)} />
                  )}
                  <Cell v={line.values[i] ?? null} line={line} provider={line.providers?.[i] ?? null} />
                </span>
                {yoy && i < table.periods.length && <em className={yoy[i] === null ? undefined : yoy[i]! >= 0 ? "fn-up" : "fn-down"}>{signedPct(yoy[i] ?? null)}</em>}
                {was && note === key && <Note restated={was} unit={line.unit} />}
              </span>
            );
          })}
        </div>
        {opened && line.children?.map((child) => row(child, depth + 1))}
      </Fragment>
    );
  };
  return (
    <div ref={box} className="fn-table" role="table" tabIndex={0} aria-label={label} data-eid={eid} data-pending={pending || undefined} style={{ ["--cols" as string]: cols }}>
      <div className="fn-tr fn-thead" role="row">
        <span className="fn-th" role="columnheader">
          <span>Metrics</span>
          <span>{pending ? null : `Currency: ${table.currency ?? "USD"}`}</span>
        </span>
        {table.periods.map((period, i) => (
          <span key={period} className="fn-td" role="columnheader">
            <span>
              {onFiling && table.accessions?.[i] && (
                <button type="button" className="fn-doc" aria-label={`${period} filing`} data-eid="financials.filing" onClick={() => onFiling(i)}>
                  <FileText size={14} strokeWidth={1.75} />
                </button>
              )}
              {period}
            </span>
            {table.ends && <em>{table.ends[i]}</em>}
          </span>
        ))}
        {table.last && (
          <span className="fn-td" role="columnheader">
            {table.last}
          </span>
        )}
      </div>
      {table.lines.map((line) => row(line, 0))}
    </div>
  );
}

function Block({ title, period, onPeriod, eid, pending, children }: { title: string; period?: Period; onPeriod?: (period: Period) => void; eid: string; pending?: boolean; children: ReactNode }) {
  return (
    <Card className="fn-block" data-eid={eid} data-pending={pending || undefined}>
      <div className="fn-block-head">
        <h3>{title}</h3>
        {period && onPeriod && <PeriodPick period={period} onPeriod={onPeriod} eid={`${eid}.period`} />}
      </div>
      {children}
    </Card>
  );
}

/** The Overview's section head: its title, Statements' door, and its line. */
const OverviewHead = ({ onTab }: { onTab: (tab: Tab) => void }) => (
  <>
    <button type="button" className="fn-section-title" onClick={() => onTab("Statements")}>
      Growth and Profitability <ChevronRight size={18} strokeWidth={1.75} />
    </button>
    <p>Company's recent performance and margins</p>
  </>
);

/** The Overview's frame while its income statement is read: the section and both cards, each its plot's height, empty. */
function OverviewFrame({ onTab }: { onTab: (tab: Tab) => void }) {
  return (
    <section className="fn-section">
      <OverviewHead onTab={onTab} />
      <div className="fn-cards">
        <Block title="Performance" eid="financials.performance" pending>
          <div className="fn-plot-empty" />
        </Block>
        <Block title="Revenue to profit conversion" eid="financials.conversion" pending>
          <div className="fn-plot-empty" />
        </Block>
      </div>
    </section>
  );
}

/** Growth and Profitability off the served income statement: its performance bars and the revenue-to-profit waterfall. */
function Overview({ income, onTab }: { income: Pair; onTab: (tab: Tab) => void }) {
  const [perf, setPerf] = usePeriod();
  const [flow, setFlow] = usePeriod();
  const last = income[flow];
  const at = last.periods.length - 1;
  const value = (name: string) => last.lines.find((one) => one.name === name)?.values[at] ?? null;
  return (
    <section className="fn-section">
      <OverviewHead onTab={onTab} />
      <div className="fn-cards">
        <Block title="Performance" period={perf} onPeriod={setPerf} eid="financials.performance">
          <Chart periods={income[perf].periods} shown={5} series={performance(income[perf])} />
        </Block>
        <Block title="Revenue to profit conversion" period={flow} onPeriod={setFlow} eid="financials.conversion">
          <Waterfall
            steps={(
              [
                ["Revenue", "Total revenue", true],
                ["COGS", "Cost of goods sold", false],
                ["Gross profit", "Gross profit", true],
                ["Op expenses", "Operating expenses (excl. COGS)", false],
                ["Op income", "Operating income", true],
                ["Non-Op income/ expenses", "Non-operating income (total)", false],
                ["Taxes & Other", "Taxes", false],
                ["Net income", "Net income", true],
              ] as const
            ).flatMap(([name, line, total]) => {
              const v = value(line);
              return v === null ? [] : [{ name, value: v, ...(total ? { total: true as const } : {}) }];
            })}
          />
        </Block>
      </div>
    </section>
  );
}

const STATEMENTS = [
  ["income", "Income statement", "The income statement"],
  ["balance", "Balance sheet", "The balance sheet"],
  ["cash_flow", "Cash flow", "The cash flow statement"],
] as const;
export type Statement = (typeof STATEMENTS)[number][0];

/** The fundamentals kind a tab reads; none for the tabs nothing is read for. */
const kindOf = (tab: Tab, statement: Statement): string | null => (tab === "Overview" ? "income" : tab === "Statements" ? statement : tab === "Statistics" ? "ratios" : null);

/** The filing that reported a period (`date` its end), in the right drawer: of the period's 10-K and 10-Q filings, the
 *  one `accession` names (a derived Q4 names its 10-K), else the first. */
function PeriodFiling({ item, date, accession, onClose }: { item: string; date: string; accession: string; onClose: () => void }) {
  const answer = useRows("filings", `${symbolsWord(item)}&period=${date}&forms=10-K,10-Q`);
  const filings = rowsOf<Filing>(answer.data);
  const filing = filings.find((one) => one.accession === accession) ?? filings[0];
  if (filing) return <Viewer filing={filing} onClose={onClose} drawer />;
  if (answer.pending) return null;
  return (
    <Overlay label="Filing" drawer closeEid="financials.filing.close" onClose={onClose}>
      <div className="fl-col">
        <Unserved label="This period's filing" product="filings" error={answer.error} />
      </div>
    </Overlay>
  );
}

const FIRST_NEEDS = "As first reported needs SEC EDGAR's vintages";

function Statements({ answer, statement, onStatement, item }: { answer: Answer; statement: Statement; onStatement: (one: Statement) => void; item: string }) {
  const [period, setPeriod] = usePeriod();
  const [basis, setBasis] = useState<Basis>("latest");
  const [filing, setFiling] = useState<{ date: string; accession: string } | null>(null);
  const pair = useMemo(() => statementOf(answer.data, statement, basis), [answer.data, statement, basis]);
  const table = pair?.[period];
  const subrow = (
    <Tabs.Root className="fn-subrow" value={statement} onValueChange={(next: Statement) => onStatement(next)}>
      <Tabs.List className="fn-pills" aria-label="Statement" activateOnFocus>
        {STATEMENTS.map(([id, label]) => (
          <Tabs.Tab key={id} value={id} className="fn-pill" data-eid={`financials.statement.${id}`}>
            {label}
          </Tabs.Tab>
        ))}
      </Tabs.List>
      <span className="fn-subacts">
        <Flip
          faces={[
            { id: "latest", label: "Latest" },
            { id: "first", label: "As first reported" },
          ]}
          value={basis}
          onValueChange={setBasis}
          eid="financials.basis"
          disabled={pair?.vintaged ? undefined : FIRST_NEEDS}
        />
        <PeriodPick period={period} onPeriod={setPeriod} eid="financials.statement.period" />
      </span>
    </Tabs.Root>
  );
  // The pills stay while another statement's read is in flight.
  if (answer.pending) return subrow;
  if (!table)
    return (
      <>
        {subrow}
        <Empty item={item} label={STATEMENTS.find(([id]) => id === statement)![2]} product="fundamentals" kind={statement} error={answer.error} eid="financials.unserved" />
      </>
    );
  return (
    <>
      <Card className="fn-chart-card">
        <Chart key={`${statement}${period}`} periods={table.periods} series={chartOf(table)} eid="financials.chart" />
      </Card>
      {subrow}
      <FinTable key={statement} table={table} eid={`financials.table.${statement}`} label={STATEMENTS.find(([id]) => id === statement)![1]} onFiling={(i) => setFiling({ date: table.dates![i]!, accession: table.accessions![i]! })} />
      {filing && <PeriodFiling key={filing.date} item={item} date={filing.date} accession={filing.accession} onClose={() => setFiling(null)} />}
    </>
  );
}

/** Statistics: the kernel's ratios in one `Current` column under their groups, untinted. */
function Statistics({ item, answer }: { item: string; answer: Answer }) {
  const table = useMemo(() => statisticsOf(answer.data), [answer.data]);
  if (!table) return <Empty item={item} label="Statistics" product="fundamentals" kind="ratios" error={answer.error} eid="financials.unserved" />;
  return <FinTable table={table} eid="financials.table.statistics" label="Statistics" tinted={false} />;
}

/** The Overview's cards off the income statement. */
function OverviewOf({ item, answer, onTab }: { item: string; answer: Answer; onTab: (tab: Tab) => void }) {
  const income = useMemo(() => statementOf(answer.data, "income"), [answer.data]);
  if (!income) return <Empty item={item} label="Financials" product="fundamentals" kind="income" error={answer.error} eid="financials.unserved" />;
  return <Overview income={income} onTab={onTab} />;
}

/** One tab's content over the answer to its `kindOf` read: what the kernel served, else the empty state. */
export function Body({ item, answer, tab, statement, onStatement, onTab }: { item: string; answer: Answer; tab: Tab; statement: Statement; onStatement: (one: Statement) => void; onTab: (tab: Tab) => void }) {
  if (tab === "Statements") return <Statements answer={answer} statement={statement} onStatement={onStatement} item={item} />;
  if (tab === "Executives") return <Executives item={item} />;
  if (answer.pending && tab === "Overview") return <OverviewFrame onTab={onTab} />;
  if (answer.pending && tab === "Statistics") return <FinTable table={{ periods: [], last: "Current", lines: [] }} eid="financials.table.statistics" label="Statistics" tinted={false} pending />;
  if (answer.pending) return null;
  if (tab === "Overview") return <OverviewOf item={item} answer={answer} onTab={onTab} />;
  if (tab === "Statistics") return <Statistics item={item} answer={answer} />;
  if (tab === "Dividends") return <Unserved label={tab} eid="financials.unserved" />;
  return <Empty item={item} label={tab} eid="financials.unserved" />;
}

export function FinancialsPane({ chart }: PaneProps) {
  const { picked, setPicked, symbol: chartItem, pending } = usePaneSubject(financialsSubject, chart);
  const [fallbackTab, setFallbackTab] = useState<Tab>("Overview");
  const stock = chartItem !== null && chartItem.startsWith("equity:");
  const item = picked?.item ?? (stock ? chartItem : null);
  const tab = picked?.tab ?? fallbackTab;
  const onTab = (next: Tab) => {
    if (picked) setPicked({ item: picked.item, tab: next });
    else setFallbackTab(next);
  };
  if (!picked && chart && pending) return <div className="fn-page gpage" data-eid="financials.page" />;
  if (!item) {
    return (
      <div className="fn-page gpage" data-eid="financials.page" role="region" aria-label="Financials">
        <PageHead name="Financials" word="Stocks only" />
        <div className="fn-body">
          <Unserved label="Financials" product="fundamentals" cls={chartItem ? classOf(chartItem) : undefined} kind="income" eid="financials.unserved" />
        </div>
      </div>
    );
  }
  return <Financials item={item} tab={tab} onTab={onTab} />;
}

export default function Financials({ item, tab, onTab }: { item: string; tab: Tab; onTab?: (next: Tab) => void }) {
  const symbol = textOf(item);
  const [statement, setStatement] = useState<Statement>("income");
  const kind = kindOf(tab, statement);
  const answer = useProduct<unknown>("fundamentals", kind && asked(item, kind));
  const pay = useRows("executive_comp", tab === "Executives" ? symbolsWord(item) : null);
  const name = useProduct<DetailsRow | null>("details", symbolsWord(item)).data?.name ?? symbol;
  const pickTab = onTab ?? ((next: Tab) => showFinancials(item, next));
  const bodyScroll = useScrollRegion(`${symbol} ${tab.toLowerCase()}`);
  return (
    <div className="fn-page gpage" data-eid="financials.page" role="region" aria-label={`${symbol} financials`}>
      <PageHead symbol={symbol} name={name} word="Financials" />
      <div className="fn-tabs">
        <IconAct label="Search metrics" eid="financials.search" icon={Search} tip="Search metrics: not in Taji yet" disabled />
        <Tabs.Root value={tab} onValueChange={(next) => pickTab(next as Tab)}>
          <TabBar
            tabs={TABS.map((one) => ({ value: one, name: one, eid: `financials.tab.${one.toLowerCase()}` }))}
            value={tab}
            label="Financials"
            eid="financials.tabs"
          />
        </Tabs.Root>
        <IconAct className="fn-share" label="Share" eid="financials.share" icon={Share} tip="Share: Taji hosts no page to share" disabled />
      </div>
      <div className="fn-body" key={tab} {...bodyScroll}>
        <Body item={item} answer={answer} tab={tab} statement={statement} onStatement={setStatement} onTab={pickTab} />
      </div>
      {tab === "Executives" ? (
        <Foot eid="financials.source" product="executive_comp" item={item} answer={pay.data} />
      ) : (
        <Foot eid="financials.source" product="fundamentals" item={item} answer={answer.data as RowsBody | undefined} />
      )}
    </div>
  );
}
