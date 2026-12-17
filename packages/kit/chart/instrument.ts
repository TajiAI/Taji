// What a chart's symbol is and trades by: the kernel's `chart/view`
// `instrument`, read here for precision, price format, order snap and the
// instrument an order names (`trades_as`, posted verbatim). An OCC option
// still parses here for a leg's fields and its human names.
export type Cls = "equity" | "option" | "future" | "future_option" | "crypto" | "index" | "forex";

export type Spec = {
  class: Cls;
  /** Minimum price increment where the ladder has one rung; `null`: read `ticks`, else derive from the bars' decimals. */
  tick: number | null;
  /** The kernel's tick ladder, each rung's increment from its price up; absent without the kernel's instrument. */
  ticks?: { from: number; increment: number }[];
  /** Dollars per 1.0 of price per unit. */
  multiplier: number | null;
  /** `null`: any fraction. */
  qty_step: string | null;
  min_qty: string | null;
  price_format: "decimal" | "32nds";
  /** The instrument an order on the chart names; `null` where it takes none; absent while the kernel reads a roll's. */
  trades_as?: KernelInstrument | null;
  /** Why a roll trades as nothing, beside a `null` `trades_as`. */
  trades_as_why?: string;
  /** The contract the pane draws where its provider serves no continuous series; present only when it differs from the symbol. */
  charted?: KernelInstrument;
};

/** The kernel's `instrument`: `Facts::table`'s facts for the symbol, decimals as text, a fact it does not know absent. */
export type WireSpec = {
  /** The symbol's item (`continuous:@ES`); an option's `underlying` is the underlying's (`index:$SPX` for SPXW). */
  item: string;
  underlying?: string;
  class: Cls;
  price_format: "decimal" | "32nds";
  /** `taji_brokerage::Instrument` an order names: a dated item's own, a roll's the contract the kernel read (`NQZ26` for `@NQ`); `null` for an index, a pair or a spread, and a roll trading as none; absent while the kernel reads a roll's. */
  trades_as?: KernelInstrument | null;
  /** Why a roll trades as nothing (a later roll, `NQ2!`), beside a `null` `trades_as`. */
  trades_as_why?: string;
  /** The contract the pane draws where its provider serves no continuous series (`NQZ26` for `@NQ`); absent when it draws the symbol. */
  charted?: KernelInstrument;
  facts: {
    multiplier?: string;
    ticks?: { from: string; increment: string }[];
    qty_step?: string;
    min_qty?: string;
  };
};

/** The kernel's equity spec: what a node without `instrument` (an older snapshot) reads. */
export const EQUITY: Spec = {
  class: "equity",
  tick: null,
  multiplier: 1,
  qty_step: "1",
  min_qty: "1",
  price_format: "decimal",
};

/** `wire` as the chart reads it: one tick where the ladder has a single rung, else `null`, and the ladder itself. */
export function specOf(wire: WireSpec | null | undefined): Spec {
  if (!wire) return EQUITY;
  const { ticks = [], multiplier, qty_step, min_qty } = wire.facts;
  return {
    class: wire.class,
    tick: ticks.length === 1 ? Number(ticks[0]!.increment) : null,
    ticks: ticks.map((rung) => ({ from: Number(rung.from), increment: Number(rung.increment) })),
    multiplier: multiplier === undefined ? null : Number(multiplier),
    qty_step: qty_step ?? null,
    min_qty: min_qty ?? null,
    price_format: wire.price_format,
    ...("trades_as" in wire ? { trades_as: wire.trades_as } : {}),
    ...(wire.trades_as_why === undefined ? {} : { trades_as_why: wire.trades_as_why }),
    ...(wire.charted === undefined ? {} : { charted: wire.charted }),
  };
}

export const OCC = /^([A-Z]{1,6})\s*(\d{6})([CP])(\d{8})$/;
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTH_CODES = "FGHJKMNQUVXZ";
/** A dated contract's spelling, a text match only: a 1–3 character root holding a letter, a month code, a year (`ESZ26`, `6EH7`). */
export const DATED = /^(?=[A-Z0-9]{0,2}[A-Z])([A-Z0-9]{1,3})[FGHJKMNQUVXZ]\d{1,2}$/;

