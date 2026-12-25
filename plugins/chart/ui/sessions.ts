// Which bars fall outside regular hours, as index runs the pane shades. Pure:
// the bars' instants, the class and the kernel's sessions in, the runs out. The
// hours are the kernel's `read/calendar/<class>`, the one calendar its alerts
// and strategies share, so a half day shades from its 13:00 close and an
// equity's overnight is the 8 hours before a session's pre-market.
import type { Session as View } from "@taji/kit/state/item";
import { DATED, occOption, rootOf as continuousRoot, type Cls } from "@taji/kit/chart/instrument";
import type { Row } from "@taji/plugin";

export type Band = { kind: "pre" | "post" | "overnight" | "eth" | "closed"; i0: number; i1: number }; // i1 inclusive

/** One session day as `read/calendar/<class>` answers it. */
export type Session = {
  date: string;
  open_utc: number;
  close_utc: number;
  ext_open_utc: number | null;
  ext_close_utc: number | null;
  early: boolean;
};
export type CalendarNode = { calendar: string; sessions: Session[] };

/** The kernel answers at most this many days a read. */
const SPAN = 400;

const DAY = new Intl.DateTimeFormat("en-CA", { timeZone: "America/New_York" });

/** The New York date `t` falls on, `yyyy-mm-dd`, by the UTC hour: a pane of 1m bars formats once an hour, not once a bar. */
const days = new Map<number, string>();
function dayAt(t: number): string {
  const hour = Math.floor(t / 3600);
  let day = days.get(hour);
  if (day === undefined) {
    day = DAY.format(new Date(hour * 3_600_000));
    days.set(hour, day);
  }
  return day;
}

/**
 * The calendar read the rows need, `null` for a crypto pair, an index or a forex pair (no
 * hours to be out of): whole New York months around the first and last bar, so
 * a live bar or a page of history inside the same month reads the cached
 * answer; the last `SPAN` days of that when the rows reach further. A dated
 * future or future option reads its root's own hours, an option its root's and expiry's.
 */
export function calendarPath(rows: Row[], cls: Cls, symbol = ""): string | null {
  if (cls === "crypto" || cls === "index" || cls === "forex" || rows.length === 0) return null;
  const last = dayAt(rows.at(-1)!.t);
  const end = new Date(Date.UTC(Number(last.slice(0, 4)), Number(last.slice(5, 7)), 0));
  const floor = new Date(end.getTime() - (SPAN - 1) * 86_400_000).toISOString().slice(0, 10);
  const first = `${dayAt(rows[0]!.t).slice(0, 7)}-01`;
  return `calendar/${cls}?from=${first > floor ? first : floor}&to=${end.toISOString().slice(0, 10)}${rootOf(cls, symbol)}`;
}

/** Whose hours the calendar is read by: a dated or continuous future's or a future option's root, an OCC option's root and expiry, else none. */
function rootOf(cls: Cls, symbol: string): string {
  const option = cls === "option" ? occOption(symbol)?.instrument : undefined;
  if (option && "Option" in option) return `&root=${option.Option.root}&expiry=${option.Option.expiry}`;
  const text = symbol.split(" ")[0]!;
  const continuous = /^@|\.c\.\d+$|\d+!$/.test(text) ? continuousRoot(text) : undefined;
  const root = cls === "future" || cls === "future_option" ? (DATED.exec(text)?.[1] ?? continuous) : undefined;
  return root ? `&root=${root}` : "";
}

/** The calendar read a forming daily bar of `day` (`yyyy-mm-dd`) of `symbol` counts to its close by; `null` for a pair (the kernel keeps none) and an index. */
export function closePath(cls: Cls, day: string, symbol = ""): string | null {
  if (cls === "crypto" || cls === "forex" || cls === "index") return null;
  return `calendar/${cls}?from=${day}&to=${day}${rootOf(cls, symbol)}`;
}

