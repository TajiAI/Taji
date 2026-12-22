// Insider trades (Forms 3, 4 and 5) off `get/insider_trades`: a symbol's insiders (head figures and quarterly net bars
// off the answer's `summary`, the trades), one insider's trades across every company they file for, and the market's
// latest insider buys. Every figure is a kernel field; the window only places it.
import { FileText, Users } from "lucide-react";
import { useState } from "react";
import { Chart, figure } from "@taji/kit/financials/Chart";
import { signedPct } from "@taji/kit/financials/rows";
import { detailsQuery } from "../news/NewsPage";
import { itemOf, symbolsWord } from "@taji/kit/state/item";
import { useProduct, useRows, type DetailsRow, type RowsBody } from "@taji/plugin";
import Table, { type Columns } from "@taji/kit/table/Table";
import Logo from "@taji/kit/ui/Logo";
import { dayWords } from "@taji/kit/filings/rows";
import { Figure, Page, Pills, Rows, showFilings } from "./shell";
import { Dropdown } from "@taji/kit/ui/Select";
import Switch from "@taji/kit/ui/Switch";
import type { TradeKind, Trade } from "@taji/kit/filings/rows";
import Act from "@taji/kit/ui/Act";

type Quarter = { quarter: string; buys: string; sells: string; net_shares: string; net_value: string; buyers: number; sellers: number };
/** A symbol's figures beside its rows (the answer's `summary`): open-market nets, the year's buyers and sellers, the
 *  last eight quarters oldest first. */
type Summary = { net_value_3m: string; net_value_6m: string; net_value_12m: string; buyers_12m: number; sellers_12m: number; cluster_buyers: number; quarters: Quarter[] };

/** The one part's summary (keyed by its symbol). */
const summaryOf = (answer: RowsBody | undefined) => Object.values(answer?.summary ?? {})[0] as Summary | undefined;
/** `2026Q3` as `Q3 '26`. */
const quarterWords = (quarter: string) => `${quarter.slice(4)} '${quarter.slice(2, 4)}`;

const num = (v: string | null | undefined) => (v === null || v === undefined ? null : Number(v));
const tone = (v: number | null) => (v === null || v === 0 ? undefined : v > 0 ? "up" : "down");
const signed = (v: number | null, unit: "money" | "count" = "money") => (v === null ? "—" : `${v > 0 ? "+" : ""}${figure(v, unit)}`);
const KIND_WORD: Record<TradeKind, string> = { buy: "Buy", sell: "Sell", award: "Award", exercise: "Exercise", tax: "Tax", gift: "Gift", other: "Other" };

const Kind = ({ kind }: { kind: TradeKind | null }) => (
  <span className="fl-kind" data-kind={kind ?? undefined}>
    {kind ? KIND_WORD[kind] : "—"}
  </span>
);
const Signed = ({ v, unit = "money" }: { v: string | null; unit?: "money" | "count" }) => <span data-tone={tone(num(v))}>{signed(num(v), unit)}</span>;
const Pct = ({ v }: { v: string | null }) => <span data-tone={tone(num(v))}>{signedPct(num(v))}</span>;

const Who = ({ row }: { row: Trade }) => (
  <span className="fl-who">
    {row.insider_cik ? (
      <button type="button" className="fl-name" onClick={() => showFilings({ page: "insider", cik: row.insider_cik!, name: row.insider_name })}>
        {row.insider_name}
      </button>
    ) : (
      row.insider_name
    )}
    {row.insider_role && <span className="t3">{row.insider_role}</span>}
  </span>
);