/** A continuous future's root: `ES.c.0`, `@ES`, `ES1!` → `ES`. Scanned, not matched: a regex for the suffix backtracks quadratically on a long digit run. */
export function rootOf(symbol: string): string {
  const s = symbol.replace(/^@/, "");
  const end = s.endsWith("!") ? s.length - 1 : s.length;
  let from = end;
  while (from > 0 && s.charCodeAt(from - 1) >= 48 && s.charCodeAt(from - 1) <= 57) from--;
  if (from === end) return s;
  if (end < s.length) return s.slice(0, from);
  return s.endsWith(".c.", from) ? s.slice(0, from - 3) : s;
}

/** The item an order from a chart of `item` names: a roll's its `trades_as` contract, else the chart's item. */
export const orderedItem = (item: string, spec: Spec) =>
  spec.trades_as && "Future" in spec.trades_as ? `future:${spell(spec.trades_as)}` : item;

/** An OCC option's instrument and its names (`AAPL 19 Dec 26 220 C`, `AAPL 220C 12/19`); `null` for any other symbol. */
export function occOption(symbol: string): { instrument: KernelInstrument; label: string; short: string } | null {
  const occ = OCC.exec(symbol);
  if (occ === null) return null;
  const [, root, date, cp, digits] = occ;
  const [yy, mm, dd] = [date.slice(0, 2), date.slice(2, 4), date.slice(4, 6)];
  const strike = String(Number(digits) / 1000);
  return {
    instrument: { Option: { root, expiry: `20${yy}-${mm}-${dd}`, strike, right: cp === "C" ? "Call" : "Put" } },
    label: `${root} ${Number(dd)} ${MONTHS[Number(mm) - 1]} ${yy} ${strike} ${cp}`,
    short: `${root} ${strike}${cp} ${Number(mm)}/${Number(dd)}`,
  };
}

/** `taji_brokerage::Instrument` as the wire writes it, on a fill row. */
export type KernelInstrument =
  | { Equity: { symbol: string } }
  | { Index: { symbol: string } }
  | { Future: { root: string; year: number; month: number } }
  | { FutureOption: { contract: string } }
  | { Crypto: { pair: string } }
  | { Forex: { pair: string } }
  | { Option: { root: string; expiry: string; strike: string; right: "Call" | "Put" } };

/** The symbol a kernel instrument trades as, `Instrument::id`'s spelling: an option its OCC. */
export function spell(i: KernelInstrument): string {
  if ("Equity" in i) return i.Equity.symbol;
  if ("Index" in i) return i.Index.symbol;
  if ("Future" in i) {
    const { root, year, month } = i.Future;
    return `${root}${MONTH_CODES[month - 1]}${String(year % 100).padStart(2, "0")}`;
  }
  if ("FutureOption" in i) return i.FutureOption.contract;
  if ("Crypto" in i) return i.Crypto.pair;
  if ("Forex" in i) return i.Forex.pair;
  const { root, expiry, strike, right } = i.Option;
  const [yyyy, mm, dd] = expiry.split("-");
  return `${root}${yyyy!.slice(2)}${mm}${dd}${right[0]}${String(Math.round(Number(strike) * 1000)).padStart(8, "0")}`;
}

/** One leg of a spread: buy +1, sell −1; `strike` and `right` off its OCC. */
export type SpreadLeg = { sign: 1 | -1; ratio: number; contract: string; root: string; strike: string; right: "C" | "P" };

/**
 * A spread spelled as its legs, `buy:1:<OCC>,sell:1:<OCC>`, the kernel's
 * `parse_legs` grammar with 2–4 option legs; `null` for any other symbol.
 * Legs of mixed rights carry each its own: `180P/185P/195C/200C`.
 */
export function spreadOf(symbol: string): { legs: SpreadLeg[]; label: string; short: string } | null {
  const parts = symbol.split(",");
  if (!symbol.includes(":") || parts.length < 2 || parts.length > 4) return null;
  const legs: SpreadLeg[] = [];
  for (const part of parts) {
    const [side, ratio, contract, extra] = part.trim().split(":");
    const occ = OCC.exec(contract?.trim().toUpperCase() ?? "");
    const sign = side?.toLowerCase() === "buy" ? 1 : side?.toLowerCase() === "sell" ? -1 : 0;
    if (sign === 0 || occ === null || extra !== undefined || !/^[1-9]\d*$/.test(ratio ?? "")) return null;
    legs.push({ sign, ratio: Number(ratio), contract: occ[0], root: occ[1]!, strike: String(Number(occ[4]) / 1000), right: occ[3] as "C" | "P" });
  }
  const one = legs.every((leg) => leg.right === legs[0]!.right);
  const strikes = legs.map((leg) => (one ? leg.strike : leg.strike + leg.right)).join("/");
  const right = one ? legs[0]!.right : "";
  return { legs, label: `${legs[0]!.root} ${strikes}${one ? ` ${right}` : ""}`, short: strikes + right };
}

