// The pane's Chain mode, the built-in's container of the shared table (`chain.tsx`): a Bid stages a sell and an Ask a buy
// on the kernel's draft, a second contract a spread, a staged cell's click drops its leg: the ticket (`LegTicket.tsx`)
// floats while legs are staged. Nothing is sent from here.
// On the phone (`compact.ts`) it is one expiry's straddle, Calls Bid Ask |
// Strike | Puts Bid Ask (on its side OI, Delta and IV beside), opened at the spot, under a head that stays: the underlying,
// the expiry, the draft's line and Review, which opens the same ticket in the kit `PhoneSheet`. Only the rows scroll under the
// head (a row under a sticky head would still be a target beside the head's); the pane scrolls the mode chips away.
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useCompact } from "@taji/kit/shell/compact";
import { refusalLine } from "@taji/kit/trade/refusal";
import type { DraftNode, SpreadLeg } from "@taji/kit/trade/ticket";
import { Dropdown, Updown } from "@taji/kit/ui/Select";
import { Refused, SourceMark, STAGE_LOADING, TAJI, trackTerms, Unserved, useNode, useStage, verb } from "@taji/plugin";
import { legTicketDrawn, useBookAccount } from "@taji/plugin/window";
import { INDICATIVE } from "@taji/kit/options/surface";
import Act from "@taji/kit/ui/Act";
import { ChainTable, itmOf, keyOf, useChainView } from "./chain";
import { draftRefusal } from "./door";
import { byStrike, clicked, clickVerb, draftLegs, legLine, legsPost, structureName } from "./draft";
import LegTicket from "./LegTicket";
import { occOf, signedNet } from "./legs";
import { anyWorkedOut, count, DASH, greek, lines, pct, price, shortDate, spotIndex, strikeText, WORKED_OUT, workedOut, type Figures, type Line } from "./model";
import { searchUnderlying, Underlying } from "./parts";
import Stats from "./Stats";

/** The phone's figures beside a side's quotes, on its side alone, by the row's fields. */
const LAND = ["open_interest", "delta", "iv"] as const;
type Side = SpreadLeg["side"];
const quoteLabel = (side: Side, occ: string, px: number) => `${side} ${occ} at ${price(px)}`;

/** One strike on the phone, `land` on its side: memoised as the table's row is (`chain.tsx` `StrikeRow`). */
const PhoneRow = memo(function PhoneRow({ strike, call, put, itm, callAct, putAct, land, loading, onQuote }: Line & { itm: "call" | "put" | undefined; callAct: Side | undefined; putAct: Side | undefined; land: boolean; loading: boolean; onQuote: (occ: string, side: Side) => void }) {
  const more = (f: Figures | null, side: "call" | "put") => {
    const shaded = itm === side ? " itm" : "";
    const cells = [count(f?.oi ?? null), greek(f?.delta ?? null), pct(f?.iv ?? null)].map((text, i) => (
      <span key={i} className={`oxp-x num${shaded}`} data-eid={`options.cell.${side}.${LAND[i]}`} {...(workedOut(f ?? undefined, [LAND[i]!]) && { "data-tip": WORKED_OUT, "data-tip-tap": true })}>
        {f ? text : DASH}
      </span>
    ));
    return side === "call" ? cells : cells.reverse();
  };
  const cell = (f: Figures | null, side: "call" | "put", q: "bid" | "ask") => {
    const px = f?.[q] ?? null;
    const act: Side = q === "bid" ? "Sell" : "Buy";
    const on = (side === "call" ? callAct : putAct) === act;
    const shaded = itm === side ? " itm" : "";
    return f === null || px === null ? (
      <span className={`oxp-q oxp-none${shaded}`} data-eid={`options.cell.${side}.${q}`}>
        {DASH}
      </span>
    ) : (
      <button
        type="button"
        className={`oxp-q num${shaded}`}
        data-eid={`options.${q}`}
        data-occ={f.occ}
        data-leg={on ? act : undefined}
        aria-pressed={on}
        // The visible price, then its side's tag, lead the name.
        aria-label={`${price(px)} ${act} ${f.occ}`}
        data-tip={loading ? STAGE_LOADING : undefined}
        disabled={loading}
        onClick={() => onQuote(f.occ, act)}
      >
        {price(px)}
        {on && <small> {act}</small>}
      </button>
    );
  };
  return (
    <div className="oxp-cr" data-eid="options.row" data-strike={String(strike)}>
      {land && more(call, "call")}
      {cell(call, "call", "bid")}
      {cell(call, "call", "ask")}
      <b className="oxp-k num">{strikeText(strike)}</b>
      {cell(put, "put", "bid")}
      {cell(put, "put", "ask")}
      {land && more(put, "put")}
    </div>
  );
});

