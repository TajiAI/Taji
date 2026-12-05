// The Option chain as data: its table over the kernel's two chain reads (an expiry listing,
// then each expiry's strikes), the order ticket's words for the staged legs, and the pane's formats.
import { occOption } from "@taji/kit/chart/instrument";
import type { ChainQuery, ChainRow } from "@taji/plugin";
import { decimalNumber } from "@taji/kit/state/arrow";
import { itemOf, textOf } from "@taji/kit/state/item";
import type { DraftNode, Net, SpreadLeg } from "@taji/kit/trade/ticket";
import { occOf, optionOf, type Option } from "./legs";

/** The legs after a click on `occ`'s `side`: a staged cell drops its leg (`more`, a shift-click, adds one to its ratio instead), the other side of a staged contract turns it, any other contract is added. */
export function clicked(legs: SpreadLeg[], occ: string, side: SpreadLeg["side"], more = false): SpreadLeg[] {
  const at = legs.findIndex((leg) => occOf(leg) === occ);
  if (at === -1) return [...legs, { instrument: itemOf("option", occ), side, ratio: 1 }];
  if (legs[at]!.side === side && more) return legs.map((leg, i) => (i === at ? { ...leg, ratio: leg.ratio + 1 } : leg));
  if (legs[at]!.side === side) return legs.filter((_, i) => i !== at);
  return legs.map((leg, i) => (i === at ? { ...leg, side } : leg));
}

/** What a click posts for the legs after it: no leg clears the draft; one is a limit on that contract, as the chart stages; more edit the draft while it `holds` this chain's legs, else stage a spread. */
export function clickVerb(next: SpreadLeg[], holds: boolean): "draft/clear" | "single" | "draft/edit" | "draft/stage" {
  return next.length === 0 ? "draft/clear" : next.length === 1 ? "single" : holds ? "draft/edit" : "draft/stage";
}

/** Every expiry listed (1-824 DTE) and every strike: the Strategy builder's read. */
export const BUILDER_CHAIN: ChainQuery = { dte_from: 0, dte_to: 900, strikes: "all" };
/** The chain's listing: every expiry, no strikes. */
export const LISTING: ChainQuery = { strikes: 0 };
/** Expiries read as the listing lands; the rest on expand. */
export const FIRST_READ = 4;

/** One contract's figures off its row, `null` where the provider states none and the kernel derives none. */
export type Figures = {
  occ: string;
  bid: number | null;
  ask: number | null;
  mid: number | null;
  last: number | null;
  volume: number | null;
  oi: number | null;
  iv: number | null;
  delta: number | null;
  gamma: number | null;
  theta: number | null;
  vega: number | null;
  std_dev: number | null;
};

export function figures(row: ChainRow): Figures {
  return {
    occ: row.contract,
    bid: decimalNumber(row.bid),
    ask: decimalNumber(row.ask),
    mid: decimalNumber(row.mid),
    last: decimalNumber(row.last),
    volume: decimalNumber(row.volume),
    oi: decimalNumber(row.open_interest),
    iv: decimalNumber(row.iv),
    delta: decimalNumber(row.delta),
    gamma: decimalNumber(row.gamma),
    theta: decimalNumber(row.theta),
    vega: decimalNumber(row.vega),
    std_dev: decimalNumber(row.std_dev),
  };
}

/** `rows` under each contract's streamed row: a streamed field wins, the snapshot fills what the stream states none of. */
export function liveOver(rows: ChainRow[], live: Map<string, ChainRow>): ChainRow[] {
  return live.size === 0 ? rows : rows.map((row) => ({ ...row, ...live.get(row.contract) }));
}

export type Line = { strike: number; call: Figures | null; put: Figures | null };

/** One expiry's rows as lines, strikes ascending, a call and a put on each. */
export function lines(rows: ChainRow[]): Line[] {
  const by = new Map<number, Line>();
  for (const row of rows) {
    const strike = Number(row.strike);
    const line = by.get(strike) ?? by.set(strike, { strike, call: null, put: null }).get(strike)!;
    line[row.right] = figures(row);
  }
  return [...by.values()].sort((a, b) => a.strike - b.strike);
}

/** Where the spot pill stands in `lines`: before the first strike at or above it, `lines.length` past the last, -1 with no spot. */
export function spotIndex(lines: Line[], spot: number | null): number {
  if (spot === null) return -1;
  const at = lines.findIndex((line) => line.strike >= spot);
  return at === -1 ? lines.length : at;
}

