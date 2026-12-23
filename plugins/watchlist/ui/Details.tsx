// The picked symbol's details under the Watchlist: who it is
// (`get/details`), its last price and change off its watchlist row, the
// post-market line once the session has closed, then Key stats. A figure no
// source states is left out, never shown as a dash.
import { Moon, Pencil, Sun } from "lucide-react";
import { useMemo } from "react";
import { useScoped } from "@taji/kit/ui/scoped";
import { fmtPrice, specOf, type WireSpec } from "@taji/kit/chart/instrument";
import { isFund } from "@taji/kit/advanced/rows";
import { shortInterestOf, type ShortInterest } from "@taji/kit/financials/rows";
import { DetailsMenus, KeyRows, useChecked } from "./Sections";
import Volume from "./Volume";
import { Slot } from "@taji/plugin/window";
import { type DockProps, QUOTED, Refused, useDayQuote, useDisplayTz, useNode, useProduct, type DetailsRow } from "@taji/plugin";
import { decimalNumber } from "@taji/kit/state/arrow";
import { classOf, symbolsWord, textOf } from "@taji/kit/state/item";
import { extendedWords, priceOf } from "@taji/kit/state/quote";
import { OffChip } from "@taji/kit/ui/DelayedChip";
import { named } from "@taji/kit/link/forms";
import Logo from "@taji/kit/ui/Logo";
import { SourceMark, TAJI, Unserved } from "@taji/plugin";
import { offsetOf } from "@taji/kit/shell/zones";
import { usePicked } from "./picked";
import SymbolNotes, { openNotes, useNotesShown } from "./SymbolNotes";
import { percent } from "@taji/kit/book/rows";
import { digits, hue, isSection, offWords, signed, useWatchlist, withDay } from "./Watchlist";
import type { WatchRow } from "@taji/kit/desk/rows";
import { compact } from "@taji/kit/desk/figures";

const STOCK = ["stock"];
const DATE = new Intl.DateTimeFormat("en-US", {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});

/** The Key stats in its order, each for the kinds it names
 *  (every kind where none): label, kinds, value. The volumes are the Volume section: shown, it holds them;
 *  else a stock's go last, behind the chevron. */
const VOLUMES = ["Volume", "Average Volume (30D)"];
const STATS: [
  string,
  string[] | null,
  (body: DetailsRow, row: WatchRow, now: number, tz: string, short: ShortInterest | null) => string | null,
][] = [
  [
    "Next earnings report",
    STOCK,
    (body, _, now, tz) => (body.next_earnings ? untilWord(body.next_earnings, now, tz) : null),
  ],
  ["Volume", null, (_, row) => compact(row.volume)],
  ["Average Volume (30D)", null, (body) => compact(decimalNumber(body.avg_volume_30d))],
  [
    "Market capitalization",
    STOCK,
    (body) => compact(decimalNumber(body.market_cap)),
  ],
  [
    "Dividend yield (indicated)",
    [...STOCK, "etf", "fund"],
    (body) => {
      const pct = decimalNumber(body.dividend_yield);
      return pct === null ? null : `${pct.toFixed(2)}%`;
    },
  ],
  [
    "Price to earnings Ratio (TTM)",
    STOCK,
    (body) => {
      const pe = decimalNumber(body.pe);
      return pe === null ? null : pe.toFixed(2);
    },
  ],
  ["Shares float", STOCK, (body) => compact(decimalNumber(body.float))],
  ["Short interest", STOCK, (_b, _r, _n, _t, short) => compact(short?.shares ?? null)],
  ["Days to cover", STOCK, (_b, _r, _n, _t, short) => (short?.days == null ? null : short.days.toFixed(2))],
];

/** The details column each Key stat is read off; Volume is the quote's and the short interest its own read's. */
const COLUMN: Record<string, string> = {
  "Next earnings report": "next_earnings",
  "Average Volume (30D)": "avg_volume_30d",
  "Market capitalization": "market_cap",
  "Dividend yield (indicated)": "dividend_yield",
  "Price to earnings Ratio (TTM)": "pe",
  "Shares float": "float",
};
/** The details columns drawn above the Key stats. */
const HEAD = ["name", "exchange", "currency", "sector", "industry"];

