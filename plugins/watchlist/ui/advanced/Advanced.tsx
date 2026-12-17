// The watchlist Advanced view, over the whole window (Esc or ✕ closes it): the list's name and switcher, Share
// list disabled (nothing is hosted), then Overview (the symbols in five column sets, the symbol distribution),
// Earnings, Dividends and News. Cells come from what the window reads already: the watchlist's quotes, `get/details`,
// and one `get/earnings`, `get/corporate_actions` or `get/news` read per listed symbol, through adapters; a set or
// tab no read serves shows the empty state (`Unserved.tsx`). A row charts its symbol on the focused chart and closes the
// view.
import { Dialog } from "@base-ui/react/dialog";
import { Tabs } from "@base-ui/react/tabs";
import { Menu } from "@base-ui/react/menu";
import { Download, Moon, Sun, X } from "lucide-react";
import { Fragment, useState, type ReactNode } from "react";
import { addDays, stampIn } from "@taji/kit/calendar/rows";
import { setSymbol, Refused, Unserved, useDisplayTz, useProductEach, useRowsEach, type DetailsRow, type Product, type RowProduct } from "@taji/plugin";
import { send } from "@taji/plugin/window";
import { fmtPrice } from "@taji/kit/chart/instrument";
import { FlagTab } from "@taji/kit/desk/flags";
import { percent } from "@taji/kit/book/rows";
import { digits, hue, isSection, signed, type WatchNode } from "../Watchlist";
import type { WatchRow } from "@taji/kit/desk/rows";
import { compact } from "@taji/kit/desk/figures";
import Article from "@taji/kit/ui/Article";
import { Logos } from "@taji/kit/ui/Logos";
import { ago, latestNews } from "@taji/kit/news/rows";
import { classOf, symbolsWord, textOf } from "@taji/kit/state/item";
import { decimalNumber } from "@taji/kit/state/arrow";
import Logo from "@taji/kit/ui/Logo";
import Switch from "@taji/kit/ui/Switch";
import "./advanced.css";
import { bandsOf, cellsOf, each, headlines, nameOf, refusal, SERVED, SETS, slices, storyAt, storyKey, typeOf, upcomingDividends, upcomingEarnings, type Cell, type SetId, type Slice } from "@taji/kit/advanced/rows";
import Float from "@taji/kit/ui/Float";
import { said } from "@taji/kit/trade/refusal";
import { Updown } from "@taji/kit/ui/Select";

type Tab = "overview" | "earnings" | "dividends" | "news";
const TABS: [Tab, string][] = [
  ["overview", "Overview"],
  ["earnings", "Earnings"],
  ["dividends", "Dividends"],
  ["news", "News"],
];
const NO_CURRENCY = "Converting figures to USD needs rates Taji doesn't serve yet";
const NO_REPORTS = "No linked source tags its stories as financial reports";
const DASH = "—";
const DATE = (date: string) => new Date(`${date}T12:00:00Z`).toLocaleDateString("en-US", { timeZone: "UTC", month: "short", day: "numeric", year: "numeric" });

const Unit = ({ unit }: { unit: string | null }) => (unit ? <span className="adv-unit">{unit}</span> : null);

/** A cell's text, its row's precision and currency, toned where it is a change. */
function cell(one: Cell | "", row: WatchRow, currency: string | null, toned: boolean): ReactNode {
  if (one === "") return null;
  if (!one) return <span className="adv-none">{DASH}</span>;
  const tone = toned ? hue(one.n) : undefined;
  const text =
    one.kind === "price"
      ? fmtPrice(one.n, row.instrument, digits(row))
      : one.kind === "change"
        ? signed(row, one.n)
        : one.kind === "pct"
          ? percent(one.n)
          : one.kind === "ratio"
            ? one.n.toFixed(2)
            : compact(one.n);
  return (
    <span className={tone}>
      {text}
      {(one.kind === "price" || one.kind === "change" || one.kind === "big") && <Unit unit={currency} />}
    </span>
  );
}

/** A details read's refusal to say: none where the kernel answered `not_served`, the class's details unserved (a dash). */
const failure = (error: Error | null): Error | null => (error instanceof Refused && (error.body as { error?: string } | null)?.error === "not_served" ? null : error);