/** The side columns, one order on both sides, each side scrolling under one offset: Delta, Last and Volume at
 *  fixed widths, the rest sharing what is left of the 601px side. */
export const COLUMNS: { id: string; head: string; width: number; text: (f: Figures) => string }[] = [
  { id: "delta", head: "Delta", width: 71, text: (f) => greek(f.delta, 4) },
  { id: "last", head: "Last", width: 66, text: (f) => dollars(f.last) },
  { id: "volume", head: "Volume", width: 66, text: (f) => count(f.volume) },
  { id: "iv", head: "IV", width: 64, text: (f) => pct(f.iv) },
  { id: "theta", head: "Theta", width: 64, text: (f) => greek(f.theta, 4) },
  { id: "gamma", head: "Gamma", width: 64, text: (f) => greek(f.gamma, 4) },
  { id: "vega", head: "Vega", width: 64, text: (f) => greek(f.vega, 4) },
  { id: "oi", head: "OI", width: 64, text: (f) => count(f.oi) },
];

/** The centre block's Bid Ask | Strike | Bid Ask, 82 82 146 82 82 and its two rules. */
const MID_W = 476;

/** The width of each side's whole columns that fit beside the centre block in `width`: none cut at rest. */
export function sideFit(width: number): number {
  const room = Math.max(0, (width - MID_W) / 2);
  let fit = 0;
  for (const one of COLUMNS) {
    if (fit + one.width > room) break;
    fit += one.width;
  }
  return fit || room;
}

export const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/** `2026-10-19` → `Oct 19` (`Oct 19, 2027` outside `year`). */
export const shortDate = (d: string, year?: string) => `${MONTHS[Number(d.slice(5, 7)) - 1]} ${Number(d.slice(8, 10))}${year && d.slice(0, 4) !== year ? `, ${d.slice(0, 4)}` : ""}`;
/** `2026-10-19` → `OCT 19, 2026`, the details' date chip. */
export const chipDate = (d: string) => `${MONTHS[Number(d.slice(5, 7)) - 1]!.toUpperCase()} ${Number(d.slice(8, 10))}, ${d.slice(0, 4)}`;
/** `2026-11-02` → `Mon`. */
export const weekday = (d: string) => DAYS[new Date(`${d}T12:00:00Z`).getUTCDay()]!;
/** `2026-11-02` → `11/2`. */
export const slashDate = (d: string) => `${Number(d.slice(5, 7))}/${Number(d.slice(8, 10))}`;

/** The Volume mode's strike filter. */
export const aroundName = (n: number) => `Around current price (±${n} strikes)`;

/** The window's settings holding the last underlying the pane showed, and its mode. */
export const UNDERLYING_KEY = "taji.options.underlying";
export const MODE_KEY = "taji.options.mode";

// ── Formats ──

export const DASH = "—";
/** Today in New York, `YYYY-MM-DD`. */
export const today = () => new Date().toLocaleDateString("en-CA", { timeZone: "America/New_York" });
/** A typed number, `null` when blank or not one. */
export const numberOf = (text: string): number | null => (text.trim() === "" || !Number.isFinite(Number(text)) ? null : Number(text));
/** Text's minus typographic. */
export const minus = (text: string) => text.replace("-", "−");
const fixed = (n: number, d: number) => n.toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d });
export const price = (n: number | null) => (n === null ? DASH : fixed(n, 2));
/** A signed figure's text, its minus typographic; one that rounds to zero carries none (`0.00`, never `−0.00`). */
const signed = (text: string) => (/^-[0.,]*$/.test(text) ? text.slice(1) : text.replace("-", "−"));
/** Dollars to the cent, a loss `−175.00`. */
export const money = (n: number) => minus(price(n));
/** Money: `$27.10`, a debit `−$39.65`. */
export const dollars = (n: number | null) => (n === null ? DASH : `${n < 0 ? "−" : ""}$${price(Math.abs(n))}`);
export const pct = (n: number | null) => (n === null ? DASH : `${signed(fixed(n * 100, 2))}%`);
export const greek = (n: number | null, d = 2) => (n === null ? DASH : signed(fixed(n, d)));
export const count = (n: number | null) => (n === null ? DASH : fixed(n, 0));
export const strikeText = (n: number) => n.toLocaleString("en-US", { maximumFractionDigits: 3 });

// ── Staging ──

