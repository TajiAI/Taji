// The book's wire rows as display rows. Decimals are TEXT on the wire and stay
// text here: a money string is a claim, and one that will not parse is shown
// verbatim rather than guessed at.
import { groupText, occOption, type KernelInstrument, spell, units } from "../chart/instrument";
import type { Order } from "./trades";

const MINUS = "−"; // U+2212, never a hyphen
export const DASH = "—";
export const TODAY_TIP = "Today: what your positions made since the prior close (a coin's day starts 16:00 ET), with the fees your broker states; deposits and withdrawals excluded";

/** A status word in sentence case: the wire's `not_connected` reads "Not connected". */
export const sentence = (word: string) => {
  const spaced = word.replace(/_/g, " ");
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
};

const parses = (text: string) => text.trim() !== "" && Number.isFinite(Number(text));

/** The currency an account is kept in, its venue's ISO code; none stated is dollars. */
type Kept = string | null | undefined;

const FORMATS = new Map<string, Intl.NumberFormat>();

/** `n` in `kept`; a word that is no ISO code, which `Intl` throws on, follows the figure. `negative` drops the minus
 *  from a figure that rounds to zero: -0.004 reads $0.00, never a loss of zero. */
function inCurrency(n: number, kept: Kept, signDisplay: "negative" | "exceptZero", whole: boolean): string {
  const currency = kept ?? "USD";
  const code = /^[a-z]{3}$/i.test(currency);
  const key = `${currency} ${signDisplay} ${whole}`;
  let format = FORMATS.get(key);
  if (!format) {
    const digits = whole ? { maximumFractionDigits: 0 } : code ? {} : { minimumFractionDigits: 2, maximumFractionDigits: 2 };
    FORMATS.set(key, (format = new Intl.NumberFormat("en-US", { ...(code && { style: "currency", currency }), ...digits, signDisplay })));
  }
  return `${format.format(n).replace("-", MINUS)}${code ? "" : ` ${currency}`}`;
}

/** Money to the cent, or the least unit of the currency it is `kept` in. */
export function money(text: string | null | undefined, kept?: Kept): string {
  if (text == null || !parses(text)) return DASH;
  return inCurrency(Number(text), kept, "negative", false);
}

/** A P&L in dollars with its sign: `+$612.30`, `−$96.00`. */
export function signedMoney(text: string | null | undefined): string {
  if (text == null || !parses(text)) return DASH;
  return inCurrency(Number(text), null, "exceptZero", false);
}

/** Dollars, or the currency it is `kept` in, to the whole one, for a chip's glance (`$260,000`); `sign` an explicit `+` (`+$982`). */
export function dollars(text: string | null | undefined, sign = false, kept?: Kept): string {
  if (text == null || !parses(text)) return DASH;
  return inCurrency(Number(text), kept, sign ? "exceptZero" : "negative", true);
}

/** `trading/<acct>/account`'s `money`: the venue's decimal text, a figure it does not send `null`. */
export type Money = { currency?: string | null; cash: string | null; equity: string | null; buying_power: string | null };

const DECIMAL = /^([+-]?)(\d*)(?:\.(\d*))?$/;

/**
 * The wire's decimals summed exactly (as integers at the widest scale), or null
 * when any is missing: a partial total is not a total.
 */
export function sum(texts: (string | null | undefined)[]): string | null {
  const parts = texts.map((text) => DECIMAL.exec(text?.trim() ?? ""));
  if (parts.length === 0 || parts.some((m) => m === null || (m[2] === "" && !m[3]))) return null;
  const scale = Math.max(...parts.map((m) => m![3]?.length ?? 0));
  const total = parts.reduce((acc, m) => {
    const units = BigInt(`${m![2] || "0"}${(m![3] ?? "").padEnd(scale, "0")}`);
    return acc + (m![1] === "-" ? -units : units);
  }, 0n);
  const digits = (total < 0n ? -total : total).toString().padStart(scale + 1, "0");
  const whole = digits.slice(0, digits.length - scale);
  return `${total < 0n ? "-" : ""}${scale ? `${whole}.${digits.slice(-scale)}` : whole}`;
}

/** A figure the kernel already states in percent: two decimals, a true minus, none on a zero. */
export const percent = (n: number | null) => {
  if (n === null) return DASH;
  const text = n.toFixed(2);
  return `${/^-0\.00$/.test(text) ? text.slice(1) : text.replace("-", MINUS)}%`;
};

