// The DOM on the focused pane's symbol, off the `depth` book and the
// `trades` last print streamed on `/ws/market`; where nothing linked streams depth it says so, with the way to link one, over
// the quote's best bid and ask sizes alone; a pane's pick that cannot stream it says why and draws no row. The last is the live print, else the live
// quote's; with neither, the bar's close, marked, and nothing is traded, since the kernel takes an order's type from the
// spot the DOM sends. A row holds `per` ticks, its sizes summed by the kernel; a bar is a limit at the row's edge nearest
// the market for its side, ⌘ a stop, which the kernel refuses through the market; what every button does is `acts.ts`.
import { ListX, Lock, LockOpen, Minus, Plus, Search, X } from "lucide-react";
import { memo, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent, type RefObject, type WheelEvent } from "react";
import { cents, hue, price, qty as qtyText, size, sum, TODAY_TIP } from "@taji/kit/book/rows";
import { movable, order as orderOf, orderList, type Order } from "@taji/kit/book/trades";
import { type DockProps, invalidate, keep, markNote, onFrame, PaneSource, read, Refused, setting, SourceMark, STAGE_LOADING, useBarsPick, useDayQuote, useDisplayTz, useNode, usePositions, useQuote, useStage, useTicks, useTradingSettings, type Quote } from "@taji/plugin";
import { cancelOrder, closePosition, openView, PLACE_BUDGET_MS, reversePosition, SymbolSearch, stageBook, useBookAccount, trade, type Post, send } from "@taji/plugin/window";
import { fmtPrice, precision, specOf, type Spec } from "@taji/kit/chart/instrument";
import { textOf } from "@taji/kit/state/item";
import { lastMove } from "@taji/kit/state/quote";
import { decimalsOf } from "@taji/kit/trade/ticks";
import OrderConfirm from "@taji/kit/trade/Confirm";
import { refusalLine, said as sentence } from "@taji/kit/trade/refusal";
import { quoteAt, quoteOff } from "@taji/kit/trade/rules";
import { TIF_WORD } from "@taji/kit/trade/words";
import { askedOver, confirmOf, domActs, postEach, type Asked, type Heard } from "./acts";
import { bookFeed, domTick, edge, keptPer, ladder, perOf, qtyOf, rolled, rowOf, served, sizeText, snap, zoomed, ZOOM, type Rolled } from "./rows";
import { MarkChip } from "@taji/kit/book/mark";
import { OrderTo } from "@taji/kit/book/AccountFace";
import "./ladder.css";
import IconAct from "@taji/kit/ui/IconAct";
import { Dropdown } from "@taji/kit/ui/Select";
import DelayedChip, { OffChip } from "@taji/kit/ui/DelayedChip";
import { useCompact } from "@taji/kit/shell/compact";
import { useScoped } from "@taji/kit/ui/scoped";
import Act from "@taji/kit/ui/Act";

type Side = "buy" | "sell";
type Kind = "limit" | "stop" | "stoplimit";

const ROW = 24;
/** A row on the phone: a 44px target 8px from the next (`ladder.css`). */
const TOUCH_ROW = 52;
/** How long a place's refusal is listened for: the kernel's cancel wait (8 s) and place wait (32 s), and slack. */
const REFUSAL_MS = 45_000;
/** A book with no new depth or trade row for this long says so, as long as the kernel's own `stale` (`hub/stream/held.rs` `STALE_NS`). */
const QUIET_MS = 5_000;
const STALE_TIP = "The book is stale";
const STALE_UNSENT = "The book is stale; nothing sent";
const KIND_WORD: Record<Kind, string> = { limit: "Limit", stop: "Stop", stoplimit: "Stop limit" };

/** Each DOM's zoom, the ticks a row holds, kept in the kernel's settings by its pane's `place`. */
const DOM_KEY = "taji.dom";

const kindOf = (o: Order): Kind => (o.type === "Limit" ? "limit" : o.type === "Stop limit" ? "stoplimit" : "stop");

/** What a rung's buttons do: the ladder's latest acts, read when one is pressed, so a rung renders only when what it shows changes. */
type Hands = {
  limitAt(side: Side, px: number, stop: boolean): void;
  aim(at: { side: Side; row: number } | null, meta?: boolean): void;
  cancel(o: Order): void;
  grab(event: PointerEvent<HTMLElement>, o: Order, row: number): void;
  move(event: PointerEvent): void;
  drop(): void;
  letGo(): void;
};

