// Bars folded into a session's buckets, for the fake kernel: a future's RTH view (09:30-16:15 ET) and its Globex tape, each
// anchored at its own open, so the day's last bucket is short; and a series' previous close off its own rows.
import type { Row } from "@taji/plugin";

const CLOCK = new Intl.DateTimeFormat("en-CA", { timeZone: "America/New_York", hourCycle: "h23", year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });

/** The minutes a timeframe word spans (`30m`, `4h`); null for D, W and M. */
export function stepOf(timeframe: string): number | null {
  const asked = /^(\d+)([mh])$/.exec(timeframe);
  return asked ? Number(asked[1]) * (asked[2] === "h" ? 60 : 1) : null;
}

/** A session's frame: its bars start in `[open, close)` minutes of the New York day `shift` seconds on from them. */
export type Hours = { open: number; close: number; shift: number };
/** A future's regular session: 09:30 to 16:15 ET. */
export const RTH: Hours = { open: 570, close: 975, shift: 0 };
/** A future's Globex session: the trading day opens 18:00 ET, which `shift` carries to the next midnight. */
export const GLOBEX: Hours = { open: 0, close: 1440, shift: 6 * 3600 };

/** A stock's regular session: 09:30 to 16:00 ET. */
export const EQUITY_RTH: Hours = { open: 570, close: 960, shift: 0 };
/** A stock's extended session: 04:00 to 20:00 ET. */
export const EQUITY_ETH: Hours = { open: 240, close: 1200, shift: 0 };

/** The hours the kernel cuts `cls`'s intraday bars to under `session` (the hub's `chart_session`); null where the tape is served whole (a stock's `24h`, a future's `extended`, any other class). */
export function hoursOf(cls: string | undefined, session: string | undefined): Hours | null {
  if (cls === "future") return session === "regular" ? RTH : null;
  if (cls !== "equity") return null;
  return session === "regular" ? EQUITY_RTH : session === "extended" ? EQUITY_ETH : null;
}

/** `t`'s New York trading date (`yyyy-mm-dd`) and minute past its midnight, `shift` seconds on. */
export function clockOf(t: number, shift = 0): { date: string; minute: number } {
  const at = Object.fromEntries(CLOCK.formatToParts(new Date((t + shift) * 1000)).map((part) => [part.type, part.value]));
  return { date: `${at.year}-${at.month}-${at.day}`, minute: Number(at.hour) * 60 + Number(at.minute) };
}

/**
 * `rows` inside `hours`, folded into `timeframe`'s buckets from its open. Exact only for grids that divide 15 minutes
 * (1m, 5m, 15m), which RTH's open and close fall on; D, W and M are left whole.
 */
export function fold(rows: Row[], timeframe: string, hours: Hours): Row[] {
  const step = stepOf(timeframe);
  if (step === null) return rows;
  const out: Row[] = [];
  let bucket = "";
  for (const row of rows) {
    const { date, minute } = clockOf(row.t, hours.shift);
    if (minute < hours.open || minute >= hours.close) continue;
    const slot = Math.floor((minute - hours.open) / step);
    const id = `${date}:${slot}`;
    const last = out.at(-1);
    if (last && id === bucket) {
      Object.assign(last, { h: Math.max(last.h, row.h), l: Math.min(last.l, row.l), c: row.c, v: last.v + row.v });
      if (row.closed === false) last.closed = false;
    } else out.push({ ...row, t: row.t - (minute - hours.open - slot * step) * 60 });
    bucket = id;
  }
  return out;
}

/**
 * The kernel's `prev_close` off `rows` themselves: the daily close of the trading day before the newest row's, a
 * future's on its Globex trade date, an equity's, option's or index's the last regular bar's (in the 24h view a day from
 * 20:00 ET), a coin's on the UTC day; null on D, W and M, for forex, and with no earlier day held.
 */
export function prevCloseOf(rows: Row[], timeframe: string, cls: string | undefined, session: string | null): string | null {
  if (stepOf(timeframe) === null || cls === undefined || cls === "forex") return null;
  let kept = prevCloses.get(rows);
  if (!kept || kept.length !== rows.length || kept.last !== rows.at(-1)) prevCloses.set(rows, (kept = { length: rows.length, last: rows.at(-1), by: new Map() }));
  // `session` counts only as the 24h view's day.
  const key = `${cls}|${session === "24h"}`;
  if (!kept.by.has(key)) kept.by.set(key, walkedClose(rows, cls, session));
  return kept.by.get(key)!;
}

/**
 * `prevCloseOf`'s answers by rows array while it keeps its length and last row (`__bar` writes the tail in place): the
 * walk reads a New York clock per row of the last day, so a pane's stream and day answers would pay it again on each ask.
 */
const prevCloses = new WeakMap<Row[], { length: number; last: Row | undefined; by: Map<string, string | null> }>();

function walkedClose(rows: Row[], cls: string, session: string | null): string | null {
  const regular = cls === "equity" || cls === "option" || cls === "index";
  const dayOf = (t: number) =>
    cls === "crypto" ? new Date(t * 1000).toISOString().slice(0, 10) : clockOf(t, cls === "future" ? GLOBEX.shift : session === "24h" ? 4 * 3600 : 0).date;
  const today = rows.length > 0 ? dayOf(rows.at(-1)!.t) : null;
  for (let i = rows.length - 1; i >= 0; i--) {
    const row = rows[i]!;
    if (dayOf(row.t) === today) continue;
    const { minute } = clockOf(row.t);
    if (regular && (minute < RTH.open || minute >= 960)) continue;
    return String(row.c);
  }
  return null;
}

/** The tick every mock book prices on: a cent, the kernel's where an instrument states none. */
const CENT = 0.01;

/**
 * A depth book as the kernel folds it (`taji_trading::depth::fold`): each price rounded to the cent and floored to a
 * multiple of `ticks` cents, `size` summed per row and side, `step` the row's width, `level` best first, `levels` rows a side.
 */
export function foldDepth(rows: Record<string, unknown>[], ticks: number, levels?: number): Record<string, unknown>[] {
  const step = Number((CENT * ticks).toFixed(10));
  const sides = { bid: new Map<number, Record<string, unknown>>(), ask: new Map<number, Record<string, unknown>>() };
  for (const row of rows) {
    const side = sides[row.side as "bid" | "ask"];
    const size = Number(row.size);
    if (!side || !(size > 0)) continue;
    const at = Math.floor(Math.floor(Number(row.price) / CENT + 0.5) / ticks);
    const held = side.get(at);
    if (!held) side.set(at, { ...row, size });
    else {
      held.size = Number((Number(held.size) + size).toFixed(10));
      held.count = held.count == null || row.count == null ? null : Number(held.count) + Number(row.count);
    }
  }
  return (["bid", "ask"] as const).flatMap((name) =>
    [...sides[name]]
      .sort(([a], [b]) => (name === "bid" ? b - a : a - b))
      .slice(0, levels)
      .map(([at, row], level) => ({ ...row, level, price: String(Number((at * step).toFixed(10))), size: String(row.size), step: String(step) })),
  );
}