/**
 * The calendar read a 1D chart's future needs, the sessions on from its last bar's date (a D bar is its session date's
 * UTC midnight), the kernel's 400 days at most; `null` where the kernel keeps no calendar (a pair).
 */
export function aheadPath(rows: Row[], cls: Cls, symbol = ""): string | null {
  if (cls === "crypto" || cls === "forex" || rows.length === 0) return null;
  const from = rows.at(-1)!.t * 1000 + 86_400_000;
  const day = (ms: number) => new Date(ms).toISOString().slice(0, 10);
  return `calendar/${cls}?from=${day(from)}&to=${day(from + (SPAN - 1) * 86_400_000)}${rootOf(cls, symbol)}`;
}

/**
 * By the bar's start against its New York day's session: an equity's bars
 * inside the extended session are `pre` before the open and `post` from the
 * close (an option's calendar has none); an equity's in the 8 hours before a session's
 * pre-market `overnight` (as `marketAt`, so a weekend or a holiday's eve is
 * not); other bars outside it bare. A future's outside the cash session are
 * `eth`. A day the calendar does not list is `closed`; a day outside the
 * read's range is not shaded.
 */
function kindAt(t: number, cls: Cls, sessions: Map<string, Session>, from: string, to: string): Band["kind"] | null {
  const day = dayAt(t);
  if (day < from || day > to) return null;
  const session = sessions.get(day);
  if (cls === "equity") {
    const next = session && session.ext_open_utc !== null && t < session.ext_open_utc ? session : sessions.get(shiftDate(day, 1));
    if (next?.ext_open_utc != null && t >= next.ext_open_utc - OVERNIGHT && t < next.ext_open_utc) return "overnight";
  }
  if (!session) return "closed";
  if (t >= session.open_utc && t < session.close_utc) return null;
  if (cls === "future" || cls === "future_option") return "eth";
  if (session.ext_open_utc === null || session.ext_close_utc === null) return null;
  if (t < session.ext_open_utc || t >= session.ext_close_utc) return null;
  return t < session.open_utc ? "pre" : "post";
}

/** Consecutive bars of one out-of-hours kind, as one band each; none until `calendar`, the answer to `calendarPath`, is read. */
export function sessionBands(rows: Row[], cls: Cls, calendar: CalendarNode | undefined): Band[] {
  const path = calendarPath(rows, cls);
  if (!path || !calendar) return [];
  const query = new URLSearchParams(path.slice(path.indexOf("?")));
  const [from, to] = [query.get("from")!, query.get("to")!];
  const sessions = new Map(calendar.sessions.map((s) => [s.date, s]));
  const bands: Band[] = [];
  let open: Band | null = null;
  rows.forEach((row, i) => {
    const kind = kindAt(row.t, cls, sessions, from, to);
    if (open && open.kind === kind) {
      open.i1 = i;
      return;
    }
    open = kind ? { kind, i0: i, i1: i } : null;
    if (open) bands.push(open);
  });
  return bands;
}

export type Market = "open" | "pre" | "post" | "overnight" | "closed";
/** What ends the market's state: the regular session (`post` when post-market follows it), the extended one, or the next open (`pre` when pre-market leads it). */
export type MarketEvent = "post" | "close" | "open" | "pre";

/** An equity's overnight session: 20:00 ET to the next session's 04:00 pre-market, the 8 hours before it. */
const OVERNIGHT = 8 * 3600;

/** The calendar read of `from` to `to` (`yyyy-mm-dd`) a class's, a dated future's or an option's market status needs; null for a class whose hours are `hoursOf`'s or that has none. */
export function hoursPath(cls: Cls, symbol: string, from: string, to: string): string | null {
  if (cls !== "equity" && cls !== "option" && cls !== "future" && cls !== "future_option") return null;
  return `calendar/${cls}?from=${from}&to=${to}${rootOf(cls, symbol)}`;
}

/** The calendar read the market status needs: `now`'s New York day and the week after, so the next session is in it. */
export const nowPath = (now: number, cls: Cls, symbol = ""): string | null => hoursPath(cls, symbol, dayAt(now), dayAt(now + 8 * 86_400));

