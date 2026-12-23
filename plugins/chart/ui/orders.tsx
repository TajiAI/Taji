// The order on the chart: the entry, each exit pair and the position as DOM
// lines over the pane's marks (`.ol`, `.pill`, `.tag`, `.rail`, `.ghost`). Every
// line is a node the kernel holds — the staged ticket, the working orders, the
// plan's legs — and every gesture is one post; the page derives no quantity
// and no kind. A drag paints its clamped preview locally, once a frame, and
// posts on release; a sent line dragged with One-click trading off, or on the phone whatever it says, holds its
// new price behind Discard | Confirm. The staged line's Buy or
// Sell chip (Submit on an agent's proposal, whose pill reads Proposed, then Working once sent) places the draft by the ticket's own path (`trade/send.ts`), at once
// with One-click trading on, else behind the confirm; a tap on its Market or
// Limit word flips the draft between the two. An order an approval holds (`trading/<acct>/awaiting`) draws faded with
// its exits, each pill Awaiting approval, and nothing to act on; holding the staged draft, the staged pill says so. A plain working order
// of ours (nothing filled, no exits held by the venue or by Taji) takes TP and SL chips
// and Modify order: each stages a draft that replaces it, which the ticket's
// Replace places. An order that seats a plan's pair is drawn as its legs. An open position's pill takes the chip its management
// lacks (`protect`). Pills, lines and alignment read the Trading settings. On the phone (`touch`) no pill draws its TP, SL, ⇅
// or ✕: a tap on a line shows a bar of its acts (Modify and Cancel, Reverse and Close) and the TP and SL chips its pill
// would draw, by the same handlers, its Cancel behind Positions' confirm. While the link refuses orders
// (`useRefused`), no act posts: the line it acts on says why.
//
// The chart shows every account of the stage: each one's working orders, and the charted symbol's position wherever it
// is held. Held in one account, the position is that account's own pill, managed there whichever account the ticket
// sends to; held in several, one pill of the kernel's merged figures (`trading/book`) opens into its legs, each closed
// at its own account. A line whose account is not plain (the chart spans two, or it is not where the ticket sends) wears
// its account's tag.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { X } from "lucide-react";
import { AnimatePresence, motion, useIsPresent, type HTMLMotionProps } from "motion/react";
import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { cancelConfirm, cents, hue, orderRow, positionName, qty, signedMoney, withdrawnLines, type Asking } from "@taji/kit/book/rows";
import { order as orderOf } from "@taji/kit/book/trades";
import { textOf } from "@taji/kit/state/item";
import { useRefused } from "@taji/kit/state/link";
import { MarkChip } from "@taji/kit/book/mark";
import { AccountAt, AccountFace, fullName, OrderTo, type Named } from "@taji/kit/book/AccountFace";
import { type AccountRow, type AwaitingOrder, type AwaitingOrders, type LinkNode, invalidate, markNote, positionOf, useBook, useNode, useNodes, usePositions, useStage, verb, type PositionRow, type Stage, useTradingSettings, type PnlUnit, read, Refused } from "@taji/plugin";
import { chooseBook, stopSending, useSending, cancelOrder, closePosition, reversePosition, draftPost, flipped, heldAsk as heldOf, heldWhy, inflight, linePost, pressSend, sendDraft, sideHeld, UNPOSTED, type Answer, type HeldAsk, type Post, asOneClick, bookRows, oneClickOff, send as sendPost, stageOrder } from "@taji/plugin/window";
import { Updown } from "@taji/kit/ui/Select";
import OrderConfirm, { HeldConfirm } from "@taji/kit/trade/Confirm";
import { refusalLine, said as sentenceOf } from "@taji/kit/trade/refusal";
import { editAfter } from "@taji/kit/trade/rules";
import { faced, type DraftNode, type TicketRead } from "@taji/kit/trade/ticket";
import { fmtPrice, orderTick, orderedItem, units, type Spec } from "@taji/kit/chart/instrument";
import { useCamera, type Signal } from "./frames";
import type { Box } from "./layers";
import { longPress } from "./press";
import { flag } from "./flag";
import Float from "@taji/kit/ui/Float";
import { PopoverPop } from "@taji/kit/ui/Pop";
import { durOf } from "@taji/kit/shell/motion";
import Act from "@taji/kit/ui/Act";

/** `held`: a leg Taji works itself off the live feed, at no venue. */
type State = "staged" | "sending" | "working" | "partial" | "filled" | "held";
type Cls = "entry" | "tp" | "sl";
export type Line = {
  id: string;
  cls: Cls;
  px: number;
  qty: string;
  state: State;
  word: string;
  /** An entry at no price of its own, a market's: its pill sits at the spot with no line to drag. */
  fixed: boolean;
  /** Why a held leg is suspended, shown on hover; the line and its tag dim. */
  suspended?: string;
};
export type OrderWire = Record<string, unknown> & {
  intent_id: string;
  line_state: string;
  filled_qty: string;
  resting_qty: string;
  price_now: string | null;
  intent?: { kind?: Record<string, { entry?: unknown }> };
  /** The exits the venue holds for the intent, a multibracket's each with its `tranche`. */
  held?: { tranche?: number }[] | null;
};
type Leg = { id: string; label: string; leg: string; price: string; qty: string; state: string; symbol: string; seat: string | null; suspended?: string | null; on?: { symbol: string } | null };
type Plan = { symbol: string; side: string; basis: string; held: boolean; legs: Leg[] };

const LABEL: Record<Cls, string> = { entry: "order", tp: "take", sl: "stop" };
const PILL: Record<string, string> = {
  limit: "limit",
  stop_limit: "stop limit",
  market: "market",
  trailing_stop: "trailing stop",
  moc: "market on close",
  moo: "market on open",
  loc: "limit on close",
  loo: "limit on open",
};
/** The substrate's exec variant, as the pill says it. */
const EXEC: Record<string, string> = {
  LIMIT: "limit",
  LMT: "limit",
  STP: "stop",
  "STOP LIMIT": "stop limit",
  MARKET: "market",
  STOP: "stop",
  "TRAILING STOP": "trailing stop",
  MOC: "market on close",
  MOO: "market on open",
  LOC: "limit on close",
  LOO: "limit on open",
};
const UNPRICED = new Set(["market", "moo", "moc", "trailing_stop"]);
/** A stop, standalone or a bracket's, is drawn as a stop loss; any other entry as an order. */
const STOPS = new Set(["stop", "stop_limit", "trailing_stop", "STOP", "STP", "STOP LIMIT", "TRAILING STOP"]);
/** `px` on the instrument's grid at `px`, `tickAt`'s step there. */
const snap = (px: number, tickAt: (px: number) => number) => {
  const step = tickAt(px);
  return Number((Math.round(px / step) * step).toFixed(10));
};
/** A pill group's touch height (its ✕ and chips are 24px, WCAG 2.5.8): two lines nearer than this stack their pills rather than overlap. */
const PILL_H = 24;
/** `--sp-8` and `--sp-12` (tokens.css): a pill group's gap past the legend, and its inset from the plot's right edge. */
const SP_8 = 8;
const SP_12 = 12;
/** The narrow pill: "1 | Buy LMT | ✕". */
const narrow = (word: string) => word.replace(/stop limit$/, "STP LMT").replace(/limit$/, "LMT").replace(/stop$/, "STP").replace(/market$/, "MKT");
const capital = (word: string) => word[0]!.toUpperCase() + word.slice(1);

/** A position's P&L in the Trading settings' unit, the kernel's own figure, "—" where it states none; its sign the shown text's. */
export function pnl(unit: PnlUnit, p: Pick<PositionRow, "unrealized" | "pct" | "ticks">): { text: string; sign: number } {
  const figure = unit === "money" ? p.unrealized : unit === "percent" ? p.pct : p.ticks;
  if (figure === null) return { text: "\u2014", sign: 0 };
  if (unit === "ticks") {
    const sign = Math.sign(Number(figure));
    return { text: `${sign > 0 ? "+" : ""}${qty(figure)} ticks`, sign };
  }
  const shown = hue(figure);
  return { text: `${cents(figure, true)}${unit === "percent" ? "%" : ""}`, sign: shown === "up" ? 1 : shown === "down" ? -1 : 0 };
}
/** An axis tag's place: its price's row, `lift` px lower where the stack moved it. */
export type TagMark = { price: number; lift: number };
/** An axis tag's height, its border in: near-equal prices stack their tags the same way. */
const TAG_H = 18;
/** A tapped line's bar, its 14px offset and 44px acts (chart.css `.ol-acts`): one nearer the plot's foot opens above its line. */
const ACTS_H = 14 + 44;

/** A Buy's take stays above the anchor and its stop below; a Sell the reverse. */
function clampLeg(cls: "tp" | "sl", long: boolean, anchor: number, px: number, tickAt: (px: number) => number): number {
  return (cls === "tp") === long ? Math.max(px, snap(anchor + tickAt(anchor), tickAt)) : Math.min(px, snap(anchor - tickAt(anchor), tickAt));
}

/** The pair a working line's or the draft's create drag posts: the dragged leg and its mirror across the anchor. */
function mirror(long: boolean, anchor: number, px: number, tickAt: (px: number) => number): { take: number; stop: number } {
  const d = Math.abs(px - anchor);
  const up = long ? 1 : -1;
  return { take: snap(anchor + up * d, tickAt), stop: snap(anchor - up * d, tickAt) };
}

/** The rows whose working orders and positions the chart draws: the stage's every bound row. */
export function chartAccounts(rows: AccountRow[], stage: Stage | null): string[] {
  return bookRows(rows, stage).map((row) => row.id);
}

/** The charted symbol's position in each account that holds it, in the stage's order. */
export function heldLegs(accounts: string[], held: ({ rows: PositionRow[] } | undefined)[], symbol: string | null): (PositionRow & { account: string })[] {
  return accounts.flatMap((account, n) => (held[n]?.rows ?? []).filter((row) => row.symbol === symbol && Number(row.net) !== 0).map((row) => ({ ...row, account })));
}

/**
 * One line per order, `id` `entry:` and its key, `node` its order node on its own row: an intent of
 * ours, or a venue-held order by the venue's id, which its first reprice or cancel adopts. One with no
 * price of its own (a market order, a trailing stop) sits at `spot`.
 */
export function workingLines(mine: (OrderWire & { acct: string })[], spot = 0): (Line & { node: string })[] {
  return mine.map((one) => {
    const row = orderRow(one);
    const own = one.price_now ?? one.price ?? null;
    const filled = Number(one.filled_qty ?? 0);
    const tranches = new Set((one.held ?? []).map((leg) => leg.tranche)).size;
    return {
      id: `entry:${row.key}`,
      node: `trading/${one.acct}/orders/${row.key}`,
      cls: STOPS.has(row.type) ? "sl" : "entry",
      px: Number(own ?? spot),
      qty: String(Number(one.resting_qty ?? one.qty)),
      state: one.line_state === "PENDING" ? "sending" : filled > 0 ? "partial" : "working",
      word: `${row.side === "BUY" ? "Buy" : "Sell"} ${EXEC[row.type] ?? row.type.toLowerCase()}${row.trail ? ` (${row.trail})` : ""}${tranches > 1 ? ` · ${tranches} tranches` : ""}${filled > 0 ? ` · ${filled} filled` : ""}`,
      fixed: own === null,
    };
  });
}

