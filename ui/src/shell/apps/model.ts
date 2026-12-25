// The Plugins sheet's rows as the kernel serves them, which of them are tools, and what a search finds.
import { money } from "@taji/kit/book/rows";
import type { Readiness } from "@taji/kit/connections/readiness";
import { buys, featured, type Sidecar } from "../plugins";

// The shapes are the link sheet's (`ui/src/sheet/Install.tsx`), which the page's code does not import: it holds the vault verbs.
export type Pane = { kind?: string; label: string; readiness?: Readiness };
export type Layer = { id?: string; label: string; readiness?: Readiness };
/** A row of `GET /read/plugins`, as far as the sheet reads it. */
export type Row = {
  id: string;
  name: string;
  version: string;
  source: "installed" | "dev" | "build" | "written";
  publisher?: string;
  /** Opted in to trade live; `null` while the vault is locked. */
  live?: boolean | null;
  enabled: boolean;
  reason: string | null;
  card?: { value?: string } | null;
  ui?: { panes: Pane[]; trades?: boolean } | null;
  /** The panes its window half draws where that half is compiled into the window: Taji's own row's. */
  panes?: { label: string }[];
  layers?: Layer[];
  indicators?: string[];
  products?: { product: string; description: string }[];
  written?: { head: number | null; seated: number | null; hosts: string[] } | null;
  /** Set on a plugin shipped with Taji that runs from boot, waiting for your consent or seated on it. */
  consent?: { digest: string; lines?: string[] } | null;
  /** A compiled-in plugin's switch the next launch reads, where it moved since this one. */
  relaunch?: boolean | null;
  sidecars?: Sidecar[];
  /** The sandbox its process runs in: a process plugin's alone. */
  sandbox?: string | null;
  /** Its routes; one with a `name` is an agent tool. */
  verbs?: { name?: string; description?: string }[];
  /** Its own data budget and what every pull naming it cost, decimal strings. */
  data_budget?: string;
  spent_usd?: string;
  desk_records?: boolean;
  notices?: boolean;
  terms?: string;
  free?: boolean;
  /** Its manifest's `[details]`: plain text in paragraphs split on blank lines, and its screenshots. */
  details?: { text: string; shots: Shot[] } | null;
};
export type Shot = { src: string; caption: string };
/** A row of `GET /read/plugins/index`, as far as the sheet reads it. */
export type Offer = {
  id: string;
  name: string;
  version: string;
  publisher: string;
  /** Its manifest's `about`; `null` without one. */
  description?: string | null;
  /** Its manifest's `[details] text`; `null` without one. */
  details_text?: string | null;
  panes: string[];
  ui?: { panes: Pane[] } | null;
  layers?: Layer[];
  /** What installing it lets it do, word for word as its consent page says. */
  lines?: string[];
  refused: { error: string; reason: string } | null;
  installed: unknown;
};

/** A plugin the sheet opens: `key` the store's `picked`, `eid` its tile's and its row's. */
export type Tool = { key: string; eid: string; id: string; name: string; line: string; off: boolean; shot?: Shot } & ({ row: Row; offer?: undefined } | { offer: Offer; row?: undefined });

export const rowTool = (row: Row, line: string): Tool => ({
  key: `row:${row.id}`,
  eid: `apps.${row.id}`,
  id: row.id,
  name: row.name,
  line,
  off: !row.enabled,
  shot: row.details?.shots[0],
  row,
});
export const offerTool = (offer: Offer): Tool => ({
  key: `offer:${offer.id}`,
  eid: `apps.offer.${offer.id}`,
  id: offer.id,
  name: offer.name,
  line: offer.description ?? "",
  off: false,
  offer,
});

/** The rows with a switch or a place of their own: Taji's own row and a compiled-in provider have neither. */
export const held = (rows: Row[]) => rows.filter((row) => row.source !== "build" || featured(row));

/** The order Discover draws tools in, offers after them all. */
const ORDER: Row["source"][] = ["build", "written", "installed", "dev"];
/** Whether `row` adds a pane or a chart layer; one that is off lists neither, so it counts unless it is a connection's. */
export const adds = (row: Row, connects: ReadonlySet<string>) => (row.ui?.panes.length ?? 0) + (row.layers?.length ?? 0) > 0 || (!row.enabled && !connects.has(row.id));
/** Each held plugin that adds a pane or a layer, then every offer, whose Install is here alone. */
export const toolsOf = (rows: Row[], offers: Offer[], connects: ReadonlySet<string>, lineOf: (row: Row) => string): Tool[] => [
  ...held(rows)
    .filter((row) => adds(row, connects))
    .toSorted((a, b) => ORDER.indexOf(a.source) - ORDER.indexOf(b.source))
    .map((row) => rowTool(row, lineOf(row))),
  ...offers.filter((offer) => offer.installed === null).map(offerTool),
];

export const SOURCE: Record<Row["source"], string> = { build: "Ships with Taji", written: "Written by your agent", dev: "Development", installed: "Installed" };

/** Why a plugin is off where that is not your own switch. */
export const whyOff = (row: Row) => (row.enabled || row.reason === "disabled" ? null : row.reason === "consent" ? "Waits for your consent" : row.reason);

/** What a plugin granted trades may do. */
export const TRADES = "Trades: reads every account, stages orders in your ticket and asks to send them; each send waits for your approval.";
/** Whether Set budget is `row`'s: it may buy data, and the agent did not write it. */
export const budgeted = (row: Row) => row.source !== "written" && buys(row);
export const budgetLine = (row: Row) => `Data budget ${money(row.data_budget)} · ${money(row.spent_usd)} spent`;

/** What a search reads of a row: its name, its line and its section's name. */
export type Found = { id: string; name: string; line: string };
/** Where `query` finds a row, best first: its name's start, its name, its line, its section; null where a word of it is nowhere. */
export function rankOf(query: string, { name, line }: Pick<Found, "name" | "line">, section: string): number | null {
  const [asked, named, lined] = [query.trim().toLowerCase(), name.toLowerCase(), line.toLowerCase()];
  if (named.startsWith(asked)) return 0;
  const heads = section.toLowerCase().split(" ");
  const ranks = asked.split(/\s+/).map((word) => (named.includes(word) ? 1 : lined.includes(word) ? 2 : heads.some((head) => head.startsWith(word)) ? 3 : null));
  return ranks.includes(null) ? null : Math.max(...ranks.map(Number));
}