/** A symbol's cell: logo, ticker chip, name; where its details read was refused, the refusal in the name's place. */
const Symbol = ({ symbol, cls, name, refused }: { symbol: string; cls: string; name: string | null; refused?: Error | null }) => (
  <span className="adv-sym">
    <Logo symbol={symbol} cls={cls} size={24} />
    <span className="adv-chip">{symbol}</span>
    {refused ? (
      <span className="adv-name adv-refused" data-eid="advanced.row.refused">
        {said(refused instanceof Refused ? refused.body : refused.message)}
      </span>
    ) : (
      <span className="adv-name">{name ?? DASH}</span>
    )}
  </span>
);

/** The slices' hues, in turn (`advanced.css` `[data-slice]`). */
const SLICE_HUES = 8;

/** A ring of `parts`, each slice's share inside it and its word outside, the count and `what` in its middle. */
function Donut({ parts, what }: { parts: Slice[]; what: string }) {
  const total = parts.reduce((sum, part) => sum + part.count, 0);
  const [R, r, C] = [138, 92, 200];
  const at = (turn: number, radius: number) => [C + radius * Math.sin(turn * 2 * Math.PI), C - radius * Math.cos(turn * 2 * Math.PI)] as const;
  let from = 0;
  return (
    <figure className="adv-donut" data-eid="advanced.donut">
      <svg viewBox="0 0 400 400" width="400" height="400" role="img" aria-label={`${parts.length} ${what}`}>
        {total === 0 && <circle cx={C} cy={C} r={(R + r) / 2} fill="none" stroke="var(--surface-3)" strokeWidth={R - r} />}
        {parts.map((part, i) => {
          const share = part.count / total;
          const to = from + share;
          const mid = (from + to) / 2;
          const big = share > 0.5 ? 1 : 0;
          const [a, b, c, d] = [at(from, R), at(to - 1e-6, R), at(to - 1e-6, r), at(from, r)];
          const [px, py] = at(mid, (R + r) / 2);
          const [lx, ly] = at(mid, R + 22);
          from = to;
          return (
            <g key={part.label} className="adv-slice" data-slice={i % SLICE_HUES}>
              <path d={`M${a[0]} ${a[1]}A${R} ${R} 0 ${big} 1 ${b[0]} ${b[1]}L${c[0]} ${c[1]}A${r} ${r} 0 ${big} 0 ${d[0]} ${d[1]}Z`} fill="currentColor" />
              <text className="adv-pct" x={px} y={py} textAnchor="middle" dominantBaseline="central">{`${Math.round(share * 100)}%`}</text>
              <text className="adv-label" x={lx} y={ly} textAnchor={lx < C - 4 ? "end" : lx > C + 4 ? "start" : "middle"} dominantBaseline="central">
                {part.label}
              </text>
            </g>
          );
        })}
        <text className="adv-count" x={C} y={C - 12} textAnchor="middle" dominantBaseline="central">
          {parts.length}
        </text>
        <text className="adv-what" x={C} y={C + 12} textAnchor="middle" dominantBaseline="central">
          {what}
        </text>
      </svg>
    </figure>
  );
}

/** One item's earnings read: a year back through the next 30 days, which `upcomingEarnings` cuts. */
export const earningsQuery = (item: string, today: string) => `${symbolsWord(item)}&from=${addDays(today, -365)}&to=${addDays(today, 30)}`;

