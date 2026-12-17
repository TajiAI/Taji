// The Create alert dialog: Condition (the price against a value, two for a channel, or a move over bars of the
// Interval; the thirteen conditions, the first three then the rest under Show more), Add condition's second block,
// Trigger, Expiration, Message and Notifications, the last two drilling into their own views; Cancel and Create. Opened
// on an alert it is Edit alert: Save re-arms it, and the bin asks before it deletes. Opened on a drawing, the
// title carries the chart's interval, the value row is the drawing's name, read-only, the conditions are its kind's, and
// there is no Interval row (a vertical line's one condition fixed, no Trigger). The first condition's Source is the price
// or one of the focused chart's indicators, a plot select under it; its value kinds Value, Price and each of
// them, an indicator kind its plot select in the value's place; any plot adds the Interval row, the bars the kernel
// computes it over. The second condition is the
// price's alone. Taji has no Send email, Webhook URL or Send plain text.
import { Dialog } from "@base-ui/react/dialog";
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { CalendarDays, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, Clock1, History, Plus, Trash2, X } from "lucide-react";
import { Fragment, useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { SECTIONS } from "./Intervals";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { classOf, type Session, textOf } from "@taji/kit/state/item";
import { useDisplayTz, useNode, verb, wallParts, wallUtc } from "@taji/plugin";
import { sayRefused, send as sendPost } from "@taji/plugin/window";
import { useIndicatorValues } from "./indicators";
import { refusalLine } from "@taji/kit/trade/refusal";
import { addAlert, editAlert, NOTIFY, plotted, removeAlert, zoneWord, type AlertForm, type Condition } from "./acts";
import { channel, DAYS, isPlot, isTool, moving, SHAPES, WHENS, type Day, type Kind, type Notify, type Plot, type Read, type Schedule, type Shape, type When, barsWord, conditionText, defaultMessage, drawingMessage, intervalLabel, phrase, plotTitle, readWords, type Watch } from "@taji/kit/chart/alerts";
import { formOf, pendingLevels, type PendingLine } from "./alerts";
import { panelTitle, titleOf, type Binding } from "./looks";
import type { Indicator } from "./marks";
import { sessionItems, unpickedFace, useDefaultSession, useOneSession, useSession } from "./data";
import { useFocused } from "./focus";
import { intervalWords } from "./gesture";
import { Close } from "@taji/kit/chart/Sheet";
import "./alert.css";
import { useDrag } from "@taji/kit/ui/drag";
import Float from "@taji/kit/ui/Float";
import { Dropdown, Updown } from "@taji/kit/ui/Select";

/** `drawing` opens it on that annotation, its kind's conditions. */
/** `symbol` is the chart's item. */
export type AlertAsk = { deskId: string; symbol: string; price: number; digits: number; step: number; watch?: Watch; drawing?: { id: string; shape: Shape } };

let asked: AlertAsk | null = null;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));
const tell = () => listeners.forEach((one) => one());

/** Opens the dialog on `ask.symbol` at `ask.price`, or on `ask.watch` to edit it. */
export function openAlert(ask: AlertAsk): void {
  asked = ask;
  tell();
}

/** The pending lines the open Create alert dialog draws on `symbol`'s charts, in the strip of the plot `of` names, else on
 *  the price; `dragPending` is a drag of one, as a field edit. */
let pending: { symbol: string; of: Plot | null; lines: PendingLine[] } | null = null;
let applyDrag: ((key: PendingLine["key"], price: number) => void) | null = null;
const pendingListeners = new Set<() => void>();
const publish = (next: typeof pending) => {
  if (JSON.stringify(next) === JSON.stringify(pending)) return;
  pending = next;
  pendingListeners.forEach((one) => one());
};
const onPending = (listener: () => void) => (pendingListeners.add(listener), () => void pendingListeners.delete(listener));
export const usePending = () => useSyncExternalStore(onPending, () => pending);
export const dragPending = (key: PendingLine["key"], price: number) => applyDrag?.(key, price);

/** The first three; the rest under Show more. */
const FIRST: When[] = ["crosses", "crosses_up", "crosses_down"];

/** A glyph per condition, Taji's own: the level (two for a channel) as straight strokes, the price as a jagged path against it. */
const GLYPH: Record<When, string> = {
  crosses: "M1 9h16M3 15l4-4 2 2 6-9",
  crosses_up: "M1 9h16M3 15l4-4 2 2 6-9m-3 0h3v3",
  crosses_down: "M1 9h16M3 3l4 4 2-2 6 9m-3 0h3v-3",
  above: "M1 14h16M3 10l3-4 3 2 3-5 3 3",
  below: "M1 4h16M3 8l3 4 3-2 3 5 3-3",
  entering_channel: "M1 5h16M1 13h16M9 1v8m-2.5-2.5L9 9l2.5-2.5",
  exiting_channel: "M1 5h16M1 13h16M9 9V1M6.5 3.5 9 1l2.5 2.5",
  inside_channel: "M1 3h16M1 15h16M3 10l3-2 3 2 3-2 3 2",
  outside_channel: "M1 6h16M1 12h16M3 3l3-1.5L9 3l3-1.5L15 3M3 15l3 1.5L9 15l3 1.5 3-1.5",
  moving_up: "M1 16h16M3 13l10-9m-4 0h4v4",
  moving_down: "M1 2h16M3 5l10 9m-4 0h4v-4",
  moving_up_pct: "M1 16h16M3 13l8-7m-3 0h3v3M13 11.5l3-3M13.5 9a.5.5 0 1 0 0-.01M15.5 11.5a.5.5 0 1 0 0-.01",
  moving_down_pct: "M1 2h16M3 5l8 7m-3 0h3v-3M13 9.5l3-3M13.5 7a.5.5 0 1 0 0-.01M15.5 9.5a.5.5 0 1 0 0-.01",
};
const Glyph = ({ when }: { when: When }) => (
  <svg className="al-gl" viewBox="0 0 18 18" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <path d={GLYPH[when]} />
  </svg>
);

/** One condition block as typed; a move's value and bars clamp on blur, silently. `of` and `kinds` as the
 *  form's, a plot in the source's or a bound's place. */
