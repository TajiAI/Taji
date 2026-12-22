// The landing film's chapter 6, "The trade is still yours", on chapter 3's desk 40 minutes on: NQ has climbed eight bars to
// 21,472 under the call wall and the study card shows chapter 4's study, kept (`site-trade-kept`, where the reel starts),
// its count since kept on its head; the alert the kept card set fires, the woken agent compares the idea five ways and the order at
// each linked broker, stages a short from the wall on TradeStation's paper
// account, the one that routes futures, seated as the mock kernel seats an agent's stage, drawn on the chart (its grips and
// Submit chip) and proposed on the island's card (`site-trade-alert`); then, its target at 21,420, the chip pressed and the
// mock kernel's send working it (`site-trade-placed`). Mock only: the figures are the storyboard's (taji.is `demo.js`), the
// study is `siteStudy.ts`', the comparison and the routes' costs are the mock kernel's (`compare.ts`) off the study's paths.
import type { Row } from "@taji/plugin";
import type { Kind, Watch } from "@taji/kit/chart/alerts";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import { KEPT, seat } from "./kernel";
import { compare, sessions, type Account, type IdeaAsk, type IdeaCompare } from "./compare";
import type { Scene, Tree } from "./scenes";
import { book, busyHand, day, prng, said, WALLS, type SiteKit } from "./site";
import type { FilmState } from "./site/film/state";
import { carded, SPLITTING } from "./siteEdge";
import { ID, kept, study } from "./siteStudy";
import { CARD, CHART, nqDay, type LevelsKit } from "./siteLevels";
import absorption from "./site/absorption.json";

/** What `scenes.ts` lends: chapter 3's built desk (`site-tools-built`), its `LevelsKit` to lay the longer day out again, `quoteBody`, `alertRow` and `ours`. */
export type TradeKit = {
  desk: Scene;
  quote: SiteKit["quote"];
  levels: LevelsKit;
  alert: (id: string, symbol: string, when: Watch["when"], price: number | Kind, more: Partial<Watch>) => Watch;
};

const DESK = root.active;
const ALERTS = `desk/${DESK}/watches`;
/** 13:58:00 ET, two minutes before Warsh. */
export const AT = Date.UTC(2026, 11, 9, 18, 58) / 1000;
const SYMBOL = "future:NQZ26";
const PER_POINT = 20;
const [ENTRY, STOP, TARGET, DRAGGED] = [21_478, 21_495, 21_444, 21_420];
const SPOT = 21_472;
/** The forming bar's high: it crossed the call wall, which fired the alert, and fell back under it. */
const POKE = 21_480.75;
/** Chapter 6's trading account, TradeStation's paper (SIM) futures one, and the fixture's Alpaca paper one, which trades no
 *  futures: linked beside the book's Robinhood one, a data source that routes no order. */
const TRADESTATION = "tradestation_2290";
const ALPACA = root.link.accounts.find((row) => row.brokerage === "alpaca")!;
const DRAFT_REV = "0199a1b2-0000-7000-8000-0000000009b1";
/** The trading day's start, CME Globex's 17:00 CT open the evening before. */
const SINCE = Date.UTC(2026, 11, 8, 23) / 1000;

const px = (p: number) => p.toFixed(2);
const on = (p: number) => Math.round(p * 4) / 4;

/** `day()` closed at 13:15, then eight bars to the one forming at 13:55: climbing to 21,472; the last two reach within 10 points
 *  of the call wall and close under it, the forming one, by `AT`, through it to `POKE` and back, where `dayPrints` lifts the wall that
 *  `taji-orderflow` marks absorbed (`site/absorption.json`). */
export function climbed(): Row[] {
  const rows = day().map((row) => ({ ...row, closed: true }));
  const r = prng(61);
  const closes = [21_409.5, 21_418.25, 21_431, 21_425.5, 21_441.75, 21_454, 21_463.5, SPOT];
  const highs: Record<number, number> = { 6: 21_471.75, 7: POKE };
  let [open, t] = [rows.at(-1)!.c, rows.at(-1)!.t];
  for (const [i, c] of closes.entries()) {
    t += 300;
    const last = i === closes.length - 1;
    rows.push({ t, o: open, h: highs[i] ?? on(Math.max(open, c) + 1 + r() * 5), l: on(Math.min(open, c) - 1 - r() * 5), c, v: Math.round(5_000 + 9_000 * r()), closed: !last });
    open = c;
  }
  return rows;
}

