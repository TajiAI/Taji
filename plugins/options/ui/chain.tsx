// The Option chain's wide table, shared by the built-in (`ChainMode.tsx`) and a fork of it, so it imports what a
// written pane may alone: the kernel's listing paints every expiry, the first four are read at once and the rest as they
// open, each its 20 strikes about spot, its loading and refusal its own. Calls' Bid and Ask, the strike, puts' Bid and Ask
// hold the centre; each side's other columns scroll under one offset. The ITM side is shaded, a hovered or staged side
// lit, the spot a pill between the strikes around it. A quote's click is its container's (`onQuote`). Each shown
// expiry's `chains` stream, asked the strikes drawn once the read has rows, moves its contracts' cells in place over the
// read's snapshot, which shows alone while the stream is refused or lapsed (the head names a lapse); the head states when
// the stalest read expiry stood, advancing with the newest streamed frame, and Refresh reads every one again. The spot,
// its pill and the shading are the chain's own until its provider's quote of the underlying trades later. An expiry and a
// strike's row are memoised: a frame renders only the rows whose contracts it moved.
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactElement, type ReactNode } from "react";
import {
  asOfIn,
  ChevronDown,
  decimalNumber,
  IconAct,
  INDICATIVE,
  Logo,
  RefreshCw,
  Refused,
  refusalLine,
  rereadChain,
  SourceMark,
  TAJI,
  textOf,
  Unserved,
  Updown,
  useChain,
  useChainEach,
  useDisplayTz,
  useQuote,
  useScrollRegion,
  useTicksEach,
  type ChainRow,
  type Expiry,
} from "@taji/plugin";
import { anyWorkedOut, COLUMN_FIELDS, COLUMNS, DASH, dollars, FIRST_READ, lines, LISTING, liveOver, pct, price, shortDate, sideFit, spotIndex, strikeText, weekday, WORKED_OUT, workedOut, type Figures, type Line } from "./model";

type ChainRead = ReturnType<typeof useChain>;
type Act = "Buy" | "Sell";

export const keyOf = (e: Pick<Expiry, "expiry" | "root">) => `${e.expiry} ${e.root}`;
const SIDES = { call: "Calls", put: "Puts" };
const SIDE_W = COLUMNS.reduce((sum, one) => sum + one.width, 0);

type Late = { provider: string | null; delay_s: number | null } | null;
/** Who serves the first of `bodies` off a delayed feed, and how late; null where every one is live. */
export function lateOf(bodies: ChainRead["data"][]): Late {
  const late = bodies.find((body) => body?.feed === "delayed");
  return late ? { provider: late.provider ?? null, delay_s: late.delay_s ?? null } : null;
}