/** Whether a future's root trades one session, its calendar keeping no Globex day apart from it (livestock), as an index keeps none: no RTH/ETH to pick. */
export const oneSession = (calendar: CalendarNode): boolean => calendar.sessions.length > 0 && calendar.sessions.every((s) => s.ext_open_utc === null);

/** The hours a market is open by: a future's whole Globex day (its `ext_*`) as its session, as the status tells it, else the calendar as read. */
export function tradingHours(calendar: CalendarNode, cls: Cls): CalendarNode {
  if (cls !== "future" && cls !== "future_option") return calendar;
  const sessions = calendar.sessions.map((s) => ({ ...s, open_utc: s.ext_open_utc ?? s.open_utc, close_utc: s.ext_close_utc ?? s.close_utc, ext_open_utc: null, ext_close_utc: null }));
  return { ...calendar, sessions };
}

/** The futures exchanges told in New York, not CME's Chicago (NYMEX:CL1!, COMEX:GC1!). */
const NEW_YORK_FUTURES = new Set(["NYMEX", "COMEX"]);

/** Where a class's day is told, the exchange timezone: Chicago for a future but NYMEX's and COMEX's, UTC (named bare) for a crypto pair, else New York. */
function zoneOf(cls: Cls, exchange: string | null = null): { tz: string; city: string | null } {
  if ((cls === "future" || cls === "future_option") && !NEW_YORK_FUTURES.has(exchange ?? "")) return { tz: "America/Chicago", city: "Chicago" };
  return cls === "crypto" ? { tz: "UTC", city: null } : { tz: "America/New_York", city: "New York" };
}

const shiftDate = (date: string, days: number) => new Date(Date.parse(`${date}T00:00Z`) + days * 86_400_000).toISOString().slice(0, 10);

/**
 * The hours the window knows itself, a crypto pair's, which the kernel's calendar does not keep: its UTC days from the
 * day before `now` to the week after, 00:00 to 24:00. Null for any other class.
 */
export function hoursOf(now: number, cls: Cls): CalendarNode | null {
  if (cls !== "crypto") return null;
  const today = Math.floor(now / 86_400) * 86_400;
  const sessions: Session[] = [];
  for (let d = -1; d <= 8; d++) {
    const open = today + d * 86_400;
    sessions.push({ date: new Date(open * 1000).toISOString().slice(0, 10), open_utc: open, close_utc: open + 86_400, ext_open_utc: null, ext_close_utc: null, early: false });
  }
  return { calendar: "crypto", sessions };
}

/**
 * The market status at `now`: an equity's extended hours are its pre-
 * and post-market, the 8 hours before a session's pre-market its overnight
 * (so a weekend or a holiday's eve stays closed); `event` is what ends the
 * state, at `at`, null where the read holds no later session.
 */
export function marketAt(now: number, cls: Cls, calendar: CalendarNode): { market: Market; event: MarketEvent | null; at: number | null } {
  const sessions = calendar.sessions.toSorted((a, b) => a.open_utc - b.open_utc);
  const start = (s: Session) => s.ext_open_utc ?? s.open_utc;
  const end = (s: Session) => s.ext_close_utc ?? s.close_utc;
  const today = sessions.find((s) => now >= start(s) && now < end(s));
  if (today && now >= today.open_utc && now < today.close_utc)
    return end(today) === today.close_utc ? { market: "open", event: "close", at: today.close_utc } : { market: "open", event: "post", at: today.close_utc };
  if (today) return now < today.open_utc ? { market: "pre", event: "open", at: today.open_utc } : { market: "post", event: "close", at: end(today) };
  const next = sessions.find((s) => start(s) > now);
  if (!next) return { market: "closed", event: null, at: null };
  if (cls === "equity" && next.ext_open_utc !== null)
    return now >= next.ext_open_utc - OVERNIGHT
      ? { market: "overnight", event: "pre", at: next.ext_open_utc }
      : { market: "closed", event: "open", at: next.ext_open_utc - OVERNIGHT };
  return next.ext_open_utc !== null ? { market: "closed", event: "pre", at: next.ext_open_utc } : { market: "closed", event: "open", at: start(next) };
}

