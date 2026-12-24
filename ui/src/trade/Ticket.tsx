// The order ticket over the kernel's draft, floating over the chart. It is open exactly while `trading/<acct>/ticket` is not null, so a draft an agent staged
// over MCP is on the page too. Every control is a post and the next frame is the answer: the page sizes nothing and
// judges nothing. The bid and ask halves pick the side, the live book under them (`BookStrip`) with the instrument's figures
// under Stats (a spread's legs each its best bid and ask, its figures under its name), the tabs the order's type (Market, Limit, Stop, and the kinds
// the row offers beyond them), Exits the take profit and stop loss the draft's pair carries (the chart draws the same
// legs), and the button places; a line under the halves names the account the order is sent to and its stage (`OrderTo`), led by
// Intelligent routing only for a draft the router placed. A draft that replaces a working order is the modify: its title names the order, its button Confirms.
// On the phone (`compact.ts`) the same body is the kit `PhoneSheet`'s, each title followed by the row's stage: its button reads
// Review, and the review's one commit, naming the account and stage, places; what the place came to stays in the sheet,
// or once Back closed it is a note over the pane's foot, a refusal the toast stack's.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { Tabs } from "@base-ui/react/tabs";
import { ArrowLeftRight, Check, ChevronDown, ChevronUp, Ellipsis, X } from "lucide-react";
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import { AccountAt, OrderTo, short, StageTag } from "@taji/kit/book/AccountFace";
import { cancelConfirm, DASH, dollars, hue, orderRow, sentence } from "@taji/kit/book/rows";
import { order as orderOf, orderList, type Order } from "@taji/kit/book/trades";
import { textOf } from "@taji/kit/state/item";
import { EQUITY, fmtPrice, groupText, named, occOption, spell, units, type KernelInstrument } from "@taji/kit/chart/instrument";
import Logo from "@taji/kit/ui/Logo";
import { keep, Refused, setting, SourceMark, useChartBars, useDisplayTz, useNode, useQuote, useStage, useStageFailure, useTicks, verb, run, trackTerms, type ChainRow } from "@taji/plugin";
import { BookStrip, cancelOrder, refuse, routeBook, Stats, stageBook, useHalted, useBookAccount, useBookPick, useRouted, draftPost, heldAsk as heldOf, heldWhy, inflight, sendDraft, UNPOSTED, type HeldAsk, send, stageOrder, Track, trackKey } from "@taji/plugin/window";
import { fields, heldReason, useChainShown, useOpensTicket } from "@taji/plugin/host";
import { HeldConfirm, SheetConfirm, useConfirmGo } from "@taji/kit/trade/Confirm";
import { said as sentenceOf } from "@taji/kit/trade/refusal";
import { editAfter, grid, heldOff, outsideRth, quoteAt, quoteOff, sidePrice, sidesOf } from "@taji/kit/trade/rules";
import { decimalsOf, placeLine } from "@taji/kit/trade/ticks";
import { FACT_WORDS, factLines, netWords, previewLines, symbolName } from "./words";
import { TIF_WORD } from "@taji/kit/trade/words";
import { enter } from "@taji/kit/shell/keys";
import { keyLabel, useKeymap } from "@taji/kit/shell/keymap";
import { useOverlay } from "@taji/plugin";
import { useCompact } from "@taji/kit/shell/compact";
import { useRefused } from "@taji/kit/state/link";
import PhoneSheet, { type Height } from "@taji/kit/ui/Sheet";
import Float from "@taji/kit/ui/Float";
import { MenuPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Dropdown } from "@taji/kit/ui/Select";
import type { LayoutNode } from "@taji/kit/shell/layout";
import ResumeTrading from "./ResumeTrading";
import { shownKind } from "../shell/layout";
import { showTab } from "../shell/tab";
import "./trade.css";
import { revAfter, type ExitBy, type TicketNode, type TicketRead, faced, type SpreadLeg, type DraftNode } from "@taji/kit/trade/ticket";
import Act from "@taji/kit/ui/Act";

type Capability = {
  capabilities?: { orders?: { kinds?: string[]; tifs?: string[]; sessions?: Record<string, boolean> } };
};

/** A Modify whose order is not working any more. */
const GONE = "The order you are modifying is no longer working";

/** The ticket's tabs: three, then the kinds the row offers beyond them. */
const TABS: { type: string; word: string }[] = [
  { type: "market", word: "Market" },
  { type: "limit", word: "Limit" },
  { type: "stop", word: "Stop" },
  { type: "stop_limit", word: "Stop limit" },
  { type: "trailing_stop", word: "Trailing stop" },
];
const TAB_OF: Record<string, string> = { loo: "limit", loc: "limit", moo: "market", moc: "market" };
const AUCTION: Record<string, string> = { moo: "open", loo: "open", moc: "close", loc: "close" };
/** `InstrumentClass` as the kernel's class words spell it: `FutureOption` is `future_option`. */
const classWord = (cls: string) => cls.replace(/(?<=.)([A-Z])/g, "_$1").toLowerCase();
/** serde's word for a kernel word: `gtc` is `Gtc`. */
const serde = (word: string) => word.charAt(0).toUpperCase() + word.slice(1).toLowerCase();
const OPTION = { ...EQUITY, class: "option" as const };
const SL_RISK = "taji.ticket.slrisk";
/** The type menu's unit as the kernel's `ExitBy` key, the `unit` a distance posts. */
const BY = { ticks: "ticks", pct: "pct", usd: "usd", balance: "balance_pct" } as const satisfies Record<string, keyof ExitBy>;
/** The units an exit's second field reads in, the type menu less Price (the first field is the price). */
type ExitUnit = keyof typeof BY;

/** The draft as the order door's `kind` takes it on `inst`, what the kernel says it trades as, `pairs` its exits as `place` would send them; `null` where it trades as none. */
function draftKind(draft: DraftNode, inst: KernelInstrument | null | undefined, cls: string, tif: string, pairs: boolean) {
  if (!inst) return null;
  const px = draft.price;
  const trail = draft.trail && ("amount" in draft.trail ? { Amount: draft.trail.amount } : { Percent: draft.trail.percent });
  const entry: unknown =
    {
      limit: { Limit: px },
      stop: { Stop: px },
      stop_limit: { StopLimit: { stop: px, limit: draft.limit ?? px } },
      loo: { Loo: px },
      loc: { Loc: px },
      moo: "Moo",
      moc: "Moc",
      trailing_stop: trail && { TrailingStop: trail },
    }[draft.order_type] ?? "Market";
  const session = cls === "equity" ? { session: draft.session } : {};
  const exits = pairs ? draft.pairs.map((p) => ({ qty: p.qty, ...(p.take === null ? {} : { take: p.take }), stop: { price: p.stop } })) : [];
  return { Order: { instrument: inst, side: serde(draft.side), qty: draft.qty, entry, exits, tif: serde(tif), ...session } };
}

/** A leg's short name, `+1 C 190`. */
function legName(leg: SpreadLeg): string {
  const sign = leg.side === "Buy" ? "+" : "−";
  const option = occOption(textOf(leg.instrument))?.instrument;
  return option && "Option" in option ? `${sign}${leg.ratio} ${option.Option.right[0]} ${option.Option.strike}` : `${sign}${leg.ratio}`;
}

/** A spread leg's figures the kernel's preview serves: its IV and greeks, `{}` until the preview lands. */
function greeksOf(preview: TicketNode["preview"], contract: string): Partial<ChainRow> {
  const leg = preview && !("error" in preview) ? preview.greeks?.legs.find((one) => one.contract === contract) : undefined;
  if (!leg) return {};
  const { iv, delta, gamma, theta, vega, rho } = leg;
  return Object.fromEntries(Object.entries({ iv, delta, gamma, theta, vega, rho }).filter(([, v]) => v !== null));
}

