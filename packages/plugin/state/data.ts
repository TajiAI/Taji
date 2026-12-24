// The window's data reads, and the only place a `get/<product>` path is built (`contract.test.ts`). Every read is a `get`
// on `/ws/market` (`get.ts`): its Arrow decoded here, a product that answers JSON its body as given. Bars and chains
// are decoded below, quotes streamed (`quotes.ts`).
import { rereadWhere, useNode } from "./store";
import { useQueries, useQuery } from "@tanstack/react-query";
import { createContext, useContext, useEffect, useId } from "react";
import { DataType, type Table } from "apache-arrow";
import { decimalNumber, decimalString, num } from "@taji/kit/state/arrow";
import { textOf } from "@taji/kit/state/item";
import { said } from "@taji/kit/trade/refusal";
import { socketGet } from "./get";
import { NO_QUOTE, useStreamedQuote, type Quote } from "./quotes";
import { Refused } from "./wire";
import { summed, type ArrowRow, type RowsBody } from "@taji/kit/state/rows";

/** An answer's `missing` metadata: each symbol not served beside the served ones, with what it alone answers. */
export function missingOf(table: Table): { symbol: string; status: number; error: unknown }[] {
  const json = table.schema.metadata.get("missing");
  return json === undefined ? [] : JSON.parse(json);
}

/** `cut`: whether `table` is a page the kernel stopped at a length the ask did not name. */
type Decode<T> = (table: Table, cut?: boolean) => T;

/** `table` decoded; where it has no row, its first `missing` entry is the refusal, thrown as the JSON one is. */
function decoded<T>(path: string, table: Table, decode: Decode<T>, cut: boolean): T {
  const missing = missingOf(table);
  if (missing.length > 0 && table.numRows === 0) throw new Refused(path, missing[0]!.status, { missing });
  return decode(table, cut);
}

/** `path`'s read on `/ws/market`, keyed by its queries at key 1 (`["data", path]` for bars and chains, `["read", path]` for `useProduct`'s) so the store's `/ws/live` invalidation matches it, as it does `useNode`'s: the socket's `error` frame a `Refused` of its status and body; a `json` frame resolves its body whole. */
function getOnSocket<T>(path: string, decode?: Decode<T>, signal?: AbortSignal): Promise<T> {
  const [route, query = ""] = path.split("?");
  return new Promise((resolve, reject) => {
    const stop = socketGet(route!.slice("get/".length), query, (table, refusal, json, cursor) => {
      try {
        if (refusal) throw new Refused(path, refusal.status, refusal.body);
        resolve(json ? (json.body as T) : decoded(path, table, decode ?? (rowsBodyOf as Decode<T>), cursor != null && !new URLSearchParams(query).has("limit")));
      } catch (error) {
        reject(error);
      }
    });
    signal?.addEventListener("abort", () => (stop(), reject(new DOMException("aborted", "AbortError"))), { once: true });
  });
}

// The pane's pick.

/** The pane a body is drawn in: the product its kind is about (`Pane.source`) and the provider pinned for it, null on Auto.
 *  `tell` hears each pinned read's refusal, null once it has none. */
export type PaneSource = { deskId: string; paneId: number; product: string | null; provider: string | null; tell?: (one: { read: string; refusal: Error | null }) => void };
/** Set over a pane's body by the host; null outside one. */
export const PaneSource = createContext<PaneSource | null>(null);

/** The provider `product`'s reads are pinned to in the pane `at`; null on Auto, for any other product and outside a pane. A plugin's own
 *  product (`<id>.<name>`) is its plugin's alone to serve and `calc` is of no provider, so a pane of `any` leaves both. */
export const pinOn = (at: PaneSource | null, product: string): string | null => (at && (at.product === "any" ? product !== "calc" && !product.includes(".") : at.product === product) ? at.provider : null);

/** `query` with the pin, unless it names a provider of its own. */
const pinned = (query: string, pin: string | null) => (pin === null || new URLSearchParams(query).has("provider") ? query : `${query}${query && "&"}provider=${encodeURIComponent(pin)}`);

/** Puts the pane's pin for `product` on the path of a route that takes `provider=` (`options/payoff`): one naming a
 *  provider keeps it, null stays null. */
