// Fund holdings (13F) off `get/holdings`: a symbol's institutions (ownership by quarter, this quarter's moves, the
// holders), one fund's portfolio, and the funds directory. Every figure is a kernel field; the window selects and places.
import { useState } from "react";
import { Chart, figure } from "@taji/kit/financials/Chart";
import { signedPct } from "@taji/kit/financials/rows";
import { detailsQuery } from "../news/NewsPage";
import { itemOf, symbolsWord } from "@taji/kit/state/item";
import { Unserved, useProduct, useRows, type DetailsRow } from "@taji/plugin";
import Table, { type Columns } from "@taji/kit/table/Table";
import Logo from "@taji/kit/ui/Logo";
import { dayWords, rowsOf, summaryOf } from "@taji/kit/filings/rows";
import { Figure, Page, Pills, Rows, showFilings } from "./shell";
import Act from "@taji/kit/ui/Act";

type Status = "new" | "added" | "reduced" | "unchanged" | "sold_out";
/** A `get/holdings` row, `taji_brokerage::reference` `holdings`: a 13F line, a filer's in a symbol or in its portfolio. */
type Holding = {
  accession: string;
  filer_cik: string;
  filer_name: string | null;
  quarter: string | null;
  filed: string | null;
  symbol: string | null;
  cusip: string;
  issuer: string | null;
  put_call: string | null;
  shares: string | null;
  value: string | null;
  change_shares: string | null;
  change_pct: string | null;
  status: Status | null;
  pct_of_portfolio: string | null;
  pct_of_shares_out: string | null;
};
/** A held quarter of a symbol's `summary.quarters`; the counts null on the first, which has none before it. */
type Quarter = { quarter: string; institutional_pct: string | null; holders: number; new: number | null; added: number | null; reduced: number | null; sold_out: number | null };
type SymbolSummary = { cusip: string | null; quarters: Quarter[]; latest_filed: string | null; published: string | null };
/** A fund's `summary`; a 13F-NT filer's holds its `notice` alone. */
type FundSummary = { value: string; positions: number; top10_pct: string | null; turnover: string | null; sectors: { name: string; pct: string }[]; notice?: { accession: string; form: string; filed: string } };
type Fund = { filer_cik: string; filer_name: string | null; value: string; positions: number; quarter: string };
/** A stock funds moved on balance between the two newest held quarters. */
type Moved = { cusip: string; symbol: string | null; issuer: string | null; net_value: string | null; funds_buying: number; funds_selling: number };

/** The most lines a table draws; the rest are counted under it. */
const SHOWN = 100;

const num = (v: string | null | undefined) => (v === null || v === undefined ? null : Number(v));
const count = (n: number | null) => (n === null ? "—" : n.toLocaleString("en-US"));
/** `Q2 '26` off a quarter's end date. */
const quarterWords = (end: string) => `Q${Math.ceil(Number(end.slice(5, 7)) / 3)} '${end.slice(2, 4)}`;

const STATUS_WORD: Record<Status, string> = { new: "New", added: "Added", reduced: "Reduced", unchanged: "Unchanged", sold_out: "Sold out" };
const StatusWord = ({ status }: { status: Status | null }) =>
  status ? (
    <span className="fl-status" data-status={status}>
      {STATUS_WORD[status]}
    </span>
  ) : (
    <>—</>
  );
const Change = ({ row }: { row: Holding }) => {
  const n = num(row.change_shares);
  if (n === null) return <>—</>;
  return (
    <span data-tone={n > 0 ? "up" : n < 0 ? "down" : undefined}>
      {`${n > 0 ? "+" : ""}${figure(n, "count")}`} {row.change_pct !== null && <span className="t3">{signedPct(num(row.change_pct))}</span>}
    </span>
  );
};

/** A stock by its symbol, opening its holders; with none known, its issuer and CUSIP, unlinked. */
export function Stock({ symbol, name, cusip, open }: { symbol: string | null; name: string | null; cusip: string | null; open: (symbol: string) => void }) {
  if (!symbol)
    return (
      <span className="fl-who">
        {name ?? "—"}
        {cusip && <span className="t3">CUSIP {cusip}</span>}
      </span>
    );
  return (
    <span className="fl-company">
      <Logo symbol={symbol} cls="equity" size={18} />
      <span className="fl-who">
        <button type="button" className="fl-name" onClick={() => open(symbol)}>
          {symbol}
        </button>
        {name && <span className="t3">{name}</span>}
      </span>
    </span>
  );
}

