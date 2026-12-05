// The pane's Chain table: the kernel's listing paints every expiry,
// the first four are read at once and the rest as they open, each its 20 strikes about spot, its loading and refusal its
// own. Calls' Bid and Ask, the strike, puts' Bid and Ask hold the centre; each side's other columns scroll under one
// offset. The ITM side is shaded, a hovered or staged side lit, the spot a pill between the strikes around it. A Bid
// stages a sell and an Ask a buy on the kernel's draft, a second contract a spread, a staged cell's click drops its
// leg: the ticket (`LegTicket.tsx`) floats while legs are staged. Nothing is sent from here. Each shown expiry's `chains`
// stream, asked the strikes drawn once the read has rows, moves its contracts' cells in place over the read's snapshot, which shows alone while the stream is refused or
// lapsed (the head names a lapse); the head states when the stalest read expiry stood, advancing with the newest streamed frame, and Refresh reads every one again.
// On the phone (`compact.ts`) it is one expiry's straddle, Calls Bid Ask |
// Strike | Puts Bid Ask (on its side OI, Delta and IV beside), opened at the spot, under a head that stays: the underlying,
// the expiry, the draft's line and Review, which opens the same ticket in the kit `PhoneSheet`. Only the rows scroll under the
// head (a row under a sticky head would still be a target beside the head's); the pane scrolls the mode chips away.
import { ChevronDown, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { useCompact } from "@taji/kit/shell/compact";
import { refusalLine } from "@taji/kit/trade/refusal";
import type { DraftNode, SpreadLeg } from "@taji/kit/trade/ticket";
import { textOf } from "@taji/kit/state/item";
import { asOfIn } from "@taji/kit/state/time";
import IconAct from "@taji/kit/ui/IconAct";
import { Dropdown, Updown } from "@taji/kit/ui/Select";
import { Refused, rereadChain, STAGE_LOADING, useChain, useChainEach, useDisplayTz, useNode, useStage, useTicksEach, verb, type ChainRow, type Expiry } from "@taji/plugin";
import { legTicketDrawn, useBookAccount } from "@taji/plugin/window";
import { byStrike, clicked, clickVerb, COLUMNS, count, DASH, dollars, draftLegs, FIRST_READ, greek, legLine, legsPost, lines, LISTING, liveOver, pct, price, shortDate, sideFit, spotIndex, strikeText, structureName, weekday, type Figures, type Line } from "./model";
import { INDICATIVE } from "@taji/kit/options/surface";
import LegTicket from "./LegTicket";
import { occOf, signedNet } from "./legs";
import { Side, Underlying } from "./parts";
import Stats from "./Stats";
import Act from "@taji/kit/ui/Act";

const keyOf = (e: Expiry) => `${e.expiry} ${e.root}`;
const SIDES = { call: "Calls", put: "Puts" };
const SIDE_W = COLUMNS.reduce((sum, one) => sum + one.width, 0);

export default function ChainMode({ chart, underlying: item, onUnderlying }: { chart: string | null; underlying: string; onUnderlying: (item: string) => void }) {
  const underlying = textOf(item);
  const listing = useChain(item, LISTING);
  const expiries = listing.data?.expiries ?? [];
  // Open and read, by expiry: the first open, the first four read; opening one reads it, and a read stays.
  const [open, setOpen] = useState<Set<string> | null>(null);
  const [asked, setAsked] = useState<Set<string>>(new Set());
  const opened = open ?? new Set(expiries.slice(0, 1).map(keyOf));
  const reading = expiries.filter((e, i) => i < FIRST_READ || asked.has(keyOf(e)));
  const reads = useChainEach(item, reading.map((e) => ({ expiry: e.expiry, root: e.root })));
  const readOf = new Map(reading.map((e, i) => [keyOf(e), reads[i]!]));
  const toggle = (e: Expiry) => {
    const key = keyOf(e);
    setAsked((was) => new Set([...was, key]));
    setOpen(new Set([...opened].filter((one) => one !== key).concat(opened.has(key) ? [] : [key])));
  };
  const compact = useCompact();
  // The phone's one expiry: the first listed until one is picked, which reads it.
  const [picked, setPicked] = useState<string | null>(null);
  const day = picked ?? (expiries[0] ? keyOf(expiries[0]) : null);
  const pickDay = (key: string) => {
    setAsked((was) => new Set([...was, key]));
    setPicked(key);
  };
  // Each shown expiry streamed once its read has rows, asking the strikes it draws: the wide pane's open expiries, the phone's one.
  const bounds = new Map<string, [string, string]>();
  for (const e of expiries) {
    if (!(compact === null ? opened.has(keyOf(e)) : keyOf(e) === day)) continue;
    // A held leg's row outside the asked strikes (`listed` false) keeps its snapshot: the strikes between would all stream.
    for (const { strike, listed } of readOf.get(keyOf(e))?.data?.rows ?? []) {
      if (listed === false) continue;
      const [low, high] = bounds.get(e.expiry) ?? [strike, strike];
      bounds.set(e.expiry, [Number(strike) < Number(low) ? strike : low, Number(strike) > Number(high) ? strike : high]);
    }
  }
  const streamed = [...bounds].map(([expiry, [strike_min, strike_max]]) => ({ expiry, strike_min, strike_max }));
  const ticks = useTicksEach("chains", item, streamed);
  const live = new Map(ticks.flatMap((one) => one.rows as ChainRow[]).map((row) => [row.contract, row]));
  const lapsed = ticks.find((one) => one.lapsed !== null)?.lapsed ?? null;

  // The listing's spot, else an expiry read's (a listing without one: Schwab, IBKR, Yahoo).
  const spot = listing.data?.spot ?? reads.find((read) => read.data?.spot != null)?.data?.spot ?? null;
  const rows = reads.flatMap((read) => liveOver(read.data?.rows ?? [], live));
  const rowOf = (occ: string) => rows.find((row) => row.contract === occ);
  const zone = useDisplayTz();
  const snapshots = reads.flatMap((read) => (read.data?.snapshot == null ? [] : [read.data.snapshot]));
  // The stalest read stood at `snapshots`' least; a streamed cell is newer, so the head advances with the newest frame.
  const asOf = snapshots.length === 0 ? null : Math.max(Math.min(...snapshots), ...ticks.flatMap((one) => (one.at === undefined ? [] : [one.at])));

  const rule = useBookAccount();
  const stage = useStage();
  const draft = useNode<DraftNode | null>(rule ? `trading/${rule.id}/draft` : null).data;
  const legs = draftLegs(draft);
  const staged = new Map(legs.map((leg) => [occOf(leg), leg.side]));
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
    const posted = legsPost(next, clickVerb(next, Boolean(draft?.legs?.length && legs.length)), { rowOf, item, spot, live: stage === "live", rev: draft?.rev });
    if (typeof posted === "string") return setSaid(posted);
    setBusy(true);
    setSaid(null);
    const answer = await verb(`trading/${rule.id}/${posted[0]}`, posted[1]);
    setBusy(false);
    if (answer.status !== 200) setSaid(refusalLine(answer.status, answer.body));
  };

  // Every side scrolls with the one scrolled (a shared scrollLeft); a side drawn later takes the offset as it mounts. Only
  // the header's two sides are keyboard stops, so a horizontal swipe over a row scrolls the header's.
  /** Mounted while the listing shows, on a wide pane. */
  const [table, setTable] = useState<HTMLDivElement | null>(null);
  const x = useRef(0);
  const take = useCallback((one: HTMLDivElement | null) => void (one && x.current && (one.scrollLeft = x.current)), []);
  useLayoutEffect(() => {
    const el = table;
    if (!el) return;
    const scrolled = (event: Event) => {
      const from = event.target as HTMLElement;
      if (!from.classList?.contains("ox-sx") || from.scrollLeft === x.current) return;
      x.current = from.scrollLeft;
      el.querySelectorAll<HTMLElement>(".ox-sx").forEach((one) => one !== from && (one.scrollLeft = x.current));
    };
    const swiped = (event: WheelEvent) => {
      if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) el.querySelector<HTMLElement>(".ox-h2 .ox-sx")!.scrollLeft += event.deltaX;
    };
    el.addEventListener("scroll", scrolled, true);
    el.addEventListener("wheel", swiped, { passive: true });
    return () => {
      el.removeEventListener("scroll", scrolled, true);
      el.removeEventListener("wheel", swiped);
    };
  }, [table]);
  const [fit, setFit] = useState(SIDE_W);
  useLayoutEffect(() => {
    const el = table;
    if (!el) return;
    const sized = new ResizeObserver(() => setFit(sideFit(el.clientWidth)));
    sized.observe(el);
    return () => sized.disconnect();
  }, [table]);
  // The first expiry's spot row, once its read settles, centred: it opens on the money (a refused first expiry stays in view).
  const centred = useRef(false);
  useLayoutEffect(() => {
    const first = table?.querySelector('[data-eid="options.expiry"]');
    if (centred.current || !first || first.querySelector('[data-eid="options.expiry.loading"]')) return;
    centred.current = true;
    const pill = first.querySelector('[data-eid="options.spot"]');
    if (!pill) return;
    pill.scrollIntoView({ block: "center", inline: "nearest" });
    // No strike row half under the sticky heads: the first one showing starts at their edge.
    const edge = first.querySelector(".ox-exp")!.getBoundingClientRect().bottom;
    const cut = [...first.querySelectorAll(".ox-row, .ox-spot")].find((one) => one.getBoundingClientRect().bottom > edge);
    const under = cut ? edge - cut.getBoundingClientRect().top : 0;
    if (under > 0) table!.scrollTop -= under;
  });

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

  const quote = (f: Figures | null, side: "call" | "put", q: "bid" | "ask") => {
    const px = f?.[q] ?? null;
    const act: SpreadLeg["side"] = q === "bid" ? "Sell" : "Buy";
    const on = f !== null && staged.get(f.occ) === act;
    return (
      <div className={`ox-q ${side} ${q}`} data-eid={`options.cell.${side}.${q}`}>
        {f === null || px === null ? (
          <span className="ox-none">{DASH}</span>
        ) : (
          <button
            type="button"
            className={`ox-qb ${q}`}
            data-eid={`options.${q}`}
            data-occ={f.occ}
            aria-pressed={on}
            aria-label={`${act} ${f.occ} at ${price(px)}`}
            data-tip={stage === null ? STAGE_LOADING : undefined}
            disabled={stage === null}
            onClick={() => void pick(f.occ, act)}
          >
            {dollars(px)}
          </button>
        )}
      </div>
    );
  };
  const sideCells = (f: Figures | null, side: "call" | "put") => (
    <div className={`ox-sx ${side}`} ref={take}>
      <div className="ox-cols" style={{ width: SIDE_W }}>
        {COLUMNS.map((one) => (
          <span key={one.id} className="ox-c" style={{ width: one.width }} data-eid={`options.cell.${side}.${one.id}`}>
            {f ? one.text(f) : DASH}
          </span>
        ))}
      </div>
    </div>
  );
  const row = (line: Line) => {
    const itm = spot === null ? undefined : line.strike < spot ? "call" : line.strike > spot ? "put" : undefined;
    const lit = (["call", "put"] as const).filter((side) => line[side] && staged.has(line[side]!.occ)).join(" ");
    return (
      <div key={line.strike} className="ox-row" data-eid="options.row" data-strike={String(line.strike)} data-itm={itm} data-lit={lit || undefined}>
        {sideCells(line.call, "call")}
        <div className="ox-mid">
          {quote(line.call, "call", "bid")}
          {quote(line.call, "call", "ask")}
          <span className="ox-k">{strikeText(line.strike)}</span>
          {quote(line.put, "put", "bid")}
          {quote(line.put, "put", "ask")}
        </div>
        {sideCells(line.put, "put")}
      </div>
    );
  };
  const spotRow = (key: string) => (
    <div key={key} className="ox-spot" data-eid="options.spot">
      <span className="ox-pill num">{price(spot)}</span>
    </div>
  );

  const block = (e: Expiry) => {
    const key = keyOf(e);
    const read = readOf.get(key);
    const shown = opened.has(key);
    const body = read?.data;
    const drawn = body ? lines(liveOver(body.rows, live)) : [];
    const at = spotIndex(drawn, spot);
    const atm = body?.expiries.find((one) => one.expiry === e.expiry && one.root === e.root)?.atm_strike;
    const move = drawn.find((line) => line.strike === Number(atm))?.call?.std_dev ?? null;
    return (
      <div key={key} className="ox-group" data-eid="options.expiry" data-expiry={e.expiry} data-root={e.root}>
        <button type="button" className="ox-exp" aria-expanded={shown} onClick={() => toggle(e)}>
          <ChevronDown size={16} strokeWidth={1.75} className={shown ? undefined : "shut"} aria-hidden />
          <span className="ox-dte">{e.dte}D</span>
          <span>{weekday(e.expiry)}</span>
          <span>{shortDate(e.expiry)}</span>
          {e.root !== underlying && <span className="ox-dim">{e.root}</span>}
          {move !== null && <span className="ox-dim" data-tip="The move implied by expiry, one standard deviation">{pct(move)}</span>}
        </button>
        {shown &&
          (read?.error ? (
            <p className="ox-said" data-eid="options.expiry.refused">
              {read.error instanceof Refused ? refusalLine(read.error.status, read.refusal) : read.error.message}
            </p>
          ) : !body ? (
            <p className="ox-said" data-eid="options.expiry.loading">
              Loading {shortDate(e.expiry)} strikes
            </p>
          ) : drawn.length === 0 ? (
            <p className="ox-said">No strikes listed</p>
          ) : (
            <div className="ox-rows">
              {drawn.map((line, i) => [i === at && spotRow(`spot-${line.strike}`), row(line)])}
              {at === drawn.length && spotRow("spot-end")}
            </div>
          ))}
      </div>
    );
  };

  const indicative = reads.some((read) => read.data?.feed === "indicative") || listing.data?.feed === "indicative";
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
    const read = day === null ? undefined : readOf.get(day);
    const body = read?.data;
    const drawn = body ? lines(liveOver(body.rows, live)) : [];
    const at = spotIndex(drawn, spot);
    const land = compact === "landscape";
    // The draft's line: the structure, its legs and the kernel's net (a lone contract's limit, a buy's a debit).
    const single = !draft?.legs?.length;
    const net = draft ? (single ? Number(draft.price) * (legs[0]?.side === "Sell" ? -1 : 1) : signedNet(draft.net)) : null;
    const line = legTicket
      ? [structureName(byStrike(legs), draft!.net), `${legs.length} leg${legs.length > 1 ? "s" : ""}`, net === null || Number.isNaN(net) ? null : `${price(Math.abs(net))} ${net < 0 ? "credit" : "debit"}`].filter(Boolean)
      : null;
    const more = (f: Figures | null, side: "call" | "put", itm: boolean) => {
      const cells = [count(f?.oi ?? null), greek(f?.delta ?? null), pct(f?.iv ?? null)].map((text, i) => (
        <span key={i} className={`oxp-x num${itm ? " itm" : ""}`}>
          {f ? text : DASH}
        </span>
      ));
      return side === "call" ? cells : cells.reverse();
    };
    const cell = (f: Figures | null, side: "call" | "put", q: "bid" | "ask", itm: boolean) => {
      const px = f?.[q] ?? null;
      const act: SpreadLeg["side"] = q === "bid" ? "Sell" : "Buy";
      const on = f !== null && staged.get(f.occ) === act;
      return f === null || px === null ? (
        <span key={`${side}.${q}`} className={`oxp-q oxp-none${itm ? " itm" : ""}`} data-eid={`options.cell.${side}.${q}`}>
          {DASH}
        </span>
      ) : (
        <button
          key={`${side}.${q}`}
          type="button"
          className={`oxp-q num${itm ? " itm" : ""}`}
          data-eid={`options.${q}`}
          data-occ={f.occ}
          data-leg={on ? act : undefined}
          aria-pressed={on}
          // The visible price, then its side's tag, lead the name.
          aria-label={`${price(px)} ${act} ${f.occ}`}
          data-tip={stage === null ? STAGE_LOADING : undefined}
          disabled={stage === null}
          onClick={() => void pick(f.occ, act)}
        >
          {price(px)}
          {on && <small> {act}</small>}
        </button>
      );
    };
    const phoneRow = (one: Line) => {
      const [call, put] = spot === null ? [false, false] : [one.strike < spot, one.strike > spot];
      return (
        <div key={one.strike} className="oxp-cr" data-eid="options.row" data-strike={String(one.strike)}>
          {land && more(one.call, "call", call)}
          {cell(one.call, "call", "bid", call)}
          {cell(one.call, "call", "ask", call)}
          <b className="oxp-k num">{strikeText(one.strike)}</b>
          {cell(one.put, "put", "bid", put)}
          {cell(one.put, "put", "ask", put)}
          {land && more(one.put, "put", put)}
        </div>
      );
    };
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
            <Underlying chart={chart} underlying={item} onUnderlying={onUnderlying} />
            {day !== null && (
              <Dropdown
                className="oxp-expiry"
                eid="options.expiry.pick"
                label="Expiration"
                value={day}
                options={expiries.map((e) => ({ value: keyOf(e), label: `${shortDate(e.expiry, expiries[0]!.expiry.slice(0, 4))} · ${e.dte}d${e.root !== underlying ? ` · ${e.root}` : ""}` }))}
                onValueChange={pickDay}
              />
            )}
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
            <p className="ox-said">{listing.error instanceof Refused ? refusalLine(listing.error.status, listing.refusal) : listing.error.message}</p>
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
              {drawn.map((one, i) => [i === at && phoneSpot(`spot-${one.strike}`), phoneRow(one)])}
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
    <div className="ox-chain" data-eid="options.chain" style={{ "--ox-fit": `${fit}px` } as CSSProperties}>
      <div className="ox-filters">
        <Underlying chart={chart} underlying={item} onUnderlying={onUnderlying} />
        {spot !== null && <span className="ox-quote num">{price(spot)}</span>}
        {asOf !== null && (
          <span className="ox-asof num" data-eid="options.asof">
            As of {asOfIn(zone)(asOf / 1000)}
            {lapsed !== null && ` · Live prices lapsed (${lapsed})`}
          </span>
        )}
        <IconAct label="Refresh chain" eid="options.refresh" icon={RefreshCw} onClick={() => void rereadChain(item)} />
      </div>
      <Stats underlying={item} />
      {indicative && (
        <p className="ox-note" data-eid="options.indicative">
          {INDICATIVE}
        </p>
      )}
      {listing.error ? (
        <p className="ox-said">{listing.error instanceof Refused ? refusalLine(listing.error.status, listing.refusal) : listing.error.message}</p>
      ) : (
        <div className="ox-table" data-eid="options.table" ref={setTable}>
          <div className="ox-head">
            <div className="ox-h1">
              <span />
              <div className="ox-mid">
                <span>Calls</span>
                <span>Puts</span>
              </div>
              <span />
            </div>
            <div className="ox-h2">
              {(["call", "put"] as const).map((side) => (
                <Side key={side} side={side} label={SIDES[side]} take={take} order={side === "call" ? 0 : 2}>
                  <div className="ox-cols" style={{ width: SIDE_W }}>
                    {COLUMNS.map((one) => (
                      <span key={one.id} className="ox-c" style={{ width: one.width }}>
                        {one.head}
                      </span>
                    ))}
                  </div>
                </Side>
              ))}
              <div className="ox-mid" style={{ order: 1 }}>
                <span>Bid</span>
                <span>Ask</span>
                <span className="ox-k">Strike</span>
                <span>Bid</span>
                <span>Ask</span>
              </div>
            </div>
          </div>
          {listing.data ? (
            expiries.length === 0 ? <p className="ox-said">No expiries listed for {underlying}</p> : expiries.map(block)
          ) : (
            <p className="ox-said" data-eid="options.listing.loading">
              Loading {underlying} expiries
            </p>
          )}
        </div>
      )}
      {said && <p className="ox-said">{said}</p>}
      {ticket}
    </div>
  );
}
