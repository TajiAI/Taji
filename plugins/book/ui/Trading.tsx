// The book pane: every bound account of the stage, scoped to the
// charted symbol (`SymbolScope`: the kernel's merged row, each account's piece, the working orders and today's fills
// on it) or to Everything (the tabs, each row naming its account, the money strip the kernel's book totals,
// buying power per account, never summed). Every figure is the wire's own text through the formatters, positions and
// P&L as the kernel pushes them (`usePositions`). On the phone (`useCompact`) it is Everything alone, under the book chip
// that carries its money: Positions and Orders draw each row on two lines, its menu in a sheet off its ⋯.
import { ContextMenu } from "@base-ui/react/context-menu";
import { Menu } from "@base-ui/react/menu";
import { Tabs } from "@base-ui/react/tabs";
import { ArrowDown, ArrowUp, Ellipsis, Pencil, X } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { type AccountRow, type LinkNode, markNote, marksNote, positionOf, useBook, useDisplayTz, useNode, useNodes, usePositions, positionsRefusalOf, Refused, useStage, useStageFailure, verb, trackTerms, type MarkNote, type PositionRow, type Stage, run } from "@taji/plugin";
import { cancelOrder, closePosition, reversePosition, chooseBook, openView, refuse, stageOrder, type Post, bookRows, send } from "@taji/plugin/window";
import { Item, Sep } from "@taji/kit/chart/ctxmenu";
import { spell, type KernelInstrument } from "@taji/kit/chart/instrument";
import { decimalNumber } from "@taji/kit/state/arrow";
import { textOf } from "@taji/kit/state/item";
import { useNow } from "@taji/kit/state/time";
import Segmented from "@taji/kit/ui/Segmented";
import { usePicked } from "@taji/kit/ui/picked";
import PhoneSheet from "@taji/kit/ui/Sheet";
import { useCompact } from "@taji/kit/shell/compact";
import { useHeld } from "@taji/kit/table/held";
import { AccountAt, AccountFace, accountName, inDollars, Partial } from "@taji/kit/book/AccountFace";
import SymbolScope from "./SymbolScope";
import { MarkChip } from "@taji/kit/book/mark";
import OrderConfirm from "@taji/kit/trade/Confirm";
import { said, words } from "@taji/kit/trade/refusal";
import Logo from "@taji/kit/ui/Logo";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { sortLine } from "@taji/kit/ui/sortLine";
import Analytics from "./Analytics";
import { FRESHNESS_TICK_MS, freshness, worst } from "./freshness";
import { activity, closes, logged, ordersCut, type Close, type Line } from "./history";
import { setScope, setTab, useTrading, type Scope, type Tab } from "./panel";
import { avgPrice, cancelConfirm, cents, exitConfirm, hue, money, orderAt, positionName, price, qty, type Asking, type Money } from "@taji/kit/book/rows";
import { movable, order, orderList, tradeList, type AnalyticsNode, type Fill, type Order, type Status, type Trade, move } from "@taji/kit/book/trades";
import "./trading.css";
import Float from "@taji/kit/ui/Float";
import { MenuPop } from "@taji/kit/ui/Pop";

type Account = {
  money: Money | null;
  as_of: string | null;
  paused_until: string | null;
  refresh_failed: { at: string; why: string } | null;
};
type Owned<T> = T & { acct: AccountRow };

const TABS: { id: Tab; word: string }[] = [
  { id: "positions", word: "Positions" },
  { id: "orders", word: "Orders" },
  { id: "history", word: "Order history" },
  { id: "balance", word: "Balance history" },
  { id: "activity", word: "Activity log" },
  { id: "trades", word: "Trade history" },
  { id: "analytics", word: "Analytics" },
];

/** Tabs shown in the bar vs overflow ⋯ by the panel's own width, each where it stops holding the row,
 *  at most `most`; the picked tab stays in the bar. */
export function bookTabs(width: number | null, active: Tab, most = TABS.length): { shown: typeof TABS; overflow: typeof TABS } {
  const count = Math.min(most, width === null || width >= 755 ? TABS.length : width >= 708 ? 6 : width >= 585 ? 5 : width >= 490 ? 4 : width >= 370 ? 3 : width >= 250 ? 2 : 1);
  if (count >= TABS.length) return { shown: TABS, overflow: [] };
  const base = TABS.slice(0, count);
  const shown = base.some((t) => t.id === active) ? base : [...base.slice(0, count - 1), TABS.find((t) => t.id === active)!];
  return { shown, overflow: TABS.filter((t) => !shown.includes(t)) };
}
const ORDER_FILTERS: (Status | "all")[] = ["all", "working", "filled", "cancelled", "rejected"];
const HISTORY_FILTERS: (Status | "all")[] = ["all", "filled", "cancelled", "rejected"];
const FILTER_WORD: Record<string, string> = { all: "All", working: "Working", filled: "Filled", cancelled: "Cancelled", rejected: "Rejected" };

/** A venue order whose text names no instrument carries no item: nothing to trade, and no logo to guess. */
const NO_ITEM = "The venue's order names no instrument Taji can trade";
const UNCONFIRMED = "Taji lost track of an order on this symbol while it was down and has not tied this holding back to it";
/** The class a row's item names, for its logo; none for no item. */
const kindOf = (item: string | null) => (item === null ? "" : item.slice(0, item.indexOf(":")));
/** A trade's class: its instrument's variant (`Option` → `option`, `FutureOption` → `future_option`). */
const kindOfInstrument = (instrument: KernelInstrument) => Object.keys(instrument)[0]!.replace(/(?<=[a-z])(?=[A-Z])/g, "_").toLowerCase();