const openFund = (cik: string, name: string | null) => showFilings({ page: "fund", cik, name: name ?? `CIK ${cik}` });
const openHolders = (symbol: string) => showFilings({ page: "holdings", symbol });
const lineKey = (row: Holding) => `${row.filer_cik}/${row.cusip}/${row.put_call ?? ""}`;

const HOLDER_COLUMNS: Columns<Holding> = [
  {
    id: "holder",
    header: "Holder",
    cell: ({ row }) => (
      <span className="fl-who">
        <button type="button" className="fl-name" onClick={() => openFund(row.original.filer_cik, row.original.filer_name)}>
          {row.original.filer_name ?? `CIK ${row.original.filer_cik}`}
        </button>
        {row.original.put_call && <span className="t3">{row.original.put_call}</span>}
      </span>
    ),
  },
  { id: "shares", header: "Shares", cell: ({ row }) => figure(num(row.original.shares), "count"), meta: { width: "110px", n: true } },
  { id: "value", header: "Value", cell: ({ row }) => figure(num(row.original.value)), meta: { width: "110px", n: true } },
  { id: "out", header: "% of shares out", cell: ({ row }) => figure(num(row.original.pct_of_shares_out), "pct"), meta: { width: "150px", n: true } },
  { id: "change", header: "Change", cell: ({ row }) => <Change row={row.original} />, meta: { width: "170px", n: true } },
  { id: "status", header: "Status", cell: ({ row }) => <StatusWord status={row.original.status} />, meta: { width: "110px" } },
];

const PORTFOLIO_COLUMNS: Columns<Holding> = [
  {
    id: "symbol",
    header: "Stock",
    cell: ({ row }) => <Stock symbol={row.original.symbol} name={row.original.issuer} cusip={row.original.cusip} open={openHolders} />,
  },
  { id: "shares", header: "Shares", cell: ({ row }) => figure(num(row.original.shares), "count"), meta: { width: "110px", n: true } },
  { id: "value", header: "Value", cell: ({ row }) => figure(num(row.original.value)), meta: { width: "110px", n: true } },
  { id: "pct", header: "% of portfolio", cell: ({ row }) => figure(num(row.original.pct_of_portfolio), "pct"), meta: { width: "120px", n: true } },
  { id: "change", header: "Change", cell: ({ row }) => <Change row={row.original} />, meta: { width: "170px", n: true } },
  { id: "status", header: "Status", cell: ({ row }) => <StatusWord status={row.original.status} />, meta: { width: "110px" } },
];

/** `rows`' first `SHOWN` in the kernel's order (the largest first), and how many more there are. */
function Capped({ columns, rows, empty }: { columns: Columns<Holding>; rows: Holding[]; empty: string | null }) {
  return (
    <>
      <Table columns={columns} rows={rows.slice(0, SHOWN)} rowKey={lineKey} empty={empty} />
      {rows.length > SHOWN && <p className="fl-note fl-more">The {SHOWN} largest of {rows.length.toLocaleString("en-US")} lines.</p>}
    </>
  );
}

const STATUSES = [
  ["", "All"],
  ["new", "New"],
  ["added", "Added"],
  ["reduced", "Reduced"],
  ["sold_out", "Sold out"],
] as const;

/** SEC's first 13F data sets download on a fresh device's first read. */
const FILLING = "Reading SEC's 13F data sets; on a new device the first read downloads them and takes a few minutes.";

