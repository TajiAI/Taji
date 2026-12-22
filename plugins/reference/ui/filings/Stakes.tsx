// Ownership stakes (13D and 13G) off `get/ownership_stakes`: each filer's history in a symbol, activist or passive, its
// % of class over its filings, each amendment beside the original it amends, a 13D's stated purpose; and the market's
// latest 13Ds.
import { ExternalLink } from "lucide-react";
import { figure } from "@taji/kit/financials/Chart";
import { detailsQuery } from "../news/NewsPage";
import { itemOf, symbolsWord } from "@taji/kit/state/item";
import { useProduct, useRows, type DetailsRow } from "@taji/plugin";
import Table, { type Columns } from "@taji/kit/table/Table";
import { Stock } from "./Holdings";
import { dayWords } from "@taji/kit/filings/rows";
import { Form, Page, Rows, showFilings } from "./shell";
import Act from "@taji/kit/ui/Act";

/** A `get/ownership_stakes` row, `taji_brokerage::reference` `ownership_stakes`: one reporting person of a schedule. */
type Stake = {
  accession: string;
  issuer_name: string | null;
  cusip: string | null;
  symbol: string | null;
  filed: string | null;
  form: string;
  filer_name: string;
  filer_cik: string | null;
  event_date: string | null;
  shares: string | null;
  /** Null on a filing before SEC's structured schedules. */
  pct_of_class: string | null;
  /** A 13D: the filer may seek to influence control. */
  active: boolean | null;
  /** A 13D's Item 4. */
  purpose: string | null;
  /** The accession of the filer's original this amends. */
  amends: string | null;
  url: string | null;
};

const num = (v: string | null) => (v === null ? null : Number(v));
const day = (date: string | null) => (date ? dayWords(date) : "—");
const badge = (active: boolean | null) => (active ? "Activist (13D)" : "Passive (13G)");

function Filer({ rows, all }: { rows: Stake[]; all: Stake[] }) {
  const latest = rows[0]!;
  const top = Math.max(0, ...rows.map((one) => num(one.pct_of_class) ?? 0));
  const purpose = rows.find((one) => one.purpose)?.purpose;
  return (
    <section className="fl-stake" data-eid="stakes.filer">
      <div className="fl-stake-head">
        <span className="fl-stake-name">{latest.filer_name}</span>
        <span className="fl-badge" data-active={latest.active || undefined}>
          {badge(latest.active)}
        </span>
        <span className="fl-stake-pct">{figure(num(latest.pct_of_class), "pct")} of class</span>
      </div>
      <div className="fl-steps" role="group" aria-label="% of class over its filings">
        {[...rows].reverse().map((one) => {
          const pct = num(one.pct_of_class);
          return (
            <span key={one.accession} className="fl-step" data-tip={`${day(one.event_date ?? one.filed)}: ${figure(pct, "pct")}`}>
              {pct !== null && top > 0 && <i style={{ height: `${(pct / top) * 100}%` }} />}
              <em>{figure(pct, "pct")}</em>
            </span>
          );
        })}
      </div>
      {purpose && <blockquote className="fl-purpose-quote">{purpose}</blockquote>}
      <ol className="fl-chain">
        {rows.map((one) => {
          const original = one.amends ? all.find((other) => other.accession === one.amends) : undefined;
          return (
            <li key={one.accession}>
              <Form form={one.form} />
              <span>Event {day(one.event_date)}</span>
              <span className="num">{one.shares === null ? "—" : `${figure(num(one.shares), "count")} shares`}</span>
              <span className="num">{figure(num(one.pct_of_class), "pct")}</span>
              <span className="t3">{original ? `amends ${original.form} of ${day(original.filed)}` : one.form.endsWith("/A") ? "amendment" : `original, filed ${day(one.filed)}`}</span>
              {one.url && (
                <a className="fl-link" href={one.url} target="_blank" rel="noreferrer">
                  Open on SEC <ExternalLink size={14} strokeWidth={1.75} />
                </a>
              )}
            </li>
          );
        })}
      </ol>
    </section>
  );
}

export function StakesPage({ symbol }: { symbol: string }) {
  const name = useProduct<DetailsRow | null>("details", detailsQuery(symbol)).data?.name ?? symbol;
  const stakes = useRows("ownership_stakes", symbolsWord(itemOf("equity", symbol)));
  return (
    <Page
      eid="stakes.page"
      label={`${symbol} ownership stakes`}
      symbol={symbol}
      name={name}
      word="Ownership stakes"
      of={{ product: "ownership_stakes", data: stakes.data }}
      acts={
        <Act eid="stakes.feed" onClick={() => showFilings({ page: "stakes-feed" })}>
          All companies
        </Act>
      }
    >
      <p className="fl-purpose">Holders of over 5% file a 13D when they may seek to influence the company, a 13G when they hold passively.</p>
      <Rows<Stake> answer={stakes} label="Ownership stakes" product="ownership_stakes" none={`No 13D or 13G on ${symbol}.`}>
        {(rows) => {
          const filer = (one: Stake) => one.filer_cik ?? one.filer_name;
          return [...new Set(rows.map(filer))].map((key) => <Filer key={key} rows={rows.filter((one) => filer(one) === key)} all={rows} />);
        }}
      </Rows>
    </Page>
  );
}

const FEED_COLUMNS: Columns<Stake> = [
  { id: "filed", header: "Filed", cell: ({ row }) => day(row.original.filed), meta: { width: "136px" } },
  {
    id: "company",
    header: "Company",
    cell: ({ row }) => <Stock symbol={row.original.symbol} name={row.original.issuer_name} cusip={row.original.cusip} open={(symbol) => showFilings({ page: "stakes", symbol })} />,
    meta: { width: "240px" },
  },
  {
    id: "filer",
    header: "Filer",
    cell: ({ row }) => (
      <span className="fl-who">
        {row.original.filer_name}
        <span className="t3">{row.original.active ? "Activist" : "Passive"}</span>
      </span>
    ),
    meta: { width: "220px" },
  },
  { id: "form", header: "Form", cell: ({ row }) => <Form form={row.original.form} />, meta: { width: "150px" } },
  { id: "pct", header: "% of class", cell: ({ row }) => figure(num(row.original.pct_of_class), "pct"), meta: { width: "100px", n: true } },
  { id: "purpose", header: "Purpose", cell: ({ row }) => <span className="fl-snippet">{row.original.purpose ?? "—"}</span>, meta: { td: "wrap" } },
];

const feedKey = (row: Stake) => `${row.accession}/${row.filer_cik ?? row.filer_name}`;

/** The market's newest 13D originals. */
export function StakesFeed() {
  const stakes = useRows("ownership_stakes", "class=equity&forms=13D");
  return (
    <Page eid="stakes.feed.page" label="Latest 13D filings" name="Activist stakes" word="Every company" of={{ product: "ownership_stakes", data: stakes.data }}>
      <p className="fl-purpose">The latest 13D filings: holders of over 5% who may seek to influence the company.</p>
      <Rows<Stake> answer={stakes} label="Ownership stakes" product="ownership_stakes" none="No 13D filed lately." head={<Table columns={FEED_COLUMNS} rows={[]} rowKey={feedKey} empty={null} />}>
        {(rows) => <Table columns={FEED_COLUMNS} rows={rows} rowKey={feedKey} empty={null} />}
      </Rows>
    </Page>
  );
}