export function usePin(product: string): (path: string | null) => string | null {
  const pin = pinOn(useContext(PaneSource), product);
  return (path) => {
    if (path === null) return null;
    const [route, query = ""] = path.split("?");
    const asked = pinned(query, pin);
    return asked === query ? path : `${route}?${asked}`;
  };
}

/** `useNode` at `path` under the pane's pin for `product`, a pinned read's refusal told to the pane. */
export function usePinnedNode<T>(product: string, path: string | null): { data: T | undefined; error: Error | null; pending: boolean } {
  const at = useContext(PaneSource);
  const asked = usePin(product)(path);
  const read = useNode<T>(asked);
  useTold(at, asked === path ? null : read.error);
  return read;
}

/** Tells the pane what refused its pinned read, for the one line it shows (`SourceRefused`). */
export function useTold(at: PaneSource | null, refusal: Error | null): void {
  const read = useId();
  const tell = at?.tell;
  useEffect(() => {
    if (!refusal) return;
    tell?.({ read, refusal });
    return () => tell?.({ read, refusal: null });
  }, [tell, read, refusal]);
}

/** The body a refused read names: its first `missing` entry's error, else its own; null for any other error. */
export const refusalOf = (error: unknown): unknown => (error instanceof Refused ? ((error.body as { missing?: { error: unknown }[] } | null)?.missing?.[0]?.error ?? error.body) : null);

const text = (cell: Uint32Array | null) => (cell === null ? undefined : decimalString(cell));

// Bars.

/** One bar: `t` UTC seconds, `o` `h` `l` `c` prices, `v` volume. */
export type BarRow = { t: number; o: number; h: number; l: number; c: number; v: number };
/** `item` is `kind:text` (`packages/kit/state/item.ts`). */
export type BarsQuery = { item: string; timeframe: string; from: number; to: number };

const barsPath = (q: BarsQuery) => `get/bars?${new URLSearchParams({ symbols: q.item, timeframe: q.timeframe, from: String(q.from), to: String(q.to) })}`;

export function barsFromArrow(table: Table): BarRow[] {
  const [start, open, high, low, close, volume] = ["start_dt", "open", "high", "low", "close", "volume"].map((name) => table.getChild(name)!);
  return Array.from({ length: table.numRows }, (_, i) => ({
    t: (start!.get(i) as number) / 1000,
    o: num(open!.get(i)),
    h: num(high!.get(i)),
    l: num(low!.get(i)),
    c: num(close!.get(i)),
    v: num(volume!.get(i)),
  }));
}

const barsQuery = (q: BarsQuery) => ({ queryKey: ["data", barsPath(q)], queryFn: ({ signal }: { signal: AbortSignal }) => getOnSocket(barsPath(q), barsFromArrow, signal) });

/** `q`'s bars, read once for the query (null reads none). */
export function useBars(q: BarsQuery | null): { data: BarRow[] | undefined; error: Error | null } {
  const answer = useQuery({ ...barsQuery(q ?? { item: "", timeframe: "", from: 0, to: 0 }), enabled: q !== null });
  return { data: answer.data, error: (answer.error as Error | null) ?? null };
}

type BarsAnswer = { data: BarRow[] | undefined; error: Error | null };
/** Module-level so `useQueries` keeps its combined answer, which the query layer shares structurally, between renders. */
const eachAnswer = (answers: { data: BarRow[] | undefined; error: unknown }[]): BarsAnswer[] => answers.map((answer) => ({ data: answer.data, error: (answer.error as Error | null) ?? null }));

/** One answer per query; the array is the same object until an answer changes, so it is fit for a dependency list. */
export function useBarsEach(qs: BarsQuery[]): BarsAnswer[] {
  return useQueries({ queries: qs.map(barsQuery), combine: eachAnswer });
}

// Quotes.

/** The book and last print as the kernel streams them (`quotes.ts`), `NO_QUOTE` before the first row. */
export const useQuote = (item: string, on: boolean): Quote => useStreamedQuote(item, on && item !== "") ?? NO_QUOTE;

// Chains.

