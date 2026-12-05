// The watchlist file (`.txt`): items joined by commas on
// one line (a spread's own commas in double quotes), `###<title>` a section. A Taji item (`crypto:BTC/USD`) is read as written, so a file
// Taji wrote reads back as it was. An `EXCHANGE:SYMBOL` item names its kind by the prefix only where the prefix fixes it (`NN!` a
// continuous future, a crypto or forex venue); a bare, stock-exchange or index-source ticker is what the kernel's listings say it is
// (`get/search?exact=1`), as an import resolves against the symbol database. A row whose kind cannot be named is skipped with a reason.
import { itemOf, textOf } from "../state/item";

export const MAX_BYTES = 250 * 1024;
export const MAX_ITEMS = 1000;

/** A refusal: the warning's title and its line. */
export type Refusal = { title: string; text: string };

export const TOO_BIG: Refusal = { title: "File too large", text: "A watchlist file can be at most 250 KB." };
export const TOO_MANY: Refusal = {
  title: "Too many items",
  text: "A watchlist holds at most 1000 symbols and sections.",
};
const KINDS = new Set(["equity", "index", "future", "option", "crypto", "future_option", "forex", "continuous", "parent", "spread", "series"]);

export const INVALID: Refusal = {
  title: "Unreadable file",
  text: 'The file is not a list of symbols separated by commas, such as "NASDAQ:AAPL,MSFT,crypto:BTC/USD".',
};

