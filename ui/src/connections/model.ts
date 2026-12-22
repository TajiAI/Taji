// `data/coverage` and `link`, folded into the Connections page: one row per
// provider, one order capability per (class, type). Pure: every mark is a cell
// the wire answered, and a question the wire does not measure is `unmeasured`,
// never `no`.
import { formOf, type LinkForm } from "../link/forms";
import { named, type Form } from "@taji/kit/link/forms";
import type { Feature } from "@taji/kit/connections/readiness";
import type { AccountRow, LinkNode } from "@taji/plugin";
import type { components } from "@taji/wire";

type Schemas = components["schemas"];

/** How far back bars reach at one interval: from a first day, over a trailing window, or unmeasured. */
export type Depth = Schemas["BarsDepth"] | null;

export type DataRow = Schemas["SourceCoverage"];
type ExecutionRow = Schemas["VenueCoverage"];
export type CoverageNode = Schemas["Coverage"];

/** `data/panels`: one `serves` row per (provider, panel, product); `ahead` is the linked providers the hub ranks before it for that product, in order. */
export type PanelsNode = Schemas["Panels"];

/** `after` on a row is the one ranking every product shares; else each product carries its own. */
export type PanelRow = { panel: string; title: string; products: { word: string; after: string | null }[]; scope: string; after: string | null };

const PRODUCT_WORDS: Record<string, string> = {
  bars: "bars", quotes: "quotes", trades: "trades", depth: "order book", chains: "chains",
  corporate_actions: "dividends and splits", earnings: "earnings", news: "news", fundamentals: "statements",
  search: "search", details: "profile and stats", screener: "screener", economic: "economic releases",
  option_flow: "option flow", imbalance: "auction imbalances", statistics: "daily statistics", status: "trading status", instrument: "contract specs",
  filings: "filings", filing_sections: "filing sections", insider_trades: "insider trades", holdings: "institutional holdings",
  ownership_stakes: "ownership stakes", executive_comp: "executive pay", political_trades: "politicians' trades", ipos: "IPOs",
  constituents: "index members", index_daily: "index history",
};
/** A product in the user's words; one with none of its own (a plugin's) by its name, spaced. */
const productWord = (product: string): string => PRODUCT_WORDS[product] ?? product.replaceAll("_", " ");

/** `provider`'s About line off `data/panels`; empty when the node does not list it. */
export const aboutOf = (panels: PanelsNode, provider: string): string => panels.providers.find((row) => row.provider === provider)?.about ?? "";

/** One row per panel `provider` feeds: its products, the classes served, the Chart's intervals, and who the hub tries first (per product where they rank differently). */
export function panelRows(panels: PanelsNode, node: CoverageNode, provider: string): PanelRow[] {
  const mine = panels.serves.filter((row) => row.provider === provider);
  return [...new Set(mine.map((row) => row.panel))].map((panel) => {
    const rows = mine.filter((row) => row.panel === panel);
    const classes = CLASSES.filter((c) => rows.some((row) => row.classes.includes(c.id)));
    const intervals =
      panel === "chart"
        ? [...new Set(node.data.filter((row) => row.provider === provider && classes.some((c) => c.id === row.class)).flatMap((row) => row.intervals))]
        : [];
    const scope = [
      classes.length > 0 && classes.map((c) => c.name.toLowerCase()).join(", "),
      intervals.length > 0 && intervals.join(", "),
    ]
      .filter(Boolean)
      .join(" · ");
    const tail = (ahead: string[]) =>
      ahead.length === 0 ? null : `after ${ahead.slice(0, 2).map(named).join(", ")}${ahead.length > 2 ? ` and ${ahead.length - 2} more` : ""}`;
    const uniform = rows.every((row) => row.ahead.join() === rows[0]!.ahead.join());
    const products = rows.map((row) => ({ word: productWord(row.product), after: uniform ? null : tail(row.ahead) }));
    return { panel, title: rows[0]!.title, products, scope, after: uniform ? tail(rows[0]!.ahead) : null };
  });
}

export type Mark = "yes" | "no" | "unmeasured" | "absent";

/** `data/liveness`'s `down` entry: a linked provider whose source is down, in the kernel's words. */
export type DownProvider = Schemas["DownProvider"];
export type LinkedOption = Schemas["LinkedOption"];

