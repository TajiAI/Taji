// The Alerts panel's model (its sorts, their words and default, the More and Options menus' filters, types and list
// fields, the log's CSV): which alerts show and in what order,
// the log's fires by day, the unread count, and the posts each act makes. A bulk act is one post per alert through the
// verbs the agent's tools post.
import { textOf } from "@taji/kit/state/item";
import { clearAlertLog, pauseAlert, readAlerts, removeAlert, restartAlert } from "../acts";
import { keep, setting } from "@taji/plugin";
import type { Post } from "@taji/plugin/window";
import { formOf } from "../alerts";
import type { Fire, Watch } from "@taji/kit/chart/alerts";

export const SORTS = [
  ["symbol-asc", "Symbol (A to Z)"],
  ["symbol-desc", "Symbol (Z to A)"],
  ["name-asc", "Name (A to Z)"],
  ["name-desc", "Name (Z to A)"],
  ["message-asc", "Message (A to Z)"],
  ["message-desc", "Message (Z to A)"],
  ["created-asc", "Date created (oldest first)"],
  ["created-desc", "Date created (newest first)"],
  ["fired-asc", "Time triggering (oldest first)"],
  ["fired-desc", "Time triggering (newest first)"],
] as const;
export type Sort = (typeof SORTS)[number][0];

const SHOWS = ["all", "active", "inactive"] as const;
export type Show = (typeof SHOWS)[number];
/** Show alerts / events by type: an include filter, none ticked showing every type. Taji has no watchlist alerts, so
 *  the third type is a disabled row (`NO_WATCHLIST`) and no pick. */
export type Types = { price: boolean; technicals: boolean };
export const TYPES = [
  ["price", "Price"],
  ["technicals", "Technicals"],
] as const;
export const NO_WATCHLIST = "Taji has no watchlist alerts";
/** The view's picks, kept by the kernel (`ui/settings`). `interval` is Current time interval. */
export type Prefs = {
  sort: Sort;
  show: Show;
  symbol: boolean;
  interval: boolean;
  types: Types;
  fields: { name: boolean; message: boolean; logo: boolean; last: boolean };
  log: { symbol: boolean; interval: boolean; types: Types; fields: { name: boolean; message: boolean; logo: boolean } };
};

const UNTYPED: Types = { price: false, technicals: false };
export const PREFS: Prefs = {
  sort: "created-desc",
  show: "all",
  symbol: false,
  interval: false,
  types: UNTYPED,
  fields: { name: true, message: true, logo: true, last: true },
  log: { symbol: false, interval: false, types: UNTYPED, fields: { name: true, message: true, logo: true } },
};

const KEY = "taji.alerts";

type Held = Record<string, unknown>;
const object = (value: unknown): Held => (value && typeof value === "object" && !Array.isArray(value) ? (value as Held) : {});
const flag = (value: unknown, fallback: boolean) => (typeof value === "boolean" ? value : fallback);
const flags = <T extends Record<string, boolean>>(held: Held, fallback: T): T =>
  Object.fromEntries(Object.entries(fallback).map(([key, one]) => [key, flag(held[key], one)])) as T;

/** The kernel's value is any JSON (the agent may set any key): a field outside its set reads as its default. */
export function readPrefs(): Prefs {
  const held = object(setting<unknown>(KEY, {}));
  const log = object(held.log);
  return {
    sort: SORTS.some(([id]) => id === held.sort) ? (held.sort as Sort) : PREFS.sort,
    show: SHOWS.includes(held.show as Show) ? (held.show as Show) : PREFS.show,
    symbol: flag(held.symbol, PREFS.symbol),
    interval: flag(held.interval, PREFS.interval),
    types: flags(object(held.types), UNTYPED),
    fields: flags(object(held.fields), PREFS.fields),
    log: {
      symbol: flag(log.symbol, PREFS.log.symbol),
      interval: flag(log.interval, PREFS.log.interval),
      types: flags(object(log.types), UNTYPED),
      fields: flags(object(log.fields), PREFS.log.fields),
    },
  };
}

export function keepPrefs(prefs: Prefs): void {
  keep(KEY, prefs);
}

const words = (a: string, b: string) => a.localeCompare(b, "en", { sensitivity: "base", numeric: true });
const lastFire = (watch: Watch) => watch.fires.at(-1)?.at_utc ?? null;

