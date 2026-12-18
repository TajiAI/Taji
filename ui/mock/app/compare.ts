// The mock kernel's instrument comparison and route costs, on the kernel's rules (`study/compare.rs`, `route.rs`): an item
// bracketed at the idea's stop and take in percent, judged on the path's closes; a spread settling at intrinsic at the path's
// end, bought at the legs' natural ask; an event unpriced. Costs are each route's all-in: the declared fees below, both
// ways where the order carries a stop, plus exit slippage from the mock samples below. Mock only: the fees, samples and
// quotes are declared here, not measured.
import type { components } from "@taji/wire";
import type { StudyRun } from "@taji/kit/state/study";

type S = components["schemas"];
export type IdeaAsk = S["IdeaAsk"];
export type IdeaCompare = S["IdeaCompare"];
type IdeaRow = S["IdeaRow"];
type Cost = S["RouteCost"];
type Verdict = S["RouteVerdict"];

/** A link row as the route reads it. */
export type Account = { id: string; alias: string; brokerage: string; live: boolean; classes: string[] };
/** The order a route prices: `units` the contracts or shares, `pv` dollars per point of one (null unknown). */
export type Order = { class: "future" | "equity" | "option"; micro?: boolean; units: number; pv: number | null; exits: boolean };
export type Route = { chosen: Account; rule: "named" | "auto"; why: string; fee: string | null; rows: Verdict[] };

/** What each brokerage trades, where the fixture's link row declares none. */
const TRADES: Record<string, string[]> = { tradestation: ["future"], alpaca: ["equity", "option"], "robinhood-agentic": [] };
/** Declared fee per contract (a share for an equity), by brokerage and class (`micro` a future's own). */
const FEES: Record<string, Record<string, number>> = {
  tradestation: { future: 1.75, micro: 0.5 },
  alpaca: { equity: 0, option: 0.5 },
};
/** The stop fills the mock's accounts hold, newest 40, paper: TradeStation's futures 0.2 pts, Alpaca's equities $0.01; the limit entries TradeStation's futures 25, 64% filled. */
const SAMPLES: Record<string, Record<string, { fills: number; points: number; limits: number; fill_rate: string | null }>> = {
  tradestation: { future: { fills: 40, points: 0.2, limits: 25, fill_rate: "0.64" } },
  alpaca: { equity: { fills: 40, points: 0.01, limits: 0, fill_rate: null } },
};
const MIN = 20;
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/** A future's dollars per point and whether it is a micro. */
const FUTURES: Record<string, { pv: number; micro?: boolean }> = { NQZ26: { pv: 20 }, MNQZ26: { pv: 2, micro: true } };
/** The mock's option quotes, `<root> <YYMMDD> <P|C> <strike>` → bid and ask: the natural ask of a spread is its bought legs' ask less its sold legs' bid. */
const QUOTES: Record<string, [number, number]> = {
  "QQQ 261209 P 524": [1.78, 1.85],
  "QQQ 261209 P 521": [0.75, 0.82],
};

/** `x` rounded half away from zero to `places`, written with them all. */
const dp = (x: number, places: number) => (Math.sign(x) * (Math.round(Math.abs(x) * 10 ** places + 1e-9) / 10 ** places)).toFixed(places).replace(/^-(0\.0+)$/, "$1");
const num = (x: string | number) => Number(x);
const key = (symbol: string) => symbol.slice(symbol.indexOf(":") + 1);

/** The one-way fee `account` charges for `order`, null where not measured. */
const feeOf = (account: Account, order: Order): string | null => {
  const per = FEES[account.brokerage]?.[order.micro ? "micro" : order.class];
  return per === undefined ? null : dp(per * order.units, 2);
};

/** Whether `name` is a micro future. */
export const micro = (name: string) => FUTURES[name]?.micro === true;

