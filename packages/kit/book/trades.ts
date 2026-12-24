// The trading panel's rows off the wire's orders, fills and trades: an order's
// Order status words and prices, the kernel's own figures. Decimals stay wire text.
import { spell, spreadOf, type KernelInstrument } from "../chart/instrument";
import { textOf } from "../state/item";
import type { Net } from "../trade/ticket";
import { GLYPHS, sentence, trailOf } from "./rows";

export type Status = "working" | "filled" | "cancelled" | "rejected" | "other";

export type Fill = {
  /** The intent's; null on a fill of an order Taji did not place. */
  id: string | null;
  at: number;
  instrument: KernelInstrument;
  side: string;
  qty: string;
  price: string;
  fee: string | null;
  realized: string | null;
  order_id?: string | null;
  execution_id?: string | null;
  /** The quantity it closed, the multiplier `realized` was priced at and the average cost it met; null on one that opens or adds. */
  closed?: string | null;
  multiplier?: string | null;
  basis_at_close?: string | null;
};

/** One order as the panel's tables read it, ours or the venue's. */
export type Order = {
  key: string;
  symbol: string;
  /** What it trades as an item, the kernel's: an instrument or a `spread:`; null on a venue's order whose text names no instrument. */
  item: string | null;
  side: "Buy" | "Sell";
  type: string;
  qty: string;
  /** What still rests: `qty` less its fills; a venue's order, which states no fill, its `qty`. */
  resting: string;
  /** What has executed, the kernel's; null on a venue's order, which states no fill. */
  filled: string | null;
  limit: string | null;
  stop: string | null;
  take: string | null;
  loss: string | null;
  status: Status;
  /** The status word, `Held` where Taji holds it for a rule, `Unconfirmed` where the venue's answer to its place was lost, `Expired` apart from `Cancelled`, or the wire's own where it has none; `Partially filled` where some of it executed and it is working or the venue ended it by neither word. */
  word: string;
  at: number | null;
  /** The kernel's quantity-weighted price of its entry's fills and the fees they state; null with none, and on a venue's order. */
  fill: string | null;
  /** What it trades, which prints `fill` at its digits; null on a venue's order. */
  instrument: KernelInstrument | null;
  fees: string | null;
  venueHeld: boolean;
  /** Placed outside Taji and taken over by its first reprice or cancel. */
  adopted: boolean;
  /** Taji holds it for a rule: no venue works it yet, so it rests at no price. */
  held: boolean;
  cancelable: boolean;
};

const WORDS: Record<Exclude<Status, "other">, string> = { working: "Working", filled: "Filled", cancelled: "Cancelled", rejected: "Rejected" };

const PARTIAL = "Partially filled";

const text = (value: unknown): string | null => (typeof value === "string" ? value : null);

/** Some of the order executed: ours `PartiallyFilled` (working) or `TerminalPartial` (ended), a venue's `partially_filled`. */
const partial = (word: string) => /^(terminal)?partial/i.test(word);

/** The word an ended order shows: the venue's, so an expiry is not said as a cancel. */
const wordOf = (state: string, status: Status) =>
  partial(state) ? PARTIAL : /expire/i.test(state) ? "Expired" : status === "other" ? sentence(state) : WORDS[status];

/** A wire state word (ours `Canceled`, a venue's `cancelled`, `expired`) as the table's status word. */
function statusWord(word: string): Status {
  const w = word.toLowerCase();
  if (w.includes("reject")) return "rejected";
  if (w.includes("cancel") || w.includes("expire") || w === "terminalpartial") return "cancelled";
  if (w === "filled") return "filled";
  return "other";
}

const TYPES: Record<string, string> = { Market: "Market", Limit: "Limit", Stop: "Stop", StopLimit: "Stop limit", TrailingStop: "Trailing stop", TrailingStopLimit: "Trailing stop limit" };

