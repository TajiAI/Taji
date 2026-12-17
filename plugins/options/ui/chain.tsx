// The Option chain's wide table, shared by the built-in (`ChainMode.tsx`) and a fork of it, so it imports what a
// written pane may alone: the kernel's listing paints every expiry, the first four are read at once and the rest as they
// open, each its 20 strikes about spot, its loading and refusal its own. Calls' Bid and Ask, the strike, puts' Bid and Ask
// hold the centre; each side's other columns scroll under one offset. The ITM side is shaded, a hovered or staged side
// lit, the spot a pill between the strikes around it. A quote's click is its container's (`onQuote`). Each shown
// expiry's `chains` stream, asked the strikes drawn once the read has rows, moves its contracts' cells in place over the
// read's snapshot, which shows alone while the stream is refused or lapsed (the head names a lapse); the head states when
// the stalest read expiry stood, advancing with the newest streamed frame, and Refresh reads every one again.
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactElement, type ReactNode } from "react";
import {
  asOfIn,
  ChevronDown,
  DelayedChip,
  IconAct,
  INDICATIVE,
  Logo,
  RefreshCw,
  Refused,
  refusalLine,
  rereadChain,
  textOf,
  Updown,
  useChain,
  useChainEach,
  useDisplayTz,
  useScrollRegion,
  useTicksEach,
  type ChainRow,
  type Expiry,
} from "@taji/plugin";
import { COLUMNS, DASH, dollars, FIRST_READ, lines, LISTING, liveOver, pct, price, shortDate, sideFit, spotIndex, strikeText, weekday, type Figures, type Line } from "./model";

type ChainRead = ReturnType<typeof useChain>;
type Act = "Buy" | "Sell";

export const keyOf = (e: Expiry) => `${e.expiry} ${e.root}`;
const SIDES = { call: "Calls", put: "Puts" };
const SIDE_W = COLUMNS.reduce((sum, one) => sum + one.width, 0);

export type ChainView = {
  item: string;
  underlying: string;
  listing: ChainRead;
  expiries: Expiry[];
  reads: ChainRead[];
  readOf: Map<string, ChainRead>;
  opened: Set<string>;
  toggle(e: Expiry): void;
  day: string | null;
  live: Map<string, ChainRow>;
  lapsed: string | null;
  spot: number | null;
  rows: ChainRow[];
  rowOf(occ: string): ChainRow | undefined;
  asOf: number | null;
  indicative: boolean;
  /** Who serves the chain where its feed is delayed (Yahoo's), and how late, else null: every row, and every figure off
   *  them, is late. */
  delay: { provider: string | null; delay_s: number | null } | null;
};

/** `item`'s chain: its listing, the expiries read and open, their streams and the figures over them. `day` given (the
 *  phone): that expiry, or the first, is read and streamed alone; omitted: the open expiries. */
