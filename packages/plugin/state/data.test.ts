import { expect, test } from "bun:test";
import { Decimal, Field, RecordBatch, Schema, Table, tableFromArrays, tableFromIPC, tableToIPC, Utf8 } from "apache-arrow";
import chains from "../../../engine/crates/taji/tests/fixtures/wire/data-chains.json";
import actionsFixture from "../../../engine/crates/taji/tests/fixtures/wire/data-corporate_actions.json";
import depthFixture from "../../../engine/crates/taji/tests/fixtures/wire/data-depth.json";
import newsFixture from "../../../engine/crates/taji/tests/fixtures/wire/data-news.json";
import screenerFixture from "../../../engine/crates/taji/tests/fixtures/wire/data-screener.json";
import statusFixture from "../../../engine/crates/taji/tests/fixtures/wire/data-status.json";
import tradesFixture from "../../../engine/crates/taji/tests/fixtures/wire/data-trades.json";
import { ARROW, barsArrow, chainsArrow, dataAnswer, quotesArrow, ROW_ARROWS } from "../test/data";
import { fixtureRows } from "@taji/kit/test/fixture";
import { SCENES } from "../../../ui/mock/app/scenes";
import details from "../../../engine/crates/taji/tests/fixtures/wire/data-details.json";
import { barsFromArrow, chainFromArrow, chainMeta, getProduct, getRows, rereadChain, rowsBodyOf, rowsFromArrow, type SearchRow } from "./data";
import { queryClient } from "./store";
import type { DetailsRow, FundamentalRow, RowsBody } from "@taji/kit/state/rows";
import { quoteFromArrow } from "./quotes";
import { until } from "@taji/kit/test/until";
import { live, sent } from "./market.fake";

test("chains metadata as the kernel records it: each key a JSON object keyed by underlying, absent where unknown", () => {
  const meta = new Map(Object.entries(chains.metadata));
  expect(chainMeta(meta, "equity:SPY")).toEqual({ spot: 501.25, feed: "indicative", provider: "tradestation", delay_s: null, expiries: [{ expiry: "2026-10-16", root: "SPY", dte: 8, atm_strike: "500" }, { expiry: "2026-10-23", root: "SPY", dte: 15, atm_strike: "500" }] });
  expect(chainMeta(meta, "equity:QQQ")).toEqual({ spot: null, feed: null, provider: null, delay_s: null, expiries: [] });
  const late = new Map([...meta, ["feed", JSON.stringify({ "equity:SPY": "delayed" })], ["delay_s", JSON.stringify({ "equity:SPY": 900 })]]);
  expect(chainMeta(late, "equity:SPY")).toMatchObject({ feed: "delayed", delay_s: 900 });
});

const NONE = new URLSearchParams();

const BARS = {
  product: "bars",
  parts: [
    {
      symbol: "CL.c.0",
      provider: "databento",
      rows: { timeframe: "5m", adjustment: "raw", dataset_id: null, t: [100, 400, 700], o: [-1.5, 2, 3], h: [1.0000000001, 2.5, 3], l: [-2.25, 1.5, 3], c: [0.5, null, 3], v: [10, 0, 7], knowable_utc: [400, 700, 1000] },
    },
  ],
  missing: [],
};

test("bars: the mock's Arrow decodes to its rows, a null price NaN", () => {
  const table = tableFromIPC(barsArrow(BARS, NONE));
  expect(table.schema.metadata.get("timeframe")).toBe("5m");
  expect(table.schema.metadata.get("adjustment")).toBe("raw");
  expect(table.schema.metadata.has("dataset_id")).toBe(false);
  const rows = barsFromArrow(table);
  expect(rows[0]).toEqual({ t: 100, o: -1.5, h: 1.0000000001, l: -2.25, c: 0.5, v: 10 });
  expect(rows[1]!.c).toBeNaN();
  expect(barsFromArrow(tableFromIPC(barsArrow({ parts: [] }, new URLSearchParams({ timeframe: "D" }))))).toEqual([]);
});

test("rows: a bars Arrow's timestamps read as UTC seconds, as a Table's date column prints them", () => {
  const [row] = rowsFromArrow<{ start_dt: number; knowable: number }>(tableFromIPC(barsArrow(BARS, NONE)));
  expect([row!.start_dt, row!.knowable]).toEqual([100, 400]);
});