export default function Ladder({ deskId, chart, place }: DockProps & { place: string }) {
  const compact = useCompact();
  const view = useNode<{ symbol: string | null }>(chart ? `${chart}/view` : null);
  // No chart is known only once the desk's layout answers: until then the focused chart is undecided, not none.
  const layout = useNode<unknown>(deskId ? `desk/${deskId}/layout` : null);
  const placed = chart !== null || deskId === null || layout.data !== undefined;
  const item = view.data?.symbol ?? null;
  /** The item is what the kernel takes; the symbol, its text, is what the venue's rows and a person read. */
  const symbol = item === null ? null : textOf(item);
  const history = useBarsPick(chart, (node) => node?.rows);
  const instrument = useBarsPick(chart, (_, wire) => wire);
  const loaded = history !== undefined || instrument !== undefined;
  const spec = useMemo(() => specOf(instrument), [instrument]);
  // A tick rewrites the history's last row in place: the rows before it are read again only on a history frame or a new
  // bar (its count), the last on each render.
  const count = history?.length ?? 0;
  const settled = useMemo(() => precision(history?.slice(0, count - 1) ?? [], spec), [history, count, spec]);
  const streamed = item && loaded ? item : null;
  const [per, setPer] = useState(() => perOf(setting(DOM_KEY, {}), place));
  // A zoom change is make-before-break: the zoom last drawn keeps its stream and rows until the new one's first frame.
  const [shown, setShown] = useState(per);
  const wanted = useTicks("depth", streamed, { ticks: per });
  const kept = useTicks("depth", streamed, { ticks: shown });
  const keeping = shown !== per && wanted.rows.length === 0 && wanted.lapsed === null && !wanted.refused && kept.rows.length > 0;
  if (shown !== per && !keeping) setShown(per);
  const depth = keeping ? kept : wanted;
  const pin = useContext(PaneSource)?.provider ?? null;
  // On Auto the kernel's reason is each linked provider's own, a list of them.
  const unserved = pin === null && (depth.refused?.body as { error?: string } | null)?.error === "not_served";
  const book = bookFeed(depth.rows);
  const venue = depth.scope?.venues?.length === 1 ? depth.scope.venues[0]! : null;
  // A book not heard from, or whose feed is lost, is not one to trade against: its cells refuse, its sizes dim.
  const frozen = book.feed === "stale" || book.feed === "lost";
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (book.feed !== "stale") return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [book.feed]);
  const prints = useTicks("trades", streamed);
  // The kernel judges a feed by when its provider last heard anything, so one whose rows stop reads live: the age of the
  // last row here says so.
  const [quiet, setQuiet] = useState<number | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a print is a row heard too
  useEffect(() => {
    setQuiet(null);
    if (depth.rows.length === 0) return;
    const heard = Date.now();
    const timer = setInterval(() => {
      const age = Date.now() - heard;
      if (age >= QUIET_MS) setQuiet(Math.round(age / 1000));
    }, 1000);
    return () => clearInterval(timer);
  }, [depth.rows, prints.rows]);
  /** The ticks a drawn row holds: the zoom the rows were served at. */
  const grid = keeping ? shown : per;
  const quote = useQuote(item ?? "", streamed !== null);
  const day = useDayQuote(streamed);
  const zone = useDisplayTz();

  const stage = useStage();
  const rule = useBookAccount(spec.class);
  const base = rule ? `trading/${rule.id}` : null;
  const working = useNode<unknown>(base && `${base}/orders?working=1`).data;
  const on = useMemo(() => orderList(working).map(orderOf).filter((o) => o.symbol === symbol), [working, symbol]);
  const mine = useMemo(() => on.filter((o) => o.cancelable && !o.held), [on]);
  const [buys, sells] = useMemo(() => [mine.filter((o) => o.side === "Buy"), mine.filter((o) => o.side === "Sell")], [mine]);
  const [held] = usePositions(rule ? [rule.id] : []);
  const oneClick = useTradingSettings().one_click;
  // The DOM keeps a quantity per symbol; one never typed starts at the instrument's default.
  const [qtys, setQtys] = useState<Record<string, string>>({});
  const [tif, setTif] = useState<string | null>(null);
  const [hover, setHover] = useState<{ side: Side; row: number } | null>(null);
  const [searching, setSearching] = useState(0);
  const [meta, setMeta] = useState(false);
  const [drag, setDrag] = useState<{ order: Order; from: number; to: number } | null>(null);
  const [asked, setAsked] = useState<{ asked: Asked; go: () => Promise<void>; over: string } | null>(null);
  const [said, setSaid] = useScoped<string | null>(symbol, null);
  /** Ends the last act's listen for its refusal, on its symbol: a newer act's is the one heard. */
  const listening = useRef<{ symbol: string | null; end: () => void } | null>(null);
  /** ⌘-wheel travel not yet a zoom step: a trackpad's many small turns make one. */
  const spun = useRef(0);
  /** The wheel's travel not yet a row. */
  const turned = useRef<Rolled>({ px: 0, at: 0 });
  /** An order act is out: another posts nothing until it ends. */
  const acting = useRef(false);
  const hands = useRef<Hands>(null!);

  /** The rows, mounted once the symbol's bars or instrument are loaded. */
  const [region, setRegion] = useState<HTMLDivElement | null>(null);
  const [n, setN] = useState(0);
  useLayoutEffect(() => {
    const el = region;
    if (!el) return;
    const fit = () => setN(Math.max(1, Math.floor(el.clientHeight / (compact === "compact" ? TOUCH_ROW : ROW))));
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(el);
    return () => watch.disconnect();
  }, [region, compact]);

  // `null` follows the last: the ladder recentres on it once it leaves the rows, never while the pointer is over them (a
  // click lands on the price it aimed at) and on the pointer's leaving. A wheel turn or the lock holds the rows.
  const [pinned, setPinned] = useScoped<number | null>(symbol, null);
  const [inside, setInside] = useScoped(symbol, false);
  const followed = useRef<{ symbol: string | null; at: number } | null>(null);
  // Leaving a symbol, or the ladder, ends its act's listen for a refusal.
  useEffect(
    () => () => {
      if (listening.current?.symbol === symbol) listening.current.end();
    },
    [symbol],
  );
  // ⌘ held over a bar turns its limit into a stop.
  useEffect(() => {
    const key = (event: KeyboardEvent) => setMeta(event.metaKey);
    window.addEventListener("keydown", key);
    window.addEventListener("keyup", key);
    return () => {
      window.removeEventListener("keydown", key);
      window.removeEventListener("keyup", key);
    };
  }, []);

  // A failed reread over a held view keeps the ladder: only a view never answered says its refusal.
  const unread = view.error && view.data === undefined ? view.error : !placed ? layout.error : null;
  if (unread) {
    return (
      <div className="center" data-eid="ladder">
        <span className="t-state">{unread instanceof Refused ? refusalLine(unread.status, unread.body) : unread.message}</span>
      </div>
    );
  }
  // Only an answered layout and view say there is no chart: while either is read the ladder draws its empty book.
  if ((!chart && placed) || (view.data !== undefined && symbol === null)) {
    return (
      <div className="center" data-eid="ladder">
        <span className="t-state">No chart</span>
      </div>
    );
  }
  if (chart === null || symbol === null || !loaded) {
    return (
      <div className="dom" data-eid="ladder" data-pending data-touch={compact === "compact" || undefined}>
        <div className="dm-head" data-eid="ladder.head" />
        <div className="dm-rows" data-eid="ladder.rows" />
      </div>
    );
  }


  const printed = prints.lapsed === null ? Number(prints.rows[0]?.price ?? NaN) : NaN;
  // A delayed print is drawn, marked, but is never the live last an order is priced off.
  const liveLast = Number.isFinite(printed) && prints.delay === null ? printed : quote.delayed || quote.stale ? null : (quote.trade?.price ?? null);
  const last = liveLast ?? (Number.isFinite(printed) ? printed : null) ?? history?.at(-1)?.c ?? null;
  const late = prints.delay ?? (quote.delayed ? (quote.delay ?? { provider: null, delay_s: null }) : null);
  const dom = domTick(spec, Math.max(settled, precision(history?.slice(-1) ?? [], spec)), last);
  // Served rows sit on the kernel's grid, which may not be the DOM's own: a row's `step` is that grid times its ticks.
  const step = Number(depth.rows.find((row) => row.step != null)?.step);
  const gridTick = step > 0 ? Number((step / grid).toFixed(10)) : null;
  const { tick, digits } = gridTick === null ? dom : { tick: gridTick, digits: Math.max(dom.digits, decimalsOf(gridTick)) };
  const qty = qtyOf(qtys, symbol, spec);
  const deep = served(depth.rows, tick);
  // With no depth the quote's best bid and ask sizes stand, each on its row.
  const quoted = (px: number | null, n: number | null) => new Map<number, number>(px === null || n === null ? [] : [[rowOf(px, tick, grid), n]]);
  const grouped = deep.bids.size === 0 && deep.asks.size === 0 ? { bids: quoted(quote.bid, quote.bidSize), asks: quoted(quote.ask, quote.askSize) } : deep;
  const bestBid = quote.bid === null ? null : snap(quote.bid, tick);
  const bestAsk = quote.ask === null ? null : snap(quote.ask, tick);
  const spot = last === null ? null : snap(last, tick);
  const spotRow = spot === null ? null : rowOf(spot, tick, grid);

  let at = pinned;
  if (at === null && spot !== null) {
    const was = followed.current?.symbol === symbol ? followed.current.at : null;
    const showing = was === null ? [] : ladder(was, tick, grid, n);
    at = was === null || (!inside && !showing.includes(spotRow!)) ? spot : was;
    followed.current = { symbol, at };
  }
  // Under a refused pick the quote's sizes would be another provider's.
  const rows = at === null || n === 0 || (depth.refused && pin !== null) ? [] : ladder(at, tick, grid, n);
  /** The largest size shown, every bar's full length: one variable on the rows, so a new one renders no rung. */
  const peak = Math.max(0, ...rows.flatMap((row) => [grouped.bids.get(row) ?? 0, grouped.asks.get(row) ?? 0])) || 1;

  const position = held?.rows.find((p) => p.symbol === symbol && Number(p.net) !== 0) ?? null;
  const long = position !== null && Number(position.net) > 0;
  const entry = position?.basis ? snap(Number(position.basis), tick) : null;

  const tifs = spec.class === "crypto" ? ["gtc", "ioc"] : ["day", "gtc"];
  const tifNow = tif !== null && tifs.includes(tif) ? tif : tifs[0]!;
  const live = rule?.live ?? false;
  const fmt = (px: number) => fmtPrice(px, spec, digits);
  const why = stage === null ? STAGE_LOADING : rule === null ? `No ${stage} account trades ${spec.class}` : liveLast === null ? "No live last price" : undefined;

  const ok = rule !== null && liveLast !== null;
  const over = askedOver(symbol, rule?.id ?? null, position);
  // A confirm asked over another symbol, row or position is gone.
  if (asked && asked.over !== over) setAsked(null);
  /** Each post in turn (`postEach`) and the orders read again, not awaited; an act while one is out posts nothing. */
  const act = async (posts: Post[], ask?: () => void) => {
    if (acting.current) return null;
    acting.current = true;
    try {
      const refused = await postEach((post) => send(post, { worded: true }), posts, ask);
      if (base) void invalidate(`${base}/orders`);
      return refused;
    } finally {
      acting.current = false;
    }
  };
  const acts = domActs({
    symbol: item!,
    oneClick,
    trade: async (fields, place, staged) => {
      if (!ok) return { refused: why ?? "No price to trade at yet", id: null };
      let id: string | null = null;
      const refused = await trade(rule.id, { symbol: item!, spot: snap(liveLast, tick).toFixed(digits), live, ...fields }, place ? "one_click" : "none", staged, (placed) => (id = placed));
      return { refused, id };
    },
    listen: () => {
      listening.current?.end();
      const queue: Heard[] = [];
      let wake = () => {};
      let over = false;
      const end = () => {
        over = true;
        stop();
        clearTimeout(timer);
        if (listening.current?.end === end) listening.current = null;
        wake();
      };
      const stop = onFrame((event, { path, err }) => {
        if (!base || !path?.startsWith(`${base}/`)) return;
        queue.push({ event, tail: path.slice(base.length + 1), err: sentence(err ?? "") });
        wake();
      });
      const timer = setTimeout(end, REFUSAL_MS);
      listening.current = { symbol, end };
      return {
        end,
        next: async () => {
          while (queue.length === 0 && !over) await new Promise<void>((woke) => (wake = woke));
          return queue.shift() ?? null;
        },
      };
    },
    rests: async (id, price) => {
      const node = (await read(`${base}/orders/${id}`, AbortSignal.timeout(PLACE_BUDGET_MS)).catch(() => null)) as { line_state?: string; price_now?: string | null } | null;
      return node?.line_state === "WORKING" && Number(node.price_now) === Number(price);
    },
    follow: () => rule && stageBook(rule.id, stage),
    working: async (list) => {
      const now = (await read(`${base}/orders?working=1`, AbortSignal.timeout(PLACE_BUDGET_MS)).catch(() => null)) as { rows?: Record<string, unknown>[] } | null;
      if (!Array.isArray(now?.rows)) return null;
      const keys = new Set(list.map((o) => o.key));
      return now.rows.map(orderOf).filter((o) => o.cancelable && keys.has(o.key));
    },
    cancel: (list, ask) => (rule ? act(list.map((o) => cancelOrder(rule.id, o.key)), ask) : Promise.resolve(null)),
    exit: (which, ask) => (rule && position ? act([(which === "close" ? closePosition : reversePosition)(rule.id, symbol, live, position.net)], ask) : Promise.resolve(null)),
    ask: (asked, go) => setAsked({ asked, go, over }),
    say: setSaid,
  });
  const limitAt = (side: Side, px: number, stop: boolean) =>
    void acts.send({ side, price: px.toFixed(digits), order_type: stop ? "stop" : "limit", qty, tif: tifNow.toUpperCase() });
  const market = (side: Side) => {
    const px = (side === "buy" ? bestAsk : bestBid) ?? spot;
    if (px !== null) void acts.send({ side, price: px.toFixed(digits), order_type: "market", qty });
  };
  /** The quantity a step of the instrument's lot either way, never to zero or under. */
  const stepQty = (by: 1 | -1) => {
    const lot = spec.qty_step ?? spec.min_qty ?? "1";
    const next = sum([qty, by > 0 ? lot : `-${lot}`]);
    if (next !== null && Number(next) > 0) setQtys({ ...qtys, [symbol]: next });
  };
  const zoom = (by: 1 | -1) => {
    const next = zoomed(per, by);
    setPer(next);
    keep(DOM_KEY, keptPer(setting(DOM_KEY, {}), place, next));
  };

  const wheel = (event: WheelEvent) => {
    if (event.metaKey) {
      spun.current += event.deltaY;
      if (Math.abs(spun.current) < ROW) return;
      zoom(spun.current > 0 ? 1 : -1);
      spun.current = 0;
      return;
    }
    if (at === null || event.deltaY === 0) return;
    const next = rolled(turned.current, event.deltaY, event.timeStamp, ROW);
    turned.current = next;
    // Off the rows as last set, not as drawn: two turns may land before one render.
    if (next.rows !== 0) setPinned((was) => Math.max(tick, snap((was ?? at) - next.rows * grid * tick, tick)));
  };
  const rowUnder = (event: PointerEvent) => {
    const row = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>(".dm-row");
    return row ? Number(row.dataset.price) : null;
  };
  const grab = (event: PointerEvent<HTMLElement>, order: Order, from: number) => {
    if (!movable(order)) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    setDrag({ order, from, to: from });
  };
  const move = (event: PointerEvent) => {
    const row = drag && rowUnder(event);
    if (drag && row !== null && row !== drag.to) setDrag({ ...drag, to: row });
  };
  const drop = () => {
    if (drag === null) return;
    setDrag(null);
    if (frozen) return setSaid(STALE_UNSENT);
    if (drag.to !== drag.from) void acts.reprice(drag.order, edge(drag.to, tick, grid, drag.order.side === "Buy" ? "buy" : "sell").toFixed(digits));
  };

  hands.current = {
    limitAt,
    aim: (at, metaKey) => {
      setHover(at);
      if (metaKey !== undefined) setMeta(metaKey);
    },
    cancel: (o) => void acts.cancel([o]),
    grab,
    move,
    drop,
    letGo: () => setDrag(null),
  };

  // An order past the rows: an arrow at that edge of its side, which scrolls to it.
  const [top, foot] = [rows[0], rows.at(-1)];
  const arrows = (["buy", "sell"] as const).flatMap((side) =>
    (["up", "down"] as const).flatMap((way) => {
      const past = (side === "buy" ? buys : sells)
        .map((o) => ({ o, px: restsAt(o, tick) }))
        .filter(({ px }) => px !== null && top !== undefined && foot !== undefined && (way === "up" ? rowOf(px, tick, grid) > top : rowOf(px, tick, grid) < foot));
      const near = past.sort((a, b) => (way === "up" ? a.px! - b.px! : b.px! - a.px!))[0];
      return near
        ? [
            <button
              type="button"
              key={`${side}${way}`}
              className={`dm-off ${side} ${way} ${kindOf(near.o)}`}
              data-eid="ladder.off"
              aria-label={`Scroll to the ${near.o.side.toLowerCase()} order at ${fmt(near.px!)}`}
              onClick={() => setPinned(near.px)}
            />,
          ]
        : [];
    }),
  );

  const asking = asked && confirmOf(asked.asked, position, on);
  const moved = day ? lastMove(day) : null;
  const nothingHeld = position ? undefined : "Nothing held";
  return (
    <div className="dom" data-eid="ladder" data-touch={compact === "compact" || undefined}>
      <div className="dm-head" data-eid="ladder.head">
        <div className="dm-quote">
          <button type="button" className="dm-symbol" data-eid="ladder.symbol" aria-label={`Change symbol, ${symbol}`} data-tip="Change symbol" onClick={() => setSearching(searching + 1)}>
            <Search size={14} strokeWidth={1.75} aria-hidden />
            {symbol}
          </button>
          <span className="dm-lastpx num" data-eid="ladder.last" data-off={quoteOff(quote) || undefined} data-tip={quoteAt(quote, zone)}>
            {last === null ? "—" : fmt(last)}
          </span>
          <span className={`dm-change num ${hue(moved?.change ?? null) ?? ""}`} data-eid="ladder.change">
            {moved?.change == null ? "—" : `${cents(moved.change, true)} (${cents(moved.pct, true)}%)`}
          </span>
          {venue !== null && (
            <span className="dm-change" data-eid="ladder.venue" data-tip="The book sums one venue's orders">
              1 venue · {venue}
            </span>
          )}
        </div>
        <div className="dm-source">
          <SourceMark eid="ladder.source" product="depth" item={item} by={[depth.provider ?? quote.delay?.provider ?? quote.provider]} delay={late ?? depth.delay} />
        </div>
        <div className="dm-status">
          <dl className="dm-pnl">
            <div data-eid="ladder.open_pnl">
              <dt>Open P&amp;L</dt>
              <dd className={`num ${hue(position?.unrealized ?? null) ?? ""}`} data-liveness={position ? markNote(position)?.liveness : undefined}>
                {position ? cents(position.unrealized, true) : "—"}
                {position && <MarkChip note={markNote(position)} />}
              </dd>
            </div>
            <div data-eid="ladder.day_pnl">
              <dt tabIndex={0} data-tip={TODAY_TIP}>Day P&amp;L</dt>
              <dd className={`num ${hue(position?.day_pnl ?? null) ?? ""}`}>{position ? cents(position.day_pnl, true) : "—"}</dd>
            </div>
          </dl>
          <div className="dm-held">
            <span className="num" data-eid="ladder.position">
              {position ? `${qtyText(position.net)} @ ${price(position.basis)}` : "No position"}
            </span>
            <span className="dm-count" data-eid="ladder.orders">
              {mine.length === 0 ? "No orders" : mine.length === 1 ? "1 order" : `${mine.length} orders`}
            </span>
            <IconAct label="Cancel all" eid="ladder.cancel_all" icon={ListX} disabled={mine.length === 0} tip={mine.length ? undefined : "No working orders"} onClick={() => void acts.cancel(mine)} />
          </div>
        </div>
        <div className="dm-exits">
          {/* Where the DOM's orders go: the chip's pick where it trades the class, else the row that does, named either way. */}
          <OrderTo row={rule} live={live} routing={false} eid="ladder.to" />
          <Act eid="ladder.flatten" disabled={position === null || rule === null} data-tip={nothingHeld} onClick={() => void acts.exit("close")}>
            Flatten
          </Act>
          <Act eid="ladder.reverse" disabled={position === null || rule === null} data-tip={nothingHeld} onClick={() => void acts.exit("reverse")}>
            Reverse
          </Act>
        </div>
      </div>
      <div className="dm-acts" data-eid="ladder.acts">
        <button type="button" className="dm-mkt buy" data-eid="ladder.buy" disabled={rule === null} data-tip={why} onClick={() => market("buy")}>
          Buy Mkt
        </button>
        <span className="dm-stepper">
          <IconAct label="Less" eid="ladder.qty_down" icon={Minus} onClick={() => stepQty(-1)} />
          <input
            className="dm-qty num"
            data-eid="ladder.qty"
            inputMode="decimal"
            aria-label={spec.class === "crypto" ? "Units" : spec.class === "equity" ? "Shares" : "Contracts"}
            value={qty}
            onChange={(event) => setQtys({ ...qtys, [symbol]: event.target.value })}
          />
          <IconAct label="More" eid="ladder.qty_up" icon={Plus} onClick={() => stepQty(1)} />
        </span>
        <button type="button" className="dm-mkt sell" data-eid="ladder.sell" disabled={rule === null} data-tip={why} onClick={() => market("sell")}>
          Sell Mkt
        </button>
      </div>
      {quiet !== null && !frozen && (
        <p className="dm-said" data-eid="ladder.quiet" data-feed="quiet">
          No book update for {quiet} s
        </p>
      )}
      {book.feed !== null && (quiet === null || frozen) && (
        <p className="dm-said" data-eid={frozen ? "ladder.stale" : "ladder.behind"} data-feed={book.feed}>
          {book.feed === "behind"
            ? "The feed is behind"
            : book.feed === "lost"
              ? `Feed lost: the book is as of ${book.confirmed === null ? "an unknown time" : clock(book.confirmed, zone)}`
              : `The book is stale: last update ${book.confirmed === null ? "?" : Math.max(0, Math.round((now - book.confirmed) / 1000))} s ago`}
        </p>
      )}
      {depth.refused && (
        <p className="dm-said" data-eid="ladder.refused" data-feed={unserved ? "none" : undefined}>
          {unserved ? `No linked source streams a book for ${symbol}` : sentence(depth.refused.body)}
          {unserved && (
            <Act eid="ladder.link" onClick={() => openView("connections")}>
              Link a source
            </Act>
          )}
        </p>
      )}
      {said ? (
        <p className="dm-said">{said}</p>
      ) : (
        depth.lapsed !== null && (
          <p className="dm-said" data-eid="ladder.lapsed">
            The book lapsed ({depth.lapsed}): the quote's best bid and ask
          </p>
        )
      )}
      <div className="dm-rows" data-eid="ladder.rows" data-stale={frozen || undefined} style={{ "--peak": peak } as CSSProperties} ref={setRegion} onWheel={wheel} onPointerEnter={() => setInside(true)} onPointerLeave={() => setInside(false)}>
        {rows.map((row) => {
          const hovered = hover?.row === row ? hover.side : null;
          const isSpot = row === spotRow;
          const isEntry = entry !== null && rowOf(entry, tick, grid) === row;
          return (
            <Rung
              key={row}
              row={row}
              tick={tick}
              per={grid}
              digits={digits}
              spec={spec}
              bid={grouped.bids.get(row)}
              ask={grouped.asks.get(row)}
              buys={buys}
              sells={sells}
              hover={hovered}
              aimed={drag === null ? hovered : null}
              meta={hovered !== null && meta}
              spot={isSpot ? spot : null}
              lapsed={isSpot && liveLast === null ? prints.lapsed : null}
              delayed={isSpot && liveLast === null && prints.lapsed === null ? late : null}
              entry={isEntry ? entry : null}
              pos={isEntry ? (long ? "long" : "short") : undefined}
              drop={drag !== null && drag.to === row && drag.to !== drag.from}
              off={rule === null || frozen}
              why={frozen && rule !== null ? STALE_TIP : why}
              hands={hands}
            />
          );
        })}
        {arrows}
      </div>
      <div className="dm-foot" data-eid="ladder.foot">
        <Dropdown value={tifNow} options={tifs.map((one) => ({ value: one, label: TIF_WORD[one] ?? one }))} onValueChange={setTif} eid="ladder.tif" label="Time in force" tip="Time in force" />
        <IconAct
          label={pinned === null ? "Hold the rows" : "Follow the last"}
          eid="ladder.lock"
          icon={pinned === null ? Lock : LockOpen}
          onClick={() => setPinned(pinned === null ? at : null)}
        />
        <span className="dm-zoom">
          <IconAct label="Zoom out" eid="ladder.zoom_out" icon={Minus} disabled={per === ZOOM.at(-1)} onClick={() => zoom(1)} />
          <span className="num" data-eid="ladder.zoom" data-tip={per === 1 ? "1 tick a row" : `${per} ticks a row`}>
            {fmt(per * tick)}
          </span>
          <IconAct label="Zoom in" eid="ladder.zoom_in" icon={Plus} disabled={per === 1} onClick={() => zoom(-1)} />
        </span>
      </div>
      {searching > 0 && <SymbolSearch chart={chart} item={item} open={{ key: "", n: searching }} onClose={() => setSearching(0)} />}
      {asking && (
        <OrderConfirm
          open
          onClose={() => setAsked(null)}
          onConfirm={async () => {
            if (asked) await asked.go();
            setAsked(null);
          }}
          title={asking.title}
          eid="ladder.confirm"
          keep={asking.keep}
          act={asking.act}
          tone={asking.tone}
        >
          {asking.lines.map((line) => (
            <div key={line} className="num">
              {line}
            </div>
          ))}
        </OrderConfirm>
      )}
    </div>
  );
}

