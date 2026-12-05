// The chain's order ticket: it floats beside the chain while legs are
// staged on the kernel's draft, 320 wide, its strip dragging it. The title names the structure, the legs stand by strike
// each with its side and ×, under each its live book (a lone contract's whole strip, a spread's leg its best bid and ask)
// and its figures under a disclosure (`Stats`), then Quantity and Limit price steppers, time in force, a spread's max profit, max loss and
// breakeven, the estimated credit or cost and the collateral (the kernel's preview), and Cancel and Submit. Every control is a post; the next frame is the answer.
// A line above the foot names the account the order goes to and its stage (`OrderTo`).
// On the phone (`sheet`) the same body is the kit `PhoneSheet`'s, titled by the structure and the stage, Submit its one commit, held while it is out.
import { ChevronDown, ChevronUp, GripHorizontal, X } from "lucide-react";
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { invalidate, useNode, useOverlay, verb, type AccountRow, type ChainRow, type Stage } from "@taji/plugin";
import { BookStrip, heldAsk as heldOf, inflight, sendDraft, Stats, type HeldAsk } from "@taji/plugin/window";
import { HeldConfirm, useConfirmGo } from "@taji/kit/trade/Confirm";
import { OrderTo, StageTag } from "@taji/kit/book/AccountFace";
import { decimalNumber } from "@taji/kit/state/arrow";
import { said as sentenceOf } from "@taji/kit/trade/refusal";
import { editAfter, fieldCommit } from "@taji/kit/trade/rules";
import { faced, type DraftNode, type SpreadLeg, type TicketRead } from "@taji/kit/trade/ticket";
import { useDrag } from "@taji/kit/ui/drag";
import PhoneSheet, { type Height } from "@taji/kit/ui/Sheet";
import { Dropdown } from "@taji/kit/ui/Select";
import { netOf, occOf, optionOf, signedNet } from "./legs";
import { byStrike, DASH, dollars, legLine, price, sideWords, structureName } from "./model";
import { enter } from "@taji/kit/shell/keys";

const TIFS = [
  { value: "day", label: "Good for day" },
  { value: "gtc", label: "Good till canceled" },
];

/** A 140x32 field with up and down: Enter or leaving posts the typed value, a step posts `step` on from it. */
function Stepper({ eid, label, value, prefix, step, commit }: { eid: string; label: string; value: string; prefix?: string; step: number; commit: (text: string) => void }) {
  const [text, setText] = useState(value);
  const abandoned = useRef(false);
  useEffect(() => setText(value), [value]);
  const post = () => {
    const now = fieldCommit(text, value, false, abandoned.current);
    abandoned.current = false;
    if (now !== null) commit(now);
    else setText(value);
  };
  const keys = (event: KeyboardEvent<HTMLInputElement>) => {
    if (enter(event)) event.currentTarget.blur();
    if (event.key === "Escape") {
      abandoned.current = true;
      event.currentTarget.blur();
    }
  };
  const decimals = String(step).split(".")[1]?.length ?? 0;
  const by = (n: number) => commit(Math.max(step, Number(value) + n * step).toFixed(decimals));
  return (
    <span className="oxt-field" data-eid={eid}>
      {prefix && <span className="oxt-pre">{prefix}</span>}
      <input className="num" aria-label={label} inputMode="decimal" spellCheck={false} value={text} onChange={(event) => setText(event.target.value)} onBlur={post} onKeyDown={keys} />
      <span className="oxt-steps">
        <button type="button" aria-label={`${label} up`} onClick={() => by(1)}>
          <ChevronUp size={10} strokeWidth={2} aria-hidden />
        </button>
        <button type="button" aria-label={`${label} down`} onClick={() => by(-1)}>
          <ChevronDown size={10} strokeWidth={2} aria-hidden />
        </button>
      </span>
    </span>
  );
}

