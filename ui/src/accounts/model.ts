// The Accounts page's reads, typed off the kernel's `trading/book` (engine/crates/taji/src/wire/book.rs, the route table
// atop wire/mod.rs) and turned into words. Every figure is the kernel's decimal text: nothing here adds, nets or
// averages a figure with trading meaning; it finds, groups and words what the node already states. Every money
// figure is assumed USD (the wire states no currency).
import type { KernelInstrument } from "@taji/kit/chart/instrument";
import { avgPrice, cents, DASH, etClock, price, qty } from "@taji/kit/book/rows";
import { classOf } from "@taji/kit/state/item";
import { bookPath, Refused, type BookAccount, type BookLeg, type BookNode, type BookPlaced, type BookPosition, type BookStop, type Stage } from "@taji/plugin";
import type { components } from "@taji/wire";
import type { DeskRow } from "@taji/kit/shell/layout";
import { refusalLine } from "@taji/kit/trade/refusal";

type Dec = string;
export type { BookAccount, BookFill, BookLeg, BookNode, BookPlaced, BookPosition, BookStop } from "@taji/plugin";

/** A round trip, flat to flat, in one account: `trading/book/trades`. */
export type BookTrade = components["schemas"]["BookTrade"];
export type BookTrades = { rows: BookTrade[]; rows_total: number };

const CLASS_WORDS: Record<string, string> = { equity: "equities", option: "options", future: "futures", future_option: "futures options", crypto: "crypto", index: "indices" };

/** A card's caption: `Live · margin · equities, options`; past three classes `multi-asset`; the sim Taji's own. */
export function kindWords(row: Pick<BookAccount, "live" | "kind" | "classes" | "brokerage">): string {
  if (row.brokerage === "sim") return "Paper · Taji's simulator";
  const classes = row.classes.length > 3 ? "multi-asset" : row.classes.map((one) => CLASS_WORDS[one] ?? one).join(", ");
  return [row.live ? "Live" : "Paper", row.kind, classes === row.kind ? "" : classes].filter(Boolean).join(" · ");
}

/** Who placed a leg, a trade or a group, in the user's words: a seat by its desk's name, the rest by who they are. */
export function placedWords(by: string | null, desks: DeskRow[]): string {
  if (by === null || by === "venue") return "Outside Taji";
  if (by === "human") return "You";
  if (by === "manual") return "You and your agent";
  if (by.startsWith("agent:")) return "Your agent";
  const seat = /^seat:([^/]+)\/(.+)$/.exec(by);
  if (!seat) return by;
  const desk = desks.find((one) => one.id === seat[1])?.name;
  return desk ? `${desk} · ${seat[2]}` : seat[2]!;
}

/** A position's or a leg's stop: how much of it a stop covers, `400 of 600`, or `None`. */
export function stopWords(stopped: Dec, net: Dec): string {
  return Number(stopped) === 0 ? "None" : `${qty(stopped)} of ${qty(net.replace(/^-/, ""))}`;
}

/** A leg's stops as the venue or Taji holds them: `STP 209.50, held at venue`. */
export function stopsWords(stops: BookStop[]): string {
  if (stops.length === 0) return "None";
  return stops.map((stop) => `STP ${price(stop.price)}${stop.held === "venue" ? ", held at venue" : ", held by Taji"}`).join(" · ");
}

/** An average at the digits the window prints its class's prices at: an equity's two, a future's as the wire has it. */
export function avgOf(text: string | null, item: string, symbol: string): string {
  if (text === null) return DASH;
  return classOf(item) === "equity" ? avgPrice(text, { Equity: { symbol } } as KernelInstrument) : price(text);
}

const DAY_OF = new Intl.DateTimeFormat("en-US", { timeZone: "America/New_York", month: "short", day: "numeric" });

/** An instant as the history says it: `09:31` from the book's day on, else `Nov 4 13:02` (ET). */
export function whenWords(at: number | null, since: number): string {
  if (at === null) return DASH;
  return at >= since ? etClock(at) : `${DAY_OF.format(new Date(at * 1000))} ${etClock(at)}`;
}

/** A leg with its position's symbol and item, for the tables that list by account or by who placed it. */
export type Holding = BookLeg & { item: string; symbol: string };

/** Every leg of the book, in the accounts' order, each account's by symbol. */
export function holdings(book: BookNode): Holding[] {
  const order = new Map(book.accounts.map((row, i) => [row.id, i]));
  return book.positions
    .flatMap((p) => p.legs.map((leg) => ({ ...leg, item: p.item, symbol: p.symbol })))
    .sort((a, b) => (order.get(a.account) ?? 0) - (order.get(b.account) ?? 0) || a.symbol.localeCompare(b.symbol));
}

/** The legs a `placed[]` group names, with their figures off the book. */
export function placedHoldings(book: BookNode, group: BookPlaced): Holding[] {
  const all = holdings(book);
  return group.legs.flatMap((one) => all.filter((leg) => leg.item === one.item && leg.account === one.account));
}

/** A leg of `item` at `account`, if the book holds one. */
export const legAt = (position: BookPosition, account: string): BookLeg | undefined => position.legs.find((leg) => leg.account === account);

/** The history's periods: the read's `from`, counted in the book's days back from the one it is on. */
export const PERIODS = [
  { value: "today", label: "Today", days: 0 },
  { value: "7", label: "Last 7 days", days: 6 },
  { value: "30", label: "Last 30 days", days: 29 },
  { value: "all", label: "All time", days: null },
] as const;
export type Period = (typeof PERIODS)[number]["value"];

/** The history's read: the stage, `from` the start of the period's first day, and `account` where one is picked. */
export function tradesPath(stage: Stage, period: Period, since: number, account: string | null = null): string {
  const days = PERIODS.find((one) => one.value === period)!.days;
  return bookPath(stage, "trades", { ...(days === null ? {} : { from: String(since - days * 86_400) }), ...(account === null ? {} : { account }) });
}

/** A percentage the kernel states, signed at two places: `+0.24%`. */
export const pnlPct = (text: string | null | undefined): string => (text == null ? DASH : `${cents(text, true)}%`);

/** A refused read in the kernel's words: `500 · io: book unreadable`. */
export const unreadWords = (error: Error): string => (error instanceof Refused ? refusalLine(error.status, error.body) : error.message);