export type Extended = { market: "pre" | "post" | "overnight"; price: number };

/**
 * The extended-session price tag: the last trade, while `now` is in pre-market, post-market or overnight
 * and the trade was made in that same session; null otherwise, so a feed with no overnight trade shows none.
 */
export function extendedAt(now: number, trade: { price: number; at: number } | null, cls: Cls, calendar: CalendarNode): Extended | null {
  const state = marketAt(now, cls, calendar);
  if (!trade || (state.market !== "pre" && state.market !== "post" && state.market !== "overnight")) return null;
  const made = marketAt(trade.at, cls, calendar);
  return made.market === state.market && made.at === state.at ? { market: state.market, price: trade.price } : null;
}

/**
 * The extended-session price tag, drawn where the bars do not carry those hours: D, W, M, and an intraday
 * `regular` view for pre- and post-market; overnight everywhere but an intraday `24h` view, whose bars hold it.
 */
export function extendedTagged(market: Market | undefined, session: View | null | undefined, daily: boolean): boolean {
  if (market === "overnight") return daily || session !== "24h";
  return (market === "pre" || market === "post") && (daily || session === "regular");
}

/** The session an instant falls to, by its date: a crypto pair's UTC day, else New York's, a future's from 18:00 the evening
 *  before, a forex pair's from 17:00, and an equity's from its `overnight` open at 20:00. */
export function sessionDate(t: number, cls: Cls, overnight = cls === "equity"): string {
  if (cls === "crypto") return new Date(t * 1000).toISOString().slice(0, 10);
  const early = cls === "future" || cls === "future_option" ? 6 : cls === "forex" ? 7 : overnight ? 4 : 0;
  return dayAt(t + early * 3600);
}

/**
 * The bars that open a new session, the session breaks: a new New York day, an equity 24h view's day from
 * its overnight open (20:00 ET, off `calendar`), a crypto pair's UTC day, a forex pair's from 17:00 New York, a
 * future's first bar from a Globex open off its root's `calendar` (`ext_open_utc`); with none read, and before its
 * first day (the read is 400 days at most), 20:00 ET for an equity 24h view and 18:00 ET for a future.
 */
export function sessionBreaks(rows: Row[], cls: Cls, session: View | null | undefined, calendar?: CalendarNode): number[] {
  const futures = cls === "future" || cls === "future_option";
  const overnight = cls === "equity" && session === "24h";
  const open = (s: Session) => (s.ext_open_utc ?? s.open_utc) - (overnight ? OVERNIGHT : 0);
  const opens = (futures || overnight) && calendar ? calendar.sessions.map(open).toSorted((a, b) => a - b) : null;
  const breaks: number[] = [];
  let next = 0;
  for (let i = 1; i < rows.length; i++) {
    const [was, t] = [rows[i - 1]!.t, rows[i]!.t];
    if (!opens || t < opens[0]!) {
      if (sessionDate(t, cls, overnight) !== sessionDate(was, cls, overnight)) breaks.push(i);
      continue;
    }
    while (next < opens.length && opens[next]! <= was) next++;
    if (next < opens.length && opens[next]! <= t) breaks.push(i);
  }
  return breaks;
}

/** A stretch of the exchange's day: `from` and `to` its fractions of the day, `start` and `end` whether they are the session's own edges rather than midnight's cut. */
export type Span = { kind: Market; from: number; to: number; start: boolean; end: boolean };
/** The session timeline (its card's `FullSessionScheduleRenderer`): `now`'s day in the exchange's zone as spans, `now` as a fraction of it, the edges `marks` names under it, and the zone. */
export type DayLine = { day: string; spans: Span[]; now: number; marks: { at: number; title: string }[]; zone: string };