type Cond = { when: When; price: string; upper: string; value: string; bars: string; of?: Kind; kinds?: { price?: Kind; upper?: Kind } };
export type Bound = Binding & { definition: { id: string }; series?: string[] };
/** A chart binding as the dialog offers it: its plot (the first series), the plots it draws, and why it takes no alert. */
type Offer = { id: string; plot: Plot; plots: { name: string; label: string }[]; refused: string | null };
/** The pane's bindings as Source and value kinds, a dataset's column refused by its name. `streamed` is where their titles come from. */
export function offersOf(bound: Bound[], streamed: Indicator[] = []): Offer[] {
  return bound.map(({ id, definition: { id: definitionId, source, params }, series = [] }) => {
    const mine = streamed.filter((one) => one.id === id);
    const dataset = source.startsWith("series:") ? source.slice("series:".length) : null;
    const refused = dataset === null ? null : `An alert takes an indicator; ${dataset} is a data series`;
    return {
      id,
      plot: { name: definitionId, params: params ?? {}, plot: series[0] ?? "", title: dataset ?? panelTitle(titleOf(mine[0]?.meta, source)) },
      plots: series.map((name) => ({ name, label: mine.find((one) => one.name === name)?.plot?.title ?? name })),
      refused,
    };
  });
}
const isRead = (one: Kind | undefined): one is Read => typeof one === "object";
/** A product's column or a stored table's value: the agent's to set, shown fixed and posted back as it came. */
const isColumn = (one: Kind | undefined): one is Exclude<Read, { indicator: Plot }> => isRead(one) && !isPlot(one);
/** Whether a plot is `offer`'s: its indicator and its params; a stored alert's name carries the version the kernel pinned (`rsi@1`),
 *  the binding's its definition as bound (`foo`, `foo@2`). */
export const sameStudy = (plot: Plot, offer: Offer) => plot.name.split("@")[0] === offer.plot.name.split("@")[0] && JSON.stringify(plot.params) === JSON.stringify(offer.plot.params);
type Draft = Omit<AlertForm, keyof Condition | "and"> & { conds: Cond[] };
type View = "main" | "message" | "notifications" | "delete";

/** A typed number, its thousands separators dropped. */
const num = (text: string) => Number(text.replace(/,/g, ""));
const PCT_MIN = 0.01;
const BARS_MAX = 300;
const pct = (when: When) => when.endsWith("_pct");
/** A typed bound: any number against a plot source, a price above 0 against the price. */
const typed = (c: Cond, text: string) => (isRead(c.of) ? text.trim() !== "" && Number.isFinite(num(text)) : num(text) > 0);
const condValid = (c: Cond) => {
  if (moving(c.when)) return num(c.value) >= PCT_MIN && Number.isInteger(Number(c.bars)) && Number(c.bars) >= 1 && Number(c.bars) <= BARS_MAX;
  const [lo, hi] = [c.kinds?.price, c.kinds?.upper];
  if (!(lo ?? typed(c, c.price))) return false;
  if (!channel(c.when)) return true;
  return lo || hi ? (hi ?? typed(c, c.upper)) !== false && JSON.stringify(lo ?? num(c.price)) !== JSON.stringify(hi ?? num(c.upper)) : typed(c, c.upper) && num(c.upper) !== num(c.price);
};
const condOf = (c: Cond): Condition => ({
  when: c.when,
  price: num(c.price),
  upper: num(c.upper),
  value: num(c.value),
  bars: Number(c.bars),
  ...(isRead(c.of) ? { of: c.of } : {}),
  ...(c.kinds?.price || c.kinds?.upper ? { kinds: c.kinds } : {}),
});

/** The expiration words: `Oct 12, 23:59`. */
const stamp = (zone: string, utc: number) =>
  new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(utc * 1000);

/** The presets: today's 23:59, a week and a month from now at the same wall time (a month clamps to its last day). */
export function presets(zone: string, now: number): { name: string; utc: number }[] {
  const p = wallParts(zone, now * 1000);
  const lastDay = new Date(Date.UTC(p.year, p.month + 1, 0)).getUTCDate();
  return [
    { name: "End of day", utc: wallUtc(zone, p.year, p.month, p.day, 23, 59) },
    { name: "1 week", utc: wallUtc(zone, p.year, p.month, p.day + 7, p.hour, p.minute) },
    { name: "1 month", utc: wallUtc(zone, p.year, p.month + 1, Math.min(p.day, lastDay), p.hour, p.minute) },
  ];
}