/** A column: its head, its cell, the value its head sorts by, and the width where a tab fixes it. */
type Col<T> = { head: string; cell: (row: T) => ReactNode; by?: (row: T) => number | string | null; n?: boolean };
type Sort = { head: string; down: boolean } | null;

function sorted<T>(rows: T[], cols: Col<T>[], sort: Sort): T[] {
  const by = sort && cols.find((col) => col.head === sort.head)?.by;
  if (!by) return rows;
  const key = (row: T) => by(row) ?? (sort.down ? -Infinity : Infinity);
  return rows.toSorted((a, b) => {
    const [x, y] = [key(a), key(b)];
    const order = x < y ? -1 : x > y ? 1 : 0;
    return sort.down ? -order : order;
  });
}


/** The panel's acts: a 2xx is heard as notices, a refusal in the kernel's words, a lost answer as unknown. */
async function act(account: string, line: string, post: Post) {
  const answer = await send(post);
  if (answer.status !== 0 && answer.status < 300) return;
  const reason = (answer.body as { reason?: unknown } | null)?.reason;
  refuse({ account, line, words: typeof reason === "string" ? reason : words(answer.body) });
}

function Chip({ symbol, cls, on }: { symbol: string; cls: string; on: boolean }) {
  return (
    <span className="tp-chip" data-on={on}>
      <Logo symbol={symbol} cls={cls} size={18} />
      {positionName(symbol)}
    </span>
  );
}

/** A P&L figure; off a mark that is not live (`note`), marked with its chip. */
export function Pnl({ text, note = null, pct }: { text: string | null; note?: MarkNote | null; pct?: boolean }) {
  return (
    <span className={`tp-pnl ${hue(text) ?? ""}`} data-liveness={text !== null ? note?.liveness : undefined}>
      {pct ? (text === null ? "—" : `${cents(text, true)}%`) : cents(text, true)}
      {text !== null && !pct && <small> USD</small>}
      {text !== null && <MarkChip note={note} />}
    </span>
  );
}

const when = (zone: string) => {
  const parts = new Intl.DateTimeFormat("en-CA", { timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });
  return (t: number | null) => (t === null ? "—" : parts.format(t * 1000).replace(",", ""));
};

/** What a row's ✕, Reverse or Cancel asks before it posts, at its own row's account (named beneath its lines where the
 *  panel shows several, since a row may name it short), the stage it was asked under, and for a close or reverse the net
 *  the user was shown (the post's `expect`). */
type Asked = Asking & { acct: AccountRow; post: Post; what: string; symbol: string; net: string | null; stage: Stage | null };

/** Why a confirm closed unsent: its account left the stage's bound rows, its position changed, or the stage moved under it. */
export function movedWords(title: string, now: Stage | null, account: string | null = null, position: string | null = null): string {
  if (account !== null) return `Not sent: ${account} is no longer linked while ${title} was open`;
  if (position !== null) return `Not sent: the ${position} position changed while ${title} was open`;
  return now === null ? `Not sent: the stage is loading while ${title} was open` : `Not sent: the stage changed to ${now === "live" ? "Live" : "Paper"} while ${title} was open`;
}

/** `items` itself while its members are those of the last render, so a memo over it holds across renders. */
function useSame<T>(items: T[]): T[] {
  const [kept, setKept] = useState(items);
  const same = kept.length === items.length && kept.every((one, i) => one === items[i]);
  if (!same) setKept(items);
  return same ? kept : items;
}