const common: Columns<Trade> = [
  { id: "date", header: "Date", cell: ({ row }) => (row.original.date ? dayWords(row.original.date) : "—"), meta: { width: "128px" } },
  { id: "kind", header: "Kind", cell: ({ row }) => <Kind kind={row.original.kind} />, meta: { width: "84px" } },
  { id: "shares", header: "Shares", cell: ({ row }) => <Signed v={row.original.shares} unit="count" />, meta: { width: "96px", n: true } },
  { id: "price", header: "Price", cell: ({ row }) => (row.original.price === null ? "—" : Number(row.original.price).toFixed(2)), meta: { width: "80px", n: true } },
  { id: "value", header: "Value", cell: ({ row }) => <Signed v={row.original.value} />, meta: { width: "100px", n: true } },
];
const filing: Columns<Trade>[number] = {
  id: "filing",
  header: "Filing",
  cell: ({ row }) =>
    row.original.url && (
      <a className="fl-link" href={row.original.url} target="_blank" rel="noreferrer" onClick={(event) => event.stopPropagation()}>
        <FileText size={14} strokeWidth={1.75} />
        Form {row.original.form}
      </a>
    ),
  meta: { width: "104px" },
};
const tail: Columns<Trade> = [
  { id: "change", header: "Holdings change", cell: ({ row }) => <Pct v={row.original.pct_holdings_change} />, meta: { width: "150px", n: true } },
  { id: "owned", header: "Owned after", cell: ({ row }) => figure(num(row.original.owned_after), "count"), meta: { width: "124px", n: true } },
  { id: "since", header: "Return since", cell: ({ row }) => <Pct v={row.original.return_since} />, meta: { width: "128px", n: true } },
  {
    id: "plan",
    header: "Plan",
    cell: ({ row }) =>
      row.original.plan_10b5_1 && (
        <span className="fl-chip" data-tip="Traded under a Rule 10b5-1 plan set in advance">
          10b5-1
        </span>
      ),
    meta: { width: "84px" },
  },
  filing,
];

/** A row's company: its logo and the form's issuer name over its symbol, the symbol else the issuer's CIK where the
 *  form names neither. */
const Company = ({ row, under }: { row: Trade; under?: string | null }) => {
  const caption = [row.issuer_name && row.symbol, under].filter(Boolean).join(" · ");
  return (
    <span className="fl-company">
      {row.symbol && <Logo symbol={row.symbol} cls="equity" size={18} />}
      <span className="fl-who">
        {row.issuer_name ?? row.symbol ?? `CIK ${row.issuer_cik}`}
        {caption && <span className="t3">{caption}</span>}
      </span>
    </span>
  );
};

const SYMBOL_COLUMNS: Columns<Trade> = [{ id: "insider", header: "Insider", cell: ({ row }) => <Who row={row.original} />, meta: { width: "210px" } }, ...common, ...tail];
const PERSON_COLUMNS: Columns<Trade> = [{ id: "company", header: "Company", cell: ({ row }) => <Company row={row.original} under={row.original.insider_role} />, meta: { width: "280px" } }, ...common, ...tail];
const FEED_COLUMNS: Columns<Trade> = [
  { id: "company", header: "Company", cell: ({ row }) => <Company row={row.original} />, meta: { width: "220px" } },
  { id: "insider", header: "Insider", cell: ({ row }) => <Who row={row.original} />, meta: { width: "220px" } },
  ...common,
  {
    id: "cluster",
    header: "Cluster",
    cell: ({ row }) =>
      row.original.cluster && (
        <span className="fl-badge fl-cluster" data-tip="Three or more insiders bought on the open market within 30 days">
          <Users size={12} strokeWidth={1.75} />
          Cluster
        </span>
      ),
    meta: { width: "110px" },
  },
  filing,
];

/** The trades' picks, each its `kinds` words. */
const KINDS = [
  ["buy,sell", "Open-market"],
  ["", "All"],
  ["award,exercise", "Awards & exercises"],
  ["tax,gift", "Tax & gifts"],
] as const;
/** The role picks, each its `roles` word. */
const ROLES = [
  ["", "All roles"],
  ["officer", "Officers"],
  ["director", "Directors"],
  ["ten_percent", "10% owners"],
] as const;
type Role = (typeof ROLES)[number][0];

function RolePick({ role, onRole }: { role: Role; onRole: (role: Role) => void }) {
  return <Dropdown<Role> eid="insiders.role" label="Role" value={role} options={ROLES.map(([id, label]) => ({ value: id, label }))} onValueChange={onRole} />;
}

const rowKey = (row: Trade) => `${row.accession}:${row.line}`;

