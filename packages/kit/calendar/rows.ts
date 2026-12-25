// The Calendars panel's rows and the chart's event badges', and the seam to the kernel: `earningsOf`, `dividendsOf`,
// `splitsOf`, `economicOf` and `iposOf` map a `get/earnings`, `get/corporate_actions`, `get/economic` and `get/ipos`
// answer to rows. Dates are `YYYY-MM-DD` and times `HH:MM` in the display zone.
import { compact } from "../desk/figures";
import { decimalNumber } from "../state/arrow";

export type Tab = "economic" | "earnings" | "dividends" | "ipo";

export type Earning = {
  date: string;
  /** Before the open (`pre`) or after the close (`post`). */
  session: "pre" | "post" | null;
  symbol: string;
  /** The kernel's item of `symbol` (`equity:AAPL`). */
  item: string;
  name: string | null;
  primary: boolean;
  /** The company's own year and period (`Q3`) the report covers; null where no provider states them. */
  fiscalYear: number | null;
  fiscalPeriod: string | null;
  epsEstimate: number | null;
  epsActual: number | null;
  /** The kernel's `eps_surprise` (actual less estimate) and `eps_surprise_pct` (of the estimate's magnitude); null where either is. */
  epsSurprise: number | null;
  epsSurprisePct: number | null;
  /** UTC seconds the figures were known; null where the row carries none. */
  knowableUtc: number | null;
  /** Each revenue figure as its provider states it (`revenue_*_provider`); the kernel's `revenue_surprise` and `revenue_surprise_pct` only where one provider gave both. */
  revenueEstimate: number | null;
  revenueActual: number | null;
  revenueSurprise: number | null;
  revenueSurprisePct: number | null;
};

/** A cash dividend by its ex-date (`date`), `amount` a share in `currency`. */
export type Dividend = {
  date: string;
  symbol: string;
  item: string;
  name: string | null;
  primary: boolean;
  amount: number;
  currency: string | null;
  paid: string | null;
  recorded: string | null;
  declared: string | null;
  yield: number | null;
};
/** A Dividends tab row: a cash dividend, or a split on its ex-date (`split` its label, `amount` null). */
export type Payout = Omit<Dividend, "amount"> & { amount: number | null; split: string | null };

type Row = Record<string, unknown>;
const DATE = /^\d{4}-\d{2}-\d{2}$/;
const str = (v: unknown): string | null => (typeof v === "string" && v.trim() ? v : null);
const dayOf = (v: unknown): string | null => (typeof v === "string" && DATE.test(v) ? v : null);

function rowsOf<T>(answer: unknown, one: (row: Row) => T | null): T[] | null {
  const rows = (answer as { rows?: unknown } | null)?.rows;
  if (!Array.isArray(rows)) return null;
  const out = rows.flatMap((row) => {
    const mapped = row && typeof row === "object" ? one(row as Row) : null;
    return mapped ? [mapped] : [];
  });
  return out.length ? out : null;
}

/** A `get/earnings` answer's quarters (each row `{symbol, item, name, primary, report_date, timing, fiscal_year, fiscal_period, eps_estimate, eps_actual, eps_surprise, eps_surprise_pct, revenue_estimate, revenue_actual, revenue_surprise, revenue_surprise_pct}`, `timing` `bmo` or `amc`); null when none. */
export function earningsOf(answer: unknown): Earning[] | null {
  return rowsOf(answer, (row) => {
    const symbol = str(row.symbol);
    const item = str(row.item);
    const date = str(row.report_date);
    if (!symbol || !item || !date || !DATE.test(date)) return null;
    return {
      date,
      session: row.timing === "bmo" ? "pre" : row.timing === "amc" ? "post" : null,
      symbol,
      item,
      name: str(row.name),
      primary: row.primary === true,
      fiscalYear: typeof row.fiscal_year === "number" ? row.fiscal_year : null,
      fiscalPeriod: str(row.fiscal_period),
      epsEstimate: decimalNumber(row.eps_estimate),
      epsActual: decimalNumber(row.eps_actual),
      epsSurprise: decimalNumber(row.eps_surprise),
      epsSurprisePct: decimalNumber(row.eps_surprise_pct),
      knowableUtc: typeof row.knowable_utc === "number" ? row.knowable_utc : null,
      revenueEstimate: decimalNumber(row.revenue_estimate),
      revenueActual: decimalNumber(row.revenue_actual),
      revenueSurprise: decimalNumber(row.revenue_surprise),
      revenueSurprisePct: decimalNumber(row.revenue_surprise_pct),
    };
  });
}

