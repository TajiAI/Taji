// The book scoped to the charted symbol: one line of the kernel's merged row across every account of the stage
// (net, the blended average, unrealized, realized today, the shares a stop holds of all held) and Flatten, then, unless
// nothing is held, working or filled, three columns, each row naming its account: the symbol held by account, the working orders on it, each cancelable behind the panel's confirm, and today's fills of it.
// The merged figures and the legs are the kernel's (`trading/book`), one read so the legs always sum to the line above
// them; a list is the book's (`trading/book/orders`, `…/fills`) narrowed by the kernel to the charted item.
import { X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { type AccountRow, type LinkNode, bookPath, markNote, positionOf, useNode, type BookFill, type BookNode, type Stage } from "@taji/plugin";
import { cancelOrder, closePosition, refuse, type Post, bookRows, send } from "@taji/plugin/window";
import OrderConfirm from "@taji/kit/trade/Confirm";
import { said, words } from "@taji/kit/trade/refusal";
import { AccountFace, AccountShort, accountName, type Named } from "@taji/kit/book/AccountFace";
import { cancelConfirm, exitConfirm, orderAt, positionName, price, qty, withdrawnLines, type Asking } from "@taji/kit/book/rows";
import { order, orderList } from "@taji/kit/book/trades";
import { useScrollRegion } from "@taji/kit/ui/scrollRegion";
import { Pnl } from "./Trading";
import Act from "@taji/kit/ui/Act";

type Ask = (asking: Asking, row: { acct: AccountRow; symbol: string }, post: Post) => void;

/** A quantity with its side's sign: `+600`, `−200`. */
const signedQty = (net: string) => `${Number(net) > 0 ? "+" : ""}${qty(net)}`;

/** What Flatten acts on, frozen as its confirm opens: a stage, item or leg that moves under it closes it unsent. */
export type Flattening = { stage: Stage; item: string; symbol: string; legs: { account: string; symbol: string; net: string; basis: string | null }[] };

/** The open confirm against the panel now: the stage, the charted item or any leg's account or size moved under it,
 *  the words it closes unsent with, as every close and reverse confirm of the window does; else null. */
export function flattenMoved(asked: Flattening | null, now: { stage: Stage | null; item: string; legs: { account: string; net: string }[] }): string | null {
  const sizes = (legs: { account: string; net: string }[]) => legs.map((leg) => `${leg.account}:${leg.net}`).join(" ");
  if (asked === null || (asked.stage === now.stage && asked.item === now.item && sizes(asked.legs) === sizes(now.legs))) return null;
  return `Not sent: the ${positionName(asked.symbol)} position changed while Flatten was open`;
}

/** One of the symbol scope's three columns, a keyboard stop named `label` while it scrolls. */
function Col({ eid, label, children }: { eid: string; label: string; children: ReactNode }) {
  const { ref, ...region } = useScrollRegion<HTMLElement>(label);
  return (
    <section className="tp-sym-col" data-eid={eid} ref={ref} {...region}>
      {children}
    </section>
  );
}

export default function SymbolScope({
  stage,
  item,
  symbol,
  link,
  book,
  refused,
  zone,
  onAsk,
}: {
  stage: Stage | null;
  /** The charted item (`equity:AMD`), which every list row carries and the kernel narrows by. */
  item: string;
  /** The charted symbol's text, as the venue's rows name it. */
  symbol: string;
  link: LinkNode | undefined;
  book: BookNode | undefined;
  refused: unknown;
  zone: string;
  /** The panel's confirm: a row's close at its own account. */
  onAsk: Ask;
}) {
  const rows = bookRows(link?.accounts ?? [], stage);
  const merged = positionOf(book, item);
  const legs = (merged?.legs ?? []).map((leg) => ({ account: leg.account, symbol: merged!.symbol, net: leg.net, basis: leg.basis, unrealized: leg.unrealized, liveness: leg.liveness, mark: leg.mark }));
  const working = orderList(useNode<unknown>(stage && bookPath(stage, "orders", { item })).data).map((row) => ({ ...order(row), account: String(row.account) }));
  const fills = useNode<BookFill[]>(stage && bookPath(stage, "fills", { item })).data;
  const [flattening, setFlattening] = useState<Flattening | null>(null);
  const moved = flattenMoved(flattening, { stage, item, legs });
  useEffect(() => {
    if (moved === null || flattening === null) return;
    setFlattening(null);
    refuse({ account: flattening.legs[0]?.account ?? "", line: `Flatten ${positionName(flattening.symbol)}`, words: moved });
  });
  const rowOf = (id: string): AccountRow | undefined => rows.find((row) => row.id === id);
  const named = (id: string): Named => rowOf(id) ?? { brokerage: book?.accounts.find((one) => one.id === id)?.brokerage ?? "", alias: id, tail: "" };
  // A column's row names its account short (the panel's stage says live or paper), the full name on its tip; the
  // confirm names each account in full.
  const face = (id: string) => <AccountShort row={named(id)} />;
  const clock = new Intl.DateTimeFormat("en-GB", { timeZone: zone, hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  const name = positionName(symbol);
  const empty = book && !merged && working.length === 0 && !fills?.length;

  /** Every frozen leg closed at its own account, in the stage's order, Flatten held off until the last answers; a leg
   *  refused or unanswered says its account and the words. */
  const [closing, setClosing] = useState(false);
  const flatten = async () => {
    const asked = flattening;
    setFlattening(null);
    if (asked === null || moved !== null) return;
    setClosing(true);
    try {
      for (const leg of asked.legs) {
        const answer = await send(closePosition(leg.account, leg.symbol, asked.stage === "live", leg.net), { worded: true });
        if (answer.status === 0 || answer.status >= 300) refuse({ account: leg.account, line: `Flatten ${positionName(asked.symbol)}`, words: answer.status === 0 ? said(answer.body) : words(answer.body) });
      }
    } finally {
      setClosing(false);
    }
  };

  const summary = merged ? (
    <>
      <span className="tp-sym-i">
        <span className="tp-lb">Net</span> <span className="num">{signedQty(merged.net)}</span>
      </span>
      <span className="tp-sym-i">
        <span className="tp-lb">Blended</span> <span className="num">{price(merged.basis)}</span>
      </span>
      <span className="tp-sym-i">
        <span className="tp-lb">Unrealized</span> <Pnl text={merged.unrealized} note={markNote(merged)} />
      </span>
      <span className="tp-sym-i">
        <span className="tp-lb">Realized today</span> <Pnl text={merged.realized_today} />
      </span>
      <span className="tp-sym-i" data-eid="trading.symbol.stopped">
        <span className="tp-lb">Stop held</span>{" "}
        <span className="num">
          {qty(merged.stopped)} of {qty(merged.gross)}
        </span>
      </span>
    </>
  ) : book ? (
    <span className="tp-sym-none">No {name} position yet.</span>
  ) : null;

  return (
    <div className="tp-sym" data-eid="trading.symbol">
      <div className="tp-sym-sum" data-eid="trading.symbol.summary">
        {summary}
        {refused != null && (
          <span className="tp-ro-note" data-eid="trading.refused">
            {said(refused instanceof Error ? refused.message : refused)}
          </span>
        )}
        <span className="tp-gap" />
        {legs.length > 0 && stage !== null && (
          <Act variant="danger" className="tp-flatten" eid="trading.flatten" disabled={closing} onClick={() => setFlattening({ stage, item, symbol, legs: legs.map(({ account, symbol: on, net, basis }) => ({ account, symbol: on, net, basis })) })}>
            Flatten {name}…
          </Act>
        )}
      </div>
      {!empty && (
        <div className="tp-sym-cols">
          <Col eid="trading.symbol.held" label="Held, by account">
            <h3 className="tp-sym-h">Held, by account</h3>
            <table className="tp-table tp-mini">
              <thead>
                <tr>
                  <th>Account</th>
                  <th className="n">Qty</th>
                  <th className="n">Avg</th>
                  <th className="n">Unrealized</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {legs.map((leg) => {
                  const acct = rowOf(leg.account);
                  return (
                    <tr key={leg.account} data-account={leg.account}>
                      <td>{face(leg.account)}</td>
                      <td className="n num">{signedQty(leg.net)}</td>
                      <td className="n num">{price(leg.basis)}</td>
                      <td className="n">
                        <Pnl text={leg.unrealized} note={markNote(leg)} />
                      </td>
                      <td className="n">
                        {acct && (
                          <button
                            type="button"
                            className="tp-act"
                            aria-label={`Close at ${accountName(acct)}`}
                            data-tip={`Close at ${accountName(acct)}`}
                            onClick={() => onAsk(exitConfirm("close", leg.symbol, leg.net, leg.basis, working.filter((o) => o.account === acct.id)), { acct, symbol: leg.symbol }, closePosition(acct.id, leg.symbol, acct.live, leg.net))}
                          >
                            <X size={16} strokeWidth={1.75} aria-hidden />
                          </button>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </Col>
          <Col eid="trading.symbol.working" label="Working">
            <h3 className="tp-sym-h">Working</h3>
            <table className="tp-table tp-mini">
              <thead>
                <tr>
                  <th>Order</th>
                  <th>Account</th>
                  <th className="n">Price</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {working.map((one) => {
                  const acct = rowOf(one.account);
                  return (
                    <tr key={`${one.account}/${one.key}`} data-account={one.account}>
                      <td>
                        <span className="tp-side" data-side={one.side.toLowerCase()}>
                          {one.side}
                        </span>{" "}
                        {qty(one.resting)} {one.type}
                      </td>
                      <td>{face(one.account)}</td>
                      <td className="n num">{orderAt(one)}</td>
                      <td className="n">
                        {acct && one.cancelable && (
                          <button
                            type="button"
                            className="tp-act"
                            aria-label={`Cancel ${one.symbol} ${one.side.toLowerCase()}`}
                            data-tip={`Cancel ${one.symbol} ${one.side.toLowerCase()}`}
                            onClick={() => onAsk(cancelConfirm(one), { acct, symbol: one.symbol }, cancelOrder(acct.id, one.key))}
                          >
                            <X size={16} strokeWidth={1.75} aria-hidden />
                          </button>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </Col>
          <Col eid="trading.symbol.fills" label="Today's fills">
            <h3 className="tp-sym-h">Today's fills</h3>
            <table className="tp-table tp-mini">
              <thead>
                <tr>
                  <th>Time</th>
                  <th>Fill</th>
                  <th>Account</th>
                </tr>
              </thead>
              <tbody>
                {[...(fills ?? [])].reverse().map((fill, i) => (
                  <tr key={`${fill.account}/${fill.execution_id ?? i}`} data-account={fill.account}>
                    <td className="ink2 num">{clock.format(fill.at * 1000)}</td>
                    <td className="num">
                      <span className="tp-side" data-side={fill.side.toLowerCase()}>
                        {fill.side}
                      </span>{" "}
                      {qty(fill.qty)} @ {price(fill.price)}
                    </td>
                    <td>{face(fill.account)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Col>
        </div>
      )}
      {flattening && moved === null && (
        <OrderConfirm open onClose={() => setFlattening(null)} onConfirm={flatten} title={`Flatten ${name}`} eid="trading.flatten.confirm" keep="Cancel" act={`Flatten ${name}`} tone="danger">
          {flattening.legs.map((leg) => (
            <div key={leg.account} className="tp-flat-leg">
              <AccountFace row={named(leg.account)} />
              {/* The title names the symbol: each line its side and size at its basis. */}
              <span className="num">{exitConfirm("close", leg.symbol, leg.net, leg.basis).lines[0]!.replace(/^.*? · /, "")}</span>
            </div>
          ))}
          {withdrawnLines(working.filter((o) => flattening.legs.some((leg) => leg.account === o.account))).map((line, n) => (
            <div key={n}>{line}</div>
          ))}
          <div className="ink2">Each account closes its own part at market.</div>
        </OrderConfirm>
      )}
    </div>
  );
}