/** `account`'s cost for `order`, the kernel's `cost_of_row`. */
function cost(account: Account, order: Order): Cost {
  const sample = SAMPLES[account.brokerage]?.[order.class];
  const fee = feeOf(account, order);
  const fees = fee === null ? null : dp(order.exits ? num(fee) * 2 : num(fee), 2);
  const fills = sample?.fills ?? 0;
  const slippage = sample && sample.fills >= MIN && order.exits && order.pv !== null ? { points: dp(sample.points, 4), usd: dp(sample.points * order.pv * order.units, 2) } : null;
  const paper = !account.live;
  const both = order.exits ? " both ways" : "";
  const basis =
    fees === null
      ? "fee not measured"
      : !order.exits
        ? `fees $${fees}; no stop, no exit slippage`
        : slippage
          ? `fees $${fees}${both} + exit slippage ${slippage.points} pts ($${slippage.usd}), mean of the last ${fills} stop fills${paper ? ", paper" : ""}`
          : `fees $${fees}${both}; exit slippage not measured: ${fills} stop fills of ${MIN}`;
  return {
    fees,
    slippage,
    fills,
    fill_rate: sample && sample.limits >= MIN ? sample.fill_rate : null,
    limits: sample?.limits ?? 0,
    all_in: fees === null ? null : dp(num(fees) + num(slippage?.usd ?? 0), 2),
    paper,
    basis,
  };
}

const trades = (account: Account, klass: string) => (TRADES[account.brokerage] ?? account.classes).includes(klass);

/** The route for `order` over `accounts`, the sim row aside: the row `named`, else the lowest fee (a row whose fee is not
 *  measured last, ties the link's order). A refusal's words where no row can take it. */
export function route(accounts: Account[], order: Order, named?: Account): Route | string {
  const rows = accounts.filter((one) => one.brokerage !== "sim" || one.id === named?.id);
  const priced = rows.map((account) => ({ account, cost: trades(account, order.class) ? cost(account, order) : null }));
  const open = priced.filter((one) => one.cost);
  const lowest = open.reduce<(typeof open)[number] | null>((best, one) => (best === null || (one.cost!.fees !== null && (best.cost!.fees === null || num(one.cost!.fees) < num(best.cost!.fees))) ? one : best), null);
  const won = named ? { account: named, cost: cost(named, order) } : lowest;
  if (!won) return `no row trades ${order.class}`;
  const best = feeOf(won.account, order);
  const verdicts = priced.map(({ account, cost: c }): Verdict => {
    const base = { account: account.id, alias: account.alias, cost: c, fee: c ? feeOf(account, order) : null };
    if (account.id === won.account.id) return { ...base, cost: won.cost, reason: null, verdict: "chosen" };
    if (!c) return { ...base, reason: `does not trade ${order.class}`, verdict: "skipped" };
    const lost = named ? `account named: ${named.id}` : base.fee === null ? "fee not measured" : num(base.fee) === num(best ?? "0") ? "fee $0 tie: link order" : `fee $${base.fee} > $${best}`;
    return { ...base, reason: lost, verdict: "passed" };
  });
  const [rule, why] = named ? (["named", "account named"] as const) : (["auto", best === null ? "fee not measured: link order" : `lowest fee: $${best} on this order`] as const);
  return { chosen: won.account, rule, why, fee: best, rows: verdicts };
}

/** The kernel's `ask` faults as `bad_ask` words, else null. */
export function check(ask: IdeaAsk): string | null {
  if (ask.candidates.length < 1 || ask.candidates.length > 8) return "candidates are 1 to 8";
  const [entry, stop, take] = [num(ask.entry), num(ask.stop), num(ask.take)];
  const [lo, hi] = ask.side.toLowerCase() === "buy" ? [stop, take] : [take, stop];
  if (!(0 < lo && lo < entry && entry < hi)) return ask.side.toLowerCase() === "buy" ? "a buy's stop is under its entry and its take above" : "a sell's stop is above its entry and its take under";
  for (const one of ask.candidates) {
    if (one.kind === "event") continue;
    if (!(num(one.qty) > 0 && num(one.price) > 0)) return `${one.symbol}: qty and price are positive`;
    if (one.kind === "spread") {
      if (one.legs.length < 1 || one.legs.length > 4) return `${one.symbol}: a spread has 1 to 4 legs`;
      const legs = one.legs.map((leg) => ({ ...leg, ...occ(leg.instrument) }));
      if (legs.some((leg) => !leg.right || leg.ratio < 1)) return `${one.symbol}: a spread's legs are options, ratio ≥ 1`;
      const calls = (side: string) => legs.filter((leg) => leg.side === side && leg.right === "C").reduce((n, leg) => n + leg.ratio, 0);
      if (calls("Sell") > calls("Buy")) return "a spread's risk is defined: every short call covered";
    }
  }
  return null;
}