export default function LegTicket({
  row: book,
  stage,
  draft,
  legs: staged,
  rowOf,
  onDrop,
  sheet,
}: {
  /** The account the order is sent to. */
  row: AccountRow;
  stage: Stage;
  draft: DraftNode;
  /** The draft's legs (`draftLegs`), a single draft's one contract its one leg. */
  legs: SpreadLeg[];
  rowOf: (occ: string) => ChainRow | undefined;
  onDrop: (occ: string, side: SpreadLeg["side"]) => void;
  /** The phone's sheet, open while Review holds it; Close, Esc and Back shut it and keep the legs. */
  sheet?: { open: boolean; onClose: () => void };
}) {
  const account = book.id;
  const ticket = faced(useNode<TicketRead>(`trading/${account}/ticket`).data);
  const money = useNode<{ money?: { buying_power: string | null } | null }>(`trading/${account}/account`).data?.money;
  const legs = byStrike(staged);
  const single = !draft.legs?.length;
  const [said, setSaid] = useState<string | null>(null);
  const [placing, setPlacing] = useState(false);
  // Two clicks inside one render both read `placing` false: the second's `finally` would clear the first's.
  const placingNow = useRef(false);
  /** A Submit refused for legs only Taji would hold, until its confirm is answered: the ticket's. */
  const [heldAsk, setHeldAsk] = useState<HeldAsk | null>(null);
  const heldGo = useConfirmGo(true);
  const drag = useDrag();
  const [height, setHeight] = useState<Height>("full");

  const post = (path: string, body: unknown) =>
    verb(`trading/${account}/${path}`, body).then(async (answer) => {
      await Promise.all([invalidate(`trading/${account}/ticket`), invalidate(`trading/${account}/draft`)]);
      setSaid(answer.status >= 400 ? sentenceOf(answer.body) : null);
      return answer;
    });
  const edit = (patch: Record<string, unknown>) => void (ticket && editAfter(inflight, ticket.rev, (rev) => post("draft/edit", { ...patch, rev })));
  const clear = () => void post("draft/clear", {});
  useOverlay(clear, !sheet);

  /** The draft placed; `held`, a held ask's accept, names its revs and accepts the legs Taji would hold. */
  const place = async (held?: HeldAsk) => {
    if (placingNow.current || !ticket) return;
    placingNow.current = true;
    setPlacing(true);
    try {
      const shown = held?.shown ?? ticket.rev;
      const drawn = held?.drawn ?? draft.rev;
      const answer = await sendDraft(account, shown, drawn, stage === "live", false, held !== undefined);
      const asked = heldOf(answer, shown, drawn);
      if (asked) setHeldAsk(asked);
      else if (answer !== null && answer !== "unposted") setSaid(answer.status === 0 || answer.status >= 400 ? sentenceOf(answer.body) : null);
    } finally {
      placingNow.current = false;
      setPlacing(false);
    }
  };

  // A lone contract's marks are the kernel's live quote; a spread's legs mark off the chain's rows.
  const quote = single ? ticket?.quote : undefined;
  const preview = ticket?.preview && !("error" in ticket.preview) ? ticket.preview : null;
  const net = signedNet(draft.net);
  const credit = net !== null && net < 0;
  const side = legs[0]!.side;
  const mark = (occ: string) => decimalNumber(single ? quote?.mid : rowOf(occ)?.mid);

  const sub = single
    ? side === "Sell"
      ? `Bid ${dollars(decimalNumber(quote?.bid))} • Mark ${dollars(decimalNumber(quote?.mid))}`
      : `Mark ${dollars(decimalNumber(quote?.mid))} • Ask ${dollars(decimalNumber(quote?.ask))}`
    : preview?.net
      ? `Mark ${dollars(Math.abs(Number(preview.net.mid)))}${preview.natural ? ` • Natural ${dollars(Math.abs(Number(preview.natural)))}` : ""}`
      : null;
  const limit = single ? draft.price : net === null ? "" : Math.abs(net).toFixed(2);
  const commitLimit = (text: string) => edit(single ? { price: text } : { net: netOf(credit ? -Number(text) : Number(text)) });

  const payoff = preview?.payoff ?? null;
  const unbounded = (x: string | null | undefined) => (x === undefined ? DASH : x === null ? "Unlimited" : dollars(Number(x)));
  const premium = payoff ? Number(payoff.premium) : 0;
  const collateral = payoff?.collateral ?? null;
  const fee = ticket && !("error" in ticket.route) ? ticket.route.fee : null;
  const option = optionOf(legs[0]!);
  const why = said ?? (ticket && !ticket.can_send ? sentenceOf(ticket.send) : null);
  const direction = single ? side.toLowerCase() : credit ? "credit" : "debit";

  const legRow = (leg: SpreadLeg, occ: string) => {
    const at = mark(occ);
    return (
      <div key={occ} className="oxt-leg" data-eid="options.ticket.leg" data-occ={occ}>
        <span className="oxt-leg-w">
          <span>{legLine(leg)}</span>
          <span className={`oxt-side ${leg.side === "Buy" ? "buy" : "sell"}`}>{sideWords(leg)}</span>
        </span>
        <span className="oxt-mark num">{at === null ? DASH : dollars(leg.side === "Buy" ? -at : at)}</span>
        <button type="button" className="oxt-x" data-eid="options.ticket.drop" aria-label="Delete leg" data-tip="Delete leg" onClick={() => onDrop(occ, leg.side)}>
          <X size={12} strokeWidth={2} aria-hidden />
        </button>
      </div>
    );
  };
  /** A leg's live book and figures: a lone contract's whole strip over its Stats, a spread's leg its best bid and ask as its Stats' summary. */
  const legQuote = (leg: SpreadLeg, occ: string) => {
    const figures = (summary: ReactNode) => <Stats item={leg.instrument} fmt={dollars} mark={single ? (quote?.mid ?? null) : null} option={rowOf(occ) ?? {}} summary={summary} eid="options.ticket.stats" leg={!single} />;
    return single ? (
      <Fragment key={`${occ}.quote`}>
        <BookStrip item={leg.instrument} fmt={price} spread={ticket?.spread == null ? null : price(Number(ticket.spread))} eid="options.ticket.book" />
        {figures("Stats")}
      </Fragment>
    ) : (
      <Fragment key={`${occ}.quote`}>{figures(<BookStrip item={leg.instrument} fmt={price} one eid="options.ticket.book" />)}</Fragment>
    );
  };
  const title = structureName(legs, draft.net);
  const submitWord = single && option ? `${side} ${option.root} ${option.right}` : "Submit";
  /** The held ask's confirm, in place in the phone's sheet. */
  const asking = heldAsk && (
    <HeldConfirm
      eid="options.ticket.held"
      line={title}
      why={heldAsk.why}
      act={submitWord}
      tone={side === "Sell" ? "sell" : "buy"}
      onClose={() => setHeldAsk(null)}
      onConfirm={async () => {
        setHeldAsk(null);
        await place(heldAsk);
      }}
      go={sheet ? heldGo : undefined}
    />
  );
  const inner = (
    <>
      <div className="oxt-body">
        {!sheet && (
          <h2 className="oxt-title" data-eid="options.ticket.title">
            {title}
          </h2>
        )}
        <div className="oxt-legs">{legs.flatMap((leg) => [legRow(leg, occOf(leg)), legQuote(leg, occOf(leg))])}</div>
        <label className="oxt-row">
          <span>Quantity</span>
          <Stepper eid="options.ticket.qty" label="Quantity" value={draft.qty} step={1} commit={(qty) => edit({ qty })} />
        </label>
        <label className="oxt-row">
          <span className="oxt-l">
            {single ? "Limit price" : `Limit price (${credit ? "credit" : "debit"})`}
            {sub && <small data-eid="options.ticket.marks">{sub}</small>}
          </span>
          <Stepper eid="options.ticket.limit" label="Limit price" value={limit} prefix="$" step={0.01} commit={commitLimit} />
        </label>
        <div className="oxt-row">
          <span>Time in force</span>
          <Dropdown className="oxt-select" eid="options.ticket.tif" label="Time in force" value={draft.tif.toLowerCase()} options={TIFS} onValueChange={(tif) => edit({ tif: tif.toUpperCase() })} />
        </div>
        {!single && (
          <div className="oxt-stats" data-eid="options.ticket.stats">
            <span>
              <small>Max profit</small>
              <b className="num">{payoff ? unbounded(payoff.max_gain) : DASH}</b>
            </span>
            <span>
              <small>Max loss</small>
              <b className="num">{payoff ? unbounded(payoff.max_loss) : DASH}</b>
            </span>
            <span>
              <small>Breakeven</small>
              <b className="num">{payoff?.breakevens.length ? payoff.breakevens.map((b) => price(Number(b))).join(", ") : DASH}</b>
            </span>
          </div>
        )}
        {ticket?.preview && "error" in ticket.preview && <p className="oxt-said">{ticket.preview.error}</p>}
      </div>
      <div className="oxt-total" data-eid="options.ticket.total">
        <span className="oxt-tl">
          {premium !== 0 && <b>{premium > 0 ? "Estimated credit" : "Estimated cost"}</b>}
          {collateral !== null && <small data-eid="options.ticket.collateral">{dollars(Number(collateral))} collateral</small>}
          {money?.buying_power != null && <small>{dollars(Number(money.buying_power))} buying power</small>}
          {fee !== null && <small>{dollars(Number(fee))} est fee</small>}
        </span>
        {premium !== 0 && (
          <b className="num" data-eid="options.ticket.premium">
            {dollars(Math.abs(premium))}
          </b>
        )}
      </div>
      {why && (
        <p className="oxt-said" data-eid="options.ticket.said">
          {why}
        </p>
      )}
      <OrderTo row={book} live={stage === "live"} routing={false} eid="options.ticket.to" />
      <div className="oxt-foot">
        <button type="button" className="oxt-btn" data-eid="options.ticket.cancel" onClick={clear}>
          Cancel
        </button>
        <button
          type="button"
          className="oxt-btn oxt-submit"
          data-eid="options.ticket.submit"
          data-dir={direction}
          data-commit={sheet ? "" : undefined}
          disabled={!ticket?.can_send || placing}
          onClick={() => void place()}
        >
          {submitWord}
        </button>
      </div>
    </>
  );
  if (sheet)
    return (
      <PhoneSheet open={sheet.open} height={height} onHeight={setHeight} onClose={sheet.onClose} held={placing} title={
          <>
            <span data-eid="options.ticket.title">{title}</span>
            <StageTag live={stage === "live"} />
          </>
        }>
        {asking || (
          <div className="oxt oxt-sheet" data-eid="options.ticket">
            {inner}
          </div>
        )}
      </PhoneSheet>
    );
  return (
    <div className="oxt" data-eid="options.ticket" role="dialog" aria-label="Order ticket" ref={drag.ref}>
      <div className="oxt-strip" data-eid="options.ticket.drag" data-drag>
        <GripHorizontal size={16} strokeWidth={1.75} aria-hidden />
      </div>
      <button type="button" className="oxt-close" data-eid="options.ticket.close" aria-label="Close" data-tip="Close" onClick={clear}>
        <X size={12} strokeWidth={2} aria-hidden />
      </button>
      {inner}
      {asking}
    </div>
  );
}