const tick = (at: number) => ({ symbol: "AAPL", class: "equity", provider: "alpaca", ts_event: String(at * 1e9) });
const QUOTES = {
  product: "quotes",
  parts: [
    {
      symbol: "AAPL",
      rows: {
        quotes: [{ ...tick(1_760_000_000), bid_price: "185.2100000001", ask_price: "185.23", bid_size: "300", ask_size: "0" }],
        trades: [{ ...tick(1_760_000_042), price: "185.22", size: "100" }],
      },
    },
  ],
  missing: [],
};

test("quotes: the book and the last trade at its time; a non-positive size is null", () => {
  const quote = quoteFromArrow(tableFromIPC(quotesArrow(QUOTES)));
  expect(quote).toEqual({ bid: 185.2100000001, ask: 185.23, bidSize: 300, askSize: null, trade: { price: 185.22, at: 1_760_000_042 } });
  const bare = { parts: [{ symbol: "AAPL", rows: { quotes: [{ ...tick(1), bid_price: null, ask_price: "-1", bid_size: null, ask_size: null }] } }] };
  expect(quoteFromArrow(tableFromIPC(quotesArrow(bare)))).toEqual({ bid: null, ask: null, bidSize: null, askSize: null, trade: null });
});

test("chains: nulls absent, a negative and a 10-place decimal exact, probabilities, computed and the snapshot's time carried", () => {
  const row = {
    contract: "AAPL251017P00187500",
    root: "AAPL",
    expiry: "2025-10-17",
    strike: "187.50",
    right: "Put",
    facts: { multiplier: "100", ticks: [{ from: "0", increment: "0.01" }, { from: "3", increment: "0.05" }], last_trade_at: "2025-10-17T20:00:00.000Z", first_notice: "2025-09-30", settlement: "pm", qty_step: "1" },
    tradable: false,
    delta: "-0.4210000000",
    theta: "-0.0000000001",
    bid: null,
    probability: { itm: "0.42", otm: "0.58", be: null, itm_iv: null, otm_iv: null, be_iv: null },
    computed: ["theta"],
  };
  const answer = { parts: [{ symbol: "AAPL", provider: "tradestation", fetched_at_utc: 1, rows: { spot: "187.1", feed: "indicative", expiries: [{ expiry: "2025-10-17", root: "AAPL", dte: 3, expiry_type: "regular" }], rows: [row] } }] };
  const body = chainFromArrow(tableFromIPC(chainsArrow(answer)), "AAPL");
  expect(body).toMatchObject({ spot: 187.1, feed: "indicative", snapshot: 1000, expiries: [{ expiry: "2025-10-17", root: "AAPL", dte: 3 }] });
  expect(body.rows[0]).toEqual({
    contract: "AAPL251017P00187500",
    root: "AAPL",
    expiry: "2025-10-17",
    strike: "187.5",
    right: "put",
    listed: true,
    tradable: false,
    multiplier: "100",
    delta: "-0.421",
    // The fake kernel's figures: a put at 187.5 over a 187.1 spot, 0.4 in the money, no quote to state the rest.
    intrinsic: "0.4",
    distance: "0.4",
    distance_pct: "0.2137894174",
    theta: "-0.0000000001",
    p_itm: "0.42",
    p_otm: "0.58",
    facts: { ticks: [{ from: "0", increment: "0.01" }, { from: "3", increment: "0.05" }], last_trade_at: "2025-10-17T20:00:00.000Z", first_notice: "2025-09-30", settlement: "pm", qty_step: "1" },
    computed: ["theta"],
  });
  expect(chainFromArrow(tableFromIPC(chainsArrow({ parts: [] })), "AAPL")).toEqual({ spot: null, expiries: [], rows: [], feed: null, provider: null, delay_s: null, snapshot: null });
});

test("a chain refresh rereads every chain read of its underlying and no other's", async () => {
  queryClient.clear();
  const paths = ["get/chains?symbols=equity%3ASPY&strikes=0", "get/chains?symbols=equity%3ASPY&expiry=2026-11-20&root=SPY", "get/chains?symbols=equity%3ASPYG&strikes=0", "get/bars?symbols=equity%3ASPY"];
  for (const path of paths) queryClient.setQueryData(["data", path], {});
  await rereadChain("equity:SPY");
  expect(paths.map((path) => queryClient.getQueryState(["data", path])?.isInvalidated)).toEqual([true, true, false, false]);
  queryClient.clear();
});