/** One contract: decimals as exact text, a figure the provider states none of absent. */
export type ChainRow = {
  contract: string;
  root: string;
  expiry: string;
  strike: string;
  right: "call" | "put";
  listed?: boolean;
  tradable?: boolean;
  multiplier?: string;
  bid?: string;
  ask?: string;
  mid?: string;
  last?: string;
  spot?: string;
  volume?: number;
  open_interest?: number;
  bid_size?: number;
  ask_size?: number;
  last_size?: number;
  iv?: string;
  bid_iv?: string;
  ask_iv?: string;
  delta?: string;
  gamma?: string;
  theta?: string;
  vega?: string;
  rho?: string;
  theo?: string;
  std_dev?: string;
  /** The vendor's where it states one, else strike ± `mid` (named in `computed`). */
  breakeven?: string;
  p_itm?: string;
  p_otm?: string;
  p_be?: string;
  p_itm_iv?: string;
  p_otm_iv?: string;
  p_be_iv?: string;
  /** The chance a short position profits, `1 - p_be_iv`. */
  p_be_short_iv?: string;
  /** The kernel's figures off the row and the snapshot's spot (percents already ×100), absent where an input is. */
  intrinsic?: string;
  time_value?: string;
  to_breakeven_pct?: string;
  distance?: string;
  distance_pct?: string;
  spread_pct?: string;
  bid_yield_pct?: string;
  ask_yield_pct?: string;
  bid_yield_ann_pct?: string;
  ask_yield_ann_pct?: string;
  iv_spread?: string;
  facts?: object;
  computed?: string[];
};
/** `atm_strike` the strike nearest the spot, the lower on a tie; absent with no spot. */
export type Expiry = { expiry: string; root: string; dte: number; atm_strike?: string };
/** `spot` the underlying, `null` where the provider states none; `feed` the provider's feed that quoted it (`delayed`
 *  late, as Yahoo's); `provider` who served it; `delay_s` how many seconds late a delayed feed runs, the kernel's, `null`
 *  where it states none; `snapshot` when the rows stood (`snapshot_dt`), UTC ms, `null` with no row. */
export type ChainBody = { spot: number | null; expiries: Expiry[]; rows: ChainRow[]; feed?: "opra" | "indicative" | "delayed" | null; provider?: string | null; delay_s?: number | null; snapshot: number | null };
/** The words `get/chains` takes beyond `symbols`, in the order they are spelled. */
export const CHAIN_WORDS = ["dte_from", "dte_to", "expiry", "root", "expiry_from", "expiry_to", "period", "strikes", "strike_min", "strike_max", "strike_pct", "strike_sd", "spread_pct", "provider"] as const;
/** What `get/chains` takes beyond `symbols`. */
export type ChainQuery = Partial<Record<(typeof CHAIN_WORDS)[number], string | number>>;

const DECIMALS = ["multiplier", "bid", "ask", "mid", "last", "spot", "iv", "bid_iv", "ask_iv", "delta", "gamma", "theta", "vega", "rho", "theo", "std_dev", "breakeven", "p_itm", "p_otm", "p_be", "p_itm_iv", "p_otm_iv", "p_be_iv", "p_be_short_iv", "intrinsic", "time_value", "to_breakeven_pct", "distance", "distance_pct", "spread_pct", "bid_yield_pct", "ask_yield_pct", "bid_yield_ann_pct", "ask_yield_ann_pct", "iv_spread"] as const;
const SIZES = ["volume", "open_interest", "bid_size", "ask_size", "last_size"] as const;

/** `row` without its absent fields. */
const present = (row: Record<string, unknown>) => Object.fromEntries(Object.entries(row).filter(([, value]) => value !== undefined)) as ChainRow;
const feedOf = (feed: string | undefined) => (feed === "opra" || feed === "indicative" || feed === "delayed" ? feed : null);

/** `underlying`'s entry in each chains metadata key, a JSON object keyed by underlying; absent where unknown. */
export function chainMeta(meta: Map<string, string>, underlying: string): Omit<ChainBody, "rows" | "snapshot"> {
  const of = <T>(key: string): T | undefined => {
    const json = meta.get(key);
    return json === undefined ? undefined : (JSON.parse(json) as Record<string, T>)[underlying];
  };
  const spot = of<string>("spot");
  const expiries = (of<Expiry[]>("expiries") ?? []).map(({ expiry, root, dte, atm_strike }) => ({ expiry, root, dte, ...(atm_strike === undefined ? {} : { atm_strike }) }));
  return { spot: decimalNumber(spot), expiries, feed: feedOf(of<string>("feed")), provider: of<string>("provider") ?? null, delay_s: of<number>("delay_s") ?? null };
}

