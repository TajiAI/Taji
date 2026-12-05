// What a plugin's layer or pane needs on a chart's class, as `GET /read/plugins` serves it (`readiness`), in the person's
// words: the Indicators catalog, the style menu, the legend, a pane and Connections say it alike.
import type { components } from "@taji/wire";
import { named } from "../link/forms";

/** One entry per class the plugin reads, `missing` empty when ready; a class absent is not for it. */
export type Readiness = components["schemas"]["PluginLayer"]["readiness"];
/** A need no linked, on provider serves: its core product, its span, and the providers that would (unlinked, or linked and off). */
export type Need = Readiness[number]["missing"][number];
/** A provider's `data/coverage` row on a class: whether it is linked, and the fields it `fills` per product (`statistics`, the stats it states). */
export type SourceCoverage = components["schemas"]["SourceCoverage"];
/** Ready; a link (or a provider turned on) readies it; or nothing could. */
export type State = "ready" | "link" | "none";

/** The core products a plugin needs, as a person says them. */
export const NEED_WORDS: Record<string, string> = { depth: "order book", trades: "trades", chains: "option chains", constituents: "index members", statistics: "option statistics" };
const CLASS_WORDS: Record<string, string> = { equity: "equities", option: "options", future: "futures", crypto: "crypto", index: "indexes", future_option: "future options" };

const word = (product: string) => NEED_WORDS[product] ?? product;
const classWord = (cls: string) => CLASS_WORDS[cls] ?? cls;
/** `names` as a list: `a, b or c`. */
const either = (names: string[], last: string) => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} ${last} ${names.at(-1)}`);

/** Where `readiness` leaves a layer or pane on `cls` and what it misses there; null where the kernel serves none. */
export function readyOn(readiness: Readiness | undefined, cls: string): { state: State; missing: Need[] } | null {
  if (!readiness) return null;
  const entry = readiness.find((one) => one.class === cls);
  if (!entry) return { state: "none", missing: [] };
  if (entry.missing.length === 0) return { state: "ready", missing: [] };
  return { state: entry.missing.every((need) => need.providers.length > 0) ? "link" : "none", missing: entry.missing };
}

/** The catalog's line for a need: `Needs order book · Schwab, TradeStation`. */
export const needLine = (need: Need): string => `Needs ${word(need.product)} · ${need.providers.map(named).join(", ")}`;

/** What readies `need`: `link Schwab or TradeStation`; a provider in `off` is turned on. */
function fix(need: Need, off: ReadonlySet<string>): string {
  const link = need.providers.filter((one) => !off.has(one)).map(named);
  const on = need.providers.filter((one) => off.has(one)).map(named);
  return [link.length > 0 && `link ${either(link, "or")}`, on.length > 0 && `turn on ${either(on, "or")}`].filter(Boolean).join(" or ");
}

/** What readies `missing`, one need after another: `Needs order book: link Schwab or TradeStation`. */
export const needSentence = (missing: Need[], off: ReadonlySet<string>): string => missing.map((need) => `Needs ${word(need.product)}: ${fix(need, off)}`).join("; ");

/** A need on a class, or on none named: `Needs order book on equities · link Schwab or TradeStation`. */
export const needOn = (need: Need, cls: string | null, off: ReadonlySet<string>): string =>
  `Needs ${word(need.product)}${cls === null ? "" : ` on ${classWord(cls)}`} · ${fix(need, off)}`;

/** The classes ready, as a plugin's row says them: `Ready on equities, futures`. */
export const readyLine = (classes: { class: string }[]): string => `Ready on ${classes.map((one) => classWord(one.class)).join(", ")}`;

/** A class as a line's head: `Equities`. */
export const classTitle = (cls: string): string => classWord(cls).replace(/^./, (first) => first.toUpperCase());

/** A plugin's layer or pane, by its label. */
export type Feature = { label: string; readiness?: Readiness };
/** One class a plugin reads: its features ready there, and each need some miss there with the features that miss it. */
export type ClassReady = { class: string; ready: string[]; short: { need: Need; features: string[] }[] };

/** A plugin's readiness over its layers and panes, by class, in the order they read them; null where the kernel serves none. */
export function merged(features: Feature[]): ClassReady[] | null {
  if (!features.some((one) => one.readiness)) return null;
  const classes = [...new Set(features.flatMap((one) => (one.readiness ?? []).map((entry) => entry.class)))];
  return classes.map((cls) => {
    const ready: string[] = [];
    const short: ClassReady["short"] = [];
    for (const one of features) {
      const entry = one.readiness?.find((each) => each.class === cls);
      if (entry?.missing.length === 0) ready.push(one.label);
      for (const need of entry?.missing ?? []) {
        const held = short.find((each) => each.need.product === need.product && each.need.span === need.span);
        if (held) held.features.push(one.label);
        else short.push({ need, features: [one.label] });
      }
    }
    return { class: cls, ready, short };
  });
}

/** Features as a subject, the verb agreeing: `Book needs`, `Liquidity and Book need`. */
const who = (labels: string[]) => `${either(labels, "and")} ${labels.length === 1 ? "needs" : "need"}`;

/**
 * What one class says, naming it where `withClass`: wholly ready `Ready`; wholly short `Needs order book · link …`; partly,
 * the features ready, then those short and what readies them: `Prints and Footprint ready · Liquidity and Book need order book · link …`.
 */
export function classLine(one: ClassReady, off: ReadonlySet<string>, withClass: boolean): string {
  const on = withClass ? ` on ${classWord(one.class)}` : "";
  if (one.short.length === 0) return `Ready${on}`;
  if (one.ready.length === 0) return one.short.map(({ need }, at) => needOn(need, withClass && at === 0 ? one.class : null, off)).join("; ");
  const rest = one.short.map(({ need, features }) => `${who(features)} ${word(need.product)} · ${fix(need, off)}`).join("; ");
  return `${either(one.ready, "and")} ready${on} · ${rest}`;
}

/** A plugin's one line: ready on every class it reads, else its first class short of something. */
export function pluginLine(classes: ClassReady[], off: ReadonlySet<string>): string {
  const short = classes.find((one) => one.short.length > 0);
  return short ? classLine(short, off, true) : readyLine(classes);
}

/** Why `label` is not for `cls`: the need no provider serves there, else the classes it draws on. */
export function notFor(label: string, readiness: Readiness, cls: string): string {
  const unserved = readiness.find((one) => one.class === cls)?.missing.find((need) => need.providers.length === 0);
  if (unserved) return `No provider serves ${word(unserved.product)} for ${classWord(cls)}`;
  return `${label} draws on ${either(readiness.map((one) => classWord(one.class)), "and")}`;
}

/** The catalog's last group: `Not for options`. */
export const notForGroup = (cls: string): string => `Not for ${classWord(cls)}`;

/** The link form that readies `provider`: its own, unless it is linked and off (or has none), where Connections turns it on (null). */
export const linkForm = (provider: string, off: ReadonlySet<string>, forms: { plugin: string; form: string }[] | undefined): string | null =>
  off.has(provider) ? null : (forms?.find((one) => one.plugin === provider)?.form ?? null);

/** The linked providers whose data is off (`link.data.<p>.enabled` false): a need they serve asks to turn them on. */
export const turnedOff = (link: { data?: Record<string, { enabled?: boolean } | null> | null } | undefined): Set<string> =>
  new Set(Object.entries(link?.data ?? {}).flatMap(([key, row]) => (row?.enabled === false ? [key] : [])));