/** A leg's legend row: `+1 190 C`, `−1 195 C`. */
export const legWords = (leg: SpreadLeg) => `${leg.sign > 0 ? "+" : "−"}${leg.ratio} ${leg.strike} ${leg.right}`;

/** A continuous chart's header words: `@NQ · NQZ26` (stated), `NQZ26 (@NQ)` (charting the contract), `@NQ` then a dimmed ` · no contract` with the refusal's reason as `why`; `null` where the symbol stands alone. */
export function contractHead(symbol: string, spec: Spec): { text: string; dim?: string; why?: string } | null {
  if (spec.charted) return { text: `${spell(spec.charted)} (${symbol})` };
  const stated = spec.trades_as && "Future" in spec.trades_as ? spell(spec.trades_as) : null;
  if (stated !== null && stated !== symbol) return { text: `${symbol} · ${stated}` };
  return spec.trades_as === null && spec.trades_as_why ? { text: symbol, dim: " · no contract", why: spec.trades_as_why } : null;
}

/** An option's or a spread's human name where a person reads the symbol; `null` for any other class. */
export function named(symbol: string, spec: Spec): string | null {
  const spread = spreadOf(symbol);
  if (spread) return spread.label;
  return spec.class === "option" ? (occOption(symbol)?.label ?? null) : null;
}

/** A decimal string with its integer part grouped: `24920.00` → `24,920.00`. */
export function groupText(text: string): string {
  const [whole, frac] = text.split(".");
  const sign = whole!.startsWith("-") ? "-" : "";
  const digits = whole!.replace("-", "").replace(/\B(?=(\d{3})+$)/g, ",");
  return sign + digits + (frac === undefined ? "" : `.${frac}`);
}

/**
 * A pair's units as the kernel's ticket prints them: every digit the draft
 * sends, trailing zeros trimmed, grouped (`4050.22276225` → `4,050.22276225`).
 */
export function units(qty: string): string {
  if (!Number.isFinite(Number(qty))) return qty;
  const [whole, frac = ""] = qty.split(".");
  const kept = frac.replace(/0+$/, "");
  return groupText(kept ? `${whole}.${kept}` : whole!);
}

/** A typed symbol as the kernel spells it: upper case, but a continuous roll's `.c.<n>` stays lower (`es.c.0` → `ES.c.0`). */
export function typedSymbol(text: string): string {
  const roll = /^(.*)(\.c\.\d+)$/i.exec(text.trim());
  return roll ? roll[1]!.toUpperCase() + roll[2]!.toLowerCase() : text.trim().toUpperCase();
}