/** Whether `row` is still to report: no EPS yet, and dated `today` or on. */
export const isAhead = (row: Earning, today: string): boolean => row.epsActual === null && row.date >= today;

/** A `get/corporate_actions` answer's cash dividends (ISO 15022 `caev` `DVCA`: `ex_date`, `pay_date`, `record_date`, `announce_date`, `amount`, `currency`, `name`, `primary`); null when none. */
export function dividendsOf(answer: unknown): Dividend[] | null {
  return rowsOf(answer, (row) => {
    const symbol = str(row.symbol);
    const item = str(row.item);
    const date = str(row.ex_date);
    const amount = decimalNumber(row.amount);
    if (row.caev !== "DVCA" || !symbol || !item || !date || !DATE.test(date) || amount === null) return null;
    return {
      date,
      symbol,
      item,
      name: str(row.name),
      primary: row.primary === true,
      amount,
      currency: str(row.currency),
      paid: dayOf(row.pay_date),
      recorded: dayOf(row.record_date),
      declared: dayOf(row.announce_date),
      yield: null,
    };
  });
}

/** `split` as a Dividends tab row, `to` new shares for `from` old: `Split 4-for-1`, a reverse one `Split 1-for-10`. */
export function splitRow(split: Split): Payout {
  return { date: split.date, symbol: split.symbol, item: split.item, name: split.name, primary: split.primary, amount: null, currency: null, paid: null, recorded: null, declared: null, yield: null, split: `Split ${split.to}-for-${split.from}` };
}

export type Ipo = {
  /** The listing day. */
  date: string;
  symbol: string;
  item: string;
  company: string | null;
  exchange: string | null;
  status: string | null;
  offerPrice: number | null;
  priceLow: number | null;
  priceHigh: number | null;
  shares: number | null;
  currency: string | null;
};

/** A `get/ipos` answer's offerings (`{symbol, item, company, exchange, status, listing_date, offer_price, price_low, price_high, shares, currency}`); null when none. */
export function iposOf(answer: unknown): Ipo[] | null {
  return rowsOf(answer, (row) => {
    const symbol = str(row.symbol);
    const item = str(row.item);
    const date = str(row.listing_date);
    if (!symbol || !item || !date || !DATE.test(date)) return null;
    return {
      date,
      symbol,
      item,
      company: str(row.company),
      exchange: str(row.exchange),
      status: str(row.status),
      offerPrice: decimalNumber(row.offer_price),
      priceLow: decimalNumber(row.price_low),
      priceHigh: decimalNumber(row.price_high),
      shares: decimalNumber(row.shares),
      currency: str(row.currency),
    };
  });
}

export type Split = { date: string; symbol: string; item: string; name: string | null; primary: boolean; from: number; to: number };

/** A `get/corporate_actions` answer's splits, forward (`SPLF`) and reverse (`SPLR`): `from` shares become `to` on `ex_date`; null when none. */
export function splitsOf(answer: unknown): Split[] | null {
  return rowsOf(answer, (row) => {
    const symbol = str(row.symbol);
    const item = str(row.item);
    const date = str(row.ex_date);
    const [from, to] = [decimalNumber(row.ratio_from), decimalNumber(row.ratio_to)];
    if ((row.caev !== "SPLF" && row.caev !== "SPLR") || !symbol || !item || !date || !DATE.test(date) || !from || !to) return null;
    return { date, symbol, item, name: str(row.name), primary: row.primary === true, from, to };
  });
}

