import { expect, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import { textOf } from "@taji/kit/state/item";
import { type DayQuote, type DetailsRow } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import { withPending } from "@taji/plugin/test";
import { keyStats } from "./Details";
import { specOf } from "@taji/kit/chart/instrument";
import { arranged, clearRows, digits, fitting, flagRow, gutterOf, nextSort, offWords, quoteAsks, removeRow, renameList, restarred, stepTo, symbolRoom, toggled, unflagAll, unstarred, withDay, type Row } from "./Watchlist";
import type { WatchRow } from "@taji/kit/desk/rows";
import { compact } from "@taji/kit/desk/figures";
import type { Column } from "./Watchlist";
import { setProviders } from "@taji/kit/link/forms";
setProviders([
  { id: "tradovate", name: "Tradovate" },
  { id: "massive", name: "Massive" },
]);

const row = (symbol: string, last: number | null, more: Partial<WatchRow> = {}): WatchRow => ({
  symbol: `${more.class ?? "equity"}:${symbol}`,
  class: "equity",
  instrument: { cls: "equity" } as unknown as WatchRow["instrument"],
  last,
  prev_close: null,
  change: null,
  change_pct: null,
  volume: null,
  session_close: null,
  ext_change: null,
  ext_change_pct: null,
  source: null,
  refused: null,
  added: [],
  ...more,
});

test("a sort orders each section's symbols under it, nulls last, and none is the kept order", () => {
  const rows: Row[] = [row("Q", 3), { symbol: "###A", section: "A" }, row("X", null), row("Y", 2), row("Z", 1), { symbol: "###B", section: "B" }, row("W", 5)];
  const symbols = (list: Row[]) => list.map((one) => (one.symbol.startsWith("###") ? one.symbol : textOf(one.symbol))).join(" ");
  expect(symbols(arranged(rows, { col: "last", dir: 1 }))).toBe("Q ###A Z Y X ###B W");
  expect(symbols(arranged(rows, { col: "last", dir: -1 }))).toBe("Q ###A Y Z X ###B W");
  expect(arranged(rows, null)).toBe(rows);
  // Past the close Last sorts on the price it shows, the session's close.
  const night: Row[] = [row("P", 9, { session_close: 1 }), row("O", 2, { session_close: 5 })];
  expect(symbols(arranged(night, { col: "last", dir: 1 }))).toBe("P O");
});

test("a Key stats row no source states is left out, not dashed", () => {
  const body = { name: "SPDR S&P 500 ETF TRUST", kind: "etf", exchange: "AMEX", currency: "USD", sector: null, industry: null, market_cap: null, pe: null, float: null, avg_volume_30d: "70000000", dividend_yield: null, next_earnings: null } as DetailsRow;
  expect(keyStats(body, row("SPY", 671, { volume: 20_000_000 }))).toEqual([
    ["Volume", "20.00 M"],
    ["Average Volume (30D)", "70.00 M"],
  ]);
  expect(keyStats(null, row("SPY", 671))).toEqual([]);
  // A stock's rows: an earnings date and the market cap where stated, the ETF's yield row where stated.
  const stock = { ...body, kind: "stock", market_cap: "3000000000000", next_earnings: "2026-10-29" };
  expect(keyStats(stock, row("AAPL", 254)).map(([label]) => label)).toEqual(["Next earnings report", "Market capitalization", "Average Volume (30D)"]);
  // The words: the days to the report, the cap without its currency.
  const now = Date.UTC(2026, 8, 30, 19, 45);
  expect(keyStats(stock, row("AAPL", 254), now).slice(0, 2)).toEqual([
    ["Next earnings report", "In 29 days"],
    ["Market capitalization", compact(3e12)!],
  ]);
  expect(keyStats({ ...stock, next_earnings: "2026-09-01" }, row("AAPL", 254), now)[0]).toEqual(["Next earnings report", "Sep 1, 2026"]);
});

test("↓ on the last row wraps to the first, ↑ on the first to the last; with none picked ↓ is the first, ↑ the last", () => {
  expect(stepTo(4, 1, 5)).toBe(0);
  expect(stepTo(0, -1, 5)).toBe(4);
  expect(stepTo(2, 1, 5)).toBe(3);
  expect(stepTo(-1, 1, 5)).toBe(0);
  expect(stepTo(-1, -1, 5)).toBe(4);
});

test("a volume cell is two decimals, a narrow no-break space, then its unit", () => {
  expect(compact(59_950_000)).toBe("59.95\u202fM");
  expect(compact(3_320_000_000)).toBe("3.32\u202fB");
});

test("a head's clicks run ascending, descending, ascending: only ↺ returns the kept order", () => {
  const one = nextSort(null, "last");
  const two = nextSort(one, "last");
  expect([one, two, nextSort(two, "last")]).toEqual([{ col: "last", dir: 1 }, { col: "last", dir: -1 }, { col: "last", dir: 1 }]);
  expect(nextSort(two, "change")).toEqual({ col: "change", dir: 1 });
});

test("Flag/Unflag flags with the colour last picked, and unflags a selection all flagged", () => {
  expect(toggled([null], "red")).toBe("red");
  expect(toggled([null, "green"], "blue")).toBe("blue");
  expect(toggled(["blue"], "blue")).toBeNull();
  expect(toggled(["red", "pink"], "blue")).toBeNull();
});

const day = (o: Partial<DayQuote>): DayQuote => ({ symbol: "AAPL", last: "110", as_of: 1, prev_close: "100", change: "10", change_pct: "10", session_close: null, session: "regular", session_change: null, session_change_pct: null, next: null, ...o });

test("in regular hours a row reads the kernel's day as one set: its last beside its change", () => {
  const node = row("AAPL", 254.5, { prev_close: 250, change: 4.5, change_pct: 1.8 });
  expect(withDay(node, day({}))).toEqual({ ...node, last: 110, prev_close: 100, change: 10, change_pct: 10, session: "regular" });
  // No seated account: the day states no last, and the node's own set stands, never a mix.
  expect(withDay(node, day({ last: null, change: null, change_pct: null }))).toEqual(node);
  expect(withDay(node, undefined)).toEqual(node);
});

test("outside regular hours Chg and Chg% stay the regular session's and Ext is the extended move, the stream's and the node's alike", () => {
  // QQQ at 22:31 ET: the session closed 5% down, the overnight trades 3% under that close.
  const night = withDay(row("QQQ", 600), day({ last: "95", prev_close: "100", change: "-5", change_pct: "-5", session_close: "98", session: "overnight", session_change: "-3", session_change_pct: "-3" }));
  expect([night.last, night.session_close, night.change, night.change_pct, night.ext_change, night.ext_change_pct]).toEqual([95, 98, -5, -5, -3, -3]);
  const pre = withDay(row("AAPL", 250), day({ last: "255", prev_close: "250", change: "5", change_pct: "2", session: "pre", session_change: "5", session_change_pct: "2" }));
  expect([pre.last, pre.change, pre.change_pct, pre.ext_change_pct]).toEqual([255, 5, 2, 2]);
  const node = withDay(row("AAPL", 251, { prev_close: 250, change: 1, change_pct: 0.4, session_close: 250, ext_change: 1, ext_change_pct: 0.4 }), undefined);
  expect([node.last, node.change, node.change_pct, node.ext_change_pct]).toEqual([251, 1, 0.4, 0.4]);
});

test("a removed list's star goes with it; a rename moves the star once, never adopting a stale star on the new name", () => {
  expect(unstarred(["Tech", "Gone", "Core"], "Gone")).toEqual(["Tech", "Core"]);
  expect(unstarred(["Tech"], "Gone")).toEqual(["Tech"]);
  expect(restarred(["Tech", "Core"], "Tech", "Chips")).toEqual(["Chips", "Core"]);
  // "Old" was removed elsewhere (the agent), its star left behind: a starred rename onto it keeps one star.
  expect(restarred(["Old", "Tech"], "Tech", "Old")).toEqual(["Old"]);
  // An unstarred list renamed onto the stale star stays unstarred.
  expect(restarred(["Old", "Core"], "Tech", "Old")).toEqual(["Core"]);
});

test("each quoted row streams by its item: one symbol under two kinds is two streams", () => {
  const rows: Row[] = [row("BTC", 1, { class: "crypto" }), { symbol: "###A", section: "A" }, row("BTC", 2), row("BTC", 3, { class: "crypto" }), row("SPX", 4, { class: "index" })];
  expect(quoteAsks(rows)).toEqual(["crypto:BTC", "equity:BTC", "index:SPX"]);
});

test("an option row streams its quote as an equity row does, its last the stream's and a delayed feed marked", () => {
  const call = row("AAPL251017C00190000", 3.1, { class: "option" });
  expect(quoteAsks([call])).toEqual(["option:AAPL251017C00190000"]);
  const shown = withDay(call, day({ symbol: "AAPL251017C00190000", last: "3.25", prev_close: null, change: null, change_pct: null, delayed: true }));
  expect([shown.last, shown.change, shown.delayed]).toEqual([3.25, null, true]);
  expect(withDay(call, day({})).delayed).toBeUndefined();
});

test("a row's gutter: its flag's ribbon; unflagged, the grey one wherever the active list holds the symbol", () => {
  expect(gutterOf("red", true, false)).toBe("flag");
  expect(gutterOf(null, false, true)).toBe("ghost");
  expect(gutterOf(null, true, true)).toBe("ghost");
  // A hotlist's symbol listed nowhere: the kernel's flag would refuse it.
  expect(gutterOf(null, true, false)).toBe(null);
});

test("a future's day stating no change leaves the node's: ESZ26's last streams beside the node's 40", () => {
  const node = row("ESZ26", 5_000, { class: "future", prev_close: 5_000, change: 40, change_pct: 0.8 });
  const shown = withDay(node, day({ symbol: "ESZ26", last: "5040", prev_close: null, change: null, change_pct: null }));
  expect([shown.last, shown.change, shown.change_pct]).toEqual([5_040, 40, 0.8]);
});

test("a row with no tick on the wire prints at cents from a dollar (BTC/USD's 50,000.10), its own decimals under", () => {
  const crypto = specOf({ item: "crypto:BTC/USD", class: "crypto", price_format: "decimal", trades_as: { Crypto: { pair: "BTC/USD" } }, facts: { multiplier: "1" } });
  expect(digits(row("BTC/USD", 50_000.0955, { class: "crypto", instrument: crypto, prev_close: 49_000 }))).toBe(2);
  expect(digits(row("DOGE/USD", 0.12345, { class: "crypto", instrument: crypto }))).toBe(5);
  const es = specOf({ item: "future:ESZ26", class: "future", price_format: "decimal", trades_as: { Future: { root: "ES", year: 2026, month: 12 } }, facts: { ticks: [{ from: "0", increment: "0.25" }] } });
  expect(digits(row("ESZ26", 5_040.25, { class: "future", instrument: es }))).toBe(2);
});

test("a refused or lapsed stream marks the row with the kernel's words; a not_served one points to Connections", () => {
  const refused = withDay(row("AAPL", 100), day({ last: "100", refused: "tradovate: serves no equity quotes", refused_code: "not_served" }));
  expect(offWords(refused)).toBe("Tradovate serves no live prices for AAPL. Link a data source in Connections.");
  const plan = withDay(row("AAPL", null), day({ last: null, refused: "massive: your plan does not stream quotes" }));
  expect(offWords(plan)).toBe("Massive: your plan does not stream quotes");
  expect(withDay(row("AAPL", 100), day({ last: null, lapsed: "alpaca: the stream closed" })).lapsed).toBe("alpaca: the stream closed");
  expect(offWords(withDay(row("AAPL", 100), day({})))).toBe("");
});

test("a flag shows in the list before the kernel answers its post, and a refusal takes it back", async () => {
  const node = "desk/D/watchlist";
  const flags = () => (queryClient.getQueryData(["read", node]) as { flags: Record<string, string> }).flags;
  queryClient.setQueryData(["read", node], { name: "Main", rows: [], flags: { "equity:AAPL": "red" } });
  const answers: ((status: number) => void)[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL) =>
    String(input).startsWith("/verb/")
      ? new Promise<Response>((done) => answers.push((status) => done(Response.json(status === 200 ? { node } : { error: "declined" }, { status }))))
      : Response.json({ error: "no_node" }, { status: 404 })) as typeof fetch;
  const asked = () => until(() => answers.length > 0);
  try {
    const refused = flagRow(node, "equity:MSFT", "blue");
    expect(flags()).toEqual({ "equity:AAPL": "red", "equity:MSFT": "blue" });
    await asked();
    answers.shift()!(409);
    expect((await refused).status).toBe(409);
    expect(flags()).toEqual({ "equity:AAPL": "red" });
    const unflagged = flagRow(node, "equity:AAPL", null);
    expect(flags()).toEqual({});
    await asked();
    answers.shift()!(200);
    expect((await unflagged).status).toBe(200);
    expect(flags()).toEqual({});
  } finally {
    globalThis.fetch = real;
    queryClient.clear();
  }
});