type Part = { symbol: string; rows: { t?: number[]; c?: (number | null)[]; quotes?: { bid_price: string | null }[]; rows?: unknown[] } };
/** What the window reads off each product's Arrow, beside what the scene's parts say it is. */
const READS = {
  "get/bars": [(table: Table) => barsFromArrow(table).map(({ t, c }) => [t, c]), (parts: Part[]) => parts.flatMap((part) => part.rows.t!.map((t, i) => [t, part.rows.c![i] ?? NaN]))],
  "get/quotes": [(table: Table) => quoteFromArrow(table).bid, (parts: Part[]) => { const bid = Number(parts[0]?.rows.quotes?.[0]?.bid_price); return bid > 0 ? bid : null; }],
  "get/chains": [(table: Table) => chainFromArrow(table, table.getChild("underlying")?.get(0) ?? "").rows.length, (parts: Part[]) => parts.reduce((n, part) => n + part.rows.rows!.length, 0)],
} as const;

// Builds every scene, CPU-bound and finite: 60 s guards a hang; the 5 s default would only measure free CPU.
test("the mock answers every scene's bars, quotes and chains as Arrow, read as its parts say", async () => {
  const seen = new Set<unknown>();
  for (const scene of SCENES) {
    for (const [key, answer] of Object.entries(scene.tree)) {
      const [at, query = ""] = key.split("?") as [keyof typeof READS, string?];
      if (!(at in READS) || seen.has(answer)) continue;
      seen.add(answer);
      const response = dataAnswer(at, answer, new URLSearchParams(query))!;
      expect([key, response.status, response.headers.get("content-type")]).toEqual([key, 200, ARROW]);
      const [read, said] = READS[at];
      expect([key, read(tableFromIPC(new Uint8Array(await response.arrayBuffer())))]).toEqual([key, said((answer as { parts?: Part[] }).parts ?? [])]);
    }
  }
  expect(seen.size).toBeGreaterThanOrEqual(18);
}, 60_000);

/** `answer` at `at` as the fake kernel's Arrow, decoded as the window reads a reference product. */
const reference = async (at: string, answer: object, query = NONE) => {
  const response = dataAnswer(at, answer, query)!;
  expect(response.headers.get("content-type")).toBe(ARROW);
  return tableFromIPC(new Uint8Array(await response.arrayBuffer()));
};

test("a reference answer is the kernel's schema, each column read by name: decimals exact text, a date its day, an Int64 a number", async () => {
  const table = await reference("get/details", { rows: [{ symbol: "SPY", knowable_utc: 1_791_469_800, name: "SPDR S&P 500 ETF Trust", kind: "etf", pe: "27.5", market_cap: "612345678901.0123456789", employees: 70, ex_dividend_date: "2026-09-19", tradable: true }] });
  expect(table.schema.fields.map((field) => field.name)).toEqual(details.schema.map(([name]) => name as string));
  const [row] = rowsFromArrow<DetailsRow>(table);
  expect(row).toMatchObject({ symbol: "SPY", knowable_utc: 1_791_469_800, name: "SPDR S&P 500 ETF Trust", kind: "etf", pe: "27.5", market_cap: "612345678901.0123456789", employees: 70, ex_dividend_date: "2026-09-19", tradable: true, founded_year: null, high_52w: null });
  const [line] = rowsFromArrow<FundamentalRow>(await reference("get/fundamentals", { rows: [{ symbol: "SPY", kind: "income", period: "quarterly", period_end_date: "2026-03-31", fiscal_year: 2026, fiscal_quarter: 1, line: "cost_of_revenue", value: "-600000", unit: "usd", growth_pct: "-20" }] }));
  expect(line).toMatchObject({ period_end_date: "2026-03-31", fiscal_year: 2026, fiscal_quarter: 1, value: "-600000", growth_pct: "-20" });
  const [found] = rowsFromArrow<SearchRow>(await reference("get/search", { rows: [{ symbol: "SPY", provider: "alpaca", name: "SPDR S&P 500 ETF Trust", class: "equity", exchange: "ARCA", active: true }] }, new URLSearchParams("search=SPY")));
  expect(found).toMatchObject({ symbol: "SPY", provider: "alpaca", class: "equity", exchange: "ARCA", active: true, expiry_date: null });
  const [listed] = rowsFromArrow(await reference("get/instrument", { rows: [{ symbol: "AAPL", tick_size: "0.01", tick_schedule: [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }] }, { symbol: "MSFT" }] }));
  expect(listed).toMatchObject({ tick_size: "0.01", tick_schedule: [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }] });
});

