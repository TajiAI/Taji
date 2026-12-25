// The Option chain as data: its table over the kernel's two chain reads (an expiry listing,
// then each expiry's strikes) and the pane's formats. A fork carries it, so it reads no draft (`draft.ts`).
import { decimalNumber, type ChainQuery, type ChainRow, type Expiry } from "@taji/plugin";

/** One expiry's every strike: the Strategy builder's read, an expiry at a time (a deep underlying's whole chain is
 *  thousands of contracts, decoded in one task). */
export const everyStrike = ({ expiry, root }: Pick<Expiry, "expiry" | "root">): ChainQuery => ({ expiry, root, strikes: "all" });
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
  /** The fields above the kernel worked out where the provider states none. */
  computed: string[];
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
    computed: row.computed ?? [],
  };
}

/** A contract's snapshot `row` under its streamed one: a streamed field wins, the snapshot fills what the stream states none of,
 *  each `computed` as the row it came off says. */
export const liveOver = (row: ChainRow, tick: ChainRow | undefined): ChainRow =>
  tick ? { ...row, ...tick, computed: [...(tick.computed ?? []), ...(row.computed ?? []).filter((name) => tick[name as keyof ChainRow] === undefined)] } : row;

/** A computed figure's tip. */
export const WORKED_OUT = "Worked out by Taji";
/** Whether the kernel worked out any of `fields` on `row`. */
export const workedOut = (row: { computed?: string[] } | undefined, fields: readonly string[]): boolean => row?.computed?.some((one) => fields.includes(one)) ?? false;

/** Each snapshot row's figures, kept while its streamed row stands: a drawn row renders only when its own contracts move. */
const made = new WeakMap<ChainRow, { tick: ChainRow | undefined; figures: Figures }>();

function figuresOver(row: ChainRow, tick: ChainRow | undefined): Figures {
  const held = made.get(row);
  if (held && held.tick === tick) return held.figures;
  const now = figures(liveOver(row, tick));
  made.set(row, { tick, figures: now });
  return now;
}

export type Line = { strike: number; call: Figures | null; put: Figures | null };

/** One expiry's rows under its streamed ones (`ticks`) as lines, strikes ascending, a call and a put on each. */
export function lines(rows: ChainRow[], ticks: ChainRow[] = []): Line[] {
  const live = new Map(ticks.map((tick) => [tick.contract, tick]));
  const by = new Map<number, Line>();
  for (const row of rows) {
    const strike = Number(row.strike);
    const line = by.get(strike) ?? by.set(strike, { strike, call: null, put: null }).get(strike)!;
    line[row.right] = figuresOver(row, live.get(row.contract));
  }
  return [...by.values()].sort((a, b) => a.strike - b.strike);
}

/** Whether any of `rows` under its streamed one shows one of `fields` worked out by the kernel. */
export function anyWorkedOut(rows: ChainRow[], ticks: ChainRow[] = [], fields: readonly string[]): boolean {
  const live = new Map(ticks.map((tick) => [tick.contract, tick]));
  return rows.some((row) => workedOut(figuresOver(row, live.get(row.contract)), fields));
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

/** The side columns' fields, as a row's `computed` names them. */
export const COLUMN_FIELDS = COLUMNS.map((one) => one.id);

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
/** A formatter a decimal count, each made once: making one costs some fifty times a format. */
const FIXED: Intl.NumberFormat[] = [];
const STRIKE = new Intl.NumberFormat("en-US", { maximumFractionDigits: 3 });
const fixed = (n: number, d: number) => (FIXED[d] ??= new Intl.NumberFormat("en-US", { minimumFractionDigits: d, maximumFractionDigits: d })).format(n);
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
export const strikeText = (n: number) => STRIKE.format(n);
