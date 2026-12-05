import { expect, test } from "bun:test";
import { fileName, formatList, INVALID, listName, MAX_BYTES, parseList, TOO_BIG, TOO_MANY, uploadLine, type Listing } from "@taji/kit/desk/listfile";

/** The kernel's exact listings as `get/search?exact=1` answers them: SPX both an index and (here) a NYSE equity. */
const LISTED: Record<string, Listing[]> = {
  AAPL: [{ item: "equity:AAPL", mic: "XNAS", class: "equity" }],
  F: [{ item: "equity:F", mic: "XNYS", class: "equity" }],
  GE: [{ item: "equity:GE", mic: "XNYS", class: "equity" }],
  MSFT: [{ item: "equity:MSFT", mic: "XNAS", class: "equity" }],
  SPY: [{ item: "equity:SPY", mic: "ARCX", class: "equity" }],
  QQQ: [{ item: "equity:QQQ", mic: "XNAS", class: "equity" }],
  NDX: [{ item: "index:$NDX", mic: null, class: "index" }],
  SPX: [
    { item: "index:$SPX", mic: null, class: "index" },
    { item: "equity:SPX", mic: "XNYS", class: "equity" },
  ],
};
const asked: string[] = [];
const lookup = async (ticker: string) => {
  asked.push(ticker);
  if (ticker === "DOWN") throw new Error("read get/search: 503");
  return LISTED[ticker] ?? (/^S\d+$/.test(ticker) ? [{ item: `equity:${ticker}`, mic: "XNAS", class: "equity" }] : []);
};
const read = (text: string, bytes = text.length) => parseList(text, bytes, lookup);

test("The export imports: sections kept, each ticker the kernel's listing, the text upper-cased", async () => {
  expect(await read("###Section A,NASDAQ:AAPL,NYSE:F,###Section B,AAPL", 60)).toEqual({
    items: ["###SECTION A", "equity:AAPL", "equity:F", "###SECTION B"],
    skipped: [],
  });
});

test("a stock exchange or index source names no kind: the listing does, the prefix picking among several", async () => {
  expect(await read("NASDAQ:NDX,NASDAQ:AAPL,TVC:SPX,NYSE:SPX")).toEqual({
    items: ["index:$NDX", "equity:AAPL", "index:$SPX", "equity:SPX"],
    skipped: [],
  });
  expect(await read("SPX,AAPL,ZZZZQ,TVC:ZZZZQ,DOWN")).toEqual({
    items: ["equity:AAPL"],
    skipped: [
      "SPX: listed as index:$SPX and equity:SPX; name the one",
      "ZZZZQ: no listing found; name it, as equity:ZZZZQ",
      "TVC:ZZZZQ: no listing found; name it, as index:ZZZZQ",
      "DOWN: read get/search: 503",
    ],
  });
});

test("a continuous, crypto or forex prefix names the kind, asking no listing", async () => {
  asked.length = 0;
  expect(await read("CME_MINI:ES1!,BINANCE:BTCUSDT,COINBASE:ETHUSD,FX:EURUSD")).toEqual({
    items: ["continuous:ES1!", "crypto:BTC/USDT", "crypto:ETH/USD", "forex:EUR/USD"],
    skipped: [],
  });
  expect(await read("OANDA:EURUSD,FX:EUR,KRAKEN:USD,KRAKEN:XBTGBP,AAPL")).toEqual({
    items: ["forex:EUR/USD", "equity:AAPL"],
    skipped: [
      "FX:EUR: not a six-letter pair; name it, as forex:<AAA>/<BBB>",
      "KRAKEN:USD: no quote currency found; name it, as crypto:<BASE>/<QUOTE>",
      "KRAKEN:XBTGBP: no quote currency found; name it, as crypto:<BASE>/<QUOTE>",
    ],
  });
  expect(asked).toEqual(["AAPL"]);
});