export function InsidersPage({ symbol }: { symbol: string }) {
  const name = useProduct<DetailsRow | null>("details", detailsQuery(symbol)).data?.name ?? symbol;
  const [kinds, setKinds] = useState<(typeof KINDS)[number][0]>("buy,sell");
  const [role, setRole] = useState<Role>("");
  const trades = useRows("insider_trades", `${symbolsWord(itemOf("equity", symbol))}${kinds && `&kinds=${kinds}`}${role && `&roles=${role}`}`);
  const summary = summaryOf(trades.data);
  return (
    <Page
      eid="insiders.page"
      label={`${symbol} insider trades`}
      symbol={symbol}
      name={name}
      word="Insider trades"
      of={{ product: "insider_trades", data: trades.data }}
      acts={
        <Act eid="insiders-feed" onClick={() => showFilings({ page: "insiders-feed" })}>
          All companies
        </Act>
      }
    >
      {summary && (
        <div className="fl-figs" data-eid="insiders.figures">
          {(
            [
              [3, summary.net_value_3m],
              [6, summary.net_value_6m],
              [12, summary.net_value_12m],
            ] as const
          ).map(([months, v]) => (
            <Figure key={months} label={`Net value, ${months} months`} tone={tone(num(v))}>
              {signed(num(v))}
            </Figure>
          ))}
          <Figure label="Buyers vs sellers, 12 months">
            {summary.buyers_12m} <span className="fl-vs">vs</span> {summary.sellers_12m}
          </Figure>
          {summary.cluster_buyers > 0 && (
            <span className="fl-badge" data-eid="insiders.cluster" data-tip="Three or more insiders bought on the open market within 30 days">
              <Users size={14} strokeWidth={1.75} />
              Cluster buy by {summary.cluster_buyers} insiders in the last 30 days
            </span>
          )}
        </div>
      )}
      {summary && summary.quarters.length > 0 && (
        <section className="fl-block">
          <h3>Net open-market value by quarter</h3>
          <Chart periods={summary.quarters.map((one) => quarterWords(one.quarter))} shown={8} series={[{ name: "Net value", color: 0, signed: true, values: summary.quarters.map((one) => num(one.net_value)) }]} eid="insiders.bars" />
        </section>
      )}
      <div className="fl-filters">
        <Pills picks={KINDS} value={kinds} onPick={setKinds} label="Transactions" />
        <RolePick role={role} onRole={setRole} />
      </div>
      <Rows<Trade> answer={trades} label="Insider trades" product="insider_trades" none={`No ${symbol} insider trades of these kinds in the last year.`} head={<Table columns={SYMBOL_COLUMNS} rows={[]} rowKey={rowKey} empty={null} label="Insider trades" />}>
        {(rows) => <Table columns={SYMBOL_COLUMNS} rows={rows} rowKey={rowKey} empty={null} label="Insider trades" />}
      </Rows>
    </Page>
  );
}

/** One insider's trades in every company they file for. */
export function InsiderPage({ cik, name }: { cik: string; name: string }) {
  const trades = useRows("insider_trades", `class=equity&insider=${encodeURIComponent(cik)}`);
  return (
    <Page eid="insider.page" label={`${name} insider trades`} name={name} word="Insider trades in every company" of={{ product: "insider_trades", data: trades.data }}>
      <Rows<Trade> answer={trades} label="Insider trades" product="insider_trades" none={`No trades filed by ${name}.`} head={<Table columns={PERSON_COLUMNS} rows={[]} rowKey={rowKey} empty={null} label="Insider trades" />}>
        {(rows) => <Table columns={PERSON_COLUMNS} rows={rows} rowKey={rowKey} empty={null} label="Insider trades" />}
      </Rows>
    </Page>
  );
}

/** The feed's minimums, each its `min_value` word. */
const MINIMUMS = [
  ["", "Any value"],
  ["100000", "100 K+"],
  ["1000000", "1 M+"],
] as const;

/** The latest insider buys in every company. */
export function InsidersFeed() {
  const [min, setMin] = useState<(typeof MINIMUMS)[number][0]>("100000");
  const [role, setRole] = useState<Role>("");
  const [open, setOpen] = useState(true);
  const trades = useRows("insider_trades", `class=equity&kinds=${open ? "buy" : "buy,exercise"}${min && `&min_value=${min}`}${role && `&roles=${role}`}`);
  return (
    <Page eid="insiders.feed" label="Latest insider buys" name="Insider buys" word="Every company" of={{ product: "insider_trades", data: trades.data }}>
      <p className="fl-purpose">The latest insider buys filed on Form 4, newest first.</p>
      <div className="fl-filters">
        <div className="fl-filter-row">
          <Pills picks={MINIMUMS} value={min} onPick={setMin} label="Minimum value" />
          <Switch on={open} label="Open-market only" caption eid="insiders.feed.open" onValueChange={setOpen} />
        </div>
        <RolePick role={role} onRole={setRole} />
      </div>
      <Rows<Trade> answer={trades} label="Insider trades" product="insider_trades" none="No insider buys in the latest filings match." head={<Table columns={FEED_COLUMNS} rows={[]} rowKey={rowKey} empty={null} label="Insider trades" />}>
        {(rows) => <Table columns={FEED_COLUMNS} rows={rows} rowKey={rowKey} empty={null} label="Insider trades" />}
      </Rows>
    </Page>
  );
}