export function useChainView(item: string, day?: string | null): ChainView {
  const underlying = textOf(item);
  const listing = useChain(item, LISTING);
  const expiries = listing.data?.expiries ?? [];
  // Open and read, by expiry: the first open, the first four read; opening one reads it, and a read stays.
  const [open, setOpen] = useState<Set<string> | null>(null);
  const [asked, setAsked] = useState<Set<string>>(new Set());
  const opened = open ?? new Set(expiries.slice(0, 1).map(keyOf));
  // The phone's one expiry: the first listed until one is picked, which reads it.
  const shown = day === undefined ? null : (day ?? (expiries[0] ? keyOf(expiries[0]) : null));
  useEffect(() => {
    if (day) setAsked((was) => (was.has(day) ? was : new Set([...was, day])));
  }, [day]);
  const reading = expiries.filter((e, i) => i < FIRST_READ || asked.has(keyOf(e)) || keyOf(e) === day);
  const reads = useChainEach(item, reading.map((e) => ({ expiry: e.expiry, root: e.root })));
  const readOf = new Map(reading.map((e, i) => [keyOf(e), reads[i]!]));
  const toggle = (e: Expiry) => {
    const key = keyOf(e);
    setAsked((was) => new Set([...was, key]));
    setOpen(new Set([...opened].filter((one) => one !== key).concat(opened.has(key) ? [] : [key])));
  };
  // Each shown expiry streamed once its read has rows, asking the strikes it draws: the open expiries, or the phone's one.
  const bounds = new Map<string, [string, string]>();
  for (const e of expiries) {
    if (!(day === undefined ? opened.has(keyOf(e)) : keyOf(e) === shown)) continue;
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
  const snapshots = reads.flatMap((read) => (read.data?.snapshot == null ? [] : [read.data.snapshot]));
  // The stalest read stood at `snapshots`' least; a streamed cell is newer, so the head advances with the newest frame.
  const asOf = snapshots.length === 0 ? null : Math.max(Math.min(...snapshots), ...ticks.flatMap((one) => (one.at === undefined ? [] : [one.at])));
  const indicative = reads.some((read) => read.data?.feed === "indicative") || listing.data?.feed === "indicative";
  const late = [...reads.map((read) => read.data), listing.data].find((body) => body?.feed === "delayed");
  const delay = late ? { provider: late.provider ?? null, delay_s: late.delay_s ?? null } : null;
  return { item, underlying, listing, expiries, reads, readOf, opened, toggle, day: shown, live, lapsed, spot, rows, rowOf, asOf, indicative, delay };
}

/** The underlying's button: its logo, its symbol and the chevrons of a select. */
export function UnderlyingButton({ underlying, onClick, eid = "options.underlying" }: { underlying: string; onClick(): void; eid?: string }): ReactElement {
  return (
    <button type="button" className="select ox-filter ox-under" data-eid={eid} data-tip="Underlying symbol" data-tip-side="bottom" onClick={onClick}>
      <Logo symbol={underlying} cls="equity" size={18} />
      <span className="select-v">{underlying}</span>
      <Updown />
    </button>
  );
}

/** One side of the chain, its columns scrolled under the table's shared offset (`take` sets it as the side mounts), a
 *  keyboard stop named `label` while they overflow. */
export function Side({ side, label, take, order, children }: { side: "call" | "put"; label: string; take: (node: HTMLDivElement | null) => void; order?: number; children: ReactNode }): ReactElement {
  const { ref, ...region } = useScrollRegion<HTMLDivElement>(label);
  const both = useCallback((node: HTMLDivElement | null) => (ref(node), take(node)), [ref, take]);
  return (
    <div className={`ox-sx ${side}`} ref={both} style={order === undefined ? undefined : { order }} {...region}>
      {children}
    </div>
  );
}

/** The wide chain over `view`: `staged` lights a contract's side, `held` non-null disables every quote with it as their
 *  tip, `label` names a quote's act, `stats` stand under the head and `children` follow the table. */
export function ChainTable({
  view,
  staged,
  held,
  label,
  onQuote,
  onSearch,
  stats,
  children,
}: {
  view: ChainView;
  staged: ReadonlyMap<string, Act>;
  held: string | null;
  label(side: Act, occ: string, px: number): string;
  onQuote(occ: string, side: Act): void;
  onSearch(): void;
  stats: ReactNode;
  children?: ReactNode;
}): ReactElement {
  const { item, underlying, listing, expiries, readOf, opened, toggle, live, lapsed, spot, asOf, indicative, delay } = view;
  const zone = useDisplayTz();
  // Every side scrolls with the one scrolled (a shared scrollLeft); a side drawn later takes the offset as it mounts. Only
  // the header's two sides are keyboard stops, so a horizontal swipe over a row scrolls the header's.
  /** Mounted while the listing shows. */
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

  const quote = (f: Figures | null, side: "call" | "put", q: "bid" | "ask") => {
    const px = f?.[q] ?? null;
    const act: Act = q === "bid" ? "Sell" : "Buy";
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
            aria-label={label(act, f.occ, px)}
            data-tip={held ?? undefined}
            disabled={held !== null}
            onClick={() => onQuote(f.occ, act)}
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

  return (
    <div className="ox-chain" data-eid="options.chain" style={{ "--ox-fit": `${fit}px` } as CSSProperties}>
      <div className="ox-filters">
        <UnderlyingButton underlying={underlying} onClick={onSearch} />
        {spot !== null && <span className="ox-quote num">{price(spot)}</span>}
        {delay !== null && <DelayedChip eid="options.delayed" delay={delay} />}
        {asOf !== null && (
          <span className="ox-asof num" data-eid="options.asof">
            As of {asOfIn(zone)(asOf / 1000)}
            {lapsed !== null && ` · Live prices lapsed (${lapsed})`}
          </span>
        )}
        <IconAct label="Refresh chain" eid="options.refresh" icon={RefreshCw} onClick={() => void rereadChain(item)} />
      </div>
      {stats}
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
      {children}
    </div>
  );
}