/** `Market` is a bare word; every other exec an object of one key. */
function execOf(exec: unknown): { type: string; limit: string | null; stop: string | null } {
  if (typeof exec === "string") return { type: TYPES[exec] ?? sentence(exec), limit: null, stop: null };
  const [name, value] = Object.entries((exec ?? {}) as Record<string, unknown>)[0] ?? ["?", null];
  const both = value as { stop?: unknown; limit?: unknown } | null;
  const trail = trailOf(exec);
  return {
    type: `${TYPES[name] ?? sentence(name)}${trail ? ` (${trail})` : ""}`,
    limit: name === "StopLimit" ? text(both?.limit) : ["Limit", "Loo", "Loc"].includes(name) ? text(value) : null,
    stop: name === "StopLimit" ? text(both?.stop) : name === "Stop" ? text(value) : null,
  };
}

/** A spread is bought for a debit and sold for a credit; its limit is the net. */
function spreadExec(net: Net): { side: "Buy" | "Sell"; type: string; limit: string; stop: null } {
  const credit = net !== "Even" && "Credit" in net;
  return { side: credit ? "Sell" : "Buy", type: "Spread", limit: net === "Even" ? "0" : "Credit" in net ? net.Credit : net.Debit, stop: null };
}

const sideOf = (value: unknown): "Buy" | "Sell" => (String(value).toLowerCase() === "sell" ? "Sell" : "Buy");

/** One `orders` row: a venue-held row in the venue's words, ours off its intent, one Taji holds for a rule off its kind. */
export function order(row: Record<string, unknown>): Order {
  if (row.venue_held === true) {
    const cancelable = row.cancelable === true;
    const status = cancelable ? "working" : statusWord(text(row.state) ?? "");
    const glyph = text(row.exec) ?? "";
    return {
      key: String(row.order_id ?? ""),
      symbol: text(row.symbol) ?? "?",
      item: text(row.item),
      side: sideOf(row.side),
      type: GLYPHS[glyph] ?? glyph,
      qty: text(row.qty) ?? "",
      resting: text(row.qty) ?? "",
      filled: null,
      limit: text(row.limit),
      stop: text(row.stop),
      take: null,
      loss: null,
      status,
      word: wordOf(text(row.state) ?? "", status),
      at: null,
      fill: null,
      instrument: null,
      fees: null,
      venueHeld: true,
      adopted: false,
      held: false,
      cancelable,
    };
  }
  const kind = ((row.intent as { kind?: unknown } | undefined)?.kind ?? row.kind ?? {}) as Record<string, unknown>;
  const body = (Object.values(kind)[0] ?? {}) as { instrument?: KernelInstrument; side?: unknown; qty?: unknown; net?: Net; entry?: unknown; exits?: { take?: unknown; stop?: { price?: unknown } }[] };
  const waiting = row.held_by === "taji" && (row.state === "held" || row.state === "sending");
  const heldByTaji = waiting && row.state === "held";
  const working = row.line_state != null || waiting;
  // An order ended with part filled reads `TerminalPartial`; `ended` is the venue's word for it, where it was cancel or expiry.
  const state = text(row.ended) ?? text(row.state) ?? "";
  const status = working ? "working" : statusWord(state);
  const exit = body.exits?.[0];
  const held = (row.held ?? []) as { leg: "take" | "stop"; price: string }[];
  // The leg the venue holds is where it rests now; the intent's is where it was placed.
  const take = held.find((one) => one.leg === "take")?.price ?? text(exit?.take);
  const loss = held.find((one) => one.leg === "stop")?.price ?? text(exit?.stop?.price);
  const exec = body.net
    ? spreadExec(body.net)
    : { side: sideOf(body.side), ...(body.entry === undefined && exit ? { type: "OCO", limit: take, stop: loss } : execOf(body.entry)) };
  const item = text(row.item);
  return {
    key: String(row.intent_id ?? ""),
    symbol: body.instrument ? spell(body.instrument) : item === null ? "?" : (spreadOf(textOf(item))?.label ?? textOf(item)),
    item,
    side: exec.side,
    type: exec.type,
    qty: text(body.qty) ?? "",
    resting: text(row.resting_qty) ?? text(body.qty) ?? "",
    filled: text(row.filled_qty),
    // A resting order's current price is `price_now` where the leg's own `*_now` is null.
    limit: text(row.limit_now) ?? (exec.type === "Limit" ? text(row.price_now) : null) ?? exec.limit,
    stop: text(row.stop_now) ?? (exec.type === "Stop" ? text(row.price_now) : null) ?? exec.stop,
    take,
    loss,
    status,
    word: waiting ? sentence(state) : text(row.answer)?.startsWith("UNCONFIRMED") ? "Unconfirmed" : wordOf(state, status),
    at: typeof row.at_utc === "number" ? row.at_utc : null,
    fill: text(row.avg_fill_price),
    instrument: body.instrument ?? null,
    fees: text(row.fees),
    venueHeld: false,
    adopted: row.adopted === true,
    held: heldByTaji,
    cancelable: heldByTaji || String(row.line_state).toUpperCase() === "WORKING",
  };
}