export type ProviderRow = {
  key: string;
  label: string;
  form: Form | null;
  linked: boolean;
  unseated: string | null;
  /** Its plugin is turned off (its row's `reason` `disabled`), which is why it is unseated: off by your switch, no failure. */
  off: boolean;
  /** The tier the kernel measured; null is unknown and reads as the lower tier. */
  tier: string | null;
  feeRank: number;
  /** The fee in words. */
  fee: string;
  measured: string | null;
  /** Whether Taji reads its data: `dataOn`. */
  on: boolean;
  /** What the plugin row says it is: a brokerage that trades, or a data provider. */
  kind: "venue" | "data";
  /** Why its source is down and whether `link/data/reopen` starts it, off `data/liveness`; null while ready or off. */
  down: { reason: string; reopen: boolean } | null;
};

/** The root `plugins` rows as the board needs them, in the kernel's order: a provider's kind, a feature plugin's layers and panes. */
export type PluginKind = { id: string; kind: "venue" | "data"; terms?: string; enabled?: boolean; reason?: string | null; layers?: Feature[]; ui?: { panes: Feature[] } | null };

export const CLASSES: { id: string; name: string }[] = [
  { id: "equity", name: "Equities" },
  { id: "option", name: "Options" },
  { id: "crypto", name: "Crypto" },
  { id: "future", name: "Futures" },
  { id: "future_option", name: "Future options" },
  { id: "index", name: "Index" },
];

/** The order facets a class page asks about, in the order they read. */
export const FACETS: Record<string, [string, string[]][]> = {
  equity: [
    ["Types", ["market", "limit", "stop", "stop_limit", "trailing_stop", "advanced"]],
    ["Protection", ["bracket", "oto", "oco"]],
    ["Time in force", ["day", "gtc", "gtd", "ioc", "fok"]],
    ["Sessions", ["regular", "extended", "24h"]],
    ["Sizing", ["fractional", "notional", "short"]],
  ],
  option: [
    ["Types", ["market", "limit", "stop", "stop_limit", "trailing_stop"]],
    ["Legs", ["multi_leg"]],
    ["Protection", ["bracket", "oto", "oco"]],
    ["Time in force", ["day", "gtc", "gtd", "ioc", "fok"]],
    ["Sessions", ["regular", "extended"]],
  ],
  // 24/7: no Sessions; no short
  crypto: [
    ["Types", ["market", "limit", "stop", "stop_limit", "trailing_stop"]],
    ["Protection", ["bracket", "oto", "oco"]],
    ["Time in force", ["day", "gtc", "ioc", "fok", "minutes"]],
    ["Sizing", ["fractional", "notional"]],
  ],
  future: [
    ["Types", ["market", "limit", "stop", "stop_limit", "trailing_stop", "advanced"]],
    ["Protection", ["bracket", "oto", "oco"]],
    ["Time in force", ["day", "gtc", "gtd", "ioc", "fok"]],
    ["Sessions", ["regular", "extended", "24h"]],
    ["Sizing", ["short"]],
  ],
  future_option: [
    ["Types", ["market", "limit", "stop", "stop_limit"]],
    ["Legs", ["multi_leg"]],
    ["Protection", ["bracket", "oto", "oco"]],
    ["Time in force", ["day", "gtc", "gtd", "ioc", "fok"]],
    ["Sessions", ["regular", "extended", "24h"]],
  ],
  index: [],
};

export type Cap = { id: string; cls: string; type: string; title: string; parts?: string[]; sub?: Cap[]; marks: Record<string, Mark> };

export const LABEL: Record<string, string> = {
  market: "Market", limit: "Limit", stop: "Stop", stop_limit: "Stop limit", trailing_stop: "Trailing stop",
  moc: "Market on close", moo: "Market on open", loo: "Limit on open", loc: "Limit on close", advanced: "Advanced orders",
  bracket: "Bracket", oto: "One triggers other", oco: "One cancels other",
  day: "Day", gtc: "Good till canceled", gtd: "Good till date", ioc: "Immediate or cancel", fok: "Fill or kill", minutes: "Five minutes",
  regular: "RTH", extended: "ETH", "24h": "24H",
  notional: "Notional", fractional: "Fractional", short: "Sell short", multi_leg: "Multi-leg",
};

/** A merged row is one capability over its parts. */
const MERGED: Record<string, string[]> = { advanced: ["moc", "moo", "loo", "loc"] };