test("an unknown prefix is skipped with its reason, never guessed; a file of only skipped rows is invalid", async () => {
  expect(await read("XETR:SAP,AAPL", 13)).toEqual({
    items: ["equity:AAPL"],
    skipped: ["XETR:SAP: the prefix XETR has no Taji kind; name it, as equity:SAP"],
  });
  expect(await read("XETR:SAP", 8)).toEqual({ refused: INVALID });
});

test("a Taji item keeps its kind, whatever the case it was written in", async () => {
  expect(await read("crypto:btc/usd,Index:$SPX,NASDAQ:", 40)).toEqual({ items: ["crypto:BTC/USD", "index:$SPX"], skipped: [] });
});

test("tabs, CR, LF and commas split; empties and repeats drop, a ticker asked once", async () => {
  asked.length = 0;
  expect(await read("msft\r\n\tge,,F\nMSFT\n", 20)).toEqual({ items: ["equity:MSFT", "equity:GE", "equity:F"], skipped: [] });
  expect(asked).toEqual(["MSFT", "GE", "F"]);
});

test("the refusals: over 250 KB, over 1000 items, control characters, separators only", async () => {
  expect(await read("AAPL", MAX_BYTES + 1)).toEqual({ refused: TOO_BIG });
  expect(await read("AAPL", MAX_BYTES)).toEqual({ items: ["equity:AAPL"], skipped: [] });
  const many = Array.from({ length: 1001 }, (_, i) => `S${i}`).join(",");
  asked.length = 0;
  expect(await read(many)).toEqual({ refused: TOO_MANY });
  expect(asked).toEqual([]);
  const most = await read(many.slice(0, many.lastIndexOf(",")), 1);
  expect("items" in most && most.items.length).toBe(1000);
  expect(await read("AAPL\u0001", 5)).toEqual({ refused: INVALID });
  expect(await read(",\n\t,", 4)).toEqual({ refused: INVALID });
});

test("a list's rows round-trip through its file", async () => {
  const rows = [{ symbol: "###INDICES" }, { symbol: "equity:SPY" }, { symbol: "equity:QQQ" }, { symbol: "index:$NDX" }, { symbol: "###CRYPTO" }, { symbol: "crypto:BTC/USD" }];
  const text = formatList(rows);
  expect(text).toBe("###INDICES,SPY,QQQ,index:$NDX,###CRYPTO,crypto:BTC/USD");
  expect(await read(text)).toEqual({ items: rows.map((row) => row.symbol), skipped: [] });
});

test("a spread row's commas round-trip in quotes, whatever the case it was written in", async () => {
  const spread = "spread:buy:1:AAPL260116C00200000,sell:1:AAPL260116C00210000";
  const rows = [{ symbol: "equity:SPY" }, { symbol: spread }, { symbol: "crypto:BTC/USD" }];
  const text = formatList(rows);
  expect(text).toBe(`SPY,"${spread}",crypto:BTC/USD`);
  expect(await read(text)).toEqual({ items: ["equity:SPY", spread.toUpperCase().replace(/^SPREAD/, "spread"), "crypto:BTC/USD"], skipped: [] });
});

test("the file names: the list's name, the extension stripped on import", () => {
  expect(fileName("Ready")).toBe("Ready.txt");
  expect(fileName(" ")).toBe("watchlist.txt");
  expect(listName("Tech picks.txt")).toBe("Tech picks");
  expect(listName("a.b.txt")).toBe("a.b");
});

test("an upload's line caps its refusals and says where a failed run stopped", () => {
  expect(uploadLine([])).toBeNull();
  expect(uploadLine(["A: x", "B: x", "C: x", "D: x", "E: x"])).toBe("A: x; B: x; C: x; and 2 more");
  expect(uploadLine(["A: x"], { landed: 4, of: 10, why: "Failed to fetch" })).toBe("Upload stopped after 4 of 10 rows: Failed to fetch. A: x");
  expect(uploadLine([], { landed: 0, of: 3, why: "down" })).toBe("Upload stopped after 0 of 3 rows: down");
});