export function HoldingsPage({ symbol }: { symbol: string }) {
  const name = useProduct<DetailsRow | null>("details", detailsQuery(symbol)).data?.name ?? symbol;
  const [status, setStatus] = useState<(typeof STATUSES)[number][0]>("");
  // 10,000 is a page's most and holds every holder of the widest-held stock.
  const holders = useRows("holdings", `${symbolsWord(itemOf("equity", symbol))}&limit=10000`);
  const summary = summaryOf<SymbolSummary>(holders.data, symbol);
  const quarters = summary?.quarters ?? [];
  const now = quarters.at(-1);
  return (
    <Page
      eid="holdings.page"
      label={`${symbol} fund holdings`}
      symbol={symbol}
      name={name}
      word="Fund holdings"
      of={{ product: "holdings", data: holders.data }}
      acts={
        <Act eid="holdings.funds" onClick={() => showFilings({ page: "funds" })}>
          All funds
        </Act>
      }
    >
      {holders.pending && <p className="fl-purpose">{FILLING}</p>}
      {summary && summary.cusip === null && <p className="fl-purpose" data-eid="holdings.no-cusip">13F lines are keyed by CUSIP, and none is known for {symbol}.</p>}
      {now && (
        <>
          <div className="fl-figs" data-eid="holdings.figures">
            <Figure label="Institutional ownership">{figure(num(now.institutional_pct), "pct")}</Figure>
            <Figure label="Holders">{count(now.holders)}</Figure>
            <Figure label="New" tone="up">{count(now.new)}</Figure>
            <Figure label="Added" tone="up">{count(now.added)}</Figure>
            <Figure label="Reduced" tone="down">{count(now.reduced)}</Figure>
            <Figure label="Sold out" tone="down">{count(now.sold_out)}</Figure>
          </div>
          <p className="fl-note" data-eid="holdings.lag">
            13F filed up to 45 days after quarter end: {quarterWords(now.quarter)} holdings at {dayWords(now.quarter)}
            {summary?.latest_filed && `, filings through ${dayWords(summary.latest_filed)}`}
            {summary?.published && `; SEC's latest data set ends ${dayWords(summary.published)}`}.
          </p>
          <section className="fl-block">
            <h3>Institutional ownership and holders by quarter</h3>
            <Chart
              periods={quarters.map((one) => quarterWords(one.quarter))}
              shown={8}
              series={[
                { name: "Holders", color: 1, unit: "count", values: quarters.map((one) => one.holders) },
                { name: "Institutional %", color: 0, unit: "pct", line: true, values: quarters.map((one) => num(one.institutional_pct)) },
              ]}
              eid="holdings.chart"
            />
          </section>
        </>
      )}
      {!holders.pending && summary?.cusip !== null && (
        <>
          <div className="fl-filters">
            <Pills picks={STATUSES} value={status} onPick={setStatus} label="Status" />
          </div>
          <Rows<Holding> answer={holders} label="Fund holdings" product="holdings" none={`No fund's latest 13F lists ${symbol}.`}>
            {(rows) => <Capped columns={HOLDER_COLUMNS} rows={status ? rows.filter((one) => one.status === status) : rows} empty="None this quarter." />}
          </Rows>
        </>
      )}
    </Page>
  );
}

/** A fund's 13F portfolio: its figures, sectors, holdings, new buys and sold-out positions. */
export function FundPage({ cik, name }: { cik: string; name: string }) {
  const holdings = useRows("holdings", `class=equity&filer=${encodeURIComponent(cik)}`);
  const fund = summaryOf<FundSummary>(holdings.data, "");
  const rows = rowsOf<Holding>(holdings.data);
  const quarter = rows.find((one) => one.quarter)?.quarter;
  const filed = rows.reduce<string | null>((last, one) => (one.filed && (!last || one.filed > last) ? one.filed : last), null);
  const notice = fund?.notice;
  return (
    <Page eid="fund.page" label={`${name} 13F portfolio`} name={name} word={quarter ? `13F portfolio, quarter ended ${dayWords(quarter)}` : "13F portfolio"} of={{ product: "holdings", data: holdings.data }}>
      {fund && !notice && (
        <div className="fl-fund">
          <div className="fl-figs" data-eid="fund.figures">
            <Figure label="Portfolio value">{figure(num(fund.value))}</Figure>
            <Figure label="Positions">{count(fund.positions)}</Figure>
            <Figure label="Top 10 holdings">{figure(num(fund.top10_pct), "pct")}</Figure>
            <Figure label="Turnover">{figure(num(fund.turnover), "pct")}</Figure>
            {filed && <Figure label="Filed">{dayWords(filed)}</Figure>}
          </div>
          <div className="fl-sectors" data-eid="fund.sectors">
            {fund.sectors.map((one) => (
              <div key={one.name} className="fl-sector">
                <span>{one.name}</span>
                <i style={{ width: `${Number(one.pct)}%` }} />
                <b>{figure(num(one.pct), "pct")}</b>
              </div>
            ))}
          </div>
        </div>
      )}
      <Rows<Holding> answer={holdings} label="13F holdings" product="holdings" none={notice ? `${name} filed a ${notice.form} on ${dayWords(notice.filed)}: its holdings are in other managers' 13F reports.` : `${name} has no 13F holdings report on file.`}
        head={
          <section className="fl-block">
            <h3>Holdings</h3>
            <Capped columns={PORTFOLIO_COLUMNS} rows={[]} empty={null} />
          </section>
        }
      >
        {(lines) => (
          <>
            <section className="fl-block">
              <h3>Holdings</h3>
              <Capped columns={PORTFOLIO_COLUMNS} rows={lines.filter((one) => one.status !== "sold_out")} empty={null} />
            </section>
            <section className="fl-block">
              <h3>New buys</h3>
              <Capped columns={PORTFOLIO_COLUMNS} rows={lines.filter((one) => one.status === "new")} empty="No new positions this quarter" />
            </section>
            <section className="fl-block">
              <h3>Sold out</h3>
              <Capped columns={PORTFOLIO_COLUMNS} rows={lines.filter((one) => one.status === "sold_out")} empty="Nothing sold out this quarter" />
            </section>
          </>
        )}
      </Rows>
    </Page>
  );
}

