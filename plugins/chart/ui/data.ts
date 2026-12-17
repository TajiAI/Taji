// The data controls: a stock's Adjust data for dividends (ADJ), and its or a future's session (RTH, ETH). Taji
// computes neither. ADJ is offered only where the serving provider's API toggles it (`data/coverage` source rows' `adjustments`)
// and is the view node's `adjust_dividends`, which reloads the pane on the provider's adjusted bars; the session is the
// view's `session`, an intraday stock's or future's, which the kernel serves and reloads the pane on.
import { named } from "@taji/kit/link/forms";
import { DIVIDENDS, subscribeBars, useChartBars, useNode, setView, type ViewPatch } from "@taji/plugin";
import { send } from "@taji/plugin/window";
import { type Session, textOf } from "@taji/kit/state/item";
import { FUTURE_SESSIONS, SESSIONS, type SessionItem } from "./acts";
import { intraday } from "./countdown";
import { nowPath, oneSession, type CalendarNode } from "./sessions";

type View = { timeframe?: string | null; adjust_dividends?: boolean; window?: { from: number; to: number } | null; session?: Session | null };
/** The view's fields the controls read, so the rest of the view (its held window above all) renders nothing here. */
const picks = ({ timeframe, adjust_dividends, window, session }: View): View => ({ timeframe, adjust_dividends, window, session });
type Coverage = { data: { provider: string; adjustments: string[] }[] };
/** `data/coverage/<class>`: per product and granularity the linked `sources` and the sessions each serves, and the session an intraday chart of the class is born on. */
type Lanes = { rows: { product: string; granularity: string | null; sources: { sessions?: string[] }[] }[]; default_session: Session };

/** A control's state: on, or the reason it cannot switch, and its act. */
export type Control<T> = { value: T; why: string | null; set: (value: T) => void };

/** The feed a load's `source` names; null where the load failed (`source: "failed"`), which names none. */
export const feedOf = (source: string | null | undefined): string | null => (source && source !== "failed" ? named(source) : null);

function useChart(chart: string | null) {
  const bars = useChartBars(chart).data;
  const view = useNode<View>(chart ? `${chart}/view` : null, picks).data;
  const stock = !!chart && bars?.instrument?.class === "equity";
  const feed = feedOf(bars?.source);
  const post = (patch: Pick<ViewPatch, "adjust_dividends" | "session">) => void send(setView(chart!, patch));
  return { bars, view, stock, feed, post };
}

/**
 * ADJ's state off the bars' `source`, whether its provider toggles dividends (`offered`, unknown until `data/coverage`
 * answers) and the view's pick: live where it does, else disabled with the provider's reason, but a pick the provider
 * refuses stays pressed and switchable off, the pane saying the refusal. A pane loading again (ADJ's reload) names no
 * source yet, so the pick stands until the provider answers. An older day's frozen `window` reads the stored bars alone
 * (the kernel refuses ADJ there). `note` is what Settings' ? says: the reason, else whose adjustment; `tip` the bottom
 * bar's tooltip: the reason, pressed or not, else the switch's name.
 */
export function dividendsOf(source: string | null | undefined, offered: boolean | undefined, picked: boolean | undefined, window = false) {
  const feed = feedOf(source);
  const refused = window
    ? "An older day's window shows the stored bars, not adjusted for dividends"
    : offered === false && source != null
      ? `${feed ?? "This feed"} doesn't serve dividend-adjusted bars`
      : null;
  return {
    value: picked === true,
    why: picked === true ? null : refused,
    note: refused ?? `${feed ?? "The feed"} adjusts past prices for cash dividends`,
    tip: refused ?? "Adjust data for dividends",
  };
}

/** ADJ, on a stock chart alone, else null. */
export function useDividends(chart: string | null): (Control<boolean> & { note: string; tip: string }) | null {
  const { bars, view, stock, post } = useChart(chart);
  const sources = useNode<Coverage>(stock ? "data/coverage" : null).data?.data;
  const offered = sources && (sources.find((one) => one.provider === bars?.source)?.adjustments.includes(DIVIDENDS) ?? false);
  if (!stock) return null;
  return { ...dividendsOf(bars?.source, offered, view?.adjust_dividends, view?.window != null), set: (on) => post({ adjust_dividends: on }) };
}

/** The sessions an item of `cls` takes, in order: a future's two, any other class's three. The one list the control, its menus and an alert read. */
export const sessionItems = (cls: string): readonly SessionItem[] => (cls === "future" ? FUTURE_SESSIONS : SESSIONS);

/** The session the kernel gives an intraday chart or alert of `cls` with none picked (`data/coverage/<cls>`'s `default_session`); unknown until coverage answers. */
export const useDefaultSession = (cls: string): Session | undefined => useNode<Lanes>(`data/coverage/${cls}`).data?.default_session;

