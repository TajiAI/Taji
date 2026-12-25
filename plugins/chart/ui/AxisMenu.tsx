// The price axis's +: an alert, an order or a line at the price under the
// crosshair, else under the pointer on the + or its tag, printed as the instrument
// prints it. The alert row opens the Create alert dialog at the price. An order row stages the kernel's draft, so its take and stop chips and the
// ticket appear at once; the ticket's Submit (and in Live its Confirm) places, or
// with One-click trading on the row places it (`trade/oneclick.ts`).
// With All picked the row asks the router within the stage first. An equity's
// size is the staged draft's on the rule's row, else the instrument's
// `min_qty`, else 1; opening the menu writes nothing. A pair offers the limit
// alone. An order names the instrument the kernel says the chart trades as
// (`instrument.trades_as`), posted verbatim: a roll (`@NQ`) its contract, its
// rows naming it (`Buy 1 NQZ26 @ …`); until the kernel reads it the foot reads
// that it is finding it, and with none it says why and opens the search on the
// root's contracts. What else trades as nothing here (an index, a spread, a
// future option, ordered from its chain) offers no order at all. The plot's context menu offers the same order rows,
// the trading keys their market and limit orders (`useChartOrders`).
import { Menu } from "@base-ui/react/menu";
import { Search } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Alert as AlertGlyph } from "@taji/kit/shell/tbglyphs";
import { BuyRow, HorizontalLine, OrderAdd, SellRow } from "@taji/kit/ui/glyphs";
import { type LinkNode, STAGE_LOADING, useNode, useStage, verb } from "@taji/plugin";
import { chooseBook, useBookAccount, useBookPick, trade, SymbolSearch, type Place, bookRows } from "@taji/plugin/window";
import { textOf } from "@taji/kit/state/item";
import { useRefused } from "@taji/kit/state/link";
import { orderKind } from "@taji/kit/trade/kind";
import { refusalLine } from "@taji/kit/trade/refusal";
import { sidePrice, type Quoted } from "@taji/kit/trade/rules";
import { faced, type DraftNode, type TicketRead } from "@taji/kit/trade/ticket";
import { openAlert } from "./AlertDialog";
import { Item, Sep } from "@taji/kit/chart/ctxmenu";
import { fmtPrice, occOption, orderTick, orderedItem, rootOf, type KernelInstrument, type Spec } from "@taji/kit/chart/instrument";
import type { Signal } from "./frames";
import Float from "@taji/kit/ui/Float";
import { flag } from "./flag";

export type OrderRow = "limit" | "stop";

/** The wire's `OrderKind` for this order on this instrument. */
const kindFor = (inst: KernelInstrument, kind: OrderRow | "market", side: "Buy" | "Sell", px: string, qty: string) =>
  orderKind({
    instrument: inst,
    side,
    qty,
    entry: kind === "limit" ? { Limit: px } : kind === "stop" ? { Stop: px } : "Market",
    // A pair trades around the clock: a day order has no day to end with.
    tif: "Crypto" in inst ? "Gtc" : "Day",
  });

/** A price scale: the y a price draws at, and back. */
type Scale = { (price: number): number; invert: (y: number) => number };

/** `price` on `spec`'s order grid at that price. */
export function orderPrice(price: number, spec: Spec, digits: number): number {
  const step = orderTick(spec, digits, price);
  return Number((Math.round(price / step) * step).toFixed(digits));
}

/**
 * The + held off the pointer's y (the menu open, or the pointer on the + or its tag, where the crosshair's y goes stale
 * once it leaves for the menu): the price there on chart `on` (its symbol and interval), so a rescale (a live tick, the
 * ticket opening) moves the + with it.
 */
export type Held = { price: number; on: string };
export const hold = (y: number, scale: Scale, on: string): Held => ({ price: scale.invert(y), on });

/** What the + follows: the crosshair's y while one shows on the price pane, the + held, and the last's y. */
export type Follow = { py: number | null; held: Held | null; lastY: number };

/**
 * Where the + stands on chart `on` and the price it stands at, whose tick its tag reads, its rows stage and the
 * trading keys order at: the held price, else the crosshair's, else off at the last. A hold from another chart is
 * none; one off the price pane (`inPrice`) is off, so nothing orders from it.
 */