/** A chain row's `Facts` members but `multiplier` (a column of the row's own) and `expiry` (the row's), by their columns. */
const FACTS = ["ticks", "spread_ticks", "last_trade_at", "first_notice", "settlement", "style", "expiry_type", "qty_step", "min_qty"] as const;

export function chainFromArrow(table: Table, underlying: string): ChainBody {
  const column = (name: string) => table.getChild(name);
  const rows = Array.from({ length: table.numRows }, (_, i) => {
    const at = (name: string) => column(name)?.get(i) ?? null;
    const facts = Object.fromEntries(
      FACTS.flatMap((name) => {
        const value = cellOf(column(name)!.type, at(name));
        return value === null ? [] : [[name, name === "last_trade_at" ? new Date((value as number) * 1000).toISOString() : value]];
      }),
    );
    const tradable = at("tradable") as boolean | null;
    return present({
      contract: at("contract"),
      root: at("root"),
      expiry: new Date(at("expiry") as number).toISOString().slice(0, 10),
      strike: decimalString(at("strike")),
      right: at("right"),
      listed: at("listed"),
      tradable: tradable ?? undefined,
      ...Object.fromEntries(DECIMALS.map((name) => [name, text(at(name))])),
      ...Object.fromEntries(SIZES.map((name) => [name, at(name) === null ? undefined : num(at(name))])),
      facts: Object.keys(facts).length === 0 ? undefined : facts,
      computed: [...((at("computed") as { toArray(): string[] } | null)?.toArray() ?? [])],
    });
  });
  const snapshot = table.numRows === 0 ? null : (column("snapshot_dt")!.get(0) as number);
  return { ...chainMeta(table.schema.metadata, underlying), rows, snapshot };
}

const chainPath = (underlying: string, q: ChainQuery) =>
  `get/chains?symbols=${encodeURIComponent(underlying)}${CHAIN_WORDS.filter((word) => q[word] !== undefined).map((word) => `&${word}=${encodeURIComponent(String(q[word]))}`).join("")}`;

type ChainRead = { data: ChainBody | undefined; refusal: unknown | null; error: Error | null };
const chainQuery = (underlying: string | null, q?: ChainQuery) => {
  const path = underlying === null ? "" : chainPath(underlying, q ?? {});
  return { queryKey: ["data", path], queryFn: ({ signal }: { signal: AbortSignal }) => getOnSocket(path, (table) => chainFromArrow(table, underlying!), signal), enabled: underlying !== null };
};
const chainRead = (answer: { data: ChainBody | undefined; error: unknown }): ChainRead => {
  const error = (answer.error as Error | null) ?? null;
  return { data: answer.data, refusal: refusalOf(error), error };
};
/** `q` with the pin, unless it names a provider of its own. */
const pinnedChain = (q: ChainQuery | undefined, pin: string | null): ChainQuery | undefined => (pin === null || q?.provider !== undefined ? q : { ...q, provider: pin });

/** The chain of `underlying`, an item (`index:SPX`); `refusal` the body a refused read names (its `missing` entry's error), for `refusalLine`. */
export function useChain(underlying: string | null, q?: ChainQuery): ChainRead {
  const at = useContext(PaneSource);
  const asked = pinnedChain(q, pinOn(at, "chains"));
  const read = chainRead(useQuery(chainQuery(underlying, asked)));
  useTold(at, asked === q ? null : read.error);
  return read;
}

/** One read of `underlying`'s chain per ask (an expiry's), each answering on its own. */
export function useChainEach(underlying: string | null, qs: ChainQuery[]): ChainRead[] {
  const at = useContext(PaneSource);
  const asked = qs.map((q) => pinnedChain(q, pinOn(at, "chains")));
  const reads = useQueries({ queries: asked.map((q) => chainQuery(underlying, q)) }).map(chainRead);
  useTold(at, reads.find((read, i) => read.error && asked[i] !== qs[i])?.error ?? null);
  return reads;
}