/** A future as a broker writes it, `/NQZ26`, `/NQ` or `/NQ[Z26]`, as Taji searches it, its case kept. */
export const plainSymbol = (text: string): string =>
  text
    .trim()
    .replace(/^\//, "")
    .replace(/^([a-z0-9]+)\[([a-z]\d{1,2})\]$/i, "$1$2");

/** The fewest decimals that write `n` exactly, at most 10. */
export function decimalsOf(n: number): number {
  for (let places = 0; places < 10; places++) if (Number(n.toFixed(places)) === n) return places;
  return 10;
}

/**
 * Decimals every price in the chart prints at: the tick's own; else for an
 * equity the sub-penny grid's, 4 if any bar trades under $1 else 2
 * (split-adjusted bars carry float noise like `333.630001`); else the most
 * the loaded bars carry, 2 to 8.
 */
export function precision(rows: { o: number; h: number; l: number; c: number }[], spec: Spec): number {
  if (spec.tick !== null) return decimalsOf(spec.tick);
  if (spec.class === "equity") return rows.some((row) => row.l < 1) ? 4 : 2;
  let most = 0;
  for (const row of rows) most = Math.max(most, decimalsOf(row.o), decimalsOf(row.h), decimalsOf(row.l), decimalsOf(row.c));
  return Math.min(Math.max(most, 2), 8);
}

/**
 * The step an order price snaps to at `price`: the kernel's tick, else its
 * ladder's rung at `price` (a credit's negative net read on its size, as the
 * kernel's `Ticks::at`), else the printed precision's last digit.
 */
export function orderTick(spec: Spec, digits: number, price: number): number {
  if (spec.tick !== null) return spec.tick;
  return spec.ticks?.findLast((rung) => Math.abs(price) >= rung.from)?.increment ?? 10 ** -digits;
}

/**
 * One step of `price` (a magnitude: a credit's net on its size) along the kernel's `ladder`, in whole ticks of
 * the rung it is on: an off-grid price lands on the grid in `dir`; a step down from a rung's start takes the rung
 * below (SPX 3.00 → 2.95, not 2.90). Never under the first tick. Integer arithmetic, so 2.95 + 0.05 is 3, not
 * 3.0000000000000004.
 */
export function stepOn(ladder: readonly { from: number; increment: number }[], price: number, dir: 1 | -1): number {
  const places = Math.max(decimalsOf(price), ...ladder.map((rung) => Math.max(decimalsOf(rung.from), decimalsOf(rung.increment))));
  const scale = 10 ** places;
  const whole = (n: number) => Math.round(n * scale);
  const at = (p: number) => whole(ladder.findLast((rung) => p >= whole(rung.from))!.increment);
  const p = whole(price);
  const off = p % at(p);
  const next = dir === 1 ? p - off + at(p) : off !== 0 ? p - off : p - at(p - 1);
  return Math.max(next, at(0)) / scale;
}

/**
 * The tick a price axis over `lo`–`hi` steps on: the kernel's tick, else the
 * coarsest rung of its ladder the range reaches (on a price's size, as
 * {@link orderTick}): a ladder's increments nest, so a label on it trades on
 * every rung the axis spans. `null` with neither.
 */
export function axisTick(spec: Spec, lo: number, hi: number): number | null {
  const ladder = spec.ticks;
  if (spec.tick !== null || !ladder?.length) return spec.tick;
  const top = Math.max(Math.abs(lo), Math.abs(hi));
  const least = Math.sign(lo) === Math.sign(hi) ? Math.min(Math.abs(lo), Math.abs(hi)) : 0;
  return Math.max(...ladder.filter((rung, k) => rung.from <= top && (ladder[k + 1]?.from ?? Infinity) > least).map((rung) => rung.increment));
}

/** A price input's step in an indicator's settings: the kernel's tick, an equity's cent, else none: the chart's digits are not known there. */
export const inputTick = (spec: Spec): number | undefined => spec.tick ?? (spec.class === "equity" ? 0.01 : undefined);

const MINUS = "\u2212";

/** `toLocaleString` builds a formatter per call, 42 times the cost of reusing one. */
const FORMATS = new Map<number, Intl.NumberFormat>();

/** `n` (not negative) at `digits` decimals, thousands grouped: `21,540.00`. */
export const grouped = (n: number, digits: number) => {
  let format = FORMATS.get(digits);
  if (!format) FORMATS.set(digits, (format = new Intl.NumberFormat("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits })));
  return format.format(n);
};

/**
 * A price as the chart prints it, `−` before a negative one. Decimal at
 * `digits`, thousands grouped; a treasury in points'32nds, with
 * a third field for a sub-32nd tick, its first decimal digit: ZB `102'24`, ZN
 * `104'11'5`, ZF `103'14'2`, ZT `101'24'3` (3/8 of a 32nd). Snapped to the tick.
 */
export function fmtPrice(px: number, spec: Spec, digits: number): string {
  const sign = px < 0 ? MINUS : "";
  if (spec.price_format !== "32nds" || spec.tick === null) {
    const text = grouped(Math.abs(px), digits);
    return Number(text.replaceAll(",", "")) === 0 ? text : sign + text;
  }
  const per = Math.round(1 / spec.tick);
  const units = Math.round(Math.abs(px) / spec.tick);
  const whole = Math.floor(units / per);
  const n32 = ((units - whole * per) * 32) / per;
  const ff = String(Math.floor(n32)).padStart(2, "0");
  const sub = spec.tick * 32 < 1 ? `'${Math.floor((n32 - Math.floor(n32)) * 10 + 1e-9)}` : "";
  return `${units > 0 ? sign : ""}${whole}'${ff}${sub}`;
}