/** `watches` in `sort`'s order, ties oldest first; one never triggered sorts after every triggered one either way. */
export function sorted(watches: Watch[], sort: Sort): Watch[] {
  const [key, way] = sort.split("-") as [string, "asc" | "desc"];
  const sign = way === "asc" ? 1 : -1;
  const by = (a: Watch, b: Watch): number => {
    if (key === "symbol") return sign * words(textOf(a.symbol), textOf(b.symbol));
    if (key === "name") return sign * words(a.name ?? "", b.name ?? "");
    if (key === "message") return sign * words(a.message, b.message);
    if (key === "created") return sign * (a.added_utc - b.added_utc);
    const [x, y] = [lastFire(a), lastFire(b)];
    return x === null || y === null ? (x === null ? 1 : 0) - (y === null ? 1 : 0) : sign * (x - y);
  };
  return watches.toSorted((a, b) => by(a, b) || a.added_utc - b.added_utc);
}

export const inactive = (watch: Watch) => watch.state !== "active";

/** An alert's type: Technicals when any operand is an indicator's plot, else Price (a level, a move, a drawing). */
export const typeOf = (watch: Watch): keyof Types => ([watch.of, watch.price, watch.upper].some((one) => typeof one === "object" && one !== null) ? "technicals" : "price");
export const typed = (types: Types) => (watch: Watch) => (!types.price && !types.technicals) || types[typeOf(watch)];
export const typeCount = (watches: Watch[], type: keyof Types) => watches.filter((watch) => typeOf(watch) === type).length;
/** The ticked types, counted beside the menu's button. */
export const ticked = (types: Types) => Object.values(types).filter(Boolean).length;

/** The focused chart's view: its symbol and interval, each null with no chart. */
export type Focus = { symbol: string | null; interval: string | null };
/** Filter alerts / events: Current symbol, and Current time interval, an alert's own interval the chart's (a price
 *  alert has none, so it never matches). */
const filtered = (on: { symbol: boolean; interval: boolean }, focus: Focus) => (watch: Watch) =>
  (!on.symbol || watch.symbol === focus.symbol) && (!on.interval || (watch.interval != null && watch.interval === focus.interval));
/** Whether any of a menu's filters or types is on. */
export const narrowed = (on: { symbol: boolean; interval: boolean; types: Types }) => on.symbol || on.interval || ticked(on.types) > 0;

/** The alerts the panel lists: Show alerts, the filters and types, then the search over symbol, name and message. */
export function shown(watches: Watch[], prefs: Prefs, focus: Focus, search: string): Watch[] {
  const text = search.trim().toLowerCase();
  const keep = filtered(prefs, focus);
  const kind = typed(prefs.types);
  return watches.filter(
    (watch) =>
      (prefs.show === "all" || (prefs.show === "active") !== inactive(watch)) &&
      keep(watch) &&
      kind(watch) &&
      (!text || [textOf(watch.symbol), watch.name ?? "", watch.message].some((one) => one.toLowerCase().includes(text))),
  );
}

/** The Alerts tab's rows: `shown`, in `sort`'s order, with `lit` (the alert an import page's ref asked for) among them even where a filter hides it. */
export function listed(watches: Watch[], prefs: Prefs, focus: Focus, search: string, lit: string | null): Watch[] {
  const kept = shown(watches, prefs, focus, search);
  const asked = kept.some((watch) => watch.id === lit) ? undefined : watches.find((watch) => watch.id === lit);
  return sorted(asked ? [...kept, asked] : kept, prefs.sort);
}

/** Restart all inactive: each paused or triggered alert re-armed as it stands; an expired one needs a new expiry. */
export const restartInactive = (deskId: string, watches: Watch[]): Post[] =>
  watches.filter((watch) => watch.state === "paused" || watch.state === "triggered").map((watch) => restart(deskId, watch));
export const pauseAll = (deskId: string, watches: Watch[]): Post[] => watches.filter((watch) => !inactive(watch)).map((watch) => pauseAlert(deskId, watch.id));
export const deleteInactive = (deskId: string, watches: Watch[]): Post[] => watches.filter(inactive).map((watch) => removeAlert(deskId, watch.id));
/** A row's Restart: the alert re-armed as it stands. */
export const restart = (deskId: string, watch: Watch): Post => restartAlert(deskId, watch.id, formOf(watch));
/** Why the kernel would refuse a clone of `watch`, else null: an expiry stays past. */
export const cloneRefusal = (watch: Watch): string | null => (watch.state === "expired" ? "Its expiry has passed" : null);