export default function AlertDialog() {
  const ask = useSyncExternalStore(subscribe, () => asked);
  const zone = useDisplayTz();
  const [draft, setDraft] = useState<Draft | null>(null);
  const [view, setView] = useState<View>("main");
  const [more, setMore] = useState(true);
  const [said, say] = useSaid();
  const focused = useFocused();
  const chartInterval = focused?.timeframe ?? null;
  const chartSession = useSession(ask ? (focused?.chart ?? null) : null);
  const bound = useNode<Bound[]>(ask && focused ? `${focused.chart}/indicators` : null).data;
  const values = useIndicatorValues(ask && focused ? focused.chart : null);
  // A new alert's Trigger follows its condition until picked: Once only for a move (its stored default, `on_first_fire`).
  const triggerPicked = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  // The drilled views keep the dialog's top, growing down; the delete confirm centres.
  const [top, setTop] = useState<number | null>(null);
  // Every view's head drags the dialog; a drilled view's top is the dragged dialog's, less the drag it keeps.
  const drag = useDrag();
  const drill = (to: "message" | "notifications") => {
    setTop((popup.current?.getBoundingClientRect().top ?? 0) - drag.at.current.y);
    setView(to);
  };

  const fmt = (price: number) => (ask ? price.toFixed(ask.digits) : String(price));
  /** A move's size as its field shows it: a percent at two decimals, a price move in price format. */
  const sized = (when: When, value: number) =>
    value.toLocaleString("en-US", { minimumFractionDigits: pct(when) ? 2 : (ask?.digits ?? 2), maximumFractionDigits: pct(when) ? 2 : (ask?.digits ?? 2) });
  const cond = ({ when, price, upper, value, bars, of, kinds }: Condition): Cond => ({ when, price: fmt(price), upper: fmt(upper), value: sized(when, value ?? 1), bars: String(bars ?? 1), of, kinds });
  const drawn = ask?.drawing ?? (ask?.watch?.drawing && ask.watch.shape ? { id: ask.watch.drawing, shape: ask.watch.shape } : null);
  useEffect(() => {
    if (!ask) return;
    // A new alert on a stock or future starts in the focused chart's session; with no chart on the symbol it names none, and the kernel takes its class's served default.
    const cls = classOf(ask.symbol);
    const session = (cls === "equity" || cls === "future") && focused?.item === ask.symbol && chartSession ? { session: chartSession.value } : {};
    const form: AlertForm = ask.watch
      ? formOf(ask.watch)
      : ask.drawing
        ? {
            symbol: ask.symbol,
            drawing: ask.drawing.id,
            when: SHAPES[ask.drawing.shape].whens[0],
            price: ask.price,
            upper: ask.price,
            interval: null,
            ...session,
            trigger: ask.drawing.shape === "vertical_line" ? "once" : "every",
            expires_utc: null,
            message: "",
            name: "",
            notify: NOTIFY,
          }
        : { symbol: ask.symbol, when: "crosses", price: ask.price, upper: ask.price, interval: null, ...session, trigger: "every", expires_utc: null, message: "", name: "", notify: NOTIFY };
    const { when, price, upper, value, bars, of, kinds, and = [], ...rest } = form;
    setDraft({ ...rest, conds: [{ when, price, upper, value, bars, of, kinds }, ...and].map(cond) });
    setView("main");
    drag.reset();
    triggerPicked.current = false;
    setMore(true);
    say(null);
  }, [ask]);

  // An edit has its own line on the chart, which drags and posts itself.
  const drawing = drawn !== null;
  useEffect(() => {
    const first = draft?.conds[0];
    const lines = ask && draft && first && !ask.watch ? pendingLevels(first, drawing) : [];
    publish(lines.length > 0 ? { symbol: draft!.symbol, of: isPlot(first!.of) ? first!.of.indicator : null, lines } : null);
  }, [ask, draft, drawing]);
  useEffect(() => {
    const digits = ask?.digits ?? 2;
    applyDrag = (key, price) => setDraft((was) => was && { ...was, conds: was.conds.map((one, i) => (i === 0 ? { ...one, [key]: price.toFixed(digits) } : one)) });
    return () => void (applyDrag = null);
  }, [ask?.digits]);

  const close = () => {
    asked = null;
    tell();
  };
  if (!ask || !draft) return null;

  const draftClass = classOf(draft.symbol);
  const set = (patch: Partial<Draft>) => setDraft({ ...draft, ...patch });
  const setCond = (at: number, patch: Partial<Cond>) => set({ conds: draft.conds.map((one, i) => (i === at ? { ...one, ...patch } : one)) });
  const { conds, ...options } = draft;
  const valid = conds.every((one, at) => (drawn !== null && at === 0) || condValid(one));
  const moves = conds.some((one) => moving(one.when));
  // The focused chart's indicators, on this alert's symbol alone.
  const offers = focused?.item === draft.symbol ? offersOf(bound ?? [], values?.indicators) : [];
  /** A source plot picked: the value starts at its last drawn value, as a price alert's starts at the price. */
  const sourced = (c: Cond, plot: Plot): Partial<Cond> => {
    const offer = offers.find((one) => sameStudy(plot, one));
    const now = values?.indicators.find((one) => one.id === offer?.id && one.name === plot.plot)?.v.findLast((v) => v !== null);
    return { of: { indicator: plot }, ...(now == null ? {} : { price: fmt(now), upper: fmt(channel(c.when) ? now * 1.01 : now) }) };
  };
  // "Same as chart" sends the focused chart's interval, so the message names it.
  const interval = draft.interval ?? chartInterval;
  const [first, ...rest] = conds.map(condOf);
  const fallback = drawn
    ? [drawingMessage(textOf(draft.symbol), interval, conds[0]!.when, drawn.shape), ...(valid ? rest.map((one) => conditionText({ ...one, upper: channel(one.when) ? one.upper : undefined })) : [])].join(" and ")
    : valid
    ? defaultMessage(textOf(draft.symbol), first!.when, first!.kinds?.price ?? first!.price, channel(first!.when) ? (first!.kinds?.upper ?? first!.upper) : null, {
        ...first,
        interval,
        and: rest.map((one) => ({ ...one, upper: channel(one.when) ? one.upper : undefined })),
      })
    : "";
  // The words each row's button shows; its name starts with them (WCAG 2.5.3).
  const triggerWords = draft.trigger === "once" ? "Once only" : moves ? "Once per minute" : "Every time";
  const messageWords = `${draft.name ? `${draft.name}. ` : ""}${draft.message || fallback}`;
  const notifyWords = ["App", draft.notify.toast && "Toasts", draft.notify.sound && "Sound", draft.notify.agent && "Agent"].filter(Boolean).join(", ");
  const form = (): AlertForm => ({ ...options, ...first!, interval, and: rest, ...(drawn ? { drawing: drawn.id } : {}) });
  /** A condition's title: a rectangle's channel words read `Entering rectangle`. */
  const title = (one: When, at: number) => (at === 0 && drawn?.shape === "rectangle" && channel(one) ? phrase(one).replace(/ Channel$/, " rectangle") : phrase(one));
  const editing = ask.watch ?? null;

  const send = async () => {
    const post = editing ? editAlert(ask.deskId, editing.id, form()) : addAlert(ask.deskId, form());
    const answer = await verb(post.path, post.body);
    if (answer.status === 200) close();
    else say(refusalLine(answer.status, answer.body));
  };
  /** The alert leaves at once; a refusal is said on the focused pane's note, the dialog gone. */
  const remove = async () => {
    const posted = sendPost(removeAlert(ask.deskId, editing!.id));
    close();
    const answer = await posted;
    if (answer.status !== 200) sayRefused(answer.body);
  };
  /** A value box: the field and its arrows; a price steps by the instrument's tick, a move's size by 0.01 and its bars by one. */
  const value = (at: number, key: "price" | "upper" | "value" | "bars", label: string) => {
    const c = conds[at]!;
    const step = key === "bars" ? 1 : key === "value" ? PCT_MIN : ask.step;
    const show = (n: number) => (key === "bars" ? String(n) : key === "value" ? sized(c.when, n) : fmt(n));
    const clamp = (n: number) =>
      key === "bars" ? Math.min(BARS_MAX, Math.max(1, Math.round(Number.isFinite(n) ? n : 1))) : key === "value" ? Math.max(PCT_MIN, Number.isFinite(n) ? n : 1) : n;
    const moved = key === "value" || key === "bars";
    return (
      <div className={`al-num al-${key}`}>
        <input
          ref={at === 0 && key === "price" ? input : undefined}
          data-eid={at === 0 ? `alert.${key}` : `alert.and.${key}`}
          aria-label={label}
          inputMode={key === "bars" ? "numeric" : "decimal"}
          value={c[key]}
          onChange={(event) => setCond(at, { [key]: event.target.value })}
          onBlur={() => moved && setCond(at, { [key]: show(clamp(num(c[key]))) })}
          onFocus={(event) => event.target.select()}
        />
        <span className="al-spin">
          <button type="button" tabIndex={-1} aria-label={`${label} up`} onClick={() => setCond(at, { [key]: show(clamp(num(c[key]) + step)) })}>
            <ChevronUp size={14} strokeWidth={1.75} />
          </button>
          <button type="button" tabIndex={-1} aria-label={`${label} down`} onClick={() => setCond(at, { [key]: show(clamp(Math.max(step, num(c[key]) - step))) })}>
            <ChevronDown size={14} strokeWidth={1.75} />
          </button>
        </span>
      </div>
    );
  };
  const condition = (at: number, one: When) => {
    const c = conds[at]!;
    return (
      <MenuRow
        key={one}
        on={one === c.when}
        onClick={() =>
          set({
            conds: conds.map((was, i) =>
              i !== at
                ? was
                : {
                    ...was,
                    when: one,
                    ...(channel(one) && c.upper === c.price ? { upper: fmt(Number(c.price) * 1.01) } : {}),
                    ...(moving(one) ? { value: sized(one, num(c.value) || 1) } : {}),
                  },
            ),
            ...(at === 0 && !editing && !triggerPicked.current ? { trigger: moving(one) ? "once" : "every" } : {}),
          })
        }
      >
        <Glyph when={one} />
        <span>{title(one, at)}</span>
      </MenuRow>
    );
  };
  // A move's or a plot's bars are the Interval's.
  const intervalAt = conds.findIndex((one) => moving(one.when) || plotted(one));
  /** A bound's kind: undefined its typed value. */
  const setKind = (at: number, key: "price" | "upper", kind: Kind | undefined) => setCond(at, { kinds: { ...conds[at]!.kinds, [key]: kind } });
  /** The price source takes no Price bound. */
  const priceless = (kinds: Cond["kinds"]) => (kinds ? { price: kinds.price === "price" ? undefined : kinds.price, upper: kinds.upper === "price" ? undefined : kinds.upper } : undefined);
  /** One condition block: Price, the condition, then its value rows, the Interval row under the first move's; the
   *  second carries "and" and its remove. */
  const block = (c: Cond, at: number) => (
    <Fragment key={at}>
      <div className="al-cond" data-eid={at === 0 ? undefined : "alert.and"}>
        <span className="al-l" data-eid={at === 0 ? "alert.label.condition" : undefined}>
          {at === 0 ? "Condition" : "and"}
        </span>
        {at === 0 && !drawn && isColumn(c.of) ? (
          <Column eid="alert.source" one={c.of} />
        ) : at === 0 && !drawn ? (
          <>
            <Pick
              eid="alert.source"
              label="Source"
              value={isPlot(c.of) ? plotTitle(c.of.indicator) : "Price"}
              items={[
                { key: "price", label: "Price", on: !isPlot(c.of), pick: () => setCond(at, { of: undefined, kinds: priceless(c.kinds) }) },
                ...offers.map((offer) => ({
                  key: offer.id,
                  label: offer.plot.title!,
                  on: isPlot(c.of) && sameStudy(c.of.indicator, offer),
                  disabled: offer.refused,
                  pick: () => setCond(at, sourced(c, offer.plot)),
                })),
              ]}
            />
            {isPlot(c.of) && <PlotPick eid="alert.plot" label="Plot" plot={c.of.indicator} offers={offers} onPick={(plot) => setCond(at, sourced(c, plot))} />}
          </>
        ) : (
          <span className="al-sel al-fixed" data-eid={at === 0 ? "alert.source" : undefined} data-tip={at === 0 ? undefined : "The second condition is on the price"}>
            Price
          </span>
        )}
        <div className="al-and-sel">
          <Menu.Root>
            <Menu.Trigger
              className="select al-sel"
              data-eid={at === 0 ? "alert.condition" : "alert.and.condition"}
              aria-label={`${title(c.when, at)}, ${at === 0 ? "Condition" : "Second condition"}`}
              disabled={at === 0 && drawn?.shape === "vertical_line"}
              data-tip={at === 0 && drawn?.shape === "vertical_line" ? "A vertical line's alert is Crossing alone: it fires once, when the bar at its time opens" : undefined}
            >
              <Glyph when={c.when} />
              <span className="select-v">{title(c.when, at)}</span>
              <Updown />
            </Menu.Trigger>
            <Menu.Portal>
              <Menu.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={1}>
                <Menu.Popup className="al-menu al-conds" render={(props) => <Float {...props} />} data-eid="alert.conditions">
                  {drawn && at === 0 ? (
                    SHAPES[drawn.shape].whens.map((one) => condition(at, one))
                  ) : (
                    <>
                      {FIRST.map((one) => condition(at, one))}
                      <Menu.Item className="al-more" data-eid="alert.more" closeOnClick={false} onClick={() => setMore(!more)}>
                        <span>Show more</span>
                        {more ? <ChevronUp size={14} strokeWidth={1.75} /> : <ChevronDown size={14} strokeWidth={1.75} />}
                      </Menu.Item>
                      {more && WHENS.filter((one) => !FIRST.includes(one)).map((one) => condition(at, one))}
                    </>
                  )}
                </Menu.Popup>
              </Menu.Positioner>
            </Menu.Portal>
          </Menu.Root>
          {at > 0 && (
            <button type="button" className="al-rm" data-eid="alert.and.remove" aria-label="Remove condition" data-tip="Remove condition" onClick={() => set({ conds: conds.slice(0, at) })}>
              <X size={16} strokeWidth={1.75} />
            </button>
          )}
        </div>
        {drawn && at === 0 ? (
          <div className="al-val">
            <span className="al-sel al-fixed al-drawing" data-eid="alert.drawing" data-tip="The drawing this alert follows: moving it moves the alert, deleting it deletes the alert">
              {SHAPES[drawn.shape].name}
            </span>
          </div>
        ) : moving(c.when) ? (
          <div className={`al-move${pct(c.when) ? " pct" : ""}`} data-eid={at === 0 ? "alert.move" : undefined}>
            {value(at, "value", pct(c.when) ? "Percent" : "Move")}
            {pct(c.when) && <span className="al-w">%</span>}
            <span className="al-w">in</span>
            {value(at, "bars", "Bars")}
            <span className="al-w">{barsWord(Number(c.bars))}</span>
          </div>
        ) : (
          <>
            {(["price", "upper"] as const)
              .filter((key) => key === "price" || channel(c.when))
              .map((key) => {
                const label = key === "upper" ? "Upper bound" : channel(c.when) ? "Lower bound" : "Value";
                const kind = c.kinds?.[key];
                return (
                  <div className="al-val" key={key}>
                    {isColumn(kind) ? (
                      <Column eid={key === "price" ? "alert.kind" : "alert.kind.upper"} one={kind} wide />
                    ) : at === 0 ? (
                      <Pick
                        eid={key === "price" ? "alert.kind" : "alert.kind.upper"}
                        label={`${label} kind`}
                        value={isPlot(kind) ? plotTitle(kind.indicator) : kind === "price" ? "Price" : "Value"}
                        items={[
                          { key: "value", label: "Value", on: kind === undefined, pick: () => setKind(at, key, undefined) },
                          {
                            key: "price",
                            label: "Price",
                            on: kind === "price",
                            disabled: isRead(c.of) ? null : "The price against itself is no condition",
                            pick: () => setKind(at, key, "price"),
                          },
                          ...offers.map((offer) => ({
                            key: offer.id,
                            label: offer.plot.title!,
                            on: isPlot(kind) && sameStudy(kind.indicator, offer),
                            disabled: offer.refused,
                            pick: () => setKind(at, key, { indicator: offer.plot }),
                          })),
                        ]}
                      />
                    ) : (
                      <span className="al-sel al-fixed al-kind">Value</span>
                    )}
                    {isColumn(kind) ? null : isPlot(kind) ? (
                      <PlotPick eid={key === "price" ? "alert.kind.plot" : "alert.kind.upper.plot"} label={`${label} plot`} plot={kind.indicator} offers={offers} onPick={(plot) => setKind(at, key, { indicator: plot })} />
                    ) : kind === "price" ? null : (
                      value(at, key, label)
                    )}
                  </div>
                );
              })}
          </>
        )}
      </div>
      {at === intervalAt && <IntervalRow picked={draft.interval ?? null} chart={chartInterval} onPick={(picked) => set({ interval: picked })} />}
    </Fragment>
  );
  const now = Math.floor(Date.now() / 1000);

  return (
    <Dialog.Root open modal={false} disablePointerDismissal onOpenChange={(open) => !open && close()}>
      <Dialog.Portal>
        <Dialog.Popup
          className="sheet al" render={(props) => <Float {...props} corner="--r-glass-dialog" />}
          ref={(element: HTMLDivElement | null) => {
            popup.current = element;
            drag.ref(element);
          }}
          style={(view === "message" || view === "notifications") && top !== null ? { marginTop: `calc(${top}px - var(--frame-gap))`, marginBottom: "auto" } : undefined}
          data-eid={view === "delete" ? "alert.delete" : "alert"}
          data-view={view}
          initialFocus={view === "main" ? input : undefined}
        >
          {view === "delete" ? (
            <>
              <Close className="dlg-x al-dx" />
              <Dialog.Title className="al-ask-t">Remove this alert?</Dialog.Title>
              <p className="al-ask">{`Doing this will permanently remove your "${editing!.name || editing!.message}" alert.`}</p>
              <div className="al-ask-foot">
                <button type="button" className="sh-btn" onClick={() => setView("main")}>
                  Cancel
                </button>
                <button type="button" className="sh-btn al-del" data-eid="alert.delete.ok" onClick={() => void remove()}>
                  Remove
                </button>
              </div>
            </>
          ) : view === "message" ? (
            <MessageView name={draft.name} message={draft.message || fallback} onBack={() => setView("main")} onApply={(name, message) => {
              set({ name, message: message.trim() === fallback ? "" : message });
              setView("main");
            }} />
          ) : view === "notifications" ? (
            <NotifyView notify={draft.notify} zone={zone} onBack={() => setView("main")} onApply={(notify) => {
              set({ notify });
              setView("main");
            }} />
          ) : (
            <>
              <div className="dlg-head al-head" data-eid="alert.head" data-drag>
                <Dialog.Title className="dlg-t al-t">{editing ? "Edit alert on" : "Create alert on"}</Dialog.Title>
                <span className="al-sym" data-eid="alert.symbol">
                  {drawn && interval ? `${textOf(draft.symbol)}, ${intervalLabel(interval)}` : textOf(draft.symbol)}
                </span>
                <Close className="dlg-x al-x" eid="alert.close" />
              </div>
              <div className="al-body">
                {block(conds[0]!, 0)}
                {conds.slice(1).map((one, i) => block(one, i + 1))}
                {conds.length < 2 ? (
                  <button
                    type="button"
                    className="al-slot al-add"
                    data-eid="alert.add"
                    onClick={() => set({ conds: [...conds, cond({ when: "crosses", price: num(conds[0]!.price) || ask.price, upper: ask.price })] })}
                  >
                    <Plus size={16} strokeWidth={1.75} />
                    Add condition
                  </button>
                ) : null}
                {(draftClass === "equity" || draftClass === "future") && !isTool(first?.of) && <SessionRow cls={draftClass} item={draft.symbol} value={draft.session ?? null} locked={drawn !== null} onPick={(session) => set({ session })} />}
                <hr className="al-rule" />
                <div className="al-rows">
                  {drawn?.shape !== "vertical_line" && (
                  <>
                  <span className="al-l">Trigger</span>
                  <Menu.Root>
                    <Menu.Trigger className="select" data-eid="alert.trigger" aria-label={`${triggerWords}, Trigger`}>
                      <span className="select-v">{triggerWords}</span>
                      <Updown />
                    </Menu.Trigger>
                    <Menu.Portal>
                      <Menu.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={0}>
                        <Menu.Popup className={`al-menu al-trig${moves ? " wide" : ""}`} data-eid="alert.triggers" render={(props) => <Float {...props} />}>
                          {(
                            [
                              ["once", "Once only", "Triggers once when condition is met", <Clock1 key="i" size={16} strokeWidth={1.75} />],
                              ...(moves
                                ? ([
                                    [null, "Once per bar", "Triggers once per bar when condition is met", <Clock1 key="i" size={16} strokeWidth={1.75} />],
                                    [null, "Once per bar close", "Triggers every time condition is met at bar close", <Clock1 key="i" size={16} strokeWidth={1.75} />],
                                  ] as const)
                                : []),
                              ["every", moves ? "Once per minute" : "Every time", "Triggers once per minute while condition remains met", <History key="i" size={16} strokeWidth={1.75} />],
                            ] as const
                          ).map(([id, name, sub, icon]) => (
                            <MenuRow
                              key={name}
                              on={draft.trigger === id}
                              tall
                              disabled={id === null}
                              onClick={() => {
                                if (!id) return;
                                triggerPicked.current = true;
                                set({ trigger: id });
                              }}
                            >
                              {icon}
                              <span className="al-two">
                                <span>{name}</span>
                                <span className="al-sub">{sub}</span>
                                {id === null && <span className="al-sub al-why">Not in Taji: an alert fires once, or once a minute</span>}
                              </span>
                            </MenuRow>
                          ))}
                        </Menu.Popup>
                      </Menu.Positioner>
                    </Menu.Portal>
                  </Menu.Root>
                  </>
                  )}
                  <span className="al-l">Expiration</span>
                  <Expiry zone={zone} now={now} at={draft.expires_utc} onPick={(expires_utc) => set({ expires_utc })} />
                  <span className="al-l">Message</span>
                  <button type="button" className="al-v" data-eid="alert.message" aria-label={`${messageWords}, Message`} onClick={() => drill("message")}>
                    <span className="tx">{messageWords}</span>
                    <ChevronRight size={14} strokeWidth={1.75} />
                  </button>
                  <span className="al-l">Notifications</span>
                  <button type="button" className="al-v" data-eid="alert.notify" aria-label={`${notifyWords}, Notifications`} onClick={() => drill("notifications")}>
                    <span className="tx">{notifyWords}</span>
                    <ChevronRight size={14} strokeWidth={1.75} />
                  </button>
                </div>
              </div>
              <div className="sh-foot al-foot">
                {editing && (
                  <button type="button" className="al-bin" data-eid="alert.bin" aria-label="Remove alert" data-tip="Remove alert" onClick={() => setView("delete")}>
                    <Trash2 size={18} strokeWidth={1.5} />
                  </button>
                )}
                <Said className="al-said" said={said} />
                <Dialog.Close className="sh-btn" data-eid="alert.cancel">
                  Cancel
                </Dialog.Close>
                <button type="button" className="sh-btn sh-ok" data-eid="alert.ok" disabled={!valid} onClick={() => void send()}>
                  {editing ? "Save" : "Create"}
                </button>
              </div>
            </>
          )}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** A select of the condition block: its picked item's words, each item's, a disabled one with why. */
function Pick({ eid, label, value, items }: { eid: string; label: string; value: string; items: { key: string; label: string; on: boolean; disabled?: string | null; pick: () => void }[] }) {
  return (
    <Dropdown
      className="al-sel"
      eid={eid}
      listEid={`${eid}s`}
      label={label}
      value={items.find((item) => item.on)?.key ?? ""}
      face={value}
      options={items.map((item) => ({
        value: item.key,
        disabled: !!item.disabled,
        label: (
          <span className="al-two">
            <span>{item.label}</span>
            {item.disabled && <span className="al-sub al-why">{item.disabled}</span>}
          </span>
        ),
      }))}
      onValueChange={(key) => items.find((item) => item.key === key)?.pick()}
    />
  );
}

/** A column the alert reads, in its words whole in the tip; `wide` takes the value row's two cells. */
function Column({ eid, one, wide }: { eid: string; one: Exclude<Read, { indicator: Plot }>; wide?: boolean }) {
  const words = readWords(one);
  return (
    <span className={`al-column${wide ? " wide" : ""}`} data-eid={eid} data-tip={words}>
      <span>{words}</span>
    </span>
  );
}

/** A plot select: the plots of `plot`'s indicator on the chart, the first its default; one no longer on the chart, fixed. */
function PlotPick({ eid, label, plot, offers, onPick }: { eid: string; label: string; plot: Plot; offers: Offer[]; onPick: (plot: Plot) => void }) {
  const offer = offers.find((one) => sameStudy(plot, one));
  const plots = offer?.plots ?? [];
  const named = plots.find((one) => one.name === plot.plot)?.label ?? plot.plot;
  if (plots.length === 0)
    return (
      <span className="al-sel al-fixed" data-eid={eid} data-tip="Its indicator is not on the chart">
        {named}
      </span>
    );
  return <Pick eid={eid} label={label} value={named} items={plots.map((one) => ({ key: one.name, label: one.label, on: one.name === plot.plot, pick: () => onPick({ ...plot, plot: one.name }) }))} />;
}

/** One row of the dialog's menus, the picked one inverted. */
function MenuRow({ on, tall, disabled, onClick, children }: { on: boolean; tall?: boolean; disabled?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <Menu.Item className={`al-row${tall ? " tall" : ""}`} data-checked={on || undefined} disabled={disabled} onClick={onClick}>
      {children}
    </Menu.Item>
  );
}

/** A move's Interval: Same as chart (its interval a quiet hint right), or one picked from the sections, the
 *  chart's own open. */
function IntervalRow({ picked, chart, onPick }: { picked: string | null; chart: string | null; onPick: (interval: string | null) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const home = SECTIONS.find((one) => one.items.includes(picked ?? chart ?? ""))?.label ?? null;
  const shown = open ?? home;
  return (
    <div className="al-cond al-iv">
      <span className="al-l">Interval</span>
      <Menu.Root onOpenChange={(now) => now && setOpen(null)}>
        <Menu.Trigger className="select al-sel" data-eid="alert.interval" aria-label={`${picked === null ? `Same as chart${chart ? ` ${intervalWords(chart)}` : ""}` : intervalWords(picked)}, Interval`}>
          <span className="select-v">{picked === null ? "Same as chart" : intervalWords(picked)}</span>
          {picked === null && chart && (
            <>
              {" "}
              <span className="al-hint">{intervalWords(chart)}</span>
            </>
          )}
          <Updown />
        </Menu.Trigger>
        <Menu.Portal>
          <Menu.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={1}>
            <Menu.Popup className="al-menu al-conds" render={(props) => <Float {...props} />} data-eid="alert.intervals">
              <MenuRow on={picked === null} onClick={() => onPick(null)}>
                <span>{chart ? `Same as chart (${intervalWords(chart)})` : "Same as chart"}</span>
              </MenuRow>
              {SECTIONS.map((section) => (
                <div key={section.label}>
                  <Menu.Item className="al-more" closeOnClick={false} onClick={() => setOpen(shown === section.label ? "" : section.label)}>
                    <span>{section.label}</span>
                    {shown === section.label ? <ChevronUp size={14} strokeWidth={1.75} /> : <ChevronDown size={14} strokeWidth={1.75} />}
                  </Menu.Item>
                  {shown === section.label &&
                    section.items.map((tf) => (
                      <MenuRow key={tf} on={picked === tf} onClick={() => onPick(tf)}>
                        <span>{intervalWords(tf)}</span>
                      </MenuRow>
                    ))}
                </div>
              ))}
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
    </div>
  );
}

/** The alert's session, its spot's hours, one of its class's `sessionItems`; on a drawing the chart's, fixed; `null` with no chart on the symbol, where the kernel takes the class's default it serves; none on a future of one session. */
function SessionRow({ cls, item, value, locked, onPick }: { cls: string; item: string; value: Session | null; locked: boolean; onPick: (session: Session) => void }) {
  const unpicked = useDefaultSession(cls);
  if (useOneSession(cls, item)) return null;
  return (
    <div className="al-cond al-iv">
      <span className="al-l">Session</span>
      <Dropdown
        className="al-sel"
        eid="alert.session"
        listEid="alert.sessions"
        label="Session"
        disabled={locked}
        tip={locked ? "An alert on a drawing reads its chart's session" : undefined}
        value={value}
        face={value === null ? unpickedFace(cls, unpicked) : undefined}
        options={sessionItems(cls).map((one) => ({ value: one.id as Session | null, label: one.name }))}
        onValueChange={(next) => next !== null && onPick(next)}
      />
    </div>
  );
}

/** Expiration: Open-ended, the three presets, or a date and time picked. */
function Expiry({ zone, now, at, onPick }: { zone: string; now: number; at: number | null; onPick: (utc: number | null) => void }) {
  const [custom, setCustom] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const wall = at === null ? "" : (() => {
    const p = wallParts(zone, at * 1000);
    const two = (n: number) => String(n).padStart(2, "0");
    return `${p.year}-${two(p.month)}-${two(p.day)}T${two(p.hour)}:${two(p.minute)}`;
  })();
  return (
    <Popover.Root open={custom} onOpenChange={setCustom}>
      <Menu.Root>
        <Menu.Trigger ref={trigger} className="select" data-eid="alert.expiration" aria-label={`${at === null ? "Open-ended" : stamp(zone, at)}, Expiration`}>
          <span className="select-v">{at === null ? "Open-ended" : stamp(zone, at)}</span>
          <Updown />
        </Menu.Trigger>
        <Menu.Portal>
          <Menu.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={0} alignOffset={-0.5}>
            <Menu.Popup className="al-menu al-exp" render={(props) => <Float {...props} />} data-eid="alert.expirations">
              <MenuRow on={at === null} onClick={() => onPick(null)}>
                <span className="al-lr">Open-ended</span>
                <span className="al-sub">Won't expire</span>
              </MenuRow>
              {presets(zone, now).map((one) => (
                <MenuRow key={one.name} on={at === one.utc} onClick={() => onPick(one.utc)}>
                  <span className="al-lr">{one.name}</span>
                  <span className="al-sub">{stamp(zone, one.utc)}</span>
                </MenuRow>
              ))}
              <MenuRow on={false} onClick={() => setCustom(true)}>
                <span className="al-lr">Custom date</span>
                <CalendarDays size={16} strokeWidth={1.75} />
              </MenuRow>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer over-sheet" anchor={trigger} side="bottom" align="start" sideOffset={6}>
          <Popover.Popup className="al-cal" render={(props) => <Float {...props} />} data-eid="alert.custom">
            <input
              type="datetime-local"
              aria-label="Expires at"
              defaultValue={wall}
              onChange={(event) => {
                const m = /^(\d+)-(\d+)-(\d+)T(\d+):(\d+)$/.exec(event.target.value);
                if (m) onPick(wallUtc(zone, +m[1]!, +m[2]!, +m[3]!, +m[4]!, +m[5]!));
              }}
            />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** A drilled view's head: back, the title, close. */
function SubHead({ title, onBack }: { title: string; onBack: () => void }) {
  return (
    <div className="dlg-head al-head" data-drag>
      <button type="button" className="dlg-x al-back" aria-label="Back" onClick={onBack}>
        <ChevronLeft size={20} strokeWidth={1.75} />
      </button>
      <Dialog.Title className="dlg-t al-t al-sub-t">{title}</Dialog.Title>
      <Close className="dlg-x al-x" />
    </div>
  );
}

function SubFoot({ onCancel, onApply }: { onCancel: () => void; onApply: () => void }) {
  return (
    <div className="sh-foot al-foot">
      <button type="button" className="sh-btn" onClick={onCancel}>
        Cancel
      </button>
      <button type="button" className="sh-btn sh-ok" data-eid="alert.apply" onClick={onApply}>
        Apply
      </button>
    </div>
  );
}

/** The Edit message: the alert's name and its message. */
function MessageView({ name, message, onBack, onApply }: { name: string; message: string; onBack: () => void; onApply: (name: string, message: string) => void }) {
  const [named, setNamed] = useState(name);
  const [text, setText] = useState(message);
  return (
    <>
      <SubHead title="Edit message" onBack={onBack} />
      <div className="al-body al-msg">
        <label className="al-l" htmlFor="al-name">
          Alert name
        </label>
        <span className="al-field">
          <input id="al-name" data-eid="alert.name" value={named} onChange={(event) => setNamed(event.target.value)} />
        </span>
        <label className="al-l" htmlFor="al-text">
          Message
        </label>
        <span className="al-field al-area">
          {/* Set, not bound: a bound textarea's value is also its text node, whose font a measure cannot read. */}
          <textarea id="al-text" data-eid="alert.text" ref={(area) => void (area && !area.value && (area.value = text))} onChange={(event) => setText(event.target.value)} />
        </span>
        <span className="al-slot" />
      </div>
      <SubFoot onCancel={onBack} onApply={() => onApply(named.trim(), text.trim())} />
    </>
  );
}

/** The Notifications: Notify in app (the desk's note,
 *  always), the toast, Play sound with its sound and length, Start my agent, and the schedule. */
function NotifyView({ notify, zone, onBack, onApply }: { notify: Notify; zone: string; onBack: () => void; onApply: (notify: Notify) => void }) {
  const [held, setHeld] = useState(notify);
  const rows: ["toast" | "sound" | "agent" | null, string, string][] = [
    [null, "Notify in app", "Writes each fire to the desk's notes."],
    ["toast", "Show toast notification", "Displays an onsite notification in the page corner."],
    ["sound", "Play sound", "Plays an audio cue when your alert triggers."],
    ["agent", "Start my agent", "Your agent looks into it when this alert fires. Orders still wait for your approval."],
  ];
  return (
    <>
      <SubHead title="Notifications" onBack={onBack} />
      <div className="al-body al-notes">
        {rows.map(([key, name, sub]) => (
          <div className="al-note" key={name}>
            <label className="sh-check">
              <input
                type="checkbox"
                className="sh-box"
                data-eid={`alert.notify.${key ?? "app"}`}
                checked={key ? held[key] === true : true}
                disabled={key === null}
                onChange={(event) => key && setHeld({ ...held, [key]: event.target.checked })}
              />
              <span>{name}</span>
            </label>
            <span className="al-desc">{sub}</span>
            {key === "sound" && held.sound && <SoundPicks secs={held.sound_secs} onPick={(sound_secs) => setHeld({ ...held, sound_secs })} />}
          </div>
        ))}
        <ScheduleRow schedule={held.schedule} zone={zone} onPick={(schedule) => setHeld({ ...held, schedule })} />
      </div>
      <SubFoot onCancel={onBack} onApply={() => onApply(held)} />
    </>
  );
}

/** The sound lengths; its sounds are its own, so Taji offers its one chime. */
const LENGTHS: [number, string][] = [[0, "Once"], [3, "3 seconds"], [5, "5 seconds"], [10, "10 seconds"], [30, "30 seconds"], [60, "Minute"]];

function SoundPicks({ secs, onPick }: { secs: number; onPick: (secs: number) => void }) {
  return (
    <div className="al-picks">
      <Dropdown className="al-sel" eid="alert.notify.chime" label="Sound" value="chime" options={[{ value: "chime", label: "Taji chime" }]} onValueChange={() => undefined} />
      <Dropdown
        className="al-sel"
        eid="alert.notify.length"
        listEid="alert.notify.lengths"
        label="Sound length"
        value={LENGTHS.some(([at]) => at === secs) ? secs : 0}
        options={LENGTHS.map(([at, name]) => ({ value: at, label: name }))}
        onValueChange={onPick}
      />
    </div>
  );
}

/** A schedule's hour, as the kernel takes it. */
const HHMM = /^([01]\d|2[0-3]):[0-5]\d$/;
const dayWord = (day: Day) => day[0]!.toUpperCase() + day[1];
/** `Mo-Fr` for a run of days, else each named. */
function daysWords(days: Day[]): string {
  const at = DAYS.filter((day) => days.includes(day)).map((day) => DAYS.indexOf(day));
  const run = at.length > 2 && at.at(-1)! - at[0]! === at.length - 1;
  return run ? `${dayWord(DAYS[at[0]!]!)}-${dayWord(DAYS[at.at(-1)!]!)}` : at.map((i) => dayWord(DAYS[i]!)).join(", ");
}

/** The named schedules: each name, its days and hours. */
const NAMED: [Schedule & string, string, Day[], string, string][] = [
  ["24/7", "24/7", [...DAYS], "00:00", "00:00"],
  ["weekdays", "Weekdays", ["mo", "tu", "we", "th", "fr"], "00:00", "00:00"],
  ["working", "Standard working hours", ["mo", "tu", "we", "th", "fr"], "09:00", "18:00"],
];

/** Notification schedule: a named one, or Custom schedule's days and hours set in its own popover; the hours are the
 *  display timezone's (`zone`), as the kernel reads them. */
function ScheduleRow({ schedule, zone, onPick }: { schedule: Schedule; zone: string; onPick: (schedule: Schedule) => void }) {
  const [custom, setCustom] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const word = zoneWord(zone, Date.now());
  const span = (days: Day[], from: string, to: string) => `${daysWords(days)} · ${from}–${to} ${word}`;
  const named = typeof schedule === "string" ? NAMED.find(([id]) => id === schedule) : undefined;
  const shown = named ? named[1] : typeof schedule === "object" ? span(schedule.days, schedule.from, schedule.to) : "24/7";
  const [days, setDays] = useState<Day[]>([]);
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  /** Custom schedule opens on the schedule as it stands: a custom one's own, else Standard working hours'. */
  const openCustom = () => {
    const start = typeof schedule === "object" ? schedule : { days: NAMED[2]![2], from: NAMED[2]![3], to: NAMED[2]![4] };
    setDays(start.days);
    setFrom(start.from);
    setTo(start.to);
    setCustom(true);
  };
  return (
    <div className="al-sched">
      <span className="al-sched-l">Notification schedule</span>
      <Popover.Root open={custom} onOpenChange={setCustom}>
        <Menu.Root>
          <Menu.Trigger ref={trigger} className="select al-sel" data-eid="alert.notify.schedule" aria-label={`${shown}, Notification schedule`}>
            <span className="select-v">{shown}</span>
            <Updown />
          </Menu.Trigger>
          <Menu.Portal>
            <Menu.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={4}>
              <Menu.Popup className="al-menu al-scheds" render={(props) => <Float {...props} />} data-eid="alert.notify.schedules">
                {NAMED.map(([id, name, on, a, b]) => (
                  <MenuRow key={id} on={schedule === id} tall onClick={() => onPick(id)}>
                    <span className="al-two">
                      <span>{name}</span>
                      <span className="al-sub">{span(on, a, b)}</span>
                    </span>
                  </MenuRow>
                ))}
                <MenuRow on={typeof schedule === "object"} onClick={openCustom}>
                  <span className="al-lr">Custom schedule</span>
                </MenuRow>
              </Menu.Popup>
            </Menu.Positioner>
          </Menu.Portal>
        </Menu.Root>
        <Popover.Portal>
          <Popover.Positioner className="presets-layer over-sheet" anchor={trigger} side="bottom" align="start" sideOffset={4}>
            {/* Below the picker; above only where the window leaves no room for Set schedule below. */}
            <Popover.Popup className="al-custom" render={(props) => <Float {...props} />} data-eid="alert.notify.custom">
              <div className="al-custom-h">
                <button type="button" className="dlg-x" aria-label="Back" onClick={() => setCustom(false)}>
                  <ChevronLeft size={18} strokeWidth={1.75} />
                </button>
                Custom schedule
              </div>
              <div className="al-chips" role="group" aria-label="Days">
                {DAYS.map((day) => (
                  <button
                    key={day}
                    type="button"
                    className="al-chip"
                    aria-pressed={days.includes(day)}
                    onClick={() => setDays(days.includes(day) ? days.filter((one) => one !== day) : [...days, day])}
                  >
                    {dayWord(day)}
                  </button>
                ))}
              </div>
              <div className="al-hours">
                <span className="al-field">
                  <input aria-label="From" value={from} onChange={(event) => setFrom(event.target.value.trim())} />
                  <Clock1 size={16} strokeWidth={1.75} />
                </span>
                <span className="al-field">
                  <input aria-label="To" value={to} onChange={(event) => setTo(event.target.value.trim())} />
                  <Clock1 size={16} strokeWidth={1.75} />
                </span>
              </div>
              <button
                type="button"
                className="sh-btn sh-ok al-set"
                data-eid="alert.notify.set"
                disabled={days.length === 0 || !HHMM.test(from) || !HHMM.test(to)}
                onClick={() => {
                  onPick({ days: DAYS.filter((day) => days.includes(day)), from, to });
                  setCustom(false);
                }}
              >
                Set schedule
              </button>
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
      <span className="al-desc">Notifications are muted outside this schedule.</span>
    </div>
  );
}