/** The desk at `AT`: NQ's quote and book at the last price. */
function later(kit: TradeKit, tree: Tree): Tree {
  const quote = tree["quotes/NQZ26"] as { prev_close: string };
  const change = SPOT - Number(quote.prev_close);
  return {
    ...tree,
    ...book(kit, SPOT, AT),
    "quotes/NQZ26": { ...quote, last: String(SPOT), as_of: AT, change: change.toFixed(2), change_pct: ((change / Number(quote.prev_close)) * 100).toFixed(4) },
    "data/liveness": { state: "live", last_tick_utc: AT, upstreams: [{ provider: "databento", symbol: "NQZ26", timeframe: "5m", state: "live", last_tick_utc: AT }] },
  };
}

/** The comparison the agent asks for: the idea on the kept recount's above side, five ways. QQQ at NQ ÷ 41, the mock's own ratio. */
const QQQ = 523.7;
const ASK: IdeaAsk = {
  study: ID,
  split: { index: 0, above: true },
  side: "sell",
  entry: String(ENTRY),
  stop: String(STOP),
  take: String(TARGET),
  candidates: [
    { kind: "item", symbol: SYMBOL, qty: 1, price: ENTRY },
    { kind: "item", symbol: "future:MNQZ26", qty: 10, price: ENTRY },
    { kind: "item", symbol: "equity:QQQ", qty: 820, price: QQQ },
    {
      kind: "spread",
      symbol: "equity:QQQ",
      price: QQQ,
      qty: 3,
      legs: [
        { instrument: "option:QQQ261209P00524000", ratio: 1, side: "Buy" },
        { instrument: "option:QQQ261209P00521000", ratio: 1, side: "Sell" },
      ],
    },
    { kind: "event", label: "Event · NDX under 21,450 at close ×600" },
  ],
};
const COMPARE = "cmp-1";

/** The agent's stage as the chat's call sends it: a short at the wall, its take and stop, one contract, naming its comparison. */
const STAGE = { symbol: SYMBOL, side: "sell", qty: 1, price: px(ENTRY), spot: px(SPOT), order_type: "limit", pairs: [{ take: px(TARGET), stop: px(STOP) }], compare: COMPARE };

/** The draft and ticket the agent's stage (chat `session`) leaves on `tree`, the target at `take`, seated as the mock kernel seats it. */
function staged(tree: Tree, account: string, session: string, made: IdeaCompare, take = TARGET): Tree {
  const seated = { ...tree, [KEPT(DESK)]: [made] };
  const paths = seat(seated, account, "stage", { ...STAGE, pairs: [{ take: px(take), stop: px(STOP) }] }, DRAFT_REV, { Agent: { session_id: session, rationale: "" } });
  return Object.fromEntries(paths.map((path) => [path, seated[path]]));
}

/** A day's NQZ26 trade on TradeStation: in at `open` (ET hour and minute) on `side`, out at `close`, each at its bar's close. */
type Trade = { open: [number, number]; close: [number, number]; side: "Buy" | "Sell" };
const TRADES: Trade[] = [
  { open: [9, 45], close: [10, 10], side: "Buy" },
  { open: [11, 15], close: [11, 40], side: "Sell" },
  { open: [12, 30], close: [12, 55], side: "Buy" },
];
const FEE = 2.12;

/** TradeStation's paper account at `AT`: flat, the day's three round trips its fills, as the kernel's view reads it. */
function tradestation(rows: Row[], book: { money: Record<string, unknown>; clock: unknown }): Tree {
  const instrument = { Future: { root: "NQ", year: 2026, month: 12 } };
  // 09:45 ET on the 9th is 14:45Z: EST is five hours behind.
  const at = ([h, m]: [number, number]) => Date.UTC(2026, 11, 9, h + 5, m) / 1000;
  const close = (t: number) => rows.find((row) => row.t === t)!.c;
  const fills = TRADES.flatMap((trade, i) => {
    const [t0, t1] = [at(trade.open), at(trade.close)];
    const [p0, p1] = [close(t0), close(t1)];
    const realized = (trade.side === "Buy" ? p1 - p0 : p0 - p1) * PER_POINT;
    const fill = (n: number, t: number, p: number, side: string, closing: boolean) => ({
      at: t,
      basis_at_close: closing ? px(p0) : null,
      closed: closing ? "1" : null,
      execution_id: `ts-nq-${i * 2 + n}`,
      fee: FEE.toFixed(2),
      id: `00000000-0000-0000-0006-0000000000${i * 2 + n}0`,
      instrument,
      item: SYMBOL,
      leg: null,
      multiplier: String(PER_POINT),
      order_id: `o-ts-nq-${i * 2 + n}`,
      owner: "human",
      price: px(p),
      qty: "1",
      realized: closing ? realized.toFixed(2) : null,
      side,
      source: "BrokerWire",
    });
    return [fill(1, t0, p0, trade.side, false), fill(2, t1, p1, trade.side === "Buy" ? "Sell" : "Buy", true)];
  });
  const realized = fills.reduce((sum, one) => sum + Number(one.realized ?? 0), 0);
  const fees = FEE * fills.length;
  const equity = 50_000 + realized - fees;
  const pnl = realized - fees;
  const base = `trading/${TRADESTATION}`;
  return {
    [`${base}/account`]: {
      account: TRADESTATION,
      arm: "paper",
      positions: [],
      halt: false,
      halt_reason: null,
      day: { since_utc: SINCE, fills: fills.length, venue_fills: fills.length, unpriced: 0, realized: realized.toFixed(2), unrealized: "0", fees: fees.toFixed(2), fee_rows: [], pnl: pnl.toFixed(2), pct: ((pnl * 100) / (equity - pnl)).toFixed(2) },
      open_risk: "0",
      money: { ...book.money, cash: equity.toFixed(2), equity: equity.toFixed(2), buying_power: (equity * 2).toFixed(2), regt_buying_power: (equity * 2).toFixed(2), options_buying_power: equity.toFixed(2), non_marginable_buying_power: equity.toFixed(2), maintenance_margin: "0", asof_utc: AT },
      margin: null,
      clock: book.clock,
      routes: null,
    },
    [`${base}/orders`]: [],
    [`${base}/fills`]: fills,
    [`${base}/ticket`]: { staged: false },
    [`${base}/draft`]: null,
    [`${base}/plans`]: [],
    [`${base}/awaiting`]: { rows: [] },
  };
}