/**
 * What a replace can re-price and keep its kind: our own working limit or stop. A stop limit has two prices and the
 * kernel refuses its re-price (`STOP_LIMIT_REPRICE`); a venue's order is not ours to replace, nor an adopted order (the kernel refuses a draft that replaces it),
 * nor one Taji holds (`cancel and place again`).
 */
export const movable = (o: Order) => o.cancelable && !o.venueHeld && !o.adopted && !o.held && (o.type === "Limit" || o.type === "Stop");

/** The `orders` read's rows: `{rows, rows_total}` in full and for `?working=1`. */
export const orderList = (node: unknown): Record<string, unknown>[] =>
  ((node as { rows?: Record<string, unknown>[] } | null)?.rows ?? []) as Record<string, unknown>[];

/** One round trip as `trading/<acct>/trades` states it: flat to flat at average cost, decimals as text. */
export type Trade = {
  id: string;
  instrument: KernelInstrument;
  side: "long" | "short";
  qty: string;
  entry_price: string | null;
  exit_price: string | null;
  /** Null on a lot older than the journal. */
  opened_at: number | null;
  /** Null while open. */
  closed_at: number | null;
  last_at: number;
  pnl: string | null;
  fees: string | null;
  return_pct: string | null;
  /** Execution ids, oldest first. */
  fills: string[];
};

/** The `trades` read's rows, newest first. */
export const tradeList = (node: unknown): Trade[] => ((node as { rows?: Trade[] } | null)?.rows ?? []);

/** `trading/<acct>/analytics`: the strategy-report figures over the closed trades, decimals as text. */
export type AnalyticsNode = {
  /** Closed trades with a `pnl`; `unpriced` the rest. */
  trades: number;
  wins: number;
  losses: number;
  unpriced: number;
  /** `wins / trades` in percent, null with no trade. */
  win_rate: string | null;
  profit_factor: string | null;
  expectancy: string | null;
  reward_risk: string | null;
  max_drawdown: string | null;
  /** The cumulative P&L after each closed trade, oldest first. */
  curve: { at: number; pnl: string }[];
  /** Each run under a peak: `peak_at` null at the start, `recovered_at` null while under. */
  drawdowns: { peak_at: number | null; trough_at: number; recovered_at: number | null; depth: string }[];
};

export const MOVED = { Limit: "limit", Stop: "stop" } as const;

/** A drop or a modify: `order` repriced to `price` at what still rests, its kind and exits kept; null when not `movable`. */
export function move(o: Order, price: string) {
  if (!movable(o)) return null;
  return {
    side: o.side === "Buy" ? ("buy" as const) : ("sell" as const),
    price,
    order_type: MOVED[o.type as keyof typeof MOVED],
    qty: o.resting,
    replaces: o.key,
    ...(o.loss ? { pairs: [{ ...(o.take ? { take: o.take } : {}), stop: o.loss }] } : {}),
  };
}
