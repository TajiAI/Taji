// A symbol's SEC filings (the details' Metrics › Documents opens it): the event cards by year, or one table of
// filings; a search over the filings' text; and the page searching every company's. A filing opens the viewer.
// The default export routes every SEC page.
import { Search, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { detailsQuery } from "../news/NewsPage";
import { classOf, itemOf, symbolsWord, textOf } from "@taji/kit/state/item";
import { Unserved, useProduct, useRows, type DetailsRow, type PaneProps, type RowsBody } from "@taji/plugin";
import Table, { type Columns } from "@taji/kit/table/Table";
import Flip from "@taji/kit/ui/Flip";
import Card from "@taji/kit/ui/Card";
import Logo from "@taji/kit/ui/Logo";
import { dayWords, flagsOf, groupEvents, ITEMS, titleOf, totalOf, type Filing, type Shown } from "@taji/kit/filings/rows";
import { InsiderPage, InsidersFeed, InsidersPage } from "./Insiders";
import { filingsSubject, Form, Page, Pills, Rows, showFilings } from "./shell";
import { Viewer } from "./Viewer";
import { FundPage, FundsDirectory, HoldingsPage } from "./Holdings";
import { StakesFeed, StakesPage } from "./Stakes";
import { Dropdown } from "@taji/kit/ui/Select";
import { usePaneSubject } from "../subject";

function SearchBox({ text, onText, placeholder }: { text: string; onText: (text: string) => void; placeholder: string }) {
  return (
    <label className="fl-search">
      <Search size={16} strokeWidth={1.75} />
      <input type="search" data-eid="filings.search" placeholder={placeholder} aria-label={placeholder} value={text} onChange={(event) => onText(event.target.value)} />
    </label>
  );
}

/** The events view's picks: which of the kernel's `event_kind`s show. */
const EVENTS = [
  ["", "All"],
  ["earnings", "Earnings"],
  ["corporate", "Corporate events"],
] as const;
/** The events view's documents, each its `forms` (and `items`) words. */
const DOCUMENTS = [
  ["", "All filings"],
  ["forms=10-Q", "Quarterly reports"],
  ["forms=10-K", "Annual reports"],
  ["forms=8-K&items=2.02", "Earnings release"],
] as const;
/** The table's form families, each its `forms` list (an amendment is its own form). */
const FAMILIES = [
  ["", "All"],
  ["10-K,10-K/A,10-Q,10-Q/A", "Annual & quarterly"],
  ["8-K,8-K/A", "Current"],
  ["3,3/A,4,4/A,5,5/A", "Insider"],
  ["SC 13D,SC 13D/A,SC 13G,SC 13G/A,SCHEDULE 13D,SCHEDULE 13D/A,SCHEDULE 13G,SCHEDULE 13G/A", "Ownership"],
  ["DEF 14A,DEFA14A", "Proxy"],
] as const;

/** The event cards, newest first under their year: an event's filings as chips opening the viewer. */
function Events({ rows, kind, onOpen }: { rows: Filing[]; kind: (typeof EVENTS)[number][0]; onOpen: (filing: Filing) => void }) {
  const events = groupEvents(rows, kind);
  const years = [...new Set(events.map((one) => one.filed.slice(0, 4)))];
  return (
    <>
      {years.map((year) => (
        <section key={year} className="fl-year">
          <h2>{year}</h2>
          <div className="fl-cards">
            {events
              .filter((one) => one.filed.startsWith(year))
              .map((one) => (
                <Card key={one.id} className="fl-card" data-eid="filings.event">
                  <div className="fl-card-title">
                    <span className="fl-clamp" data-tip={one.title}>{one.title}</span>
                    {one.kind === "earnings" && <span className="fl-e">E</span>}
                  </div>
                  <div className="fl-card-date">{dayWords(one.filed)}</div>
                  <Flags filings={one.filings} />
                  <div className="fl-card-chips">
                    {one.filings.map((filing) => (
                      <button key={filing.accession} type="button" className="fl-doc-chip" data-tip={titleOf(filing)} onClick={() => onOpen(filing)}>
                        <Form form={filing.form} />
                        <span className="fl-clamp">{titleOf(filing)}</span>
                      </button>
                    ))}
                  </div>
                </Card>
              ))}
          </div>
        </section>
      ))}
    </>
  );
}

/** An event's flagged 8-K items, as warning chips. */
function Flags({ filings }: { filings: Filing[] }) {
  const flags = flagsOf(filings);
  return flags.length > 0 ? <Items items={flags} flags={flags} /> : null;
}

/** 8-K items as chips, the kernel's flagged ones as warnings. */
const Items = ({ items, flags = [] }: { items: string[]; flags?: string[] }) => (
  <span className="fl-items">
    {items.map((code) => (
      <span key={code} className="fl-chip" data-flag={flags.includes(code) || undefined} data-tip={ITEMS[code]}>
        {flags.includes(code) && <TriangleAlert size={12} strokeWidth={1.75} />}
        {code} {ITEMS[code]}
      </span>
    ))}
  </span>
);

const day = (date: string | null) => (date ? dayWords(date) : "—");

const FILING_COLUMNS: Columns<Filing> = [
  { id: "filed", header: "Filed", cell: ({ row }) => day(row.original.filed), meta: { width: "130px" } },
  { id: "form", header: "Form", cell: ({ row }) => <Form form={row.original.form} />, meta: { width: "96px" } },
  { id: "title", header: "Title", cell: ({ row }) => (
      <span className="fl-title-cell">
        {titleOf(row.original)}
        {row.original.items.length > 0 && <Items items={row.original.items} flags={row.original.flags} />}
      </span>
    ) },
  { id: "period", header: "Period", cell: ({ row }) => day(row.original.period), meta: { width: "130px", n: true } },
];

/** A full-text hit: the snippet with its hit marked; past the snippets SEC returns, the filing's title. */
const Snippet = ({ hit }: { hit: Filing }) =>
  hit.snippet_hit ? (
    <span className="fl-snippet">
      {hit.snippet_before}
      <mark>{hit.snippet_hit}</mark>
      {hit.snippet_after}
    </span>
  ) : (
    <span className="fl-snippet">{titleOf(hit)}</span>
  );

const HIT_COLUMNS: Columns<Filing> = [
  { id: "snippet", header: "Match", cell: ({ row }) => <Snippet hit={row.original} />, meta: { td: "wrap" } },
  { id: "form", header: "Form", cell: ({ row }) => <Form form={row.original.form} />, meta: { width: "96px" } },
  { id: "filed", header: "Filed", cell: ({ row }) => day(row.original.filed), meta: { width: "130px", n: true } },
];

const ALL_COLUMNS: Columns<Filing> = [
  { id: "company", header: "Company", cell: ({ row }) => (
      <span className="fl-company">
        {row.original.symbols[0] && <Logo symbol={row.original.symbols[0]} cls="equity" size={18} />}
        {row.original.company}
      </span>
    ), meta: { width: "240px" } },
  ...HIT_COLUMNS,
];

/** A search's hits under the count of every hit SEC holds. */
function Hits({ answer, columns, onOpen }: { answer: { data: RowsBody | undefined; pending: boolean; error: Error | null }; columns: Columns<Filing>; onOpen: (filing: Filing) => void }) {
  const total = totalOf(answer.data);
  return (
    <Rows<Filing> answer={answer} label="Full-text search" product="filings" none="No filing holds those words." head={<Table columns={columns} rows={[]} rowKey={(row) => row.accession} empty={null} />}>
      {(rows) => (
        <>
          {total !== null && (
            <p className="fl-count" data-eid="filings.count">
              {total > rows.length ? `${rows.length.toLocaleString("en-US")} of ${total.toLocaleString("en-US")} filings` : `${total.toLocaleString("en-US")} ${total === 1 ? "filing" : "filings"}`}
            </p>
          )}
          <Table columns={columns} rows={rows} rowKey={(row) => row.accession} empty={null} onRow={onOpen} />
        </>
      )}
    </Rows>
  );
}

const textWord = (text: string) => `&text=${encodeURIComponent(text)}`;

/** `typed` once it has held 300 ms: each search is an SEC request, never one a keystroke. */
function useSettled(typed: string): string {
  const [settled, setSettled] = useState(typed);
  useEffect(() => {
    const wait = setTimeout(() => setSettled(typed), 300);
    return () => clearTimeout(wait);
  }, [typed]);
  return settled;
}

function SymbolFilings({ symbol }: { symbol: string }) {
  const name = useProduct<DetailsRow | null>("details", detailsQuery(symbol)).data?.name ?? symbol;
  const [view, setView] = useState<"events" | "table">("events");
  const [event, setEvent] = useState<(typeof EVENTS)[number][0]>("");
  const [document, setDocument] = useState<(typeof DOCUMENTS)[number][0]>("");
  const [family, setFamily] = useState<(typeof FAMILIES)[number][0]>("");
  const [typed, setText] = useState("");
  const text = useSettled(typed.trim());
  const [open, setOpen] = useState<Filing | null>(null);
  const sym = symbolsWord(itemOf("equity", symbol));
  const filter = view === "events" ? document && `&${document}` : family && `&forms=${encodeURIComponent(family)}`;
  const list = useRows("filings", text ? null : `${sym}${filter}`);
  const hits = useRows("filings", text ? `${sym}${textWord(text)}` : null);
  return (
    <Page
      eid="filings.page"
      label={`${symbol} filings`}
      symbol={symbol}
      name={name}
      word={
        <Flip
          faces={[
            { id: "events", label: "Events" },
            { id: "table", label: "Filings" },
          ]}
          value={view}
          onValueChange={setView}
          eid="filings.view"
        />
      }
      acts={
        <>
          <SearchBox text={typed} onText={setText} placeholder={`Search ${symbol} filings`} />
          <Button size="small" className="page-act" data-eid="filings.all" onClick={() => showFilings({ page: "filings-all" })}>
            All companies
          </Button>
        </>
      }
      of={{ product: "filings", data: (text ? hits : list).data }}
      after={open && <Viewer filing={open} onClose={() => setOpen(null)} />}
    >
      {text ? (
        <Hits answer={hits} columns={HIT_COLUMNS} onOpen={setOpen} />
      ) : (
        <>
          <div className="fl-filters">
            {view === "events" ? (
              <>
                <Pills picks={EVENTS} value={event} onPick={setEvent} label="Events" />
                <Dropdown eid="filings.documents" label="Documents" value={document} options={DOCUMENTS.map(([id, label]) => ({ value: id, label }))} onValueChange={setDocument} />
              </>
            ) : (
              <Pills picks={FAMILIES} value={family} onPick={setFamily} label="Forms" />
            )}
          </div>
          <Rows<Filing>
            answer={list}
            label="Filings"
            product="filings"
            none={`No ${symbol} filings of these forms.`}
            head={view === "table" ? <Table columns={FILING_COLUMNS} rows={[]} rowKey={(row) => row.accession} empty={null} /> : null}
          >
            {(rows) =>
              view === "events" ? (
                <Events rows={rows} kind={event} onOpen={setOpen} />
              ) : (
                <Table columns={FILING_COLUMNS} rows={rows} rowKey={(row) => row.accession} empty={null} onRow={setOpen} />
              )
            }
          </Rows>
        </>
      )}
    </Page>
  );
}

/** Every company's filings searched by their text: one page of SEC's newest hits. */
function AllFilings() {
  const [typed, setText] = useState("");
  const text = useSettled(typed.trim());
  const [open, setOpen] = useState<Filing | null>(null);
  const hits = useRows("filings", text ? `class=equity${textWord(text)}&limit=100` : null);
  return (
    <Page eid="filings.all.page" label="SEC filings" name="SEC filings" word="Every company" of={{ product: "filings", data: hits.data }} after={open && <Viewer filing={open} onClose={() => setOpen(null)} />}>
      <p className="fl-purpose">Search the text of every company's filings.</p>
      <SearchBox text={typed} onText={setText} placeholder="Search all filings" />
      {text && <Hits answer={hits} columns={ALL_COLUMNS} onOpen={setOpen} />}
    </Page>
  );
}

export function FilingsPane({ chart }: PaneProps) {
  const { picked, symbol: item, pending } = usePaneSubject(filingsSubject, chart);
  const stock = item !== null && item.startsWith("equity:");
  if (picked) return <FilingsPage shown={picked} />;
  if (chart && pending) return <div className="nw-page fl-page gpage" data-eid="filings.page" />;
  if (!stock) {
    return (
      <Page eid="filings.page" label="Filings" name="Filings" word="SEC filings">
        <Unserved label="Filings" product="filings" cls={item ? classOf(item) : undefined} eid="filings.unserved" />
      </Page>
    );
  }
  return <FilingsPage shown={{ page: "filings", symbol: textOf(item) }} />;
}

export default function FilingsPage({ shown }: { shown: Shown }) {
  if (shown.page === "filings") return <SymbolFilings key={shown.symbol} symbol={shown.symbol} />;
  if (shown.page === "holdings") return <HoldingsPage key={shown.symbol} symbol={shown.symbol} />;
  if (shown.page === "fund") return <FundPage key={shown.cik} cik={shown.cik} name={shown.name} />;
  if (shown.page === "funds") return <FundsDirectory />;
  if (shown.page === "stakes") return <StakesPage key={shown.symbol} symbol={shown.symbol} />;
  if (shown.page === "stakes-feed") return <StakesFeed />;
  if (shown.page === "insiders") return <InsidersPage key={shown.symbol} symbol={shown.symbol} />;
  if (shown.page === "insider") return <InsiderPage key={shown.cik} cik={shown.cik} name={shown.name} />;
  if (shown.page === "insiders-feed") return <InsidersFeed />;
  return <AllFilings />;
}