const NOT_A_VENUE = "sim";
const NOT_MEASURED = "not measured";

function keysOf(node: CoverageNode): string[] {
  const keys = new Set<string>();
  for (const row of node.execution) if (row.venue !== NOT_A_VENUE) keys.add(row.venue);
  for (const row of node.data) keys.add(row.provider);
  return [...keys];
}

/** Whether Taji reads `key`'s data: `link.data.<key>.enabled`, absent is on. Off leaves its accounts linked and tradable. */
export const dataOn = (link: LinkNode | undefined, key: string): boolean => link?.data?.[key]?.enabled !== false;

/** `key`'s settings below the provider, off its `link.data` row; empty where it declares none. */
export const optionsOf = (link: LinkNode | undefined, key: string): LinkedOption[] => link?.data?.[key]?.options ?? [];

/** `key`'s entry in `data/liveness`'s `down` while Taji reads it; null while ready or off. */
export function downOf(down: DownProvider[], link: LinkNode | undefined, key: string): ProviderRow["down"] {
  const one = dataOn(link, key) ? down.find((row) => row.provider === key) : undefined;
  return one ? { reason: one.reason, reopen: one.reopen } : null;
}

/**
 * `forms` are the served link forms (`GET /read/link/forms`), each row's door its plugin's first; `plugins` the root
 * rows, whose order the rows keep; `down` is `data/liveness`'s, left empty by a caller that draws no row's state.
 */
export function providers(node: CoverageNode, link: LinkNode | undefined, forms: LinkForm[], plugins: PluginKind[], down: DownProvider[] = []): ProviderRow[] {
  const offered = new Set(keysOf(node));
  return plugins.filter((one) => offered.has(one.id)).map(({ id: key, kind, reason }) => {
    const orders = node.execution.filter((row) => row.venue === key);
    const data = node.data.filter((row) => row.provider === key);
    const linked = orders.some((row) => row.linked) || data.some((row) => row.linked) || (node.economic?.provider === key && node.economic.linked);
    const unseated = data.find((row) => row.unseated)?.unseated ?? null;
    // A per-class tier is an object, which one row's label cannot carry.
    const read = link?.venues?.[key]?.tier ?? link?.data?.[key]?.tier;
    const tier = typeof read === "string" ? read : null;
    const fees = orders.find((row) => row.class === "equity")?.fees;
    let feeRank: number;
    let fee: string;
    if (orders.length > 0) {
      const measured = fees !== undefined && fees !== NOT_MEASURED;
      feeRank = measured ? Number(fees.per_share) + Number(fees.per_contract) : Infinity;
      fee = !measured ? NOT_MEASURED : Number(fees.per_contract) > 0 ? `${fees.per_share} / share, ${fees.per_contract} / contract` : `${fees.per_share} / share`;
    } else {
      fee = data[0]?.cost ?? NOT_MEASURED;
      feeRank = fee === "free" ? 0 : fee === "metered" ? 1 : Infinity;
    }
    const measured = [...orders, ...data].find((row) => row.measured !== NOT_MEASURED)?.measured ?? null;
    return { key, label: named(key), form: formOf(key, forms), linked, unseated, off: reason === "disabled", tier, feeRank, fee, measured, on: dataOn(link, key), kind, down: downOf(down, link, key) };
  });
}

/** A provider that answers every device with no key to hold, so nothing to unlink: it has no link form. */
export const keyless = (key: string, forms: LinkForm[]): boolean => formOf(key, forms) === null;

const flag = (value: boolean | null): Mark => (value === null ? "unmeasured" : value ? "yes" : "no");

function orderMark(row: ExecutionRow | undefined, type: string): Mark {
  if (row === undefined) return "absent";
  if (row.offered === false) return "no";
  // As `docs/reference/coverage/README.md` reads it: a null here is `—`, never unmeasured.
  if (type === "multi_leg") return row.multi_leg === true || row.offered_multi_leg === true ? "yes" : "no";
  const offered = row.offered_orders;
  if (offered === null) return "unmeasured";
  if (type === "notional" || type === "fractional" || type === "short") return flag(offered[type]);
  const list = ["regular", "extended", "24h"].includes(type)
    ? offered.sessions
    : ["day", "gtc", "gtd", "ioc", "fok", "minutes"].includes(type)
      ? offered.tifs
      : offered.kinds;
  return list.includes(type) ? "yes" : "no";
}