/** Every chain read of `underlying` held asked again: no frame makes a chain stale, so its refresh is asked. */
export function rereadChain(underlying: string): Promise<void> {
  const path = chainPath(underlying, {});
  return rereadWhere((read) => read === path || read.startsWith(`${path}&`));
}

// Reference products.

/** A reference cell as the window reads it: a Decimal128 its exact text, a Date32 `YYYY-MM-DD`, a Timestamp UTC seconds, an
 *  Int64 a number (UTC seconds, a count, a year), a list its items, a struct an object of its fields; null stays null. */
function cellOf(type: DataType, value: unknown): unknown {
  if (value === null || value === undefined) return null;
  if (DataType.isDecimal(type)) return decimalString(value as Uint32Array);
  if (DataType.isDate(type)) return new Date(value as number).toISOString().slice(0, 10);
  // apache-arrow reads a Timestamp of any unit as epoch ms.
  if (DataType.isTimestamp(type)) return (value as number) / 1000;
  if (DataType.isInt(type)) return Number(value);
  if (DataType.isList(type)) return [...(value as Iterable<unknown>)].map((item) => cellOf(type.children[0]!.type, item));
  if (DataType.isStruct(type)) return Object.fromEntries(type.children.map((field) => [field.name, cellOf(field.type, (value as Record<string, unknown>)[field.name])]));
  if (typeof value === "bigint") return Number(value);
  return value;
}

/** Every row of an answer, each column by name (`cellOf`), in the kernel's order. */
export function rowsFromArrow<T = Record<string, unknown>>(table: Table): T[] {
  const columns = table.schema.fields.map((field) => ({ field, column: table.getChild(field.name)! }));
  return Array.from({ length: table.numRows }, (_, i) => Object.fromEntries(columns.map(({ field, column }) => [field.name, cellOf(field.type, column.get(i))])) as T);
}

/** `get/search`'s row: under All the kernel names each row's `class` and `provider`, a held row's provider `store`. */
export type SearchRow = {
  symbol: string;
  knowable_utc: number;
  provider: string | null;
  name: string | null;
  class: string | null;
  kind: string | null;
  exchange: string | null;
  active: boolean | null;
  underlying: string | null;
  expiry_date: string | null;
};

// Row products.

/** The products whose Arrow rows the window reads as plain rows: ticks, the book, a symbol's status, news, corporate actions, earnings, movers, SEC filings, IPOs, insider trades, executive pay, 13F holdings, 13D/13G stakes, an index's constituents, analysts' estimates and rating changes, earnings calls, and `calc`, sums alone. */
export type RowProduct = "calc" | "trades" | "depth" | "status" | "news" | "corporate_actions" | "earnings" | "screener" | "economic" | "filings" | "filing_sections" | "ipos" | "insider_trades" | "executive_comp" | "holdings" | "ownership_stakes" | "constituents" | "estimates" | "ratings" | "transcripts";
/** `provider` (a live read's word, or a page's by-symbol JSON), falling back to `source`, read as that one word
 *  where every symbol shares it, else its text. */
function providerOf(meta: Map<string, string>): string | null {
  const raw = meta.get("provider") ?? meta.get("source");
  if (raw === undefined) return null;
  try {
    const words = new Set(Object.values(JSON.parse(raw) as Record<string, unknown>).flat());
    if (words.size !== 1) return raw;
    const [only] = words;
    return typeof only === "string" ? only : null;
  } catch {
    return raw;
  }
}

/** The symbols asked that no row is of: a row names its item, or the item's text alone. */
function rowless(table: Table, rows: ArrowRow[]): NonNullable<RowsBody["missing"]> {
  const held = new Set(rows.map((row) => row.symbol));
  return missingOf(table).flatMap(({ symbol, error }) => (held.has(symbol) || held.has(textOf(symbol)) ? [] : [{ symbol, reason: said(error) }]));
}