test("search, details, instrument and fundamentals read Arrow on the socket: details its one row, the rest {rows}; a search naming no text, JSON", async () => {
  const answers: Record<string, object> = {
    details: { rows: [{ symbol: "AAPL", name: "Apple Inc.", market_cap: "3000000000000" }] },
    search: { rows: [{ symbol: "AAPL", name: "Apple Inc.", class: "equity", provider: "alpaca" }] },
    fundamentals: { rows: [{ symbol: "AAPL", kind: "income", period: "annual", line: "revenue", unit: "usd", value: "400000000000" }] },
  };
  /** The next `get` the page sent, answered as the kernel frames it. */
  const answered = async (start: () => Promise<unknown>, answer: (id: string, product: string) => void) => {
    const asked = sent.filter((one) => one.type === "get").length;
    const read = start();
    await until(() => sent.filter((one) => one.type === "get").length > asked);
    const get = sent.filter((one) => one.type === "get").at(-1)!;
    answer(get.id, get.product!);
    return read;
  };
  const frame = async (product: string, query: string) => {
    return answered(() => getProduct<unknown>(product as never, query), async (id) => {
      const response = dataAnswer(`get/${product}`, answers[product]!, new URLSearchParams(query))!;
      live().frame({ type: "rows", id, cursor: null }, new Uint8Array(await response.arrayBuffer()));
    });
  };
  expect(await frame("details", "symbols=equity:AAPL")).toMatchObject({ rows: [{ symbol: "AAPL", name: "Apple Inc.", market_cap: "3000000000000" }] });
  expect(((await frame("search", "search=AAPL")) as { rows: SearchRow[] }).rows.map((row) => [row.symbol, row.name, row.provider])).toEqual([["AAPL", "Apple Inc.", "alpaca"]]);
  expect(((await frame("fundamentals", "symbols=equity:AAPL&kind=income")) as { rows: FundamentalRow[] }).rows[0]).toMatchObject({ line: "revenue", value: "400000000000" });
  answers.details = { rows: [] };
  expect(await frame("details", "symbols=equity:ZZZQ")).toMatchObject({ rows: [] });
  expect(await answered(() => getProduct<{ rows: unknown[] }>("search", "class=equity&symbols=equity:AAPL"), (id) => live().frame({ type: "json", id, body: { rows: [{ symbol: "AAPL" }] } }))).toEqual({ rows: [{ symbol: "AAPL" }] });
});

const FIXTURES = { "get/depth": depthFixture, "get/trades": tradesFixture, "get/status": statusFixture, "get/news": newsFixture, "get/corporate_actions": actionsFixture, "get/screener": screenerFixture };

test("the row products: the fake kernel's Arrow is each wire fixture's schema, column for column", () => {
  for (const [at, fixture] of Object.entries(FIXTURES)) {
    const table = tableFromIPC(ROW_ARROWS[at as keyof typeof ROW_ARROWS]({ rows: fixtureRows(fixture) }));
    expect([at, table.schema.fields.map((field) => [field.name, field.nullable])]).toEqual([at, (fixture.schema as [string, string, boolean][]).map(([name, , nullable]) => [name, nullable])]);
    expect(table.numRows).toBe(fixture.rows);
  }
});