/** The working orders less those that seat a plan's pair (a leg's `seat`): the legs draw them. */
export const unseated = <T extends { intent_id: string }>(mine: T[], legs: Leg[]): T[] => mine.filter((one) => !legs.some((leg) => leg.seat === one.intent_id));

/**
 * The working lines a replacing draft can be staged over, by line id: a plain limit or stop of ours, nothing
 * filled, no exits the venue holds, not adopted, no plan leg, and no leg Taji holds under it (`plan` is `planAcct`'s).
 */
export function seedLines(
  mine: (OrderWire & { acct: string })[],
  crypto: boolean,
  plan: Plan | null,
  planAcct: string,
  replacing: string | null,
): Map<string, { one: OrderWire & { acct: string }; long: boolean; type: "limit" | "stop" }> {
  const seeds = new Map<string, { one: OrderWire & { acct: string }; long: boolean; type: "limit" | "stop" }>();
  for (const one of crypto ? [] : mine) {
    const row = orderRow(one);
    const plain = Object.keys(one.intent?.kind ?? {})[0] === "Order" && (row.type === "LIMIT" || row.type === "STOP");
    const taji = one.acct === planAcct && (plan?.legs.some((l) => l.state === "SUPERVISED") ?? false);
    const id = `entry:${one.intent_id}`;
    if (one.line_state === "WORKING" && Number(one.filled_qty) === 0 && !one.held?.length && plain && !row.adopted && !taji && one.price_now !== null && id !== replacing)
      seeds.set(id, { one, long: row.side === "BUY", type: row.type === "STOP" ? "stop" : "limit" });
  }
  return seeds;
}

/** The plan's legs drawn on its own chart: a stop on another symbol is not in this chart's price. */
export const chartLegs = (legs: Leg[]): Leg[] => legs.filter((leg) => !leg.on);

/** A plan leg's line: one Taji holds reads so, and one it suspended reads `suspended` with the kernel's reason. */
export function planLine(leg: Leg): Line {
  const cls = leg.leg === "Take" ? "tp" : "sl";
  const held = leg.state === "SUPERVISED";
  const suspended = held && leg.suspended ? leg.suspended : null;
  const line: Line = {
    id: `${cls}${leg.label.slice(2)}`,
    cls,
    px: Number(leg.price),
    qty: leg.qty,
    state: held ? "held" : leg.state === "PENDING" ? "sending" : "working",
    word: `${cls === "tp" ? "Take" : "Stop"}${suspended ? " · suspended" : held ? " · Taji holds" : ""}`,
    fixed: false,
  };
  if (suspended) line.suspended = `Suspended: ${suspended}. Move it to watch it again; still past the market, it sends at market on the next trade or quote.`;
  return line;
}

/** An order an approval holds: drawn where it would rest, for show alone. */
export type AwaitingLine = { id: string; cls: Cls; px: number; qty: string; mkt: boolean };
/**
 * The lines of the orders approvals hold on `item`: each entry at its price (unpriced, at `spot`), then its stops and
 * takes. One that places the staged draft (`rev`) draws none: the staged line is it.
 */
export function awaitingLines(rows: AwaitingOrder[], item: string | null, rev: string | null, spot: number): AwaitingLine[] {
  return rows
    .filter((row) => row.symbol === item && (rev === null || row.draft_rev !== rev))
    .flatMap((row) => [
      { id: `${row.approval}:entry`, cls: STOPS.has(row.order_type) ? "sl" : "entry", px: row.price === null ? spot : Number(row.price), qty: row.qty, mkt: row.order_type === "market" || row.order_type === "moo" || row.order_type === "moc" } as AwaitingLine,
      ...row.stops.map((px, n): AwaitingLine => ({ id: `${row.approval}:sl${n + 1}`, cls: "sl", px: Number(px), qty: row.qty, mkt: false })),
      ...row.takes.map((px, n): AwaitingLine => ({ id: `${row.approval}:tp${n + 1}`, cls: "tp", px: Number(px), qty: row.qty, mkt: false })),
    ]);
}

/** Each pill's offset from its line, so pills within a pill's height of each other stack downward. */
export function stack(ys: number[], h = PILL_H): number[] {
  const order = ys.map((y, n) => ({ y, n })).sort((a, b) => a.y - b.y);
  const offsets = ys.map(() => 0);
  let floor = -Infinity;
  for (const { y, n } of order) {
    const at = Math.max(y, floor + h);
    offsets[n] = at - y;
    floor = at;
  }
  return offsets;
}

/** `stack` over the position's group (at `pos`, null with none) first, then the lines': its lift and theirs, in order. */
export function stackOn(pos: number | null, ys: number[], h = PILL_H): { pos: number; lifts: number[] } {
  const lifts = stack(pos === null ? ys : [pos, ...ys], h);
  return { pos: pos === null ? 0 : lifts.shift()!, lifts };
}

/** The pane buttons' 24px row (its top at `top`) meets a pill group centred on one of `centers`: the buttons give way. */
export const meetsButtons = (top: number | null, centers: number[]): boolean =>
  top !== null && centers.some((at) => at + PILL_H / 2 > top && at - PILL_H / 2 < top + PILL_H);

/**
 * How far right an order's pill group at `at` moves to clear the legend's controls (`legend`: its title, status, Sell
 * and Buy, indicator rows, each a box that takes the pointer): past every one its band crosses, `gap` beyond it, but
 * never past `room`, the right edge the orders draw to, past the plot over its price gutter. 0 when it crosses none. The
 * legend stacks over the orders, so a chip under it could not be grabbed and a press on its Buy could land on a chip.
 */
export function clearOf(at: Box, legend: Box[], gap: number, room: number): number {
  let shift = 0;
  for (let moved = true; moved; ) {
    moved = false;
    for (const one of legend) {
      const crosses = one.top < at.bottom && one.bottom > at.top && one.left < at.right + shift && one.right + gap > at.left + shift;
      if (crosses) {
        shift = one.right + gap - at.left;
        moved = true;
      }
    }
    if (at.right + shift >= room) return Math.max(0, Math.min(shift, room - at.right));
  }
  return shift;
}

/** The legend's parts that take the pointer (chart.css: `.lg-status`, `.lg-id`, Buy and Sell, an indicator's row) and the
 *  drawing strip under them; not the trade row's `.problem` note, a full-width line under 520px that would push every
 *  group past the plot. */
const LEGEND_CONTROLS = ".pane-hud :is(.lg-status, .lg-id, .lg-ind .r, .tl-dock)";

/** Each legend control's box; one drawn as `display: contents` (`.lg-id` under 520px) is its children's. */
function legendBoxes(pane: Element): DOMRect[] {
  return [...pane.querySelectorAll(LEGEND_CONTROLS)]
    .flatMap((one) => (getComputedStyle(one).display === "contents" ? [...one.children] : [one]))
    .map((one) => one.getBoundingClientRect())
    .filter((one) => one.width > 0 && one.height > 0);
}

type Scale = ((price: number) => number) & { invert(y: number): number };

/** The live-intent rule on a verb that sends a new order: the stage's rows are the stage's `live`, as the ticket's place states it. */
export const withLive = <T extends object>(body: T, stage: Stage) => ({ ...body, live: stage === "live" });

/** The chips an open position's pill offers: TP while its management holds no take, SL while it holds no stop. */
export const positionChips = (legs: Pick<Leg, "leg">[]): ("tp" | "sl")[] =>
  (["tp", "sl"] as const).filter((cls) => !legs.some((one) => one.leg === (cls === "tp" ? "Take" : "Stop")));

/** The steps of a chip's drop off a position, in order: `hold` is the arm again, accepting the legs Taji would hold. */
export type ProtectStep = "create" | "arm" | "hold";

/** A position's leg asked for at `from`, in the confirm's `words`; `why`, the kernel's reason its legs would be Taji's. */
type LegAsk = { account: string; stage: Stage; item: string; leg: { take: string } | { stop: string }; from: ProtectStep; words: string; why?: string };

/** A chip drop's post at `step`, under the account's node: the leg written over the shares, or the plan at `planRev` armed,
 *  live as the stage states, with `held: true` from `hold`; a one-click act's where `oneClick`. */
export function protectPost(item: string, leg: { take: string } | { stop: string }, stage: Stage, step: ProtectStep, oneClick: boolean, planRev?: number): { path: string; body: object } {
  const body = step === "create" ? { symbol: item, ...leg } : withLive({ symbol: item, plan_rev: planRev, ...(step === "hold" ? { held: true } : {}) }, stage);
  return { path: step === "create" ? "plans/legs/create" : "plans/arm", body: oneClick ? { ...body, one_click: true } : body };
}

/**
 * A chip dropped off `item`'s position: the one leg written over the shares (`plans/legs/create`), then `plans/arm`
 * naming the plan's `rev` as read then, when that left the plan unarmed (200; an armed plan's 202 re-seats at the venue
 * itself), from `from` on; from `hold`, the arm accepts the legs Taji would hold (`heldWhy`). A refused read is the drop's
 * refusal.
 * Given an `ask`, each post is a one-click act: the kernel refusing one as such posts nothing more and asks from that
 * step, so a confirm after a refused arm arms the leg already written. The first refusal, else null.
 */
export async function protect(account: string, item: string, leg: { take: string } | { stop: string }, stage: Stage, ask?: (from: ProtectStep) => void, from: ProtectStep = "create"): Promise<Answer | null> {
  const post = (step: ProtectStep, planRev?: number) => {
    const one = protectPost(item, leg, stage, step, ask !== undefined, planRev);
    const reread = step === "create" ? ["plans"] : ["plans", "orders"];
    return posted({ path: `trading/${account}/${one.path}`, body: one.body, account }, () => Promise.all(reread.map((node) => invalidate(`trading/${account}/${node}`))));
  };
  if (from === "create") {
    const made = await post("create");
    if (ask && oneClickOff(made)) {
      ask("create");
      return null;
    }
    if (made.status !== 200) return failed(made) ? made : null;
  }
  const rev = await read(`trading/${account}/plans`).then(
    (plans) => (plans as { symbol: string; rev: number }[]).find((one) => one.symbol === item)?.rev,
    (error: unknown) => (error instanceof Refused ? { status: error.status, body: error.body } : Promise.reject(error)),
  );
  if (typeof rev === "object") return rev;
  const arm = from === "hold" ? "hold" : "arm";
  const armed = await post(arm, rev);
  if (ask && oneClickOff(armed)) {
    ask(arm);
    return null;
  }
  return failed(armed) ? armed : null;
}

/** Each sent line `[id, its order node, its new price]` repriced, live as the stage states, a one-click act's where
 *  `oneClick`, `reread` started as each answers: each line's answer. */
export const reprice = (to: [string, string, string][], stage: Stage, oneClick: boolean, reread: (id: string, node: string) => Promise<unknown>, answerMs?: number) =>
  Promise.all(
    to.map(async ([id, node, price]) => {
      const post = { path: `${node}/reprice`, body: { ...withLive({ price }, stage), ...(oneClick ? { one_click: true } : {}) }, account: node.split("/")[1]! };
      return [id, await posted(post, () => reread(id, node), answerMs)] as const;
    }),
  );