/** What each column's field states of it: its unit, its meaning, that it is a decimal and a sum's formula. */
const factsOf = (table: Table): NonNullable<RowsBody["fields"]> =>
  Object.fromEntries(
    table.schema.fields.flatMap(({ name, type, metadata }) => {
      const [unit, doc, decimal, calc] = [metadata.get("unit"), metadata.get("doc"), DataType.isDecimal(type), metadata.get("calc")];
      return unit || doc || decimal || calc ? [[name, { ...(unit && { unit }), ...(doc && { doc }), ...(decimal && { decimal }), ...(calc && { calc }) }]] : [];
    }),
  );

/** A row product's answer: `rowsFromArrow`'s rows and the metadata beside them. */
export function rowsBodyOf(table: Table, cut = false): RowsBody {
  const rows = rowsFromArrow<ArrowRow>(table);
  const meta = table.schema.metadata;
  const providers = meta.get("providers");
  const summary = meta.get("summary");
  const computedBy = meta.get("computed_by");
  const model = meta.get("model");
  const missing = rowless(table, rows);
  const fields = factsOf(table);
  const [feed, delay_s, follows] = [meta.get("feed"), meta.get("delay_s"), meta.get("follows")];
  return { rows, provider: providerOf(meta), lapsed: meta.get("lapsed") ?? null, lost: Number(meta.get("lost") ?? 0), ...(computedBy === undefined ? {} : { computed_by: JSON.parse(computedBy) as { plugin: string; version: string } }), ...(model === undefined ? {} : { model }), ...(providers === undefined ? {} : { providers: JSON.parse(providers) as string[] }), ...(summary === undefined ? {} : { summary: JSON.parse(summary) }), ...(missing.length === 0 ? {} : { missing }), ...(Object.keys(fields).length === 0 ? {} : { fields }), ...(follows === undefined ? {} : { follows: JSON.parse(follows) as string[] }), ...(feed === undefined ? {} : { feed: JSON.parse(feed) as Record<string, string> }), ...(delay_s === undefined ? {} : { delay_s: JSON.parse(delay_s) as Record<string, number> }), ...(cut && { cut: rows.length }) };
}

/** An answer's `{rows}` alone, or its whole `RowsBody` where a sum is among them or it was cut, which its reader says. */
function bareOf(table: Table, cut?: boolean): { rows: ArrowRow[] } {
  const body = rowsBodyOf(table, cut);
  return summed(body) || cut ? body : { rows: body.rows };
}

/** The products that answer Arrow through `useProduct`, each as its readers take it: `bareOf`, details its one row
 *  (null where the answer holds none) or, of several symbols or with a sum, its `RowsBody`, a row product its `RowsBody`. */
const DECODERS: Partial<Record<Product, Decode<unknown>>> = {
  search: bareOf,
  instrument: bareOf,
  fundamentals: bareOf,
  details: (table, cut) => {
    const body = rowsBodyOf(table, cut);
    if (summed(body) || body.rows.length + (body.missing?.length ?? 0) > 1) return body;
    const [row] = body.rows;
    return row ? { ...row, fields: body.fields ?? {} } : null;
  },
  calc: rowsBodyOf,
  trades: rowsBodyOf,
  depth: rowsBodyOf,
  status: rowsBodyOf,
  news: rowsBodyOf,
  corporate_actions: rowsBodyOf,
  earnings: rowsBodyOf,
  screener: rowsBodyOf,
  economic: rowsBodyOf,
  filings: rowsBodyOf,
  filing_sections: rowsBodyOf,
  ipos: rowsBodyOf,
  insider_trades: rowsBodyOf,
  executive_comp: rowsBodyOf,
  holdings: rowsBodyOf,
  ownership_stakes: rowsBodyOf,
  constituents: rowsBodyOf,
  estimates: rowsBodyOf,
  ratings: rowsBodyOf,
  transcripts: rowsBodyOf,
};

// Every other product.

/** A plugin's own product (`<plugin>.<name>`). */
export type OwnProduct = `${string}.${string}`;