export type ChainView = {
  item: string;
  underlying: string;
  listing: ChainRead;
  expiries: Expiry[];
  readOf: Map<string, ChainRead>;
  opened: Set<string>;
  toggle(e: Expiry): void;
  day: string | null;
  /** Each streamed date's rows, one array until a frame moves one of them. */
  ticksOf: Map<string, ChainRow[]>;
  lapsed: string | null;
  /** The chain's own, until its provider trades the underlying later. */
  spot: number | null;
  rowOf(occ: string): ChainRow | undefined;
  asOf: number | null;
  indicative: boolean;
  /** Who serves the chain where its feed is delayed (Yahoo's), and how late, else null: every row, and every figure off
   *  them, is late. */
  delay: Late;
  /** Who served its reads. */
  by: (string | null | undefined)[];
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
  const ticksOf = new Map(streamed.map(({ expiry }, i) => [expiry, ticks[i]!.rows as ChainRow[]]));
  const lapsed = ticks.find((one) => one.lapsed !== null)?.lapsed ?? null;

  const rowOf = (occ: string) => {
    const row = reads.flatMap((read) => read.data?.rows ?? []).find((one) => one.contract === occ);
    return row && liveOver(row, ticksOf.get(row.expiry)?.find((one) => one.contract === occ));
  };
  const snapshots = reads.flatMap((read) => (read.data?.snapshot == null ? [] : [read.data.snapshot]));
  // The stalest read stood at `snapshots`' least; a streamed cell is newer, so the head advances with the newest frame.
  const asOf = snapshots.length === 0 ? null : Math.max(Math.min(...snapshots), ...ticks.flatMap((one) => (one.at === undefined ? [] : [one.at])));
  const indicative = reads.some((read) => read.data?.feed === "indicative") || listing.data?.feed === "indicative";
  const bodies = [...reads.map((read) => read.data), listing.data];
  const delay = lateOf(bodies);
  const by = bodies.map((body) => body?.provider);
  // An expiry read's spot before the listing's: overnight a listing may state an index's last close, and never when it was read.
  const own = bodies.find((body) => body?.spot != null);
  const { trade, provider, lapsed: ended } = useQuote(item, true);
  const newer = trade !== null && ended === undefined && provider !== undefined && provider === own?.provider && own.snapshot !== null && trade.at * 1000 > own.snapshot;
  const spot = newer ? trade.price : (own?.spot ?? null);
  return { item, underlying, listing, expiries, readOf, opened, toggle, day: shown, ticksOf, lapsed, spot, rowOf, asOf, indicative, delay, by };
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

type Quoting = {
  /** Non-null disables every quote, as their tip. */
  held: string | null;
  /** Names a quote's act. Module-scope, as every row reads it. */
  label(side: Act, occ: string, px: number): string;
  onQuote(occ: string, side: Act): void;
};
type Taking = { take(node: HTMLDivElement | null): void };

/** The side in the money at `strike`, none with no spot. */
export const itmOf = (strike: number, spot: number | null) => (spot === null ? undefined : strike < spot ? "call" : strike > spot ? "put" : undefined);

/** One side's columns, or a dash each where the strike lists no contract. */
function SideCells({ f, side, take }: { f: Figures | null; side: "call" | "put" } & Taking) {
  return (
    <div className={`ox-sx ${side}`} ref={take}>
      <div className="ox-cols" style={{ width: SIDE_W }}>
        {COLUMNS.map((one) => (
          <span key={one.id} className="ox-c" style={{ width: one.width }} data-eid={`options.cell.${side}.${one.id}`} {...(workedOut(f ?? undefined, [one.id]) && { "data-tip": WORKED_OUT, "data-tip-tap": true })}>
            {f ? one.text(f) : DASH}
          </span>
        ))}
      </div>
    </div>
  );
}

/** One strike's row: rendered again only when its own contracts, its shading or its staged side move, so every prop is a
 *  value or keeps its identity (`lines`). */
const StrikeRow = memo(function StrikeRow({ strike, call, put, itm, callAct, putAct, held, label, onQuote, take }: Line & { itm: "call" | "put" | undefined; callAct: Act | undefined; putAct: Act | undefined } & Quoting & Taking) {
  const quote = (f: Figures | null, side: "call" | "put", q: "bid" | "ask") => {
    const px = f?.[q] ?? null;
    const act: Act = q === "bid" ? "Sell" : "Buy";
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
            aria-pressed={(side === "call" ? callAct : putAct) === act}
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
  return (
    <div className="ox-row" data-eid="options.row" data-strike={String(strike)} data-itm={itm} data-lit={[callAct && "call", putAct && "put"].filter(Boolean).join(" ") || undefined}>
      <SideCells f={call} side="call" take={take} />
      <div className="ox-mid">
        {quote(call, "call", "bid")}
        {quote(call, "call", "ask")}
        <span className="ox-k">{strikeText(strike)}</span>
        {quote(put, "put", "bid")}
        {quote(put, "put", "ask")}
      </div>
      <SideCells f={put} side="put" take={take} />
    </div>
  );
});

/** One expiry: its head, and its strikes while open. Rendered again only when what it shows moves: a closed one is given no
 *  spot and no ticks. */
const ExpiryGroup = memo(function ExpiryGroup({
  e,
  underlying,
  body,
  error,
  refusal,
  shown,
  ticks,
  spot,
  staged,
  onToggle,
  ...quoting
}: {
  e: Expiry;
  underlying: string;
  body: ChainRead["data"];
  error: Error | null;
  refusal: unknown;
  shown: boolean;
  ticks: ChainRow[] | undefined;
  spot: number | null;
  staged: ReadonlyMap<string, Act>;
  onToggle(e: Expiry): void;
} & Quoting &
  Taking) {
  const drawn = useMemo(() => (shown && body ? lines(body.rows, ticks) : []), [shown, body, ticks]);
  const at = spotIndex(drawn, spot);
  // The kernel's at-the-money call states the move.
  const atm = Number(body?.expiries.find((one) => one.expiry === e.expiry && one.root === e.root)?.atm_strike);
  const call = body?.rows.find((one) => one.right === "call" && Number(one.strike) === atm);
  const live = call && liveOver(call, ticks?.find((one) => one.contract === call.contract));
  const move = decimalNumber(live?.std_dev);
  const pill = (key: string) => (
    <div key={key} className="ox-spot" data-eid="options.spot">
      <span className="ox-pill num">{price(spot)}</span>
    </div>
  );
  return (
    <div className="ox-group" data-eid="options.expiry" data-expiry={e.expiry} data-root={e.root}>
      <button type="button" className="ox-exp" aria-expanded={shown} onClick={() => onToggle(e)}>
        <ChevronDown size={16} strokeWidth={1.75} className={shown ? undefined : "shut"} aria-hidden />
        <span className="ox-dte">{e.dte}D</span>
        <span>{weekday(e.expiry)}</span>
        <span>{shortDate(e.expiry)}</span>
        {e.root !== underlying && <span className="ox-dim">{e.root}</span>}
        {move !== null && <span className="ox-dim" data-tip={`The move implied by expiry, one standard deviation${workedOut(live, ["std_dev"]) ? `\n${WORKED_OUT}` : ""}`}>{pct(move)}</span>}
      </button>
      {shown &&
        (error ? (
          <p className="ox-said" data-eid="options.expiry.refused">
            {error instanceof Refused ? refusalLine(error.status, refusal) : error.message}
          </p>
        ) : !body ? (
          <p className="ox-said" data-eid="options.expiry.loading">
            Loading {shortDate(e.expiry)} strikes
          </p>
        ) : drawn.length === 0 ? (
          <p className="ox-said">No strikes listed</p>
        ) : (
          <div className="ox-rows">
            {drawn.map((line, i) => [
              i === at && pill(`spot-${line.strike}`),
              <StrikeRow
                key={line.strike}
                {...line}
                {...quoting}
                itm={itmOf(line.strike, spot)}
                callAct={line.call ? staged.get(line.call.occ) : undefined}
                putAct={line.put ? staged.get(line.put.occ) : undefined}
              />,
            ])}
            {at === drawn.length && pill("spot-end")}
          </div>
        ))}
    </div>
  );
});

/** The wide chain over `view`: `staged` lights a contract's side, `stats` stand under the head and `children` follow the
 *  table. */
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
  onSearch(): void;
  stats: ReactNode;
  children?: ReactNode;
} & Quoting): ReactElement {
  const { item, underlying, listing, expiries, readOf, opened, toggle, ticksOf, lapsed, spot, asOf, indicative, delay, by } = view;
  const zone = useDisplayTz();
  // Every side scrolls with the one scrolled (a shared scrollLeft); a side drawn later takes the offset as it mounts. Only
  // the header's two sides are keyboard stops, so a horizontal swipe over a row scrolls the header's.
  /** Mounted while the listing shows. */
  const [table, setTable] = useState<HTMLDivElement | null>(null);
  const x = useRef(0);
  // The latest acts, read when one is pressed: a memoised row is handed the same function every render.
  const acts = useRef({ onQuote, toggle });
  acts.current = { onQuote, toggle };
  const quoted = useCallback((occ: string, side: Act) => acts.current.onQuote(occ, side), []);
  const toggled = useCallback((e: Expiry) => acts.current.toggle(e), []);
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

  const block = (e: Expiry) => {
    const key = keyOf(e);
    const read = readOf.get(key);
    const shown = opened.has(key);
    return (
      <ExpiryGroup
        key={key}
        e={e}
        underlying={underlying}
        body={read?.data}
        error={read?.error ?? null}
        refusal={read?.refusal}
        shown={shown}
        ticks={shown ? ticksOf.get(e.expiry) : undefined}
        spot={shown ? spot : null}
        staged={staged}
        held={held}
        label={label}
        onQuote={quoted}
        onToggle={toggled}
        take={take}
      />
    );
  };

  const taji = expiries.some((e) => opened.has(keyOf(e)) && anyWorkedOut(readOf.get(keyOf(e))?.data?.rows ?? [], ticksOf.get(e.expiry), COLUMN_FIELDS));

  return (
    <div className="ox-chain" data-eid="options.chain" style={{ "--ox-fit": `${fit}px` } as CSSProperties}>
      <div className="ox-filters">
        <UnderlyingButton underlying={underlying} onClick={onSearch} />
        {spot !== null && <span className="ox-quote num">{price(spot)}</span>}
        <span className="ox-from">
          <SourceMark eid="options.source" product="chains" item={item} by={taji ? [...by, TAJI] : by} delay={delay} />
          {asOf !== null && (
            <span className="ox-asof num" data-eid="options.asof">
              As of {asOfIn(zone)(asOf / 1000)}
              {lapsed !== null && ` · Live prices lapsed (${lapsed})`}
            </span>
          )}
        </span>
        <IconAct label="Refresh chain" eid="options.refresh" icon={RefreshCw} onClick={() => void rereadChain(item)} />
      </div>
      {stats}
      {indicative && (
        <p className="ox-note" data-eid="options.indicative">
          {INDICATIVE}
        </p>
      )}
      {listing.error ? (
        <Unserved label="The option chain" product="chains" cls="option" error={listing.error} eid="options.unserved" />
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