test("a list's remove, clear, unflag all and rename show in the cache before the kernel answers, and a refusal restores them", async () => {
  const node = "desk/d/watchlist";
  const list = () => ({
    name: "Main",
    lists: [{ name: "Main", symbols: 2 }, { name: "Other", symbols: 0 }],
    flags: { "equity:AAPL": "red" },
    columns: [],
    logo: true,
    show: "symbol",
    rows: [row("AAPL", 1), row("MSFT", 2)],
  });
  type Held = ReturnType<typeof list>;
  const held = () => queryClient.getQueryData(["read", node]) as Held;
  const names = (one: Held) => [one.name, ...one.lists.map((l) => l.name)];
  const cases: [() => Promise<unknown>, (one: Held) => unknown, unknown, unknown][] = [
    [() => removeRow(node, "equity:AAPL"), (one) => one.rows.map((r) => r.symbol), ["equity:MSFT"], ["equity:AAPL", "equity:MSFT"]],
    [() => clearRows(node), (one) => one.rows.length, 0, 2],
    [() => unflagAll(node), (one) => Object.keys(one.flags), [], ["equity:AAPL"]],
    [() => renameList(node, "Core"), names, ["Core", "Core", "Other"], ["Main", "Main", "Other"]],
    [() => renameList(node, "Core", "Other"), names, ["Main", "Main", "Core"], ["Main", "Main", "Other"]],
  ];
  for (const [post, read, shown, back] of cases)
    await withPending(async (answer) => {
      for (const status of [200, 409]) {
        queryClient.setQueryData(["read", node], list());
        const sent = post();
        expect(read(held())).toEqual(shown);
        await answer(status);
        await sent;
        expect(read(held())).toEqual(status === 200 ? shown : back);
      }
    });
  // Unread: nothing is made of it.
  await withPending(async () => {
    void removeRow(node, "equity:AAPL");
    expect(queryClient.getQueryData(["read", node])).toBeUndefined();
  });
});

