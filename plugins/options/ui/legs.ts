// The Strategy builder's legs as data: the draft's spread legs, the `options/payoff` read
// that prices them, and the edits its table and dialogs post with `draft/edit`. Every figure the builder shows is
// `options/payoff`'s; the arithmetic here only reshapes the draft.
import { occOption, spell, type DraftNode, type KernelInstrument, type Net, type SpreadLeg } from "@taji/plugin/kit";
import { itemOf, textOf, type ChainRow } from "@taji/plugin";

export type Option = { root: string; expiry: string; strike: string; right: "Call" | "Put" };
export type Greek = "delta" | "gamma" | "theta" | "vega" | "rho";
export const GREEKS: Greek[] = ["delta", "gamma", "rho", "theta", "vega"];
export const greekName = (g: Greek) => g[0]!.toUpperCase() + g.slice(1);

/** A what-if the window holds: three base ones at first. */
export type WhatIf = { id: number; days: number; iv: number; style: "dot" | "dash" | "solid"; on: boolean };
export const BASE_WHAT_IFS: WhatIf[] = [
  { id: 1, days: 5, iv: 0, style: "dot", on: false },
  { id: 2, days: 0, iv: 10, style: "dot", on: false },
  { id: 3, days: 0, iv: -10, style: "dot", on: false },
];
/** `Time +5d`, `IV +10%`, `IV −10%`, both words where both shift. */
export function whatIfName(w: Pick<WhatIf, "days" | "iv">): string {
  const sign = (n: number) => (n < 0 ? `−${-n}` : `+${n}`);
  const words = [w.days ? `Time ${sign(w.days)}d` : "", w.iv ? `IV ${sign(w.iv)}%` : ""].filter(Boolean);
  return words.join(", ") || "Time +0d";
}

export type Pair = [string, string];
/** `GET /read/options/payoff`'s answer as the builder reads it. */
export type PayoffAnswer = {
  provider: string;
  feed: "opra" | "indicative" | "delayed" | null;
  /** The kernel's: the legs' feed runs late, by `delay_s` seconds where the provider states it. */
  delayed: boolean;
  delay_s: number | null;
  spot: string | null;
  quote: { bid: string; ask: string; mid: string; theo: string | null };
  net: string;
  net_cost: string;
  qty: string;
  multiplier: string;
  legs: { instrument: KernelInstrument; side: "Buy" | "Sell"; ratio: number; row: ChainRow; spread_pct: string | null }[];
  payoff: {
    max_gain: string | null;
    max_loss: string | null;
    breakevens: string[];
    vertices: Pair[];
    current: Pair[];
    what_ifs: { days: number; iv_shift_pct: string; curve: Pair[] }[];
    probability: Pair[];
    probability_above: Pair[];
    win_rate: string | null;
    greek?: Pair[];
    greeks?: Record<Greek, string>;
  };
};

export const optionOf = (leg: SpreadLeg): Option | null => {
  const option = leg.instrument.startsWith("option:") ? occOption(textOf(leg.instrument))?.instrument : undefined;
  return option && "Option" in option ? option.Option : null;
};
export const occOf = (leg: SpreadLeg) => textOf(leg.instrument);
/** An option's leg item, `option:<OCC>`. */
export const optionItem = (option: Option) => itemOf("option", spell({ Option: option }));
/** The legs as the wire's `spread:` item, `spread:buy:1:<OCC>,sell:1:<OCC>`. */
export const spreadItem = (legs: SpreadLeg[]) => `spread:${legs.map((leg) => `${leg.side.toLowerCase()}:${leg.ratio}:${occOf(leg)}`).join(",")}`;

/** `options/payoff`'s one `symbols=` item: always a `spread:` item, a lone contract one leg; none without a leg. */
export const payoffItem = (legs: SpreadLeg[]): string | null => (legs.length > 0 ? spreadItem(legs) : null);

/** The draft's option legs on `item`, `[]` for any other draft (a single contract, shares, another underlying): the
 *  kernel holds a spread's legs to its `symbol`, whichever root they list under (`SPXW` on `index:$SPX`). */
export const draftLegs = (draft: DraftNode | null | undefined, item: string): SpreadLeg[] => (draft?.symbol === item ? (draft.legs ?? []) : []);

/** A net as one signed per-share price, a credit negative. */
export const signedNet = (net: Net | null | undefined): number | null =>
  net == null ? null : net === "Even" ? 0 : "Debit" in net ? Number(net.Debit) : -Number(net.Credit);
