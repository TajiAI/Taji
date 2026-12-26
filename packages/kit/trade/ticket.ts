// The order ticket's nodes as the kernel serves them (`trading/<acct>/ticket`, `draft`, an option door's preview): the shapes the ticket, the chart's order lines and the option builder read.
import type { components } from "@taji/wire";
import type { WireSpec } from "../chart/instrument";
import type { Session } from "../state/item";
import type { Controls } from "./rules";

/** The window's ⇧T off a plot (`keys.ts` route), dispatched on `window`: the chart the window watches opens its ticket. */
export const TICKET = "taji:ticket";

/** A pane's plugin as the person reads it (P9, by id): `<plugin>@<version>` written, `<plugin> <version>` installed. */
export const paneWho = (pane: { plugin: string; version: string; written: boolean }) => `${pane.plugin}${pane.written ? "@" : " "}${pane.version}`;

/** A preview's `fill`, the entry judged on the newest stored 1m bar. */
export type Fill = { model: string; verdict: "fills" | "rests" | "expires"; price: string | null; bar_utc: number };

/** The order door's preview body (`trading/orders/<class>/preview`), the parts the Confirm draws. */
export type Preview = {
  venue: { unsupported?: string; error?: string } | null;
  fill: Fill | null;
  net: { mid: string } | null;
  natural: string | null;
  /** `collateral` the cash set aside to open it, `premium` the net in dollars (a credit positive): the kernel's. */
  payoff: { max_gain: string | null; max_loss: string | null; collateral: string | null; premium: string; breakevens: string[]; vertices: [string, string][] } | null;
  contract: { multiplier?: string } | null;
  warnings: string[];
  /** Each leg's figures and their net per combo; `null` off a single leg. */
  greeks?: Greeks | null;
  /** The provider's feed that quoted `net`: `delayed`, `indicative`, `opra`; `null` with one feed. */
  feed?: string | null;
};

export type Figure = string | null;

/** A contract's vendor probabilities in/out of the money and of breakeven, off historical volatility and (`_iv`) implied. */
export type Probability = { itm: Figure; otm: Figure; be: Figure; itm_iv: Figure; otm_iv: Figure; be_iv: Figure; be_short_iv: Figure };

/** A preview's `greeks`, per share, off `provider` but the fields a leg's `computed` names (Taji's model); a figure neither gives is `null`. */
export type Greeks = {
  provider: string;
  legs: {
    contract: string;
    iv: Figure;
    delta: Figure;
    gamma: Figure;
    theta: Figure;
    vega: Figure;
    rho: Figure;
    theo: Figure;
    std_dev: Figure;
    probability?: Probability | null;
    computed?: string[];
  }[];
  net: { delta: Figure; gamma: Figure; theta: Figure; vega: Figure; rho: Figure };
};

/** An exit's distance off the anchor in each unit of the type menu: whole ticks, the rest two decimals, null where unknown. */
export type ExitBy = { ticks: string | null; pct: string | null; usd: string | null; balance_pct: string | null };

export type PricedPair = { take: string | null; stop: string; qty: string; reward_risk: string | null; take_by: ExitBy | null; stop_by: ExitBy };