test("rows: a Decimal128 its exact text, an Int64 a number, a Date32 its day, a list its items, a null cell null", () => {
  const read = (at: keyof typeof FIXTURES, provider?: string) => rowsBodyOf(tableFromIPC(ROW_ARROWS[at]({ rows: fixtureRows(FIXTURES[at]), provider })));
  const book = read("get/depth", "databento");
  expect(book.provider).toBe("databento");
  expect(book.rows[1]).toMatchObject({ symbol: "SPY", ts_event: 1_791_469_798_998_750_000, side: "ask", level: 0, price: "501.26", size: "200", count: 2 });
  expect(read("get/trades").rows[0]).toMatchObject({ price: "501.25", size: "100", exchange: "V", conditions: [], delayed: false });
  expect(read("get/status").rows[0]).toMatchObject({ action: "7", is_trading: true, is_quoting: true, is_short_restricted: null });
  expect(read("get/news").rows[0]).toMatchObject({ symbols: ["SPY"], published_utc: 1_791_462_600, body: "...", summary: null });
  expect(read("get/corporate_actions").rows[0]).toMatchObject({ caev: "DVCA", ex_date: "2026-06-20", pay_date: "2026-07-31", amount: "1.5", ratio_from: null });
  expect(read("get/screener").rows[2]).toMatchObject({ symbol: "QRST", last: "2.05", change_pct: "-34.92", list: "percent_change_losers" });
  expect(read("get/screener").provider).toBeNull();
});

test("rowsBodyOf keeps a plugin product's stamps: computed_by and model beside provider, each row's knowable_utc", () => {
  const rows = tableFromArrays({ ts_utc: BigInt64Array.of(1_704_153_600n, 1_704_240_000n), knowable_utc: BigInt64Array.of(1_796_398_200n, 1_796_398_200n), median: Float64Array.of(101.5, 102) });
  const meta = new Map([
    ["computed_by", JSON.stringify({ plugin: "toy", version: "0.1.0" })],
    ["model", "Quantiles of the matched cases."],
    ["provider", JSON.stringify({ "equity:SPY": "toy" })],
  ]);
  const body = rowsBodyOf(new Table(new Schema(rows.schema.fields, meta), rows.batches));
  expect(body).toMatchObject({ provider: "toy", computed_by: { plugin: "toy", version: "0.1.0" }, model: "Quantiles of the matched cases." });
  expect(body.rows).toEqual([
    { ts_utc: 1_704_153_600, knowable_utc: 1_796_398_200, median: 101.5 },
    { ts_utc: 1_704_240_000, knowable_utc: 1_796_398_200, median: 102 },
  ]);
  expect(rowsBodyOf(rows)).not.toHaveProperty("computed_by");
  expect(rowsBodyOf(rows)).not.toHaveProperty("model");
});

test("rowsBodyOf reads provider metadata before source: one provider word, multi-part JSON, custom null, or source fallback", () => {
  const of = (meta: [string, string][]) => rowsBodyOf(new Table(new Schema([new Field("symbol", new Utf8())], new Map(meta)))).provider;
  expect(of([["provider", JSON.stringify({ "equity:SPY": "outsider" })], ["source", JSON.stringify({ "equity:SPY": "store" })]])).toBe("outsider");
  const multi = JSON.stringify({ "equity:SPY": ["outsider", "understudy"] });
  expect(of([["provider", multi], ["source", JSON.stringify({ "equity:SPY": "store" })]])).toBe(multi);
  expect(of([["provider", JSON.stringify({ "series:vix1d": null })], ["source", JSON.stringify({ "series:vix1d": "store" })]])).toBeNull();
  expect(of([["source", JSON.stringify({ "equity:SPY": "store" })]])).toBe("store");
});

/** `rows` of statistics as the kernel's Arrow, `missing` naming the symbols it refused, `price` a sum's where `calc` says so. */
const partly = (symbols: string[], missing: string[], calc = "") => {
  const rows = tableFromArrays({ symbol: symbols, price: Float64Array.from(symbols, () => 0.07) });
  if (calc) rows.schema.fields[1]!.metadata.set("calc", calc);
  const meta = new Map([["missing", JSON.stringify(missing.map((symbol) => ({ symbol, status: 501, error: { error: "not_served", reason: `nobody states ${symbol}` } })))]]);
  return tableToIPC(new Table(new Schema(rows.schema.fields, meta), rows.batches));
};
const readStatistics = async (arrow: Uint8Array) => {
  const asked = sent.filter((one) => one.type === "get").length;
  const read = getProduct<RowsBody>("statistics", "symbols=equity:NVDA,equity:AMD");
  await until(() => sent.filter((one) => one.type === "get").length > asked);
  live().frame({ type: "rows", id: sent.filter((one) => one.type === "get").at(-1)!.id, cursor: null }, arrow);
  return read;
};