/** An option item's series (`option:QQQ261209P00524000`). */
function occ(item: string): { root?: string; date?: string; right?: "P" | "C"; strike?: number } {
  const m = /^option:([A-Z]+)(\d{6})([PC])(\d{8})$/.exec(item);
  return m ? { root: m[1], date: m[2], right: m[3] as "P" | "C", strike: Number(m[4]) / 1000 } : {};
}

/** The study's symbol and each session's returns from the entry close, off its path row: the split side's listed sessions, else every full path. A refusal's `[status, error, reason]`. */
export function sessions(run: StudyRun | undefined, split: IdeaAsk["split"]): { symbol: string; paths: number[][] } | [number, string, string] {
  const card = run?.card;
  const paths = card?.rows.find((row) => row.paths?.lines?.length)?.paths;
  if (!card || !paths) return [404, "not_found", "no such study, or it has no card"];
  let lines = paths.lines!;
  if (split) {
    const finding = card.splits?.[split.index]?.rows.find((row) => row.above === split.above)?.finding;
    if (finding?.state !== "insufficient") return [409, "not_listed", "the split's sessions are listed under the floor only"];
    const at = new Set(finding.cases.map((one) => one.at));
    lines = lines.filter((line) => at.has(line.at));
  }
  const each = lines.map((line) => line.returns.slice(paths.span[0]));
  return each.length ? { symbol: paths.today?.symbol ?? "", paths: each } : [409, "no_sessions", "the study has no session paths"];
}

const BASIS = (symbol: string) =>
  `Each session's path from the entry close, its exits judged on bar closes; another symbol moves as ${key(symbol)} moved, in percent; a spread settles at intrinsic at the path's end, bought at the legs' natural ask; costs are each route's all-in. Borrow, exchange and regulatory fees are not counted beyond the SEC sale fee a route's venue declares.`;
const EVENT = "no linked provider quotes event contracts";

type Payoffs = { at_risk: number; reward: number; each: number[] };