/** Per provider the best mark any part has. */
function merge(marks: Mark[]): Mark {
  for (const best of ["yes", "unmeasured"] as Mark[]) if (marks.includes(best)) return best;
  return marks.every((mark) => mark === "absent") ? "absent" : "no";
}

function capOf(node: CoverageNode, keys: string[], cls: string, type: string): Cap {
  const id = `${cls}.${type}`;
  const title = LABEL[type] ?? type;
  const parts = MERGED[type];
  if (parts) {
    const sub = parts.map((part) => capOf(node, keys, cls, part));
    const marks = Object.fromEntries(keys.map((key) => [key, merge(sub.map((one) => one.marks[key]!))]));
    return { id, cls, type, title, parts, sub, marks };
  }
  const marks = Object.fromEntries(
    keys.map((key) => [key, orderMark(node.execution.find((row) => row.venue === key && row.class === cls), type)]),
  );
  return { id, cls, type, title, marks };
}

/** Every order cap of every class: `caps(node)[i].id` is `<class>.<type>`. */
export function caps(node: CoverageNode): Cap[] {
  const keys = keysOf(node);
  return CLASSES.flatMap((c) => FACETS[c.id]!.flatMap(([, types]) => types.map((type) => capOf(node, keys, c.id, type))));
}

/** Providers with an execution row for `cls` whose `offered !== false`, linked first, then `rows`' order. */
export function venuesOf(node: CoverageNode, rows: ProviderRow[], cls: string): ProviderRow[] {
  const trades = (row: ProviderRow) => node.execution.some((one) => one.venue === row.key && one.class === cls && one.offered !== false);
  return rows.filter(trades).sort((a, b) => Number(b.linked) - Number(a.linked));
}

/** Data providers whose `data[]` row for `cls` has `serves`, split linked / not, each in `rows`' order. */
export function serversOf(node: CoverageNode, rows: ProviderRow[], cls: string): { linked: string[]; others: string[] } {
  const serving = node.data.filter((row) => row.class === cls && row.serves);
  const order = rows.map((row) => row.key);
  const keys = (linked: boolean) =>
    serving.filter((row) => row.linked === linked).map((row) => row.provider).sort((a, b) => order.indexOf(a) - order.indexOf(b));
  return { linked: keys(true), others: keys(false) };
}

export const could = (cap: Cap, row: ProviderRow): boolean => cap.marks[row.key] === "yes";
export const covered = (cap: Cap, rows: ProviderRow[]): boolean => rows.some((row) => row.linked && could(cap, row));
/** A row is drawn when some provider's mark is `yes` or `unmeasured`. */
export const drawn = (cap: Cap, rows: ProviderRow[]): boolean =>
  rows.some((row) => ["yes", "unmeasured"].includes(cap.marks[row.key] ?? "absent"));

/** The plugin layers and panes on `cls` that linking `key` alone readies: every need they miss there names it. */
export function readies(plugins: PluginKind[], key: string, cls: string): string[] {
  return plugins
    .filter((plugin) => plugin.enabled !== false)
    .flatMap((plugin) => [...(plugin.layers ?? []), ...(plugin.ui?.panes ?? [])])
    .filter((one) => {
      const missing = one.readiness?.find((entry) => entry.class === cls)?.missing ?? [];
      return missing.length > 0 && missing.every((need) => need.providers.includes(key));
    })
    .map((one) => one.label);
}

/** The data products a source reads of a class, past, live or now. */
const productsOf = (row: DataRow): string[] => [...row.reads.history, ...row.reads.live, ...row.reads.realtime];

/** Per class, what `key` offers that nothing linked covers, a built-in free source counted (its order features and its data
 *  products, in words), whether it would be the first data source for the class, and the plugin features it readies. */