export type Economic = {
  event: string;
  release: string | null;
  /** Taji's name of a headline event (`CPI MoM`), else the provider's. */
  title: string;
  /** Two-letter code (`EU` kept). */
  country: string;
  date: string;
  /** UTC seconds; null where only a date is known. */
  timeUtc: number | null;
  actual: number | null;
  estimate: number | null;
  prior: number | null;
  revisedFrom: number | null;
  unit: string | null;
  decimals: number | null;
  headline: boolean;
  /** The kernel's read of actual against estimate; null where it states none. */
  verdict: "beat" | "miss" | "inline" | null;
};

/** A `get/economic` answer's events (`{event, release, title, country, date, time_utc, actual, estimate, prior, prior_revised_from, unit, decimals, headline}`); null when none. */
export function economicOf(answer: unknown): Economic[] | null {
  return rowsOf(answer, (row) => {
    const event = str(row.event);
    const date = str(row.date);
    if (!event || !date || !DATE.test(date)) return null;
    return {
      event,
      release: str(row.release),
      title: str(row.title) ?? event,
      country: str(row.country) ?? "US",
      date,
      timeUtc: typeof row.time_utc === "number" ? row.time_utc : null,
      actual: decimalNumber(row.actual),
      estimate: decimalNumber(row.estimate),
      prior: decimalNumber(row.prior),
      revisedFrom: decimalNumber(row.prior_revised_from),
      unit: str(row.unit),
      decimals: typeof row.decimals === "number" ? row.decimals : null,
      headline: row.headline === true,
      verdict: row.verdict === "beat" || row.verdict === "miss" || row.verdict === "inline" ? row.verdict : null,
    };
  });
}

/** The UTC seconds of the first timed row after `now` (ms); Infinity where none is left. */
export const nextRelease = (rows: Economic[], now: number): number => Math.min(...rows.flatMap((row) => (row.timeUtc !== null && row.timeUtc * 1000 > now ? [row.timeUtc] : [])));

/** `n` in its `unit` as the calendar writes it: `0.6%`, `29K` (thousands), `218K` (a count), `-59.6B` (USD millions);
 *  with no unit (its provider does not say one) as stated, from 10,000 as a count. */
export function economicText(n: number | null, unit: string | null, decimals: number | null): string | null {
  if (n === null) return null;
  const short = (v: number) => {
    const [figure, scale] = compact(v)!.split(/\s/u);
    return `${Number(figure)}${scale ?? ""}`;
  };
  switch (unit) {
    case "percent":
      return `${n.toFixed(decimals ?? 1).replace(/^-(?=0(\.0+)?$)/u, "")}%`;
    case "thousands":
      return short(n * 1e3);
    case "usd_millions":
      return short(n * 1e6);
    case null:
      return Math.abs(n) < 1e4 ? String(n) : short(n);
    default:
      return short(n);
  }
}

/** The rows within `monday`'s week; none for an answer that held none. */
export function inWeek<T extends { date: string }>(rows: T[] | null, monday: string): T[] {
  const sunday = addDays(monday, 6);
  return rows?.filter((row) => row.date >= monday && row.date <= sunday) ?? [];
}

export function addDays(date: string, days: number): string {
  const at = new Date(`${date}T00:00:00Z`);
  at.setUTCDate(at.getUTCDate() + days);
  return at.toISOString().slice(0, 10);
}

export function mondayOf(date: string): string {
  return addDays(date, -((new Date(`${date}T00:00:00Z`).getUTCDay() + 6) % 7));
}

/** `now` in `zone` as `YYYY-MM-DD HH:MM`, which orders as text against a row's date and time. */
export function stampIn(now: number, zone: string): string {
  const part = Object.fromEntries(
    new Intl.DateTimeFormat("en-CA", { timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23" })
      .formatToParts(now)
      .map((one) => [one.type, one.value]),
  );
  return `${part.year}-${part.month}-${part.day} ${part.hour}:${part.minute}`;
}