export function plusAt(f: Follow, scale: Scale, inPrice: (y: number) => boolean, on: string, spec: Spec, digits: number) {
  const held = f.held?.on === on ? f.held : null;
  const at = held
    ? { y: scale(held.price), price: held.price }
    : f.py !== null
      ? { y: f.py, price: scale.invert(f.py) }
      : null;
  if (at === null || !inPrice(at.y)) return { y: f.lastY, price: scale.invert(f.lastY), px: orderPrice(scale.invert(f.lastY), spec, digits), off: true };
  return { ...at, px: orderPrice(at.price, spec, digits), off: false };
}

/** A limit key's price: the + or crosshair price where the pointer is on the price pane, else the side's natural price (a buy's
 *  ask, a sell's bid, else the last trade), the last close only with no quote at all; null where that is not known (`last`). */
export const limitAt = (plus: ReturnType<typeof plusAt>, quote: Quoted, side: "Buy" | "Sell", last: number | null): number | null =>
  plus.off ? (sidePrice(quote, side === "Buy" ? "buy" : "sell") ?? (last === null ? null : plus.px)) : plus.px;

/** Why nothing takes its side or price from the last close: the chart draws a left series' bars until its load lands. */
const PRICE_LOADING = "The last price is still loading";

/** Above the last a limit sells and a stop buys; at or below it, the other way round. */
const sides = (px: number, last: number) =>
  px > last ? ({ limit: "Sell", stop: "Buy" } as const) : ({ limit: "Buy", stop: "Sell" } as const);

/**
 * The chart's order rows at a price: which kinds `item` offers, each row's
 * words, and the stage each posts, which answers a refusal line or null. `last`
 * answers null while the last close is not known.
 */
export function useChartOrders(item: string, spec: Spec, digits: number, last: () => number | null) {
  const symbol = textOf(item);
  const stage = useStage();
  const pick = useBookPick();
  const inst = spec.trades_as ?? null;
  const ordered = orderedItem(item, spec);
  const rule = useBookAccount(inst === null ? undefined : spec.class);
  const rows = bookRows(useNode<LinkNode>("link").data?.accounts ?? [], stage);
  const draft = useNode<DraftNode | null>(rule ? `trading/${rule.id}/draft` : null).data ?? null;
  const ticket = faced(useNode<TicketRead>(rule ? `trading/${rule.id}/ticket` : null).data);
  /** What the ticket shows: a staged ticket read and a draft, as `Ticket.tsx` reads them. */
  const open = draft !== null && ticket !== null;
  const kinds: OrderRow[] = inst === null ? [] : "Crypto" in inst ? ["limit"] : ["limit", "stop"];
  const size = inst !== null && "Equity" in inst ? (draft?.qty ?? "1") : (spec.min_qty ?? "1");
  const contracts = spec.class === "option" || spec.class === "future" || spec.class === "future_option";
  // A pair's lot is in its base: `Buy 1 DOGE`, not `1 DOGE/USD`.
  const unit = inst !== null && "Crypto" in inst ? inst.Crypto.pair.split("/")[0] : symbol;
  const lot = ordered !== item ? `${size} ${textOf(ordered)}` : contracts ? `${size} contract${size === "1" ? "" : "s"}` : `${size} ${unit}`;
  const live = stage === "live";
  const on = pick === "all" ? null : (rows.find((row) => row.id === pick) ?? null);
  /** Why no order row acts: the stage, and so the book, is not known yet, or the last, and so the side. */
  const wait = stage === null ? STAGE_LOADING : last() === null ? PRICE_LOADING : null;
  const down = useRefused("Orders");

  /** The side of a row at `px`, by the last; null while that is not known. */
  const sideOf = (kind: OrderRow, px: number) => {
    const now = last();
    return now === null ? null : sides(px, now)[kind];
  };
  const word = (kind: OrderRow, px: number) => {
    const side = sideOf(kind, px);
    return `${side === null ? "" : `${side} `}${lot} @ ${fmtPrice(px, spec, digits)} ${kind}`;
  };

  /**
   * `kind` at `px` on its side by the last, or on `by`, through One-click trading (`trade`): the ticket opens on
   * the draft, or with `place` (the setting's by default) places it. A null `px`, or no `by` and no last, sends nothing.
   */
  const order = async (kind: OrderRow | "market", px: number | null, by?: "Buy" | "Sell", place?: Place): Promise<string | null> => {
    if (inst === null) return null;
    if (stage === null) return `Not sent: ${STAGE_LOADING}`;
    const side = by ?? (px === null ? null : sideOf(kind === "market" ? "limit" : kind, px));
    if (px === null || side === null) return `Not sent: ${PRICE_LOADING}`;
    if (down.words !== null) return down.words;
    const text = px.toFixed(digits);
    let account = on?.id ?? null;
    if (account === null) {
      const routed = await verb(`trading/orders/${spec.class}/route`, { kind: kindFor(inst, kind, side, text, size), live });
      account = (routed.body as { account?: string } | null)?.account ?? null;
      if (routed.status !== 200 || account === null) return refusalLine(routed.status, routed.body);
    }
    // A market's reference is the quote it goes at, which the ticket's cost reads; a resting order's the last, or its own price while that is not known.
    const spot = kind === "market" ? text : (last() ?? px).toFixed(digits);
    const said = await trade(account, { symbol: ordered, price: text, spot, side: side === "Buy" ? "buy" : "sell", order_type: kind, live, qty: size }, place);
    if (said === null) chooseBook(account, stage);
    return said;
  };

  /** The ticket shut: the rule's draft cleared. */
  const shut = async () => void (rule && (await verb(`trading/${rule.id}/draft/clear`, {})));

  return { inst, rule, on, live, wait, kinds, sideOf, word, order, draft, open, shut };
}

