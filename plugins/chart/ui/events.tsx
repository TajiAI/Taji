// The event badges (Settings › Events): earnings, dividends, splits and the latest news on the price pane's
// floor at their bar, stacked upward on one bar; hover lights a badge and its dashed line, a click opens its card. Taji's
// own: a day's open-market insider trades as one badge, and 8-K filings, each with its tooltip.
// Drawn only off served answers (`calendar/rows.ts`, `news/rows.ts`, `filings/`): no answer, no badge.
import { FileText, Moon, Play, Sun, Zap } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { useScoped } from "@taji/kit/ui/scoped";
import { Big } from "@taji/kit/ui/Big";
import { addDays, dividendsOf, earningsOf, splitsOf, type Dividend, type Earning, type Split } from "@taji/kit/calendar/rows";
import { ITEMS, rowsOf, titleOf, type Filing, type Trade } from "@taji/kit/filings/rows";
import { figure } from "@taji/kit/financials/Chart";
import type { Cls } from "@taji/kit/chart/instrument";
import { ago, latestNews, storiesOf, type Story } from "@taji/kit/news/rows";
import Article from "@taji/kit/ui/Article";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import { useNow } from "@taji/kit/state/time";
import { useRows, useRowsEach, type RowsBody, type Row, run } from "@taji/plugin";
import { atOrBefore } from "./frame";
import { useCamera, type Signal } from "./frames";
import { sessionDate } from "./sessions";
import { intradaySeconds } from "./sync";
import Float from "@taji/kit/ui/Float";
import Act from "@taji/kit/ui/Act";

export type Tone = "beat" | "miss" | "upcoming" | "neutral";
export type Event =
  | { kind: "earnings"; date: string; tone: Tone; row: Earning }
  | { kind: "dividend"; date: string; row: Dividend }
  | { kind: "split"; date: string; row: Split }
  | { kind: "news"; date: string; row: Story }
  /** One day's open-market buys and sells, in the read's order. */
  | { kind: "insider"; date: string; rows: Trade[] }
  | { kind: "filing"; date: string; row: Filing };
export type Badge = Event & { key: string; i: number; level: number; dx: number };

const DAY = 86_400;
/**
 * Drawing order on one bar: the split under the dividend (NVDA, week of 10 Jun '24), news over them, stacked
 * upward; earnings last, on the floor over the rest, which shift right `OVER` behind it (AAPL 1W).
 */
const RANK: Record<Event["kind"], number> = { split: 0, dividend: 1, filing: 2, insider: 3, news: 4, earnings: 5 };
const OVER = 8;
/** The badge's box, its gap to the pane's foot, and one stack step. */
const W = 19;
/** An 8-K's shift beside an earnings badge: its box clear of the E's, 1px apart, so its glyph and hover are not under it. */
const BESIDE = W + 1;
const H = 20;
const FOOT = 4;
const STEP = 22;
const CARD_W = 300;
const CARD_FOOT = 36;