/** A signed figure: an explicit `+`, a true minus, the wire's own digits. */
export function signed(text: string | null | undefined): string {
  if (text == null) return DASH;
  if (!parses(text)) return text;
  return `${Number(text) < 0 ? MINUS : "+"}${text.replace(/^[+-]/, "")}`;
}

const TWO = { minimumFractionDigits: 2, maximumFractionDigits: 2 } as const;
const CENTS = new Intl.NumberFormat("en-US", TWO);
const SIGNED_CENTS = new Intl.NumberFormat("en-US", { ...TWO, signDisplay: "exceptZero" });
const SUB_UNIT = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 6 });

/** A position's money, grouped, rounded from the wire's decimal text: P&L (`sign`, an explicit `+`) exactly two decimals (`-12,345.67`); a price two, or up to six under 1 so a crypto pair never reads 0.00 (`0.000012`). */
export function cents(text: string | null | undefined, sign = false): string {
  if (text == null) return DASH;
  if (!parses(text)) return text;
  const format = sign ? SIGNED_CENTS : Math.abs(Number(text)) < 1 ? SUB_UNIT : CENTS;
  return format.format(text.trim() as `${number}`).replace("-", MINUS);
}

/** The sign of the P&L `cents` shows, so a figure that rounds to 0.00 is flat and takes no hue. */
export function hue(text: string | null): "up" | "down" | undefined {
  const shown = cents(text, true);
  return shown.startsWith("+") ? "up" : shown.startsWith(MINUS) ? "down" : undefined;
}

/** The quantity as the wire spells it, less the zeros it padded. */
export function qty(text: string | null | undefined): string {
  if (text == null) return DASH;
  if (!parses(text)) return text;
  return trimmed(text).replace(/^-/, MINUS);
}

/** An order row's side and quantity as an order is said: "Sell 1"; either missing, the other; both, "". */
export const sideQty = (side: string | null, text: string | null): string => [side && sentence(side), text && qty(text)].filter(Boolean).join(" ");

/** A size short: 1.04K, 12.5K, 2.4M; under a thousand as it is. */
export function size(n: number): string {
  const short = (v: number, unit: string) => `${Number(v.toPrecision(3))}${unit}`;
  if (n >= 1e6 || Number((n / 1e3).toPrecision(3)) >= 1e3) return short(n / 1e6, "M");
  if (n >= 1e3) return short(n / 1e3, "K");
  // A crypto size, eight decimals from Alpaca, held to four figures to fit its column.
  return String(Number(n.toPrecision(4)));
}

/** Two decimals at least; more only where the wire carries them; thousands grouped. */
export function price(text: string | null | undefined): string {
  if (text == null) return DASH;
  if (!parses(text)) return text;
  const [whole, fraction = ""] = trimmed(text).split(".");
  return groupText(`${whole}.${fraction.padEnd(2, "0")}`).replace(/^-/, MINUS);
}

/** An order's price for a confirm: a stop limit names its limit and its stop. */
export const orderAt = (o: { limit: string | null; stop: string | null }) => o.limit !== null && o.stop !== null ? `${price(o.limit)} (stop ${price(o.stop)})` : price(o.limit ?? o.stop);

/**
 * An average the kernel divided out (an order's `avg_fill_price`, a trade's entry or exit), which can carry 28 digits, at
 * the digits the window prints that instrument's prices at (`precision`): an equity 2, or 4 under $1; an option 2; any
 * other its own digits, 2 to 8. Rounded from the text, half away from zero as `cents` is; thousands grouped.
 */
export function avgPrice(text: string | null | undefined, of: KernelInstrument | null | undefined): string {
  if (text == null) return DASH;
  if (!parses(text)) return text;
  const kind = of ? Object.keys(of)[0] : undefined;
  const most = kind === "Equity" ? (Math.abs(Number(text)) < 1 ? 4 : 2) : kind === "Option" ? 2 : 8;
  return new Intl.NumberFormat("en-US", { minimumFractionDigits: Math.min(2, most), maximumFractionDigits: most }).format(text.trim() as `${number}`).replace("-", MINUS);
}

/** A decimal at exactly `places`, rounded from the text, half away from zero; never grouped. */
export function fixed(text: string, places: number): string {
  if (!parses(text)) return text;
  return new Intl.NumberFormat("en-US", { minimumFractionDigits: places, maximumFractionDigits: places, useGrouping: false }).format(text.trim() as `${number}`);
}

function trimmed(text: string): string {
  return text.includes(".") ? text.replace(/0+$/, "").replace(/\.$/, "") : text;
}