/** The time of day `at` ms names, in `zone`. */
const clock = (at: number, zone: string) => new Intl.DateTimeFormat("en-GB", { timeZone: zone, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(at);

/** An order's resting price on the ladder's grid, null where it names none. */
const restsAt = (o: Order, tick: number) => {
  const px = o.type === "Limit" ? o.limit : o.stop;
  return px === null ? null : snap(Number(px), tick);
};

/**
 * One row: its bid and ask bars, each side's orders and the price between. Memoised, so a print or a book update renders
 * only the rungs whose sizes, last, hover or orders it changed; every prop is a value or held whole by the ladder.
 */
const Rung = memo(function Rung({
  row,
  tick,
  per,
  digits,
  spec,
  bid,
  ask,
  buys,
  sells,
  hover,
  aimed,
  meta,
  spot,
  lapsed,
  delayed,
  entry,
  pos,
  drop,
  off,
  why,
  hands,
}: {
  row: number;
  tick: number;
  per: number;
  digits: number;
  spec: Spec;
  bid: number | undefined;
  ask: number | undefined;
  buys: Order[];
  sells: Order[];
  /** The side hovered in this row; `aimed` the same while no chip is dragged, whose exact price the price column names. */
  hover: Side | null;
  aimed: Side | null;
  meta: boolean;
  /** The last, snapped, in its row alone; `lapsed` and `delayed` (who and how late, `undefined` unsaid) why it is no live one. */
  spot: number | null;
  lapsed: string | null;
  delayed: Quote["delay"] | null;
  /** The position's average price, in its row alone. */
  entry: number | null;
  pos: "long" | "short" | undefined;
  drop: boolean;
  off: boolean;
  why: string | undefined;
  hands: RefObject<Hands>;
}) {
  const fmt = (px: number) => fmtPrice(px, spec, digits);

  // An order sits in the row holding its own price, which its chip names; a second in one row stacks collapsed until the side is hovered.
  const chips = (side: "Buy" | "Sell") => {
    const here = (side === "Buy" ? buys : sells).flatMap((o) => {
      const px = restsAt(o, tick);
      return px !== null && rowOf(px, tick, per) === row ? [{ o, px }] : [];
    });
    if (here.length === 0) return null;
    return (
      <span className="dm-chips">
        {here.map(({ o, px }, i) => {
        const kind = kindOf(o);
        const words = `${side} ${KIND_WORD[kind].toLowerCase()} ${qtyText(o.resting)} at ${fmt(px)}`;
        return (
          <span key={o.key} className={`dm-chip ${kind}`} data-eid="ladder.order" data-key={o.key} data-price={px.toFixed(digits)} data-collapsed={i > 0 || undefined}>
            <button type="button" className="dm-x" data-eid="ladder.cancel" aria-label={`Cancel ${words}`} onClick={() => hands.current.cancel(o)}>
              <X size={9} strokeWidth={2} aria-hidden />
            </button>
            <span
              className="dm-q"
              data-eid="ladder.drag"
              data-fixed={!movable(o) || undefined}
              data-tip={movable(o) ? `${words}: drag to another row` : words}
              onPointerDown={(event) => hands.current.grab(event, o, row)}
              onPointerMove={(event) => hands.current.move(event)}
              onPointerUp={() => hands.current.drop()}
              onPointerCancel={() => hands.current.letGo()}
            >
              {qtyText(o.resting)}
            </span>
          </span>
        );
        })}
      </span>
    );
  };
  const cell = (side: Side) => {
    const n = side === "buy" ? bid : ask;
    const on = hover === side;
    const cls = side === "buy" ? "bid" : "ask";
    const px = edge(row, tick, per, side);
    return (
      <button
        type="button"
        className={`dm-cell ${cls}`}
        data-eid={side === "buy" ? "ladder.bid" : "ladder.ask"}
        data-price={px.toFixed(digits)}
        data-hover={on || undefined}
        aria-label={`${side === "buy" ? "Buy" : "Sell"} ${on && meta ? "stop" : "limit"} at ${fmt(px)}${n === undefined ? "" : `, ${size(n)} resting`}`}
        disabled={off}
        data-tip={why}
        onPointerEnter={(event) => hands.current.aim({ side, row }, event.metaKey)}
        onPointerLeave={() => hands.current.aim(null)}
        onClick={(event) => hands.current.limitAt(side, px, event.metaKey)}
      >
        {n !== undefined && (
          <span className="dm-run" style={{ "--n": n } as CSSProperties}>
            <i className="dm-bar" />
            <span className="dm-size">{sizeText(n)}</span>
          </span>
        )}
      </button>
    );
  };
  /** A row's side: its bar, and its orders' chips, which push the bar and size inward so neither hides under them. */
  const half = (side: Side) => {
    const held = chips(side === "buy" ? "Buy" : "Sell");
    return (
      <div className={`dm-side ${side === "buy" ? "bid" : "ask"}`} data-chips={held !== null || undefined}>
        {cell(side)}
        {held}
      </div>
    );
  };
  return (
    <div className="dm-row" data-eid="ladder.row" data-price={row.toFixed(digits)} data-last={spot !== null || undefined} data-pos={pos} data-drop={drop || undefined}>
      {half("buy")}
      {/* The price column: the exact price a hovered bar places at, else the last as a chip in its row, else the row's price. */}
      <span className="dm-px" data-eid="ladder.price" data-aimed={aimed ?? undefined} data-tip={entry !== null ? `Average price ${fmt(entry)}` : undefined}>
        {aimed ? (
          <>
            <b className="dm-kind">{meta ? "Stop" : "Limit"}</b>
            {fmt(edge(row, tick, per, aimed))}
          </>
        ) : spot !== null ? (
          <>
            <span className="dm-last" data-eid="ladder.last_chip">
              {fmt(spot)}
            </span>
            {lapsed !== null ? <OffChip eid="ladder.last_off" lapsed why={lapsed} short /> : delayed !== null && <DelayedChip eid="ladder.last_delayed" delay={delayed} short />}
          </>
        ) : (
          fmt(row)
        )}
      </span>
      {half("sell")}
    </div>
  );
});