/** Whose the pane's figures are: `by` each provider once, the quote's (`source`) first, then those of the columns drawn
 *  (`avg` the Volume section's average); `tips` each of the `stats` that is not the first's, by its label. */
export function sourcesOf(body: DetailsRow | null, source: string | null, stats: [string, string][], short: ShortInterest | null, avg = false): { by: string[]; tips: Record<string, string> } {
  const stated = new Map((body?.sources ?? []).map((one) => [one.column, one.provider]));
  const whose = (label: string) => (label === "Short interest" ? short?.by : label === "Days to cover" ? short?.daysBy : stated.get(COLUMN[label] ?? ""));
  const each = stats.map(([label]) => [label, whose(label)] as const);
  const drawn = [source, ...HEAD.map((column) => stated.get(column)), avg ? stated.get("avg_volume_30d") : null, ...each.map(([, one]) => one)];
  const by = [...new Set(drawn.filter((one) => typeof one === "string"))];
  const tips = each.flatMap(([label, one]) => (one && one !== by[0] ? [[label, one === TAJI ? "Worked out by Taji" : `Stated by ${named(one)}`]] : []));
  return { by, tips: Object.fromEntries(tips) };
}

/** The "In 18 days" for a coming `day` (`YYYY-MM-DD`), counted in whole days from today in `tz`, else the
 *  day's date. */
function untilWord(day: string, now: number, tz: string): string {
  const at = Date.parse(`${day}T00:00:00Z`);
  // Today's date in `tz` read off its parts: a locale's date string is CLDR's to change.
  const part = Object.fromEntries(
    new Intl.DateTimeFormat("en-US", { timeZone: tz, year: "numeric", month: "numeric", day: "numeric" }).formatToParts(now).map((one) => [one.type, Number(one.value)]),
  );
  const today = Date.UTC(part.year!, part.month! - 1, part.day!);
  const days = Math.round((at - today) / 86_400_000);
  return days > 1 ? `In ${days} days` : days === 1 ? "In 1 day" : DATE.format(at);
}

/** The parts stated, a grey dot between each two. */
function joined(parts: (string | null)[]) {
  return parts
    .filter((part): part is string => Boolean(part))
    .flatMap((part, i) => [
      ...(i > 0
        ? [<span key={`dot${i}`} className="dt-dot" aria-hidden />]
        : []),
      <span key={part}>{part}</span>,
    ]);
}

/** The Key stats rows `body` and `row` state for the symbol's kind (an equity no source calls an ETF is a stock), the
 *  volumes left to the Volume section where `volumes` is false, days counted in `tz` (the display zone's default where
 *  none), the stock's latest `short` interest where a source states one. */
export function keyStats(
  body: DetailsRow | null,
  row: WatchRow,
  now = Date.now(),
  volumes = true,
  tz = "America/New_York",
  short: ShortInterest | null = null,
): [string, string][] {
  // No answer states nothing: every field reads absent.
  const held = body ?? ({} as DetailsRow);
  const kind =
    held.kind ?? (row.class === "equity" ? "stock" : row.class);
  const rows = STATS.flatMap(([label, kinds, value]) => {
    if (!volumes && VOLUMES.includes(label)) return [];
    const text =
      kinds === null || kinds.includes(kind) ? value(held, row, now, tz, short) : null;
    return text == null ? [] : [[label, text] as [string, string]];
  });
  const last = (label: string) => Number(kind === "stock" && VOLUMES.includes(label));
  return rows.sort(([a], [b]) => last(a) - last(b));
}

/** The chart's clock (the bottom bar's): `13:22 UTC-4` in the display zone. */
export const stampIn = (zone: string, at: Date) =>
  `${at.toLocaleTimeString("en-GB", { timeZone: zone, hour: "2-digit", minute: "2-digit" })} ${offsetOf(zone, at)}`;

/** The price lines, each a price beside the move of its own session: the regular session's (its close once it ended,
 *  else the last) beside its change, and where the kernel states an extended move, the last beside that move under the
 *  session it trades in. */
export function quoteLine(row: WatchRow): {
  price: number;
  change: number | null;
  pct: number | null;
  ext: { price: number; change: number | null; pct: number | null; session: ReturnType<typeof extendedWords> } | null;
} | null {
  const price = priceOf(row);
  if (price === null || row.last === null) return null;
  return {
    price,
    change: row.change,
    pct: row.change_pct,
    ext:
      row.ext_change === null
        ? null
        : {
            price: row.last,
            change: row.ext_change,
            pct: row.ext_change_pct,
            session: extendedWords(row.session ?? null),
          },
  };
}