/** A log row: one fire of one alert. */
export type Event = { watch: Watch; fire: Fire };

/** The alerts whose fires the log shows: Filter events and Show events by type. */
export const logged = (watches: Watch[], prefs: Prefs["log"], focus: Focus) => watches.filter(filtered(prefs, focus)).filter(typed(prefs.types));

/** The log's fires, newest first. */
export const eventsOf = (watches: Watch[]): Event[] =>
  watches.flatMap((watch) => watch.fires.map((fire) => ({ watch, fire }))).toSorted((a, b) => b.fire.at_utc - a.fire.at_utc);

/** The log, newest first, the Filter events and types applied, grouped under each fire's day in `zone`. */
export function logOf(watches: Watch[], prefs: Prefs["log"], focus: Focus, zone: string): { day: string; events: Event[] }[] {
  const events = eventsOf(logged(watches, prefs, focus));
  const day = new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "long", day: "numeric" });
  const groups: { day: string; events: Event[] }[] = [];
  for (const event of events) {
    const name = day.format(event.fire.at_utc * 1000);
    if (groups.at(-1)?.day !== name) groups.push({ day: name, events: [] });
    groups.at(-1)!.events.push(event);
  }
  return groups;
}

/** `deskId`'s alerts with `change` applied to each; the list itself where none moves. */
const watchesPatch = (deskId: string, change: (watch: Watch) => Watch) => ({
  key: `desk/${deskId}/watches`,
  field: [],
  apply: (prior: unknown) => {
    if (!Array.isArray(prior)) return prior;
    const next = (prior as Watch[]).map(change);
    return next.some((watch, i) => watch !== prior[i]) ? next : prior;
  },
});

/** Mark as read, shown at once: the fires of `ids` (every alert when absent), or with `at_utc` that one fire. */
export const markRead = (deskId: string, ids?: string[], at_utc?: number): Post => ({
  ...readAlerts(deskId, ids, at_utc),
  patches: [
    watchesPatch(deskId, (watch) => {
      const unseen = (fire: Fire) => !fire.read && (at_utc === undefined || fire.at_utc === at_utc);
      if (ids && !ids.includes(watch.id)) return watch;
      return watch.fires.some(unseen) ? { ...watch, fires: watch.fires.map((fire) => (unseen(fire) ? { ...fire, read: true } : fire)) } : watch;
    }),
  ],
});

/** Clear log, shown at once: every fire dropped, each alert keeping its state. */
export const clearLog = (deskId: string): Post => ({
  ...clearAlertLog(deskId),
  patches: [watchesPatch(deskId, (watch) => (watch.fires.length ? { ...watch, fires: [] } : watch))],
});

/** Mark all as read: every fire the log's filters and types show, by its alerts; all of them unfiltered. */
export const markAllRead = (deskId: string, watches: Watch[], prefs: Prefs["log"], focus: Focus): Post =>
  narrowed(prefs) ? markRead(deskId, logged(watches, prefs, focus).map((watch) => watch.id)) : markRead(deskId);

/** A CSV field: one a spreadsheet would read as a formula led by `'`, then double-quoted when it holds a comma, a quote
 *  or a line break. */
const cell = (raw: string) => {
  const text = /^[=+\-@\t\r]/.test(raw) ? `'${raw}` : raw;
  return /[",\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
};
/** Download log as CSV: the columns but Webhook status, which Taji has none of; CRLF between lines, none after
 *  the last; Time ISO 8601 UTC. */
export function logCsv(events: Event[]): string {
  const rows = events.map(({ watch, fire }) => [watch.id, textOf(watch.symbol), watch.name ?? "", watch.message, new Date(fire.at_utc * 1000).toISOString().replace(/\.\d{3}Z$/, "Z")]);
  return [["Alert ID", "Ticker", "Name", "Description", "Time"], ...rows].map((row) => row.map(cell).join(",")).join("\r\n");
}
/** The CSV's name: the download's date in `zone`. */
export const csvName = (now: Date, zone: string) => `Taji_Alerts_Log_${new Intl.DateTimeFormat("en-CA", { timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit" }).format(now)}.csv`;