test("fitting: whole columns leave in order Ext, Chg, Vol, Chg% when the pane leaves Symbol less than its minimum; Last never leaves", () => {
  const four: Column[] = ["last", "change", "change_pct", "ext"];
  const all: Column[] = ["last", "change", "change_pct", "volume", "ext"];
  expect(fitting(four, 0)).toEqual(four);
  for (const [width, shown] of [
    [306, four],
    [305, ["last", "change", "change_pct"]],
    [256, ["last", "change", "change_pct"]],
    [255, ["last", "change_pct"]],
    [200, ["last", "change_pct"]],
    [199, ["last"]],
    [100, ["last"]],
  ] as [number, Column[]][])
    expect(fitting(four, width)).toEqual(shown);
  // A list with a longer ticker keeps the room it needs: Chg leaves before BTC/USD is cut.
  const btc = symbolRoom(["SPY", "BTC/USD"]);
  expect(fitting(four, 290, btc)).toEqual(["last", "change", "change_pct"]);
  expect(fitting(four, 289, btc)).toEqual(["last", "change_pct"]);
  expect(symbolRoom(["SPY", "F"])).toBe(symbolRoom([]));
  expect(symbolRoom(["SPY 19 Dec 600 C"])).toBe(btc);
  expect(fitting(all, 366)).toEqual(all);
  expect(fitting(all, 240)).toEqual(["last", "change_pct"]);
  expect(fitting(all, 260)).toEqual(["last", "change_pct", "volume"]);
  expect(fitting(all, 259)).toEqual(["last", "change_pct"]);
  expect(fitting(["volume", "ext"], 180)).toEqual(["volume"]);
  expect(fitting(["ext", "change_pct", "last"], 245)).toEqual(["change_pct", "last"]);
  // An added column leaves before any figure, the last added first.
  const tool = (column: string) => ({ tool: { table: "t", column } });
  const [gap, rank] = [tool("gap"), tool("rank")];
  expect(fitting(["last", "change_pct", gap, rank], 328)).toEqual(["last", "change_pct", gap, rank]);
  expect(fitting(["last", "change_pct", gap, rank], 327)).toEqual(["last", "change_pct", gap]);
  expect(fitting(["last", "change_pct", gap, rank], 263)).toEqual(["last", "change_pct"]);
});