const walls = new Map<string, Intl.DateTimeFormat>();
/** `t` on `tz`'s wall: its date, minutes past midnight, weekday, and offset east of UTC in seconds and as `UTC-5`. */
function wall(t: number, tz: string) {
  let format = walls.get(tz);
  if (!format) {
    format = new Intl.DateTimeFormat("en-CA", { timeZone: tz, hourCycle: "h23", year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", weekday: "short", timeZoneName: "shortOffset" });
    walls.set(tz, format);
  }
  const part = Object.fromEntries(format.formatToParts(new Date(t * 1000)).map((p) => [p.type, p.value]));
  const [, sign, hours = "0", mins = "0"] = /([+-])(\d+)(?::(\d+))?/.exec(part.timeZoneName!) ?? [];
  const offset = (sign === "-" ? -1 : 1) * (Number(hours) * 3600 + Number(mins) * 60);
  return { date: `${part.year}-${part.month}-${part.day}`, minutes: Number(part.hour) * 60 + Number(part.minute), weekday: part.weekday!, offset, label: part.timeZoneName!.replace("GMT", "UTC") };
}
const hhmm = (minutes: number) => `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;

/**
 * The day's timeline, in the exchange's zone: an equity's overnight, pre-market, session and
 * post-market off the calendar, the gaps closed; marks are the ends of the span `now` is in that are the session's
 * own (a closed span's always), so a span cut at midnight marks only its other end, and a crypto pair's UTC day,
 * its own session, both.
 */
export function dayLine(now: number, cls: Cls, calendar: CalendarNode, exchange: string | null = null): DayLine {
  const { tz, city } = zoneOf(cls, exchange);
  const today = wall(now, tz);
  const midnight = Date.parse(`${today.date}T00:00Z`);
  /** `t` in days from the start of today, unclamped. */
  const day = (t: number) => {
    const at = wall(t, tz);
    return (Date.parse(`${at.date}T00:00Z`) - midnight) / 86_400_000 + at.minutes / 1440;
  };
  const runs: { kind: Market; a: number; b: number }[] = calendar.sessions.flatMap((s) => [
    ...(cls === "equity" && s.ext_open_utc !== null ? [{ kind: "overnight" as const, a: s.ext_open_utc - OVERNIGHT, b: s.ext_open_utc }] : []),
    ...(s.ext_open_utc !== null ? [{ kind: "pre" as const, a: s.ext_open_utc, b: s.open_utc }] : []),
    { kind: "open" as const, a: s.open_utc, b: s.close_utc },
    ...(s.ext_close_utc !== null ? [{ kind: "post" as const, a: s.close_utc, b: s.ext_close_utc }] : []),
  ]);
  const lit = runs
    .map((run) => ({ kind: run.kind, a: day(run.a), b: day(run.b) }))
    .map(({ kind, a, b }) => ({ kind, from: Math.max(0, a), to: Math.min(1, b), start: a >= 0, end: b <= 1 }))
    .filter((run) => run.to > run.from)
    .toSorted((x, y) => x.from - y.from);
  const spans: Span[] = [];
  let edge = 0;
  for (const run of [...lit, { kind: "closed" as const, from: 1, to: 1, start: true, end: true }]) {
    if (run.from > edge) spans.push({ kind: "closed", from: edge, to: run.from, start: true, end: true });
    if (run.to > run.from) spans.push(run);
    edge = Math.max(edge, run.to);
  }
  const at = today.minutes / 1440;
  const inside = spans.find((span) => span.from <= at && span.to >= at);
  const ends = inside ? [inside.start || inside.kind === "closed" ? inside.from : null, inside.end || inside.kind === "closed" ? inside.to : null] : [];
  const marks = ends.flatMap((f) => (f === null ? [] : [{ at: f, title: hhmm(Math.round(f * 1440)) }]));
  return { day: today.weekday, spans, now: at, marks, zone: city ? `${city} (${today.label})` : tz };
}

