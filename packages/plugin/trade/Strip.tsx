// An order ticket's live book and its instrument's figures, as the DOM streams them on `/ws/market`. The strip is the
// `depth` book's best five levels a side where a linked provider streams it, else the quote's best bid and ask with
// their sizes: asks above, bids below, each a price and a bar its size against the largest shown, a size the source
// states none of a price alone. The figures are the quote's, its day's and, an option's, its chain row's, and High, Low
// and Volume the daily bar's a chart streams; each the kernel's, `—` where it serves none. The strip and the figures
// each sit under a disclosure that stays open or shut on every ticket, kept in the window's settings.
import { ChevronRight } from "lucide-react";
import { useEffect, useState, useSyncExternalStore, type CSSProperties, type ReactNode } from "react";
import { DASH, size } from "@taji/kit/book/rows";
import { decimalNumber } from "@taji/kit/state/arrow";
import type { ArrowRow } from "@taji/kit/state/rows";
import { quoteOff } from "@taji/kit/trade/rules";
import { feedBars, type BarFrame } from "../state/bars";
import { useQuote, type ChainRow } from "../state/data";
import { useDayQuote, type Quote } from "../state/quotes";
import { keep, setting, subscribe as onSettings } from "../state/settings";
import { useTicks } from "../state/ticks";
import "@taji/kit/ui/said.css";
import "./strip.css";

export type Level = { price: number; size: number | null };
export type Top = { asks: Level[]; bids: Level[] };

/** The DOM's own zoom-1 ask, so a DOM on the symbol shares the stream. */
const DEPTH = { ticks: 1 };

/** The book's best `levels` a side, best first: the `depth` rows where any is served, else the quote's best bid and ask;
 *  a size the source states none of null. */
export function topOf(depth: ArrowRow[], quote: Pick<Quote, "bid" | "ask" | "bidSize" | "askSize">, levels = 5): Top {
  const side = (word: "bid" | "ask") =>
    depth
      .flatMap((row) => {
        const price = decimalNumber(row.price);
        return row.side === word && price !== null ? [{ price, size: decimalNumber(row.size) }] : [];
      })
      .sort((a, b) => (word === "bid" ? b.price - a.price : a.price - b.price))
      .slice(0, levels);
  const [bids, asks] = [side("bid"), side("ask")];
  if (bids.length + asks.length > 0) return { bids, asks };
  return {
    bids: quote.bid === null ? [] : [{ price: quote.bid, size: quote.bidSize }],
    asks: quote.ask === null ? [] : [{ price: quote.ask, size: quote.askSize }],
  };
}

/** A side's bar and size, the bar growing from the price outward; nothing where the size is unstated. */
function Cell({ side, level, peak }: { side: "bid" | "ask"; level: Level | undefined; peak: number }) {
  const n = level?.size ?? null;
  return (
    <span className={`bk-cell ${side}`}>
      {n !== null && <i className="bk-bar" aria-hidden style={{ "--f": peak > 0 ? n / peak : 0 } as CSSProperties} />}
      {n !== null && <span className="bk-size">{size(n)}</span>}
    </span>
  );
}

/** One price's row: its side named for a reader, its price, its bar on its side of the price. */
function Row({ side, level, peak, fmt }: { side: "bid" | "ask"; level: Level; peak: number; fmt: (n: number) => string }) {
  return (
    <span className={`bk-row ${side}`} data-eid={`book.${side}`}>
      <Cell side="bid" level={side === "bid" ? level : undefined} peak={peak} />
      <span className="bk-px">
        <span className="said-unseen">{side === "bid" ? "Bid " : "Ask "}</span>
        {fmt(level.price)}
      </span>
      <Cell side="ask" level={side === "ask" ? level : undefined} peak={peak} />
    </span>
  );
}

/**
 * A disclosure `summary` names, open or shut as the setting `kept` holds (`open` until one is kept), so every ticket
 * shows it alike and a reload keeps it; with `kept` null (a spread's leg) its own.
 */
function Fold({ kept, open, eid, summary, children }: { kept: string | null; open: boolean; eid: string; summary: ReactNode; children: ReactNode }) {
  const snapshot = () => {
    if (kept === null) return undefined;
    const value = setting<unknown>(kept, open);
    return typeof value === "boolean" ? value : open;
  };
  const held = useSyncExternalStore(onSettings, snapshot, snapshot);
  return (
    <details className="bk-fold" data-eid={eid} open={held} onToggle={(e) => kept !== null && e.currentTarget.open !== held && keep(kept, e.currentTarget.open)}>
      <summary data-eid={`${eid}.toggle`}>
        <ChevronRight size={16} strokeWidth={1.75} aria-hidden />
        {summary}
      </summary>
      {children}
    </details>
  );
}

/** The live book under a ticket's sides, under "Book": the asks over the bids, `spread` between them; `one`, a spread's
 *  leg, its best bid and ask on one row, spans throughout so a disclosure's summary can hold it. */