export function unlocks(
  node: CoverageNode,
  all: Cap[],
  rows: ProviderRow[],
  key: string,
  plugins: PluginKind[],
): { cls: string; name: string; orders: number; data: boolean; products: string[]; features: string[] }[] {
  const row = rows.find((one) => one.key === key);
  if (!row) return [];
  return CLASSES.map((c) => {
    const servers = serversOf(node, rows, c.id);
    const here = node.data.filter((one) => one.class === c.id);
    const have = new Set(here.filter((one) => one.linked).flatMap(productsOf));
    const adds = here.filter((one) => one.provider === key).flatMap(productsOf).filter((product) => !have.has(product));
    return {
      cls: c.id,
      name: c.name,
      orders: all.filter((cap) => cap.cls === c.id && could(cap, row) && !covered(cap, rows)).length,
      data: servers.linked.length === 0 && servers.others.includes(key),
      products: [...new Set(adds)].map(productWord).sort(),
      features: readies(plugins, key, c.id),
    };
  }).filter((one) => one.orders > 0 || one.products.length > 0 || one.features.length > 0);
}

/**
 * What linking `key` adds, in a line: the economic calendar, what nothing linked or built in covers yet and the plugin
 * features it readies, or that what it offers is covered, and by whom. Null where `data/coverage` names no such provider (a channel).
 */
export function addsLine(node: CoverageNode, link: LinkNode | undefined, forms: LinkForm[], plugins: PluginKind[], key: string): string | null {
  if (node.economic?.provider !== key && !node.data.some((one) => one.provider === key) && !node.execution.some((one) => one.venue === key)) return null;
  if (node.economic?.provider === key) return "The economic calendar.";
  const rows = providers(node, link, forms, plugins);
  const found = unlocks(node, caps(node), rows, key, plugins);
  if (found.length === 0) return `${rows.some((one) => one.linked && one.form !== null) ? "What you linked and Taji's" : "Taji's"} free sources already cover everything it offers.`;
  const covers = found.filter((one) => one.orders > 0 || one.products.length > 0);
  const readied = found.filter((one) => one.features.length > 0);
  return [
    covers.length > 0 &&
      `Adds what you don't have yet: ${covers.map(({ name, orders, data, products }) => `${name} ${[orders > 0 ? `${orders} order ${orders === 1 ? "feature" : "features"}` : "", ...(data ? ["data"] : products)].filter(Boolean).join(", ")}`).join(" · ")}`,
    readied.length > 0 &&
      `Plugin features it adds: ${[...Map.groupBy(readied, (one) => one.features.join(", "))].map(([features, classes]) => `${features} · ${classes.map((one) => one.name.toLowerCase()).join(", ")}`).join("; ")}`,
  ]
    .filter(Boolean)
    .join(". ");
}

/** What Connections shows in place of its cards: a provider's page, or Compare's matrix. */
export type Picked = { kind: "provider"; key: string } | { kind: "compare" } | null;

/** `GET /read/recorder`. */
export type RecordingsNode = Schemas["Recordings"];

/** A byte count in its largest decimal unit under 1000, as the device's own storage reads it: `4.2 MB`. */
export function bytesOf(n: number): string {
  let i = n < 1000 ? 0 : Math.min(4, Math.floor(Math.log10(n) / 3));
  // 999,950 bytes prints as 1000.0 KB at one decimal.
  if (i > 0 && i < 4 && Number((n / 1000 ** i).toFixed(1)) >= 1000) i += 1;
  return i === 0 ? `${n} B` : `${(n / 1000 ** i).toFixed(1)} ${["KB", "MB", "GB", "TB"][i - 1]}`;
}

/** The Recorder row's caption: how many items record, how many no provider serves, and the whole store's size on disk. */
export function recorderLine(node: RecordingsNode): string {
  if (node.off) return "Off";
  if (node.rows.length === 0) return "Nothing recorded yet";
  const recording = node.rows.filter((row) => row.provider !== null).length;
  // A chain no close has read yet has no provider either, and no refusal.
  const refused = node.rows.filter((row) => row.refused !== null).length;
  return [`${recording} recording`, refused > 0 && `${refused} not served`, `${bytesOf(node.bytes)} store`].filter(Boolean).join(" · ");
}

/** `key`'s account rows, in link order. */
export const accountsOf = (link: LinkNode | undefined, key: string): AccountRow[] =>
  (link?.accounts ?? []).filter((row) => row.brokerage === key);

type Env = "paper" | "live";
/** `key`'s served form on `env`: a plugin's one form may be its simulator. */
const staged = (forms: LinkForm[], key: string, env: Env) => forms.find((one) => one.plugin === key && one.env === env);

