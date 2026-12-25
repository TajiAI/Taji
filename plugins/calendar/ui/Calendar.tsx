// The Calendar pane: the week's day strip, the Economic, Earnings, Dividends and IPO tabs, each a day-grouped list. A row with a symbol sets
// the focused chart's. Each tab reads its kernel product (`rows.ts`): Earnings and IPO the market's week, Dividends the
// focused symbol's dividends beside the market's splits; a refused read shows the empty state (`Unserved.tsx`).
// Economic is US or every country; while the values source the kernel names (`data/coverage`) serves none of it, a strip
// offers to link it. The foot names whoever served the tab.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { Tabs } from "@base-ui/react/tabs";
import { CalendarDays, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Clock, List, Moon, Settings, Sun } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { setSymbol, SourceMark, Unserved, useDisplayTz, useNode, useRows } from "@taji/plugin";
import { compact } from "@taji/kit/desk/figures";
import { rowAct } from "@taji/kit/shell/keys";
import { useMarks } from "@taji/kit/book/AccountFace";
import { named, provider, useProviders } from "@taji/kit/link/forms";
import { openLink, send } from "@taji/plugin/window";
import { Button } from "@taji/kit/liquikit/button";
import { classOf, symbolsWord } from "@taji/kit/state/item";
import { useNow } from "@taji/kit/state/time";
import CountryFlag from "@taji/kit/ui/CountryFlag";
import Card from "@taji/kit/ui/Card";
import Logo from "@taji/kit/ui/Logo";
import Segmented from "@taji/kit/ui/Segmented";
import TabBar from "@taji/kit/ui/TabBar";
import { usePicked } from "@taji/kit/ui/picked";
import { useScrollRegion } from "@taji/kit/ui/scrollRegion";
import "@taji/kit/ui/page.css";
import "./calendar.css";
import { addDays, dividendsOf, earningsOf, economicOf, economicText, inWeek, iposOf, mondayOf, nextRelease, splitRow, splitsOf, stampIn, type Earning, type Economic, type Ipo, type Payout, type Tab } from "@taji/kit/calendar/rows";
import Float from "@taji/kit/ui/Float";
import { MenuPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import { RowSwitch } from "@taji/kit/ui/bar";
import IconAct from "@taji/kit/ui/IconAct";
import { Big } from "@taji/kit/ui/Big";
import Act from "@taji/kit/ui/Act";
import { servedBy } from "./served";
import Today, { type CalendarProps } from "./Today";

const TABS: [Tab, string][] = [
  ["economic", "Economic"],
  ["earnings", "Earnings"],
  ["dividends", "Dividends"],
  ["ipo", "IPO"],
];
/** The empty state's product per tab. */
const UNREAD: Record<Exclude<Tab, "economic">, { label: string; product: string }> = {
  earnings: { label: "Earnings", product: "earnings" },
  dividends: { label: "Dividends", product: "corporate_actions" },
  ipo: { label: "The IPO calendar", product: "ipos" },
};

const DAY = (date: string, opts: Intl.DateTimeFormatOptions) => new Date(`${date}T12:00:00Z`).toLocaleDateString("en-US", { timeZone: "UTC", ...opts });
const LONG = (date: string) => DAY(date, { weekday: "long", month: "long", day: "numeric" });
const STAMP = (date: string) => DAY(date, { month: "short", day: "numeric", year: "numeric" });
/** `Oct 12 — 18`, or `Sep 28 — Oct 4` across a month. */
function range(monday: string): string {
  const sunday = addDays(monday, 6);
  const end = sunday.slice(5, 7) === monday.slice(5, 7) ? DAY(sunday, { day: "numeric" }) : DAY(sunday, { month: "short", day: "numeric" });
  return `${DAY(monday, { month: "short", day: "numeric" })} — ${end}`;
}
/** `UTC-4` for the display zone now. */
const offset = (zone: string, now: number) =>
  (new Intl.DateTimeFormat("en-US", { timeZone: zone, timeZoneName: "shortOffset" }).formatToParts(now).find((p) => p.type === "timeZoneName")?.value ?? "GMT").replace("GMT", "UTC");

const Usd = ({ n, digits = 2, unit = "USD" }: { n: number | null; digits?: number; unit?: string | null }) =>
  n === null ? <span className="cal-none">—</span> : (
    <>
      {n.toFixed(digits)}
      {unit && <span className="cal-unit">{unit}</span>}
    </>
  );
/** A surprise in percent as the kernel states it. */
function Surprise({ pct }: { pct: number | null }) {
  if (pct === null) return <span className="cal-none">—</span>;
  return <span className={pct > 0 ? "up" : pct < 0 ? "down" : undefined}>{`${pct > 0 ? "+" : ""}${pct.toFixed(2)}%`}</span>;
}

/** The strip that links `source`, the provider of history and values. */
function LinkValues({ source }: { source: string }) {
  useProviders();
  const mark = useMarks()(source);
  return (
    <div className="cal-values" data-eid="calendar.values">
      {mark && <img className="cal-values-logo" src={mark.src} alt="" />}
      <span className="cal-values-text">{`Link ${named(source)}${provider(source)?.free ? " (Free)" : ""} for US history and point-in-time values`}</span>
      <Act variant="safe" onClick={() => openLink(source)}>
        Link {named(source)}
      </Act>
    </div>
  );
}
const COUNTRIES = [
  { value: "us", label: "US" },
  { value: "all", label: "All countries" },
] as const;
const Figure = ({ n, row }: { n: number | null; row: Economic }) => economicText(n, row.unit, row.decimals) ?? <span className="cal-none">—</span>;

const Chip = ({ symbol }: { symbol: string }) => <span className="cal-chip">{symbol}</span>;

type Column = { head: string; num?: true };
type View<T> = { columns: Column[]; template: string; lead: number; key: (row: T) => string; item?: (row: T) => string; cells: (row: T, prev: T | null) => ReactNode[] };

function Month({ monday, today, pick }: { monday: string; today: string; pick: (date: string) => void }) {
  const [month, setMonth] = useState(monday.slice(0, 7));
  const first = `${month}-01`;
  const start = mondayOf(first);
  return (
    <div className="cal-month" data-eid="calendar.picker">
      <div className="cal-month-head">
        <IconAct label="Previous month" eid="calendar.picker.prev" icon={ChevronLeft} onClick={() => setMonth(addDays(first, -1).slice(0, 7))} />
        <span>{DAY(first, { month: "long", year: "numeric" })}</span>
        <IconAct label="Next month" eid="calendar.picker.next" icon={ChevronRight} onClick={() => setMonth(addDays(`${month}-28`, 7).slice(0, 7))} />
      </div>
      <div className="cal-month-grid">
        {["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].map((d) => (
          <span key={d} className="cal-month-dow">
            {d}
          </span>
        ))}
        {Array.from({ length: 42 }, (_, i) => {
          const date = addDays(start, i);
          return (
            <button
              type="button"
              key={date}
              className="cal-month-day"
              data-out={date.slice(0, 7) !== month || undefined}
              data-week={(date >= monday && date <= addDays(monday, 6)) || undefined}
              data-today={date === today || undefined}
              aria-label={LONG(date)}
              onClick={() => pick(date)}
            >
              {Number(date.slice(8))}
            </button>
          );
        })}
      </div>
    </div>
  );
}