export const netOf = (signed: number): Net => (signed > 0 ? { Debit: signed.toFixed(2) } : signed < 0 ? { Credit: (-signed).toFixed(2) } : "Even");

/** `options/payoff`'s path for the shown legs (`hidden` their indexes, window-only), at the draft's `qty` and `net`. */
export function payoffPath(legs: SpreadLeg[], hidden: ReadonlySet<number>, qty: string | null, net: number | null, whatIfs: WhatIf[], greek: Greek | null): string | null {
  const item = payoffItem(legs.filter((_, i) => !hidden.has(i)));
  if (item === null) return null;
  const words = [`symbols=${encodeURIComponent(item)}`];
  if (qty !== null && qty !== "1") words.push(`qty=${qty}`);
  // A hidden leg leaves the rest at their own mid: the draft's net prices the whole set.
  if (net !== null && hidden.size === 0) words.push(`net=${net}`);
  const on = whatIfs.filter((w) => w.on);
  words.push(`what_if=${on.length ? encodeURIComponent(on.map((w) => `${w.days}:${w.iv}`).join(",")) : "none"}`);
  if (greek) words.push(`greek=${greek}`);
  return `options/payoff?${words.join("&")}`;
}

const gcd = (a: number, b: number): number => (b === 0 ? a : gcd(b, a % b));

/** Each leg's contracts: its ratio times the combos. */
export const sizesOf = (legs: SpreadLeg[], qty: number) => legs.map((leg) => leg.ratio * qty);

/** Legs at `sizes` contracts each: the combos their greatest common divisor, the ratios in lowest terms (the kernel's). */
export function sized(legs: SpreadLeg[], sizes: number[]): { legs: SpreadLeg[]; qty: number } | null {
  if (legs.length === 0 || sizes.length !== legs.length || sizes.some((n) => !Number.isInteger(n) || n < 1)) return null;
  const qty = sizes.reduce(gcd);
  return { legs: legs.map((leg, i) => ({ ...leg, ratio: sizes[i]! / qty })), qty };
}

/** A leg moved `steps` listed strikes along `strikes` (its expiry's, ascending); `null` off the list's ends. */
export function shiftedLeg(leg: SpreadLeg, steps: number, strikes: number[]): SpreadLeg | null {
  const option = optionOf(leg);
  if (!option) return null;
  const at = strikes.indexOf(Number(option.strike));
  const to = strikes[at + steps];
  if (at === -1 || to === undefined) return null;
  return { ...leg, instrument: optionItem({ ...option, strike: String(to) }) };
}

/** `options/payoff`'s figure at `x` off a curve, straight between its points; `null` off its ends. */
export function at(curve: Pair[], x: number): number | null {
  for (let i = 1; i < curve.length; i++) {
    const [x0, y0] = [Number(curve[i - 1]![0]), Number(curve[i - 1]![1])];
    const [x1, y1] = [Number(curve[i]![0]), Number(curve[i]![1])];
    if (x >= x0 && x <= x1) return x1 === x0 ? y0 : y0 + ((y1 - y0) * (x - x0)) / (x1 - x0);
  }
  return null;
}

/** Set prices' five picks as a signed net off the answer: Current the draft's, Best and Worst the legs' net bid and ask
 *  (a buy at its bid, a sell at its ask; the reverse), Mid the net mid, Theo the kernel's net theoretical price (to the cent). */
export function priceOf(pick: "current" | "best" | "worst" | "mid" | "theor", answer: PayoffAnswer, current: number | null): number | null {
  if (pick === "current") return current;
  if (pick === "best") return Number(answer.quote.bid);
  if (pick === "worst") return Number(answer.quote.ask);
  if (pick === "mid") return Number(answer.quote.mid);
  return answer.quote.theo === null ? null : Number(answer.quote.theo);
}

/** What a writing dialog was opened over: the account, the stage and the draft (`draftKey`). */
export type Asked = { account: string | null; stage: string | null; draft: string };
export const draftKey = (legs: SpreadLeg[], qty: number, net: number | null) => JSON.stringify([legs, qty, net]);

/** Why `what`'s Apply is refused now: the account or stage moved (`chart/orders.tsx`'s words), or the draft did (an
 *  agent's edit), since it opened; `null` when nothing moved. */
export function notSent(asked: Asked, now: Asked, what: string): string | null {
  if (asked.account !== now.account || asked.stage !== now.stage)
    return `Not sent: the account changed to ${now.account ? `${now.account} (${now.stage})` : `no ${now.stage ?? "known"} account`} while ${what} was open`;
  if (asked.draft !== now.draft) return `Not sent: the draft changed while ${what} was open`;
  return null;
}