test("a partly served answer is its rows, `missing` only the symbols with none; one with no row is the refusal", async () => {
  const body = await readStatistics(partly(["NVDA"], ["equity:AMD"]));
  expect([body.rows.map((row) => row.symbol), body.missing]).toEqual([["NVDA"], [{ symbol: "equity:AMD", reason: "Nobody states equity:AMD" }]]);
  // An implied move off the chain beside the symbol's other statistics, which nobody states.
  expect(await readStatistics(partly(["NVDA", "equity:AMD"], ["equity:NVDA", "equity:AMD"]))).not.toHaveProperty("missing");
  // Under a sum the row is there, and what it was worked out from is not.
  expect((await readStatistics(partly(["NVDA", "AMD"], ["equity:AMD"], "quotes.last"))).missing).toEqual([{ symbol: "equity:AMD", reason: "Nobody states equity:AMD" }]);
  expect(await readStatistics(partly([], ["equity:AMD"])).catch((error) => error.status)).toBe(501);
});

test("a page the kernel cut says how many rows it holds, where the ask named no limit of its own", async () => {
  const cut = async (product: "statistics" | "fundamentals", query: string, cursor: string | null) => {
    const read = getProduct<RowsBody>(product, query);
    await until(() => sent.some((one) => one.type === "get" && one.query === query));
    live().frame({ type: "rows", id: sent.findLast((one) => one.type === "get" && one.query === query)!.id, cursor }, partly(["NVDA", "AMD"], []));
    return (await read).cut;
  };
  expect([await cut("statistics", "symbols=equity:A", "abc"), await cut("fundamentals", "symbols=equity:B", "abc")]).toEqual([2, 2]);
  expect([await cut("statistics", "symbols=equity:C", null), await cut("statistics", "symbols=equity:D&limit=2", "abc")]).toEqual([undefined, undefined]);
});

test("rowsBodyOf keeps a chain's feed and how late it runs by underlying, and neither where the page states none", () => {
  const meta = { ...chains.metadata, feed: JSON.stringify({ "equity:SPY": "delayed" }), delay_s: JSON.stringify({ "equity:SPY": 900 }) };
  const of = (said: Record<string, string>) => rowsBodyOf(new Table(new Schema([new Field("contract", new Utf8())], new Map(Object.entries(said)))));
  expect(of(meta)).toMatchObject({ feed: { "equity:SPY": "delayed" }, delay_s: { "equity:SPY": 900 } });
  expect(Object.keys(of({}))).not.toContain("feed");
  expect(Object.keys(of({}))).not.toContain("delay_s");
});

test("rowsBodyOf keeps what each column counts and means, and names no column that states neither", () => {
  const fields = [new Field("gap_pct", new Utf8(), true, new Map([["unit", "percent"], ["doc", "The open over the prior close, less one."]])), new Field("net", new Utf8(), true, new Map([["unit", "usd"]])), new Field("note", new Utf8())];
  expect(rowsBodyOf(new Table(new Schema(fields))).fields).toEqual({ gap_pct: { unit: "percent", doc: "The open over the prior close, less one." }, net: { unit: "usd" } });
  expect(rowsBodyOf(new Table(new Schema([new Field("note", new Utf8())])))).not.toHaveProperty("fields");
});

test("rowsBodyOf marks a decimal column, whose text is a number, and no text column, whose digits may be an id", () => {
  const fields = [new Field("volume", new Decimal(10, 38), true), new Field("last", new Decimal(10, 38), true, new Map([["unit", "price"]])), new Field("cik", new Utf8(), true)];
  expect(rowsBodyOf(new Table(new Schema(fields))).fields).toEqual({ volume: { decimal: true }, last: { unit: "price", decimal: true } });
});

