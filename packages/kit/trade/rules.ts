// The ticket's rules a test can hold: its price grid off the draft's own instrument,
// a field's commit, and the place after the edit in flight.
import { EQUITY, orderTick, precision, specOf, type Cls, type Spec, type WireSpec } from "../chart/instrument";
import type { Session } from "../state/item";
import type { Row as Bar } from "../chart/row";
import { decimalsOf } from "./ticks";
import { revAfter } from "./ticket";

/**
 * The draft's tick, decimals and multiplier: its own instrument (the ticket node's), the bars' decimals where the
 * focused chart charts it, else the tick's, else the price's.
 */
export function grid(wire: WireSpec | null | undefined, rows: Bar[] | null, price: string, spot: string, cls: string): { spec: Spec; digits: number; tick: number } {
  const spec = wire ? specOf(wire) : { ...EQUITY, class: cls as Cls };
  const digits = rows ? precision(rows, spec) : spec.tick !== null ? decimalsOf(spec.tick) : Math.max(2, Math.min(price.split(".")[1]?.length ?? 2, 8));
  return { spec, digits, tick: orderTick(spec, digits, Number(price) || Number(spot)) };
}

/** What a field posts on Enter or blur: a changed number above 0 (or "" where it `clears`); nothing once Esc abandoned it. */
export function fieldCommit(text: string, posted: string, clears: boolean, abandoned: boolean): string | null {
  const now = text.trim();
  if (abandoned || now === posted || !(Number(now) > 0 || (clears && now === ""))) return null;
  return now;
}

/** The edit in flight: `track` holds a post until it settles; `now` is it, or nothing once it has settled. */
export function edits<T>() {
  let pending: Promise<T> | null = null;
  return {
    track(post: Promise<T>): Promise<T> {
      pending = post;
      const settle = () => void (pending === post && (pending = null));
      post.then(settle, settle);
      return post;
    },
    now: (): Promise<T | void> => pending ?? Promise.resolve(),
  };
}

/** An edit after the one in flight, naming the rev this client last read: that edit's answer's, else `shown`, the rev
 *  the ticket drew; one naming a rev another stage replaced is refused `stale_draft`, and a place waiting on it places nothing. */
export const editAfter = <T extends { status: number; body: unknown }>(held: ReturnType<typeof edits<T>>, shown: string, edit: (rev: string) => Promise<T>): Promise<T> =>
  held.track(held.now().then((edited) => edit(revAfter(edited, shown))));

/** The place after the edit its press committed, handed that edit's answer: none when that edit was refused, the ticket saying why; none while a field shows text no commit posted. */
export async function placeAfter<T extends { status: number }>(edit: Promise<T | void>, place: (edited: T | void) => Promise<T>, unposted: () => boolean = () => false): Promise<T | "unposted" | null> {
  const answer = await edit;
  if (answer && answer.status >= 400) return null;
  return unposted() ? "unposted" : place(answer);
}

/** A field's commit settled: refused, the field shows the node's value again, so it never shows what the draft does not hold. */
export async function settleField(commit: unknown, node: () => string, reset: (text: string) => void): Promise<void> {
  const answer = await commit;
  if (typeof answer === "object" && answer !== null && "status" in answer && Number(answer.status) >= 400) reset(node());
}

/** The ticket's mounted fields, each answering whether it shows text no commit posted: one guard per mounted field, so
 *  two of one eid (a ticket remounting) never drop each other's. */
export function fieldsHeld() {
  const held = new Set<() => boolean>();
  return {
    hold(unposted: () => boolean): () => void {
      const guard = () => unposted();
      held.add(guard);
      return () => void held.delete(guard);
    },
    unposted: () => [...held.values()].some((one) => one()),
  };
}

/** A control the kernel serves: `disabled` with its `reason`. */
export type Control = { value?: string; on?: boolean; disabled?: boolean; reason?: string };
/** `track`: the Bid, Mid and Ask chips, `on` the tracked one; `[]` on a draft that is neither a limit nor a spread. */
export type Controls = { session?: Control[]; exits?: Control; outside_rth?: Session; track?: (Control & { label: string; value: string; on: boolean })[] };

/** Why the kernel holds "Fill order outside RTH" and the exits' toggles off, else null: the extended chip's reason
 *  while the draft rests in the regular session (unticking is never held), and the exits'. */
export function heldOff(controls: Controls | undefined, session: Session): { rth: string | null; exits: string | null } {
  const why = (c: Control | undefined) => (c?.disabled ? (c.reason ?? null) : null);
  const extended = controls?.session?.find((chip) => chip.value === "extended");
  return { rth: session === "regular" ? why(extended) : null, exits: why(controls?.exits) };
}

/** The session "Fill order outside RTH" sends: ticked, the kernel's `outside_rth`, the one holding the hour (24h at
 *  night); unticked, regular. */
export const outsideRth = (controls: Controls | undefined, ticked: boolean): Session => (ticked ? (controls?.outside_rth ?? "extended") : "regular");

/** A side's price on the ticket: its side of the book, else the session's last trade; null with
 *  neither. */
export type Quoted = { bid: number | null; ask: number | null; trade: { price: number } | null };
export const sidePrice = (quote: Quoted, side: "buy" | "sell"): number | null => (side === "buy" ? quote.ask : quote.bid) ?? quote.trade?.price ?? null;

/** A price read off the stream's book is dimmed on the stream's own word that it is not live: delayed, stale, lapsed or refused. */
export const quoteOff = (quote: { delayed?: true; stale?: true; lapsed?: string; refused?: string }): boolean =>
  quote.delayed === true || quote.stale === true || quote.lapsed !== undefined || quote.refused !== undefined;

/** The tip on a book's price: the time the vendor dated the book, in `zone`; none where it dated none. */
export const quoteAt = (quote: { bookAt?: number }, zone: string): string | undefined =>
  quote.bookAt === undefined
    ? undefined
    : `Quote at ${new Intl.DateTimeFormat("en-GB", { timeZone: zone, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(quote.bookAt * 1000)}`;

/** What the ticket's sides read: each side's price, or with no book neither and the one last trade, so a print is never
 *  shown as a bid equal to the ask. */
export const sidesOf = (quote: Quoted): { sell: number | null; buy: number | null; last: number | null } =>
  quote.bid === null && quote.ask === null
    ? { sell: null, buy: null, last: quote.trade?.price ?? null }
    : { sell: sidePrice(quote, "sell"), buy: sidePrice(quote, "buy"), last: null };