const FUND_COLUMNS: Columns<Fund> = [
  {
    id: "fund",
    header: "Fund",
    cell: ({ row }) => (
      <button type="button" className="fl-name" onClick={() => openFund(row.original.filer_cik, row.original.filer_name)}>
        {row.original.filer_name ?? `CIK ${row.original.filer_cik}`}
      </button>
    ),
  },
  { id: "value", header: "Portfolio value", cell: ({ row }) => figure(num(row.original.value)), meta: { width: "140px", n: true } },
  { id: "positions", header: "Positions", cell: ({ row }) => count(row.original.positions), meta: { width: "100px", n: true } },
  { id: "quarter", header: "Quarter", cell: ({ row }) => quarterWords(row.original.quarter), meta: { width: "110px" } },
];

const movedColumns = (word: string, funds: (row: Moved) => number): Columns<Moved> => [
  { id: "symbol", header: "Stock", cell: ({ row }) => <Stock symbol={row.original.symbol} name={row.original.issuer} cusip={row.original.cusip} open={openHolders} /> },
  { id: "funds", header: word, cell: ({ row }) => count(funds(row.original)), meta: { width: "90px", n: true } },
  {
    id: "value",
    header: "Net value",
    cell: ({ row }) => {
      const n = num(row.original.net_value);
      return <span data-tone={n === null ? undefined : n > 0 ? "up" : "down"}>{n === null ? "—" : `${n > 0 ? "+" : ""}${figure(n)}`}</span>;
    },
    meta: { width: "120px", n: true },
  },
];
const BOUGHT = movedColumns("Buyers", (row) => row.funds_buying);
const SOLD = movedColumns("Sellers", (row) => row.funds_selling);

/** The largest funds and the quarter's most bought and most sold stocks by funds. */
export function FundsDirectory() {
  const answer = useRows("holdings", "class=equity");
  const directory = summaryOf<{ funds: Fund[]; most_bought: Moved[]; most_sold: Moved[] }>(answer.data, "");
  return (
    <Page eid="funds.page" label="Funds" name="Funds" word="13F filers" of={{ product: "holdings", data: answer.data }}>
      {answer.pending && <p className="fl-purpose">{FILLING}</p>}
      {!answer.pending && !directory && <Unserved label="Funds" product="holdings" error={answer.error} eid="filings.unserved" />}
      {directory && (
        <>
          {(directory.most_bought.length > 0 || directory.most_sold.length > 0) && (
            <div className="fl-pair">
              <section className="fl-block">
                <h3>Most bought by funds this quarter</h3>
                <Table columns={BOUGHT} rows={directory.most_bought} rowKey={(row) => row.cusip} empty={null} />
              </section>
              <section className="fl-block">
                <h3>Most sold by funds this quarter</h3>
                <Table columns={SOLD} rows={directory.most_sold} rowKey={(row) => row.cusip} empty={null} />
              </section>
            </div>
          )}
          <section className="fl-block">
            <h3>Largest funds</h3>
            <Table columns={FUND_COLUMNS} rows={directory.funds} rowKey={(row) => row.filer_cik} empty="No fund's 13F is held yet." />
          </section>
        </>
      )}
    </Page>
  );
}