/** The comparison `ask` makes over `paths` (the study's symbol `symbol`), `accounts` the link's rows, `today` the kernel clock's ET date as `YYMMDD`. */
export function compare(ask: IdeaAsk, id: string, symbol: string, paths: number[][], accounts: Account[], today: string): IdeaCompare {
  const buy = ask.side.toLowerCase() === "buy";
  const [entry, stop, take] = [num(ask.entry), num(ask.stop), num(ask.take)];
  const [fs, ft, s] = [Math.abs(entry - stop) / entry, Math.abs(take - entry) / entry, buy ? 1 : -1];
  const routed = (order: Order) => {
    const r = route(accounts, order);
    return typeof r === "string" ? r : ([r.chosen.id, r.rows.find((row) => row.verdict === "chosen")!.cost!.all_in] as const);
  };
  const rows = ask.candidates.map((one): IdeaRow => {
    if (one.kind === "event") return { label: one.label, symbol: null, pays: "binary", at_risk: null, reward: null, costs: null, account: null, ev_per_usd: null, terms: null, why: EVENT };
    const [qty, price] = [num(one.qty), num(one.price)];
    if (one.kind === "item") {
      const name = key(one.symbol);
      const future = one.symbol.startsWith("future:");
      const facts = future ? FUTURES[name] : { pv: 1 };
      const plural = qty === 1 ? "" : "s";
      const label = future ? `${name} · ${qty} ${facts?.micro ? "micro" : "future"}${plural}` : `${name} · ${buy ? "" : "short "}${qty} shares`;
      const costed = routed({ class: future ? "future" : "equity", micro: facts?.micro, units: qty, pv: facts?.pv ?? null, exits: true });
      if (!facts) return unpriced(label, one.symbol, "bracket", costed, `no point value for ${one.symbol}`);
      const notional = price * qty * facts.pv;
      const each = paths.map((returns) => {
        let last = 0;
        for (const r of returns.slice(1)) {
          const m = s * r;
          if (m <= -fs) return -fs * notional;
          if (m >= ft) return ft * notional;
          last = m;
        }
        return last * notional;
      });
      return priced(label, one.symbol, "bracket", costed, { at_risk: fs * notional, reward: ft * notional, each });
    }
    const legs = one.legs.map((leg) => ({ ...leg, ...occ(leg.instrument) }));
    const odd = legs.filter((leg) => leg.date !== today).length;
    const right = legs.every((leg) => leg.right === "P") ? " put" : legs.every((leg) => leg.right === "C") ? " call" : "";
    const first = legs[0]!.date ?? "";
    const when = odd ? `${MONTHS[Number(first.slice(2, 4)) - 1]} ${Number(first.slice(4))}` : "0DTE";
    const label = `${key(one.symbol)} ${when}${right} spread ×${qty}`;
    const costed = routed({ class: "option", units: qty * legs.reduce((n, leg) => n + leg.ratio, 0), pv: 100, exits: false });
    const quotes = legs.map((leg) => ({ leg, quote: QUOTES[`${leg.root} ${leg.date} ${leg.right} ${leg.strike}`] }));
    const missing = quotes.find((q) => !q.quote);
    if (missing) return unpriced(label, one.symbol, "spread", costed, `no net quote: no quote for ${missing.leg.instrument}`);
    const net = quotes.reduce((n, { leg, quote }) => n + (leg.side === "Buy" ? quote![1] : -quote![0]) * leg.ratio, 0);
    const size = qty * 100;
    const payoff = (at: number) => (legs.reduce((v, leg) => v + (leg.side === "Buy" ? 1 : -1) * leg.ratio * Math.max(0, leg.right === "C" ? at - leg.strike! : leg.strike! - at), 0) - net) * size;
    const strikes = legs.map((leg) => leg.strike!);
    const ends = [0, ...strikes, 2 * Math.max(...strikes)].map(payoff);
    const each = paths.map((returns) => payoff(price * (1 + (returns.at(-1) ?? 0))));
    return priced(label, one.symbol, "spread", costed, { at_risk: -Math.min(...ends), reward: Math.max(...ends), each });
  });
  return { id, study: ask.study, idea: `${buy ? "Buy" : "Sell"} ${key(symbol)} ${ask.entry} · stop ${ask.stop} · take ${ask.take}`, sessions: paths.length, basis: BASIS(symbol), rows };
}

type Costed = string | readonly [string, string | null];

/** A row whose payoff or quote is missing: its figures null, `why` the words. */
function unpriced(label: string, symbol: string, pays: IdeaRow["pays"], costed: Costed, why: string): IdeaRow {
  const [account, costs] = typeof costed === "string" ? [null, null] : costed;
  return { label, symbol, pays, at_risk: null, reward: null, costs, account, ev_per_usd: null, terms: null, why };
}

function priced(label: string, symbol: string, pays: IdeaRow["pays"], costed: Costed, p: Payoffs): IdeaRow {
  const row = unpriced(label, symbol, pays, costed, typeof costed === "string" ? costed : costed[1] === null ? `fee not measured on ${costed[0]}` : "");
  const cents = (x: number) => dp(x, 2);
  const [took, stopped, between] = [[] as number[], [] as number[], [] as number[]];
  for (const x of p.each) (cents(x) === cents(p.reward) ? took : cents(x) === cents(-p.at_risk) ? stopped : between).push(x);
  const mean = (xs: number[]) => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : null);
  const net = row.costs === null ? null : (mean(p.each) ?? 0) - num(row.costs);
  return {
    ...row,
    why: row.why || null,
    at_risk: cents(p.at_risk),
    reward: cents(p.reward),
    ev_per_usd: net !== null && p.at_risk > 0 ? dp(net / p.at_risk, 2) : null,
    terms: {
      took: { n: took.length, usd: cents(p.reward) },
      stopped: { n: stopped.length, usd: cents(-p.at_risk) },
      between: { n: between.length, avg: mean(between) === null ? null : cents(mean(between)!) },
      net: net === null ? null : cents(net),
    },
  };
}