/** The stages `key` links an account on, each with whether the vault holds its key. */
export function stagesOf(link: LinkNode | undefined, key: string, forms: LinkForm[]): { env: Env; sealed: boolean }[] {
  const sealed = link?.venues?.[key]?.sealed;
  return (["paper", "live"] as const).filter((env) => staged(forms, key, env)).map((env) => ({ env, sealed: sealed?.[env] === true }));
}

/** Whether `key`'s paper form promises no real orders: its own risk line says so. A simulator form that also lists funded accounts says so in its risk line. */
export const paperOnly = (forms: LinkForm[], key: string): boolean => /^No real money/.test(staged(forms, key, "paper")?.risk ?? "");

export const formFor = (key: string, env: Env, forms: LinkForm[]): Form => staged(forms, key, env)?.form ?? formOf(key, forms)!;

/** A row's Link: its first stage's form, else its one form. */
export const doorOf = (link: LinkNode | undefined, row: ProviderRow, forms: LinkForm[]): Form | null => {
  const stages = stagesOf(link, row.key, forms);
  return stages.length ? formFor(row.key, stages[0]!.env, forms) : row.form;
};

/** The brokerages a form links, as the Brokerages card and the brokerage picker list them. */
export const brokerages = (rows: ProviderRow[]): ProviderRow[] => rows.filter((row) => row.kind === "venue" && row.form !== null);

/** Per class what `key` trades (a measured `offered`, never an unmeasured one) and serves, dropped when neither. */
export function classesOf(node: CoverageNode, key: string): { cls: string; name: string; trades: boolean; serves: boolean }[] {
  return CLASSES.map((c) => ({
    cls: c.id,
    name: c.name,
    trades: node.execution.some((row) => row.venue === key && row.class === c.id && row.offered === true),
    serves: node.data.some((row) => row.provider === key && row.class === c.id && row.serves),
  })).filter((one) => one.trades || one.serves);
}

/** What `key` does, by job: the classes it trades (a measured `offered`) and everything it serves data for, the economic calendar last. */
export function offerOf(node: CoverageNode, key: string): { trade: string[]; data: string[] } {
  const classes = classesOf(node, key);
  const trade = classes.filter((one) => one.trades).map((one) => one.name);
  const data = classes.filter((one) => one.serves).map((one) => one.name);
  if (node.economic?.provider === key) data.push("Economic calendar");
  return { trade, data };
}

/** What `key` does, in a line: the classes it trades and everything it serves data for; null when neither. */
export function offerLine(node: CoverageNode, key: string): string | null {
  const { trade, data } = offerOf(node, key);
  const said = [trade.length && `Trades ${trade.join(", ")}`, data.length && `Data for ${data.join(", ")}`].filter(Boolean);
  return said.length ? said.join(" · ") : null;
}

export type Strategy = Schemas["Strategy"];
export type StrategyAct = "arm" | "halt" | "disarm" | "resume";

/** A row's verb path, built from its parts, never its key. */
export const strategyPath = (row: Strategy): string => `${row.desk}/${row.plugin}/${row.name}`;

/** The acts a row's state offers. */
export function strategyActs(row: Strategy): StrategyAct[] {
  return row.state === "proposed" ? ["arm"] : row.state === "armed" ? ["halt", "disarm"] : row.state === "held" ? ["resume", "disarm"] : ["disarm"];
}

/** Each holder's reason, worded by who holds it, in `holds`' order: yours, your agent's, the plugin's, Taji's. */
export function heldBy(row: Strategy): string[] {
  const { person, agent, source, kernel } = row.holds;
  return [
    person && `You: ${person}`,
    agent && `Your agent: ${agent}`,
    source && `${row.plugin}: ${source}`,
    kernel && `Taji: ${kernel}`,
  ].filter((one): one is string => Boolean(one));
}

/** Consecutive lines sharing a number `n` grouped under that number, preserving kernel order. */
export function groupLines(lines: Schemas["StrategyFormLine"][]): { n: number; texts: string[] }[] {
  const groups: { n: number; texts: string[] }[] = [];
  for (const { n, text } of lines) {
    const prev = groups.at(-1);
    if (prev && prev.n === n) prev.texts.push(text);
    else groups.push({ n, texts: [text] });
  }
  return groups;
}

/** A condition or outcome word as words: `plugin_off` reads "plugin off". */
export const spaced = (word: string): string => word.replaceAll("_", " ");
