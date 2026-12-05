// The fake kernel's items. The scenes name a symbol by its text; the kernel's nodes carry its item (`kind:text`),
// so a scene tree is itemized once, in place, where a node holds a symbol the window gets back and sends again.
// A venue's own rows keep their `symbol` text and carry `item` beside it (a scene sets `item: null` for a venue order whose
// text names no instrument); the Arrow reads' `symbol` column stays text, as the kernel serves it.
import { occOption, spell, type KernelInstrument } from "@taji/kit/chart/instrument";

export const KINDS = ["equity", "index", "future", "option", "crypto", "future_option", "forex", "continuous", "parent", "spread", "series"];

/** The kind a scene's symbol text stands for, as the scene's author means it. */
function kindOf(text: string): string {
  if (/^(buy|sell):/.test(text)) return "spread";
  if (/^[A-Z.]{1,6}\d{6}[CP]\d{8}$/.test(text)) return "option";
  if (text.includes("/")) return "crypto";
  if (text.startsWith("$")) return "index";
  if (text.startsWith("@") || /\.[a-z]\.\d+$/.test(text)) return "continuous";
  if (/^[A-Z0-9]{1,3}[FGHJKMNQUVXZ]\d{2}$/.test(text) && /\d/.test(text)) return "future";
  return "equity";
}

/** `text` as an item: one that already names a kind stays; a section (`###Name`) is no symbol. */
export function itemized(text: string): string {
  if (text.startsWith("###") || KINDS.includes(text.slice(0, Math.max(text.indexOf(":"), 0)))) return text;
  return `${kindOf(text)}:${text}`;
}

/** What the fake kernel says `item` trades as, as `instrument_spec` writes it: an equity, a pair, an option and a dated contract their own; anything else none. */
export function tradesAs(item: string): KernelInstrument | null {
  const at = item.indexOf(":");
  const [kind, text] = [item.slice(0, at), item.slice(at + 1)];
  if (kind === "equity") return { Equity: { symbol: text } };
  if (kind === "crypto") return { Crypto: { pair: text } };
  if (kind === "option") return occOption(text)?.instrument ?? null;
  const dated = kind === "future" ? /^([A-Z0-9]{1,3})([FGHJKMNQUVXZ])(\d{2})$/.exec(text) : null;
  return dated ? { Future: { root: dated[1]!, year: 2000 + Number(dated[3]), month: "FGHJKMNQUVXZ".indexOf(dated[2]!) + 1 } } : null;
}

type Json = Record<string, unknown>;
const isObject = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);
const items = (list: unknown) => (Array.isArray(list) ? list.map((one) => (typeof one === "string" ? itemized(one) : one)) : list);

/** `one[field]` as an item, if it is text. */
function itemize(one: unknown, field = "symbol") {
  if (isObject(one) && typeof one[field] === "string" && one[field]) one[field] = itemized(one[field] as string);
}

/** A `get/search` row's item: its class names the kind, but a future's, which its spelling tells (a roll, a contract; a root is no instrument, so null). */
function searchItem(row: Json): string | null {
  const [symbol, cls] = [String(row.symbol), row.class];
  if (cls === "crypto" || cls === "index" || cls === "option" || cls === "forex") return `${cls}:${symbol}`;
  if (cls === "future") return symbol.startsWith("@") ? `continuous:${symbol}` : /\d/.test(symbol) ? `future:${symbol}` : null;
  return itemized(symbol);
}

/** An instrument as the kernel's JSON writes it, as an item: `{Equity: {symbol}}` → `equity:AAPL`. */
function itemOfInstrument(instrument: unknown): string | null {
  if (!isObject(instrument)) return null;
  const [key] = Object.keys(instrument);
  return key ? `${key.replace(/(?<=[a-z])(?=[A-Z])/g, "_").toLowerCase()}:${spell(instrument as KernelInstrument)}` : null;
}

/** A position, venue order or fill row's `item`, unless the scene set it: the kernel's own on a row of ours or a fill, the symbol text's kind on a venue's. */
function rowItem(row: unknown) {
  if (!isObject(row) || row.item !== undefined) return;
  const kind = (row.intent as { kind?: Record<string, { instrument?: unknown }> } | undefined)?.kind;
  const named = kind ? Object.values(kind)[0]?.instrument : row.instrument;
  row.item = named ? itemOfInstrument(named) : typeof row.symbol === "string" && row.symbol !== "?" ? itemized(row.symbol) : null;
}

/** The OCC root of an option's text: the underlying's item. */
const underlyingOf = (item: string) => `equity:${/^[A-Z.]{1,6}(?=\d{6}[CP]\d{8}$)/.exec(item.slice(item.indexOf(":") + 1))?.[0] ?? ""}`;

/** Every node of `tree` that holds a symbol the window sends back, as an item; run twice it changes nothing. */
export function itemizeTree(tree: Record<string, unknown>): void {
  for (const [path, node] of Object.entries(tree)) {
    if (/\/chart\/\d+\/view$/.test(path) && isObject(node)) {
      itemize(node);
      node.compare = items(node.compare);
      const bars = tree[path.replace(/view$/, "series")];
      const instrument = isObject(bars) && isObject(bars.instrument) ? bars.instrument : isObject(node.instrument) ? node.instrument : null;
      if (instrument && typeof node.symbol === "string") {
        instrument.item = node.symbol;
        if (instrument.class === "option" && node.symbol.startsWith("option:")) instrument.underlying = underlyingOf(node.symbol);
      }
    } else if (path.startsWith("get/search") && isObject(node) && Array.isArray(node.rows)) {
      for (const row of node.rows) if (isObject(row) && typeof row.symbol === "string" && row.item === undefined) row.item = searchItem(row);
    } else if (/^desk\/[^/]+\/layout$/.test(path) && isObject(node) && Array.isArray(node.panes)) node.panes.forEach((pane) => itemize(pane));
    else if (/^desk\/[^/]+\/layouts$/.test(path) && Array.isArray(node)) node.forEach((row) => itemize(row));
    else if (/^desk\/[^/]+\/(watches|symbol_notes)$/.test(path) && Array.isArray(node)) node.forEach((row) => itemize(row));
    else if (/^trading\/[^/]+\/account$/.test(path) && isObject(node) && Array.isArray(node.positions)) node.positions.forEach(rowItem);
    else if (/^trading\/[^/]+\/(orders|fills)(\?|$)/.test(path)) (Array.isArray(node) ? node : isObject(node) && Array.isArray(node.rows) ? node.rows : []).forEach(rowItem);
    else if (/^desk\/[^/]+\/drawings\//.test(path)) itemize(node);
    else if (/^trading\/[^/]+\/(draft|plans\/[^/]+)$/.test(path)) itemize(node);
    else if (/^trading\/[^/]+\/plans$/.test(path) && Array.isArray(node)) node.forEach((plan) => itemize(plan));
    else if (/^desk\/[^/]+\/watchlist$/.test(path) && isObject(node)) {
      if (Array.isArray(node.rows)) node.rows.forEach((row) => itemize(row));
      if (isObject(node.flags)) node.flags = Object.fromEntries(Object.entries(node.flags).map(([symbol, flag]) => [itemized(symbol), flag]));
    }
  }
}