/**
 * The wire's instants are UTC SECONDS (`at_utc` everywhere in the trading and
 * desk nodes); an alert's `next` is RFC 3339. Both land
 * here.
 */
function at(value: number | string | null | undefined): Date | null {
  if (value == null) return null;
  const ms = typeof value === "number" ? value * 1000 : Date.parse(value);
  return Number.isFinite(ms) ? new Date(ms) : null;
}

const ET = { timeZone: "America/New_York" } as const;
const TIME = new Intl.DateTimeFormat("en-US", { ...ET, hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });
const CLOCK = new Intl.DateTimeFormat("en-US", { ...ET, hour: "2-digit", minute: "2-digit", hour12: false });
const DAY = new Intl.DateTimeFormat("en-US", { ...ET, weekday: "short", year: "numeric", month: "2-digit", day: "2-digit" });

export function etTime(value: number | string | null | undefined): string {
  const when = at(value);
  return when === null ? DASH : TIME.format(when);
}

export function etClock(value: number | string | null | undefined): string {
  const when = at(value);
  return when === null ? DASH : CLOCK.format(when);
}

/** `Fri 2026-09-18` — the day a desk's feed groups by. */
export function etDay(value: number | string | null | undefined): string {
  const when = at(value);
  if (when === null) return DASH;
  const part = (type: Intl.DateTimeFormatPartTypes) =>
    DAY.formatToParts(when).find((p) => p.type === type)?.value ?? "";
  return `${part("weekday")} ${part("year")}-${part("month")}-${part("day")}`;
}

export type OrderRow = {
  key: string;
  /** What the chart is on: an option's OCC string. */
  symbol: string;
  /** What a person reads: an option's `AAPL 190C 10/17`, else the symbol. */
  label: string;
  side: string;
  qty: string;
  type: string;
  /** `trailOf` its exec; a venue's order states none. */
  trail: string | null;
  price: string;
  tif: string;
  state: string;
  oco: boolean;
  venueHeld: boolean;
  /** Placed outside Taji and taken over by its first reprice or cancel. */
  adopted: boolean;
  /** Ours while the line is working; the venue's when the venue says so. */
  cancelable: boolean;
};

const word = (value: unknown): string => (typeof value === "string" ? value.toUpperCase() : DASH);

/** The kernel's glyphs for a venue-held order's execution. */
export const GLYPHS: Record<string, string> = { LMT: "Limit", STP: "Stop", "STP LMT": "Stop limit", MKT: "Market" };

type Trail = { Amount?: string; Percent?: string; Ticks?: string };

/** What a trailing exec trails by: `1.50`, `2%`, `8 ticks`; null on any other exec. */
export function trailOf(exec: unknown): string | null {
  const one = exec as { TrailingStop?: Trail; TrailingStopLimit?: { trail: Trail } } | null;
  const trail = one?.TrailingStop ?? one?.TrailingStopLimit?.trail;
  if (!trail) return null;
  return trail.Percent ? `${qty(trail.Percent)}%` : trail.Ticks ? `${qty(trail.Ticks)} ticks` : price(trail.Amount);
}

/** `Market` is a unit variant (a bare string); `Limit`/`Stop` carry a price. */
function execWord(exec: unknown): string {
  if (typeof exec === "string") return exec.toUpperCase();
  if (exec && typeof exec === "object") {
    const key = Object.keys(exec as object)[0];
    if (key) return key.replace(/([a-z])([A-Z])/g, "$1 $2").toUpperCase();
  }
  return DASH;
}

const text = (value: unknown): string | null => (typeof value === "string" ? value : null);

/** A position's symbol as a person reads it: an OCC option its short name (`NFLX 82.5C 11/20`), as an order row's, else the symbol. */
export function positionName(symbol: string): string {
  return occOption(symbol)?.short ?? symbol;
}

/** What a confirm shows: its title, its two buttons' words, its tone and its lines. */
export type Asking = { title: string; keep: string; act: string; tone: "danger" | "buy" | "sell"; lines: string[] };

/** The Close or Reverse position dialog: the position and the `orders` withdrawn with it, no stage line; where the surface spans several
 *  accounts its confirm names the account beneath (`AccountAt`). */