// Any control character but the tab, CR and LF the items are split on.
const CONTROL = /[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/;

/** The listing an exchange prefix picks where a ticker lists as several kinds: a stock exchange's MIC, an index source's index. */
const PREFERS: Record<string, string> = {
  NASDAQ: "XNAS",
  NYSE: "XNYS",
  AMEX: "XASE",
  ARCA: "ARCX",
  NYSEARCA: "ARCX",
  BATS: "BATS",
  OTC: "OTCM",
  TVC: "index",
  SP: "index",
  DJ: "index",
  CBOE: "index",
};
const CRYPTO_VENUES = new Set(["BINANCE", "COINBASE", "KRAKEN", "BITSTAMP", "BYBIT", "OKX", "GEMINI", "BITFINEX", "CRYPTO"]);
const FOREX_VENUES = new Set(["FX", "FX_IDC", "OANDA", "FOREXCOM"]);
const QUOTES = ["USDT", "USDC", "USD", "EUR", "BTC", "ETH"];

/** A `get/search?exact=1` row: the kernel's item, its exchange's MIC and its class. */
export type Listing = { item?: string | null; mic?: string | null; class?: string | null };
/** The kernel's listings whose symbol is exactly `ticker`. */
export type Lookup = (ticker: string) => Promise<Listing[]>;

/** How many lookups an upload has in flight at once. */
const LOOKUPS = 8;

/** A token the kernel's listings resolve: the exchange prefix (`""` bare) and ticker. */
type Find = { find: string; prefix: string; ticker: string };

/** A file's token as a row: a section, a Taji item as written, an `EXCHANGE:SYMBOL` named by its prefix or left to the listings, or why it is skipped. */
function itemOfToken(one: string): string | Find | { skip: string } {
  if (one.startsWith("###")) return one;
  one = one.replace(/^"(.*)"$/, "$1");
  const kind = one.slice(0, Math.max(one.indexOf(":"), 0)).toLowerCase();
  if (KINDS.has(kind)) return `${kind}:${one.slice(kind.length + 1)}`;
  const colon = one.lastIndexOf(":");
  const prefix = colon < 0 ? "" : one.slice(0, colon);
  const ticker = one.slice(colon + 1);
  if (ticker === "") return "";
  if (/\d+!$/.test(ticker)) return itemOf("continuous", ticker);
  if (prefix === "" || prefix in PREFERS) return { find: one, prefix, ticker };
  if (CRYPTO_VENUES.has(prefix)) {
    const quote = QUOTES.filter((q) => ticker.length > q.length && ticker.endsWith(q)).sort((a, b) => b.length - a.length)[0];
    return quote
      ? itemOf("crypto", `${ticker.slice(0, -quote.length)}/${quote}`)
      : { skip: `${one}: no quote currency found; name it, as crypto:<BASE>/<QUOTE>` };
  }
  if (FOREX_VENUES.has(prefix)) {
    return /^[A-Z]{6}$/.test(ticker)
      ? itemOf("forex", `${ticker.slice(0, 3)}/${ticker.slice(3)}`)
      : { skip: `${one}: not a six-letter pair; name it, as forex:<AAA>/<BBB>` };
  }
  return { skip: `${one}: the prefix ${prefix} has no Taji kind; name it, as equity:${ticker}` };
}

/** `find`'s item off its listings: the one listed, else the one its prefix prefers; else why it is skipped. */
function resolved({ find, prefix, ticker }: Find, listed: Listing[]): string | { skip: string } {
  const items = [...new Map(listed.filter((one) => one.item).map((one) => [one.item!, one])).values()];
  const preferred = items.length > 1 ? items.filter((one) => one.mic === PREFERS[prefix] || one.class === PREFERS[prefix]) : items;
  if (preferred.length === 1) return preferred[0]!.item!;
  if (items.length === 0) return { skip: `${find}: no listing found; name it, as ${PREFERS[prefix] === "index" ? "index" : "equity"}:${ticker}` };
  return { skip: `${find}: listed as ${items.map((one) => one.item).join(" and ")}; name the one` };
}

/** Each ticker's listings, `LOOKUPS` at a time, each ticker asked once; a refused lookup is its reason. */
async function listingsOf(tickers: string[], lookup: Lookup): Promise<Map<string, Listing[] | string>> {
  const found = new Map<string, Listing[] | string>();
  const queue = [...new Set(tickers)];
  const worker = async () => {
    for (let ticker = queue.shift(); ticker !== undefined; ticker = queue.shift()) {
      found.set(ticker, await lookup(ticker).catch((error: Error) => error.message));
    }
  };
  await Promise.all(Array.from({ length: LOOKUPS }, worker));
  return found;
}

/** The rows a file of `bytes` holding `text` adds, each once in its order, and the rows skipped with why; or the refusal it gets. */
export async function parseList(text: string, bytes: number, lookup: Lookup): Promise<{ items: string[]; skipped: string[] } | { refused: Refusal }> {
  if (bytes > MAX_BYTES) return { refused: TOO_BIG };
  if (CONTROL.test(text)) return { refused: INVALID };
  const tokens =
    text
      .toUpperCase()
      .match(/"[^"]*"|[^\t\r\n,]+/g)
      ?.map((one) => one.trim())
      .filter(Boolean)
      .map(itemOfToken) ?? [];
  const rows = tokens.filter((one) => one !== "" && one !== "###" && !(typeof one === "object" && "skip" in one));
  if (rows.length === 0) return { refused: INVALID };
  if (rows.length > MAX_ITEMS) return { refused: TOO_MANY };
  const finds = tokens.filter((one): one is Find => typeof one === "object" && "find" in one);
  const listings = await listingsOf(
    finds.map((one) => one.ticker),
    lookup,
  );
  const named = tokens.map((one) => {
    if (typeof one !== "object" || !("find" in one)) return one;
    const listed = listings.get(one.ticker)!;
    return typeof listed === "string" ? { skip: `${one.find}: ${listed}` } : resolved(one, listed);
  });
  const skipped = named.flatMap((one) => (typeof one === "object" ? [one.skip] : []));
  const items = named.filter((one): one is string => typeof one === "string" && one !== "" && one !== "###");
  return { items: [...new Set(items)], skipped };
}

/** A list's rows (items, `###` sections) as its file's text. */
export const formatList = (rows: { symbol: string }[]): string =>
  rows
    .map(({ symbol }) => (symbol.startsWith("equity:") ? textOf(symbol) : symbol.includes(",") ? `"${symbol}"` : symbol))
    .join(",");

/** The list a file named `file` makes: its name less the extension, within the kernel's 128 characters. */
export const listName = (file: string): string => file.replace(/\.[^.]*$/, "").trim().slice(0, 128) || "Watchlist";

/** The file a list named `name` downloads. */
export const fileName = (name: string): string => `${name.trim() || "watchlist"}.txt`;

/** An upload's said-line: the first few refused items, then how many more; a failed run says how many rows landed. */
export function uploadLine(skipped: string[], failed?: { landed: number; of: number; why: string }): string | null {
  const SHOWN = 3;
  const refused = skipped.length
    ? skipped.slice(0, SHOWN).join("; ") + (skipped.length > SHOWN ? `; and ${skipped.length - SHOWN} more` : "")
    : null;
  if (!failed) return refused;
  const stopped = `Upload stopped after ${failed.landed} of ${failed.of} rows: ${failed.why}`;
  return refused ? `${stopped}. ${refused}` : stopped;
}

/** Saves `text` as `name` through the browser's download. */
export function download(name: string, text: string): void {
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
  const link = Object.assign(document.createElement("a"), { href: url, download: name });
  link.click();
  setTimeout(() => URL.revokeObjectURL(url));
}
