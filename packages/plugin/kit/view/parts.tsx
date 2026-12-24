// The trading parts of `@taji/plugin/kit`: each reads the product its `of` or `value` names and draws it. The window's `taji.view`
// and a pane in a frame run this one copy: what differs between them (a read, a draft, a question) differs under `@taji/plugin`.
import { createContext, Fragment, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { useProviders } from "@taji/kit/link/forms";
import type { SurfaceAnswer } from "@taji/kit/options/surface";
import { itemsIn, rowItem } from "@taji/kit/state/item";
import { extendedWords, type Delay } from "@taji/kit/state/quote";
import { followed, summed, type DetailsRow } from "@taji/kit/state/rows";
import { clockIn, useNow } from "@taji/kit/state/time";
import { said } from "@taji/kit/trade/refusal";
import { delayedWords, OffChip } from "@taji/kit/ui/DelayedChip";
import Segmented from "@taji/kit/ui/Segmented";
import Tick from "@taji/kit/ui/Tick";
import Tipped from "@taji/kit/ui/Tipped";
import { Card as KitCard, Grid, Stack, Stat, TakeawayRow, type CardProps } from "@taji/kit/ui/view/index";
import { Chart } from "../../chart/index";
import { MAX_POINTS } from "../../chart/plot";
import { Act, ask, classOf, decimalNumber, DelayedChip, draft, INDICATIVE, providerName, QUOTED, Refused, rereadWhere, say, sayRefused, setChartSymbol, STAGE_LOADING, TAJI, textOf, trackTerms, Unserved, useDisplayTz, usePaneShown, usePickedAccount, usePin, usePinnedNode, useQuotes, useRows, useStage, type RowsBody } from "../../index";
import { axisDay, axisText, axisTicks, columnText, dayText, dayZone, plain, priceText, printed, roundStep, roundText, ticksBy, viewText, whenText, wordsOf, type Format } from "./figures";
import { latestRow, newestFirst, rowKeys } from "./rows";

export type Row = Record<string, unknown>;

export type Source = { product: string; words?: Record<string, string> };

/** A column of a product's latest row or, inside `Each`, of its `row`. */
export type Binding = { product?: string; words?: Record<string, string>; row?: Row; column: string };

/** The view's own words: a caption, a read under way, an empty answer. */
export const NOTE: CSSProperties = { margin: 0, fontSize: "var(--fs-dense)", lineHeight: "var(--lh-dense)", color: "var(--ink-2)" };

type Read<T> = { data: T | undefined; error: Error | null; pending: boolean };

/** Why a read failed, in the kernel's words. */
export function whyOf(error: Error): string {
  if (!(error instanceof Refused)) return error.message;
  const body = error.body as { missing?: { error: unknown }[] } | null;
  return said(body?.missing?.[0]?.error ?? body);
}

/** Why a read's answer is only the last known: its reread failed. Null where it did not, or no answer stands. */
const lapseOf = ({ data, error }: Read<unknown>) => (data === undefined || !error ? null : whyOf(error));

/** The kinds of item, as the kernel spells them. */
const KINDS = "equity|index|future|option|crypto|future_option|forex|continuous|parent|spread|series";
const ITEMS = new RegExp(`\\bsymbols=[^&\\]]*|\\b(?:${KINDS}):[^&\\]]+`, "g");

/** The symbols a read is of: those asked for, those its sums name in their brackets (`quotes[symbols=equity:NVDA&at=…].last`) and those in any other word. */
const itemsOf = (words: Record<string, string> = {}) => [words.symbols, ...Object.values(words).flatMap((word) => word.match(ITEMS) ?? [])].join();

/** `read`, or while `of`'s new words are unanswered the last answer it had for the same symbols: `held` says it is that one. An answer stands
 *  over a reread that failed, `lapsed` the reason. */
function useHeld<T>(of: Source | null, { data, error, pending }: Read<T>): Read<T> & { held: boolean; lapsed: string | null } {
  // A provider's name may arrive after its figures.
  useProviders();
  const name = `${of?.product}?${itemsOf(of?.words)}`;
  const last = useRef<{ name: string; data: T } | null>(null);
  if (data !== undefined) last.current = { name, data };
  else if (error) last.current = null;
  const kept = pending && last.current?.name === name ? last.current.data : undefined;
  return { data: data ?? kept, error: data === undefined ? error : null, pending: pending && kept === undefined, held: kept !== undefined, lapsed: lapseOf({ data, error, pending }) };
}

/** How long after a price moves its figures are read again; off a late feed, whose chain is no newer for being asked sooner. */
const REREAD_MS = 15_000;
const LATE_REREAD_MS = 60_000;
/** The list of expiries a surface picks from, which changes by the day. */
const LIST_REREAD_MS = 300_000;

type Reread = { at: number; timer: ReturnType<typeof setTimeout> };

/** Each path's reread that is due (`at`, ms) or out (0): parts that draw one answer reread it once, when the soonest of them asks. */
const due = new Map<string, Reread>();

/** Each path and pace read on a timer, and how many parts draw it. */
const timed = new Map<string, { parts: number; timer: ReturnType<typeof setInterval> }>();

/** While shown, reads `path` again `every` ms at most, as a quote of `items` moves: a still market asks nothing. Where none of them has a
 *  streamed quote, each minute. */
function useFollow(path: string | null, items: string[], every: number): void {
  const shown = usePaneShown();
  const on = shown ? path : null;
  const quoted = items.filter((item) => item.startsWith("spread:") || QUOTED.has(classOf(item)));
  const quotes = useQuotes(on === null ? [] : quoted);
  const timer = quoted.length === 0 && items.some(Boolean) ? Math.max(every, LATE_REREAD_MS) : null;
  useEffect(() => {
    if (on === null || timer === null) return;
    const key = `${timer} ${on}`;
    const one = timed.get(key) ?? { parts: 0, timer: setInterval(() => void rereadWhere((read) => read === on), timer) };
    timed.set(key, one);
    one.parts += 1;
    return () => {
      one.parts -= 1;
      if (one.parts > 0) return;
      clearInterval(one.timer);
      timed.delete(key);
    };
  }, [on, timer]);
  const mine = useRef<Reread | undefined>(undefined);
  useEffect(() => {
    if (on === null || !quotes.some(Boolean)) return;
    const [was, at] = [due.get(on), Date.now() + every];
    if (was && was.at <= at) return;
    clearTimeout(was?.timer);
    const one: Reread = {
      at,
      timer: setTimeout(() => {
        one.at = 0;
        mine.current = undefined;
        void rereadWhere((read) => read === on).finally(() => due.delete(on));
      }, every),
    };
    due.set(on, one);
    mine.current = one;
  }, [on, quotes, every]);
  useEffect(
    () => () => {
      // A part that asked for it sooner has it now.
      if (on === null || !mine.current || due.get(on) !== mine.current) return;
      clearTimeout(mine.current.timer);
      mine.current = undefined;
      due.delete(on);
    },
    [on],
  );
}

export function useSource(of: Source | null) {
  const { product = "", words = {} } = of ?? {};
  const query = new URLSearchParams(words).toString();
  const { data: body, error, pending } = useRows(product as Parameters<typeof useRows>[0], of && query);
  const late = useMemo(() => body !== undefined && delayOf(body) !== null, [body]);
  const path = usePin(product)(`get/${product}${query && `?${query}`}`);
  const items = of ? followed(of, body?.follows) : [];
  useFollow(items.length ? path : null, items, late ? LATE_REREAD_MS : REREAD_MS);
  const { data: shown, lapsed, ...read } = useHeld(of, { data: body, error, pending });
  return { ...read, data: useMemo(() => (shown && lapsed !== null ? { ...shown, lapsed } : shown), [shown, lapsed]) };
}

/** The figures of a day's quote, streamed; any other column of `quotes` is read once. */
const STREAMED = ["last", "prev_close", "change", "change_pct", "session_close", "session_change", "session_change_pct"];

const NOTHING: Binding = { row: {}, column: "" };

/** A `details` row's stated columns, each with its provider. */
const sourcesOf = (row?: Row) => (row?.sources as DetailsRow["sources"] | undefined) ?? [];

/** The providers a body names: one word, by symbol where they differ, else its rows' own. */
function providersOf({ provider, rows }: RowsBody): string[] {
  const named = provider?.startsWith("{") ? Object.values(JSON.parse(provider) as Record<string, string | string[] | null>).flat() : provider ? [provider] : rows.flatMap((row) => [row.provider, ...sourcesOf(row).map((one) => one.provider)]);
  return [...new Set(named.filter((one) => typeof one === "string"))];
}

/** The provider's feeds that quoted `body`: a chain's by its underlying, a spread's legs' on their rows. */
const feedsOf = ({ feed = {}, rows }: RowsBody) => [...Object.values(feed), ...rows.map((row) => row.feed)];

/** `by`, and that an indicative feed's prices are not the market's. */
const quotedBy = (by: string | null, feeds: unknown[]) => [by, feeds.includes("indicative") && INDICATIVE].filter(Boolean).join(" · ") || null;

/** Who served `body`: its providers, else the plugin that computed it, and that they lack some of its bars; `sum`, that Taji worked it out off what they served. */
function servedBy(body: RowsBody, sum: boolean) {
  const names = (sum ? providersOf(body).filter((one) => one !== TAJI) : providersOf(body)).map(providerName).join(", ") || (body.computed_by?.plugin ?? null);
  return quotedBy([sum && "Worked out by Taji", names, body.gaps && "Some bars missing"].filter(Boolean).join(" · "), feedsOf(body));
}

/** When a row is from, UTC seconds: when it was known, else its own time. */
const timeOf = (row: Row): number | null => {
  const at = [row.knowable_utc, row.knowable, row.snapshot_dt, row.ts_utc, row.ts, row.net_ts].map(decimalNumber).find((one) => one !== null);
  const event = decimalNumber(row.ts_event);
  return at ?? (event === null ? null : event / 1e9);
};

const lateOf = (row: Row, provider: string | null): Delay | null => (row.delayed === true ? { provider: typeof row.provider === "string" ? row.provider : provider, delay_s: decimalNumber(row.delay_s) } : null);

/** Whose a part's figures are: who served them, when the newest is from, how late the latest is, and the symbols nobody served; `pending` while that is still read,
 *  `lapsed` why they are only the last known, `streamed` a price's own quote, `cut` how many of what they stop at, with more left (`5,000 rows`). */
type Whose = { by: string | null; at: number | null; delay: Delay | null; missing?: RowsBody["missing"]; pending?: boolean; lapsed?: string | null; streamed?: true; cut?: string };

const PENDING: Whose = { by: null, at: null, delay: null, pending: true };

const latest = (times: number[]) => (times.length ? times.reduce((a, b) => Math.max(a, b)) : null);
const oldest = (times: number[]) => (times.length ? times.reduce((a, b) => Math.min(a, b)) : null);
const latestDelay = (delays: (Delay | null)[]) => delays.reduce((a, b) => (a && (!b || (a.delay_s ?? 0) >= (b.delay_s ?? 0)) ? a : b), null);

/** How late `body` runs, by its rows' `delayed` or its feed, or a read under its sum; null where none says so. */
function delayOf(body: RowsBody): Delay | null {
  const providers = providersOf(body);
  const one = providers.length === 1 ? providers[0]! : null;
  const by = Object.values(body.delay_s ?? {});
  const fed = by.length > 0 || feedsOf(body).includes("delayed") ? { provider: one, delay_s: latest(by.filter((late) => late !== null)) } : null;
  return latestDelay([fed, ...body.rows.map((row) => lateOf(row, one))]);
}

/** `sum`: whether what is drawn of `body` is a sum's, as it is where the answer holds one; `grain` what its rows are. */
export function whoseOf(body: RowsBody, sum = summed(body), grain = "rows"): Whose {
  const times = body.rows.map(timeOf).filter((at) => at !== null);
  const now = Date.now() / 1000;
  return {
    by: servedBy(body, sum),
    // A bar still forming is known at its close, which is to come.
    at: latest(times.filter((at) => at <= now)) ?? latest(times),
    delay: delayOf(body),
    missing: body.missing,
    lapsed: body.lapsed,
    cut: body.cut === undefined ? undefined : `${printed(body.cut, "int", "UTC")} ${grain}`,
  };
}

const saysNothing = ({ by, at, delay, pending, cut }: Whose) => by === null && at === null && delay === null && !pending && !cut;

/** How a part in a card hands it whose its figures are, as JSON (null: nothing to say); null outside a card. */
const Foot = createContext<((part: string, whose: string | null) => void) | null>(null);

/** Hands `whose` to the card this part is in; whether it is in one, which then says it. */
function useFoot(whose: Whose | null): boolean {
  const hand = useContext(Foot);
  const part = useId();
  // To the minute, as it is said: a streamed quote's every tick is no news to the card.
  const said = whose && !saysNothing(whose) ? JSON.stringify({ ...whose, at: whose.at === null ? null : Math.floor(whose.at / 60) * 60, missing: undefined }) : null;
  useLayoutEffect(() => hand?.(part, said), [hand, part, said]);
  useLayoutEffect(() => () => hand?.(part, null), [hand, part]);
  return hand !== null;
}

/** A card's parts' `Whose`s, a provider once, the newest first. A provider's time is its newest part's, but never one that would pass an
 *  old price for a new one: its oldest part's where any is only the last known, else its oldest streamed price's. */
function joined(all: Whose[]): Whose[] {
  const timesOf = (parts: Whose[]) => parts.map((one) => one.at).filter((at) => at !== null);
  return [...Map.groupBy(all, (one) => one.by)]
    .map(([by, parts]): Whose => {
      const times = timesOf(parts);
      const at = parts.some((one) => one.lapsed != null) ? oldest(times) : (oldest(timesOf(parts.filter((one) => one.streamed))) ?? latest(times));
      return { by, at, delay: latestDelay(parts.map((one) => one.delay)), cut: [...new Set(parts.map((one) => one.cut).filter(Boolean))].join(" and ") };
    })
    .filter((one) => !saysNothing(one))
    .sort((a, b) => (b.at ?? 0) - (a.at ?? 0));
}

const lateText = ({ delay_s }: Delay) => (delay_s ? `${Math.round(delay_s / 60)} min late` : "delayed");

/** `Yahoo Finance · 3:30 PM · 15 min late, FRED · Dec 19`: a line breaks between these, never in one. */
function WhoseWords({ of }: { of: Whose[] }) {
  const zone = useDisplayTz();
  // Half an hour: every zone's day turns on one.
  const now = useNow(1_800_000) / 1000;
  return of.map(({ by, at, delay, cut }, i) => {
    const late = delay && lateText(delay);
    const words = [...(by?.split(" · ") ?? []), at !== null && whenText(at, zone, now), late, cut && `Only the first ${cut}: ask for fewer`].filter((word) => typeof word === "string" && word !== "");
    return words.map((word, k) => {
      const last = k === words.length - 1;
      return (
        <Fragment key={`${by}#${word}`}>
          {i + k > 0 && " "}
          <span className="vw-by-word">
            {delay && word === late ? (
              <span className="vw-late" data-eid="view.delayed" data-tip={delayedWords(delay)} data-tip-tap>
                {word}
              </span>
            ) : (
              word
            )}
            {!last ? " ·" : i < of.length - 1 && ","}
          </span>
        </Fragment>
      );
    });
  });
}

/** The line under a chart or a table: whose it is, or in a card, whose foot says that, only that it is the last known and what nobody served. */
export function Served(whose: Whose) {
  const carded = useFoot(whose);
  const { missing = [], lapsed = null } = whose;
  if (carded && missing.length === 0 && lapsed === null) return null;
  return (
    <p className="vw-by" data-eid="view.by">
      {lapsed !== null && <OffChip eid="view.off" lapsed why={lapsed} />}
      {!carded && (
        <>
          {lapsed !== null && " "}
          <WhoseWords of={[whose]} />
        </>
      )}
      {missing.length > 0 && (
        <>
          {(!carded || lapsed !== null) && " "}
          <span data-tip={missing.map(({ symbol, reason }) => `${textOf(symbol)}: ${reason}`).join("\n")} data-tip-tap>
            Not served: {missing.map(({ symbol }) => textOf(symbol)).join(", ")}
          </span>
        </>
      )}
    </p>
  );
}

/** An item as the kernel spells it (`equity:NVDA`, `index:$SPX`): its kind and no space. */
const ITEM = new RegExp(`^(${KINDS}):\\S+$`);

/** What the parts under a `Footed` hand it: `of` whose their figures are, null while none says. */
function useTold(): { hand: (part: string, whose: string | null) => void; of: Whose[] | null } {
  const [told, tell] = useState<ReadonlyMap<string, string>>(() => new Map());
  const hand = useCallback((part: string, whose: string | null) => {
    tell((was) => {
      if ((was.get(part) ?? null) === whose) return was;
      const next = new Map(was);
      if (whose === null) next.delete(part);
      else next.set(part, whose);
      return next;
    });
  }, []);
  const of = useMemo(() => (told.size > 0 ? joined([...told.values()].map((one) => JSON.parse(one) as Whose)) : null), [told]);
  return { hand, of };
}

/** `children` over the one line that says whose all their figures are. */
function Footed({ hand, of, children }: ReturnType<typeof useTold> & { children: ReactNode }) {
  return (
    <>
      <Foot value={hand}>{children}</Foot>
      {of && (
        <p className="vw-by" data-eid="view.by">
          <WhoseWords of={of} />
        </p>
      )}
    </>
  );
}

/** A part of several figures over the one line that says whose they all are, which in a card is the card's foot. */
export function Joined({ children }: { children: ReactNode }) {
  const told = useTold();
  return <Stack gap="s">{useContext(Foot) ? children : <Footed {...told}>{children}</Footed>}</Stack>;
}

/** The kit's card, saying once at its foot whose its parts' figures are, and beside its title, which no scroll hides first, that any
 *  is late; one titled with an item reads its symbol. */
export function Card({ title, aside, children, ...rest }: CardProps) {
  const told = useTold();
  const late = latestDelay((told.of ?? []).map((one) => one.delay));
  const mark = late && <DelayedChip eid="view.card.delayed" delay={late} short />;
  return (
    <KitCard {...rest} title={typeof title === "string" && ITEM.test(title) ? textOf(title) : title} aside={mark && aside != null ? <>{mark} {aside}</> : (mark ?? aside)}>
      <Footed {...told}>{children}</Footed>
    </KitCard>
  );
}

/** A part's drawing over the line that says whose it is, dimmed while it stands for an answer not yet in. */
export function Drawn({ held, whose, children }: { held: boolean; whose: Whose; children: ReactNode }) {
  return (
    <Stack gap="s" className={held ? "vw-drawn vw-held" : "vw-drawn"} aria-busy={held || undefined}>
      {children}
      <Served {...whose} />
    </Stack>
  );
}

/** The row a figure reads: the latest, or where `after` asks `statistics` for an implied move, that one and no other statistic. */
const figureRow = (rows: Row[], { product, words }: Binding) => (product === "statistics" && words?.after ? rows.findLast((row) => row.stat === "implied_move") : latestRow(rows, { product, words }));

/** Of the rows a part stands on, an `Each`'s, whose own line says how late they are: all of them, the items asked for and what their columns count. */
type Told = { rows: Row[]; symbols: string; fields: RowsBody["fields"] };
/** Null outside an `Each`. */
const Told = createContext<Told | null>(null);

/** `binding`'s value as served, with who served it and when, handed to the card it is in (`carded`); `lapsed` why it is only the last known, `rows` its answer's. */
export function useFigure(binding: Binding) {
  const { product = "", words = {}, row, column } = binding;
  const symbol = words.symbols ?? "";
  const auto = usePin("quotes")("quotes") === "quotes";
  // Any other word (`at`, `provider`), or the pane's pin, asks for a quote that is not the stream's.
  const live = !row && auto && product === "quotes" && STREAMED.includes(column) && symbol !== "" && !symbol.includes(",") && Object.keys(words).length === 1;
  const quote = useQuotes(live ? [symbol] : [])[0];
  const read = useSource(row || live ? null : { product, words });
  const told = useContext(Told);
  const figure = live ? streamed(quote, column, symbol) : served(read, binding, told);
  const carded = useFoot(figure.error ? null : figure.pending ? PENDING : figure.whose);
  return { ...figure, carded };
}

function streamed(quote: ReturnType<typeof useQuotes>[number], column: string, item: string) {
  const value = (quote as Row | undefined)?.[column] ?? null;
  const delay = quote?.delayed ? (quote.delay ?? { provider: null, delay_s: null }) : null;
  const at = quote?.as_of ?? null;
  const who = delay?.provider ?? quote?.provider;
  const by = who ? providerName(who) : at === null ? null : "Quote";
  const lapsed = quote?.lapsed ?? null;
  return { value, error: value === null && quote?.refused ? new Error(said({ reason: quote.refused })) : null, pending: !quote, whose: { by, at, delay, lapsed, streamed: true } as Whose, lapsed, unit: undefined, calc: undefined, decimal: true, item, rows: [] as Row[], held: false, day: column === "last" ? quote : undefined };
}

function served({ data, error, pending, held }: ReturnType<typeof useSource>, binding: Binding, told: Told | null) {
  const { row, column } = binding;
  const from = row ?? (data && figureRow(data.rows, binding));
  const body = from && { ...(data ?? { provider: null, lapsed: null, lost: 0 }), rows: [from] };
  const field = (row ? told : data)?.fields?.[column];
  const all = body && whoseOf(body, Boolean(field?.calc));
  // A sum on a provider's row is off every provider read, not that row's alone.
  const own = field?.calc ? null : (sourcesOf(from).find((one) => one.column === column)?.provider ?? from?.provider);
  const whose: Whose | null = !all ? null : row ? { by: null, at: null, delay: told === null ? all.delay : null } : { ...all, by: typeof own === "string" ? quotedBy(providerName(own), feedsOf(body)) : all.by };
  return { value: from?.[column] ?? null, error, pending, whose, lapsed: data?.lapsed ?? null, ...field, item: rowItem(from?.symbol, row ? (told?.symbols ?? "") : binding.words?.symbols), rows: (row ? told?.rows : data?.rows) ?? [], held, day: undefined };
}

/** `figure`, of `column`, as a table prints it. */
export const figureText = (figure: Pick<ReturnType<typeof useFigure>, "value" | "rows" | "unit" | "decimal" | "item">, column: string, format: Format | undefined, zone: string, sized?: boolean) =>
  columnText(figure.rows, column, format, zone)(figure.value, figure, sized);

/** Whether a figure is a size, with no direction for a plus to say: a part of one, or a symbol's detail (a market cap). */
export const isSize = ({ product }: Binding, format?: Format) => format === "fraction" || product === "details";

/** A figure with its change, a sum's formula its tip, and outside a card who served it and when. A day's last trading past its session is that session's
 *  close, the price its change is of, over the extended price and move. */
export function Figure({ label, value, format, delta, deltaFormat }: { label: string; value: Binding; format?: Format; delta?: Binding; deltaFormat?: Format }) {
  const zone = useDisplayTz();
  const figure = useFigure(value);
  const change = useFigure(delta ?? NOTHING);
  if (figure.error) return <Unserved label={label} product={value.product} error={figure.error} />;
  const day = figure.day?.session_close != null && figure.day.session_change !== null ? figure.day : null;
  const lapsed = figure.lapsed ?? change.lapsed;
  const own = !figure.carded && figure.whose && !saysNothing(figure.whose) ? figure.whose : null;
  const text = figure.pending ? "…" : figureText(day ? { ...figure, value: day.session_close } : figure, value.column, format, zone, isSize(value, format));
  return (
    <Stat
      label={label}
      className={figure.held || change.held ? "vw-held" : undefined}
      value={figure.calc ? <Tipped tip={figure.calc}>{text ?? "—"}</Tipped> : text}
      delta={printed(change.value, deltaFormat, zone, change)}
      deltaTip={change.calc}
      source={
        (lapsed !== null || own) && (
          <>
            {lapsed !== null && <OffChip eid="view.off" lapsed why={lapsed} />}
            {lapsed !== null && own && " "}
            {own && (
              <span data-eid="view.by">
                <WhoseWords of={[own]} />
              </span>
            )}
          </>
        )
      }
      extended={day && { session: extendedWords(day.session), price: viewText(day.last, format, zone, figure), move: printed(day.session_change_pct, "percent", zone) }}
    />
  );
}

/** A figure whose moves flash, a sum's formula its tip. */
export function Live({ value, format }: { value: Binding; format?: Format }) {
  const zone = useDisplayTz();
  const figure = useFigure(value);
  if (figure.error) return <Unserved label={wordsOf(value.column)} product={value.product} error={figure.error} />;
  return (
    <span className={figure.held ? "num vw-held" : "num"} style={{ fontSize: "var(--fs-title)", fontWeight: 600 }}>
      <Tipped tip={figure.calc}>
        <Tick key={figure.item} value={decimalNumber(figure.value)}>{figure.pending ? "…" : (figureText(figure, value.column, format, zone) ?? "—")}</Tick>
      </Tipped>
      {figure.lapsed !== null ? <OffChip eid="view.off" lapsed why={figure.lapsed} short /> : !figure.carded && figure.whose?.delay && <DelayedChip eid="view.delayed" delay={figure.whose.delay} short />}
    </span>
  );
}

/** `of`'s figures handed to `children` in its order, each read by a hook of its own. */
export function Figures({ of: [first, ...rest], read = [], children }: { of: Binding[]; read?: ReturnType<typeof useFigure>[]; children: (figures: ReturnType<typeof useFigure>[]) => ReactNode }): ReactNode {
  const figure = useFigure(first ?? NOTHING);
  if (!first) return children(read);
  return (
    <Figures of={rest} read={[...read, figure]}>
      {children}
    </Figures>
  );
}

/** What a row of a product is, where its name says (`taji.sessions`). */
const grainOf = (product: string) => /(?:^|[._])(sessions|days|weeks|months|bars|trades|events)$/.exec(product)?.[1] ?? "rows";

/** An empty answer's words: the `what` that was asked, and of which symbols. */
export function emptyOf({ product, words }: Source, what = grainOf(product)) {
  const symbols = itemsIn(words?.symbols ?? "").map(textOf).join(", ");
  return `No ${what} ${symbols ? `for ${symbols}` : `in ${product}`}`;
}

/** A chart's box and the axis under it, in px. */
const PLOT = 160;
const AXIS = 16;

/** What stands where `of` has nothing to draw yet: why, that it is being read, or that it is empty. A part of `charts` is
 *  read at the height it will take, each `plot` px, `lines` of words about them, the last of them the one a card says itself. */
export function Waiting({ label, of, error, pending, charts = 0, plot = PLOT, lines = 0, empty = emptyOf(of) }: { label: string; of: Source; error: Error | null; pending: boolean; charts?: number; plot?: number; lines?: number; empty?: string }) {
  const carded = useFoot(pending ? PENDING : null);
  if (error) return <Unserved label={label} product={of.product} error={error} />;
  const minHeight = pending && charts ? `calc(${charts * (plot + AXIS + 4)}px + ${charts}*var(--sp-4) + ${carded ? lines - 1 : lines}*(var(--lh-dense) + var(--sp-8)))` : undefined;
  return (
    <p style={{ ...NOTE, minHeight }} role="status">
      {pending ? `Reading ${label.toLowerCase()}…` : empty}
    </p>
  );
}

const MOST_ROWS = 24;

/** That a part draws `n` rows at one `end` of the `of` served; nothing where that is all of them. */
const Cut = ({ end, n, of }: { end: "first" | "latest"; n: number; of: number }) =>
  of > n && (
    <p style={NOTE}>
      The {end} {plain(n)} of {plain(of)} rows
    </p>
  );

/** `children` once per row `of` serves. */
export function Each({ of, children }: { of: Source; children: (row: Row) => ReactNode }) {
  const { data, error, pending, held } = useSource(of);
  const rows = data?.rows ?? [];
  const carded = useContext(Foot) !== null;
  if (!data || rows.length === 0) return <Waiting label="The list" of={of} error={error} pending={pending} />;
  const whose = whoseOf(data);
  const told = { rows, symbols: of.words?.symbols ?? "", fields: data.fields };
  const keys = rowKeys(rows);
  return (
    <Drawn held={held} whose={whose}>
      {/* Its line may be a scroll away under the last row. */}
      {!carded && whose.delay && <DelayedChip eid="view.rows.delayed" delay={whose.delay} />}
      <Grid min={200}>
        {rows.slice(0, MOST_ROWS).map((row, i) => (
          <TakeawayRow key={keys[i]} row={String(row.symbol ?? i + 1)}>
            <Told value={told}>{children(row)}</Told>
          </TakeawayRow>
        ))}
      </Grid>
      <Cut end="first" n={MOST_ROWS} of={rows.length} />
    </Drawn>
  );
}

/** Taji's series colours (`--series-1` to `--series-5`), as a chart takes them. */
const SERIES = [0x6494f2ff, 0xd667a3ff, 0xb48cffff, 0xaa9200ff, 0xc27ad8ff];

/** `[lo, hi]` over `values`, `room` of itself wider at each end, opened where they are all one. */
export function spanOf(values: number[], room = 0): [number, number] {
  const [lo, hi] = values.reduce(([lo, hi], v) => [Math.min(lo, v), Math.max(hi, v)], [Infinity, -Infinity]);
  const pad = lo === hi ? Math.abs(lo) * 0.05 || 1 : (hi - lo) * room;
  return [lo - pad, hi + pad];
}

/** A chart in its box, `plot` px high, with round values along both axes, or the ones given. */
export function Axes({ x, y, xText, yText, across = axisTicks(...x, 5), up = ticksBy(roundStep((y[1] - y[0]) / 4), ...y), plot = PLOT, children }: { x: [number, number]; y: [number, number]; xText: (v: number) => string; yText: (v: number) => string; across?: number[]; up?: number[]; plot?: number; children: ReactNode }) {
  const at = (v: number, [lo, hi]: [number, number]) => ((v - lo) / (hi - lo)) * 100;
  // A label is centred on its value, and slides inside the plot over the last 8% at either end.
  const inside = (percent: number) => 50 + (Math.min(0, percent - 8) + Math.max(0, percent - 92)) * 6.25;
  const tick: CSSProperties = { position: "absolute", fontSize: "var(--fs-micro)", color: "var(--ink-2)", whiteSpace: "nowrap" };
  return (
    <div className="num" style={{ display: "grid", gridTemplate: `${plot}px ${AXIS}px / auto minmax(0, 1fr)`, gap: "var(--sp-4) var(--sp-8)", marginTop: "var(--sp-4)" }}>
      <div aria-hidden data-eid="view.axis" style={{ position: "relative", width: `${Math.max(...up.map((v) => yText(v).length))}ch`, fontSize: "var(--fs-micro)" }}>
        {up.map((v) => (
          <span key={v} style={{ ...tick, right: 0, top: `${100 - at(v, y)}%`, transform: "translateY(-50%)" }}>
            {yText(v)}
          </span>
        ))}
      </div>
      <div style={{ position: "relative", minWidth: 0 }}>
        {up.map((v) => (
          <i key={v} aria-hidden className="vw-rule" style={{ top: `${100 - at(v, y)}%` }} />
        ))}
        {children}
      </div>
      <div aria-hidden className="vw-across" data-eid="view.axis" style={{ position: "relative", gridColumn: 2 }}>
        {across.map((v) => (
          <span key={v} style={{ ...tick, left: `${at(v, x)}%`, transform: `translateX(-${inside(at(v, x))}%)` }}>
            {xText(v)}
          </span>
        ))}
      </div>
    </div>
  );
}

type Curve = { label: string; points: [number, number][]; dashed?: boolean };

const MOST_DOTS = 200;

/** Curves over one pair of axes, each point its own tip while they are few, with `ends` the last alone seen; `xText` and `yText` word a
 *  point's own and `acrossText` and `upText` the axes'. `zero` draws the line at 0 and `mark` one up the plot at its value. */
function Curves({ label, curves, xText, yText, acrossText = xText, upText = yText, across, empty, zero = false, ends = false, mark }: { label: string; curves: Curve[]; xText: (v: number) => string; yText: (v: number) => string; acrossText?: (v: number) => string; upText?: (v: number) => string; across?: number[]; empty: string; zero?: boolean; ends?: boolean; mark?: { at: number; label: string } }) {
  const points = useMemo(() => curves.flatMap((curve, i) => curve.points.map(([x, y], k) => ({ x, y, i, last: k === curve.points.length - 1 }))), [curves]);
  const dots = useMemo(() => (points.length > MOST_DOTS ? points.filter((point) => ends && point.last) : points), [points, ends]);
  const rows = useMemo(() => ({ length: dots.length, Line: dots.map((dot) => curves[dot.i]!.label), At: dots.map((dot) => xText(dot.x)), Value: dots.map((dot) => yText(dot.y)) }), [dots, curves, xText, yText]);
  if (points.length === 0) return <p style={NOTE}>{empty}</p>;
  const x = spanOf([...points.map((point) => point.x), ...(mark ? [mark.at] : [])], 0.02);
  const y = spanOf([...points.map((point) => point.y), ...(zero ? [0] : [])], 0.04);
  // The mark's words stand on the side of its line with more room.
  const side = mark && ((mark.at - x[0]) / (x[1] - x[0])) * 100;
  const inkOf = (i: number) => SERIES[i % SERIES.length]!;
  return (
    <Stack gap="s">
      {/* Over the plot: a short pane cuts what is under it. */}
      {curves.length > 1 && (
        <Stack row gap="s" style={NOTE}>
          {curves.map((curve, i) => (
            <span key={curve.label}>
              <span aria-hidden style={{ display: "inline-block", width: 16, marginRight: "var(--sp-4)", verticalAlign: "middle", borderTop: `2px ${curve.dashed ? "dashed" : "solid"} var(--series-${(i % SERIES.length) + 1})` }} />
              {curve.label}
            </span>
          ))}
        </Stack>
      )}
      <Axes x={x} y={y} xText={acrossText} yText={upText} across={across}>
        <>
          <Chart<{ Line: string; At: string; Value: string }>
            label={label}
            rows={rows}
            shapes={({ w, h }, tokens) => {
              const across = (v: number) => ((v - x[0]) / (x[1] - x[0])) * w;
              const down = (v: number) => ((y[1] - v) / (y[1] - y[0])) * h;
              return {
                lines: [
                  ...(zero ? [{ points: Float64Array.of(0, down(0), w, down(0)), rgba: tokens.muted, width: 1 }] : []),
                  ...(mark ? [{ points: Float64Array.of(across(mark.at), 0, across(mark.at), h), rgba: tokens.muted, width: 1, label: mark.label }] : []),
                  ...curves.map((curve, i) => ({ points: Float64Array.from(curve.points.flatMap(([px, py]) => [across(px), down(py)])), rgba: inkOf(i), width: 2, dashed: curve.dashed, label: curve.label })),
                ],
                scatter: {
                  x: Float64Array.from(dots, (dot) => across(dot.x)),
                  y: Float64Array.from(dots, (dot) => down(dot.y)),
                  r: Float64Array.from(dots, (dot) => (ends && dot.last ? 4 : 3)),
                  // Clear, not left out: each is still a tip and an arrow key's stop.
                  rgba: Uint32Array.from(dots, (dot) => (ends && !dot.last ? inkOf(dot.i) & 0xffffff00 : inkOf(dot.i))),
                  row: Uint32Array.from(dots, (_, i) => i),
                },
              };
            }}
          />
          {mark && side !== undefined && (
            <span aria-hidden data-eid="view.mark" style={{ position: "absolute", top: 0, ...(side > 50 ? { right: `calc(${100 - side}% + 4px)` } : { left: `calc(${side}% + 4px)` }), fontSize: "var(--fs-micro)", lineHeight: 1, color: "var(--ink-2)", pointerEvents: "none" }}>
              {mark.label}
            </span>
          )}
        </>
      </Axes>
    </Stack>
  );
}

export type Column = { column: string; label?: string; format?: Format };

/** How a chart of `rows`, oldest first, words when each is from, its `times`: `over` its caption's first to last, `xText` a row's
 *  own and `acrossText` the axis's, at the rows `across`. */
export function timesOf(rows: Row[], zone: string) {
  const times = rows.map((row) => decimalNumber(row.ts_utc) ?? decimalNumber(row.start_dt));
  const known = times.filter((at) => at !== null);
  const [first, last] = [known[0], known.at(-1)];
  const own = dayZone(known, zone);
  const day = (at: number) => dayText(at, own);
  // Within one day it is the clock that tells two rows apart.
  const word = first !== undefined && last !== undefined && first !== last && day(first) === day(last) ? (at: number) => clockIn(own)(at * 1000) : day;
  const at = (word: (ts: number) => string) => (row: number) => {
    const ts = times[row] ?? null;
    return ts !== null ? word(ts) : Number.isInteger(row) && rows[row] ? String(row + 1) : "";
  };
  const end = rows.length - 1;
  return {
    times,
    over: first === undefined || last === undefined ? null : first === last ? word(first) : `${word(first)} to ${word(last)}`,
    xText: at(word),
    // The dates in full are the caption's: a plot three abreast has room for two short ones.
    acrossText: at(word === day ? (ts) => axisDay(ts, own, last! - first!) : word),
    // Dates are wide: the first, the last, and the row between them that is halfway, or near enough.
    across: [...new Set(end % 2 && end < 8 ? [0, end] : [0, Math.round(end / 2), end])],
  };
}

/** Columns of `of`'s rows as lines, oldest to newest: the latest rows alone where a chart draws no more. */
export function Lines({ of, columns }: { of: Source; columns: Column[] }) {
  const zone = useDisplayTz();
  const { data, error, pending, held } = useSource(of);
  const format = columns[0]?.format;
  const unit = data?.fields?.[columns[0]?.column ?? ""]?.unit;
  const reversed = newestFirst(data?.rows ?? [], of);
  const drawn = useMemo(() => {
    const served = data?.rows ?? [];
    // Each line ends in a dot, one more point.
    const rows = (reversed ? served.toReversed() : served).slice(-Math.floor(MAX_POINTS / columns.length - 1));
    return {
      n: rows.length,
      last: rows.at(-1),
      curves: columns.map(({ column, label }) => ({ label: label ?? wordsOf(column), points: rows.flatMap((row, i): [number, number][] => (decimalNumber(row[column]) === null ? [] : [[i, decimalNumber(row[column])!]])) })),
      ...timesOf(rows, zone),
    };
  }, [data, zone, columns, reversed]);
  const item = rowItem(drawn.last?.symbol, of.words?.symbols);
  const yText = useMemo(() => (v: number) => viewText(v, format, zone, { unit, item }) ?? "", [format, zone, unit, item]);
  if (!data?.rows.length) return <Waiting label="The chart" of={of} error={error} pending={pending} charts={1} lines={columns.length > 1 ? 3 : 2} />;
  const label = drawn.curves.map((curve) => curve.label).join(", ");
  // Several lines are named by their own key.
  const caption = [drawn.curves.length === 1 && label, drawn.over].filter(Boolean).join(", ");
  return (
    <Drawn held={held} whose={whoseOf(data)}>
      {caption && <p style={NOTE}>{caption}</p>}
      <Curves label={label} curves={drawn.curves} xText={drawn.xText} yText={yText} acrossText={drawn.acrossText} upText={(v) => axisText(v, format, unit)} across={drawn.across} empty={emptyOf(of, label)} ends />
      <Cut end="latest" n={drawn.n} of={data.rows.length} />
    </Drawn>
  );
}

/** `values` counted in bins a round step wide, so 0 is a bin's edge wherever they span it; `ticks` name three to six of the edges. */
function binned(values: number[]) {
  const [min, max] = values.reduce(([lo, hi], v) => [Math.min(lo, v), Math.max(hi, v)], [Infinity, -Infinity]);
  const count = Math.min(30, Math.max(5, Math.ceil(Math.sqrt(values.length))));
  const step = roundStep((max - min || Math.abs(max) || 1) / count);
  // A value on an edge is in the bin above it; the slack is a decimal's own rounding (0.3 / 0.1 is 2.9999…).
  const indexOf = (value: number) => Math.floor(value / step + 1e-9);
  const first = indexOf(min);
  const edge = (i: number) => Number(((first + i) * step).toPrecision(12));
  const bins = Array.from({ length: indexOf(max) - first + 1 }, (_, i) => ({ from: edge(i), to: edge(i + 1), n: 0 }));
  for (const value of values) bins[indexOf(value) - first]!.n += 1;
  let every = Math.ceil(bins.length / 5);
  while (!["1", "2", "4", "5"].includes((every * step).toExponential(9).replace(/\.?0*e.*/, ""))) every++;
  const ticks = [...bins.map((bin) => bin.from), edge(bins.length)].filter((_, i) => (first + i) % every === 0);
  return { bins, ticks, most: Math.max(...bins.map((bin) => bin.n)) };
}

/** How often `column` fell where, over the rows `of` serves. */
export function Histogram({ of, column }: { of: Source; column: string }) {
  const { data, error, pending, held } = useSource(of);
  const { unit, doc } = data?.fields?.[column] ?? {};
  const drawn = useMemo(() => {
    const values = (data?.rows ?? []).map((row) => decimalNumber(row[column])).filter((value) => value !== null);
    if (values.length === 0) return null;
    const { bins, ...rest } = binned(values);
    const rows = { length: bins.length, Range: bins.map((bin) => `${roundText(bin.from, unit)} to ${roundText(bin.to, unit)}`), Rows: Float64Array.from(bins, (bin) => bin.n) };
    return { ...rest, bins, rows, n: values.length };
  }, [data, column, unit]);
  if (!data || !drawn) return <Waiting label="The distribution" of={of} error={error} pending={pending} charts={1} lines={2} empty={emptyOf(of, data?.rows.length ? wordsOf(column) : undefined)} />;
  const { bins, ticks, rows, n, most } = drawn;
  const grain = grainOf(of.product);
  const caption = `${doc?.split(/\.(?:\s|$)/)[0] || wordsOf(column)}, ${printed(n, "int", "UTC")} ${n === 1 ? grain.slice(0, -1) : grain}`;
  // The tallest bar's count is named, and no round one close enough under it to touch.
  const counts = [...axisTicks(0, most, 4).filter((v) => Number.isInteger(v) && v <= most * 0.85), most];
  return (
    <Drawn held={held} whose={whoseOf(data)}>
      <p style={NOTE}>{caption}</p>
      <Axes x={[bins[0]!.from, bins.at(-1)!.to]} y={[0, most]} xText={(v) => roundText(v, unit)} yText={plain} across={ticks} up={counts}>
        <Chart<{ Range: string; Rows: number }>
          label={caption}
          rows={rows}
          units={{ Rows: "count" }}
          shapes={({ w, h }) => ({
            rects: {
              x0: Float64Array.from(bins, (_, i) => (i * w) / bins.length + 1),
              x1: Float64Array.from(bins, (_, i) => ((i + 1) * w) / bins.length - 1),
              y0: Float64Array.from(bins, (bin) => h - (bin.n / most) * h),
              y1: Float64Array.from(bins, () => h),
              rgba: Uint32Array.from(bins, () => SERIES[0]!),
              row: Uint32Array.from(bins, (_, i) => i),
            },
          })}
        />
      </Axes>
    </Drawn>
  );
}

/** Who serves an options answer, and how far it is from the market. */
type Feed = { provider: string | null; feed: string | null; delayed?: boolean; delay_s?: number | null };

const isLate = ({ feed, delayed }: Feed) => delayed ?? feed === "delayed";

const paceOf = (of: Feed | undefined) => (of && isLate(of) ? LATE_REREAD_MS : REREAD_MS);

/** `whoseOf` an options answer whose figures stood at `at`, RFC 3339; `lapsed` as `useHeld`'s. */
const feedOf = (of: Feed, at: string | null | undefined, lapsed: string | null): Whose => ({
  lapsed,
  by: quotedBy(of.provider && providerName(of.provider), [of.feed]),
  at: at ? Date.parse(at) / 1000 : null,
  delay: isLate(of) ? { provider: of.provider, delay_s: of.delay_s ?? null } : null,
});

type PayoffAnswer = Feed & {
  /** The item its legs are on. */
  underlying: string;
  legs?: { row?: { ts?: string | null } | null }[];
  payoff: { vertices: [string, string][]; current: [string, string][]; what_ifs: { days: number; iv_shift_pct: string | number; curve: [string, string][] }[]; breakevens: string[]; max_gain: string | null; max_loss: string | null };
};

const pairs = (points: readonly (readonly [string, string])[]): [number, number][] => points.map(([x, y]) => [Number(x), Number(y)]);

const dollarText = (n: number) => printed(n, "dollars", "UTC") ?? "";

const plusText = (n: number) => (n > 0 ? `+${n}` : plain(n));

const Bounds = ({ gain, loss, even }: { gain: string; loss: string; even: string }) => (
  <Grid min={100}>
    <Stat label="Max gain" value={gain} />
    <Stat label="Max loss" value={loss} />
    <Stat label="Break-even" value={even} />
  </Grid>
);

/** An option position's profit by price: at expiry, today and under each what-if. */
export function Payoff({ of }: { of: Source }) {
  const path = `${of.product}?${new URLSearchParams(of.words)}`;
  const { data, error, pending, held, lapsed } = useHeld(of, usePinnedNode<PayoffAnswer>("chains", path));
  const payoff = data?.payoff;
  // Its legs' own net where a linked source streams it, and what they are on.
  useFollow(usePin("chains")(path), [of.words?.symbols ?? "", data?.underlying ?? ""], paceOf(data));
  const curves = useMemo(
    () =>
      payoff && [
        { label: "At expiry", points: pairs(payoff.vertices) },
        ...(payoff.current.length ? [{ label: "Now", points: pairs(payoff.current) }] : []),
        ...payoff.what_ifs.map((one) => ({ label: `${plusText(one.days)}d, IV ${plusText(Number(one.iv_shift_pct))} pts`, points: pairs(one.curve), dashed: true })),
      ],
    [payoff],
  );
  if (!payoff || !curves)
    return (
      <Stack gap="s">
        <Waiting label="The payoff" of={of} error={error} pending={pending} charts={1} lines={2} />
        {pending && <Bounds gain="…" loss="…" even="…" />}
      </Stack>
    );
  const empty = "No payoff: a leg has no price or implied volatility yet";
  if (payoff.vertices.length === 0) return <p style={NOTE}>{empty}</p>;
  const newest = (data.legs ?? []).map((leg) => leg.row?.ts).filter((ts) => typeof ts === "string").sort().at(-1);
  return (
    <Drawn held={held} whose={feedOf(data, newest, lapsed)}>
      <Curves label="Profit and loss by price" curves={curves} xText={plain} yText={dollarText} empty={empty} zero />
      <Bounds
        gain={payoff.max_gain === null ? "Unlimited" : dollarText(Number(payoff.max_gain))}
        loss={payoff.max_loss === null ? "Unlimited" : dollarText(-Math.abs(Number(payoff.max_loss)))}
        even={payoff.breakevens.map((one) => plain(Number(one))).join(", ")}
      />
    </Drawn>
  );
}

const ivText = (iv: number) => `${plain(Number((iv * 100).toFixed(2)))}%`;

const daysText = (days: number) => `${plain(days)}d`;

const EXPIRY = new Intl.DateTimeFormat("en-US", { timeZone: "UTC", month: "short", day: "numeric" });

/** Implied volatility by strike, a curve per expiry; with `tenors`, the nearest expiries' and at the money by days to expiry. */
export function Smile({ of, tenors = false }: { of: Source; tenors?: boolean }) {
  const asked = (words?: Record<string, string>) => `${of.product}?${new URLSearchParams({ ...of.words, ...words })}`;
  const pin = usePin("chains");
  const first = usePinnedNode<SurfaceAnswer>("chains", asked());
  const one = first.data;
  // Asked for no expiry, the kernel serves one smile: a surface asks again for the nearest it listed.
  const expiries = tenors && !of.words?.expiries && one ? [...new Set(one.atm.map((at) => at.expiry))].slice(0, SERIES.length).join(",") : "";
  const second = usePinnedNode<SurfaceAnswer>("chains", expiries ? asked({ expiries }) : null);
  const { data: whole, held, lapsed } = useHeld(of, expiries ? second : first);
  const data = whole ?? one;
  const items = of.words?.symbols?.split(",") ?? [];
  useFollow(pin(asked(expiries ? { expiries } : undefined)), items, paceOf(data));
  // An expiry passes and the next is listed.
  useFollow(expiries ? pin(asked()) : null, items, LIST_REREAD_MS);
  const smiles = useMemo(
    () =>
      data?.smiles.map(({ expiry, dte, root, points }) => {
        // Two roots may expire on one day (SPX and SPXW).
        const shared = data.smiles.some((other) => other.expiry === expiry && other.root !== root);
        return { label: `${EXPIRY.format(Date.parse(expiry))} · ${daysText(dte)}${shared ? ` ${root}` : ""}`, points: pairs(points) };
      }),
    [data],
  );
  const atm = useMemo(() => data && [{ label: "At the money", points: data.atm.map((one): [number, number] => [one.dte, Number(one.iv)]) }], [data]);
  if (!data || !smiles || !atm) return <Waiting label="Implied volatility" of={of} error={first.error} pending={first.pending} charts={tenors ? 2 : 1} lines={tenors ? 3 : 2} />;
  const empty = emptyOf(of, "implied volatility");
  const spot = decimalNumber(data.spot);
  return (
    <Drawn held={held} whose={feedOf(data, data.as_of, lapsed ?? lapseOf(first))}>
      <p style={NOTE}>Implied volatility by strike{smiles.length === 1 && `, ${smiles[0]!.label}`}</p>
      <Curves label="Implied volatility by strike" curves={smiles} xText={plain} yText={ivText} empty={empty} mark={spot === null ? undefined : { at: spot, label: `Spot ${priceText(spot, items[0])}` }} />
      {tenors && <p style={NOTE}>At the money, by days to expiry</p>}
      {tenors && <Curves label="At-the-money implied volatility by days to expiry" curves={atm} xText={daysText} yText={ivText} empty={empty} />}
    </Drawn>
  );
}

/** An act a view offers, with what it carries beside it. */
export function Do({ eid, note, onClick, children }: { eid: string; note?: string; onClick: () => void; children: ReactNode }) {
  return (
    <Stack row gap="s" style={{ alignItems: "center" }}>
      <Act eid={eid} onClick={onClick}>
        {children}
      </Act>
      {note && <span style={NOTE}>{note}</span>}
    </Stack>
  );
}

/** Moves the chart this pane is linked to. */
export async function showOnChart(symbol: string) {
  try {
    await setChartSymbol(symbol);
  } catch (refused) {
    sayRefused(refused instanceof Refused ? refused.body : String(refused));
  }
}

/** Shows `symbol` on the chart this pane is linked to, or by `onShow`. */
export function Show({ symbol, onShow = showOnChart }: { symbol: string; onShow?: (symbol: string) => unknown }) {
  return (
    <Do eid="view.set_symbol" onClick={() => void onShow(symbol)}>
      Show {textOf(symbol)}
    </Do>
  );
}

/** Drafts `text` to your agent, with the row it stands on; you send it. */
export function AskAgent({ text, row }: { text: string; row?: Row }) {
  const go = async () => {
    try {
      const answer = await ask({ text, ...(row && { rows: [row] }) });
      if (answer === "none") sayRefused("No conversation is open here to draft in");
      if (answer === "kept") sayRefused("Your own draft stands: the question was not added");
    } catch (refused) {
      sayRefused(refused instanceof Error ? refused.message : String(refused));
    }
  };
  return (
    <Do eid="view.ask_draft" note={text} onClick={() => void go()}>
      Ask your agent
    </Do>
  );
}

/** Fills the ticket with an order (at `price`, else the last) for you to check; it places nothing. */
export function DraftOrder({ symbol, side, qty, price }: { symbol: string; side: "buy" | "sell"; qty?: string; price?: string }) {
  const stage = useStage();
  const account = usePickedAccount(classOf(symbol));
  const quote = useQuotes([symbol])[0];
  // A lapsed quote keeps its old price, which no order may start from.
  const last = quote?.lapsed === undefined ? (quote?.last ?? null) : null;
  const at = price ?? last;
  const go = async () => {
    if (!stage) return sayRefused(STAGE_LOADING);
    if (!account) return sayRefused(`No ${stage} account trades ${textOf(symbol)}`);
    if (!at) return sayRefused(`${textOf(symbol)} has no live price`);
    const answer = await draft(account.id, "stage", { symbol, side, order_type: "limit", price: at, spot: last ?? at, ...(qty && { qty }), live: stage === "live", ...(!price && trackTerms()) });
    if (answer.status !== 200) return sayRefused(answer.body);
    say(`${textOf(symbol)} is in your ticket, not sent`);
  };
  return (
    <Do eid="view.stage_draft" onClick={() => void go()}>
      Draft {side} {qty} {textOf(symbol)}
    </Do>
  );
}

/** One of `options`, under its label. */
export function Choice({ label, options, value, onChange }: { label: string; options: { value: string; label: string }[]; value: string; onChange: (value: string) => void }) {
  return (
    <Stack gap="s" style={{ overflowX: "auto" }}>
      <span aria-hidden style={NOTE}>
        {label}
      </span>
      <Segmented aria-label={label} options={options} value={value} onValueChange={onChange} />
    </Stack>
  );
}