const NY_DATE = new Intl.DateTimeFormat("en-CA", { timeZone: "America/New_York" });
const utcDate = (t: number) => new Date(t * 1000).toISOString().slice(0, 10);
const midnight = (date: string) => Date.parse(`${date}T00:00:00Z`) / 1000;
/** The Monday opening `t`'s UTC week, a Sunday's the Monday after it: a holiday week's bar may be stamped on its first session instead, a future's week on the Sunday evening it opens. */
const monday = (t: number) => {
  const weekday = new Date(t * 1000).getUTCDay();
  return weekday === 0 ? t + DAY : t - (weekday - 1) * DAY;
};
const INTRADAY = (timeframe: string | null) => !(timeframe === "D" || timeframe === "W" || timeframe === "M");
const NY_CLOCK = new Intl.DateTimeFormat("en-GB", { timeZone: "America/New_York", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

/** The New York session a story at `at` (ms) falls to: that day's in or before the session, after the 16:00 close the next weekday's. */
function sessionOf(at: number): string {
  const [hh, mm] = NY_CLOCK.format(at).split(":").map(Number);
  let t = midnight(NY_DATE.format(at)) + (hh! * 60 + mm! >= 16 * 60 ? DAY : 0);
  while ([0, 6].includes(new Date(t * 1000).getUTCDay())) t += DAY;
  return utcDate(t);
}

/**
 * The intraday bar a story or a trade at `t` stands on: the bar it falls in; between bars (pre-market, overnight) the next one;
 * after the last bar the last; before the first bar, the first if on its New York day, else none.
 */
function barAt(rows: Row[], timeframe: string | null, t: number): number | null {
  const i = atOrBefore(rows, t);
  if (i >= 0 && t < rows[i]!.t + (intradaySeconds(timeframe ?? "") ?? 60)) return i;
  if (i < 0 && rows[0] && NY_DATE.format(t * 1000) < NY_DATE.format(rows[0].t * 1000)) return null;
  return Math.min(i + 1, rows.length - 1);
}

/** Weekdays after `from` up to and including `to`. */
function weekdays(from: string, to: string): number {
  let n = 0;
  for (let t = midnight(from) + DAY; t <= midnight(to); t += DAY) if (![0, 6].includes(new Date(t * 1000).getUTCDay())) n++;
  return n;
}

/**
 * The bar index `date` falls on: a D, W or M bar is its session date's UTC midnight (`axes.ts`), so the last bar
 * starting on or before it; an intraday one, the first bar of that New York day or after. Past the last bar's span,
 * the index it would take, as the time axis counts (`axes.ts` `tAt`): D by the calendar's session dates `ahead`, past
 * them by weekdays, W by weeks, M by months; intraday none. W bars count by the Monday of their week. Before the first
 * bar, null.
 */
export function barOf(rows: Row[], timeframe: string | null, date: string, ahead: string[] = []): number | null {
  if (!rows.length) return null;
  const last = rows.length - 1;
  const lastT = rows[last]!.t;
  if (timeframe === "W") {
    const week = monday(midnight(date));
    if (week < monday(rows[0]!.t)) return null;
    if (week > monday(lastT)) return last + Math.round((week - monday(lastT)) / (7 * DAY));
    let i = last;
    while (i > 0 && monday(rows[i]!.t) > week) i--;
    return i;
  }
  if (timeframe === "D" || timeframe === "M") {
    const t = midnight(date);
    if (t < rows[0]!.t) return null;
    const lastDate = utcDate(lastT);
    const months = (Number(date.slice(0, 4)) - Number(lastDate.slice(0, 4))) * 12 + Number(date.slice(5, 7)) - Number(lastDate.slice(5, 7));
    if (timeframe === "D" && date > lastDate) {
      const k = ahead.findIndex((day) => day >= date);
      return k >= 0 ? last + k + 1 : last + ahead.length + weekdays(ahead.at(-1) ?? lastDate, date);
    }
    if (timeframe === "M" && months > 0) return last + months;
    let i = last;
    while (i > 0 && rows[i]!.t > t) i--;
    return i;
  }
  if (date < NY_DATE.format(rows[0]!.t * 1000)) return null;
  const i = rows.findIndex((row) => NY_DATE.format(row.t * 1000) >= date);
  return i < 0 ? null : i;
}

/** The bar a trade at `t` is marked on: the one it was made in, a D, W or M bar by its session's date, the last where that has none yet; null before the first bar. */
export function tradeBar(rows: Row[], timeframe: string | null, cls: Cls, t: number): number | null {
  const i = INTRADAY(timeframe) ? barAt(rows, timeframe, t) : barOf(rows, timeframe, sessionDate(t, cls));
  return i === null ? null : Math.min(i, rows.length - 1);
}

/**
 * Earnings beat when the kernel's surprise is at or over zero, miss under it; not yet reported and dated after the last
 * bar (`last`) or today on, upcoming. Neutral where nothing served says which: a past quarter with no actual, or no surprise.
 */
export function toneOf(row: Earning, last: string, today: string): Tone {
  if (row.epsActual === null) return row.date > last || row.date >= today ? "upcoming" : "neutral";
  if (row.epsSurprise === null) return "neutral";
  return row.epsSurprise < 0 ? "miss" : "beat";
}

/**
 * The corporate actions asked for: fixed five-year blocks (the kernel's cap, `MAX_ACTIONS_SPAN`) covering the first bar's
 * (`first`) year to the year after `today`'s, so a new bar or a scroll within a block keeps every query, and declared
 * ex-dates ahead arrive.
 */
export function actionsBlocks(first: string, today: string): { from: string; to: string }[] {
  const end = Number(today.slice(0, 4)) + 1;
  const blocks = [];
  for (let year = Math.floor(Number(first.slice(0, 4)) / 5) * 5; year <= end; year += 5) blocks.push({ from: `${year}-01-01`, to: `${year + 4}-12-31` });
  return blocks;
}

/** The blocks' answers as one: their rows in order; null when no block answered rows. */
export function joinActions(answers: unknown[]): { rows: unknown[] } | null {
  const held = answers.flatMap((answer) => {
    const rows = (answer as { rows?: unknown } | null | undefined)?.rows;
    return Array.isArray(rows) ? [rows] : [];
  });
  return held.length ? { rows: held.flat() } : null;
}

/** The last bar's date: a D, W or M bar's UTC, an intraday one's New York. */
export const lastDayOf = (rows: Row[], timeframe: string | null) =>
  rows.length ? (timeframe === "D" || timeframe === "W" || timeframe === "M" ? utcDate(rows.at(-1)!.t) : NY_DATE.format(rows.at(-1)!.t * 1000)) : "";

/**
 * Each event at its bar: `level` 0 sits on the floor, earnings and the rest stacking apart (`RANK`); drawn in order, so a
 * later bar's badge overlaps an earlier one's. None on M.
 */
export function badgesOf(rows: Row[], timeframe: string | null, events: Event[], ahead: string[] = []): Badge[] {
  // The 1M draws none.
  if (timeframe === "M") return [];
  const placed = events.flatMap((event, n) => {
    // An intraday news badge stands on the bar of its time, any other by its date.
    let i = event.kind === "news" && INTRADAY(timeframe) ? barAt(rows, timeframe, event.row.at / 1000) : barOf(rows, timeframe, event.date, ahead);
    // The news badge stands on the last bar at the latest.
    if (event.kind === "news" && i !== null) i = Math.min(i, rows.length - 1);
    return i === null ? [] : [{ ...event, key: `${event.kind}:${event.date}:${n}`, i, level: 0, dx: 0 }];
  });
  placed.sort((a, b) => a.i - b.i || RANK[a.kind] - RANK[b.kind]);
  const earns = (badge: Badge) => badge.kind === "earnings";
  placed.forEach((badge, n) => {
    const below = placed.slice(0, n).findLast((one) => one.i === badge.i && earns(one) === earns(badge));
    if (below) badge.level = below.level + 1;
    if (!earns(badge) && placed.some((one) => one.i === badge.i && earns(one))) badge.dx = badge.kind === "filing" ? BESIDE : OVER;
  });
  return placed;
}

/** The events the answers hold for `symbol`; `last` and `today` date earnings' tones (`toneOf`). */
export function eventsOf(
  symbol: string,
  answers: { earnings: unknown; actions: unknown; news: unknown; insiders?: RowsBody; filings?: RowsBody },
  on: { earnings: boolean; dividends: boolean; splits: boolean; news: boolean; insiders?: boolean; filings?: boolean },
  last: string,
  today: string,
): Event[] {
  const mine = <T extends { symbol: string }>(rows: T[] | null) => (rows ?? []).filter((row) => row.symbol === symbol);
  const latest = on.news ? storiesOf(answers.news)[0] : undefined;
  return [
    ...(on.earnings ? mine(earningsOf(answers.earnings)).map((row): Event => ({ kind: "earnings", date: row.date, tone: toneOf(row, last, today), row })) : []),
    ...(on.dividends ? mine(dividendsOf(answers.actions)).map((row): Event => ({ kind: "dividend", date: row.date, row })) : []),
    ...(on.splits ? mine(splitsOf(answers.actions)).map((row): Event => ({ kind: "split", date: row.date, row })) : []),
    ...(latest ? [{ kind: "news", date: sessionOf(latest.at), row: latest } as Event] : []),
    ...(on.insiders ? insiderDays(rowsOf<Trade>(answers.insiders).filter((row) => row.symbol === symbol)) : []),
    ...(on.filings ? rowsOf<Filing>(answers.filings).flatMap((row): Event[] => (row.filed && row.symbols.includes(symbol) ? [{ kind: "filing", date: row.filed, row }] : [])) : []),
  ];
}

/** The open-market buys and sells (codes P and S) of `rows`, one event per trade date. */
function insiderDays(rows: Trade[]): Event[] {
  const days = Map.groupBy(rows.filter((row) => row.date && (row.code === "P" || row.code === "S")), (row) => row.date!);
  return [...days].map(([date, held]) => ({ kind: "insider", date, rows: held }));
}

/** A day's side: all buys, all sells, or both. */
const sideOf = (rows: Trade[]) => (rows.every((row) => row.code === "P") ? "buy" : rows.every((row) => row.code === "S") ? "sell" : "both");

/** The card date: `Thu 29 Jan '26`. */
export function dateWords(date: string): string {
  const at = new Date(`${date}T12:00:00Z`);
  const part = (opts: Intl.DateTimeFormatOptions) => at.toLocaleDateString("en-US", { timeZone: "UTC", ...opts });
  return `${part({ weekday: "short" })} ${part({ day: "2-digit" })} ${part({ month: "short" })} '${part({ year: "2-digit" })}`;
}

/** A figure as the card prints it: up to `digits` decimals, no trailing zeros. */
const fig = (n: number, digits = 3) => String(Number(n.toFixed(digits)));

/** The event's colour token: earnings by its tone. */
export const colorOf = (badge: Event) =>
  badge.kind === "earnings"
    ? `var(--event-${badge.tone})`
    : badge.kind === "insider"
      ? { buy: "var(--up)", sell: "var(--down)", both: "var(--ink-2)" }[sideOf(badge.rows)]
      : badge.kind === "filing"
        ? badge.row.flags.length
          ? "var(--danger)"
          : "var(--ink-2)"
        : `var(--event-${badge.kind})`;

/** The badge's outline: a house for earnings (a rounded square once upcoming), a ring for the rest. */
function Outline({ event }: { event: Event }) {
  const shape =
    event.kind !== "earnings" ? (
      <circle cx={W / 2} cy={H / 2} r={8.75} />
    ) : event.tone === "upcoming" ? (
      <rect x={1.25} y={1.75} width={W - 2.5} height={H - 3.5} rx={3} />
    ) : (
      <path d={`M1.25 8.25 L${W / 2} 1.25 L${W - 1.25} 8.25 V${H - 1.25} H1.25 Z`} strokeLinejoin="round" />
    );
  return (
    <svg className="ev-shape" width={W} height={H} viewBox={`0 0 ${W} ${H}`} aria-hidden>
      <g className="ev-ring">{shape}</g>
      {shape}
    </svg>
  );
}

function Glyph({ event }: { event: Event }) {
  if (event.kind === "news") return <Zap className="ev-glyph" size={11} strokeWidth={2} aria-hidden />;
  if (event.kind === "filing") return <FileText className="ev-glyph" size={11} strokeWidth={2} aria-hidden />;
  return (
    <span className="ev-glyph" aria-hidden>
      {event.kind === "earnings" ? "E" : event.kind === "dividend" ? "D" : event.kind === "insider" ? { buy: "B", sell: "S", both: "±" }[sideOf(event.rows)] : "S"}
    </span>
  );
}

/** A filing's 8-K items in words: `Results of operations, Exhibits`. */
const itemWords = (row: Filing) => row.items.map((code) => ITEMS[code] ?? code).join(", ");
const SIDE = { buy: "Insider buy", sell: "Insider sell", both: "Insider trades" };
const tradeWords = (row: Trade) =>
  `${row.code === "P" ? "Buy" : "Sell"} · ${row.insider_name} · ${row.shares === null ? "—" : figure(Math.abs(Number(row.shares)), "count")} sh${row.value === null ? "" : ` · ${figure(Math.abs(Number(row.value)))}`}`;

/** An earnings tone in words, the colour's say; none where nothing says which. */
const TONES: Record<Tone, string> = { beat: " beat", miss: " miss", upcoming: " upcoming", neutral: "" };
const flagged = (event: Event) => event.kind === "filing" && event.row.flags.length > 0;

export const nameOf = (event: Event) =>
  event.kind === "filing"
    ? `${event.row.form}${flagged(event) ? ", flagged" : ""}, ${itemWords(event.row) || titleOf(event.row)}, ${dateWords(event.date)}`
    : event.kind === "insider"
      ? `${SIDE[sideOf(event.rows)]}, ${event.rows.length === 1 ? event.rows[0]!.insider_name : `${event.rows.length} trades`}, ${dateWords(event.date)}`
      : event.kind === "earnings"
        ? `Earnings${TONES[event.tone]}, ${dateWords(event.date)}`
        : event.kind === "dividend"
          ? `Dividend, ${dateWords(event.date)}`
          : event.kind === "split"
            ? `Split, ${dateWords(event.date)}`
            : "Latest updates";

/** The badge's tooltip: an earnings tone, a filing's items (flagged says so), each of a day's insider trades on its line. */
export const tipOf = (event: Event) =>
  event.kind === "earnings"
    ? event.tone === "neutral"
      ? undefined
      : `Earnings${TONES[event.tone]}`
    : event.kind === "filing"
      ? `${event.row.form}${flagged(event) ? " (flagged)" : ""}: ${itemWords(event.row) || titleOf(event.row)}`
      : event.kind === "insider"
        ? event.rows.map(tradeWords).join("\n")
        : undefined;

export default function Events({
  item,
  rows,
  timeframe,
  x,
  width,
  top,
  floor,
  camera,
  on,
  ahead,
}: {
  /** An equity's item; anything else reads none. */
  item: string | null;
  rows: Row[];
  timeframe: string | null;
  x: (i: number) => number;
  width: number;
  /** The price pane's top and foot, in the plot's px. */
  top: number;
  floor: number;
  camera: Signal;
  on: { earnings: boolean; dividends: boolean; splits: boolean; news: boolean; insiders: boolean; filings: boolean };
  /** A 1D chart's session dates after its last bar (`barOf`). */
  ahead: string[];
}) {
  useCamera(camera, true);
  const symbol = item === null ? null : textOf(item);
  const sym = item ? symbolsWord(item) : null;
  const first = rows[0] ? utcDate(rows[0].t) : null;
  const today = NY_DATE.format(Date.now());
  // The loaded bars' span through the next quarter, where an upcoming report is dated.
  const earnings = useRows("earnings", sym && first && on.earnings ? `${sym}&from=${first}&to=${addDays(today, 120)}` : null).data;
  const blocks = sym && first && (on.dividends || on.splits) ? actionsBlocks(first, today) : [];
  const answered = useRowsEach(blocks.map(({ from, to }) => ({ product: "corporate_actions", query: `${sym}&from=${from}&to=${to}` })));
  // Joined anew only when a block's answer changes: `useRowsEach` hands a new array each render.
  const joined = useRef<{ datas: unknown[]; rows: ReturnType<typeof joinActions> } | null>(null);
  const datas = answered.map((one) => one.data);
  if (!joined.current || joined.current.datas.length !== datas.length || datas.some((one, k) => one !== joined.current!.datas[k])) joined.current = { datas, rows: joinActions(datas) };
  const actions = joined.current.rows;
  const news = useRows("news", symbol && on.news ? latestNews(symbol, 200) : null).data;
  // The last year's (the read's span absent `from`) open-market trades: awards and tax withholding say nothing of a view.
  const insiders = useRows("insider_trades", sym && on.insiders ? `${sym}&kinds=buy,sell` : null).data;
  const filings = useRows("filings", sym && on.filings ? `${sym}&forms=8-K` : null).data;
  const badges = useMemo(
    () => (symbol ? badgesOf(rows, timeframe, eventsOf(symbol, { earnings, actions, news, insiders, filings }, on, lastDayOf(rows, timeframe), today), ahead) : []),
    [symbol, rows, timeframe, earnings, actions, news, insiders, filings, on.earnings, on.dividends, on.splits, on.news, on.insiders, on.filings, ahead, today],
  );
  const [lit, setLit] = useState<string | null>(null);
  /** The badge whose card is open, closed by another symbol or timeframe; the story read, closed by another symbol. */
  const [open, setOpen] = useScoped<string | null>(`${symbol} ${timeframe}`, null);
  const [story, setStory] = useScoped<number | null>(symbol, null);
  const card = useRef<HTMLDivElement>(null);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (open === null) return;
    card.current?.focus();
    // Escape from inside the card hands focus back to its badge rather than dropping it on the page.
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (card.current?.contains(document.activeElement)) root.current?.querySelector<HTMLElement>('.ev-badge[aria-expanded="true"]')?.focus();
      setOpen(null);
    };
    const press = (event: PointerEvent) => {
      const at = event.target as Element | null;
      if (!card.current?.contains(at) && !at?.closest?.(".ev-badge")) setOpen(null);
    };
    document.addEventListener("keydown", key);
    document.addEventListener("pointerdown", press, true);
    return () => {
      document.removeEventListener("keydown", key);
      document.removeEventListener("pointerdown", press, true);
    };
  }, [open]);

  if (!badges.length) return null;
  const opened = badges.find((badge) => badge.key === open) ?? null;
  return (
    <div ref={root} className="events" data-eid="pane.events" data-badges={badges.length}>
      {badges.map((badge) => {
        const cx = x(badge.i);
        if (cx < -W || cx > width + W) return null;
        const bottom = floor - FOOT - badge.level * STEP;
        const shown = badge.key === lit || badge.key === open;
        return [
          (shown || (badge.kind === "earnings" && badge.tone === "upcoming")) && (
            <i className="ev-line" key={`${badge.key}:line`} style={{ left: Math.round(cx + badge.dx), top, height: Math.max(0, bottom - H - top), color: colorOf(badge) }} />
          ),
          <button
            type="button"
            key={badge.key}
            className="ev-badge"
            data-eid="pane.event"
            data-kind={badge.kind}
            data-tone={badge.kind === "earnings" ? badge.tone : undefined}
            data-level={badge.level}
            data-on={shown}
            aria-label={nameOf(badge)}
            data-tip={badge.key === open ? undefined : tipOf(badge)}
            data-tip-side="top"
            aria-haspopup="dialog"
            aria-expanded={badge.key === open}
            style={{ left: Math.round(cx - W / 2 + badge.dx), top: bottom - H, color: colorOf(badge), zIndex: shown ? 2 : undefined }}
            onPointerDown={(event) => event.stopPropagation()}
            onPointerEnter={() => setLit(badge.key)}
            onPointerLeave={() => setLit((was) => (was === badge.key ? null : was))}
            onClick={() => setOpen((was) => (was === badge.key ? null : badge.key))}
          >
            <Outline event={badge} />
            <Glyph event={badge} />
          </button>,
        ];
      })}
      {opened && item && (
        <Float
          ref={card}
          className="ev-card"
          data-eid="pane.event.card"
          data-kind={opened.kind}
          role="dialog"
          tabIndex={-1}
          aria-label={nameOf(opened)}
          style={{ left: Math.round(Math.min(Math.max(x(opened.i) - CARD_W / 2, 0), width - CARD_W)), bottom: `calc(100% - ${floor - CARD_FOOT}px)`, "--c": colorOf(opened) } as CSSProperties}
          onPointerDown={(event) => event.stopPropagation()}
        >
          <Card
            event={opened}
            item={item}
            onStory={() => {
              setOpen(null);
              setStory(0);
            }}
          />
        </Float>
      )}
      <Article rows={storiesOf(news)} at={story} onAt={setStory} />
    </div>
  );
}