export type TicketNode = {
  staged: true;
  /** The draft's terms' name: an edit or a place names the one it drew (`draft/{edit,place} {rev}`). */
  rev: string;
  header: string;
  /** `InstrumentClass`: `Equity`, `Future`, `Option`, `Crypto`, … */
  class: string;
  /** The `OrderKind` `draft/place` sends. */
  kind?: unknown;
  /** The draft's own numbers, which is what the pane's lines are drawn at, the kernel's figures beside them: each pair's
   *  `reward_risk` (null for a runner) and its exits' distance off the anchor; `next_pair_qty` the share one more pair
   *  would take; `defaults` the 75- and 25-tick exits off the anchor, their distances over the draft's whole qty (null on
   *  a symbol whose tick Taji does not know); `funds_pct` the percent of buying power the size spends, null where unknown. */
  prices: {
    entry: string;
    pairs: PricedPair[];
    next_pair_qty: string;
    defaults: { take: string | null; stop: string; take_by: ExitBy | null; stop_by: ExitBy } | null;
    funds_pct: string | null;
  };
  order_type: string;
  /** `line` the trigger's price at the spot, null unknown. */
  trail: (({ amount: number } | { percent: number }) & { line: string | null }) | null;
  /** The kernel's route (`trading/orders/<class>/route`): `fee` the estimated commission, null where not measured. */
  route:
    | { account: string; alias: string; live: boolean; rule: string; why: string; fee: string | null; rows?: components["schemas"]["RouteVerdict"][] }
    | { error: string; reason: string };
  stats: { label: string; value: string; basis: string }[];
  disposition: { chip: string; tone: "ok" | "warn" | "bad" | "mute"; note: string };
  drops: string | null;
  /** The kernel's chips and toggles, each `disabled` with its `reason`. */
  controls?: Controls;
  /** Why the send differs from what was asked (an extended-hours bracket waits for the open), else null. */
  notice: string | null;
  /** What the click sends, or why it cannot. */
  send: string;
  can_send: boolean;
  /** A spread's legs in a line, `+1 <contract> · −1 <contract>`. */
  legs?: string;
  /** An option draft's: the option door's preview of it, `{error}` its refusal, null until it lands. */
  preview?: Preview | { error: string } | null;
  /** The draft symbol's instrument, as the chart's `view` carries it. */
  instrument?: WireSpec;
  /** The instrument's newest two-sided quote off its stream, re-pushed as it ticks; null before that quote or while its source is shut. */
  quote?: { bid: string; ask: string; mid: string; ts: string } | null;
  /** `quote`'s ask − bid, null without it. */
  spread?: string | null;
  /** The price, and a stop limit's limit, against the quote's side the order trades at, in whole ticks: `Ask`, `Ask − 34`,
   *  `Bid + 2`; null without a quote or a known tick. */
  price_against?: string | null;
  limit_against?: string | null;
  /** The side of its quote the limit (a spread's net) follows until Send; `held` why it holds where it does not follow. */
  track?: { anchor: "bid" | "mid" | "ask"; held: string | null } | null;
  /** The ladder the price (a spread's net) steps on, each rung from its price; null where Taji knows no tick. */
  ticks?: { from: string; increment: string }[] | null;
  /** An agent's proposal; null (or, on a face only a mock writes, absent) on the hand's. */
  actor?: components["schemas"]["Proposal"] | null;
};

/** `trading/<acct>/ticket`: the face with `staged: true`, else `{ staged: false }`. */
export type TicketRead = TicketNode | { staged: false };

export const faced = (read: TicketRead | undefined): TicketNode | null => (read?.staged ? read : null);

/** The rev a place names: the answer's of this client's own edit it waited for, else the rev the Send rendered. */
export const revAfter = (edit: { status: number; body: unknown } | void, shown: string): string =>
  (edit && (edit.body as { rev?: string } | null)?.rev) || shown;

/** One leg of a spread as `kind.Spread.legs` spells it, `instrument` its item (`option:SPY261016P00500000`). */
export type SpreadLeg = { instrument: string; side: "Buy" | "Sell"; ratio: number; effect?: string };

/** A spread's net: `{"Debit": "2.15"}`, `{"Credit": …}` or `"Even"`. */
export type Net = { Debit: string } | { Credit: string } | "Even";

export type DraftNode = {
  /** The draft's item (`equity:AAPL`). */
  symbol: string;
  /** The draft's terms' name, the ticket's `rev`: an edit names the one it read (`draft/edit {rev}`). */
  rev: string;
  price: string;
  /** A stop limit's limit price, `null` off a stop limit. */
  limit?: string | null;
  spot: string;
  qty: string;
  side: string;
  order_type: string;
  trail: { amount: string } | { percent: string } | null;
  pairs: { take: string | null; stop: string; qty: string }[];
  risk_budget: string | null;
  /** A crypto pair's size in dollars; the units derive from it. */
  notional: string | null;
  tif: string;
  session: Session;
  /** The chart drawing that staged it, else null. */
  object?: string | null;
  /** The working order this draft's place cancels first, else null. */
  replaces?: string | null;
  /** A spread's legs, `[]` off one; the draft is then one spread at `net` and `price` is unused. */
  legs?: SpreadLeg[];
  net?: Net | null;
  /** A spread's exits on its net, in the net's word; `[]` with none. */
  exits?: { take: string | null; stop: string; qty: string }[];
  /** The side of its quote the limit (a spread's net) follows, null where it holds its price. */
  track?: "bid" | "mid" | "ask" | null;
};

/** The side a draft is sent as: a spread's (it has legs) by its net, sold for a credit, whatever its own `side` says. */
export const draftSide = ({ side, legs, net }: Pick<DraftNode, "side" | "legs" | "net">): "buy" | "sell" =>
  (legs?.length ? net && net !== "Even" && "Credit" in net : side.toLowerCase() === "sell") ? "sell" : "buy";