/** An order act's post by its budget (`send`), `reread` started once it answers and never awaited: a read that never
 *  lands holds no press or confirm. */
function posted(post: Post, reread: () => Promise<unknown>, answerMs?: number): Promise<Answer> {
  const got = sendPost(post, { answerMs, worded: true });
  void got.then(reread);
  return got;
}

/** A refusal, or an answer lost (status 0). */
const failed = (got: Answer) => got.status === 0 || got.status >= 400;
const WAITING = "Waiting on your last order.";
const ANSWERED: Answer = { status: 200, body: null };

/** An order line: a leaving one fades over `--dur-2` inert, so a click on its pill, chips or ✕ in that time acts on nothing
 *  (the other pills' lifts held meanwhile: `drawnLifts`). */
function Fading(props: HTMLMotionProps<"div">) {
  return <motion.div {...props} inert={!useIsPresent()} exit={{ opacity: 0, scale: 0.96 }} transition={{ duration: durOf("--dur-2") }} />;
}

export default function Orders({
  account,
  item: charted,
  y,
  below,
  digits,
  spec,
  last,
  kept = false,
  camera,
  onGesture,
  buttonsTop,
  onButtons,
  onTags,
  onPills,
  touch = false,
}: {
  account: string;
  /** The chart's item. A continuous future trades as its dated contract: that item, which the draft and the plan name,
   *  and its text, the symbol the venue's rows carry, are what this draws. */
  item: string | null;
  /** The last price now, the spot a working order's replacing draft is staged at. */
  last: () => number;
  /** The bars drawn are a left series' (`BarsNode.kept`), so `last` is no price of now. */
  kept?: boolean;
  y: Scale;
  /** How much of the plot's foot is subplot strips, where no order line is drawn. */
  below: number;
  /** The decimals an order price prints at. */
  digits: number;
  spec: Spec;
  /** The pane's camera frames: the lines re-place on each while there are any. */
  camera: Signal;
  /** A drag began or ended: the pane holds its crosshair and legend still meanwhile. */
  onGesture(active: boolean): void;
  /** Where the shown pane buttons' row starts, else null; `onButtons` hears whether a pill group lies under it. */
  buttonsTop: number | null;
  onButtons(covered: boolean): void;
  /** Where its axis tags draw, told when they change: each at the row of its price, lifted `lift` px by the stack. The pane draws no tick label under one. */
  onTags?(tags: TagMark[]): void;
  /** The plot-px boxes of its pill groups as drawn, after each render: a level's label there ends left of them. */
  onPills?(boxes: Box[]): void;
  /** The phone's: a tap on a line shows its acts, which its pill does not draw. */
  touch?: boolean;
}) {
  const item = charted === null ? null : orderedItem(charted, spec);
  const symbol = item === null ? null : textOf(item);
  const base = `trading/${account}`;
  const ticket = faced(useNode<TicketRead>(`${base}/ticket`).data);
  const draft = useNode<DraftNode | null>(`${base}/draft`).data ?? null;
  const stage = useStage();
  const settings = useTradingSettings();
  const linkRows = useNode<LinkNode>("link").data?.accounts ?? [];
  const shownRows = chartAccounts(linkRows, stage);
  const reads = useNodes<{ rows: OrderWire[] }>(shownRows.map((acct) => `trading/${acct}/orders?working=1`));
  const orders = shownRows.flatMap((acct, n) => (reads[n]?.data?.rows ?? []).map((row): OrderWire & { acct: string } => ({ ...row, acct })));
  const parked = useNodes<AwaitingOrders>(shownRows.map((acct) => `trading/${acct}/awaiting`)).flatMap((one) => one.data?.rows ?? []);
  // The symbol held in each account, off each account's own stream; held in two or more, the kernel's merged row.
  const legs = heldLegs(shownRows, usePositions(shownRows), symbol);
  const merged = positionOf(useBook(legs.length > 1 ? stage : null).data, symbol);
  /** The account the position is managed at: the one holding it, else the ticket's. */
  const posAccount = legs.length === 1 ? legs[0]!.account : account;
  const posBase = `trading/${posAccount}`;
  // The position's account's managements, one per item: this chart draws its own item's. Held in two accounts or more,
  // none: a plan is one account's, and each leg is managed at its own (the legs' popover, the book panel).
  const plan = useNode<Plan[]>(legs.length > 1 ? null : `${posBase}/plans`).data?.find((one) => one.symbol === item) ?? null;
  const marker = useSending();
  /** A price as the kernel takes it; `shown` is how the chart prints it. */
  const AT = (px: number) => px.toFixed(digits);
  const shown = (px: number) => fmtPrice(px, spec, digits);
  // A pair's units print readable; `data-qty` keeps the draft's every digit.
  const count = (qty: string) => (spec.class === "crypto" ? units(qty) : qty);
  /** The tick an order price at `px` snaps to. */
  const tickAt = (px: number) => orderTick(spec, digits, px);
  const round = (px: number) => snap(px, tickAt);

  const box = useRef<HTMLDivElement>(null);
  /** `group`: ⇧ held at the press, the line's whole trading group moves with it. */
  const [drag, setDrag] = useState<{ id: string; px: number; group: boolean } | null>(null);
  /** `line` is the working line whose chip is dragged, null the draft's. */
  const [ghost, setGhost] = useState<{ cls: "tp" | "sl"; px: number; line: string | null } | null>(null);
  /** A sent line's drop waiting on Discard | Confirm (One-click trading off): each moved line's new price and the order
   *  node it was resolved to at the drop, `on` the dragged one. */
  const [held, setHeld] = useState<{ on: string; px: Record<string, number>; at: Record<string, string> } | null>(null);
  const [menuAt, setMenuAt] = useState<{ x: number; y: number; id: string } | null>(null);
  /** The line whose acts' bar a tap showed on the phone: a line's id, `pos`, or `pos:<account>` a loose leg's. */
  const [bar, setBar] = useState<string | null>(null);
  const tapBar = (id: string) => setBar((was) => (was === id ? null : id));
  /** The confirm open: what it acts on, frozen when it opened, so a stage or row moved under it never re-routes it. */
  const [asked, setAsked] = useState<{ how: "close" | "reverse"; account: string; stage: Stage; symbol: string; net: string; words: string } | null>(null);
  /** The staged draft's send confirm (One-click trading off): the row and stage it was opened on. */
  const [sendAsk, setSendAsk] = useState<{ account: string; stage: Stage; item: string | null } | null>(null);
  /** A send refused for legs only Taji would hold, until its confirm is answered: the account and stage it sent at. */
  const [heldSend, setHeldSend] = useState<(HeldAsk & { account: string; live: boolean }) | null>(null);
  /** A position chip's drop waiting on its confirm (One-click trading off, or legs Taji would hold): the leg, and the step it resumes from. */
  const [legAsk, setLegAsk] = useState<LegAsk | null>(null);
  const [sendBusy, setSendBusy] = useState(false);
  const [said, setSaid] = useState<{ id: string; line: ReactNode } | null>(null);
  /** The phone's bar's Cancel waiting on its confirm: the line, and the confirm's words. */
  const [cancelAsk, setCancelAsk] = useState<{ id: string; asking: Asking } | null>(null);
  const down = useRefused("Orders");
  /** The link refuses orders: line `id` says so, and the act posts nothing. */
  const refuse = (id: string) => {
    if (down.refused) setSaid({ id, line: down.line });
    return down.refused;
  };
  const pending = useRef<{ id: string; px: number | null; group: boolean; tap: boolean } | null>(null);
  const frame = useRef(0);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);
  /** Each drawn pill's lift off its line, held while a line drawn last is missing (fading out, `Fading`): no pill
   *  restacks into the leaving one's place under a click aimed at it until the fade ends. */
  const drawnLifts = useRef(new Map<string, number>());
  const [, faded] = useState(0);

  // ── what is on the chart, in the kernel's own numbers ───────────────────
  const stagedHere = ticket !== null && draft !== null && draft.symbol === item;
  const awaiting = awaitingLines(parked, item, stagedHere ? ticket.rev : null, last());
  /** The staged draft is what an approval holds. */
  const stagedAwaits = stagedHere && parked.some((row) => row.draft_rev === ticket.rev);
  const long = stagedHere ? draft.side.toLowerCase() === "buy" : (plan?.side ?? "Buy").toLowerCase() === "buy";
  const mine = orders.filter((row) => orderRow(row).symbol === symbol);
  const drawn = unseated(mine, plan?.legs ?? []);
  const working = workingLines(drawn, last());
  const replacing = draft?.replaces ? `entry:${draft.replaces}` : null;
  const seeds = seedLines(drawn, spec.class === "crypto", plan, posAccount, replacing);
  const lines: Line[] = [];
  let anchor = 0;
  let pairs: { take: number | null; stop: number }[] = [];

  if (stagedHere) {
    const type = ticket.order_type;
    const spot = Number(draft.spot);
    anchor = UNPRICED.has(type) ? spot : Number(ticket.prices.entry);
    const px = type === "trailing_stop" ? Number(ticket.trail?.line ?? spot) : UNPRICED.has(type) ? spot : Number(ticket.prices.entry);
    lines.push({
      id: "entry",
      cls: STOPS.has(type) ? "sl" : "entry",
      px,
      qty: draft.qty,
      state: "staged",
      word: `${long ? "Buy" : "Sell"} ${PILL[type] ?? type}`,
      fixed: type === "market" || type === "moo" || type === "moc",
    });
    // A pair this row cannot send is dropped at Submit, so it is not drawn.
    pairs = ticket.drops === null ? ticket.prices.pairs.map((p) => ({ take: p.take === null ? null : Number(p.take), stop: Number(p.stop) })) : [];
    if (ticket.drops === null)
      ticket.prices.pairs.forEach((p, i) => {
        if (p.take !== null)
          lines.push({ id: `tp${i + 1}`, cls: "tp", px: Number(p.take), qty: p.qty, state: "staged", word: "Take", fixed: false });
        lines.push({ id: `sl${i + 1}`, cls: "sl", px: Number(p.stop), qty: p.qty, state: "staged", word: "Stop", fixed: false });
      });
  } else {
    lines.push(...working);
    if (plan) {
      anchor = Number(plan.basis);
      const tranche = new Map<string, { take: number | null; stop: number }>();
      for (const leg of chartLegs(plan.legs)) {
        const cls = leg.leg === "Take" ? "tp" : "sl";
        const n = leg.label.slice(2);
        const pair = tranche.get(n) ?? { take: null, stop: 0 };
        if (cls === "tp") pair.take = Number(leg.price);
        else pair.stop = Number(leg.price);
        tranche.set(n, pair);
        lines.push(planLine(leg));
      }
      pairs = [...tranche.entries()].sort(([a], [b]) => Number(a) - Number(b)).map(([, pair]) => pair);
    }
  }

  // Between a 202 and the orders frame, the lines the ticket sent read `sending`.
  const drawnStaged = useRef<{ lines: Line[]; pairs: typeof pairs; ids: Set<string> }>({ lines: [], pairs: [], ids: new Set() });
  if (stagedHere) drawnStaged.current = { lines: [...lines], pairs, ids: new Set(mine.map((row) => orderRow(row).key)) };
  // The orders already working draw beside the draft.
  if (stagedHere) lines.push(...working);
  const placed = mine.some((row) => !drawnStaged.current.ids.has(orderRow(row).key));
  useEffect(() => {
    if (marker?.account === account && placed) stopSending();
  }, [marker, account, placed]);
  if (!stagedHere && lines.length === 0 && marker?.account === account && !placed) {
    for (const line of drawnStaged.current.lines) lines.push({ ...line, state: "sending" });
    pairs = drawnStaged.current.pairs;
  }

  const sent = !stagedHere;
  /** The one account's position; held in several, `merged` is drawn instead, where the kernel states its blended basis. */
  const position = legs.length === 1 && legs[0]!.basis !== null ? legs[0] : undefined;
  const many = legs.length > 1 && merged?.basis != null ? merged : undefined;
  /** Held in several with no blended basis (legs on opposite sides, a leg with none, the book not read yet): each leg
   *  is drawn at its own basis under its account's tag, so a held quantity never leaves the chart. */
  const loose = legs.length > 1 && !many ? legs.filter((leg) => leg.basis !== null) : [];
  const faceOf = (id: string) => linkRows.find((row) => row.id === id) ?? { brokerage: "", alias: id, tail: "" };
  /** The chart spans two accounts or more: every line names its own. */
  const spans = new Set([...mine.map((one) => one.acct), ...legs.map((leg) => leg.account)]).size > 1;
  const tagFor = (acct: string) => (spans || acct !== account ? acct : null);
  /** A held row in the confirm's words: the symbol, the side and size at its basis; its account, where it is tagged, is
   *  the confirm's face beneath. */
  const heldWords = (row: { symbol: string; net: string; basis: string | null }) =>
    `${positionName(row.symbol)} · ${Number(row.net) > 0 ? "Long" : "Short"} ${count(row.net.replace(/^-/, ""))} @ ${row.basis === null ? "—" : shown(Number(row.basis))}`;
  /** A quantity with its side's sign, where a pill stands beside another account's or for several (`+600`, `−200`). */
  const signed = (net: string) => `${Number(net) > 0 ? "+" : Number(net) < 0 ? "\u2212" : ""}${count(net.replace(/^-/, ""))}`;
  const posWords = position ? heldWords(position) : "";

  /**
   * The lines a drag of `id` moves: the staged entry carries its pairs (not a trailing stop's); with ⇧ the line's
   * whole trading group, the draft's every line or the plan's every leg, as the ⇧+drag.
   */
  const crew = (id: string, group: boolean): string[] => {
    const staged = lines.filter((line) => line.state === "staged");
    if (staged.some((line) => line.id === id)) {
      if (group) return staged.filter((line) => !line.fixed).map((line) => line.id);
      return id === "entry" && ticket?.order_type !== "trailing_stop" ? staged.map((line) => line.id) : [id];
    }
    return group && !id.startsWith("entry") ? lines.filter((line) => !line.id.startsWith("entry") && line.state !== "sending").map((line) => line.id) : [id];
  };

  // ── the preview a drag paints, or the drop held for Confirm ─────────────
  const at = (line: Line): number => {
    const kept = held?.px[line.id];
    if (kept !== undefined) return kept;
    if (!drag) return line.px;
    if (drag.id === line.id) return drag.px;
    const lead = lines.find((one) => one.id === drag.id);
    if (lead && crew(drag.id, drag.group).includes(line.id)) return round(line.px + drag.px - lead.px);
    return line.px;
  };
  const dragAnchor = drag?.id === "entry" && !sent && !UNPRICED.has(ticket?.order_type ?? "") ? drag.px : anchor;

  // ── posts ───────────────────────────────────────────────────────────────
  // A post given an `ask` is a one-click act: the kernel refusing it as one (One-click trading off there) asks instead.
  const answer = (id: string, path: string, body: unknown, reread: string[], at = base, ask?: () => void) => settle(id, linePost(at, path, body, reread), ask);
  /** A staged line's draft edited under the rev the ticket drew, after the edit in flight. */
  const edit = (id: string, body: Record<string, unknown>) =>
    ticket && settle(id, editAfter(inflight, ticket.rev, (rev) => draftPost(account, "draft/edit", { ...body, rev })));
  const saidOf = (id: string, got: Answer) => (got.status === 0 ? { id, line: sentenceOf(got.body) } : got.status >= 400 ? { id, line: refusalLine(got.status, got.body) } : null);
  const settle = async (id: string, posting: Promise<Answer>, ask?: () => void) => {
    const got = await posting;
    if (ask && oneClickOff(got)) ask();
    else setSaid(saidOf(id, got));
    setDrag(null);
    setGhost(null);
  };
  const pairsBody = (next: { take: number | null; stop: number }[]) =>
    next.map((p) => (p.take === null ? { stop: AT(p.stop) } : { take: AT(p.take), stop: AT(p.stop) }));

  /** A sent line's order node: a working order's own, a plan leg's by its id; null where no id is known, and then
   *  nothing is posted. */
  const orderNode = (id: string): string | null => {
    if (id.startsWith("entry:")) return working.find((line) => line.id === id && !line.node.endsWith("/"))?.node ?? null;
    const legId = plan?.legs.find((one) => one.label === id.toUpperCase())?.id;
    return legId ? `${posBase}/orders/${legId}` : null;
  };
  const reread = (id: string, at: string) => invalidate(id.startsWith("entry:") ? at.replace(/\/[^/]+$/, "") : `${posBase}/plans`);
  /** Every order node a held drop may name now: one it named that is gone (cancelled, or a plan disarmed and armed
   *  again under new ids) drops the Discard | Confirm chip. */
  const nodesNow = [...working.map((line) => line.node), ...(plan?.legs ?? []).map((one) => `${posBase}/orders/${one.id}`)].join(" ");
  useEffect(() => {
    if (held && Object.values(held.at).some((at) => !nodesNow.split(" ").includes(at))) setHeld(null);
  }, [nodesNow]);
  // An order's menu goes with its line: its Cancel order would name an order no longer drawn.
  const menuGone = menuAt !== null && !lines.some((line) => line.id === menuAt.id);
  const menuOpen = menuAt !== null;
  useLayoutEffect(() => {
    const chart = box.current?.closest(".chart");
    if (!chart || !menuOpen) return;
    flag(chart, "data-line-menu", true);
    return () => flag(chart, "data-line-menu", false);
  }, [menuOpen]);
  useEffect(() => {
    if (menuGone) setMenuAt(null);
  }, [menuGone]);

  /** Each sent line repriced where `to` puts it, at the order node `at` resolved it to; nothing when any is unknown. */
  const send = async (to: Record<string, number>, at: Record<string, string | null>, ask?: () => void) => {
    setDrag(null);
    setHeld(null);
    if (stage === null || Object.keys(to).some((id) => !at[id])) return;
    await orderAct(Object.keys(to)[0]!, async () => {
      const got = await reprice(Object.entries(to).map(([id, px]) => [id, at[id]!, AT(px)]), stage, ask !== undefined, reread);
      if (ask && got.some(([, one]) => oneClickOff(one))) return ask();
      const refused = got.find(([, one]) => failed(one));
      setSaid(refused ? saidOf(...refused) : null);
    });
  };

  /** A drop: the draft edited at once; a sent line repriced at once with One-click trading on, else held for Confirm. */
  const release = (id: string, px: number, group: boolean) => {
    const lead = lines.find((line) => line.id === id);
    if (!lead) return setDrag(null);
    const moved = crew(id, group);
    const to = Object.fromEntries(moved.map((one) => [one, one === id ? px : round(lines.find((line) => line.id === one)!.px + px - lead.px)]));
    if (lead.state !== "staged") {
      // A line still sending has no order yet to reprice.
      if (lead.state === "sending" || refuse(id)) return setDrag(null);
      const at = Object.fromEntries(Object.keys(to).map((one) => [one, orderNode(one)]));
      const hold = () => setHeld({ on: id, px: to, at: at as Record<string, string> });
      // A finger pans across a line by accident: on the phone a drop always asks.
      if (settings.one_click && !touch) return void send(to, at, hold);
      if (Object.values(at).some((one) => one === null)) return setDrag(null);
      hold();
      return setDrag(null);
    }
    if (group && moved.length > 1) {
      const next = pairs.map((p, i) => ({ take: p.take === null ? null : (to[`tp${i + 1}`] ?? p.take), stop: to[`sl${i + 1}`] ?? p.stop }));
      const price = to.entry !== undefined && !UNPRICED.has(ticket?.order_type ?? "") && ticket?.order_type !== "trailing_stop" ? { price: AT(to.entry) } : {};
      return void edit(id, { ...price, pairs: pairsBody(next) });
    }
    if (id === "entry") {
      if (ticket?.order_type === "trailing_stop") {
        // A trail is a distance: it steps by the tick at the spot it trails.
        const tick = tickAt(Number(draft?.spot ?? px));
        const amount = Math.max(snap(Math.abs(px - Number(draft?.spot ?? px)), () => tick), tick);
        return void edit(id, { order_type: "trailing_stop", trail: { amount: AT(amount) } });
      }
      return void edit(id, { price: AT(px) });
    }
    const n = Number(id.slice(2)) - 1;
    const next = pairs.map((p, i) => (i !== n ? p : id.startsWith("tp") ? { ...p, take: px } : { ...p, stop: px }));
    void edit(id, { pairs: pairsBody(next) });
  };

  /** A draft replacing the working line `id`, seeded from its order; `pairs` is what a chip's drag adds. */
  const replace = async (id: string, patch: { pairs?: { take?: string; stop: string }[] }) => {
    const seed = seeds.get(id);
    if (!seed || item === null || stage === null) return;
    const { one } = seed;
    const post = stageOrder(one.acct, {
      symbol: item,
      price: one.price_now!,
      spot: kept ? one.price_now! : AT(last()),
      side: seed.long ? "buy" : "sell",
      order_type: seed.type,
      live: stage === "live",
      replaces: one.intent_id,
      qty: String(Number(one.resting_qty)),
      ...(patch.pairs ? { pairs: patch.pairs } : {}),
    });
    const got = await verb(post.path, post.body);
    setSaid(got.status >= 400 ? { id, line: refusalLine(got.status, got.body) } : null);
    setGhost(null);
    if (got.status < 400) chooseBook(one.acct, stage);
  };
  /** The anchor and side a chip's leg is clamped to: the position's plan's, else the position's own; the working line's own; else the draft's. */
  const basis = (line: string | null) => {
    if (line === "pos" && position)
      return plan ? { long: plan.side.toLowerCase() === "buy", anchor: Number(plan.basis) } : { long: Number(position.net) > 0, anchor: Number(position.basis) };
    const seed = line ? seeds.get(line) : undefined;
    return seed ? { long: seed.long, anchor: Number(seed.one.price_now) } : { long, anchor };
  };

  /** `on`'s leg posted from its `from`, a one-click act's given `ask`; an arm refused for legs only Taji would hold asks
   *  again with the kernel's reason, else a refusal reads on the position. */
  const protectAt = (on: LegAsk, ask?: (from: ProtectStep) => void) =>
    orderAct("pos", () =>
      settle(
        "pos",
        protect(on.account, on.item, on.leg, on.stage, ask, on.from).then((refused) => {
          const why = heldWhy(refused);
          if (why === null) return refused ?? ANSWERED;
          setLegAsk({ ...on, from: "hold", why });
          return ANSWERED;
        }),
      ),
    );

  /** A position's chip dropped: the leg written and armed at once with One-click trading on, else behind its confirm. */
  const guard = async (cls: "tp" | "sl", px: number) => {
    if (item !== null && stage !== null) {
      const on: LegAsk = { account: posAccount, stage, item, leg: cls === "tp" ? { take: AT(px) } : { stop: AT(px) }, from: "create", words: `${cls === "tp" ? "Take profit" : "Stop loss"} at ${AT(px)}` };
      const ask = (from: ProtectStep) => setLegAsk({ ...on, from });
      if (!settings.one_click) ask("create");
      else await protectAt(on, ask);
    }
    setGhost(null);
  };

  const create = (px: number, { cls, line }: { cls: "tp" | "sl"; line: string | null }) => {
    if (line === "pos") return void guard(cls, px);
    const b = basis(line);
    const pair = mirror(b.long, b.anchor, px, tickAt);
    if (line) return void replace(line, { pairs: pairsBody([pair]) });
    void edit("entry", { pairs: pairsBody([...pairs, pair]) });
  };

  /** The staged draft placed, by the ticket's own path, naming `shown`, the rev the pressed chip or confirm rendered,
   *  and `drawn`, the rev of the draft the line is drawn from; a refusal reads on the entry line, one for legs Taji
   *  would hold asks as the ticket does. Given an `ask`, a one-click place; `held`, that confirm's accept. */
  const place = async (on: string, shown: string, drawn: string, live: boolean, ask?: () => void, held = false) => {
    if (refuse("entry")) return;
    setSendBusy(true);
    try {
      const got = await sendDraft(on, shown, drawn, live, ask !== undefined, held);
      const asked = heldOf(got, shown, drawn);
      if (asked) setHeldSend({ ...asked, account: on, live });
      else if (got === "unposted") setSaid({ id: "entry", line: UNPOSTED });
      else if (got && ask && oneClickOff(got)) ask();
      else if (got) setSaid(got.status === 0 ? { id: "entry", line: sentenceOf(got.body) } : got.status >= 400 ? { id: "entry", line: refusalLine(got.status, got.body) } : null);
    } finally {
      setSendBusy(false);
    }
  };
  const sendStaged = () => {
    if (stage === null || !ticket || !draft) return;
    const ask = () => setSendAsk({ account, stage, item });
    pressSend(settings.one_click, () => void place(account, ticket.rev, draft.rev, stage === "live", ask), ask);
  };
  /** The entry's type word tapped: the draft edited between market and limit, the edit the ticket's Send waits on. */
  const flip = () => {
    const patch = draft && ticket ? flipped(ticket.order_type, draft.spot) : null;
    if (!patch || !ticket) return;
    setSaid(null);
    void editAfter(inflight, ticket.rev, (rev) => draftPost(account, "draft/edit", { ...patch, rev })).then((got) => {
      if (got.status >= 400) setSaid({ id: "entry", line: refusalLine(got.status, got.body) });
    });
  };

  /** A position closed or reversed at market at the account `at` holds it (the one pill's, or a leg's): at once with
   *  One-click trading on, else behind the confirm, which names the account where the chart spans several. */
  const flatten = (how: "close" | "reverse", at = posAccount, words = posWords) => {
    if (stage === null) return;
    const net = legs.find((leg) => leg.account === at)!.net;
    const ask = () => setAsked({ how, account: at, stage, symbol: symbol!, net, words });
    if (!settings.one_click) return ask();
    void exit(asOneClick((how === "close" ? closePosition : reversePosition)(at, symbol!, stage === "live", net)), at, ask);
  };
  /** One order act at a time: a press while one is out posts nothing, and line `id` says why. */
  const acting = useRef(false);
  const orderAct = async (id: string, act: () => Promise<void>) => {
    if (refuse(id)) return;
    if (acting.current) return settle(id, Promise.resolve({ status: 0, body: { error: "waiting", reason: WAITING } }));
    acting.current = true;
    try {
      await act();
    } finally {
      acting.current = false;
    }
  };
  /** A close or reverse at `at`, then its account and orders re-read. */
  const exit = (post: Post, at: string, ask?: () => void) =>
    orderAct("pos", () => settle("pos", posted(post, () => Promise.all([invalidate(`trading/${at}/account`), invalidate(`trading/${at}/orders`)])), ask));

  // The stage or symbol moved under an open confirm, or the account it acts at no longer holds it: it closes unsent, saying why.
  const moved = asked !== null && (asked.stage !== stage || asked.symbol !== symbol || !legs.some((leg) => leg.account === asked.account));
  const refuseMoved = () => {
    setAsked(null);
    setSaid({ id: "pos", line: `Not sent: the position at ${asked ? fullName(faceOf(asked.account)) : ""} (${stage}) changed while ${asked?.how === "reverse" ? "Reverse" : "Close"} position was open` });
  };
  useEffect(() => {
    if (moved) refuseMoved();
  });
  const legMoved = legAsk !== null && (legAsk.stage !== stage || legAsk.item !== item || !legs.some((leg) => leg.account === legAsk.account));
  useEffect(() => {
    if (!legMoved) return;
    setLegAsk(null);
    setSaid({ id: "pos", line: `Not sent: the position at ${legAsk ? fullName(faceOf(legAsk.account)) : ""} (${stage}) changed while ${legAsk && "take" in legAsk.leg ? "Place take profit" : "Place stop loss"} was open` });
  });

  // The row, stage or draft moved under an open send confirm: it closes unsent.
  const sendMoved = sendAsk !== null && (sendAsk.account !== account || sendAsk.stage !== stage || sendAsk.item !== item || !stagedHere);
  useEffect(() => {
    if (sendMoved) setSendAsk(null);
  });

  const drop = async (id: string) => {
    if (id.startsWith("entry:")) {
      const at = orderNode(id);
      const [, account, order] = (at && /^trading\/([^/]+)\/orders\/([^/]+)$/.exec(at)) || [];
      if (at && account && order) await orderAct(id, () => settle(id, posted(cancelOrder(account, order), () => reread(id, at))));
      return;
    }
    if (id === "entry") return sent ? undefined : answer(id, "draft/clear", {}, ["ticket", "draft"]);
    if (sent) {
      const at = orderNode(id);
      if (at) await orderAct(id, () => settle(id, posted(cancelOrder(posAccount, at.slice(`${posBase}/orders/`.length)), () => invalidate(`${posBase}/plans`))));
      return;
    }
    const n = Number(id.slice(2)) - 1;
    await edit(id, { pairs: pairsBody(pairs.filter((_, i) => i !== n)) });
  };
  /** A plan leg as the exit order it is. */
  const legOrder = (leg: Leg) => {
    const take = leg.leg === "Take";
    return { side: plan?.side.toLowerCase() === "buy" ? ("Sell" as const) : ("Buy" as const), type: take ? "Limit" : "Stop", qty: leg.qty, limit: take ? leg.price : null, stop: take ? null : leg.price };
  };
  /** A sent line's cancel in Positions' words: a working order's own; a plan leg's, the exit it would be. */
  const cancelWords = (id: string): Asking | null => {
    const wire = mine.find((one) => `entry:${orderRow(one).key}` === id);
    if (wire) return cancelConfirm(orderOf(wire));
    const leg = plan?.legs.find((one) => one.label === id.toUpperCase());
    if (!plan || !leg) return null;
    return cancelConfirm({ symbol: symbol ?? leg.symbol, ...legOrder(leg) });
  };
  /** What a close or a reverse at `at` withdraws: its orders on the symbol, and at the plan's account the legs the venue works. */
  const withdrawn = (at: string) => {
    const planned = at === posAccount ? (plan?.legs ?? []) : [];
    const ours = unseated(orders, planned).filter((one) => one.acct === at).map((one) => orderOf(one)).filter((one) => one.symbol === symbol);
    return withdrawnLines(ours, planned.filter((leg) => leg.state !== "SUPERVISED").map(legOrder));
  };
  /** The bar's Cancel: a sent line's behind its confirm, the draft's line at once. */
  const askCancel = (id: string) => {
    const asking = sent ? cancelWords(id) : null;
    if (asking) setCancelAsk({ id, asking });
    else void drop(id);
  };

  // ── the pointer: capture on the grip, one repaint a frame, one post on release ──
  const priceAt = (clientY: number) => {
    const top = box.current?.getBoundingClientRect().top ?? 0;
    return round(y.invert(clientY - top));
  };
  const clampFor = (id: string, px: number, group: boolean) =>
    id.startsWith("entry") || group ? px : clampLeg(id.startsWith("tp") ? "tp" : "sl", long, anchor, px, tickAt);
  const paint = () => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      const now = pending.current;
      if (!now) return;
      if (now.id.startsWith("add:")) setGhost(now.px === null ? null : { ...chipOf(now.id), px: now.px });
      else if (now.px !== null) setDrag({ id: now.id, px: now.px, group: now.group });
    });
  };
  /** The press let go, however it ended: no gesture held, no frame owed. */
  const lift = () => {
    pending.current = null;
    onGesture(false);
    cancelAnimationFrame(frame.current);
    frame.current = 0;
  };
  const grip = (id: string) => ({
    onPointerDown: (event: ReactPointerEvent<HTMLElement>) => {
      if (event.button !== 0) return;
      event.stopPropagation();
      event.preventDefault();
      event.currentTarget.setPointerCapture(event.pointerId);
      pending.current = { id, px: null, group: event.shiftKey, tap: (event.target as Element).closest("[data-flip]") !== null };
      setSaid(null);
      setHeld(null);
      onGesture(true);
      // On the phone a working order's long press is its right click: the drag is dropped and its release is no tap.
      if (!touch || event.pointerType !== "touch" || !id.startsWith("entry:")) return;
      const { clientX: x, clientY: y } = event;
      longPress(event.nativeEvent, () => {
        lift();
        setDrag(null);
        setMenuAt({ x, y, id });
      });
    },
    onPointerMove: (event: ReactPointerEvent<HTMLElement>) => {
      const now = pending.current;
      if (now?.id !== id) return;
      event.stopPropagation();
      const px = priceAt(event.clientY);
      if (id.startsWith("add:")) {
        // Inside the chip's own row is no pair yet: the drag has to leave it.
        const r = event.currentTarget.getBoundingClientRect();
        const inside = event.clientY >= r.top && event.clientY <= r.bottom;
        const chip = chipOf(id);
        const b = basis(chip.line);
        pending.current = { ...now, px: inside ? null : clampLeg(chip.cls, b.long, b.anchor, px, tickAt) };
      } else pending.current = { ...now, px: clampFor(id, px, now.group) };
      paint();
    },
    onPointerUp: (event: ReactPointerEvent<HTMLElement>) => {
      const now = pending.current;
      if (now?.id !== id) return;
      event.stopPropagation();
      lift();
      if (id === "entry" && tapped(now, lines.find((line) => line.id === id)?.px)) {
        setDrag(null);
        return flip();
      }
      // A press that moved the line by no tick is a tap, posting nothing; on the phone it shows the line's acts.
      if (now.px === null || (!id.startsWith("add:") && now.px === lines.find((line) => line.id === id)?.px)) {
        if (touch && !id.startsWith("add:")) tapBar(id);
        setDrag(null);
        return setGhost(null);
      }
      if (id.startsWith("add:")) {
        setBar(null);
        create(now.px, chipOf(id));
      } else release(id, now.px, now.group);
    },
    // The browser took the pointer: the drag ends where it is, posting nothing.
    onPointerCancel: (event: ReactPointerEvent<HTMLElement>) => {
      if (pending.current?.id !== id) return;
      event.stopPropagation();
      lift();
      setDrag(null);
      setGhost(null);
    },
  });

  /** A chip's keys, the drag by price: Enter shows its ghost at the nearest price the leg may take, the arrows move it a
   *  tick at its price (Shift ten), Enter again drops it as the pointer's release does, Escape lets it go. */
  const chipKeys = (event: ReactKeyboardEvent<HTMLElement>, cls: "tp" | "sl", on: string | null) => {
    const b = basis(on);
    const armed = ghost?.cls === cls && ghost.line === on ? ghost : null;
    const move = event.key === "ArrowUp" ? 1 : event.key === "ArrowDown" ? -1 : 0;
    if (event.key === "Enter" || event.key === " ") {
      if (!armed) setGhost({ cls, line: on, px: clampLeg(cls, b.long, b.anchor, b.anchor, tickAt) });
      else {
        setGhost(null);
        setBar(null);
        create(armed.px, { cls, line: on });
      }
    } else if (event.key === "Escape" && armed) setGhost(null);
    else if (move && armed) setGhost({ ...armed, px: clampLeg(cls, b.long, b.anchor, round(armed.px + move * tickAt(armed.px) * (event.shiftKey ? 10 : 1)), tickAt) });
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  // Each pill group and its note clear of the legend's controls, measured after every placement and whenever the legend
  // resizes: every mark reset, then every box read, then every shift written, one layout a pass. While a press or drag
  // holds a mark nothing already placed moves, so a group never jumps from under the pointer as its line crosses the
  // legend's band; a mark new meanwhile (a ghost) is placed once, and the release places them all afresh.
  const clear = useRef(() => {});
  clear.current = () => {
    const el = box.current;
    if (!el?.parentElement?.querySelector(".pane-hud")) return;
    const holding = drag !== null || pending.current !== null;
    const marks = [...el.querySelectorAll<HTMLElement>(".ol > :is(.grp, .said)")].filter((one) => !holding || one.dataset.clear === undefined);
    if (marks.length === 0) return;
    for (const one of marks) one.style.translate = "";
    const legend = legendBoxes(el.parentElement);
    // The pane's edge, not the plot's (chart.css `.orders` clip-path): a group wider than the plot beside the strip still clears it.
    const room = el.parentElement.getBoundingClientRect().right - SP_12;
    const shifts = marks.map((one) => (legend.length ? Math.round(clearOf(one.getBoundingClientRect(), legend, SP_8, room)) : 0));
    marks.forEach((one, n) => {
      one.style.translate = shifts[n]! > 0 ? `${shifts[n]}px 0` : "";
      one.dataset.clear = String(shifts[n]);
    });
  };
  useLayoutEffect(() => clear.current());
  useLayoutEffect(() => {
    const el = box.current;
    const at = el?.getBoundingClientRect();
    onPills?.(at ? [...el!.querySelectorAll(".ol > .grp")].map((one) => one.getBoundingClientRect()).map((r) => ({ left: r.left - at.left, right: r.right - at.left, top: r.top - at.top, bottom: r.bottom - at.top })) : []);
  });
  /** The box, mounted while it draws, watching the legend for as long. */
  const hold = useCallback((el: HTMLDivElement | null) => {
    box.current = el;
    const hud = el?.parentElement?.querySelector(".pane-hud");
    if (!hud) return;
    const seen = new ResizeObserver(() => clear.current());
    // A legend mounted later (an indicator added, the trade row back) is observed as it lands; observing one fires once.
    const watch = () => {
      for (const one of hud.querySelectorAll(".legend")) seen.observe(one);
    };
    const landed = new MutationObserver(watch);
    watch();
    landed.observe(hud, { childList: true, subtree: true });
    return () => {
      box.current = null;
      seen.disconnect();
      landed.disconnect();
    };
  }, []);
  useCamera(camera, lines.length > 0 || position !== undefined || many !== undefined || loose.length > 0);
  /** A pill group under the pane buttons' row, set below once the groups are placed; told after each render (an unchanged answer renders nothing). */
  const covered = useRef(false);
  useEffect(() => onButtons(covered.current));
  useEffect(() => () => onButtons(false), []);
  /** Where the tags draw, set below each render and told once it changes (an array each render would re-render the pane each time). */
  const marks = useRef<TagMark[]>([]);
  const told = useRef("");
  useEffect(() => {
    const key = JSON.stringify(marks.current);
    if (key === told.current) return;
    told.current = key;
    onTags?.(marks.current);
  });
  useEffect(() => () => onTags?.([]), []);
  if (lines.length === 0 && awaiting.length === 0 && !position && !many && loose.length === 0) {
    // Nothing drawn, nothing fades (AnimatePresence unmounts): the next lines stack afresh.
    drawnLifts.current = new Map();
    covered.current = false;
    marks.current = [];
    return null;
  }

  const entry = lines.find((one) => one.id === "entry");
  // A pair's order has no bracket shape, so it offers no take or stop.
  const adds = entry?.state === "staged" && ticket?.drops === null && spec.class !== "crypto";
  const ghostBasis = basis(ghost?.line ?? null);
  // A position's chip draws only its own leg; a working line's or the draft's draws the pair it posts.
  const ghostPair = ghost && ghost.line !== "pos" ? mirror(ghostBasis.long, ghostBasis.anchor, ghost.px, tickAt) : null;
  const ghostLegs = ghostPair
    ? [{ cls: "tp" as const, px: ghostPair.take }, { cls: "sl" as const, px: ghostPair.stop }]
    : ghost
      ? [{ cls: ghost.cls, px: ghost.px }]
      : [];
  // A position's leg covers every share held when it is the first; beside a plan's the kernel re-splits, so none is shown.
  const ghostQty =
    ghost?.line === "pos"
      ? plan || !position
        ? null
        : count(position.net.replace(/^-/, ""))
      : ghost?.line
        ? Number(seeds.get(ghost.line)?.one.resting_qty ?? 0)
        : Number(ticket?.prices.next_pair_qty ?? 0);
  const posChips = position && item !== null && spec.class !== "crypto" ? positionChips(plan?.legs ?? []) : [];
  const posY = position ? Math.round(y(Number(position.basis))) : many ? Math.round(y(Number(many.basis))) : null;
  // An awaiting order's pills stack after the lines', so they give way to every pill that acts.
  const awaitYs = awaiting.map((line) => Math.round(y(line.px)));
  const { pos: posGrp, lifts: stacked } = stackOn(posY, [...lines.map((line) => Math.round(y(at(line)))), ...awaitYs]);
  const fresh = stacked.slice(0, lines.length);
  const awaitLifts = stacked.slice(lines.length);
  // Derived each render, never latched: a leaving line that comes back before its fade ends holds nothing.
  const fading = [...drawnLifts.current.keys()].some((id) => !lines.some((line) => line.id === id));
  const lifts = lines.map((line, n) => (fading ? drawnLifts.current.get(line.id) : undefined) ?? fresh[n]!);
  if (!fading) drawnLifts.current = new Map(lines.map((line, n) => [line.id, fresh[n]!]));
  covered.current = meetsButtons(buttonsTop, [...(posY === null ? [] : [posY + posGrp]), ...lines.map((line, n) => Math.round(y(at(line))) + lifts[n]!), ...awaitYs.map((at, n) => at + awaitLifts[n]!)]);
  // The position's tag first, then each priced line's, as they are drawn.
  const priced = lines.filter((line) => !line.fixed);
  const { pos: posLift, lifts: tagLifts } = stackOn(posY, priced.map((line) => Math.round(y(at(line)))), TAG_H);
  marks.current = [
    ...(posY === null ? [] : [{ price: Number((position ?? many)!.basis), lift: posLift }]),
    ...loose.map((leg) => ({ price: Number(leg.basis), lift: 0 })),
    ...priced.map((line, n) => ({ price: at(line), lift: tagLifts[n]! })),
    ...ghostLegs.map(({ px }) => ({ price: px, lift: 0 })),
  ];
  const posPnl = position && settings.pnl && settings.pnl_positions ? pnl(settings.pnl_positions_unit, position) : null;
  // The kernel merges no percent or ticks across accounts: the merged pill's P&L is its money.
  const manyPnl = many && settings.pnl && settings.pnl_positions ? pnl("money", { unrealized: many.unrealized, pct: null, ticks: null }) : null;
  /** Each working line's account, by line id. */
  const acctOf = new Map(mine.map((one) => [`entry:${orderRow(one).key}`, one.acct]));
  const accountTag = (acct: string, eid: string) => (
    <span className="acct-tag" data-eid={eid} data-account={acct}>
      <AccountFace row={faceOf(acct)} />
    </span>
  );
  /** The bar of a line at `top` opens above it where the plot's foot, which clips it, leaves no room below. */
  const barUp = (top: number) => top + ACTS_H > (box.current?.clientHeight ?? Infinity);
  const menuLine = menuAt ? mine.find((one) => `entry:${orderRow(one).key}` === menuAt.id) : undefined;
  const menuHead = menuLine ? orderRow(menuLine) : null;
  const xButton = (label: string, act: () => void, eid: string) =>
    !touch && (
    <button type="button" className="x" data-eid={eid} aria-label={label} onPointerDown={(event) => event.stopPropagation()} onClick={act}>
      <X size={11} strokeWidth={1.5} absoluteStrokeWidth />
    </button>
  );
  /** TP and SL chips on the line `on` (null the draft's entry), each dragged out to a pair; on `"pos"`, to its one leg. */
  const addChips = (classes: ("tp" | "sl")[], on: string | null) => (
    <span className="adds">
      {classes.map((cls) => (
        <span
          key={cls}
          className={`chip add add-${cls}`}
          role="button"
          tabIndex={0}
          data-eid={`ch.add.${cls}`}
          aria-label={`${on === "pos" ? (cls === "tp" ? "Drag out a take" : "Drag out a stop") : cls === "tp" ? "Drag out a take and its stop" : "Drag out a stop and its take"}, ${cls === "tp" ? "TP" : "SL"}`}
          onKeyDown={(event) => chipKeys(event, cls, on)}
          onBlur={() => pending.current === null && setGhost(null)}
          {...grip(on === null ? `add:${cls}` : `add:${cls}:${on}`)}
        >
          {cls === "tp" ? "TP" : "SL"}
        </span>
      ))}
    </span>
  );

  return (
    <div
      className="orders"
      ref={hold}
      data-eid="ch.orders"
      data-ticket={stagedHere}
      data-align={settings.alignment}
      data-extended={settings.extended_lines}
      style={{ bottom: `calc(var(--axis-time) + ${below}px)` }}
    >
      {pairs.map((p, i) => {
        if (p.take === null) return null;
        const hi = y(Math.max(p.take, p.stop));
        const lo = y(Math.min(p.take, p.stop));
        return (
          <div className="rail" key={`rail${i}`} data-eid={`ch.rail.${i + 1}`} style={{ right: 4 + i * 6, top: hi, height: lo - hi }}>
            <i style={{ top: y(dragAnchor) - hi }} />
          </div>
        );
      })}
      {position && (
        <>
          <div className="ol o-pos" data-state="filled" data-qty={position.net} style={{ top: posY! }}>
            <div className="grp" style={posGrp ? ({ top: posGrp, "--lift": `${posGrp}px` } as CSSProperties) : undefined}>
              {settings.reverse_button && !touch && (
                <button type="button" className="chip rev" data-eid="ch.rev" aria-label="Reverse position" data-tip="Reverse position" onClick={() => flatten("reverse")}>
                  ⇅
                </button>
              )}
              {!touch && posChips.length > 0 && addChips(posChips, "pos")}
              <div
                className="pill"
                role="group"
                tabIndex={0}
                data-eid="ch.pill.pos"
                data-side={Number(position.net) > 0 ? "long" : "short"}
                aria-label={`${Number(position.net) > 0 ? "Long" : "Short"} ${Math.abs(Number(position.net))} at ${position.basis}`}
                onClick={touch ? () => tapBar("pos") : undefined}
              >
                <span className="q">{`${Number(position.net) > 0 ? "Long" : "Short"} ${count(position.net.replace(/^-/, ""))}`}</span>
                {posPnl && (
                  <span className={`pl${posPnl.sign > 0 ? " up" : posPnl.sign < 0 ? " dn" : ""}`} data-liveness={markNote(position)?.liveness}>
                    {posPnl.text}
                    <MarkChip note={markNote(position)} />
                  </span>
                )}
                {xButton("Close position", () => flatten("close"), "ch.pill.pos.x")}
              </div>
              {tagFor(position.account) && accountTag(position.account, "ch.acct.pos")}
            </div>
            {bar === "pos" && (
              <Acts
                eid="ch.acts.pos"
                acts={[...(settings.reverse_button ? [{ word: "Reverse", act: () => flatten("reverse") }] : []), { word: "Close", act: () => flatten("close"), danger: true }]}
                onAct={() => setBar(null)}
                dragging={ghost !== null}
                up={barUp(posY!)}
              >
                {posChips.length > 0 && addChips(posChips, "pos")}
              </Acts>
            )}
            {said?.id === "pos" && <div className="said">{said.line}</div>}
          </div>
          <span className="tag o-pos" data-eid="ch.tag.pos" style={{ top: posY! + posLift }}>
            {shown(Number(position.basis))}
          </span>
        </>
      )}
      {many && (
        <>
          <div className="ol o-pos" data-state="filled" data-qty={many.net} data-accounts={many.accounts} data-pl={hue(many.unrealized)} style={{ top: posY! }}>
            <div className="grp" style={posGrp ? ({ top: posGrp, "--lift": `${posGrp}px` } as CSSProperties) : undefined}>
              <div
                className="pill merged"
                role="group"
                tabIndex={0}
                data-eid="ch.pill.pos"
                aria-label={`${Number(many.net) > 0 ? "Long" : "Short"} ${Math.abs(Number(many.net))} at ${many.basis} across ${many.accounts} accounts`}
              >
                <span className="q">{signed(many.net)}</span>
                <span className="w">@ {shown(Number(many.basis))}</span>
                {manyPnl && (
                  <span className={`pl${manyPnl.sign > 0 ? " up" : manyPnl.sign < 0 ? " dn" : ""}`} data-liveness={markNote(many)?.liveness}>
                    {signedMoney(many.unrealized)}
                    <MarkChip note={markNote(many)} />
                  </span>
                )}
              </div>
              <Popover.Root>
                <Popover.Trigger className="chip legs" data-eid="ch.pos.legs" aria-label={`The ${many.accounts} accounts holding ${positionName(many.symbol)}`} onPointerDown={(event) => event.stopPropagation()}>
                  {many.accounts} accounts
                  <Updown />
                </Popover.Trigger>
                <PopoverPop className="ch-legs" data-eid="ch.pos.legs.popup">
                  {many.legs.map((leg) => {
                    const name = faceOf(leg.account).alias || leg.account;
                    return (
                      <div key={leg.account} className="ch-leg" data-account={leg.account}>
                        <AccountFace row={faceOf(leg.account)} />
                        <span className="num">
                          {Number(leg.net) > 0 ? "+" : ""}
                          {qty(leg.net)} @ {leg.basis === null ? "—" : shown(Number(leg.basis))}
                        </span>
                        <span className={`num ${hue(leg.unrealized) ?? ""}`}>{signedMoney(leg.unrealized)}</span>
                        <button
                          type="button"
                          className="ch-leg-x"
                          data-eid={`ch.pos.leg.${leg.account}.x`}
                          aria-label={`Close at ${name}`}
                          data-tip={`Close at ${name}`}
                          onClick={() => flatten("close", leg.account, heldWords({ symbol: many.symbol, net: leg.net, basis: leg.basis }))}
                        >
                          <X size={14} strokeWidth={1.75} aria-hidden />
                        </button>
                      </div>
                    );
                  })}
                  <div className="ch-legs-foot">Close or flatten acts per account</div>
                </PopoverPop>
              </Popover.Root>
            </div>
            {said?.id === "pos" && <div className="said">{said.line}</div>}
          </div>
          <span className="tag o-pos" data-eid="ch.tag.pos" data-pl={hue(many.unrealized)} style={{ top: posY! + posLift }}>
            {shown(Number(many.basis))}
          </span>
        </>
      )}
      {loose.map((leg) => {
        const top = Math.round(y(Number(leg.basis)));
        const legPnl = settings.pnl && settings.pnl_positions ? pnl(settings.pnl_positions_unit, leg) : null;
        return (
          <Fragment key={`loose:${leg.account}`}>
            <div className="ol o-pos" data-state="filled" data-qty={leg.net} data-account={leg.account} data-eid={`ch.pos.loose.${leg.account}`} data-pl={hue(leg.unrealized)} style={{ top }}>
              <div className="grp">
                <div
                  className="pill"
                  role="group"
                  tabIndex={0}
                  data-eid="ch.pill.pos"
                  aria-label={`${Number(leg.net) > 0 ? "Long" : "Short"} ${Math.abs(Number(leg.net))} at ${leg.basis}, ${faceOf(leg.account).alias || leg.account}`}
                  onClick={touch ? () => tapBar(`pos:${leg.account}`) : undefined}
                >
                  <span className="q">{signed(leg.net)}</span>
                  {legPnl && (
                    <span className={`pl${legPnl.sign > 0 ? " up" : legPnl.sign < 0 ? " dn" : ""}`} data-liveness={markNote(leg)?.liveness}>
                      {legPnl.text}
                      <MarkChip note={markNote(leg)} />
                    </span>
                  )}
                  {xButton(`Close at ${faceOf(leg.account).alias || leg.account}`, () => flatten("close", leg.account, heldWords(leg)), `ch.pos.loose.${leg.account}.x`)}
                </div>
                {accountTag(leg.account, `ch.acct.pos.${leg.account}`)}
              </div>
              {bar === `pos:${leg.account}` && (
                <Acts eid={`ch.acts.pos.${leg.account}`} acts={[{ word: "Close", act: () => flatten("close", leg.account, heldWords(leg)), danger: true }]} onAct={() => setBar(null)} dragging={false} up={barUp(top)} />
              )}
            </div>
            <span className="tag o-pos" data-pl={hue(leg.unrealized)} style={{ top }}>
              {shown(Number(leg.basis))}
            </span>
          </Fragment>
        );
      })}
      {said?.id === "pos" && loose.length > 0 && <div className="said">{said.line}</div>}
      <AnimatePresence
        initial={false}
        onExitComplete={() => {
          drawnLifts.current = new Map();
          faded((n) => n + 1);
        }}
      >
      {lines.map((line, n) => {
        const px = at(line);
        const dragging = drag?.id === line.id;
        const state = line.state === "staged" ? "" : line.state === "held" ? " held" : " working";
        const label = line.id.startsWith("entry") ? line.word.replace(/ · .*/, "") : LABEL[line.cls];
        const replaced = line.id === replacing;
        const fixed = line.fixed || replaced;
        const projected = line.id === "entry" && line.state === "staged";
        const chips = (line.id === "entry" && adds) || seeds.has(line.id);
        const hold = projected && ticket ? sideHeld({ busy: sendBusy, asking: sendAsk !== null, stage, dragging: drag !== null, ticket }) : null;
        const flipTo = projected && ticket && draft ? flipped(ticket.order_type, draft.spot)?.order_type : undefined;
        const proposed = projected && !!ticket?.actor;
        const stateWord = replaced ? null : projected && stagedAwaits ? "Awaiting approval" : proposed ? "Proposed" : line.id.startsWith("entry:") && line.state === "working" ? "Working" : null;
        const word = replaced ? "Replacing" : projected ? capital(PILL[ticket?.order_type ?? ""] ?? line.word) : line.word;
        return (
          <Fading
            key={line.id}
            className={`ol o-${line.cls}${state}${line.fixed ? " mkt" : ""}${line.suspended ? " suspended" : ""}${replaced ? " replacing" : ""}${dragging ? " dragging" : ""}`}
            data-id={line.id}
            data-state={line.state}
            data-qty={line.qty}
            data-price={AT(px)}
            data-menu={menuAt?.id === line.id || undefined}
            style={{ top: Math.round(y(px)) }}
          >
            {!fixed && <div className="hit" {...grip(line.id)} />}
            <div className="grp" style={lifts[n] ? { top: lifts[n], "--lift": `${lifts[n]}px` } as CSSProperties : undefined}>
              {held?.on === line.id && (
                <span className="mod">
                  <button type="button" className="chip discard" data-eid="ch.discard" onClick={() => setHeld(null)}>
                    Discard
                  </button>
                  <button type="button" className="chip ol-confirm" data-eid="ch.confirm" onClick={() => void send(held.px, held.at)}>
                    Confirm
                  </button>
                </span>
              )}
              {hold && (
                <button
                  type="button"
                  className={`ol-side ${long ? "buy" : "sell"}`}
                  data-eid="ch.side"
                  aria-label={`${proposed ? "Submit" : "Send"} ${long ? "buy" : "sell"} order`}
                  disabled={hold.disabled}
                  data-tip={hold.tip}
                  onClick={sendStaged}
                >
                  {proposed ? `Submit ${long ? "buy" : "sell"}` : long ? "Buy" : "Sell"}
                </button>
              )}
              {!touch && chips && addChips(["tp", "sl"], line.id === "entry" ? null : line.id)}
              <div
                className="pill"
                role="group"
                tabIndex={0}
                data-k={line.id}
                data-eid={`ch.pill.${line.id}`}
                data-tip={line.suspended}
                aria-label={`${label} ${count(line.qty)}${line.fixed ? "" : ` at ${shown(px)}`}`}
                {...(fixed ? {} : grip(line.id))}
                onClick={touch && fixed ? () => tapBar(line.id) : undefined}
                onContextMenu={(event) => {
                  if (!line.id.startsWith("entry:")) return;
                  event.preventDefault();
                  event.stopPropagation();
                  setMenuAt({ x: event.clientX, y: event.clientY, id: line.id });
                }}
              >
                <span className="q">{count(line.qty)}</span>
                {flipTo ? (
                  // A market pill has no grip, so its click is the flip; a limit's flips on a tap its grip sees (`tap`).
                  <>
                  {stateWord && <span className="w">{stateWord} ·</span>}
                  <span className="w" data-flip data-eid="ch.flip" data-tip={`Switch to ${flipTo}`} onClick={fixed ? flip : undefined}>
                    {word}
                  </span>
                  </>
                ) : (
                  <span className="w">{stateWord ? `${stateWord} · ${word}` : word}</span>
                )}
                {!replaced && line.state !== "staged" && <span className="w-n">{narrow(word)}</span>}
                {line.state === "sending" ? (
                  <span className="pending">Sending</span>
                ) : (
                  xButton(`Cancel this ${line.id.startsWith("entry") ? LABEL.entry : LABEL[line.cls]}`, () => void drop(line.id), `ch.pill.${line.id}.x`)
                )}
              </div>
              {line.state === "staged" && !fixed && <span className="ring" data-eid={`ch.ring.${line.id}`} {...grip(line.id)} />}
              {acctOf.has(line.id) && tagFor(acctOf.get(line.id)!) && accountTag(acctOf.get(line.id)!, `ch.acct.${line.id}`)}
            </div>
            {bar === line.id && line.state !== "sending" && (
              <Acts
                eid={`ch.acts.${line.id}`}
                acts={[...(seeds.has(line.id) ? [{ word: "Modify", act: () => void replace(line.id, {}) }] : []), { word: "Cancel", act: () => askCancel(line.id), danger: true }]}
                onAct={() => setBar(null)}
                dragging={ghost !== null}
                up={barUp(Math.round(y(px)))}
              >
                {chips && addChips(["tp", "sl"], line.id === "entry" ? null : line.id)}
              </Acts>
            )}
            {said?.id === line.id && (
              <div className="said" data-eid={`ch.said.${line.id}`}>
                {said.line}
              </div>
            )}
          </Fading>
        );
      })}
      </AnimatePresence>
      {awaiting.map((line, n) => (
        <div
          key={line.id}
          className={`ol o-${line.cls} awaiting${line.mkt ? " mkt" : ""}`}
          data-id={line.id}
          data-state="staged"
          data-qty={line.qty}
          data-price={AT(line.px)}
          style={{ top: Math.round(y(line.px)) }}
        >
          <div className="grp" style={awaitLifts[n] ? ({ top: awaitLifts[n], "--lift": `${awaitLifts[n]}px` } as CSSProperties) : undefined}>
            <div className="pill" data-eid={`ch.awaiting.${line.id}`}>
              <span className="w">Awaiting approval · {count(line.qty)}</span>
            </div>
          </div>
        </div>
      ))}
      {priced.map((line, n) => (
        <span
          key={`tag${line.id}`}
          className={`tag o-${line.cls}${line.state === "staged" ? " staged" : ""}${line.suspended ? " suspended" : ""}${drag?.id === line.id ? " dragging" : ""}`}
          data-eid={`ch.tag.${line.id}`}
          style={{ top: Math.round(y(at(line))) + tagLifts[n]! }}
        >
          {shown(at(line))}
        </span>
      ))}
      {ghostLegs.map(({ cls, px }) => (
        <div key={`ghost${cls}`}>
          <div className={`ol ghost dragging o-${cls}`} style={{ top: Math.round(y(px)) }}>
            <div className="grp">
              <div className="pill">
                {ghostQty !== null && <span className="q">{ghostQty}</span>}
                <span className="w">{cls === "tp" ? "Take" : "Stop"}</span>
              </div>
            </div>
          </div>
          <span className={`tag ghost dragging o-${cls}`} data-ghost={cls} style={{ top: Math.round(y(px)) }}>
            {shown(px)}
          </span>
        </div>
      ))}
      <Menu.Root open={menuAt !== null} onOpenChange={(open) => !open && setMenuAt(null)}>
        <Menu.Portal>
          <Menu.Positioner
            className="presets-layer"
            anchor={menuAt ? { getBoundingClientRect: () => DOMRect.fromRect({ x: menuAt.x, y: menuAt.y, width: 0, height: 0 }) } : null}
            side="bottom"
            align="start"
          >
            <Menu.Popup className="ctxmenu" render={(props) => <Float {...props} />} data-eid="ch.order.menu">
              {menuHead && (
                <div className="ctxhead num">
                  {menuHead.side} {Number(menuLine!.resting_qty)} @{menuLine!.limit_now != null && menuLine!.stop_now != null ? `${AT(Number(menuLine!.limit_now))} (stop ${AT(Number(menuLine!.stop_now))})` : AT(Number(menuLine!.price_now))} {(EXEC[menuHead.type] ?? menuHead.type).toUpperCase()}
                </div>
              )}
              {menuAt && seeds.has(menuAt.id) && (
                <Menu.Item className="ctx" onClick={() => void replace(menuAt.id, {})}>
                  <span className="ic" />
                  <span className="lb">Modify order</span>
                </Menu.Item>
              )}
              <Menu.Item className="ctx" onClick={() => menuAt && void drop(menuAt.id)}>
                <span className="ic" />
                <span className="lb">Cancel order</span>
              </Menu.Item>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      {sendAsk && !sendMoved && ticket && draft && (
        <OrderConfirm
          open
          onClose={() => setSendAsk(null)}
          onConfirm={async () => {
            const on = sendAsk;
            setSendAsk(null);
            await sendAsked(on, (at, live) => place(at, ticket.rev, draft.rev, live));
          }}
          title={`Send ${long ? "buy" : "sell"} order`}
          eid="ch.confirm.send"
          keep="Cancel"
          act={long ? "Buy" : "Sell"}
          tone={long ? "buy" : "sell"}
        >
          <SendLines line={ticket.send.split(" — ")[1] ?? ticket.send} row={faceOf(sendAsk.account)} live={sendAsk.stage === "live"} />
        </OrderConfirm>
      )}
      {heldSend && ticket && (
        <HeldConfirm
          eid="ch.confirm.held"
          line={ticket.send.split(" — ")[1] ?? ticket.send}
          why={heldSend.why}
          act={long ? "Buy" : "Sell"}
          tone={long ? "buy" : "sell"}
          onClose={() => setHeldSend(null)}
          onConfirm={async () => {
            setHeldSend(null);
            await place(heldSend.account, heldSend.shown, heldSend.drawn, heldSend.live, undefined, true);
          }}
        />
      )}
      {cancelAsk && (
        <OrderConfirm
          open
          onClose={() => setCancelAsk(null)}
          onConfirm={async () => {
            await drop(cancelAsk.id);
            setCancelAsk(null);
          }}
          title={cancelAsk.asking.title}
          eid="ch.confirm.cancel"
          keep={cancelAsk.asking.keep}
          act={cancelAsk.asking.act}
          tone={cancelAsk.asking.tone}
        >
          {cancelAsk.asking.lines.map((line) => (
            <div key={line} className="num">
              {line}
            </div>
          ))}
        </OrderConfirm>
      )}
      {asked && !moved && (
        <OrderConfirm
          open
          onClose={() => setAsked(null)}
          onConfirm={async () => {
            if (moved) return refuseMoved();
            await exit((asked.how === "close" ? closePosition : reversePosition)(asked.account, asked.symbol, asked.stage === "live", asked.net), asked.account);
            setAsked(null);
          }}
          title={asked.how === "close" ? "Close position" : "Reverse position"}
          eid="ch.confirm.pos"
          keep="Cancel"
          act={asked.how === "close" ? "Close position" : "Reverse position"}
          tone="danger"
        >
          {[asked.words, ...withdrawn(asked.account)].map((line, n) => (
            <div key={n} className="num">
              {line}
            </div>
          ))}
          {tagFor(asked.account) !== null && <AccountAt row={faceOf(asked.account)} eid="ch.confirm.pos.account" />}
        </OrderConfirm>
      )}
      {legAsk && !legMoved && (
        <OrderConfirm
          open
          onClose={() => setLegAsk(null)}
          onConfirm={async () => {
            const on = legAsk;
            setLegAsk(null);
            await protectAt(on);
          }}
          title={"take" in legAsk.leg ? "Place take profit" : "Place stop loss"}
          eid="ch.confirm.leg"
          keep="Cancel"
          act={"take" in legAsk.leg ? "Place take profit" : "Place stop loss"}
          tone="danger"
        >
          <div className="num">{legAsk.words}</div>
          {legAsk.why && <div data-eid="ch.confirm.leg.held">{legAsk.why}</div>}
          {tagFor(legAsk.account) !== null && <AccountAt row={faceOf(legAsk.account)} eid="ch.confirm.leg.account" />}
        </OrderConfirm>
      )}
    </div>
  );
}