/** Every product but bars, quotes and chains, plus a plugin's own `<plugin>.<name>`. */
export type Product =
  | "calc"
  | "trades"
  | "depth"
  | "corporate_actions"
  | "news"
  | "screener"
  | "fundamentals"
  | "earnings"
  | "search"
  | "statistics"
  | "imbalance"
  | "status"
  | "instrument"
  | "details"
  | "economic"
  | "filings"
  | "filing_sections"
  | "ipos"
  | "insider_trades"
  | "executive_comp"
  | "holdings"
  | "ownership_stakes"
  | "constituents"
  | "estimates"
  | "ratings"
  | "transcripts"
  | OwnProduct;

/** `query` is the URL query without its `?`. */
const productPath = (product: Product, query: string) => `get/${product}${query ? `?${query}` : ""}`;

/** `product`'s answer at `path`: its Arrow decoded where `DECODERS` names it, else the JSON body the kernel answers. */
function answerOf(product: Product, path: string, signal?: AbortSignal): Promise<unknown> {
  return getOnSocket(path, DECODERS[product], signal);
}

/** `product`'s query, keyed as `useNode` keys a read, so a `/ws/live` frame on its path rereads it. */
const productQuery = (product: Product, query: string) => {
  const path = productPath(product, query);
  return { queryKey: ["read", path], queryFn: ({ signal }: { signal: AbortSignal }) => answerOf(product, path, signal) };
};

/** `product`'s answer to `query` (null reads none): the decoded Arrow, else the JSON; `at` when the client took the
 *  answer or refusal now held (ms), 0 before one; `reread` asks it again. */
export function useProduct<T>(product: Product, query: string | null): { data: T | undefined; error: Error | null; pending: boolean; at: number; reread: () => void } {
  const at = useContext(PaneSource);
  const asked = pinned(query ?? "", pinOn(at, product));
  const answer = useQuery({ ...productQuery(product, asked), enabled: query !== null });
  useTold(at, query === null || asked === query ? null : answer.error);
  return { data: answer.data as T | undefined, error: (answer.error as Error | null) ?? null, pending: query !== null && answer.isPending, at: Math.max(answer.dataUpdatedAt, answer.errorUpdatedAt), reread: () => void answer.refetch() };
}

/** Every `search` read held asked again: what a shut vault refused answers once it opens. */
export const rereadSearches = (): Promise<void> => rereadWhere((path) => path.startsWith(productPath("search", "")));

/** `useProduct` over several asks at once, each answered in its own place; `enabled: false` skips one. */
export function useProductEach<T>(asks: { product: Product; query: string; enabled?: boolean }[]): { data: T | undefined; error: Error | null }[] {
  const at = useContext(PaneSource);
  const asked = asks.map(({ product, query }) => pinned(query, pinOn(at, product)));
  const answers = useQueries({ queries: asks.map(({ product, enabled = true }, i) => ({ ...productQuery(product, asked[i]!), enabled })) }).map((answer) => ({ data: answer.data as T | undefined, error: (answer.error as Error | null) ?? null }));
  useTold(at, answers.find((answer, i) => answer.error && asked[i] !== asks[i]!.query)?.error ?? null);
  return answers;
}

/** Every unpinned read of `product` held asked again: a ranking just changed answers it anew, and no frame says so. */
export function rereadRanked(product: string): Promise<void> {
  return rereadWhere((read) => read.startsWith(`get/${product}?`) && !new URLSearchParams(read.slice(read.indexOf("?"))).has("provider"));
}

/** One read outside React; throws `Refused`. */
export function getProduct<T>(product: Product, query: string, signal?: AbortSignal): Promise<T> {
  return answerOf(product, productPath(product, query), signal) as Promise<T>;
}

/** `product`'s rows for `query` (null reads none): `useProduct` typed to a row product's body. */
export function useRows(product: RowProduct, query: string | null): { data: RowsBody | undefined; error: Error | null; pending: boolean; at: number; reread: () => void } {
  return useProduct<RowsBody>(product, query);
}

/** `useRows` over several asks at once. */
export function useRowsEach(asks: { product: RowProduct; query: string }[]): { data: RowsBody | undefined; error: Error | null }[] {
  return useProductEach<RowsBody>(asks);
}

/** One rows read outside React (a polled hotlist); throws `Refused`. */
export function getRows(product: RowProduct, query: string, signal?: AbortSignal): Promise<RowsBody> {
  return getProduct<RowsBody>(product, query, signal);
}
