// What a plugin's layer or pane needs on a chart's class, as `GET /read/plugins` serves it (`readiness`): the Indicators
// catalog, the style menu, the legend, a pane and Connections draw the kernel's `sentence`, never words of their own.
import type { components } from "@taji/wire";

/** One entry per class the plugin reads, `missing` empty when ready; a class absent is not for it. */
export type Readiness = components["schemas"]["PluginLayer"]["readiness"];
/** A need no linked, on provider serves: its core product, its span, and the providers that would (unlinked, or linked and off). */
export type Need = Readiness[number]["missing"][number];
/** A provider's `data/coverage` row on a class: whether it is linked, and the fields it `fills` per product (`statistics`, the stats it states). */
export type SourceCoverage = components["schemas"]["SourceCoverage"];
/** Ready; a link (or a provider turned on) readies it; or nothing could. */
export type State = "ready" | "link" | "none";

const CLASS_WORDS: Record<string, string> = { equity: "equities", option: "options", future: "futures", crypto: "crypto", index: "indexes", future_option: "future options" };

export const classWord = (cls: string) => CLASS_WORDS[cls] ?? cls;
const PRODUCT_WORDS: Record<string, string> = {
  bars: "bars", quotes: "quotes", trades: "trades", depth: "order book", chains: "chains",
  corporate_actions: "dividends and splits", earnings: "earnings", news: "news", fundamentals: "statements",
  search: "search", details: "profile and stats", screener: "screener", economic: "economic releases",
  option_flow: "option flow", imbalance: "auction imbalances", statistics: "daily statistics", status: "trading status", instrument: "contract specs",
  filings: "filings", filing_sections: "filing sections", insider_trades: "insider trades", holdings: "institutional holdings",
  ownership_stakes: "ownership stakes", executive_comp: "executive pay", political_trades: "politicians' trades", ipos: "IPOs",
  estimates: "analysts' estimates", ratings: "analysts' ratings", transcripts: "earnings calls",
  constituents: "index and fund members", index_daily: "index history",
};
/** A product in the user's words; one with none of its own (a plugin's) by its name, spaced. */
export const productWord = (product: string): string => PRODUCT_WORDS[product] ?? product.replaceAll("_", " ");

/** `names` as a list: `a, b or c`. */
const either = (names: string[], last: string) => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} ${last} ${names.at(-1)}`);

/** Where `readiness` leaves a layer or pane on `cls`, what it misses there and the kernel's sentence and short line for it; null where the kernel serves none. */
export function readyOn(readiness: Readiness | undefined, cls: string): { state: State; missing: Need[]; sentence: string; short: string } | null {
  if (!readiness) return null;
  const entry = readiness.find((one) => one.class === cls);
  if (!entry) return { state: "none", missing: [], sentence: "", short: "" };
  const { missing, sentence, short } = entry;
  return { state: missing.length === 0 ? "ready" : missing.every((need) => need.providers.length > 0) ? "link" : "none", missing, sentence, short };
}

/** A class as a line's head: `Equities`. */
export const classTitle = (cls: string): string => classWord(cls).replace(/^./, (first) => first.toUpperCase());

/** A plugin's layer or pane, by its label. */
export type Feature = { label: string; readiness?: Readiness };
/** One class a plugin reads: each need some feature misses there, and the kernel's sentence for it. */
export type ClassReady = { class: string; short: Need[]; sentence: string };

/** A plugin's readiness over its layers and panes, by class, in the order they read them; null where the kernel serves none. */
export function merged(features: Feature[]): ClassReady[] | null {
  if (!features.some((one) => one.readiness)) return null;
  const classes = [...new Set(features.flatMap((one) => (one.readiness ?? []).map((entry) => entry.class)))];
  return classes.map((cls) => {
    const entries = features.flatMap((one) => one.readiness?.find((each) => each.class === cls) ?? []);
    const short: Need[] = [];
    for (const need of entries.flatMap((entry) => entry.missing)) if (!short.some((each) => each.product === need.product && each.span === need.span)) short.push(need);
    // A class short of something says what readies it; the sentences of the features ready are the rest.
    const said = entries.filter((entry) => (entry.missing.length > 0) === (short.length > 0)).map((entry) => entry.sentence);
    return { class: cls, short, sentence: [...new Set(said)].join("; ") };
  });
}

/** A plugin's one line: its first class short of something, else every class's, each as the kernel says it. */
export function pluginLine(classes: ClassReady[]): string {
  const short = classes.find((one) => one.short.length > 0);
  return short ? short.sentence : [...new Set(classes.map((one) => one.sentence))].join("; ");
}

/** Why `label` is not for `cls`: the kernel's sentence for the need no provider serves there, else the classes it draws on. */
export function notFor(label: string, readiness: Readiness, cls: string): string {
  return readiness.find((one) => one.class === cls)?.sentence || `${label} draws on ${either(readiness.map((one) => classWord(one.class)), "and")}`;
}

/** The catalog's last group: `Not for options`. */
export const notForGroup = (cls: string): string => `Not for ${classWord(cls)}`;

/** The link form that readies `provider`: its own, unless it is linked and off (or has none), where Connections turns it on (null). */
export const linkForm = (provider: string, off: ReadonlySet<string>, forms: { plugin: string; form: string }[] | undefined): string | null =>
  off.has(provider) ? null : (forms?.find((one) => one.plugin === provider)?.form ?? null);

/** The linked providers whose data is off (`link.data.<p>.enabled` false): a need they serve asks to turn them on. */
export const turnedOff = (link: { data?: Record<string, { enabled?: boolean } | null> | null } | undefined): Set<string> =>
  new Set(Object.entries(link?.data ?? {}).flatMap(([key, row]) => (row?.enabled === false ? [key] : [])));