export default function ChainMode({ underlying: item, onUnderlying }: { underlying: string; onUnderlying: (item: string) => void }) {
  const compact = useCompact();
  const [picked, setPicked] = useState<string | null>(null);
  const view = useChainView(item, compact === null ? undefined : picked);
  const { underlying, listing, expiries, readOf, ticksOf, spot, rowOf, day, indicative, delay, by } = view;

  const rule = useBookAccount();
  const stage = useStage();
  const draft = useNode<DraftNode | null>(rule ? `trading/${rule.id}/draft` : null).data;
  const legs = useMemo(() => draftLegs(draft), [draft]);
  const staged = useMemo(() => new Map(legs.map((leg) => [occOf(leg), leg.side])), [legs]);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const legTicket = Boolean(rule && stage && draft && legs.length > 0);
  useEffect(() => (legTicket ? legTicketDrawn() : undefined), [legTicket]);
  // The phone's Review sheet and the draft's legs listed under its line, both shut once no leg is staged.
  const [reviewing, setReviewing] = useState(false);
  const [legsOpen, setLegsOpen] = useState(false);
  useEffect(() => {
    if (legTicket) return;
    setReviewing(false);
    setLegsOpen(false);
  }, [legTicket]);

  const pick = async (occ: string, side: SpreadLeg["side"]) => {
    if (rule === null || stage === null || busy) return;
    const next = clicked(legs, occ, side);
    const posted = legsPost(next, clickVerb(next, Boolean(draft?.legs?.length && legs.length)), { rowOf, item, spot, live: stage === "live", rev: draft?.rev, terms: trackTerms() });
    if (typeof posted === "string") return setSaid(posted);
    setBusy(true);
    setSaid(null);
    const answer = await verb(`trading/${rule.id}/${posted[0]}`, posted[1]);
    setBusy(false);
    if (answer.status !== 200) setSaid(draftRefusal(answer.status, answer.body));
  };

  // The latest pick, read when a quote is pressed: a memoised row is handed the same function every render.
  const picking = useRef(pick);
  picking.current = pick;
  const quoted = useCallback((occ: string, side: Side) => void picking.current(occ, side), []);
  // The phone's one expiry, its rows kept while no contract of it moves.
  const read = compact === null || day === null ? undefined : readOf.get(day);
  const body = read?.data;
  const ticks = body?.rows[0] && ticksOf.get(body.rows[0].expiry);
  const drawn = useMemo(() => (body ? lines(body.rows, ticks) : []), [body, ticks]);

  // The phone's chain opens with the pane's chips scrolled away and its rows on the spot, once per expiry shown, centred
  // in their scroller.
  const phoneTable = useRef<HTMLDivElement>(null);
  const atSpot = useRef<string | null>(null);
  useLayoutEffect(() => {
    const el = phoneTable.current;
    const pill = el?.querySelector<HTMLElement>('[data-eid="options.spot"]');
    if (!el || !pill || atSpot.current === day) return;
    atSpot.current = day;
    el.parentElement!.scrollIntoView({ block: "nearest" });
    const box = el.getBoundingClientRect();
    const at = pill.getBoundingClientRect();
    el.scrollTop += at.top - box.top - (el.clientHeight - at.height) / 2;
    // No strike row half under the head: the first one showing starts at its edge.
    const cut = [...el.querySelectorAll(".oxp-cr")].find((one) => one.getBoundingClientRect().bottom > box.top);
    const under = cut ? box.top - cut.getBoundingClientRect().top : 0;
    if (under > 0) el.scrollTop -= under;
  });

  const ticket = legTicket && (
    <LegTicket
      row={rule!}
      stage={stage!}
      draft={draft!}
      legs={legs}
      rowOf={rowOf}
      onDrop={(occ, side) => void pick(occ, side)}
      sheet={compact === null ? undefined : { open: reviewing, onClose: () => setReviewing(false) }}
    />
  );
  if (compact !== null) {
    const at = spotIndex(drawn, spot);
    const land = compact === "landscape";
    // The draft's line: the structure, its legs and the kernel's net (a lone contract's limit, a buy's a debit).
    const single = !draft?.legs?.length;
    const net = draft ? (single ? Number(draft.price) * (legs[0]?.side === "Sell" ? -1 : 1) : signedNet(draft.net)) : null;
    const line = legTicket
      ? [structureName(byStrike(legs), draft!.net), `${legs.length} leg${legs.length > 1 ? "s" : ""}`, net === null || Number.isNaN(net) ? null : `${price(Math.abs(net))} ${net < 0 ? "credit" : "debit"}`].filter(Boolean)
      : null;
    const phoneSpot = (key: string) => (
      <div key={key} className="oxp-spot" data-eid="options.spot">
        <span>
          {underlying} <span className="num">{price(spot)}</span>
        </span>
      </div>
    );
    const caps = (side: "call" | "put", ...words: string[]) => words.map((word) => <span key={side + word}>{word}</span>);
    return (
      <div className="ox-chain oxp" data-eid="options.chain" data-land={land || undefined}>
        {indicative && (
          <p className="ox-note" data-eid="options.indicative">
            {INDICATIVE}
          </p>
        )}
        <div className="oxp-head" data-eid="options.head">
          <div className="oxp-picks">
            <Underlying underlying={item} onUnderlying={onUnderlying} />
            {day !== null && (
              <Dropdown
                className="oxp-expiry"
                eid="options.expiry.pick"
                label="Expiration"
                value={day}
                options={expiries.map((e) => ({ value: keyOf(e), label: `${shortDate(e.expiry, expiries[0]!.expiry.slice(0, 4))} · ${e.dte}d${e.root !== underlying ? ` · ${e.root}` : ""}` }))}
                onValueChange={setPicked}
              />
            )}
            <SourceMark eid="options.source" product="chains" item={item} by={land && anyWorkedOut(body?.rows ?? [], ticks, LAND) ? [...by, TAJI] : by} delay={delay} />
          </div>
          <button type="button" className="oxp-draft" data-eid="options.draft.open" aria-expanded={legsOpen && legTicket} disabled={!legTicket} onClick={() => setLegsOpen(!legsOpen)}>
            {line ? (
              <span className="oxp-line">
                <b>{line[0]}</b>
                <span className="num" data-eid="options.draft.net">
                  {line.slice(1).join(" · ")}
                </span>
              </span>
            ) : (
              <span>No legs: a bid sells, an ask buys</span>
            )}
            <Updown />
          </button>
          <Act className="oxp-review" eid="options.draft.review" disabled={!legTicket} onClick={() => setReviewing(true)}>
            Review
          </Act>
          {legsOpen && legTicket && (
            <div className="oxp-legs" data-eid="options.draft.legs">
              {byStrike(legs).map((leg) => (
                <span key={occOf(leg)}>
                  {leg.side} {leg.ratio} {underlying} {legLine(leg)}
                </span>
              ))}
            </div>
          )}
          <div className="oxp-hdr">
            <div className="oxp-cr oxp-caps">
              <b className="oxp-calls">Calls</b>
              <b className="oxp-puts">Puts</b>
            </div>
            <div className="oxp-cr oxp-cols">
              {land && caps("call", "OI", "Δ", "IV")}
              {caps("call", "Bid", "Ask")}
              <span>Strike</span>
              {caps("put", "Bid", "Ask")}
              {land && caps("put", "IV", "Δ", "OI")}
            </div>
          </div>
        </div>
        <div className="oxp-table" data-eid="options.table" ref={phoneTable}>
          {listing.error ? (
            <Unserved label="The option chain" product="chains" cls="option" error={listing.error} eid="options.unserved" />
          ) : !listing.data ? (
            <p className="ox-said" data-eid="options.listing.loading">
              Loading {underlying} expiries
            </p>
          ) : day === null ? (
            <p className="ox-said">No expiries listed for {underlying}</p>
          ) : read?.error ? (
            <p className="ox-said" data-eid="options.expiry.refused">
              {read.error instanceof Refused ? refusalLine(read.error.status, read.refusal) : read.error.message}
            </p>
          ) : !body ? (
            <p className="ox-said" data-eid="options.expiry.loading">
              Loading strikes
            </p>
          ) : drawn.length === 0 ? (
            <p className="ox-said">No strikes listed</p>
          ) : (
            <div className="oxp-rows">
              {drawn.map((one, i) => [
                i === at && phoneSpot(`spot-${one.strike}`),
                <PhoneRow
                  key={one.strike}
                  {...one}
                  itm={itmOf(one.strike, spot)}
                  callAct={one.call ? staged.get(one.call.occ) : undefined}
                  putAct={one.put ? staged.get(one.put.occ) : undefined}
                  land={land}
                  loading={stage === null}
                  onQuote={quoted}
                />,
              ])}
              {at === drawn.length && phoneSpot("spot-end")}
            </div>
          )}
        </div>
        {said && <p className="ox-said">{said}</p>}
        {ticket}
      </div>
    );
  }
  return (
    <>
      <ChainTable
        view={view}
        staged={staged}
        held={stage === null ? STAGE_LOADING : null}
        label={quoteLabel}
        onQuote={quoted}
        onSearch={() => searchUnderlying(onUnderlying)}
        stats={<Stats underlying={item} />}
      >
        {said && <p className="ox-said">{said}</p>}
        {ticket}
      </ChainTable>
    </>
  );
}