function Week({ chart }: { chart: string | null }) {
  const zone = useDisplayTz();
  const now = useNow(30_000);
  const stamp = stampIn(now, zone);
  const today = stamp.slice(0, 10);
  const [tab, setTab] = useState<Tab>("economic");
  const [monday, setMonday] = useState(() => mondayOf(today));
  const [day, setDay] = useState(today);
  const [strip, setStrip] = useState(true);
  const [primary, setPrimary] = useState(false);
  const [countries, setCountries] = useState<"us" | "all">("us");
  const [countriesPicked, pickCountries] = usePicked(countries, setCountries);
  const [picker, setPicker] = useState(false);
  const [picked, setPicked] = useState<string | null>(null);
  const { ref: region, ...scrolls } = useScrollRegion<HTMLDivElement>(`${TABS.find(([id]) => id === tab)![1]} calendar`);
  const sunday = addDays(monday, 6);
  const view = useNode<{ symbol?: string | null; instrument?: { class: string } | null }>(chart ? `${chart}/view` : null).data;
  const symbol = view?.symbol ?? null;
  // Dividends are an equity's; a chart of another class asks none.
  const asked = symbol && (view?.instrument?.class ?? "equity") === "equity" ? symbol : null;
  const week = `from=${monday}&to=${addDays(monday, 7)}`;
  const earningsRead = useRows("earnings", `class=equity&${week}`);
  const dividendsRead = useRows("corporate_actions", asked ? `${symbolsWord(asked)}&from=${monday}&to=${sunday}` : null);
  const splitsRead = useRows("corporate_actions", `class=equity&${week}`);
  const iposRead = useRows("ipos", week);
  // The kernel cuts days at New York midnight: the day before covers the display Monday of a zone east of it.
  const economicRead = useRows("economic", `from=${addDays(monday, -1)}&to=${addDays(monday, 7)}${countries === "us" ? "&countries=US" : ""}`);

  const listed = <T extends { primary: boolean }>(rows: T[]) => (primary ? rows.filter((row) => row.primary) : rows);
  const earnings = listed(earningsRead.pending ? [] : inWeek(earningsOf(earningsRead.data), monday));
  const payouts: Payout[] = [
    ...(dividendsRead.pending ? [] : inWeek(dividendsOf(dividendsRead.data), monday)).map((row) => ({ ...row, split: null })),
    ...(splitsRead.pending ? [] : inWeek(splitsOf(splitsRead.data), monday)).map(splitRow),
  ];
  const dividends = listed(payouts);
  const ipos = iposRead.pending ? [] : inWeek(iposOf(iposRead.data), monday);
  const days = Array.from({ length: 7 }, (_, i) => addDays(monday, i));
  // A timed event falls on its display-zone day, which a zone across the dateline moves, as it does.
  const timeOf = (row: Economic) => (row.timeUtc === null ? null : stampIn(row.timeUtc * 1000, zone));
  const economic = inWeek(economicRead.pending ? [] : (economicOf(economicRead.data)?.map((row) => ({ ...row, date: timeOf(row)?.slice(0, 10) ?? row.date })) ?? null), monday);
  const providers = economicRead.data?.providers ?? [];
  const values = useNode(economicRead.data ? "data/coverage" : null, (one) => one.economic?.provider).data;
  const reads = { economic: [economicRead], earnings: [earningsRead], dividends: [dividendsRead, splitsRead], ipo: [iposRead] }[tab];
  const by = reads.some((one) => one.error) ? [] : reads.flatMap((one) => servedBy(one.data));
  const next = nextRelease(economic, now);

  const go = (date: string) => {
    setMonday(mondayOf(date));
    setDay(date);
  };
  // The list opens on the picked day, as it does on a tab, a week or a day, and again once the tab's rows
  // land: the days above it grow, so the day scrolled to before then has moved down. Each is a sheet of its own (its
  // `key`), scrolled to as it mounts.
  const loading = tab === "economic" ? economicRead.pending : tab === "earnings" ? earningsRead.pending : tab === "ipo" ? iposRead.pending : dividendsRead.pending || splitsRead.pending;
  const toDay = useCallback(
    (sheet: HTMLDivElement | null) => {
      const scroller = sheet?.parentElement;
      const head = sheet?.querySelector<HTMLElement>(`[data-day="${day}"]`);
      if (scroller) scroller.scrollTop = head ? head.offsetTop : 0;
    },
    [day],
  );

  const chartTo = (item: string, key: string) => {
    setPicked(key);
    if (!chart || item === symbol) return;
    void send(setSymbol(chart, item));
  };

  const earningsView: View<Earning> = {
    columns: [{ head: "" }, { head: "" }, { head: "" }, { head: "" }, ...["Estimate EPS", "Actual EPS", "EPS surprise", "Estimate revenue", "Actual revenue", "Revenue surprise"].map((head) => ({ head, num: true as const }))],
    template: "84px 28px 92px minmax(180px,1fr) 120px 120px 116px 140px 140px 140px",
    lead: 4,
    key: (row) => `${row.date}${row.symbol}`,
    item: (row) => row.item,
    cells: (row) => [
      <span className="cal-time">
        {row.session === "pre" ? (
          <>
            <Sun size={16} strokeWidth={1.5} aria-label="Before the open" />
            AM
          </>
        ) : row.session === "post" ? (
          <>
            <Moon size={16} strokeWidth={1.5} aria-label="After the close" />
            PM
          </>
        ) : null}
      </span>,
      <Logo symbol={row.symbol} cls={classOf(row.item)} size={20} />,
      <Chip symbol={row.symbol} />,
      <span className="cal-name">{row.name ?? row.symbol}</span>,
      <Usd n={row.epsEstimate} />,
      <Usd n={row.epsActual} />,
      <Surprise pct={row.epsSurprisePct} />,
      <Big n={row.revenueEstimate} />,
      <Big n={row.revenueActual} />,
      <Surprise pct={row.revenueSurprisePct} />,
    ],
  };
  const dividendsView: View<Payout> = {
    columns: [{ head: "" }, { head: "" }, { head: "" }, ...["Amount", "Ex-dividend date", "Payment date", "Dividend yield"].map((head) => ({ head, num: true as const }))],
    template: "28px 92px minmax(200px,1fr) 110px 150px 140px 130px",
    lead: 3,
    key: (row) => `${row.date}${row.symbol}${row.split ?? ""}`,
    item: (row) => row.item,
    cells: (row) => [
      <Logo symbol={row.symbol} cls={classOf(row.item)} size={20} />,
      <Chip symbol={row.symbol} />,
      <span className="cal-name">{row.name ?? row.symbol}</span>,
      row.split ?? <Usd n={row.amount} />,
      <b className="cal-actual">{STAMP(row.date)}</b>,
      row.paid ? STAMP(row.paid) : <span className="cal-none">—</span>,
      row.yield === null ? <span className="cal-none">—</span> : `${row.yield.toFixed(2)}%`,
    ],
  };
  const ipoView: View<Ipo> = {
    columns: [{ head: "" }, { head: "" }, { head: "" }, { head: "Exchange" }, ...["Price", "Shares"].map((head) => ({ head, num: true as const })), { head: "Status" }],
    template: "28px 92px minmax(200px,1fr) 130px 150px 110px 110px",
    lead: 3,
    key: (row) => `${row.date}${row.symbol}`,
    item: (row) => row.item,
    cells: (row) => [
      <Logo symbol={row.symbol} cls={classOf(row.item)} size={20} />,
      <Chip symbol={row.symbol} />,
      <span className="cal-name">{row.company ?? row.symbol}</span>,
      row.exchange ?? <span className="cal-none">—</span>,
      row.offerPrice !== null ? (
        <Usd n={row.offerPrice} unit={row.currency} />
      ) : row.priceLow !== null && row.priceHigh !== null ? (
        <>
          {`${row.priceLow.toFixed(2)}–${row.priceHigh.toFixed(2)}`}
          {row.currency && <span className="cal-unit">{row.currency}</span>}
        </>
      ) : (
        <span className="cal-none">—</span>
      ),
      row.shares === null ? <span className="cal-none">—</span> : compact(row.shares),
      row.status === null ? <span className="cal-none">—</span> : <span className="cal-status">{row.status}</span>,
    ],
  };
  const economicView: View<Economic> = {
    columns: [{ head: "" }, { head: "" }, { head: "" }, { head: "Actual", num: true }, { head: "Estimate", num: true }, { head: "Prior", num: true }],
    template: "84px 40px minmax(200px,1fr) 110px 110px 160px",
    lead: 3,
    key: (row) => `${row.date}${row.event}`,
    cells: (row, prev) => {
      const time = timeOf(row)?.slice(11) ?? null;
      const soon = row.timeUtc === next;
      // A revision that rounds to the prior shown says nothing.
      const from = economicText(row.revisedFrom, row.unit, row.decimals);
      return [
        <span className="cal-time">{prev?.timeUtc === row.timeUtc && time !== null ? null : time === null ? "—" : soon ? <span className="cal-soon">{time}</span> : time}</span>,
        <CountryFlag country={row.country} size={24} label={row.country} />,
        <span className="cal-name">{row.title}</span>,
        soon && row.actual === null ? (
          <b className="cal-coming">Coming soon</b>
        ) : (
          <b className="cal-actual">
            <Figure n={row.actual} row={row} />
          </b>
        ),
        <Figure n={row.estimate} row={row} />,
        <>
          <Figure n={row.prior} row={row} />
          {from !== null && from !== economicText(row.prior, row.unit, row.decimals) && <span className="cal-cap">{`from ${from}`}</span>}
        </>,
      ];
    },
  };
  function grouped<T extends { date: string }>(view: View<T>, rows: T[]) {
    const lead = view.columns.slice(0, view.lead);
    return days.map((date) => {
      const today_ = date === today;
      const own = rows.filter((row) => row.date === date);
      return (
        <div key={date} className="cal-sec" role="table" aria-label={LONG(date)} data-day={date}>
          <div className="cal-day" role="row" data-today={today_ || undefined} style={{ gridTemplateColumns: view.template }}>
            <span className="cal-day-name" role="columnheader" aria-colspan={lead.length} style={{ gridColumn: `span ${lead.length}` }}>
              {LONG(date)}
            </span>
            {view.columns.slice(view.lead).map((col, i) => (
              <span key={i} className="cal-head" role="columnheader" data-num={col.num || undefined}>
                {col.head}
              </span>
            ))}
          </div>
          {own.length === 0 ? (
            <div role="row">
              <div className="cal-empty" role="cell" aria-colspan={view.columns.length}>
                <Clock size={14} strokeWidth={1.75} />
                {loading ? "Loading" : "No events"}
              </div>
            </div>
          ) : (
            own.map((row, i) => {
              const key = view.key(row);
              const item = view.item?.(row);
              const open = item ? () => chartTo(item, key) : undefined;
              return (
                <div
                  key={key}
                  className="cal-row"
                  role="row"
                  data-eid={`calendar.row.${tab}`}
                  data-link={item ? true : undefined}
                  aria-current={picked === key || undefined}
                  style={{ gridTemplateColumns: view.template }}
                  onClick={open}
                  {...rowAct(open)}
                >
                  {view.cells(row, i > 0 ? own[i - 1]! : null).map((cell, c) => (
                    <span key={c} className="cal-cell" role="cell" data-num={view.columns[c]?.num || undefined}>
                      {cell}
                    </span>
                  ))}
                </div>
              );
            })
          )}
        </div>
      );
    });
  }

  const counts = (date: string): [string, number][] =>
    (
      [
        ["Earnings", earnings.filter((row) => row.date === date).length],
        ["Dividends", dividends.filter((row) => row.date === date).length],
        ["IPOs", ipos.filter((row) => row.date === date).length],
      ] as [string, number][]
    ).filter(([, n]) => n > 0);

  return (
    <section className="calendar gpage" data-eid="calendar" aria-label="Calendar">
      <Card className="cal-week">
        <div className="cal-bar">
          <Button size="small" data-eid="calendar.today" onClick={() => go(today)}>
            Today
          </Button>
          <Popover.Root open={picker} onOpenChange={setPicker}>
            <PopoverTrigger render={<Button icon size="small" />} data-eid="calendar.pick" aria-label="Pick a date" data-tip="Pick a date">
              <CalendarDays size={16} strokeWidth={1.75} />
            </PopoverTrigger>
            <Popover.Portal>
              <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4}>
                <Popover.Popup className="cal-pop" render={(props) => <Float {...props} />}>
                  <Month
                    monday={monday}
                    today={today}
                    pick={(date) => {
                      go(date);
                      setPicker(false);
                    }}
                  />
                </Popover.Popup>
              </Popover.Positioner>
            </Popover.Portal>
          </Popover.Root>
          <IconAct label="Previous week" eid="calendar.week.prev" icon={ChevronLeft} onClick={() => go(addDays(day, -7))} />
          <IconAct label="Next week" eid="calendar.week.next" icon={ChevronRight} onClick={() => go(addDays(day, 7))} />
          <span className="cal-range">{range(monday)}</span>
          <span className="cal-fill" />
          <Menu.Root>
            <Menu.Trigger render={<Button icon size="small" />} data-eid="calendar.settings" aria-label="Calendar settings" data-tip="Calendar settings">
              <Settings size={16} strokeWidth={1.75} />
            </Menu.Trigger>
            <MenuPop align="end" className="cal-menu" data-eid="calendar.settings.menu">
              <Menu.CheckboxItem className="tb-item cal-item" checked={primary} onCheckedChange={setPrimary} closeOnClick={false}>
                <List size={16} strokeWidth={1.75} />
                <span className="cal-item-l">Primary listing</span>
                <RowSwitch on={primary} end />
              </Menu.CheckboxItem>
              <Menu.Item className="tb-item cal-item" disabled data-tip="Set on the bottom bar's clock">
                <Clock size={16} strokeWidth={1.75} />
                <span className="cal-item-l">Timezone</span>
                <span className="cal-item-v">{offset(zone, now)}</span>
              </Menu.Item>
            </MenuPop>
          </Menu.Root>
          <Button icon size="small" aria-label={strip ? "Hide the days" : "Show the days"} data-tip={strip ? "Hide the days" : "Show the days"} aria-expanded={strip} onClick={() => setStrip(!strip)}>
            {strip ? <ChevronUp size={16} strokeWidth={1.75} /> : <ChevronDown size={16} strokeWidth={1.75} />}
          </Button>
        </div>
        {strip && (
          <div className="cal-days" data-eid="calendar.days">
            {days.map((date) => (
              <button type="button" key={date} className="cal-card" aria-pressed={date === day} data-today={date === today || undefined} onClick={() => setDay(date)}>
                <span className="cal-card-name">{`${DAY(date, { weekday: "short" })} ${Number(date.slice(8))}`}</span>
                {counts(date).map(([label, n]) => (
                  <span key={label} className="cal-count">
                    <span>{label}</span>
                    <span className="cal-count-n">{n}</span>
                  </span>
                ))}
              </button>
            ))}
          </div>
        )}
      </Card>
      <div className="cal-tabs">
        <Tabs.Root value={tab} onValueChange={(next) => setTab(next as Tab)}>
          <TabBar tabs={TABS.map(([id, label]) => ({ value: id, name: label, eid: `calendar.tab.${id}` }))} value={tab} label="Calendar" eid="calendar.tabs" />
        </Tabs.Root>
        {tab === "economic" && (
          <span className="cal-countries" data-eid="calendar.countries">
            <Segmented aria-label="Countries" value={countriesPicked} onValueChange={pickCountries} options={COUNTRIES} />
          </span>
        )}
      </div>
      {tab === "economic" && values !== undefined && !providers.includes(values) && !economicRead.error && <LinkValues source={values} />}
      <div className="cal-list" ref={region} data-tab={tab} {...scrolls}>
        <div className="cal-sheet" key={`${tab} ${monday} ${loading}`} ref={toDay}>
          {tab === "economic" ? (
            economicRead.error ? (
              <Unserved label="The economic calendar" error={economicRead.error} eid="calendar.unserved.economic" />
            ) : (
              <>
                {grouped(economicView, economic)}
                {/* The one id written here: the wire states no provider's required notice. */}
                {providers.includes("fred") && (
                  <p className="cal-foot">
                    US headline values: FRED®. This product uses the FRED® API but is not endorsed or certified by the Federal Reserve Bank of St. Louis.{" "}
                    <a href="https://fred.stlouisfed.org/docs/api/terms_of_use.html" target="_blank" rel="noreferrer">
                      Terms of Use
                    </a>
                  </p>
                )}
              </>
            )
          ) : tab === "earnings" && !earningsRead.error ? (
            grouped(earningsView, earnings)
          ) : tab === "dividends" && !(dividendsRead.error || splitsRead.error) ? (
            grouped(dividendsView, dividends)
          ) : tab === "ipo" && !iposRead.error ? (
            grouped(ipoView, ipos)
          ) : (
            <Unserved {...UNREAD[tab]} error={tab === "earnings" ? earningsRead.error : tab === "dividends" ? (dividendsRead.error ?? splitsRead.error) : iposRead.error} eid={`calendar.unserved.${tab}`} />
          )}
        </div>
      </div>
      <div className="cal-source">
        <SourceMark eid="calendar.source" product={tab === "economic" ? tab : UNREAD[tab].product} item={tab === "dividends" ? asked : null} by={by} />
      </div>
    </section>
  );
}

/** `props` is the pane's `CalendarProps`; none or `view: "week"` is the week. */
export default function Calendar({ chart, props }: { chart: string | null; props?: unknown }) {
  const own = props as CalendarProps | undefined;
  return own?.view === "today" ? <Today {...own} /> : <Week chart={chart} />;
}