/** A facts label that explains itself: hover opens its line, a click pins or closes it. */
function Term({ label, children }: { label: string; children: ReactNode }) {
  return (
    <Popover.Root>
      <PopoverTrigger openOnHover delay={150} className="tk-term" data-eid="tk.term" data-term={label}>
        {children}
      </PopoverTrigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="left" sideOffset={8}>
          <Popover.Popup className="tk-tip" data-eid="tk.tip" initialFocus={false} render={(props) => <Float {...props} />}>
            {FACT_WORDS[label]}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** Each `symbol figure` cell of `line`, the figure right-aligned. */
function cells(line: string, className: string) {
  return line.split("  ").map((cell) => {
    const at = cell.indexOf(" ");
    return (
      <span key={cell} className={className}>
        <Term label={cell.slice(0, at)}>{cell.slice(0, at)}</Term>
        {cell.slice(at + 1)}
      </span>
    );
  });
}

/** One line of a spread's facts: its name, each cell of `line`, then `odds` on a row of its own. */
function Fact({ name, line, odds, net }: { name: string; line: string; odds?: string | null; net?: boolean }) {
  return (
    <span className={net ? "tk-fact net" : odds ? "tk-fact odds" : "tk-fact"}>
      <span>{net ? <Term label="Net">{name}</Term> : name}</span>
      {cells(line, "cell")}
      {odds && cells(odds, "cell odd")}
    </span>
  );
}

const slRiskHeld = () => setting<unknown>(SL_RISK, false) === true;

/** The ticket's "…": Trading settings, and SL enables quantity in risk. */
function TicketMore({ chart }: { chart: string | null }) {
  const [slRisk, setSlRisk] = useState(slRiskHeld);
  return (
    <Menu.Root>
      <Menu.Trigger className="tk-ic" data-eid="tk.more" aria-label="More" data-tip="More">
        <Ellipsis size={16} strokeWidth={1.75} aria-hidden />
      </Menu.Trigger>
      <MenuPop data-eid="tk.more.menu">
        <Menu.Item className="tb-item" disabled={chart === null} onClick={() => chart && void run("chart.openSettings@1", { chart, tab: "trading" })}>
          Trading settings…
        </Menu.Item>
        <Menu.Separator className="tb-sep" />
        <Menu.CheckboxItem
          className="tb-item"
          checked={slRisk}
          onCheckedChange={(on) => {
            setSlRisk(on);
            keep(SL_RISK, on);
          }}
        >
          <Menu.CheckboxItemIndicator className="tk-check" keepMounted>
            {slRisk && <Check size={16} strokeWidth={2} aria-hidden />}
          </Menu.CheckboxItemIndicator>
          SL enables quantity in risk
        </Menu.CheckboxItem>
      </MenuPop>
    </Menu.Root>
  );
}

/** What the router weighs a draft by: its symbol, side, type, time in force and pair count; a new key asks it again. */
export function weighsOf(draft: Pick<DraftNode, "symbol" | "side" | "tif">, ticket: Pick<TicketNode, "order_type" | "drops" | "prices">): string {
  const tif = AUCTION[ticket.order_type] ?? draft.tif.toLowerCase();
  const pairs = ticket.drops === null ? ticket.prices.pairs.length : 0;
  return [draft.symbol, draft.side, ticket.order_type, tif, pairs].join("|");
}

/** The row the router's answer picks, null on any refusal or an answer naming none. */
export function routerPick(answer: { status: number; body: unknown }): string | null {
  const to = (answer.body as { account?: unknown } | null)?.account;
  return answer.status === 200 && typeof to === "string" && to !== "" ? to : null;
}

/** The floating ticket: over the chart while a draft is staged, unless Chain's own ticket (`LegTicket`) or an on-screen
 *  `ticket` pane draws it; on the phone the sheet's, whatever the layout holds. */
export default function Ticket({ deskId = null, chart, maximized = false }: { deskId?: string | null; chart: string | null; maximized?: boolean }) {
  const layout = useNode<LayoutNode>(deskId ? `desk/${deskId}/layout` : null).data;
  const sheet = useCompact() !== null;
  return useChainShown() || (!sheet && shownKind(layout, "ticket", maximized)) ? null : <TicketBody chart={chart} sheet={sheet} />;
}

/** `line` as an SVG path over a 100×40 box, its range filling the height. */
function linePath(line: number[]): string {
  const [lo, hi] = [Math.min(...line), Math.max(...line)];
  return line.map((v, i) => `${i ? "L" : "M"}${((i / Math.max(line.length - 1, 1)) * 100).toFixed(2)} ${(36 - ((v - lo) / (hi - lo || 1)) * 32).toFixed(2)}`).join("");
}

/** Why nothing sends while `account`'s trading is halted, and the act that resumes it. */
function Halted({ account }: { account: string }) {
  const halted = useHalted(account);
  return (
    <>
      <Said as="div" className="tk-note" data-eid="tk.halted" data-tone="bad">
        {halted?.line}
      </Said>
      {halted && <ResumeTrading halt={halted} eid="tk.halted" className="tk-resume" />}
    </>
  );
}

/** A pane's ticket with no draft, on its chart's symbol: the last, Buy and Sell at market (each stages a draft, never
 *  places), buying power, and today's P&L, its line today's closed trades (`analytics` from the day's start) to the P&L now. */
function Idle({ chart, symbol, account, live }: { chart: string; symbol: string; account: string; live: boolean }) {
  const quote = useQuote(symbol, true);
  const bars = useChartBars(chart).data;
  const book = useNode<{ money?: { buying_power: string | null } | null; day?: { since_utc: number; pnl: string | null } }>(`trading/${account}/account`).data;
  const since = book?.day?.since_utc;
  const curve = useNode<{ curve?: { pnl: string }[] }>(since === undefined ? null : `trading/${account}/analytics?from=${since}`).data?.curve ?? [];
  const [said, say] = useSaid();
  /** A stage out: a second press would stage again over it. */
  const [staging, setStaging] = useState(false);
  const { spec, digits } = grid(bars?.instrument, bars?.rows ?? null, String(quote.trade?.price ?? ""), "", "equity");
  const contract = spec.trades_as && "Future" in spec.trades_as ? spell(spec.trades_as) : null;
  const last = quote.trade?.price ?? null;
  const pnl = book?.day?.pnl ?? null;
  const tone = hue(pnl) ?? "";
  const line = pnl === null ? [] : [0, ...curve.map((one) => Number(one.pnl)), Number(pnl)];
  const stage = async (side: "buy" | "sell") => {
    const px = sidePrice(quote, side);
    if (px === null) return;
    const { body } = stageOrder(account, { symbol, price: String(px), spot: String(last ?? px), side, order_type: "market", live });
    setStaging(true);
    const answer = await draftPost(account, "draft/stage", body);
    setStaging(false);
    say(answer.status === 0 || answer.status >= 400 ? sentenceOf(answer.body) : null);
  };
  const unquoted = quote.bid === null && quote.ask === null && last === null;
  const name = named(textOf(symbol), spec) ?? textOf(symbol);
  return (
    <section className="ticket tk-idle" data-eid="tk.idle" aria-label={`${name} ticket`}>
      <div className="tk-idle-sym">
        <b data-eid="tk.idle.symbol">{name}</b>
        <span>
          {contract && `${contract} · `}
          <span data-eid="tk.idle.last">{last === null ? DASH : fmtPrice(last, spec, digits)}</span>
        </span>
      </div>
      <div className="tk-idle-sides">
        <button type="button" className="tk-idle-side buy" data-eid="tk.idle.buy" disabled={unquoted || staging} onClick={() => void stage("buy")}>
          Buy MKT
        </button>
        <button type="button" className="tk-idle-side sell" data-eid="tk.idle.sell" disabled={unquoted || staging} onClick={() => void stage("sell")}>
          Sell MKT
        </button>
      </div>
      <Halted account={account} />
      <Said as="p" className="tk-said" data-eid="tk.idle.said" said={said} />
      <dl className="tk-idle-kv">
        <dt>Buying power</dt>
        <dd data-eid="tk.idle.power">{dollars(book?.money?.buying_power)}</dd>
      </dl>
      <div className="tk-idle-today">
        <div className="tk-idle-pnl">
          <span>Today</span>
          <b className={tone} data-eid="tk.idle.today">
            {dollars(pnl, true)}
          </b>
        </div>
        {line.length > 1 && (
          <svg className={`tk-idle-line ${tone}`} data-eid="tk.idle.line" viewBox="0 0 100 40" preserveAspectRatio="none" role="img" aria-label={`Today's P&L, ${dollars(pnl, true)}`}>
            <path d={linePath(line)} />
          </svg>
        )}
      </div>
    </section>
  );
}

/** What a control shows of the draft before the draft does. */
type Shown = { side?: "buy" | "sell"; tab?: string; tif?: string };
/** A pick posted from the draft of `order`; `from`, once accepted, the rev drawn at its press and the one its edit was made on. */
type Picked = { n: number; order: string; shown: Shown; from?: string[] };

/** What the phone's commit came to: the act and account it sent, then the kernel's answer (`intent` the order's id, an
 *  `approval` parked, `replaces` the order a Modify acted on), `unknown` with its words where none came; `answer` null
 *  while it is out. */
type Came = { act: string; row: NonNullable<ReturnType<typeof useBookAccount>>; answer: null | { intent: string | null; approval: boolean; replaces: string | null } | { unknown: string } };

/** A placed order's state as the answer says it, off its `orders` row: Sent until the row is read. */
function stateLine(row: Record<string, unknown> | undefined): string {
  if (!row) return "Sent";
  const one = orderOf(row);
  if (one.status === "filled") return one.fill === null ? one.word : `${one.word} · ${groupText(one.qty)} at ${groupText(one.fill)}`;
  return one.status === "rejected" && typeof row.why === "string" ? `${one.word} · ${row.why}` : one.word;
}

/** The ticket's body, floating, inside a `ticket` pane (`paneId` set), or the phone's sheet (`sheet`); yields to
 *  `LegTicket` (`useChainShown`) and a draft the DOM is placing at once. */
export function TicketBody({ chart, paneId, sheet = false }: { chart: string | null; paneId?: number; sheet?: boolean }) {
  useKeymap();
  const inPane = paneId !== undefined;
  const chain = useChainShown();
  const book = useBookAccount();
  const account = book?.id ?? null;
  const pick = useBookPick();
  const link = useNode<unknown>("link");
  const ticketRead = useNode<TicketRead>(account ? `trading/${account}/ticket` : null);
  const ticket = faced(ticketRead.data);
  const draftRead = useNode<DraftNode | null>(account ? `trading/${account}/draft` : null);
  const draft = draftRead.data ?? null;
  const opens = useOpensTicket(draft ? `${draft.symbol}|${draft.replaces ?? ""}` : null);
  const capability = useNode<Capability>(account ? `trading/${account}/capability` : null).data;
  const money = useNode<{ money?: { buying_power: string | null; equity: string | null } | null }>(account ? `trading/${account}/account` : null).data?.money;
  const works = useNode<unknown>(account && draft?.replaces ? `trading/${account}/orders?working=1` : null).data;
  const working = orderList(works);
  const stage = useStage();
  const stageFailure = useStageFailure();
  const cls = ticket ? classWord(ticket.class) : null;
  // The focused chart's bars, when it charts the draft's symbol: their decimals.
  const charted = useNode<{ symbol: string | null }>(chart ? `${chart}/view` : null).data?.symbol ?? null;
  const bars = useChartBars(chart && draft && charted === draft.symbol ? chart : null).data;
  const spread = (draft?.legs?.length ?? 0) > 0;
  const quote = useQuote(draft?.symbol ?? "", draft !== null && cls !== null && !spread);
  const sides = sidesOf(quote);
  const zone = useDisplayTz();
  // A lone option's chain row: its strike alone on its underlying's `chains` stream, as the chain asks it.
  const contract = draft && !spread ? occOption(textOf(draft.symbol))?.instrument : undefined;
  const option = contract && "Option" in contract ? contract.Option : null;
  const chained = useTicks("chains", option ? (ticket?.instrument?.underlying ?? null) : null, option ? { expiry: option.expiry, strike_min: option.strike, strike_max: option.strike } : {});
  const optionRow = option ? ((chained.rows as ChainRow[]).find((row) => row.contract === textOf(draft!.symbol)) ?? {}) : null;

  const [said, say] = useSaid();
  // The commit (the window's Buy or Sell, the phone's review) is refused while the link is down or stale: nothing is queued.
  const down = useRefused("Orders");
  const halted = useHalted(account);
  // The fields whose text the draft does not hold: while any does, nothing is sent and no size or cost is named.
  const [open, setOpen] = useState<string[]>([]);
  const [placing, setPlacing] = useState(false);
  // Two taps inside one render both read `placing` false: the second's `finally` would clear the first's.
  const placingNow = useRef(false);
  /** Whether the press under way began on Buy enabled: one begun on it held frees it by leaving the field, its terms unseen. */
  const pressed = useRef(false);
  /** A place refused for legs only Taji would hold, until its confirm is answered. */
  const [heldAsk, setHeldAsk] = useState<HeldAsk | null>(null);
  const heldGo = useConfirmGo(true);
  // The phone's sheet: the ticket or its review, the height it was dragged to, what the commit came to, and whether Back
  // or Close shut it (with the commit out, its answer is then the note; else until the draft's clear lands).
  const [step, setStep] = useState<"ticket" | "review">("ticket");
  const [height, setHeight] = useState<Height>("half");
  const [came, setCame] = useState<Came | null>(null);
  const [away, setAway] = useState(false);
  const awayNow = useRef(false);
  const leave = (gone: boolean) => {
    awayNow.current = gone;
    setAway(gone);
  };
  const [note, sayNote] = useSaid();
  const placed = useNode<unknown>(came?.answer && "intent" in came.answer && came.answer.intent ? `trading/${came.row.id}/orders` : null).data;
  // A Modify the venue replaces in place keeps the replaced order's id, and a re-place under a new id leaves it a
  // `successor`; the 202's minted id names a row only where the replaced order was cancelled and a new one placed.
  const rowOf = ({ intent, replaces }: { intent: string | null; replaces: string | null }) => {
    const rows = orderList(placed);
    const named = rows.find((row) => row.intent_id === intent);
    if (named || !replaces) return named;
    const old = rows.find((row) => row.intent_id === replaces || row.order_id === replaces);
    return (typeof old?.successor === "string" && rows.find((row) => row.intent_id === old.successor)) || old;
  };
  // The answer's Cancel order: its confirm up, its one post, and what the last cancel came to (`refused` null once accepted).
  const [asking, setAsking] = useState(false);
  const cancelGo = useConfirmGo(true);
  const [cancelled, setCancelled] = useState<{ key: string; refused: string | null } | null>(null);
  const [exitsOpen, setExitsOpen] = useState(true);
  const [extraOpen, setExtraOpen] = useState(true);
  const [exitUnits, setExitUnits] = useState<Record<"take" | "stop", ExitUnit>>({ take: "ticks", stop: "ticks" });
  /** An exit switched on where the kernel serves no default: on, unstaged, until a price is typed. */
  const [armed, setArmed] = useState<"take" | "stop" | null>(null);
  const [picks, setPicks] = useState<Picked[]>([]);
  const pickNo = useRef(0);

  const tif = ticket ? (AUCTION[ticket.order_type] ?? draft?.tif.toLowerCase() ?? "day") : "day";
  const pairs = ticket?.drops === null ? ticket.prices.pairs.length : 0;

  // Intelligent routing picked (the book chip's `all`): ask the router once per change of what it weighs, and restage where it answers.
  const weighs = draft && ticket ? weighsOf(draft, ticket) : null;
  const routedTo = useRouted(weighs);
  const asked = useRef<string | null>(null);
  // The rev the router's ask is out on, null once a place ran; `revNow` the ticket's rev as last drawn. An answer for a
  // draft placed or moved since restages nothing: its body is the window's copy of the draft the router weighed.
  const routing = useRef<string | null>(null);
  const revNow = useRef<string | null>(null);
  revNow.current = ticket?.rev ?? null;
  /** The rev this window's last edit made of the one then drawn: the next edit may come before that is drawn. */
  const edited = useRef<{ from: string; to: string } | null>(null);
  useEffect(() => {
    if (!weighs || !draft || !ticket || !account || stage === null || pick !== "all" || draft.replaces || spread || asked.current === weighs) return;
    asked.current = weighs;
    const kind = cls === null ? null : draftKind(draft, ticket.instrument?.trades_as, cls, AUCTION[ticket.order_type] ? "day" : tif, pairs > 0);
    if (kind === null) return;
    const rev = ticket.rev;
    routing.current = rev;
    void verb(`trading/orders/${cls}/route`, { kind, live: stage === "live" }).then((answer) => {
      const to = routerPick(answer);
      if (to === null || routing.current !== rev || revNow.current !== rev) return;
      routeBook(weighs, to, stage);
      if (to !== account) void restage(to);
    });
  }, [weighs, pick]);
  // A new order in the ticket starts at its first step, its last line gone.
  const order = `${draft?.symbol} ${draft?.replaces}`;
  const startedOn = useRef(order);
  useEffect(() => {
    if (startedOn.current === order) return;
    startedOn.current = order;
    say(null);
    setStep("ticket");
  }, [order]);
  const staged = !chain && opens && stage !== null && account !== null && ticket !== null && draft !== null;
  useOverlay(() => void verb(`trading/${account}/draft/clear`, {}), !sheet && staged);
  const sheetOpen = sheet && !away && (came !== null || staged);
  useEffect(() => {
    if (!staged && came === null && !placingNow.current) leave(false);
  }, [staged, came]);
  useEffect(() => {
    if (sheetOpen) return;
    setStep("ticket");
    setHeight("half");
  }, [sheetOpen]);
  // A Modify's row says in its own `answer` what the replace came to (REPRICED, UNRESOLVED, REFUSED), where its state still reads the old terms.
  const answerLine = (answer: NonNullable<Came["answer"]>) => {
    if ("unknown" in answer) return answer.unknown;
    if (answer.approval) return "Waiting for approval";
    const row = rowOf(answer);
    return (answer.replaces && typeof row?.answer === "string" && row.answer) || stateLine(row);
  };
  const placedRow = came?.answer && "intent" in came.answer ? rowOf(came.answer) : undefined;
  const placedOrder = placedRow ? orderOf(placedRow) : null;
  const cancelOf = placedOrder?.key === cancelled?.key ? cancelled : null;
  const cancelable = placedOrder?.status === "working" && placedOrder.cancelable && cancelOf?.refused !== null ? placedOrder : null;
  useEffect(() => {
    if (!note) return;
    const gone = setTimeout(() => sayNote(null), 4000);
    return () => clearTimeout(gone);
  }, [note]);
  /** The sheet's Close, Esc, outside tap and Back: the draft cleared as the window's ✕ does; with a commit out, only shut. */
  const shut = () => {
    if (placing || (came !== null && came.answer === null)) return leave(true);
    setCame(null);
    setAsking(false);
    if (!staged) return;
    leave(true);
    void draftPost(account, "draft/clear", {});
  };
  const cancelIt = async (o: Order) => {
    const answer = await send(cancelOrder(came!.row.id, o.key), { worded: true });
    setCancelled({ key: o.key, refused: answer.status !== 0 && answer.status < 300 ? null : sentenceOf(answer.body) });
    setAsking(false);
  };
  const confirm = asking && cancelable ? cancelConfirm(cancelable) : null;
  const answerTitle = confirm?.title ?? "Order";
  const answerBody =
    came &&
    (confirm && cancelable ? (
      <SheetConfirm eid="tk.cancel" keep={confirm.keep} act={confirm.act} tone={confirm.tone} onClose={() => setAsking(false)} onConfirm={() => cancelIt(cancelable)} go={cancelGo}>
        {confirm.lines.map((line) => (
          <div key={line} className="num">
            {line}
          </div>
        ))}
      </SheetConfirm>
    ) : (
      <Answer
        came={came}
        line={came.answer ? answerLine(came.answer) : "Sending…"}
        said={cancelOf?.refused ?? null}
        cancel={cancelable ? () => setAsking(true) : null}
        positions={
          came.answer && "intent" in came.answer
            ? () => {
                showTab("positions");
                shut();
              }
            : null
        }
        done={shut}
      />
    ));
  const noted = <Said as="p" className="tk-said" data-eid="tk.note" said={note} />;
  // In the sheet from the review on, so the answer's words are a change to a region already there.
  const result = (
    <Said as="p" className="said-unseen" data-eid="tk.answer.live">
      {came && `${came.answer ? answerLine(came.answer) : "Sending…"}. ${came.act}${cancelOf?.refused ? `. ${cancelOf.refused}` : ""}`}
    </Said>
  );
  const answered = (lines: ReactNode) => (
    <>
      <PhoneSheet open={sheetOpen} height="hug" onHeight={setHeight} onClose={shut} held={placing || cancelGo.busy} title={came ? titled(answerTitle, came.row.live) : answerTitle}>
        {result}
        {lines}
      </PhoneSheet>
      {noted}
    </>
  );

  if (chain) return null;
  if (!opens || stage === null || account === null || ticket === null || draft === null) {
    if (sheet) return answered(answerBody);
    if (!inPane) return null;
    const refused = stageFailure ?? [link, ticketRead, draftRead].find((one) => one.data === undefined && one.error !== null)?.error ?? null;
    const known = stage !== null && link.data !== undefined && (account === null || (ticketRead.data !== undefined && draftRead.data !== undefined));
    if (!refused && known && account !== null && charted !== null) return <Idle chart={chart!} symbol={charted} account={account} live={stage === "live"} />;
    return (
      <div className="ticket tk-none" data-eid="tk.none">
        {refused ? sentenceOf(refused instanceof Refused ? refused.body : refused.message) : known && <>No order staged. {keyLabel("ticket")} opens one on the chart's symbol.</>}
      </div>
    );
  }

  const post = (path: string, body: unknown, on = account) =>
    draftPost(on, path, body).then((answer) => {
      say(answer.status === 0 || answer.status >= 400 ? sentenceOf(answer.body) : null);
      return answer;
    });
  /** The patch on the draft as last read, `on` told the rev it is made on, its answer the caller's to say. */
  const draftEdit = async (patch: Record<string, unknown>, on?: (rev: string) => void) => {
    const from = revNow.current ?? ticket.rev;
    const answer = await editAfter(inflight, edited.current?.from === from ? edited.current.to : from, (rev) => (on?.(rev), draftPost(account, "draft/edit", { ...patch, rev })));
    const to = (answer.body as { rev?: string } | null)?.rev;
    if (answer.status < 400 && to) edited.current = { from, to };
    return answer;
  };
  const edit = (patch: Record<string, unknown>, on?: (rev: string) => void) =>
    draftEdit(patch, on).then((answer) => {
      say(answer.status === 0 || answer.status >= 400 ? sentenceOf(answer.body) : null);
      return answer;
    });
  /** A field's edit: its refusal is said beside the field. */
  const typed = (patch: Record<string, unknown>) => {
    say(null);
    return draftEdit(patch);
  };
  const fieldsOf: Fields = {
    rev: ticket.rev === draft.rev ? ticket.rev : null,
    set: (eid, on) => setOpen((now) => (now.includes(eid) === on ? now : on ? [...now, eid] : now.filter((one) => one !== eid))),
  };

  // Picked and not yet in the draft drawn: refused it is dropped, accepted it holds until both reads have left the rev drawn at the press and the one it was made on.
  const seat = `${account} ${order}`;
  const out = picks.filter((one) => one.order === seat && (one.from === undefined || one.from.includes(ticket.rev) || one.from.includes(draft.rev)));
  const picked: Shown = Object.assign({}, ...out.map((one) => one.shown));
  /** `edit`, its pick shown at the press. */
  const choose = (shown: Shown, patch: Record<string, unknown>) => {
    const n = ++pickNo.current;
    setPicks([...out, { n, order: seat, shown }]);
    const drawn = ticket.rev;
    let named = drawn;
    void edit(patch, (rev) => (named = rev)).then((answer) => {
      // An edit that changes no term keeps the rev: nothing more is to land.
      const moved = answer.status >= 200 && answer.status < 300 && revAfter(answer, named) !== named;
      setPicks((now) => now.flatMap((one) => (one.n !== n ? one : moved ? { ...one, from: [drawn, named] } : [])));
    });
  };

  const side = draft.side.toLowerCase() === "sell" ? "sell" : "buy";
  const market = ["market", "moo", "moc"].includes(ticket.order_type);
  const equity = cls === "equity";
  const crypto = cls === "crypto";

  /** The same draft staged again on `to`, the router's pick. */
  const restage = async (to: string) => {
    const body: Record<string, unknown> = {
      symbol: draft.symbol,
      ...(spread ? { legs: draft.legs } : { price: draft.price }),
      spot: draft.spot,
      side,
      ...(spread
        ? { exits: (draft.exits ?? []).map((p) => (p.take === null ? { stop: p.stop } : { take: p.take, stop: p.stop })) }
        : { pairs: draft.pairs.map((p) => (p.take === null ? { stop: p.stop } : { take: p.take, stop: p.stop })) }),
      tif: draft.tif.toUpperCase(),
      ...(equity ? { session: draft.session } : {}),
      live: stage === "live",
      ...(draft.risk_budget !== null ? { risk_budget: draft.risk_budget } : draft.notional !== null ? { notional: draft.notional } : { qty: draft.qty }),
      ...(draft.replaces ? { replaces: draft.replaces } : {}),
      ...(spread ? {} : { order_type: draft.order_type, trail: draft.trail, limit: draft.limit ?? null }),
      ...(draft.track ? { track: draft.track } : {}),
    };
    if (to !== account) await verb(`trading/${account}/draft/clear`, {});
    await inflight.track(post("draft/stage", body, to));
    if (to !== account) stageBook(to, stage);
  };

  /** The draft placed; `held`, a held ask's accept, names its revs and accepts the legs Taji would hold. */
  const place = async (held?: HeldAsk) => {
    if (placingNow.current) return null;
    placingNow.current = true;
    routing.current = null;
    setPlacing(true);
    try {
      const shown = held?.shown ?? ticket.rev;
      const drawn = held?.drawn ?? draft.rev;
      const answer = await sendDraft(account, shown, drawn, stage === "live", false, held !== undefined);
      const asked = heldOf(answer, shown, drawn);
      if (asked) setHeldAsk(asked);
      else if (answer === "unposted") say(UNPOSTED);
      else if (answer) say(answer.status === 0 || answer.status >= 400 ? sentenceOf(answer.body) : null);
      return answer;
    } finally {
      placingNow.current = false;
      setPlacing(false);
    }
  };

  // ── the instrument's grid ────────────────────────────────────────────────
  const { spec, digits, tick } = grid(ticket.instrument ?? bars?.instrument, bars ? (bars.rows ?? []) : null, draft.price, draft.spot, cls ?? "equity");
  const shown = (n: number) => fmtPrice(n, spec, Math.max(digits, decimalsOf(tick)));

  // ── what the row offers ─────────────────────────────────────────────────
  const orders = capability?.capabilities?.orders;
  const has = (word: string) => orders?.kinds?.includes(word) ?? true;
  const tabs = equity ? TABS.filter((t) => t.type === "limit" || has(t.type)) : TABS.slice(0, 3);
  const tab = picked.tab ?? TAB_OF[ticket.order_type] ?? ticket.order_type;
  const auction = AUCTION[ticket.order_type] ?? null;
  const shownTif = picked.tif ?? tif;
  const tifs = equity
    ? [
        ...["day", "gtc", "ioc", "fok"].filter((word) => orders?.tifs?.includes(word) ?? true),
        ...(tab === "limit" ? ["open", "close"].filter((at) => has(`lo${at[0]}`)) : []),
      ]
    : crypto
      ? ["gtc", "ioc"]
      : ["day", "gtc"];

  const chooseTab = (type: string) => {
    if (type === tab) return;
    if (type === "trailing_stop") return choose({ tab: type }, { order_type: type, trail: draft.trail ?? { percent: "1" } });
    // A market order named no price, so its limit starts at the last tracking choice.
    choose({ tab: type }, { order_type: type, ...(type === "limit" && tab === "market" ? trackTerms() : {}) });
  };
  const chooseTif = (word: string) => {
    if (word === "open" || word === "close") return choose({ tif: word }, { order_type: `lo${word[0]}` });
    choose({ tif: word }, { tif: word.toUpperCase(), ...(shownTif === "open" || shownTif === "close" ? { order_type: "limit" } : {}) });
  };

  /** A side flipped: the kernel's edit, which mirrors the exits and a stop limit's limit about the price. */
  const flip = (to: "buy" | "sell") => {
    if (to === (picked.side ?? side) || spread) return;
    choose({ side: to }, { side: to });
  };

  // ── the quantity, in the unit the label's menu picks ─────────────────────
  const unitWord = crypto ? "Units" : equity ? "Shares" : spread ? "Combos" : "Contracts";
  const unit = draft.risk_budget !== null ? "risk" : draft.notional !== null ? "usd" : "qty";
  const cost = ticket.stats.find((s) => s.label === "Cost" || s.label === "Notional")?.value ?? null;
  const dollars = (text: string | null) => (text === null ? null : text.replace(/[$,]/g, ""));
  const riskNow = dollars(ticket.stats.find((s) => s.label === "Risk to stop")?.value ?? null);
  const unitOptions: { id: string; word: string }[] = [
    { id: "qty", word: unitWord },
    ...(crypto ? [{ id: "usd", word: "USD" }] : []),
    ...(pairs > 0 && !spread ? [{ id: "risk", word: "Risk USD" }] : []),
  ];
  const chooseUnit = (id: string) => {
    if (id === unit) return;
    if (id === "qty") return void edit({ qty: draft.qty, risk_budget: null, notional: null });
    if (id === "usd" && cost) return void edit({ notional: dollars(cost) });
    if (id === "risk") return void edit({ risk_budget: riskNow ?? "100" });
  };
  const qtyText = unit === "risk" ? (draft.risk_budget ?? "") : unit === "usd" ? (draft.notional ?? "") : draft.qty;
  const commitQty = (text: string) =>
    typed(unit === "risk" ? { risk_budget: text } : unit === "usd" ? { notional: text } : { qty: text, ...(draft.risk_budget !== null ? { risk_budget: null } : {}) });
  const lotText = crypto ? `${units(draft.qty)} ${textOf(draft.symbol).split("/")[0]}` : `${groupText(draft.qty)} ${unitWord.toLowerCase()}`;
  const usd = (text: string | null) => (text === null ? null : `${text.replace("$", "")} USD`);
  const perTick = ticket.stats.find((s) => s.label === "Tick")?.value ?? null;
  const settled = open.length === 0;
  const beside = !settled ? DASH : unit === "qty" ? usd(cost) : lotText;
  const buying = Number(money?.buying_power ?? NaN);

  // ── exits ───────────────────────────────────────────────────────────────
  const held = heldOff(ticket.controls, draft.session);
  const pair = draft.pairs[0] ?? null;
  const ladder = draft.pairs.length > 1;
  const slOn = pair !== null;
  const tpOn = pair?.take != null;
  /** The first pair's exits' distances, the kernel's (`prices.pairs[].take_by`, `stop_by`). */
  const served = { take: ticket.prices.pairs[0]?.take_by ?? null, stop: ticket.prices.pairs[0]?.stop_by ?? null };
  /** Where a switched-on exit starts, the kernel's; null where it knows no tick, so the exit waits for a typed price. */
  const start = ticket.prices.defaults;
  const legAt = (leg: "take" | "stop") => (leg === "take" ? pair?.take : pair?.stop) ?? start?.[leg] ?? "";
  const setPair = (take: string | null, stop: string | null, by = edit) =>
    by({ pairs: stop === null ? null : [{ ...(take === null ? {} : { take }), stop }], ...(stop === null ? { risk_budget: null } : {}) });
  const switchLeg = (leg: "take" | "stop", on: boolean) => {
    setArmed(on && start === null ? leg : null);
    if (!on) return void setPair(null, leg === "stop" ? null : pair!.stop);
    if (start === null) return;
    if (leg === "take") return void setPair(start.take, pair!.stop);
    // The "SL enables quantity in risk": the size turns to the dollars the stop risks.
    const usd = start.stop_by.usd;
    const risk = slRiskHeld() && !spread && usd !== null ? { risk_budget: usd } : {};
    void edit({ pairs: [{ stop: start.stop }], ...risk });
  };
  const legPrice = (leg: "take" | "stop", text: string) => {
    setArmed(null);
    return setPair(leg === "take" ? text : (pair?.take ?? null), leg === "stop" ? text : pair!.stop, typed);
  };
  // A distance is the kernel's `{unit, value}` off the anchor: it prices the exit in whole ticks, or refuses and the
  // field says why.
  const legDistance = (leg: "take" | "stop", text: string) => {
    const at = { unit: BY[exitUnits[leg]], value: text };
    return typed({ pairs: [leg === "take" ? { take: at, stop: pair!.stop } : { ...(pair?.take == null ? {} : { take: pair.take }), stop: at }] });
  };

  // ── the head and the button ──────────────────────────────────────────────
  const name = symbolName(ticket, draft);
  const modifying = draft.replaces ? (working.find((row) => row.intent_id === draft.replaces || row.order_id === draft.replaces) ?? null) : null;
  const was = modifying ? orderRow(modifying) : null;
  // A market order rests at no price.
  const wasAt = was && was.price !== DASH ? ` @ ${was.price}` : "";
  const priced = !["market", "moo", "moc", "trailing_stop"].includes(ticket.order_type);
  const line = spread
    ? (ticket.send.split(" — ")[1] ?? ticket.send)
    : placeLine(crypto ? units(draft.qty) : groupText(draft.qty), name, priced ? groupText(draft.price) : null, ticket.order_type, draft.limit ? groupText(draft.limit) : null);
  // Filled or cancelled since the Modify opened: the kernel refuses its place.
  const gone = draft.replaces !== undefined && draft.replaces !== null && works !== undefined && modifying === null && !placing;
  const sendable = ticket.can_send && settled && out.length === 0 && halted === null && !gone;
  const blocked = heldReason(ticket) ?? (gone ? GONE : null);
  const why = said?.text ?? blocked;
  /** Where the order goes, under the Buy and Sell halves (or a modify's or spread's head): the account `place` sends to,
   *  or Intelligent routing only while the draft sits where the router answered for it (never a modify or a spread,
   *  which the router is not asked for). */
  const routed = pick === "all" && !draft.replaces && !spread && routedTo === account;
  const to = <OrderTo row={book} live={stage === "live"} routing={routed} eid="trade.ticket.to" />;

  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (trackKey(event, ticket.controls?.track ?? [], edit)) return;
    const target = event.target as HTMLElement;
    if (event.key === "Escape" && target.tagName !== "INPUT" && !sheet) {
      event.preventDefault();
      return void post("draft/clear", {});
    }
    if (event.key !== "Enter" || ["BUTTON", "INPUT", "A"].includes(target.tagName) || target.getAttribute("role")?.startsWith("menu")) return;
    event.preventDefault();
    if (!sendable || (!sheet && down.refused)) return;
    if (sheet) setStep("review");
    else void place();
  };

  // The mark follows the symbol in the head (on the phone, beside the sheet's title), its tip reached there.
  const source = <SourceMark eid="tk.source" product="quotes" item={draft.symbol} by={[quote.provider]} delay={quote.delayed ? (quote.delay ?? { provider: null, delay_s: null }) : null} />;
  const body = (
    <>
      {!sheet && <div className="tk-head" data-eid="tk.head" data-drag={inPane ? undefined : ""}>
        <Logo symbol={textOf(draft.symbol)} cls={cls ?? "equity"} size={18} />
        <span className="tk-sym" data-eid="tk.symbol" data-tip={name}>
          {draft.replaces ? (was ? `${name} · ${sentence(was.side.toLowerCase())} ${was.qty}${wasAt}` : `Modify ${name}`) : name}
        </span>
        {source}
        <TicketMore chart={chart} />
        <button type="button" className="tk-ic" data-eid="tk.close" aria-label={inPane ? "Discard order" : "Close"} data-tip={inPane ? "Discard order" : "Close"} onClick={() => void post("draft/clear", {})}>
          <X size={16} strokeWidth={1.75} aria-hidden />
        </button>
      </div>}
      <div className="tk-body">
        {draft.replaces ? (
          <div className="tk-mod" data-eid="tk.modify" data-replaces={draft.replaces}>
            <span className="tk-mod-s num">
              {was ? `${sentence(was.side.toLowerCase())} ${sentence(was.type.toLowerCase())} ${was.qty}${wasAt}` : `${sentence(side)} ${line}`}
            </span>
          </div>
        ) : spread ? (
          <div className="tk-spread" data-eid="tk.legs">
            <span className="tk-mod-s num">
              Spread · {draft.net && netWords(draft.net)} · {groupText(draft.qty)} {Number(draft.qty) === 1 ? "combo" : "combos"}
            </span>
            {draft.legs!.map((leg, i) => (
              <Stats
                key={i}
                item={leg.instrument}
                fmt={shown}
                mark={null}
                option={leg.instrument.startsWith("option:") ? greeksOf(ticket.preview, textOf(leg.instrument)) : null}
                eid="tk.leg"
                leg
                summary={
                  <>
                    <span className="tk-leg num">
                      {leg.side === "Buy" ? "+" : "−"}
                      {leg.ratio} {named(textOf(leg.instrument), OPTION) ?? textOf(leg.instrument)}
                      {leg.effect && ` to ${leg.effect.toLowerCase()}`}
                    </span>
                    <BookStrip item={leg.instrument} fmt={shown} one eid="tk.leg.book" />
                  </>
                }
              />
            ))}
            {ticket.preview && !("error" in ticket.preview) && (() => {
              const facts = factLines(ticket.preview.greeks ?? null);
              return (
                facts && (
                  <span className="tk-facts num" data-eid="tk.facts">
                    {facts.leg.map((one, i) => (
                      <Fact key={i} name={legName(draft.legs![i]!)} line={one} odds={facts.odds[i]} />
                    ))}
                    <Fact name="Net" line={facts.net} net />
                    <span className="tk-by">
                      <Term label="by">{facts.by}</Term>
                    </span>
                  </span>
                )
              );
            })()}
            <span className="tk-lines num" data-eid="tk.preview">
              {ticket.preview && "error" in ticket.preview
                ? ticket.preview.error
                : ticket.preview
                  ? previewLines(ticket.preview).map((one, i) => <span key={i}>{one}</span>)
                  : "Pricing the spread"}
            </span>
          </div>
        ) : (
          <>
            <div className="tk-sides" data-eid="tk.sides">
              {(["sell", "buy"] as const).map((one) => {
                const px = sides[one];
                return (
                  <button
                    key={one}
                    type="button"
                    className={`tk-side ${one}`}
                    data-eid={`tk.side.${one}`}
                    aria-pressed={(picked.side ?? side) === one}
                    onClick={() => flip(one)}
                  >
                    <span className="w">{one === "buy" ? "Buy" : "Sell"}</span>
                    {sides.last === null && (
                      <span className="px num" data-off={quoteOff(quote) || undefined} data-tip={quoteAt(quote, zone)}>
                        {px === null ? "—" : shown(px)}
                      </span>
                    )}
                  </button>
                );
              })}
              {sides.last !== null && (
                <span className="tk-spread-chip num" data-eid="tk.last">
                  Last {shown(sides.last)}
                </span>
              )}
            </div>
            <BookStrip item={draft.symbol} fmt={shown} spread={ticket.spread == null ? null : shown(Number(ticket.spread))} eid="tk.book" />
            <Stats item={draft.symbol} fmt={shown} mark={ticket.quote?.mid ?? null} option={optionRow} summary="Stats" eid="tk.stats" />
            {to}
            <Tabs.Root className="tk-kinds" value={tab} onValueChange={(next: string) => chooseTab(next)}>
              <Tabs.List className="tk-tabs" aria-label="Order type" data-eid="tk.tabs">
                {tabs.map((t) => (
                  <Tabs.Tab key={t.type} value={t.type} className="tk-tab" data-eid={`tk.tab.${t.type}`}>
                    {t.word}
                  </Tabs.Tab>
                ))}
              </Tabs.List>
            </Tabs.Root>
          </>
        )}
        {(draft.replaces || spread) && to}

        {!spread && priced && (
          <div className="tk-row">
            <label className="tk-label" htmlFor="tk.price">
              {draft.limit != null ? "Stop price" : "Price"}
            </label>
            <Field
              fields={fieldsOf}
              eid="tk.price"
              value={draft.price}
              commit={(text) => typed({ price: text })}
              restore={draft.track ? () => typed({ track: draft.track }) : undefined}
              track={ticket.track ? (ticket.track.held === null ? "follows" : "held") : undefined}
              after={<span className="tk-ann num">{ticket.price_against ?? ""}</span>}
            />
          </div>
        )}
        <Track chips={ticket.controls?.track ?? []} held={ticket.track?.held ?? null} edit={edit} eid="tk.track" />
        {!spread && draft.limit != null && (
          <div className="tk-row">
            <label className="tk-label" htmlFor="tk.limit">
              Limit price
            </label>
            <Field
              fields={fieldsOf}
              eid="tk.limit"
              value={draft.limit}
              commit={(text) => typed({ limit: text })}
              after={<span className="tk-ann num">{ticket.limit_against ?? ""}</span>}
            />
          </div>
        )}
        {ticket.order_type === "trailing_stop" && draft.trail && (
          <div className="tk-row">
            <label className="tk-label" htmlFor="tk.trail">
              Trail
            </label>
            <Field
              fields={fieldsOf}
              eid="tk.trail"
              value={"amount" in draft.trail ? draft.trail.amount : draft.trail.percent}
              commit={(text) => typed({ order_type: "trailing_stop", trail: { ["amount" in draft.trail! ? "amount" : "percent"]: text } })}
              after={
                <Choice
                  eid="tk.trail.unit"
                  label="Trail unit"
                  value={"amount" in draft.trail ? "amount" : "percent"}
                  options={[
                    { id: "amount", word: "USD" },
                    { id: "percent", word: "%" },
                  ]}
                  choose={(id) => {
                    const by = "amount" in draft.trail! ? draft.trail!.amount : draft.trail!.percent;
                    void edit({ order_type: "trailing_stop", trail: { [id]: by } });
                  }}
                />
              }
            />
          </div>
        )}

        <div className="tk-row">
          {unitOptions.length > 1 ? (
            <Choice eid="tk.unit" label="Quantity unit" value={unit} options={unitOptions} choose={chooseUnit} plain />
          ) : (
            <label className="tk-label" htmlFor="tk.qty">
              {unitWord}
            </label>
          )}
          <Field
            fields={fieldsOf}
            eid="tk.qty"
            label={unitOptions.length > 1 ? (unitOptions.find((one) => one.id === unit)?.word ?? unitWord) : undefined}
            value={qtyText}
            commit={commitQty}
            after={
              <>
                {crypto && unit !== "risk" && (
                  <button type="button" className="tk-swap" data-eid="tk.swap" aria-label="Swap units" data-tip="Swap units" onClick={() => chooseUnit(unit === "usd" ? "qty" : "usd")}>
                    <ArrowLeftRight size={16} strokeWidth={1.75} aria-hidden />
                  </button>
                )}
                {beside && <span className="tk-beside num" data-eid="tk.beside">{beside}</span>}
              </>
            }
          />
          {!spread && unit === "qty" && ticket.prices.funds_pct != null && (
            <Slider pct={Math.min(100, Math.round(Number(ticket.prices.funds_pct)))} commit={(pct) => void edit({ funds_pct: String(pct) })} />
          )}
        </div>

        <div className="tk-info" data-eid="tk.info">
          {cost && <Info k="Trade value" v={settled ? usd(cost)! : DASH} />}
          {Number.isFinite(buying) && <Info k="Available funds" v={`${groupText(buying.toFixed(2))} USD`} />}
          {perTick && <Info k="Tick value" v={usd(perTick)!} />}
        </div>

        <section className="tk-sec" data-eid="tk.exits">
          <button type="button" className="tk-sec-h" aria-expanded={exitsOpen} onClick={() => setExitsOpen(!exitsOpen)}>
            Exits
            {exitsOpen ? <ChevronUp size={16} strokeWidth={1.75} aria-hidden /> : <ChevronDown size={16} strokeWidth={1.75} aria-hidden />}
          </button>
          {exitsOpen &&
            (spread
              ? (["take", "stop"] as const).map((leg) => {
                  const exit = draft.exits?.[0];
                  const held = { stop: exit?.stop ?? "", take: exit?.take ?? "" };
                  const off = (draft.exits?.length ?? 0) > 1 || (leg === "take" && !exit);
                  return (
                    <div key={leg} className="tk-exit" data-eid={`tk.exit.${leg}`}>
                      <label className="tk-label" htmlFor={`tk.exit.${leg}.price`}>
                        {leg === "take" ? "Take profit price" : "Stop loss price"}
                      </label>
                      <Field
                        fields={fieldsOf}
                        eid={`tk.exit.${leg}.price`}
                        value={held[leg]}
                        disabled={off}
                        placeholder={leg === "take" && !exit ? "Stop loss first" : "None"}
                        clears
                        commit={(text) => {
                          const next = { ...held, [leg]: text };
                          return typed({ exits: next.stop === "" ? null : [{ stop: next.stop, ...(next.take === "" ? {} : { take: next.take }) }] });
                        }}
                      />
                    </div>
                  );
                })
              : (["take", "stop"] as const).map((leg) => {
                  const staged = leg === "take" ? tpOn : slOn;
                  const on = staged || (armed === leg && start === null);
                  // A take rides a stop: the kernel holds no exit without one.
                  const locked = ladder || (leg === "take" && !slOn) || (held.exits !== null && !on);
                  const at = legAt(leg);
                  return (
                    <div key={leg} className="tk-exit" data-eid={`tk.exit.${leg}`} data-on={on}>
                      <div className="tk-exit-h">
                        <label className="tk-label" htmlFor={`tk.exit.${leg}.price`}>
                          {leg === "take" ? "Take profit price" : "Stop loss price"}
                        </label>
                        <Switch
                          eid={`tk.exit.${leg}.on`}
                          label={leg === "take" ? "Take profit" : "Stop loss"}
                          on={on}
                          disabled={locked}
                          why={ladder ? `${draft.pairs.length} exits` : held.exits !== null && !on ? sentenceOf(held.exits) : locked ? "Stop loss first" : undefined}
                          change={(now) => switchLeg(leg, now)}
                        />
                      </div>
                      <div className="tk-exit-f">
                        <Field fields={fieldsOf} eid={`tk.exit.${leg}.price`} value={at} disabled={!on || ladder} commit={(text) => legPrice(leg, text)} />
                        <Field
                          fields={fieldsOf}
                          eid={`tk.exit.${leg}.distance`}
                          label={leg === "take" ? "Take profit distance" : "Stop loss distance"}
                          value={((on ? served[leg] : ticket.prices.defaults?.[leg === "take" ? "take_by" : "stop_by"]) ?? null)?.[BY[exitUnits[leg]]] ?? ""}
                          disabled={!staged || ladder || (exitUnits[leg] === "balance" && !money?.equity)}
                          commit={(text) => legDistance(leg, text)}
                          after={<ExitUnitPick leg={leg} value={exitUnits[leg]} choose={(unit) => setExitUnits({ ...exitUnits, [leg]: unit })} />}
                          narrow
                        />
                      </div>
                    </div>
                  );
                }))}
          {exitsOpen && !spread && tpOn && slOn && (
            <div className="tk-rr num" data-eid="tk.rr">
              <span>Risk/reward ratio</span>
              <span>{ticket.prices.pairs[0]?.reward_risk ?? "—"}</span>
            </div>
          )}
        </section>

        {(!market || equity) && (
          <section className="tk-sec" data-eid="tk.extra">
            <button type="button" className="tk-sec-h" aria-expanded={extraOpen} onClick={() => setExtraOpen(!extraOpen)}>
              Extra settings
              {extraOpen ? <ChevronUp size={16} strokeWidth={1.75} aria-hidden /> : <ChevronDown size={16} strokeWidth={1.75} aria-hidden />}
            </button>
            {extraOpen && !market && (
              <div className="tk-row">
                <span className="tk-label">Time in force</span>
                <Choice eid="tk.tif" label="Time in force" value={shownTif} options={tifs.map((id) => ({ id, word: TIF_WORD[id] ?? id }))} choose={chooseTif} wide />
              </div>
            )}
            {extraOpen && equity && !auction && (
              <label className="tk-checkrow" data-eid="tk.rth" data-disabled={held.rth !== null || undefined} data-tip={held.rth === null ? undefined : sentenceOf(held.rth)}>
                <input
                  type="checkbox"
                  checked={draft.session !== "regular"}
                  disabled={held.rth !== null}
                  onChange={(event) => void edit({ session: outsideRth(ticket.controls, event.target.checked) })}
                />
                Fill order outside RTH
              </label>
            )}
          </section>
        )}
      </div>
      <div className="tk-foot">
        <Halted account={account} />
        <Said
          as="div"
          className="tk-note"
          data-eid="tk.said"
          data-tone={why ? "bad" : ticket.notice ? "warn" : undefined}
          said={said}
        >
          {blocked ?? ticket.notice}
        </Said>

        {sheet ? (
          <Act className="tk-review" eid="tk.review" disabled={!sendable} onClick={() => setStep("review")}>
            Review
          </Act>
        ) : (
          <>
            {down.line}
            <button
              type="button"
              className={`tk-place ${side}`}
              data-eid="tk.place"
              disabled={placing || !sendable || down.refused}
              {...down.describe}
              onPointerDown={(event) => void (pressed.current = !event.currentTarget.disabled)}
              onClick={(event) => {
                const began = pressed.current || event.detail === 0;
                pressed.current = false;
                if (began) void place();
              }}
            >
              {draft.replaces ? (
                <span className="w">Confirm</span>
              ) : (
                <>
                  <span className="w">{side === "buy" ? "Buy" : "Sell"}</span>
                  <span className="l num">{settled ? line : DASH}</span>
                </>
              )}
            </button>
          </>
        )}
      </div>
      {!sheet && heldAsk && (
        <HeldConfirm
          eid="tk.confirm.held"
          line={line}
          why={heldAsk.why}
          act={side === "buy" ? "Buy" : "Sell"}
          tone={side}
          onClose={() => setHeldAsk(null)}
          onConfirm={async () => {
            setHeldAsk(null);
            await place(heldAsk);
          }}
        />
      )}
    </>
  );

  if (sheet) {
    const Side = side === "buy" ? "Buy" : "Sell";
    // The whole act, as the review and its answer name it; the commit names the side, size and symbol.
    const act = draft.replaces ? `Modify · ${Side} ${line}` : `${Side} ${line}`;
    const commitWord = `${draft.replaces ? "Modify · " : ""}${Side} ${crypto ? units(draft.qty) : groupText(draft.qty)} ${name}`;
    const commit = async (held?: HeldAsk) => {
      if (placing || came !== null || down.refused) return;
      setCame({ act, row: book!, answer: null });
      const answer = await place(held);
      if (answer === null) return;
      // Refused for legs Taji would hold: the review asks in place.
      if (answer !== "unposted" && heldWhy(answer) !== null) return void setCame(null);
      // Refused before anything left (a step-up not given, a stale draft, a field not posted): nothing was sent.
      const refused = answer === "unposted" ? UNPOSTED : answer.status >= 400 ? sentenceOf(answer.body) : null;
      const body = (answer === "unposted" ? {} : (answer.body ?? {})) as { intent_id?: unknown; approval?: unknown };
      const settled = answer !== "unposted" && answer.status === 0 ? { unknown: sentenceOf(answer.body) } : { intent: typeof body.intent_id === "string" ? body.intent_id : null, approval: typeof body.approval === "string", replaces: draft.replaces ?? null };
      // Shut while it was out: a refusal is the toast stack's, kept until ✕ (the ticket may be gone before a note would
      // be read); any other answer the note over the pane's foot. A draft refused goes as Close's would.
      if (awayNow.current) {
        if (refused !== null) refuse({ account, line: act, words: refused });
        else sayNote(`${answerLine(settled)} · ${act}`);
        setCame(null);
        leave(false);
        if (refused !== null) void draftPost(account, "draft/clear", {});
        return;
      }
      // The review again, its note saying why.
      setCame(refused === null ? { act, row: book!, answer: settled } : null);
    };
    const reviewing = step === "review" || came !== null;
    const to = short(book!);
    const sendsTo = `${to.name} ${book!.live ? "Live" : "Paper"}${to.tail ? ` ${to.tail}` : ""}`;
    const costWord = side === "sell" ? "Estimated proceeds" : "Estimated cost";
    const preview = ticket.preview && !("error" in ticket.preview) ? previewLines(ticket.preview) : [];
    return (
      <>
        <PhoneSheet
          open={sheetOpen}
          height={came?.answer ? "hug" : reviewing ? "half" : height}
          onHeight={setHeight}
          onClose={shut}
          held={placing || cancelGo.busy}
          title={came?.answer ? titled(answerTitle, came.row.live) : titled(reviewing ? (draft.replaces ? "Modify order" : "Review order") : draft.replaces ? `Modify ${name}` : `${Side} ${name}`, book!.live)}
          head={source}
        >
          {result}
          {came?.answer ? (
            answerBody
          ) : heldAsk ? (
            <HeldConfirm
              eid="tk.confirm.held"
              line={act}
              why={heldAsk.why}
              act={commitWord}
              tone={side}
              onClose={() => setHeldAsk(null)}
              onConfirm={() => {
                setHeldAsk(null);
                return commit(heldAsk);
              }}
              go={heldGo}
            />
          ) : reviewing ? (
            <div className="ticket tk-sheet" data-eid="tk.review.sheet" data-side={side}>
              <div className="tk-body">
                <div className="tk-sum" data-eid="tk.review.summary">
                  <b className="num">{act}</b>
                  {book && <AccountAt row={book} eid="tk.review.account" />}
                </div>
                <dl className="tk-figs num" data-eid="tk.review.figures">
                  {cost && (
                    <>
                      <dt>{costWord}</dt>
                      <dd>{cost}</dd>
                    </>
                  )}
                </dl>
                {preview.length > 0 && (
                  <span className="tk-lines num" data-eid="tk.review.preview">
                    {preview.map((one, i) => (
                      <span key={i}>{one}</span>
                    ))}
                  </span>
                )}
              </div>
              <div className="tk-foot">
                <Halted account={account} />
                <Said as="div" className="tk-note" data-eid="tk.said" data-tone={why ? "bad" : ticket.notice ? "warn" : undefined} said={said}>
                  {blocked ?? ticket.notice}
                </Said>
                {down.line}
                <Act variant={side === "buy" ? "prominent" : "danger"} className="tk-commit" data-commit eid="tk.review.commit" disabled={placing || came !== null || !sendable || down.refused} {...down.describe} onClick={() => void commit()}>
                  <span>{placing ? "Sending…" : commitWord}</span>
                  <small data-eid="tk.review.commit.account">{sendsTo}</small>
                </Act>
                <Act eid="tk.review.edit" disabled={placing} onClick={() => setStep("ticket")}>
                  Edit
                </Act>
              </div>
            </div>
          ) : (
            <div className="ticket tk-sheet" data-eid="tk" data-side={side} onKeyDown={keys}>
              {body}
            </div>
          )}
        </PhoneSheet>
        {noted}
      </>
    );
  }

  return inPane ? (
    <div className="ticket" data-eid="tk" data-side={side} onKeyDown={keys}>
      {body}
    </div>
  ) : (
    <Float className="ticket" corner="--r-glass-dialog" drag data-eid="tk" data-side={side} role="dialog" aria-label="Order ticket" onKeyDown={keys}>
      {body}
    </Float>
  );
}

/** A phone sheet's title: its words, then the stage of the row it acts on. */
const titled = (words: string, live: boolean) => (
  <>
    <span>{words}</span>
    <StageTag live={live} />
  </>
);

/** What the phone's commit came to, in its sheet: the order's state, the act, the account, a cancel's refusal; Cancel
 *  order while it works, View positions once placed or parked, and Done. */
function Answer({ came, line, said, cancel, positions, done }: { came: Came; line: string; said: string | null; cancel: (() => void) | null; positions: (() => void) | null; done: () => void }) {
  return (
    <div className="ticket tk-sheet" data-eid="tk.answer">
      <div className="tk-body">
        <div className="tk-sum">
          <b data-eid="tk.answer.state">{line}</b>
          <span className="num">{came.act}</span>
          <AccountAt row={came.row} eid="tk.answer.account" />
          {said && (
            <span className="tk-note" data-eid="tk.answer.said" data-tone="bad">
              {said}
            </span>
          )}
        </div>
      </div>
      <div className="tk-foot">
        {cancel && (
          <Act eid="tk.answer.cancel" onClick={cancel}>
            Cancel order
          </Act>
        )}
        {positions && (
          <Act eid="tk.answer.positions" onClick={positions}>
            View positions
          </Act>
        )}
        <Act eid="tk.answer.done" disabled={came.answer === null} onClick={done}>
          Done
        </Act>
      </div>
    </div>
  );
}

function Info({ k, v }: { k: string; v: string }) {
  const [figure, unit] = v.endsWith(" USD") ? [v.slice(0, -4), "USD"] : [v, null];
  return (
    <span className="tk-info-r">
      <span className="k">{k}</span>
      <span className="v num">
        {figure}
        {unit && <small> {unit}</small>}
      </span>
    </span>
  );
}

/** The 38×20 switch. */
function Switch({ eid, label, on, disabled, why, change }: { eid: string; label: string; on: boolean; disabled?: boolean; why?: string; change(on: boolean): void }) {
  return (
    <button
      type="button"
      role="switch"
      className="tk-switch"
      data-eid={eid}
      aria-label={label}
      aria-checked={on}
      disabled={disabled}
      data-tip={why}
      onClick={() => change(!on)}
    >
      <i />
    </button>
  );
}

/** The percent of the funds the order spends, the kernel's; a release posts the percent it asks. */
function Slider({ pct, commit }: { pct: number; commit(pct: number): void }) {
  const [held, setHeld] = useState<number | null>(null);
  const shown = held ?? pct;
  const done = () => {
    if (held !== null) commit(held);
    setHeld(null);
  };
  return (
    <div className="tk-slider" data-eid="tk.slider">
      <input
        type="range"
        min={0}
        max={100}
        step={1}
        value={shown}
        aria-label="Share of available funds"
        aria-valuetext={`${shown}%`}
        style={{ "--pct": `${shown}%` } as CSSProperties}
        onChange={(event) => setHeld(Number(event.target.value))}
        onPointerUp={done}
        onKeyUp={done}
      />
      <span className="num">{shown}%</span>
    </div>
  );
}

/** The ticket's `Dropdown` in its three places: a field-sized box (`wide`), the quantity's label (`plain`), or the box inside a field. */
function Choice({
  eid,
  label,
  value,
  options,
  choose,
  wide,
  plain,
}: {
  eid: string;
  label: string;
  value: string;
  options: { id: string; word: string }[];
  choose(id: string): void;
  wide?: boolean;
  plain?: boolean;
}) {
  return (
    <Dropdown
      className={wide ? "tk-dd wide" : plain ? "tk-dd plain" : "tk-dd"}
      eid={eid}
      listEid={`${eid}.menu`}
      label={label}
      value={value}
      face={options.find((one) => one.id === value)?.word ?? value}
      options={options.map((one) => ({ value: one.id, label: one.word }))}
      onValueChange={choose}
    />
  );
}

/** The exit type menu, its words and tips (`s-bottom/capture`), for the second field: Price is the first field's. A
 *  stop's money rows say Risk where a take's say Reward */
const EXIT_UNITS: { id: ExitUnit; word: (leg: "take" | "stop") => string; ann: string; tip: (leg: "take" | "stop") => string }[] = [
  { id: "ticks", word: () => "Ticks", ann: "ticks", tip: () => "Exit price is equal to the number of ticks from the main order price" },
  { id: "pct", word: () => "% price", ann: "%", tip: () => "Exit price is calculated as a percentage of the main order price" },
  {
    id: "usd",
    word: (leg) => (leg === "take" ? "Reward USD" : "Risk USD"),
    ann: "USD",
    tip: (leg) => (leg === "take" ? "Cash amount you will gain if the take profit is executed" : "Cash amount you will lose if the stop loss is executed"),
  },
  {
    id: "balance",
    word: (leg) => (leg === "take" ? "Reward % balance" : "Risk % balance"),
    ann: "% bal",
    tip: (leg) => (leg === "take" ? "Percentage of equity you will gain if the take profit is executed" : "Percentage of equity you will lose if the stop loss is executed"),
  },
];

function ExitUnitPick({ leg, value, choose }: { leg: "take" | "stop"; value: ExitUnit; choose(unit: ExitUnit): void }) {
  return (
    <Dropdown
      className="tk-dd tk-unit"
      eid={`tk.exit.${leg}.unit`}
      listEid={`tk.exit.${leg}.unit.menu`}
      label={`${leg === "take" ? "Take profit" : "Stop loss"} unit`}
      value={value}
      face={EXIT_UNITS.find((one) => one.id === value)!.ann}
      options={EXIT_UNITS.map((one) => ({ value: one.id, label: one.word(leg), tip: one.tip(leg) }))}
      onValueChange={choose}
    />
  );
}

const isBad = (raw: string) => raw !== "" && !(Number(raw) > 0);
/** One figure, however it is spelled: `185` is `185.00`. */
const same = (a: string, b: string) => a === b || (a !== "" && b !== "" && Number(a) === Number(b));
type Answered = { status: number; body: unknown };
/** The draft's rev where the ticket and draft reads agree, else null; `set` says whether a field's text is not yet what the draft holds. */
type Fields = { rev: string | null; set(eid: string, open: boolean): void };
/** A field's text while it is the user's. `from` the value typing began on; `left` once Enter or a blur ended it; `undo`
 *  once Esc put `from` back; `out` the text on the wire; `last` the last one answered: refused with `why`, or taken, the
 *  draft moving from rev `from` to `to`. */
type Held = { text: string; from: string; left: boolean; undo: boolean; back?: () => Promise<Answered>; out: string | null; last: { text: string; why: string | null; from: string | null; to: string | null } | null };

/**
 * The input box: the node's own value until the user types, then their text, posted as it is typed, one post at a time.
 * Until the draft holds that text the field is open, and a line under the box says why it stays so: no number above 0, a
 * refusal, or the price the draft rounded it to. Enter and leaving hand the box back to the node's value, but a text the
 * draft does not take stays to be fixed. Esc puts back the value typing began on (`restore` where that price followed
 * its quote). The box of a `track`ed price says whether it follows its quote or holds.
 */
function Field({
  fields: { rev, set },
  eid,
  label,
  value,
  commit,
  restore,
  disabled,
  placeholder,
  clears,
  after,
  narrow,
  track,
}: {
  fields: Fields;
  eid: string;
  label?: string;
  value: string;
  commit(text: string): Promise<Answered>;
  restore?: () => Promise<Answered>;
  disabled?: boolean;
  placeholder?: string;
  /** Emptying the field commits "", the field's own clear, on Enter or leaving. */
  clears?: boolean;
  after?: ReactNode;
  narrow?: boolean;
  track?: "follows" | "held";
}) {
  const whyId = useId();
  const [held, setHeld] = useState<Held | null>(null);
  const mine = useRef(held);
  const put = (next: Held | null) => {
    mine.current = next;
    setHeld(next);
  };
  const node = useRef({ value, rev, commit });
  node.current = { value, rev, commit };
  /** Whether the draft was asked the text as it stands and did not refuse it. */
  const asked = ({ text, out, last }: Held) => {
    const now = text.trim();
    return out !== null ? out === now : last === null ? same(now, node.current.value) : last.text === now && last.why === null;
  };
  const pump = async (again: boolean): Promise<void> => {
    const one = mine.current;
    if (one === null || one.out !== null || asked(one)) return;
    const now = one.text.trim();
    if (isBad(now) || (now === "" && !(clears && one.left)) || (one.last?.text === now && !again)) return;
    const from = node.current.rev;
    put({ ...one, out: now });
    const got = await (one.undo && one.back ? one.back() : node.current.commit(now));
    if (mine.current === null) return;
    const why = got.status === 0 || got.status >= 400 ? sentenceOf(got.body) : null;
    put({ ...mine.current, out: null, last: { text: now, why, from, to: (got.body as { rev?: string } | null)?.rev ?? null } });
    await pump(false);
  };
  const leave = () => {
    if (mine.current === null) return;
    put({ ...mine.current, left: true });
    void pump(true);
  };

  const text = held === null || disabled ? value : held.text;
  const now = text.trim();
  const last = held?.last ?? null;
  const refusal = held !== null && held.out === null && last?.text === now ? last.why : null;
  /** Nothing on the wire, and what the draft took is drawn. */
  const drawn = held === null || (held.out === null && (last === null || last.why !== null || last.to === null || (rev !== null && (rev === last.to || rev !== last.from))));
  const bad = !disabled && held !== null && (isBad(now) || refusal !== null);
  const open = !disabled && held !== null && (bad || !drawn || !same(now, value));
  const rounded = open && !bad && drawn && last?.text === now && value !== "";
  useLayoutEffect(() => {
    set(eid, open);
    return () => set(eid, false);
  }, [eid, open]);
  useEffect(() => fields.hold(() => mine.current !== null && !asked(mine.current)), []);
  const over = held !== null && held.left && drawn && !bad;
  useLayoutEffect(() => {
    if (over || disabled) put(null);
  }, [over, disabled]);
  // The node moving under a text left to be fixed takes the box back.
  useEffect(() => {
    if (mine.current?.left && mine.current.out === null) put(null);
  }, [value]);
  return (
    <>
      <span className={narrow ? "tk-box narrow" : "tk-box"} data-disabled={disabled || undefined} data-track={track}>
        <input
          id={eid}
          data-eid={eid}
          aria-label={label}
          aria-describedby={bad || rounded ? whyId : undefined}
          inputMode="decimal"
          value={text}
          disabled={disabled}
          placeholder={placeholder}
          aria-invalid={bad}
          spellCheck={false}
          autoComplete="off"
          onChange={(event) => {
            put({ ...(mine.current ?? { from: value, back: restore, out: null, last: null }), text: event.target.value, left: false, undo: false });
            void pump(false);
          }}
          onKeyDown={(event) => {
            if (enter(event)) {
              event.preventDefault();
              leave();
            } else if (event.key === "Escape") {
              event.stopPropagation();
              const one = mine.current;
              if (one) put(one.out === null && one.last === null ? null : { ...one, text: one.from, undo: true });
              event.currentTarget.blur();
            }
          }}
          onBlur={leave}
        />
        {after}
      </span>
      <Said as="span" id={whyId} className="tk-why" data-eid={`${eid}.why`} data-tone={bad ? "bad" : undefined}>
        {bad ? (refusal ?? "Enter a number above 0.") : rounded && `The order takes ${groupText(value)}`}
      </Said>
    </>
  );
}