/** The face of an alert's Session menu with no session picked: the name of the class's served default, none until it is read. */
export const unpickedFace = (cls: string, unpicked: Session | undefined): string | undefined => sessionItems(cls).find(({ id }) => id === unpicked)?.name;

/**
 * The session pick's state off the view's `session`: the kernel's word on an intraday stock or future (`cls`), `null`
 * where the bars have none (D, W, M, a frozen window), which shows the class's served default (`unpicked`), the first
 * item until coverage answers; a chart's own session is stamped by the kernel on its first load. `items` are the sessions the
 * class takes. `off` is each other item no linked source's 1m bars serve (`served`, the sources' `sessions` off
 * `data/coverage/<class>`), with its reason; unknown until coverage answers, none is.
 */
export function sessionOf(picked: Session | null | undefined, served?: readonly string[], cls = "equity", unpicked?: Session): { value: Session; why: string | null; off: Partial<Record<Session, string>>; items: readonly SessionItem[] } {
  const items = sessionItems(cls);
  const value = picked ?? unpicked ?? items[0]!.id;
  const off = Object.fromEntries((served ? items : []).filter(({ id }) => id !== value && !served!.includes(id)).map(({ id, word }) => [id, `No linked source serves ${word} bars`]));
  return { value, why: picked ? null : "Only an intraday chart on live bars has a session to pick", off, items };
}

export type SessionControl = Control<Session> & Pick<ReturnType<typeof sessionOf>, "off" | "items">;

/** Why `id` cannot be picked on `control`, undefined where it can. */
export const sessionRefusal = (control: SessionControl, id: Session): string | undefined => (id === control.value ? undefined : (control.why ?? control.off[id]));

/** The pane's session act: the item's sessions in order and round (a stock's regular, extended, 24 hours; a future's two), past any it cannot pick; null where none other can be. */
export function nextSession(control: SessionControl): Session | null {
  const { items } = control;
  const at = items.findIndex(({ id }) => id === control.value);
  for (let k = 1; k < items.length; k++) {
    const { id } = items[(at + k) % items.length]!;
    if (sessionRefusal(control, id) === undefined) return id;
  }
  return null;
}

/** The time-axis menu has a Session row on an intraday bar alone; its bottom-bar pill stays, disabled, on D, W and M. */
export const hasSession = (timeframe: string | null | undefined) => intraday(timeframe ?? null);

/** Brings `held` (stop by key) to a subscription on each of `rungs`, kept across a call that still wants it. A session rides an intraday rung alone; the kernel refuses it on D, W and M. */
export function holdWarm(held: Map<string, () => void>, item: string | null, rungs: string[], adjustment: string | undefined, session: Session | undefined, pin: string | undefined): void {
  const want = new Map((item ? rungs : []).map((rung) => {
    const hours = hasSession(rung) ? session : undefined;
    return [`${item}|${rung}|${adjustment ?? ""}|${hours ?? ""}|${pin ?? ""}`, [rung, hours] as const];
  }));
  for (const [key, stop] of held) if (!want.has(key)) (stop(), held.delete(key));
  for (const [key, [rung, hours]] of want) if (!held.has(key)) held.set(key, subscribeBars(item!, rung, adjustment, hours, pin, () => {}));
}

/** Whether the `cls` item `item` is a future trading one session, off its root's calendar (`oneSession`); false until read. */
export function useOneSession(cls: string, item: string): boolean {
  const read = useNode<CalendarNode>(cls === "future" ? nowPath(Date.now() / 1000, "future", textOf(item)) : null).data;
  return !!read && oneSession(read);
}

/** The session menu, on a stock or future chart but a future of one session, else null. */
export function useSession(chart: string | null): SessionControl | null {
  const { bars, view, stock, post } = useChart(chart);
  const future = bars?.instrument?.class === "future";
  const cls = future ? "future" : "equity";
  const lanes = useNode<Lanes>(stock || future ? `data/coverage/${cls}` : null).data;
  const served = lanes?.rows.find((row) => row.product === "bars" && row.granularity === "1m")?.sources.flatMap((one) => one.sessions ?? []);
  const one = useOneSession(cls, bars?.instrument?.item ?? "");
  if (!(stock || future) || !view || one) return null;
  return { ...sessionOf(view.session, lanes && (served ?? []), cls, lanes?.default_session), set: (session) => post({ session }) };
}

/** A future's B-ADJ and SET (the back adjustment and settlement as close), on a futures chart alone, else
 *  null: no feed serves either, so each is the reason it cannot switch. */
export function useFutureData(chart: string | null): { backAdjust: string; settlement: string } | null {
  const { bars, feed } = useChart(chart);
  if (bars?.instrument?.class !== "future") return null;
  const from = feed ?? "this feed";
  return { backAdjust: `${from} doesn't serve back-adjusted bars`, settlement: `${from} doesn't serve settlement prices` };
}