export default function Advanced({
  list,
  chart,
  onPick,
  onDownload,
  onClose,
}: {
  list: WatchNode;
  chart: string | null;
  onPick: (name: string) => void;
  onDownload: () => void;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<Tab>("overview");
  /** The clock as the tab opened. */
  const [now, setNow] = useState(() => Date.now());
  const [set, setSet] = useState<SetId>("price");
  const [by, setBy] = useState<"ex" | "paid">("ex");
  // The open story by its identity, not its index: the merged list re-sorts as each symbol's news read answers.
  const [open, setOpen] = useState<string | null>(null);
  const zone = useDisplayTz();
  const today = stampIn(now, zone).slice(0, 10);
  const rows = list.rows.filter((row): row is WatchRow => !isSection(row));
  // Each row names and sizes its symbol once its own details read answers; until then those cells are empty.
  const detailsReads = useProductEach<DetailsRow | null>(rows.map((row) => ({ product: "details", query: symbolsWord(row.symbol) })));
  const details = each(detailsReads);
  const equities = <P extends Product | RowProduct>(product: P, query: (item: string) => string, on: boolean) =>
    on ? rows.flatMap((row) => (row.class === "equity" ? [{ product, query: query(row.symbol) }] : [])) : [];
  const earningsRead = useRowsEach(equities("earnings", (item) => earningsQuery(item, today), tab === "earnings"));
  const dividendsRead = useRowsEach(equities("corporate_actions", (item) => `${symbolsWord(item)}&from=${addDays(today, -1)}&to=${addDays(today, 30)}`, tab === "dividends"));
  const newsRead = useRowsEach(equities("news", (item) => latestNews(textOf(item), 50), tab === "news"));
  const [earningsReads, dividendsReads, newsReads] = [each(earningsRead), each(dividendsRead), each(newsRead)];
  /** The details of the listed item: undefined while its read pends. */
  const detailsOf = (item: string) => {
    const at = rows.findIndex((row) => row.symbol === item);
    return at < 0 ? null : details[at];
  };
  const typed = rows.flatMap((row, i) => (details[i] === undefined ? [] : [{ row, body: details[i] ?? null }]));

  const chartTo = (item: string) => {
    if (chart) {
      void send(setSymbol(chart, item));
    }
    onClose();
  };

  const earningsShown = upcomingEarnings(earningsReads, today);
  const dividendsShown = upcomingDividends(dividendsReads, by);
  const newsShown = headlines(newsReads);
  const listed = new Set(rows.map((row) => textOf(row.symbol)));

  const head = (
    <header className="adv-head">
      <div className="adv-titles">
        <Menu.Root>
          <Menu.Trigger className="adv-title" data-eid="advanced.lists" aria-label={`Watchlists, ${list.name}`}>
            <h1>{list.name}</h1>
            <Updown />
          </Menu.Trigger>
          <Menu.Portal>
            <Menu.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={2}>
              <Menu.Popup className="ctxmenu" render={(props) => <Float {...props} />} data-eid="advanced.lists.menu">
                <div className="ctxbox">
                  {list.lists.map((one) => (
                    <Menu.Item key={one.name} className="ctx" data-on={one.name === list.name} onClick={() => one.name !== list.name && onPick(one.name)}>
                      <span className="ic" />
                      <span className="lb">{one.name}</span>
                    </Menu.Item>
                  ))}
                </div>
              </Menu.Popup>
            </Menu.Positioner>
          </Menu.Portal>
        </Menu.Root>
      </div>
      <Dialog.Close className="adv-ic adv-x" data-eid="advanced.close" aria-label="Close" data-tip="Close">
        <X size={16} strokeWidth={1.75} />
      </Dialog.Close>
    </header>
  );

  const tabs = (
    <Tabs.Root value={tab} onValueChange={(next: Tab) => (setTab(next), setNow(Date.now()))}>
      <Tabs.List className="adv-tabs" aria-label="View">
        {TABS.map(([id, word]) => (
          <Tabs.Tab key={id} value={id} className="adv-tab">
            {word}
          </Tabs.Tab>
        ))}
      </Tabs.List>
    </Tabs.Root>
  );

  const unserved = !SERVED.includes(set);
  const [, setWord, heads] = SETS.find(([id]) => id === set)!;
  const overview = (
    <>
      <h2 className="adv-h">Symbols</h2>
      <div className="adv-bar">
        <Tabs.Root value={set} onValueChange={(next: SetId) => setSet(next)}>
          <Tabs.List className="adv-sets" aria-label="Columns" activateOnFocus>
            {SETS.map(([id, word]) => (
              <Tabs.Tab key={id} value={id} className="adv-set">
                {word}
              </Tabs.Tab>
            ))}
          </Tabs.List>
        </Tabs.Root>
        <span className="adv-fill" />
        <span className="adv-currency">
          <span className="adv-off">Currency in USD</span>
          <Switch on={false} label="Currency in USD" eid="advanced.currency" disabled={NO_CURRENCY} onValueChange={() => undefined} />
        </span>
        <span className="adv-div" />
        <button type="button" className="adv-ic" data-eid="advanced.download" aria-label="Download list" data-tip="Download list" onClick={onDownload}>
          <Download size={16} strokeWidth={1.75} />
        </button>
      </div>
      {unserved ? (
        <Unserved label={setWord} eid="advanced.unserved" />
      ) : (
        <div className="adv-scroll">
          <table className="adv-table" data-eid="advanced.symbols">
            <thead>
              <tr>
                <th className="adv-first">
                  <span className="adv-th-words">
                    Symbol
                    <span className="adv-th-sub">{`${rows.length} symbols`}</span>
                  </span>
                </th>
                {heads.map((word) => (
                  <th key={word}>{word}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => {
                const body = detailsOf(row.symbol);
                const refused = body === null ? failure(detailsReads[rows.indexOf(row)]?.error ?? null) : null;
                const currency = body?.currency ?? null;
                const flag = list.flags[row.symbol] ?? null;
                return (
                  <tr key={row.symbol} className="adv-tr" data-eid="advanced.row" data-symbol={row.symbol} tabIndex={0} onClick={() => chartTo(row.symbol)} onKeyDown={(event) => event.key === "Enter" && chartTo(row.symbol)}>
                    <td className="adv-first">
                      {flag && <FlagTab flag={flag} className="adv-flag" />}
                      <Symbol symbol={textOf(row.symbol)} cls={row.class} name={nameOf(body)} refused={refused} />
                    </td>
                    {/* A refused row's details cells are blank beside its refusal: unknown, never "—" (none served). */}
                    {cellsOf(set as "price" | "financials", row, refused ? undefined : body).map((one, i) => (
                      <td key={heads[i]}>{cell(one, row, currency, set === "price" && (i === 1 || i === 2))}</td>
                    ))}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <h2 className="adv-h">Symbol distribution</h2>
      {(typed.length > 0 || rows.length === 0) && (
        <div className="adv-donuts">
          <Donut parts={slices(typed.map(({ row, body }) => typeOf(row, body)))} what="Symbol types" />
          <Donut parts={slices(typed.map(({ row, body }) => (typeOf(row, body) === "Stock" ? (body?.sector ?? null) : null)))} what="Stock sectors" />
        </div>
      )}
    </>
  );

  /** A tab's table: its heading, the band over its rows. */
  const banded = (title: string, extra: ReactNode, columns: string[], bands: [string, ReactNode[]][]) => (
    <>
      <h2 className="adv-h">{title}</h2>
      {extra}
      <div className="adv-scroll">
        <table className="adv-table" data-eid={`advanced.${tab}`}>
          <thead>
            <tr>
              {columns.map((word, i) => (
                <th key={word} className={i === 0 ? "adv-first" : undefined}>
                  {word}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {bands.map(([band, trs]) => (
              <Fragment key={band}>
                <tr className="adv-band">
                  <td colSpan={columns.length}>{band}</td>
                </tr>
                {trs}
              </Fragment>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
  const rowOf = (key: string, item: string, name: string | null, cells: ReactNode[]) => (
    <tr key={key} className="adv-tr" tabIndex={0} onClick={() => chartTo(item)} onKeyDown={(event) => event.key === "Enter" && chartTo(item)}>
      <td className="adv-first">
        <Symbol symbol={textOf(item)} cls={classOf(item)} name={name ?? nameOf(detailsOf(item))} />
      </td>
      {cells.map((one, i) => (
        <td key={i}>{one ?? <span className="adv-none">{DASH}</span>}</td>
      ))}
    </tr>
  );
  const usd = (n: number | null) => (n === null ? null : <>{n.toFixed(2)}<Unit unit="USD" /></>);
  const cap = (item: string) => {
    if (detailsOf(item) === undefined) return "";
    const n = decimalNumber(detailsOf(item)?.market_cap);
    return n === null ? null : <>{compact(n)}<Unit unit={detailsOf(item)?.currency ?? null} /></>;
  };

  const refused = tab === "earnings" ? refusal(earningsRead) : tab === "dividends" ? refusal(dividendsRead) : tab === "news" ? refusal(newsRead) : null;
  const body =
    tab === "overview"
      ? overview
      : refused
          ? <Unserved label={tab === "earnings" ? "Earnings" : tab === "dividends" ? "Dividends" : "News"} product={tab === "dividends" ? "corporate_actions" : tab} error={refused} eid="advanced.unserved" />
          : tab === "earnings"
        ? banded("Upcoming earnings", null, ["Symbol", "Date", "Time", "Estimate EPS", "Actual EPS", "Surprise", "Market cap"], [
            [
              "Next 30 days",
              earningsShown.map((row) => {
                const surprise = row.epsSurprisePct;
                return rowOf(`${row.item} ${row.date}`, row.item, row.name, [
                  DATE(row.date),
                  <span className="adv-time">
                    {row.session === "pre" ? (
                      <>
                        <Sun size={16} strokeWidth={1.75} role="img" aria-label="Before the open" />
                        AM
                      </>
                    ) : row.session === "post" ? (
                      <>
                        <Moon size={16} strokeWidth={1.75} role="img" aria-label="After the close" />
                        PM
                      </>
                    ) : (
                      DASH
                    )}
                  </span>,
                  usd(row.epsEstimate),
                  usd(row.epsActual),
                  surprise === null ? null : <span className={hue(surprise)}>{percent(surprise)}</span>,
                  cap(row.item),
                ]);
              }),
            ],
          ])
        : tab === "dividends"
          ? banded(
              "Upcoming dividends",
              <div className="adv-sets adv-by" role="group" aria-label="Group by">
                {(
                  [
                    ["ex", "By ex-dividend date"],
                    ["paid", "By payment date"],
                  ] as const
                ).map(([id, word]) => (
                  <button type="button" key={id} className="adv-set" aria-pressed={by === id} onClick={() => setBy(id)}>
                    {word}
                  </button>
                ))}
              </div>,
              ["Symbol", "Amount", "Ex-dividend date", "Payment date", "Dividend yield"],
              bandsOf(dividendsShown, (row) => (by === "ex" ? row.date : row.paid), today).map(([band, group]) => [
                band,
                group.map((row) =>
                  rowOf(`${row.item} ${row.date}`, row.item, row.name, [
                    usd(row.amount),
                    <b className="adv-strong">{DATE(row.date)}</b>,
                    row.paid ? DATE(row.paid) : null,
                    row.yield === null ? null : `${row.yield.toFixed(2)}%`,
                  ]),
                ),
              ]),
            )
          : (
              <>
                <h2 className="adv-h">Latest headlines</h2>
                <div className="adv-sets adv-by" role="group" aria-label="Headlines">
                  <button type="button" className="adv-set" aria-pressed>
                    All
                  </button>
                  <button type="button" className="adv-set" aria-pressed={false} disabled data-tip={NO_REPORTS}>
                    Financial reports
                  </button>
                </div>
                <div className="adv-scroll">
                  <table className="adv-table adv-news" data-eid="advanced.news">
                    <thead>
                      <tr>
                        <th className="adv-first">Time</th>
                        <th className="adv-left">Instrument</th>
                        <th className="adv-left">Headline</th>
                        <th>Provider</th>
                      </tr>
                    </thead>
                    <tbody>
                      {newsShown.map((story) => (
                        <tr key={storyKey(story)} className="adv-tr" data-eid="advanced.story" tabIndex={0} onClick={() => setOpen(storyKey(story))} onKeyDown={(event) => event.key === "Enter" && setOpen(storyKey(story))}>
                          <td className="adv-first adv-muted">{ago(story.at, now)}</td>
                          <td className="adv-left">
                            <Logos symbols={story.symbols.filter((one) => listed.has(one))} />
                          </td>
                          <td className="adv-left adv-headline">{story.headline}</td>
                          <td className="adv-muted">{story.provider}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <Article rows={newsShown} at={storyAt(newsShown, open)} onAt={(at) => setOpen(at === null ? null : storyKey(newsShown[at]!))} />
              </>
            );

  return (
    <Dialog.Root open onOpenChange={(next) => !next && onClose()}>
      <Dialog.Portal>
        <Dialog.Popup className="adv" data-eid="advanced" aria-label={`${list.name} advanced view`}>
          {head}
          {tabs}
          <div className="adv-body">{body}</div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