const Line = ({ label, children, tone }: { label: ReactNode; children: ReactNode; tone?: "up" | "down" }) => (
  <div className="ev-row" data-tone={tone}>
    <span>{label}</span>
    <span className="num">{children}</span>
  </div>
);

function Head({ event, title }: { event: Event; title: string }) {
  return (
    <div className="ev-head">
      <span className="ev-mark" data-kind={event.kind}>
        <Outline event={event} />
        <Glyph event={event} />
      </span>
      <span className="ev-title">{title}</span>
    </div>
  );
}

function Card({ event, item, onStory }: { event: Event; item: string; onStory: () => void }) {
  const now = useNow(30_000);
  const symbol = textOf(item);
  if (event.kind === "earnings") {
    const { row, tone } = event;
    const upcoming = tone === "upcoming";
    const { epsSurprise: surprise, epsSurprisePct: pct, revenueSurprise, revenueSurprisePct } = row;
    return (
      <>
        <Head event={event} title="Earnings & Revenue" />
        <Act className="ev-act ev-call" disabled data-tip="No earnings call is served yet">
          {!upcoming && <Play size={14} strokeWidth={1.75} />}
          Earnings call
        </Act>
        <div className="ev-rows">
          <Line label={upcoming ? "Estimated date" : "Date"}>
            {upcoming && "≈ "}
            {dateWords(row.date)}
            {upcoming ? null : row.session === "pre" ? <Sun size={14} strokeWidth={1.75} aria-label="Before the open" /> : row.session === "post" ? <Moon size={14} strokeWidth={1.75} aria-label="After the close" /> : null}
          </Line>
        </div>
        {/* A past quarter shows both figures, "—" where none is served; an upcoming one its estimate alone. Revenue likewise. */}
        {(!upcoming || row.epsEstimate !== null) && (
          <div className="ev-rows">
            <div className="ev-sec">Earnings</div>
            {!upcoming && <Line label="Reported">{row.epsActual === null ? "—" : fig(row.epsActual)}</Line>}
            <Line label="Estimate">{row.epsEstimate === null ? "—" : fig(row.epsEstimate)}</Line>
            {surprise !== null && (
              <Line label="Surprise" tone={surprise < 0 ? "down" : "up"}>
                {fig(surprise)}
                {pct === null ? "" : ` (${pct.toFixed(2)}%)`}
              </Line>
            )}
          </div>
        )}
        {(!upcoming || row.revenueEstimate !== null) && (
          <div className="ev-rows">
            <div className="ev-sec">Revenue</div>
            {!upcoming && (
              <Line label="Reported">
                <Big n={row.revenueActual} />
              </Line>
            )}
            <Line label="Estimate">
              <Big n={row.revenueEstimate} />
            </Line>
            {revenueSurprise !== null && (
              <Line label="Surprise" tone={revenueSurprise < 0 ? "down" : "up"}>
                <Big n={revenueSurprise} />
                {revenueSurprisePct === null ? "" : ` (${revenueSurprisePct.toFixed(2)}%)`}
              </Line>
            )}
          </div>
        )}
        <Act className="ev-act" onClick={() => void run("reference.showFinancials@1", { item, tab: "Earnings" })}>
          See all {symbol} earnings
        </Act>
      </>
    );
  }
  if (event.kind === "dividend") {
    const { row } = event;
    return (
      <>
        <Head event={event} title="Dividends" />
        <div className="ev-rows">
          <Line label="Ex-dividend date">{dateWords(row.date)}</Line>
          <Line label="Amount">{fig(row.amount, 4)}</Line>
          {row.paid && <Line label="Payment date">{dateWords(row.paid)}</Line>}
        </div>
        <Act className="ev-act" onClick={() => void run("reference.showFinancials@1", { item, tab: "Dividends" })}>
          See all {symbol} dividends
        </Act>
      </>
    );
  }
  if (event.kind === "split") {
    const { row } = event;
    return (
      <>
        <Head event={event} title={`Split: ${fig(row.to)}/${fig(row.from)}`} />
        <div className="ev-rows">
          <div className="ev-row">{dateWords(row.date)}</div>
        </div>
        <Act className="ev-act" onClick={() => void run("reference.showFinancials@1", { item })}>
          See all {symbol} financials
        </Act>
      </>
    );
  }
  if (event.kind === "filing") {
    const { row } = event;
    return (
      <>
        <Head event={event} title={`${row.form}: ${titleOf(row)}`} />
        <div className="ev-rows">
          <Line label="Filed">{dateWords(event.date)}</Line>
          {row.items.map((code) => (
            <Line key={code} label={`Item ${code}`}>
              {ITEMS[code] ?? code}
            </Line>
          ))}
        </div>
        <Act className="ev-act" onClick={() => void run("reference.showFilings@1", { page: "filings", symbol })}>
          See all {symbol} filings
        </Act>
      </>
    );
  }
  if (event.kind === "insider") {
    return (
      <>
        <Head event={event} title={SIDE[sideOf(event.rows)]} />
        <div className="ev-rows">
          <Line label="Date">{dateWords(event.date)}</Line>
        </div>
        {event.rows.map((row) => (
          <div key={`${row.accession}:${row.line}`} className="ev-rows">
            <Line label="Insider">{row.insider_name}</Line>
            {row.insider_role && <Line label="Role">{row.insider_role}</Line>}
            <Line label="Shares">{row.shares === null ? "—" : figure(Math.abs(Number(row.shares)), "count")}</Line>
            <Line label={row.code === "P" ? "Bought" : "Sold"} tone={row.code === "P" ? "up" : "down"}>
              {row.value === null ? "—" : figure(Math.abs(Number(row.value)))}
            </Line>
          </div>
        ))}
        <Act className="ev-act" onClick={() => void run("reference.showFilings@1", { page: "insiders", symbol })}>
          See all {symbol} insider trades
        </Act>
      </>
    );
  }
  const { row } = event;
  return (
    <>
      <Head event={event} title="Latest updates" />
      <div className="ev-news">
        <button type="button" className="ev-story" data-eid="pane.event.story" onClick={onStory}>
          <span className="ev-meta">
            <span className="ev-tag">News</span>
            {` · ${ago(row.at, now)}${row.provider ? ` · ${row.provider}` : ""}`}
          </span>
          <span className="ev-headline">{row.headline}</span>
        </button>
        <button type="button" className="ev-more" onClick={() => void run("reference.showNews@1", symbol)}>
          See all ›
        </button>
      </div>
    </>
  );
}