/** The side's served quote as a limit: a bid or ask of zero or less is none (never a 0.00 limit), null to fall back. */
export function quotedLimit(row: ChainRow | undefined, side: SpreadLeg["side"]): number | null {
  const quoted = decimalNumber(side === "Buy" ? row?.ask : row?.bid);
  return quoted !== null && quoted > 0 ? quoted : null;
}

/** A spread's `spot` for `draft/stage`: the chain's own, else why not (never an option's price, never zero). */
export const spreadSpot = (quoted: number | null, underlying: string): { spot: string } | string => (quoted === null ? `No spot for ${underlying}` : { spot: quoted.toFixed(2) });

/** One leg's `draft/stage` body, as the chain tab stages: a limit at its ask (a buy) or bid (a sell), else at its mid,
 *  else its last; its spot the last trade, else that price. Null with no price at all. */
export function singleStage(row: ChainRow | undefined, side: SpreadLeg["side"], live: boolean) {
  const at = quotedLimit(row, side) ?? decimalNumber(row?.mid) ?? decimalNumber(row?.last);
  if (row === undefined || at === null) return null;
  const seen = decimalNumber(row.last) ?? at;
  return { symbol: itemOf("option", row.contract), price: at.toFixed(2), spot: seen.toFixed(2), side: side.toLowerCase(), order_type: "limit", live };
}

// ── The ticket's words ──

/** The legs by strike ascending, whatever the click order. */
export const byStrike = (legs: SpreadLeg[]): SpreadLeg[] => legs.toSorted((a, b) => Number(optionOf(a)?.strike ?? 0) - Number(optionOf(b)?.strike ?? 0));

/** A leg's contract: `11/2 590 Put`. */
export function legLine(leg: SpreadLeg): string {
  const o = optionOf(leg);
  return o ? `${slashDate(o.expiry)} ${strikeText(Number(o.strike))} ${o.right}` : "";
}

/** A leg's side: `Buy to open`, `Sell to close`. */
export const sideWords = (leg: SpreadLeg) => `${leg.side} to ${leg.effect?.toLowerCase() === "close" ? "close" : "open"}`;

/** The ticket's title: one leg `SPY 11/2 590 Put`; two of one right and expiry, bought and sold one for one,
 *  `SPY Put Credit Spread` (the kernel's net names credit or debit); anything else `SPY 3-Leg Custom`. */
export function structureName(legs: SpreadLeg[], net: Net | null | undefined): string {
  const os = legs.map(optionOf);
  if (os.length === 0 || os.some((o) => o === null)) return "";
  const [a, b] = os as Option[];
  if (os.length === 1) return `${a!.root} ${legLine(legs[0]!)}`;
  const vertical = os.length === 2 && a!.right === b!.right && a!.expiry === b!.expiry && legs[0]!.side !== legs[1]!.side && legs.every((leg) => leg.ratio === 1);
  if (vertical && net && net !== "Even") return `${a!.root} ${a!.right} ${"Credit" in net ? "Credit" : "Debit"} Spread`;
  return `${a!.root} ${os.length}-Leg Custom`;
}

/** The draft's option legs: a spread's own, else its one contract as a leg; none off an option. */
export function draftLegs(draft: DraftNode | null | undefined): SpreadLeg[] {
  if (!draft) return [];
  if (draft.legs?.length) return draft.legs;
  const option = occOption(textOf(draft.symbol));
  return option ? [{ instrument: draft.symbol, side: draft.side.toLowerCase() === "sell" ? "Sell" : "Buy", ratio: 1 }] : [];
}

/** What a click's legs post (`clickVerb`'s choice): the draft cleared, one leg staged at its quote, the held spread
 *  edited under `rev`, the draft's as read, or a new spread staged at the chain's spot; else why nothing is posted. */
export function legsPost(
  next: SpreadLeg[],
  verbed: "draft/clear" | "single" | "draft/edit" | "draft/stage",
  o: { rowOf: (occ: string) => ChainRow | undefined; item: string; spot: number | null; live: boolean; rev?: string },
): [string, object] | string {
  if (verbed === "draft/clear") return [verbed, {}];
  if (verbed === "draft/edit") return [verbed, { rev: o.rev, legs: next, live: o.live }];
  if (verbed === "single") {
    const occ = occOf(next[0]!);
    const staged = singleStage(o.rowOf(occ), next[0]!.side, o.live);
    return staged ? ["draft/stage", staged] : `No quote for ${occ}`;
  }
  const seated = spreadSpot(o.spot, textOf(o.item));
  return typeof seated === "string" ? seated : [verbed, { symbol: o.item, ...seated, legs: next, live: o.live }];
}