export default function AxisMenu({
  deskId,
  chart,
  item,
  symbol,
  follow,
  cursor,
  last,
  scale,
  inPrice,
  on: chartOn,
  spec,
  digits,
}: {
  deskId: string;
  chart: string;
  /** The chart's item, which a verb takes, and its text as an order and a message say it. */
  item: string;
  symbol: string;
  /** What to follow, read on each of `cursor`'s frames. */
  follow: () => Follow;
  cursor: Signal;
  /** The last close now: a tick moves it without rendering the pane. Null while it is not known. */
  last: () => number | null;
  scale: Scale;
  /** Whether a y is on the price pane. */
  inPrice: (y: number) => boolean;
  /** The chart's symbol and interval, which a hold is of. */
  on: string;
  spec: Spec;
  /** The decimals an order price prints at. */
  digits: number;
}) {
  const orders = useChartOrders(item, spec, digits, last);
  const { inst, on, live, wait } = orders;

  const [open, setOpen] = useState(false);
  /** The + held where the menu opened: the pointer is on the menu, not the axis, while it is open. */
  const [at, setAt] = useState<Held | null>(null);
  const [said, setSaid] = useState<string | null>(null);
  const [picking, setPicking] = useState<{ key: string; n: number; chip: "future" } | null>(null);
  const plus = useRef<HTMLSpanElement>(null);

  const head = (spec.class === "option" && occOption(symbol)?.label) || symbol;

  /** Where the + stands and what its tag reads; while the menu is open, at the price it opened at. */
  const riding = () => {
    const f = follow();
    return plusAt(open ? { ...f, py: null, held: at } : f, scale, inPrice, chartOn, spec, digits);
  };
  const px = at === null ? (last() ?? 0) : orderPrice(at.price, spec, digits);
  const shown = fmtPrice(px, spec, digits);
  const cross = useRef<HTMLDivElement>(null);
  const tag = useRef<HTMLSpanElement>(null);
  const paint = useRef(() => {});
  paint.current = () => {
    const { y, px, off } = riding();
    // Off, it stands at the last.
    const words = off && last() === null ? null : fmtPrice(px, spec, digits);
    cross.current!.style.top = `${y}px`;
    cross.current!.classList.toggle("off", off);
    flag(cross.current!, "data-plus", !off);
    tag.current!.textContent = words;
    plus.current!.ariaLabel = `Alert, order or line${words === null ? "" : ` at ${words}`}`;
  };
  useLayoutEffect(() => paint.current());
  useLayoutEffect(() => {
    const chart = cross.current!.closest(".chart");
    return () => {
      if (chart) flag(chart, "data-plus", false);
    };
  }, []);
  useEffect(() => cursor.subscribe(() => paint.current()), [cursor]);

  /** `act` at the menu's price, refused once that price has left the price pane. */
  const run = async (act: () => Promise<string | null>) => {
    setSaid(null);
    setSaid(riding().off ? `${shown} is off the chart` : await act());
  };
  const hline = async () => {
    const colour = getComputedStyle(document.documentElement).getPropertyValue("--hline").trim();
    const answer = await verb(`${chart}/add_annotation`, {
      primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: px } } },
      style: { color: colour, opacity: 1, width: "thin", line_style: "solid" },
      scope: { kind: "desk" },
    });
    return answer.status === 200 ? null : refusalLine(answer.status, answer.body);
  };

  return (
    <>
      <Menu.Root
        open={open}
        onOpenChange={(next) => {
          const { price, off } = riding();
          if (next && off && last() === null) return setSaid(PRICE_LOADING);
          if (next) setAt({ price, on: chartOn });
          setOpen(next);
        }}
      >
        <div className="axcross" ref={cross}>
          <Menu.Trigger nativeButton={false} render={<span ref={plus} className="plus" data-eid="ch.axis.plus" aria-label="Alert, order or line" />}>
            <svg width="15" height="15" viewBox="0 0 15 15" fill="none" stroke="currentColor" aria-hidden>
              <circle cx="7.5" cy="7.5" r="7" />
              <path d="M4 7.5h7M7.5 4v7" />
            </svg>
          </Menu.Trigger>
          <span className="axtag" data-eid="ch.axis.cross" ref={tag} />
        </div>
        <Menu.Portal>
          {/* Under the +'s face (its target reaches 2px lower), its right edge flush with the +'s, shifted to stay in the window. */}
          <Menu.Positioner className="presets-layer" side="bottom" align="end" sideOffset={-1} collisionAvoidance={{ side: "shift", align: "shift", fallbackAxisSide: "none" }}>
            <Menu.Popup className="ctxmenu" render={(props) => <Float {...props} />} data-eid="ch.axis.menu">
              <div className="ctxbox">
                <Item icon={AlertGlyph} keys="alert" eid="ch.axis.menu.alert" onClick={() => void run(async () => (openAlert({ deskId, symbol: item, price: px, digits, step: orderTick(spec, digits, px) }), null))}>
                  {`Add alert on ${head} at ${shown}`}
                </Item>
                {orders.kinds.length > 0 && (
                  <>
                    <Sep />
                    {orders.kinds.map((kind) => {
                      const side = orders.sideOf(kind, px);
                      return (
                        // Only the limit row is keyed.
                        <Item key={kind} icon={side === null ? OrderAdd : side === "Buy" ? BuyRow : SellRow} keys={kind === "limit" && side ? (side === "Buy" ? "buyLimit" : "sellLimit") : undefined} eid={`ch.axis.menu.${kind}`} disabled={wait !== null} title={wait ?? undefined} onClick={() => void run(() => orders.order(kind, px))}>
                          {orders.word(kind, px)}
                        </Item>
                      );
                    })}
                    <Item icon={OrderAdd} eid="ch.axis.menu.order" disabled={wait !== null} title={wait ?? undefined} onClick={() => void run(() => orders.order("limit", px, undefined, "none"))}>
                      {`Add order on ${head} at ${shown}…`}
                    </Item>
                  </>
                )}
                <Sep />
                <Item icon={HorizontalLine} keys="hline" eid="ch.axis.menu.hline" onClick={() => void run(hline)}>
                  {`Draw horizontal line at ${shown}`}
                </Item>
                {/* Taji's own: which account the order rows reach, or why none. */}
                <Sep />
                <div className="axfoot" data-eid="ch.axis.menu.foot">
                  {inst === null && spec.class === "future" && spec.trades_as === undefined ? (
                    `Finding ${symbol}'s contract…`
                  ) : inst === null && spec.class === "future" ? (
                    <Menu.Item
                      data-slim
                      data-tip={spec.trades_as_why}
                      data-eid="ch.axis.menu.contracts"
                      onClick={() => {
                        setOpen(false);
                        setPicking((was) => ({ key: rootOf(symbol), n: (was?.n ?? 0) + 1, chip: "future" }));
                      }}
                    >
                      <Search size={14} strokeWidth={1.75} /> {symbol} charts only · pick a contract
                    </Menu.Item>
                  ) : inst === null ? (
                    (UNORDERABLE[spec.class] ?? "Not tradable from the chart")
                  ) : wait !== null ? (
                    wait
                  ) : on === null ? (
                    "Intelligent routing"
                  ) : (
                    <>
                      on {on.alias || on.brokerage}
                      {on.tail && <span className="num"> ····{on.tail}</span>}
                      {live && " · live"}
                    </>
                  )}
                </div>
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      <SymbolSearch chart={chart} item={item} open={picking} onClose={() => setPicking(null)} />
      {said && (
        <div className="axsaid" data-eid="ch.axis.said" data-tip={said}>
          {said}
        </div>
      )}
    </>
  );
}

/** Why a chart offers no order, by class. */
const UNORDERABLE: Partial<Record<Spec["class"], string>> = {
  index: "Index · not tradable",
  future_option: "Future option · not tradable from the chart",
};
