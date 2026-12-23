// The Financials pane (the toolbar's Financials, the details' sections menu and More financials open it): a
// symbol's statements (a period's filing in a right drawer, Latest or As first reported), statistics, dividends,
// earnings and its calls, what analysts expect, segments and executives' pay; a fund's holdings and dividends.
import { Tabs } from "@base-ui/react/tabs";
import { ChevronRight, Search, Share } from "lucide-react";
import { useMemo, useState } from "react";
import { providersOf, rowsOf, type Filing } from "@taji/kit/filings/rows";
import { Overlay, Viewer } from "./filings/Viewer";
import { classOf, symbolsWord, textOf } from "@taji/kit/state/item";
import { Unserved, useProduct, useProductEach, useRows, type DetailsRow, type PaneProps, type Product, type RowsBody } from "@taji/plugin";
import { openPane } from "@taji/plugin/window";
import Flip from "@taji/kit/ui/Flip";
import Card from "@taji/kit/ui/Card";
import TabBar from "@taji/kit/ui/TabBar";
import PageHead from "@taji/kit/ui/PageHead";
import { Chart, type Series, Waterfall } from "@taji/kit/financials/Chart";
import Dividends, { aheadAsk, paidAsk } from "./Dividends";
import Earnings, { reportsAsk } from "./Earnings";
import Empty from "./Empty";
import Executives from "./Executives";
import Foot from "./Foot";
import Forecast, { analystAsk, ratingsAsk } from "./Forecast";
import Holdings, { holdingsAsk, holdingsBy } from "./Holdings";
import { Block, FinTable, PeriodPick, type Period } from "./parts";
import "./financials.css";
import { statementOf, statisticsOf, type Basis, type Pair, type Table } from "@taji/kit/financials/rows";
import IconAct from "@taji/kit/ui/IconAct";
import { useScrollRegion } from "@taji/kit/ui/scrollRegion";
import { FUND_TABS, TABS, type Tab } from "@taji/kit/financials/rows";
import { isFund } from "@taji/kit/advanced/rows";
import { subjectStore, usePaneSubject } from "./subject";

const financialsSubject = subjectStore<{ item: string; tab: Tab }>(() => openPane("financials"));

/** The Financials on the equity `item` at `tab`; an item opens/focuses the pane. */
export function showFinancials(item: string | null, tab: Tab = "Overview"): void {
  financialsSubject.show(item ? { item, tab } : null);
}

const asked = (item: string, kind: string) => `${symbolsWord(item)}&kind=${kind}`;

/** One `get/fundamentals` kind's read; `error` the refusal where it was refused. */
export type Answer = { data: unknown; pending: boolean; error: Error | null };

/** `item`'s income statement off `get/fundamentals` (null reads none); `error` the refusal where it was refused. */
export type Read = { income: Pair | null; pending: boolean; error: Error | null };