/** A line's acts on the phone, 44px each, under its pill (`up`, over it), then its TP and SL chips (`children`); an act closes the bar,
 *  and a chip's drag out (`dragging`) hides it until the release closes it. */
function Acts({ eid, acts, onAct, dragging, up, children }: { eid: string; acts: { word: string; act: () => void; danger?: boolean }[]; onAct: () => void; dragging: boolean; up: boolean; children?: ReactNode }) {
  return (
    // Hidden, not unmounted, while a chip is dragged: the chip holds the pointer's capture and the grip's handlers.
    <div className="ol-acts" data-eid={eid} data-dragging={dragging || undefined} data-up={up || undefined}>
      {acts.map(({ word, act, danger }) => (
        <Act
          key={word}
          variant={danger ? "danger" : undefined}
          eid={`${eid}.${word.toLowerCase()}`}
          onPointerDown={(event) => event.stopPropagation()}
          onClick={() => {
            onAct();
            act();
          }}
        >
          {word}
        </Act>
      ))}
      {children}
    </div>
  );
}

/** The send confirm's place: the draft at the row and stage the confirm was opened on. */
export const sendAsked = (ask: { account: string; stage: Stage }, send: (account: string, live: boolean) => Promise<unknown>) => send(ask.account, ask.stage === "live");

/** The send confirm's lines: what is sent, then the account `sendAsked` places at, named under Intelligent routing too
 *  (the router is asked by the ticket, never here). */
export function SendLines({ line, row, live }: { line: string; row: Named; live: boolean }) {
  return (
    <>
      <div className="num">{line}</div>
      <OrderTo row={row} live={live} routing={false} eid="ch.confirm.send.to" />
    </>
  );
}

/** A press that ended where it began (no movement, or a drop on the line's own price) on the entry pill's flip word. */
export const tapped = (press: { tap: boolean; px: number | null }, at: number | undefined): boolean => press.tap && (press.px === null || press.px === at);

/** A chip's grip id: `add:<cls>` on the draft's entry, `add:<cls>:<line id>` on a working line, `add:<cls>:pos` on the position. */
const chipOf = (id: string) => ({ cls: id.slice(4, 6) as "tp" | "sl", line: id.length > 6 ? id.slice(7) : null });