export function BookStrip({ item, fmt, spread = null, one = false, eid }: { item: string; fmt: (n: number) => string; spread?: string | null; one?: boolean; eid: string }) {
  const depth = useTicks("depth", item, DEPTH);
  const quote = useQuote(item, true);
  const top = topOf(depth.rows, quote, one ? 1 : 5);
  const peak = Math.max(0, ...[...top.asks, ...top.bids].map((level) => level.size ?? 0));
  const off = quoteOff(quote) || undefined;
  if (one) {
    const [bid, ask] = [top.bids[0], top.asks[0]];
    return (
      <span className="bk one num" data-eid={eid} data-off={off}>
        <Cell side="bid" level={bid} peak={peak} />
        <span className="bk-px" data-eid="book.bid">
          <span className="said-unseen">Bid </span>
          {bid ? fmt(bid.price) : DASH}
        </span>
        <span className="bk-px" data-eid="book.ask">
          <span className="said-unseen">Ask </span>
          {ask ? fmt(ask.price) : DASH}
        </span>
        <Cell side="ask" level={ask} peak={peak} />
      </span>
    );
  }
  if (top.asks.length + top.bids.length === 0 && spread === null) return null;
  return (
    <Fold kept="taji.ticket.book" open eid={`${eid}.fold`} summary="Book">
    <span className="bk num" data-eid={eid} data-off={off}>
      {[...top.asks].reverse().map((level) => (
        <Row key={`a${level.price}`} side="ask" level={level} peak={peak} fmt={fmt} />
      ))}
      <span className="bk-mid" data-eid={`${eid}.spread`}>
        {spread !== null && (
          <>
            <span className="said-unseen">Spread </span>
            {spread}
          </>
        )}
      </span>
      {top.bids.map((level) => (
        <Row key={`b${level.price}`} side="bid" level={level} peak={peak} fmt={fmt} />
      ))}
    </span>
    </Fold>
  );
}

const grouped = (n: number | null | undefined) => (n == null ? DASH : n.toLocaleString("en-US", { maximumFractionDigits: 0 }));
const minus = (text: string) => text.replace("-", "−");
const greek = (text: string | null | undefined) => (decimalNumber(text) === null ? DASH : minus(Number(text).toFixed(4)));
const percent = (text: string | null | undefined) => (decimalNumber(text) === null ? DASH : `${minus((Number(text) * 100).toFixed(2))}%`);

/** Figure cells, each a `<dl>` of one figure or a pair stacked. */
function Grid({ cells, label }: { cells: [string, string][][]; label: string }) {
  return (
    <div className="bk-figs num" role="group" aria-label={label}>
      {cells.map((cell) => (
        <dl key={cell[0]![0]}>
          {cell.map(([k, v]) => (
            <div key={k} data-eid="book.figure" data-figure={k}>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          ))}
        </dl>
      ))}
    </div>
  );
}

/** `item`'s newest daily bar on the `bars` stream a chart reads, the forming one while its day trades; null until one streams. */
function useDayBar(item: string): BarFrame | null {
  const [bar, setBar] = useState<BarFrame | null>(null);
  useEffect(() => {
    setBar(null);
    const newest = (rows: BarFrame[]) => {
      const last = rows.at(-1);
      if (last) setBar((held) => (held && held.t > last.t ? held : last));
    };
    return feedBars(item, "D", undefined, undefined, undefined, { history: newest, live: newest, status: () => {}, from: () => undefined });
  }, [item]);
  return bar;
}

/**
 * An instrument's figures under a disclosure that `summary` names, shut until opened (a spread's `leg` on its own), in
 * pairs: Bid and Ask with their sizes, `mark` (the kernel's mid) and Previous close, the daily bar's High and Low, Last
 * trade and the daily bar's Volume; `option`, an option's chain row (`{}` until it streams, null off an option), pairs
 * Last trade with Implied volatility and Volume with Open interest, and adds the Greeks.
 */
export function Stats({ item, fmt, mark, option, summary, eid, leg = false }: { item: string; fmt: (n: number) => string; mark: string | null; option: Partial<ChainRow> | null; summary: ReactNode; eid: string; leg?: boolean }) {
  const quote = useQuote(item, true);
  const day = useDayQuote(item);
  const bar = useDayBar(item);
  const px = (text: string | null | undefined) => (decimalNumber(text) === null ? DASH : fmt(Number(text)));
  const sided = (price: number | null, n: number | null) => (price === null ? DASH : n === null ? fmt(price) : `${fmt(price)} × ${size(n)}`);
  const [last, volume]: [string, string][] = [
    ["Last trade", px(option?.last ?? (day?.lapsed === undefined ? day?.last : null))],
    ["Volume", grouped(bar?.v)],
  ];
  const cells: [string, string][][] = [
    [["Bid", sided(quote.bid, quote.bidSize)], ["Ask", sided(quote.ask, quote.askSize)]],
    [["Mark", px(option?.mid ?? mark)], ["Previous close", px(day?.prev_close)]],
    [["High", bar ? fmt(bar.h) : DASH], ["Low", bar ? fmt(bar.l) : DASH]],
    ...(option
      ? [
          [last, ["Implied volatility", percent(option.iv)]],
          [volume, ["Open interest", grouped(option.open_interest)]],
        ]
      : [[last, volume]]),
  ] as [string, string][][];
  return (
    <Fold kept={leg ? null : "taji.ticket.stats"} open={false} eid={eid} summary={summary}>
      <Grid cells={cells} label="Figures" />
      {option && (
        <>
          <p className="bk-h">The Greeks</p>
          <Grid cells={(["delta", "gamma", "theta", "vega", "rho"] as const).map((g) => [[g[0]!.toUpperCase() + g.slice(1), greek(option[g])]])} label="The Greeks" />
        </>
      )}
    </Fold>
  );
}