test("details keeps what each of its columns counts", async () => {
  const answer = await reference("get/details", { rows: [{ symbol: "AAPL", market_cap: "3318000123904" }] });
  const { schema, batches } = answer;
  const stated = new Schema(schema.fields.map((field) => (field.name === "market_cap" ? field.clone({ metadata: new Map([["unit", "usd"]]) }) : field)), schema.metadata);
  const read = getRows("details", "symbols=equity:AAPL");
  await until(() => sent.at(-1)?.product === "details");
  live().frame({ type: "rows", id: sent.at(-1)!.id, cursor: null }, tableToIPC(new Table(stated, batches.map((batch) => new RecordBatch(stated, batch.data)))));
  const { rows, fields } = await read;
  expect(rows).toMatchObject([{ symbol: "AAPL", market_cap: "3318000123904" }]);
  expect([fields?.market_cap, fields?.pe, fields?.name]).toEqual([{ unit: "usd", decimal: true }, { decimal: true }, undefined]);
});

/** `rows` as Arrow, the last column a sum over quotes: its field says how it is worked out, the metadata who served it and whose quotes it read. */
const summed = (rows: Record<string, string[] | Float64Array>) => {
  const { schema, batches } = tableFromArrays(rows);
  const fields = schema.fields.map((field, i, all) => (i === all.length - 1 ? field.clone({ metadata: new Map([["calc", "quotes.last / high_52w - 1"]]) }) : field));
  const meta = new Map([["provider", JSON.stringify({ "equity:NVDA": ["yahoo", "tradestation"] })], ["follows", JSON.stringify(["equity:NVDA"])]]);
  const said = new Schema(fields, meta);
  return new Table(said, batches.map((batch) => new RecordBatch(said, batch.data)));
};

test("rowsBodyOf keeps how a sum is worked out beside its unit, and the items whose quotes it read", () => {
  const body = rowsBodyOf(summed({ high_52w: Float64Array.of(212), off_high: Float64Array.of(-0.05) }));
  expect([body.fields, body.follows, body.provider]).toEqual([{ off_high: { calc: "quotes.last / high_52w - 1" } }, ["equity:NVDA"], '{"equity:NVDA":["yahoo","tradestation"]}']);
  const unit = new Field("size", new Utf8(), true, new Map([["unit", "shares"], ["calc", "floor(risk / stop)"]]));
  expect(rowsBodyOf(new Table(new Schema([unit]))).fields).toEqual({ size: { unit: "shares", calc: "floor(risk / stop)" } });
  expect(rowsBodyOf(new Table(new Schema([unit])))).not.toHaveProperty("follows");
});

test("every product answers one shape, whether or not a sum is among its columns", async () => {
  const PRODUCTS = ["details", "search", "instrument", "fundamentals", "calc"] as const;
  const read = async (product: (typeof PRODUCTS)[number], table: Table) => {
    const asked = sent.length;
    const answer = getRows(product, `symbols=equity:NVDA&asked=${asked}`);
    await until(() => sent.length > asked);
    live().frame({ type: "rows", id: sent.at(-1)!.id, cursor: null }, tableToIPC(table));
    return answer;
  };
  const row = { symbol: ["NVDA"], off_high: Float64Array.of(-0.05) };
  for (const product of PRODUCTS) {
    expect([product, await read(product, summed(row))]).toMatchObject([product, { rows: [{ symbol: "NVDA", off_high: -0.05 }], fields: { off_high: { calc: "quotes.last / high_52w - 1" } }, follows: ["equity:NVDA"] }]);
    expect([product, await read(product, tableFromArrays(row))]).toEqual([product, { rows: [{ symbol: "NVDA", off_high: -0.05 }], provider: null, lapsed: null, lost: 0 }]);
  }
});

test("details of several symbols are a row each, and say which has none", async () => {
  const read = async (symbols: string[], missing: string[]) => {
    const asked = sent.length;
    const answer = getProduct<RowsBody>("details", `symbols=${[...symbols, ...missing]}`);
    await until(() => sent.length > asked);
    live().frame({ type: "rows", id: sent.at(-1)!.id, cursor: null }, partly(symbols, missing));
    return answer;
  };
  expect((await read(["NVDA", "AMD"], [])).rows.map((row) => row.symbol)).toEqual(["NVDA", "AMD"]);
  expect(await read(["NVDA"], ["equity:ZZZQ"])).toMatchObject({ rows: [{ symbol: "NVDA" }], missing: [{ symbol: "equity:ZZZQ" }] });
});