export function exitConfirm(which: "close" | "reverse", symbol: string, net: string, basis: string | null, orders: Order[] = []): Asking {
  const word = which === "close" ? "Close position" : "Reverse position";
  const side = Number(net) < 0 ? "Short" : "Long";
  return { title: word, keep: "Cancel", act: word, tone: "danger", lines: [`${positionName(symbol)} · ${side} ${qty(net.replace(/^-/, ""))} @ ${price(basis)}`, ...withdrawnLines(orders)] };
}

type Said = Pick<Order, "side" | "type" | "qty" | "limit" | "stop">;
const orderLine = (o: Said) => {
  const at = orderAt(o);
  return `${o.side} ${o.type} ${qty(o.qty)}${at === DASH ? "" : ` @ ${at}`}`;
};

/** What a Close, Reverse or Flatten dialog adds: every order the kernel withdraws with the position (`close_position`). They are an
 *  account's `orders` on the symbol still working, by what rests, one Taji holds for a rule among them and one placed outside Taji not,
 *  and the plan `legs` the venue works. */
export function withdrawnLines(orders: Order[], legs: Said[] = []): string[] {
  const ours = orders.filter((one) => one.status === "working" && !one.venueHeld);
  const lines = [...ours.map((one) => `${orderLine({ ...one, qty: one.resting })}${one.held ? ", held by Taji" : ""}`), ...legs.map(orderLine)];
  return lines.length === 0 ? [] : [`Cancels ${lines.length} order${lines.length === 1 ? "" : "s"}:`, ...lines];
}

/** The Cancel order dialog: the order's one line. */
export const cancelConfirm = (o: Said & Pick<Order, "symbol">): Asking => ({
  title: "Cancel order",
  keep: "Keep order",
  act: "Cancel order",
  tone: "danger",
  lines: [`${o.symbol} / ${orderLine(o)}`],
});

/** The symbol an `Instrument`'s JSON names, `Instrument::id`'s spelling. */
function symbolOf(instrument: KernelInstrument | undefined): string {
  return instrument && Object.values(instrument)[0] ? spell(instrument) : "?";
}

const pairQty = (pair: boolean, wire: string | null) => (pair && wire !== null && parses(wire) ? units(wire) : qty(wire));

/**
 * One order row, ours or the venue's. A shape neither names is still drawn with
 * its raw `kind` word: a book row is a claim about money, so what came is what
 * shows.
 */
export function orderRow(row: Record<string, unknown>): OrderRow {
  if (row.venue_held === true) {
    const symbol = text(row.symbol) ?? "?";
    return {
      key: String(row.order_id ?? ""),
      symbol,
      label: symbol,
      side: word(row.side),
      qty: qty(text(row.qty)),
      type: word(GLYPHS[text(row.exec) ?? ""] ?? row.exec),
      trail: null,
      price: text(row.limit) === null && text(row.stop) === null ? price(text(row.price)) : orderAt({ limit: text(row.limit), stop: text(row.stop) }),
      tif: word(row.tif),
      state: text(row.state) ?? DASH,
      oco: false,
      venueHeld: true,
      adopted: false,
      cancelable: row.cancelable === true,
    };
  }

  const key = String(row.intent_id ?? "");
  const cancelable = String(row.line_state ?? row.state).toUpperCase() === "WORKING";
  const state = text(row.line_state) ?? text(row.state) ?? DASH;
  const kind = (row.intent as { kind?: Record<string, unknown> } | undefined)?.kind ?? {};
  const name = Object.keys(kind)[0] ?? "?";
  const body = kind[name] as Record<string, unknown> | undefined;
  const exec = body?.entry;

  if (!body || exec === undefined) {
    return { key, symbol: "?", label: "?", side: DASH, qty: DASH, type: name, trail: null, price: DASH, tif: DASH, state, oco: false, venueHeld: false, adopted: false, cancelable };
  }
  const named = body.instrument as KernelInstrument | undefined;
  const symbol = symbolOf(named);
  const option = named && "Option" in named ? occOption(symbol) : null;
  return {
    key,
    symbol,
    label: option?.short ?? symbol,
    side: word(body.side),
    qty: pairQty(named !== undefined && "Crypto" in named, text(row.resting_qty) ?? text(row.filled_qty)),
    type: execWord(exec),
    trail: trailOf(exec),
    price: text(row.limit_now) !== null && text(row.stop_now) !== null ? orderAt({ limit: text(row.limit_now), stop: text(row.stop_now) }) : price(text(row.price_now) ?? text(row.limit_now) ?? text(row.stop_now)),
    tif: word(body.tif),
    state,
    oco: row.held != null,
    venueHeld: false,
    adopted: row.adopted === true,
    cancelable,
  };
}