export default function Trading({ chart, place }: { chart: string | null; place: string }) {
  const { tab, scope: kept } = useTrading(place);
  const link = useNode<LinkNode>("link").data;
  const stage = useStage();
  const stageFailure = useStageFailure();
  const zone = useDisplayTz();
  const shown = bookRows(link?.accounts ?? [], stage);
  const charted = useNode<{ symbol: string }>(chart && `${chart}/view`).data?.symbol ?? null;
  const symbol = charted === null ? null : textOf(charted);
  const compact = useCompact() === "compact";
  // With no symbol charted there is no symbol to scope to.
  const scope: Scope = compact || symbol === null ? "everything" : kept;
  const [scopePicked, pickScope] = usePicked<Scope>(scope, (next) => setScope(place, next));
  // Scoped to the symbol, the pane reads the book and its lists alone.
  const read = scope === "symbol" ? [] : shown;
  const book = useBook(stage);
  const accounts = useNodes<Account>(read.map((row) => `trading/${row.id}/account`));
  const held = usePositions(read.map((row) => row.id));
  const orderReads = useNodes<unknown>(read.map((row) => `trading/${row.id}/orders`));
  const fillReads = useNodes<Fill[]>(read.map((row) => `trading/${row.id}/fills`));
  const tradeReads = useNodes<unknown>(read.map((row) => `trading/${row.id}/trades`));
  const analyticsReads = useNodes<AnalyticsNode>(read.map((row) => `trading/${row.id}/analytics`));
  const panel = useRef<HTMLElement>(null);
  /** The tab a ⋯ pick chose: the menu's close hands focus to it, in the bar by then, not back to ⋯. */
  const moreTo = useRef<Tab | null>(null);
  const [sort, setSort] = useState<Sort>(null);
  const [filter, setFilter] = useState<Status | "all">("all");
  const [asked, setAsked] = useState<Asked | null>(null);
  const [menuFor, setMenuFor] = useState<Owned<PositionRow> | Owned<Order> | null>(null);
  /** The row whose ⋯ sheet is up, kept while it closes so its items stay put. */
  const [sheet, setSheet] = useState<{ row: Owned<PositionRow> | Owned<Order>; open: boolean } | null>(null);
  /** The panel's width, deciding which tabs render in the bar vs ⋯ so no CSS-hidden tab holds the roving stop. */
  const [panelWidth, setPanelWidth] = useState<number | null>(null);
  useLayoutEffect(() => {
    const host = panel.current;
    if (!host) return;
    const measure = () => {
      const w = host.clientWidth || host.getBoundingClientRect().width;
      if (w > 0) setPanelWidth(w);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const sized = new ResizeObserver(measure);
    sized.observe(host);
    return () => sized.disconnect();
  }, []);
  // The stage moved under an open confirm, or its account left the stage: it closes unsent, saying why, as the chart's does.
  const gone = asked !== null && !shown.some((row) => row.id === asked.acct.id);
  // A close or reverse is for the net it showed: the book's leg at that account, none held being 0.
  const netNow = asked?.net != null && book.data ? (positionOf(book.data, asked.symbol)?.legs.find((leg) => leg.account === asked.acct.id)?.net ?? "0") : null;
  const shifted = asked !== null && asked.net !== null && netNow !== null && Number(netNow) !== Number(asked.net);
  const moved = asked !== null && (asked.stage !== stage || gone || shifted);
  useEffect(() => {
    if (!moved) return;
    setAsked(null);
    const same = asked.stage === stage;
    refuse({ account: asked.acct.id, line: asked.title, words: movedWords(asked.title, stage, same && gone ? asked.acct.id : null, same && shifted ? asked.what : null) });
  });

  const books = shown.map((acct, i) => ({ acct, data: accounts[i]?.data }));
  const positions = shown.flatMap((acct, i) => (held[i]?.rows ?? []).map((p) => ({ ...p, acct })));
  // The orders and fills lists change only when their reads do, not on every positions frame.
  const [accts, orderData, fillData] = [useSame(shown), useSame(orderReads.map((one) => one.data)), useSame(fillReads.map((one) => one.data))];
  const { orders, orderOf, closeRows, lines } = useMemo(() => {
    const orders = accts.flatMap((acct, i) => orderList(orderData[i]).map((row) => ({ ...logged(order(row), row), acct })));
    // A trade names its fills by execution id; its rows show the order each one filled.
    const orderOf = new Map(fillData.flatMap((list) => (list ?? []).flatMap((f) => (f.execution_id ? [[f.execution_id, f.order_id ?? f.id] as const] : []))));
    const closeRows = accts.flatMap((acct, i) => closes(fillData[i] ?? []).map((c) => ({ ...c, acct }))).sort((a, b) => b.at - a.at);
    const lines = accts.flatMap((acct, i) => activity(orders.filter((o) => o.acct === acct), fillData[i] ?? []).map((l) => ({ ...l, acct }))).sort((a, b) => b.at - a.at);
    return { orders, orderOf, closeRows, lines };
  }, [accts, orderData, fillData]);
  const terminal = orders.filter((o) => o.status !== "working");
  const tradeRows = shown.flatMap((acct, i) => tradeList(tradeReads[i]?.data).map((t) => ({ ...t, acct })));
  // Until `ui` and each shown book's own reads answer, a figure, a tab's count and its table are unknown: blank, never a
  // "—", a 0 or the empty line; a refusal of any says its words in the strip.
  const answered = (reads: { data: unknown }[]) => stage !== null && reads.every(({ data }) => data !== undefined);
  const totals = book.data?.totals;
  const known = stage !== null && totals !== undefined;
  const heldKnown = stage !== null && held.every(Boolean);
  const ordersKnown = answered(orderReads);
  const fillsKnown = answered(fillReads);
  const tabKnown: Record<Tab, boolean> = { positions: heldKnown, orders: ordersKnown, history: ordersKnown, trades: answered(tradeReads), balance: fillsKnown, activity: ordersKnown && fillsKnown, analytics: true };
  // No row is counted on Balance history, Activity log or Analytics.
  const counts: Partial<Record<Tab, number>> = Object.fromEntries(
    ([["positions", positions.length], ["orders", orders.length], ["history", terminal.length], ["trades", tradeRows.length]] as const).filter(([one]) => tabKnown[one]),
  );
  const refusedOf = (reads: { data: unknown; error: Error | null }[]) => reads.find((one) => one.data === undefined && one.error)?.error;
  const unread: unknown =
    stageFailure ?? refusedOf([book]) ?? refusedOf(accounts) ?? read.map((acct) => positionsRefusalOf(acct.id)).find(Boolean) ?? refusedOf(orderReads) ?? refusedOf(fillReads) ?? refusedOf(tradeReads) ?? refusedOf(analyticsReads) ?? null;
  const now = useNow(FRESHNESS_TICK_MS);
  const fresh = worst(books.map(({ data }) => (data ? freshness(data, now, zone) : null)));
  const at = when(zone);
  // The kernel's totals sum the rows that state money and name the rest (the sim states none).
  const left = totals ? [...new Set([...totals.unstated.cash, ...totals.unstated.equity])].map((id) => shown.find((row) => row.id === id) ?? null).filter((row) => row !== null) : [];

  const ask = (asking: Asking, row: { acct: AccountRow; symbol: string }, post: Post) =>
    setAsked({ ...asking, acct: row.acct, post, what: positionName(row.symbol), symbol: row.symbol, net: (post.body as { expect?: string } | null)?.expect ?? null, stage });
  const sideWord = (p: PositionRow) => (Number(p.net) < 0 ? "Short" : "Long");
  const ordersOn = (p: Owned<PositionRow>) => orders.filter((o) => o.acct.id === p.acct.id && o.symbol === p.symbol);
  const close = (p: Owned<PositionRow>) => ask(exitConfirm("close", p.symbol, p.net, p.basis, ordersOn(p)), p, closePosition(p.acct.id, p.symbol, p.acct.live, p.net));
  const reverse = (p: Owned<PositionRow>) => ask(exitConfirm("reverse", p.symbol, p.net, p.basis, ordersOn(p)), p, reversePosition(p.acct.id, p.symbol, p.acct.live, p.net));
  const cancel = (o: Owned<Order>) => ask(cancelConfirm(o), o, cancelOrder(o.acct.id, o.key));
  // The ticket opens on the draft its account's book shows.
  const stageDraft = async (acct: AccountRow, post: Post) => {
    const answer = await verb(post.path, post.body);
    if (answer.status >= 300) return refuse({ account: acct.id, line: "Ticket", words: words(answer.body) });
    chooseBook(acct.id, stage);
  };
  const modify = (o: Owned<Order>) => {
    const px = (o.type === "Stop" ? o.stop : o.limit)!;
    const draft = move(o, px);
    if (draft && o.item !== null) void stageDraft(o.acct, stageOrder(o.acct.id, { symbol: o.item, spot: px, live: o.acct.live, ...draft }));
  };
  const create = (acct: AccountRow, item: string, px: string) =>
    void stageDraft(acct, stageOrder(acct.id, { symbol: item, side: "buy", order_type: "limit", price: px, spot: px, live: acct.live, ...trackTerms() }));

  /** A row's menu in groups: the window's right-click menu and the phone's ⋯ sheet draw the same items. With no row, a
   *  right-click off the rows, Trading settings… alone. */
  const rowActs = (row: Owned<PositionRow> | Owned<Order> | null): { word: string; run: () => void; off?: boolean; why?: string }[][] => {
    const held = row && "net" in row ? row : null;
    const working = row && "key" in row && row.cancelable ? row : null;
    const px = held?.mark ?? (row && "key" in row ? (row.limit ?? row.stop) : null) ?? null;
    return [
      held ? [{ word: "Close position", run: () => close(held) }, { word: "Reverse position", run: () => reverse(held) }] : [],
      working
        ? [
            { word: "Modify order…", run: () => modify(working), off: !movable(working) || working.item === null, why: movable(working) && working.item === null ? NO_ITEM : undefined },
            { word: "Cancel order", run: () => cancel(working) },
          ]
        : [],
      [
        ...(row && px ? [{ word: "Create new order…", run: () => row.item !== null && create(row.acct, row.item, px), off: row.item === null, why: row.item === null ? NO_ITEM : undefined }] : []),
        { word: "Trading settings…", run: () => chart && void run("chart.openSettings@1", { chart, tab: "trading" }), off: chart === null },
      ],
    ].filter((group) => group.length > 0);
  };

  const actions = (buttons: { word: string; icon: ReactNode; on: () => void; off?: string }[]) => (
    <span className="tp-acts">
      {buttons.map((b) => (
        <button key={b.word} className="tp-act" aria-label={b.word} data-tip={b.off ?? b.word} disabled={b.off !== undefined} onClick={b.on}>
          {b.icon}
        </button>
      ))}
    </span>
  );
  const x = <X size={16} strokeWidth={1.75} aria-hidden />;
  const pen = <Pencil size={14} strokeWidth={1.75} aria-hidden />;
  const sideCell = (word: string) => (
    <span className="tp-side" data-side={word.toLowerCase()}>
      {word}
    </span>
  );
  // Every row names its account first: its brokerage's mark and its name.
  const acctCol = <T extends { acct: AccountRow }>(): Col<T> => ({ head: "Account", cell: (r) => <AccountFace row={r.acct} />, by: (r) => accountName(r.acct) });
  const symCol = <T extends { symbol: string; acct: AccountRow }>(cls: (row: T) => string, tag?: (row: T) => ReactNode): Col<T> => ({
    head: "Symbol",
    cell: (r) => (
      <>
        <Chip symbol={r.symbol} cls={cls(r)} on={r.symbol === symbol} />
        {tag?.(r)}
      </>
    ),
    by: (r) => r.symbol,
  });

  const positionCols: Col<Owned<PositionRow>>[] = [
    acctCol(),
    symCol(
      (p) => kindOf(p.item),
      (p) =>
        p.unconfirmed && (
          <span className="tp-unconfirmed" data-tip={UNCONFIRMED}>
            Unconfirmed
          </span>
        ),
    ),
    { head: "Side", cell: (p) => sideCell(sideWord(p)), by: sideWord },
    { head: "Quantity", cell: (p) => qty(p.net.replace(/^-/, "")), by: (p) => Math.abs(Number(p.net)), n: true },
    { head: "Avg fill price", cell: (p) => price(p.basis), by: (p) => decimalNumber(p.basis), n: true },
    {
      head: "Last price",
      cell: (p) => (
        <>
          {price(p.mark)}
          {p.mark !== null && <MarkChip note={markNote(p)} />}
        </>
      ),
      by: (p) => decimalNumber(p.mark),
      n: true,
    },
    { head: "Unrealized PnL", cell: (p) => <Pnl text={p.unrealized} note={markNote(p)} />, by: (p) => decimalNumber(p.unrealized), n: true },
    {
      head: "Unrealized PnL %",
      cell: (p) => <Pnl text={p.pct} note={markNote(p)} pct />,
      by: (p) => decimalNumber(p.pct),
      n: true,
    },
    { head: "", cell: (p) => actions([{ word: `Close ${p.symbol} ${sideWord(p).toLowerCase()}`, icon: x, on: () => close(p) }]) },
  ];
  const orderCols = (history: boolean): Col<Owned<Order>>[] => [
    acctCol(),
    symCol((o) => kindOf(o.item)),
    { head: "Side", cell: (o) => sideCell(o.side), by: (o) => o.side },
    { head: "Type", cell: (o) => <span className="tp-type">{o.type}</span>, by: (o) => o.type },
    { head: "Quantity", cell: (o) => qty(o.qty), by: (o) => decimalNumber(o.qty), n: true },
    { head: "Filled", cell: (o) => qty(o.filled), by: (o) => decimalNumber(o.filled), n: true },
    { head: "Limit price", cell: (o) => price(o.limit), by: (o) => decimalNumber(o.limit), n: true },
    { head: "Stop price", cell: (o) => price(o.stop), by: (o) => decimalNumber(o.stop), n: true },
    { head: "Fill price", cell: (o) => avgPrice(o.fill, o.instrument), by: (o) => decimalNumber(o.fill), n: true },
    ...(history
      ? []
      : [
          { head: "Take profit", cell: (o: Order) => price(o.take), by: (o: Order) => decimalNumber(o.take), n: true },
          { head: "Stop loss", cell: (o: Order) => price(o.loss), by: (o: Order) => decimalNumber(o.loss), n: true },
        ]),
    {
      head: "Status",
      cell: (o) => (
        <span className="tp-status" data-status={o.status}>
          {o.word}
        </span>
      ),
      by: (o) => o.word,
    },
    ...(history ? [{ head: "Commission", cell: (o: Order) => cents(o.fees), by: (o: Order) => decimalNumber(o.fees), n: true }] : []),
    { head: "Placing time", cell: (o) => at(o.at), by: (o) => o.at },
    { head: "Order ID", cell: (o) => <span className="tp-id">{o.key}</span>, by: (o) => o.key },
    ...(history
      ? []
      : [
          {
            head: "",
            cell: (o: Owned<Order>) =>
              o.cancelable &&
              actions([
                ...(movable(o) ? [{ word: `Modify ${o.symbol} ${o.side.toLowerCase()}`, icon: pen, on: () => modify(o), off: o.item === null ? NO_ITEM : undefined }] : []),
                { word: `Cancel ${o.symbol} ${o.side.toLowerCase()}`, icon: x, on: () => cancel(o) },
              ]),
          },
        ]),
  ];
  type TradeRow = Owned<Trade> & { symbol: string; leg: "Exit" | "Entry" };
  const exit = (t: TradeRow) => t.leg === "Exit";
  const tradeCols: Col<TradeRow>[] = [
    acctCol(),
    symCol((t) => kindOfInstrument(t.instrument)),
    { head: "Side", cell: (t) => sideCell(t.side === "short" ? "Short" : "Long") },
    { head: "Type", cell: (t) => <span className="tp-type">{t.leg}</span> },
    { head: "Date and time", cell: (t) => at(exit(t) ? t.closed_at : t.opened_at) },
    { head: "Order ID", cell: (t) => <span className="tp-id">{orderOf.get((exit(t) ? t.fills.at(-1) : t.fills[0]) ?? "") ?? "—"}</span> },
    { head: "Price", cell: (t) => avgPrice(exit(t) ? t.exit_price : t.entry_price, t.instrument), n: true },
    { head: "Size", cell: (t) => qty(t.qty), n: true },
    { head: "PnL", cell: (t) => (exit(t) ? <Pnl text={t.pnl} /> : null), n: true },
    { head: "Fees", cell: (t) => (exit(t) ? cents(t.fees) : null), n: true },
    {
      head: "Return",
      cell: (t) => (exit(t) ? <Pnl text={t.return_pct} pct /> : null),
      n: true,
    },
  ];

  // Their widths are fixed (`trading.css` `[data-fixed]`), the column-settings column kept as room.
  const balanceCols: Col<Owned<Close>>[] = [
    acctCol(),
    { head: "Time", cell: (c) => at(c.at) },
    // The kernel keeps no cash ledger, so no balance before or after a close is known.
    { head: "Balance before", cell: () => "—" },
    { head: "Balance after", cell: () => "—" },
    { head: "Realized PnL", cell: (c) => <Pnl text={c.realized} /> },
    { head: "Action", cell: (c) => <span className="tp-wrap">{c.action}</span> },
    { head: "", cell: () => null },
  ];
  const activityCols: Col<Owned<Line>>[] = [
    acctCol(),
    { head: "Time", cell: (l) => at(l.at) },
    { head: "Text", cell: (l) => l.text },
  ];

  const cut = ordersCut(orderData);
  const filters = tab === "orders" ? ORDER_FILTERS : tab === "history" ? HISTORY_FILTERS : [];
  const pool = tab === "history" ? terminal : orders;
  const picked = filters.includes(filter) ? filter : "all";
  // On the phone a row names its account where the pane shows more than one.
  const whose = (row: { acct: AccountRow }) => shown.length > 1 && <AccountFace row={row.acct} />;
  const more = (row: Owned<PositionRow> | Owned<Order>) => (
    <button type="button" className="tp-dots" data-eid="trading.row.more" aria-label={`${positionName(row.symbol)} actions`} onClick={() => setSheet({ row, open: true })}>
      <Ellipsis size={20} strokeWidth={1.75} aria-hidden />
    </button>
  );
  const body: ReactNode =
    compact && tab === "positions" ? (
      <Lines
        pending={!tabKnown.positions}
        rows={positions}
        rowKey={(p) => `${p.acct.id}/${p.symbol}`}
        onMenu={setMenuFor}
        more={more}
        line={(p) => [
          <>
            <span>
              <b>{positionName(p.symbol)}</b> {sideWord(p)} <span className="num">{qty(p.net.replace(/^-/, ""))}</span>
            </span>
            <Pnl text={p.unrealized} note={markNote(p)} />
          </>,
          <>
            <span className="num">
              {price(p.basis)} → {price(p.mark)}
            </span>
            {p.mark !== null && <MarkChip note={markNote(p)} />}
            {whose(p)}
          </>,
        ]}
      />
    ) : compact && tab === "orders" ? (
      <Lines
        pending={!tabKnown.orders}
        rows={pool.filter((o) => picked === "all" || o.status === picked)}
        rowKey={(o) => `${o.acct.id}/${o.key}`}
        onMenu={setMenuFor}
        more={more}
        line={(o) => [
          <>
            <span>
              {sideCell(o.side)} <span className="num">{qty(o.qty)}</span> <b>{positionName(o.symbol)}</b>
            </span>
            <span className="num">{orderAt(o)}</span>
          </>,
          <>
            <span>
              {o.type} ·{" "}
              <span className="tp-status" data-status={o.status}>
                {o.word}
              </span>
            </span>
            {whose(o)}
          </>,
        ]}
      />
    ) : tab === "positions" ? (
      <Grid key={tab} pending={!tabKnown.positions} cols={positionCols} rows={positions} sort={sort} onSort={setSort} hold={tab} rowKey={(p) => `${p.acct.id}/${p.symbol}`} onMenu={setMenuFor} />
    ) : tab === "balance" ? (
      <Grid key={tab} pending={!tabKnown.balance} cols={balanceCols} rows={closeRows} rowKey={(c, i) => `${c.acct.id}/${i}`} fixed="balance" />
    ) : tab === "activity" ? (
      <Grid key={tab} pending={!tabKnown.activity} cols={activityCols} rows={lines} rowKey={(l, i) => `${l.acct.id}/${l.at}/${i}`} fixed="activity" />
    ) : tab === "analytics" ? (
      shown.length === 0 ? <Analytics figures={null} zone={zone} /> : shown.map((acct, i) => <Analytics key={acct.id} figures={analyticsReads[i]?.data} zone={zone} name={shown.length > 1 ? <AccountFace row={acct} size={20} /> : undefined} account={shown.length > 1 ? acct.id : undefined} />)
    ) : tab === "trades" ? (
      <Grid
        key={tab}
        pending={!tabKnown.trades}
        cols={tradeCols}
        rows={tradeRows.flatMap((t) => {
          const symbol = spell(t.instrument);
          // A trade still open has no exit row; one opened on a lot older than the journal has no entry row.
          return [...(t.closed_at !== null ? [{ ...t, symbol, leg: "Exit" as const }] : []), ...(t.opened_at !== null ? [{ ...t, symbol, leg: "Entry" as const }] : [])];
        })}
        rowKey={(t, i) => `${t.acct.id}/${i}`}
      />
    ) : (
      <Grid
        key={tab}
        pending={!tabKnown[tab]}
        cols={orderCols(tab === "history")}
        rows={pool.filter((o) => picked === "all" || o.status === picked)}
        sort={sort}
        onSort={setSort}
        hold={tab}
        rowKey={(o) => `${o.acct.id}/${o.key}`}
        onMenu={setMenuFor}
      />
    );

  const other = known ? inDollars(left.map((row) => row.id), book.data!.accounts) : "";
  // The money strip's notes; on the phone, where the book chip carries the money, they stand alone.
  const notes = (
    <>
      {unread != null && (
        <span className="tp-ro-note" data-eid="trading.refused">
          {said(unread instanceof Refused ? unread.body : unread instanceof Error ? unread.message : unread)}
        </span>
      )}
      {fresh?.tone === "warn" && (
        <span className="tp-fresh" data-eid="trading.fresh">
          {fresh.text}
        </span>
      )}
      {known && left.length > 0 && (left.length < shown.length || other !== "") && (
        <span className="tp-ro-note" data-eid="trading.excluded">
          Excludes{" "}
          {left.map((row, i) => (
            <Fragment key={row.id}>
              {i > 0 && ", "}
              <AccountFace row={row} />
            </Fragment>
          ))}
          : {left.length === 1 ? "it states" : "they state"} no balance{other}
        </span>
      )}
    </>
  );

  return (
    <section ref={panel} className="tp" data-eid="trading">
      <div className="tp-head" data-eid="trading.head">
        {symbol !== null && !compact && (
          <span className="tp-scope" data-eid="trading.scope" data-scope={scope}>
            <Segmented
              aria-label="Book scope"
              value={scopePicked}
              onValueChange={(next) => pickScope(next as Scope)}
              options={[
                { value: "symbol", label: positionName(symbol) },
                { value: "everything", label: "Everything" },
              ]}
            />
          </span>
        )}
        <span className="tp-gap" />
        <Menu.Root>
          <Menu.Trigger className="tp-ic" data-eid="trading.acts" aria-label="Book settings" data-tip="Book settings">
            <Ellipsis size={18} strokeWidth={1.75} aria-hidden />
          </Menu.Trigger>
          <MenuPop align="end" data-eid="trading.acts.menu">
            <Menu.Item className="tb-item" disabled={chart === null} onClick={() => chart && void run("chart.openSettings@1", { chart, tab: "trading" })}>
              Trading settings…
            </Menu.Item>
            <Menu.Item className="tb-item" onClick={() => openView("connections")}>
              Connections…
            </Menu.Item>
          </MenuPop>
        </Menu.Root>
      </div>
      {scope === "symbol" && symbol !== null && <SymbolScope stage={stage} item={charted!} symbol={symbol} link={link} book={book.data} refused={stageFailure ?? book.error} zone={zone} onAsk={ask} />}
      {scope === "everything" && (
        <>
          {compact ? (
            <div className="tp-notes">{notes}</div>
          ) : (
            <div className="tp-ro" data-eid="trading.money">
              {(
                [
                  ["Account balance", known && money(totals.cash)],
                  ["Equity", known && money(totals.equity)],
                  [
                    "Realized PnL",
                    known && (
                      <Partial left={totals.unstated.realized_today} rows={book.data!.accounts} what="realized P&L">
                        <Pnl text={totals.realized_today} />
                      </Partial>
                    ),
                  ],
                  [
                    "Unrealized PnL",
                    known && heldKnown && (
                      <Partial left={totals.unstated.unrealized} rows={book.data!.accounts} what="priced position">
                        <Pnl text={totals.unrealized} note={marksNote(positions)} />
                      </Partial>
                    ),
                  ],
                  [
                    "Available funds",
                    // One account's own buying power is no sum; two or more keep theirs each.
                    known &&
                      (book.data!.accounts.length === 1 ? (
                        money(book.data!.accounts[0]!.buying_power, book.data!.accounts[0]!.currency)
                      ) : (
                        <span className="tp-per" data-tip="Not summed: no one account can spend the total" data-eid="trading.per-account">
                          Per account
                        </span>
                      )),
                  ],
                ] as const
              ).map(([label, value]) => (
                <span key={label} className="tp-ro-i">
                  <span className="tp-lb">{label}</span>
                  <span className="tp-v">{value}</span>
                </span>
              ))}
              {notes}
            </div>
          )}
          {(() => {
            // On the phone the bar holds Positions and Orders, the rest in its ⋯.
            const { shown: shownTabs, overflow } = bookTabs(panelWidth, tab, compact ? 2 : undefined);
            return (
              <Tabs.Root className="tp-tabs" value={tab} onValueChange={(next: Tab) => setTab(place, next)}>
                <Tabs.List className="tp-tablist" aria-label="Book" activateOnFocus>
                  {shownTabs.map((t) => (
                    <Tabs.Tab key={t.id} value={t.id} className="tp-tab" data-tab={t.id}>
                      {t.word}
                      {counts[t.id] !== undefined && (
                        <>
                          {" "}
                          <span className="tp-n">{counts[t.id]}</span>
                        </>
                      )}
                    </Tabs.Tab>
                  ))}
                </Tabs.List>
                {overflow.length > 0 && (
                  <Menu.Root>
                    <Menu.Trigger className="tp-tab tp-more" data-eid="trading.more" aria-label="More tabs">
                      <Ellipsis size={18} strokeWidth={1.5} />
                    </Menu.Trigger>
                    <MenuPop
                      data-eid="trading.more.menu"
                      finalFocus={() => {
                        const to = moreTo.current;
                        moreTo.current = null;
                        return to === null ? true : (panel.current?.querySelector<HTMLElement>(`[data-tab="${to}"]`) ?? true);
                      }}
                    >
                      {overflow.map((t) => (
                        <Menu.Item key={t.id} className="tb-item" onClick={() => {
                            moreTo.current = t.id;
                            setTab(place, t.id);
                          }}>
                          {t.word}
                          {counts[t.id] !== undefined && <span className="tp-n">&nbsp;{counts[t.id]}</span>}
                        </Menu.Item>
                      ))}
                    </MenuPop>
                  </Menu.Root>
                )}
              </Tabs.Root>
            );
          })()}
          {filters.length > 0 && (
            <div className="tp-subs">
              {filters.map((f) => {
                const n = f === "all" ? pool.length : pool.filter((o) => o.status === f).length;
                return (
                  <button key={f} className="tp-sub" aria-pressed={picked === f} onClick={() => setFilter(f)}>
                    {FILTER_WORD[f]} {ordersKnown && n}
                  </button>
                );
              })}
              {cut && <span className="tp-sub-note" data-eid="trading.orders.cut">Latest {cut.shown} of {cut.total} orders</span>}
            </div>
          )}
          <ContextMenu.Root>
            <ContextMenu.Trigger className="tp-scroll" tabIndex={0} onContextMenuCapture={() => setMenuFor(null)}>
              {body}
            </ContextMenu.Trigger>
            <ContextMenu.Portal>
              <ContextMenu.Positioner className="presets-layer">
                <ContextMenu.Popup className="ctxmenu tp-menu" render={(props) => <Float {...props} />} data-eid="trading.rowmenu">
                  <div className="ctxbox">
                    {rowActs(menuFor).map((group, i) => (
                      <Fragment key={i}>
                        {i > 0 && <Sep />}
                        {group.map((one) => (
                          <Item key={one.word} disabled={one.off} title={one.why} onClick={one.run}>
                            {one.word}
                          </Item>
                        ))}
                      </Fragment>
                    ))}
                  </div>
                </ContextMenu.Popup>
              </ContextMenu.Positioner>
            </ContextMenu.Portal>
          </ContextMenu.Root>
        </>
      )}
      {compact && sheet && (
        <PhoneSheet open={sheet.open} height="hug" onHeight={() => {}} onClose={() => setSheet({ ...sheet, open: false })} title={positionName(sheet.row.symbol)}>
          <div className="tp-sheet" data-eid="trading.rowsheet">
            {rowActs(sheet.row).map((group, i) => (
              <div key={i} className="tp-sheet-group" role="group">
                {group.map((one) => (
                  <button
                    key={one.word}
                    type="button"
                    className="tp-sheet-item"
                    disabled={one.off}
                    data-tip={one.why}
                    onClick={() => {
                      setSheet({ ...sheet, open: false });
                      one.run();
                    }}
                  >
                    {one.word}
                  </button>
                ))}
              </div>
            ))}
          </div>
        </PhoneSheet>
      )}
      {asked && !moved && (
        <OrderConfirm open onClose={() => setAsked(null)} onConfirm={async () => {
          await act(asked.acct.id, asked.what, asked.post);
          setAsked(null);
        }} title={asked.title} eid="trading.confirm" keep={asked.keep} act={asked.act} tone={asked.tone}>
          {asked.lines.map((line) => <div key={line} className="num">{line}</div>)}
          {shown.length > 1 && <AccountAt row={asked.acct} eid="trading.confirm.account" />}
        </OrderConfirm>
      )}
    </section>
  );
}

/** A tab's table: sortable heads, rows with their menu; empty, the heads over the empty line, or over nothing
 *  while its books are `pending`. A sort is held (`useHeld`) from a head click: ticks change figures, never order.
 *  `hold` names the tab; unset, the rows are not held (index-keyed). A tab keys its own Grid, so its hold and its sort line are its own. */
export function Grid<T>({
  pending = false,
  cols,
  rows,
  sort = null,
  onSort,
  rowKey,
  onMenu,
  hold,
  fixed,
}: {
  pending?: boolean;
  cols: Col<T>[];
  rows: T[];
  sort?: Sort;
  onSort?: (sort: Sort) => void;
  rowKey: (row: T, i: number) => string;
  onMenu?: (row: T) => void;
  hold?: string;
  /** A tab whose columns hold fixed widths (`trading.css`). */
  fixed?: "balance" | "activity";
}) {
  // A head cycles ascending, descending, then the read's own order, as the Watchlist's.
  const by = sort && cols.some((col) => col.by && col.head === sort.head);
  const { rows: held, stale, click } = useHeld(sorted(rows, cols, sort), hold && sort && by ? `${hold}/${sort.head}/${sort.down}` : null, (row) => rowKey(row, 0));
  const next = (head: string): Sort => (sort?.head !== head ? { head, down: false } : sort.down ? null : { head, down: true });
  const [sortSaid, setSortSaid] = useSaid();
  const sortBy = (head: string) => {
    // A held head re-sorts in the same direction, so the sort it says is the next either way.
    const to = sort?.head === head && stale ? sort : next(head);
    setSortSaid(sortLine(head, to ? (to.down ? "descending" : "ascending") : null));
    click(sort?.head === head, () => onSort!(to));
  };
  const table = (
    <table className="tp-table" data-fixed={fixed}>
      {fixed && (
        <colgroup>
          {cols.map((_, i) => (
            <col key={i} />
          ))}
        </colgroup>
      )}
      <thead>
        <tr>
          {cols.map((col, i) => (
            <th key={i} className={col.n ? "n" : undefined} aria-sort={sort?.head === col.head && col.by ? (sort.down ? "descending" : "ascending") : undefined}>
              {onSort && col.by && col.head ? (
                <button
                  className="tp-sort"
                  data-stale={sort?.head === col.head && stale ? "" : undefined}
                  data-tip={sort?.head === col.head && stale ? "Held as sorted: click to re-sort" : undefined}
                  onClick={() => sortBy(col.head)}
                >
                  {col.head}
                  {sort?.head === col.head && (sort.down ? <ArrowDown size={14} aria-hidden /> : <ArrowUp size={14} aria-hidden />)}
                </button>
              ) : (
                col.head
              )}
            </th>
          ))}
        </tr>
      </thead>
      {rows.length > 0 && (
        <tbody>
          {held.map((row, i) => (
            <tr key={rowKey(row, i)} onContextMenu={() => onMenu?.(row)}>
              {cols.map((col, j) => (
                <td key={j} className={col.n ? "n" : undefined}>
                  {col.cell(row)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      )}
    </table>
  );
  return (
    <>
      {table}
      <Said className="said-unseen" said={sortSaid} />
      {rows.length === 0 && !pending && <div className="tp-empty">There is no trading data here yet</div>}
    </>
  );
}

/** A tab's rows on the phone: two lines each (`line`), its ⋯ (`more`) at the right; empty, the empty
 *  line once its books answer. A long press is the row's right-click, as the table's. */
function Lines<T>({ pending, rows, rowKey, line, more, onMenu }: { pending: boolean; rows: T[]; rowKey: (row: T) => string; line: (row: T) => [ReactNode, ReactNode]; more: (row: T) => ReactNode; onMenu: (row: T) => void }) {
  if (rows.length === 0) return pending ? null : <div className="tp-empty">There is no trading data here yet</div>;
  return (
    <div className="tp-lines">
      {rows.map((row) => {
        const [one, two] = line(row);
        return (
          <div key={rowKey(row)} className="tp-line" onContextMenu={() => onMenu(row)}>
            <span className="tp-main">
              <span className="tp-l1">{one}</span>
              <span className="tp-l2">{two}</span>
            </span>
            {more(row)}
          </div>
        );
      })}
    </div>
  );
}