/** The `details` pane: the picked row's details, or the Symbol notes `openNotes` asked for. */
export function DetailsPane({ deskId, chart }: DockProps) {
  return useNotesShown() ? <SymbolNotes deskId={deskId} /> : <Details deskId={deskId} chart={chart} />;
}

export default function Details({ deskId, chart }: DockProps) {
  const picked = usePicked(deskId, chart);
  const { list, error } = useWatchlist(deskId);
  const view = useNode<{ symbol: string | null; instrument?: WireSpec | null }>(chart ? `${chart}/view` : null).data;
  const shown = view?.symbol ?? null;
  const rows = (list?.rows ?? []).filter(
    (row): row is WatchRow => !isSection(row),
  );
  const target = picked ?? shown;
  const listed = target !== null ? rows.find((one) => one.symbol === target) : undefined;
  const extra = target !== null && !listed;
  const day = useDayQuote(extra && QUOTED.has(classOf(target)) ? target : null);
  const instrument = target === shown ? view?.instrument : null;
  // One object per symbol and day: `useScoped` below holds the receipt per row, so a fresh one each render loops.
  const unlisted = useMemo(
    () =>
      extra
        ? withDay(
            {
              symbol: target,
              class: classOf(target),
              instrument: specOf(instrument),
              last: null,
              prev_close: null,
              change: null,
              change_pct: null,
              volume: null,
              session_close: null,
              ext_change: null,
              ext_change_pct: null,
              source: null,
              refused: null,
              added: [],
            },
            day,
          )
        : null,
    [extra, target, instrument, day],
  );
  const row = listed ?? unlisted ?? rows[0] ?? null;
  const read = useProduct<DetailsRow>(
    "details",
    row ? symbolsWord(row.symbol) : null,
  );
  const body = read.data ?? null;
  // The sections read options and years of bars: they wait on the details saying what the symbol is (a refusal says
  // nothing, so a stock is assumed).
  const answered = read.data !== undefined || read.error !== null;
  // A refusal of the row's details is said over it (its name, sector and 30-day average left out); a `not_served` one
  // is a class the linked providers detail none of, said by nothing.
  const refused = read.data === undefined && read.error && !(read.error instanceof Refused && (read.error.body as { error?: string } | null)?.error === "not_served") ? read.error : null;
  // The latest short interest is a stock's alone: asked once the details say the symbol is one.
  const stock = row?.class === "equity" && answered && (body?.kind ?? "stock") === "stock";
  const short = useProduct<unknown>("fundamentals", row && stock ? `${symbolsWord(row.symbol)}&kind=short_interest` : null);
  const tz = useDisplayTz();
  // The client's receipt of the row's figures, held while the row is the same: the kernel stamps none.
  const [received] = useScoped(row, Date.now());
  const at = stampIn(tz, new Date(received));
  const sections = useChecked();
  const news = sections.has("Latest news");
  const volume = sections.has("Volume") && row?.class === "equity";
  // No desk, or an answered list with no symbol, has nothing to detail; before a desk's list answers the frame stands,
  // its figures blank.
  if (!row && (list || deskId === null)) return <div data-eid="details" />;
  if (!row)
    return (
      <div className="dt" data-eid="details" data-pending={error ? undefined : ""}>
        <div className="dt-head" data-eid="details.head">
          <span className="dt-sym" />
        </div>
        <div className="dt-body">
          <div className="dt-now" data-eid="details.now">
            <div className="dt-line" />
            <div className="dt-time" data-eid="details.time" />
          </div>
          {error ? (
            <Unserved label="Details" error={error} eid="details.refused" />
          ) : (
            <div className="dt-sec" data-eid="details.stats">
              <div className="dt-sec-title">Key stats</div>
            </div>
          )}
        </div>
      </div>
    );

  const d = body;
  const line = quoteLine(row);
  const money = (n: number) => fmtPrice(n, row.instrument, digits(row));
  const currency = d?.currency ? (
    <span className="dt-cur">{d.currency}</span>
  ) : null;
  const interest = shortInterestOf(short.data);
  const stats = keyStats(body, row, Date.now(), !volume, tz, interest);
  const { by, tips } = sourcesOf(body, row.source, stats, interest, volume);
  const tone = (n: number | null) => (hue(n) ? `dt-chg ${hue(n)}` : "dt-chg");
  // The details sign a rise, as the list does not.
  const plus = (n: number | null, text: string) =>
    n !== null && n > 0 ? `+${text}` : text;

  // Not live says so in words beside the receipt, else the receipt alone.
  const off = row.refused || row.lapsed;
  const delay = !off && row.delayed ? (row.delay ?? { provider: row.source, delay_s: null }) : null;
  const time = (
    <div className="dt-time" data-eid="details.time">
      {off ? (
        <OffChip eid="details.off" lapsed={!row.refused} why={offWords(row)} />
      ) : null}
      <span>{off ? offWords(row) : `Last update at ${at}`}</span>
    </div>
  );

  const note = (
    <button type="button" className="ds-btn dt-note" data-eid="details.note" aria-label="Add note" data-tip="Add note" onClick={() => openNotes(row.symbol)}>
      <Pencil size={18} strokeWidth={1.5} />
    </button>
  );

  return (
    <div className="dt" data-eid="details">
      <div className="dt-head" data-eid="details.head">
        <Logo symbol={textOf(row.symbol)} cls={row.class} size={24} kind={d?.kind} />
        <span className="dt-sym">{textOf(row.symbol)}</span>
        {row.class === "equity" ? <DetailsMenus item={row.symbol} note={note} /> : note}
      </div>
      <div className="dt-body">
        {(d?.name || d?.exchange) && (
          <div className="dt-name">{joined([d.name, d.exchange])}</div>
        )}
        {(d?.sector || d?.industry) && (
          <div className="dt-cat">{joined([d.sector, d.industry])}</div>
        )}
        {refused && <Unserved label="Symbol details" error={refused} eid="details.row.refused" />}
        {line && (
          <div className="dt-now" data-eid="details.now">
            <div className="dt-line">
              <span className="dt-price">{money(line.price)}</span>
              {currency}
              <span className={tone(line.change)}>
                {plus(line.change, signed(row, line.change))}
              </span>
              <span className={tone(line.pct)}>{plus(line.pct, percent(line.pct))}</span>
            </div>
            {line.ext && (
              <div className="dt-ext" data-eid="details.ext">
                <div className="dt-line">
                  <span className="dt-ext-price">{money(line.ext.price)}</span>
                  <span className={tone(line.ext.change)}>{plus(line.ext.change, signed(row, line.ext.change))}</span>
                  <span className={tone(line.ext.pct)}>{plus(line.ext.pct, percent(line.ext.pct))}</span>
                </div>
                <div className="dt-session">
                  {line.ext.session === "Pre-market" ? <Sun size={14} strokeWidth={1.75} /> : <Moon size={14} strokeWidth={1.75} />}
                  {line.ext.session}
                </div>
              </div>
            )}
            {time}
          </div>
        )}
        {!line && off && <div className="dt-now" data-eid="details.now">{time}</div>}
        {(by.length > 0 || delay) && (
          <div className="dt-source">
            <SourceMark eid="details.source" product="details" item={row.symbol} by={by} delay={delay} />
          </div>
        )}
        {answered && !refused && !line && !off && !d?.name && stats.length === 0 && (
          <div className="unserved" data-eid="details.none">
            <p className="unserved-head">No linked source has anything on {textOf(row.symbol)}.</p>
          </div>
        )}
        {volume && <Volume volume={row.volume} avg={decimalNumber(body?.avg_volume_30d)} />}
        {row.class === "equity" && news && <Slot name="details.news@1" symbol={textOf(row.symbol)} />}
        {/* While the details are read the section stands empty, as the pending frame's does. */}
        {(stats.length > 0 || !answered) && (
          <div className="dt-sec" data-eid="details.stats">
            <div className="dt-sec-title">Key stats</div>
            <KeyRows key={row.symbol} rows={stats} tips={tips} />
          </div>
        )}
        {row.class === "equity" && answered && (isFund(d?.kind) || (d?.kind ?? "stock") === "stock") && <Slot name="details.sections@1" item={row.symbol} keyStats={stats.length === 0} shown={sections} />}
      </div>
    </div>
  );
}