export function useFinancials(item: string | null): Read {
  const answer = useProduct<unknown>("fundamentals", item && asked(item, "income"));
  const income = useMemo(() => statementOf(answer.data, "income"), [answer.data]);
  return { income, pending: answer.pending, error: answer.error };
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
  const [filing, setFiling] = useState<{ item: string; date: string; accession: string } | null>(null);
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
        <Chart key={`${item}${statement}${period}`} periods={table.periods} series={chartOf(table)} eid="financials.chart" />
      </Card>
      {subrow}
      <FinTable key={statement} table={table} eid={`financials.table.${statement}`} label={STATEMENTS.find(([id]) => id === statement)![1]} onFiling={(i) => setFiling({ item, date: table.dates![i]!, accession: table.accessions![i]! })} />
      {filing?.item === item && <PeriodFiling key={filing.date} item={item} date={filing.date} accession={filing.accession} onClose={() => setFiling(null)} />}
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
export function Body({ item, chart = null, answer, tab, statement, onStatement, onTab }: { item: string; chart?: string | null; answer: Answer; tab: Tab; statement: Statement; onStatement: (one: Statement) => void; onTab: (tab: Tab) => void }) {
  if (tab === "Statements") return <Statements answer={answer} statement={statement} onStatement={onStatement} item={item} />;
  if (tab === "Dividends") return <Dividends key={item} item={item} />;
  if (tab === "Earnings") return <Earnings key={item} item={item} />;
  if (tab === "Forecast") return <Forecast item={item} />;
  if (tab === "Holdings") return <Holdings item={item} chart={chart} />;
  if (tab === "Executives") return <Executives item={item} />;
  if (answer.pending && tab === "Overview") return <OverviewFrame onTab={onTab} />;
  if (answer.pending && tab === "Statistics") return <FinTable table={{ periods: [], last: "Current", lines: [] }} eid="financials.table.statistics" label="Statistics" tinted={false} pending />;
  if (answer.pending) return null;
  if (tab === "Overview") return <OverviewOf item={item} answer={answer} onTab={onTab} />;
  if (tab === "Statistics") return <Statistics item={item} answer={answer} />;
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
  return <Financials item={item} chart={chart} tab={tab} onTab={onTab} />;
}

/** The reads a tab draws, whose providers its foot names together; `kind` its statements' (`kindOf`). */
function readsOf(tab: Tab, kind: string | null, item: string): { product: Product; query: string }[] {
  const symbols = symbolsWord(item);
  if (kind) return [{ product: "fundamentals", query: asked(item, kind) }];
  if (tab === "Holdings") return [{ product: "constituents", query: holdingsAsk(item) }];
  if (tab === "Dividends") return [paidAsk(item), aheadAsk(item)].map((query) => ({ product: "corporate_actions", query }));
  if (tab === "Earnings") return [{ product: "earnings", query: reportsAsk(item) }, { product: "transcripts", query: symbols }];
  if (tab === "Forecast") return [{ product: "estimates", query: symbols }, { product: "ratings", query: ratingsAsk(item) }, { product: "fundamentals", query: analystAsk(item) }];
  if (tab === "Executives") return [{ product: "executive_comp", query: symbols }];
  return [];
}

/** `wanted` is the tab asked for: one the symbol lacks, a fund's Statements or a company's Holdings, shows its first. */
export default function Financials({ item, chart = null, tab: wanted, onTab }: { item: string; chart?: string | null; tab: Tab; onTab?: (next: Tab) => void }) {
  const symbol = textOf(item);
  const about = useProduct<DetailsRow | null>("details", symbolsWord(item)).data;
  const tabs: readonly Tab[] = isFund(about?.kind) ? FUND_TABS : TABS;
  const tab = tabs.includes(wanted) ? wanted : tabs[0]!;
  const [statement, setStatement] = useState<Statement>("income");
  const kind = kindOf(tab, statement);
  const answer = useProduct<unknown>("fundamentals", kind && asked(item, kind));
  const reads = readsOf(tab, kind, item);
  const served = useProductEach<RowsBody>(reads)
    .map(({ data }, i) => ({ product: reads[i]!.product, by: providersOf(tab === "Holdings" ? holdingsBy(data) : data) }))
    .filter(({ by }) => by.length);
  const name = about?.name ?? symbol;
  const pickTab = onTab ?? ((next: Tab) => showFinancials(item, next));
  const bodyScroll = useScrollRegion(`${symbol} ${tab.toLowerCase()}`);
  return (
    <div className="fn-page gpage" data-eid="financials.page" role="region" aria-label={`${symbol} financials`}>
      <PageHead symbol={symbol} name={name} word="Financials" />
      <div className="fn-tabs">
        <IconAct label="Search metrics" eid="financials.search" icon={Search} tip="Search metrics: not in Taji yet" disabled />
        <Tabs.Root value={tab} onValueChange={(next) => pickTab(next as Tab)}>
          <TabBar
            tabs={tabs.map((one) => ({ value: one, name: one, eid: `financials.tab.${one.toLowerCase()}` }))}
            value={tab}
            label="Financials"
            eid="financials.tabs"
          />
        </Tabs.Root>
        <IconAct className="fn-share" label="Share" eid="financials.share" icon={Share} tip="Share: Taji hosts no page to share" disabled />
      </div>
      <div className="fn-body" key={tab} {...bodyScroll}>
        <Body item={item} chart={chart} answer={answer} tab={tab} statement={statement} onStatement={setStatement} onTab={pickTab} />
      </div>
      <Foot eid="financials.source" product={served[0]?.product ?? "fundamentals"} item={item} by={served.flatMap(({ by }) => by)} />
    </div>
  );
}