type Linked = { accounts: (Account & { classes: string[] })[] };
/** The link with TradeStation's paper futures account and Alpaca's after the rest. */
function withBrokers(link: Linked, book: string) {
  const robinhood = link.accounts.find((row) => row.id === book)!;
  const tradestation = { ...robinhood, id: TRADESTATION, brokerage: "tradestation", alias: "TradeStation ····2290", tail: "2290", record: "tradestation", classes: ["future"], live: false };
  return { ...link, accounts: [...link.accounts, tradestation, ALPACA] };
}

/** The recount's statuses: chapter 5's last carried over, then chapter 6's. */
const PLAN = [SPLITTING.recount.entry, "Recounted: 15 of 19", "Alert at the call wall", "Kept on your desk"];

/** The woken turn's plan rows, which the working card draws. */
const WOKE = ["Read the alert on the kept card", "Compared 5 instruments for this idea", "Priced the order at your linked brokers", "Staged a short at the wall on TradeStation paper: gamma and absorption"];

/** The four scenes over `kit`, and what chapter 6's reel lands live: the fire, the woken turn's frames, the staged draft and
 *  the recount's statuses; the sent bracket is the mock kernel's answer to the chip's press. */
export function siteTrade(kit: TradeKit) {
  const [book, account] = [kit.desk.book!, TRADESTATION];
  const rows = climbed();
  const run = kept(study(rows), AT - 120);
  const { all } = run.card!.rows[0]!;
  const recount = run.card!.splits!.find((one) => one.sides[0] === "Positive gamma")!.rows.find((row) => row.above)!.all;
  /** The alert's message: the fire's words, and the woken turn's prompt: the absorption seen live, the kept recount's count. */
  const words = `NQ crossed the call wall · sellers absorbed the buying at the wall · tested: ${recount.hits} of ${recount.n}`;
  const built = later(kit, carded(nqDay(kit.levels, rows, { marks: absorption.rows, now: AT }), run, { tested: true, text: `kept · tested: ${all.hits} of ${all.n}`, study: ID, at_utc: AT - 120 }));
  const robinhood = built[`trading/${book}/account`] as { money: Record<string, unknown>; clock: unknown };
  const desk: Tree = {
    ...built,
    link: withBrokers(built.link as Linked, book),
    ...tradestation(rows, robinhood),
    [`trading/${account}/capability`]: built[`trading/${book}/capability`],
    "trading/orders/future/route": { account },
  };
  // The comparison the agent's call keeps, on the kernel clock's ET date (the 9th).
  const found = sessions(run, ASK.split);
  if (Array.isArray(found)) throw new Error(`the recount's sessions are not listed: ${found[2]}`);
  const made = compare(ASK, COMPARE, found.symbol, found.paths, (desk.link as Linked).accounts, "261209");
  const evs = made.rows.map((row) => Number(row.ev_per_usd ?? -Infinity));
  if (evs[0]! <= 0 || evs.some((ev) => ev > evs[0]!)) throw new Error(`the future is not the best EV per $1: ${JSON.stringify(made.rows)}`);
  const keeps = { [KEPT(DESK)]: [made] };
  // The kept card's alert as `watches/add` takes it: NQ's price crossing up through the call wall `taji-gex.levels` serves.
  const wall: Kind = { product: { name: "taji-gex.levels", column: "call_wall", label: "Call wall" } };
  const alert = kit.alert("al1", SYMBOL, "crosses_up", wall, {
    of: "price",
    interval: "5m",
    name: "Call wall",
    message: words,
    spot: SPOT,
    source: "databento",
    added_utc: AT - 120,
  });
  const fire = { at_utc: AT, price: WALLS.call_wall + 0.25, read: false };
  // The fire framed once the page has drawn: a fire is told only when it lands after the alerts were read.
  const fired = { [ALERTS]: [{ ...alert, state: "triggered", fires: [fire], fired: fire }] } as Tree;
  const chat = kit.desk.chats![DESK]!;
  const s = said(chat.session);
  // The recount reads the chart and focuses the kept card: the turn's spotlight.
  const layout = `desk/${DESK}/layout`;
  const named = [
    ...s.called("c6a", "read", { route: `read/desk/${DESK}/chart/${CHART}/indicators` }),
    ...s.called("c6b", "call", { route: `verb/${layout}/focus_pane`, body: { pane_id: CARD } }, { node: layout, pane_ids: [] }),
  ];
  /** The desk's chat going on into the recount: its frames, then `frames`. */
  const [pending, completed] = s.called(
    "c6s",
    "stage",
    { route: `verb/trading/${account}/draft/stage`, body: STAGE },
    { rev: DRAFT_REV },
  );
  const [asking, asked] = s.called("c6c", "call", { route: `verb/desk/${DESK}/instruments/compare`, body: ASK }, made);
  const woke = {
    // The alert is on the chart: the woken turn reads it there first, where it stages.
    ask: [s.asked(words), ...s.called("c6r", "read", { route: `read/desk/${DESK}/chart/${CHART}/indicators` }), s.plan(WOKE.slice(0, 1), true)],
    compared: [asking, asked, s.plan(WOKE.slice(0, 2), true)],
    priced: [s.plan(WOKE.slice(0, 3), true)],
    staged: [pending, completed, s.plan(WOKE, true)],
    done: [s.plan(WOKE), ...s.answered()],
  };
  const turned = [...woke.ask, ...woke.compared, ...woke.priced, ...woke.staged, ...woke.done];
  const chats = (...frames: typeof chat.frames) => ({ [DESK]: { session: chat.session, frames: [...chat.frames, s.asked(SPLITTING.recount.ask), ...named, ...frames] } });
  // One-click trading on: the chart's Submit chip places at its press, no confirm between; the pills at the plot's left, clear of the levels' labels pinned at its right.
  const settings = { ...kit.desk.settings, "taji.trading": { one_click: true, alignment: "left" } };
  const scene = (id: string, title: string, tree: Tree, film: FilmState, more: Pick<Scene, "frames" | "chats" | "hands" | "click">): Scene => ({
    ...kit.desk,
    id,
    title,
    now: AT,
    tree: { ...desk, [ALERTS]: [alert], ...tree },
    seat: true,
    // The window's orders go to TradeStation's account.
    book: account,
    settings,
    ...more,
    film,
  });
  const draft = staged(desk, account, chat.session, made);
  return {
    scenes: [
      scene(
        "site-trade-kept",
        "The landing film's trade, before it: 13:58, NQ climbed to 21,472 under the call wall, the call-wall study kept on its card with its alert set",
        {},
        {},
        { chats: chats(s.plan(PLAN.slice(0, 1), true)), hands: [busyHand(chat.session)] },
      ),
      scene(
        "site-trade-choice",
        "The landing film's trade, compared: the agent's short proposed on its card, the instruments table open under the Instrument row",
        { ...draft, ...keeps },
        {},
        { frames: [{ event: "changed", path: ALERTS, set: fired }], chats: chats(s.plan(PLAN), ...s.answered(), ...turned), click: { at: '[data-eid="agent.proposal.instrument"]' } },
      ),
      scene(
        "site-trade-alert",
        "The landing film's trade, proposed: 13:58, NQ at 21,472 under the call wall, the kept card's alert fired, the agent's short staged on the chart and proposed on its card",
        { ...draft, ...keeps },
        {},
        { frames: [{ event: "changed", path: ALERTS, set: fired }], chats: chats(s.plan(PLAN), ...s.answered(), ...turned) },
      ),
      scene(
        "site-trade-placed",
        "The landing film's trade, placed: its target dragged to 21,420, the chart's Submit chip pressed and the mock kernel's send working the short",
        { ...staged(desk, account, chat.session, made, DRAGGED), ...keeps },
        {},
        { chats: chats(s.plan(PLAN), ...s.answered(), ...turned), click: { at: '[data-eid="ch.side"]' } },
      ),
    ],
    account,
    fired,
    woke,
    ask: ASK,
    stage: STAGE,
    draft: { ...draft, ...keeps },
    plan: PLAN,
  };
}
