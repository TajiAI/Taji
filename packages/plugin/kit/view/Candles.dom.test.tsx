// `Candles` over faked reads: which bars it draws and where, each level's line and name, the arrow keys bar to bar, and its words where it draws none.
import { afterAll, beforeEach, expect, setSystemTime, test } from "bun:test";
import { useState } from "react";
import { setProviders } from "@taji/kit/link/forms";
import { answered, mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import type { RowsBody } from "../../index";
import type { Tone } from "./Levels";

registerDom();
const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { barsArrow, dayQuotesArrow, install, live, PaneShown, queryClient, sent } = await import("../../test");
const { Card } = await import("./parts");
const { Candles } = await import("./Candles");

// happy-dom lays nothing out: the plot reads its size from this observer.
let width = 400;
globalThis.ResizeObserver = class {
  constructor(private seen: ResizeObserverCallback) {}
  observe() {
    this.seen([{ contentRect: { width, height: 240 } } as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
};
const [UP, DOWN] = ["#00aa00ff", "#aa0000ff"];
document.head.appendChild(document.createElement("style")).textContent = `.chart-box { --up: ${UP}; --down: ${DOWN} }`;

/** Mon, Sep 21 2026, 1:00 PM in New York. */
const NOW = 1_790_010_000;
const DAY = 86_400;
const TODAY = Math.floor(NOW / DAY) * DAY;
const real = globalThis.fetch;
beforeEach(() => {
  width = 400;
  install();
  setSystemTime(NOW * 1000);
  setProviders([{ id: "yahoo", name: "Yahoo Finance" }]);
  sent.length = 0;
  queryClient.clear();
  queryClient.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  globalThis.fetch = (async () => Response.json({ error: "not_found" }, { status: 404 })) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
  setSystemTime();
  setProviders([]);
});

type Ohlc = [open: string | null, high: string, low: string, close: string];
const NVDA = { symbols: "equity:NVDA", timeframe: "D" };
const serve = (product: string, words: Record<string, string>, rows: Record<string, unknown>[], more: Partial<RowsBody> = {}) =>
  queryClient.setQueryData(["read", `get/${product}?${new URLSearchParams(words)}`], { rows, provider: "yahoo", lapsed: null, lost: 0, ...more });
/** A bar every `step` seconds, the last at `end`. */
const bars = (list: Ohlc[], words: Record<string, string> = NVDA, { step = DAY, end = TODAY } = {}) =>
  serve("bars", words, list.map(([open, high, low, close], i) => ({ symbol: words.symbols, start_dt: end - (list.length - 1 - i) * step, open, high, low, close, provider: "yahoo" })));
const level = (label: string, column: string, tone?: Tone) => ({ label, tone, value: { product: "details", words: { symbols: "equity:NVDA" }, column } });
const details = (figures: Record<string, string | null>) => serve("details", { symbols: "equity:NVDA" }, [{ symbol: "equity:NVDA", provider: "yahoo", ...figures }]);
const draw = (node: React.ReactNode) =>
  mountIn(
    <QueryClientProvider client={queryClient}>
      <PaneShown value>{node}</PaneShown>
    </QueryClientProvider>,
  );
async function refuse(product: string, reason: string) {
  const asked = () => sent.find((one) => one.type === "get" && one.product === product);
  await until(() => asked() !== undefined);
  await act(async () => live().frame({ type: "error", id: asked()!.id, status: 422, error: { error: "not_served", reason } }));
  await answered(queryClient);
}
const tiles = (host: HTMLElement) => [...host.querySelectorAll<HTMLElement>(".chart-tile")];
const paths = (host: HTMLElement) => [...host.querySelectorAll("path")].map((path) => [path.getAttribute("fill"), path.getAttribute("stroke"), path.getAttribute("d")]);
const notes = (host: HTMLElement) => [...host.querySelectorAll("p")].map((line) => line.textContent);
const key = (host: HTMLElement) => [...host.querySelectorAll('[data-eid="view.candles.level"]')].map((one) => one.textContent);
const lines = (host: HTMLElement) => [...host.querySelectorAll<HTMLElement>('[data-eid="view.candles.line"]')];
const axis = (host: HTMLElement, at: number) => [...host.querySelectorAll('[data-eid="view.axis"]')[at]!.children].map((one) => one.textContent);

test("each bar is a wick and a body in its side's colour, one that closed where it opened a line a pixel high, each with a tip of its own", async () => {
  bars([["10", "14", "6", "12"], ["12", "13", "7", "8"], ["8", "10", "8", "8"]]);
  const host = await draw(<Candles of={{ product: "bars", words: NVDA }} />);
  // 6 to 14 and 4% more at each end over 240 px, three bars across 400.
  const at = (price: number) => Math.round(((14.32 - price) / 8.64) * 240);
  const [fills, wicks] = [paths(host).slice(0, 2), paths(host).slice(2)];
  expect(fills).toEqual([
    [UP, null, `M59 ${at(12)}L74 ${at(12)}L74 ${at(10)}L59 ${at(10)}ZM326 ${at(8)}L341 ${at(8)}L341 ${at(8) + 1}L326 ${at(8) + 1}Z`],
    [DOWN, null, `M193 ${at(12)}L208 ${at(12)}L208 ${at(8)}L193 ${at(8)}Z`],
  ]);
  expect(wicks.map(([, stroke, d]) => [stroke, d!.match(/M/g)!.length])).toEqual([[UP, 2], [DOWN, 1]]);
  expect(tiles(host).map((tile) => tile.getAttribute("aria-label"))).toEqual([
    "Date Sep 19, Open 10.00, High 14.00, Low 6.00, Close 12.00",
    "Date Sep 20, Open 12.00, High 13.00, Low 7.00, Close 8.00",
    "Date Sep 21, Open 8.00, High 10.00, Low 8.00, Close 8.00",
  ]);
  expect(tiles(host).map((tile) => [tile.style.top, tile.style.height])).toEqual(Array(3).fill(["0px", "240px"]));
  expect(notes(host)).toEqual(["NVDA, Sep 19 to Sep 21", "Yahoo Finance"]);
  expect(axis(host, 1)).toEqual(["Sep 19", "Sep 20", "Sep 21"]);
});

test("the arrow keys walk bar to bar from one tab stop, the newest bar", async () => {
  bars([["10", "14", "6", "12"], ["12", "13", "7", "8"], ["8", "10", "8", "9"]]);
  const host = await draw(<Candles of={{ product: "bars", words: NVDA }} />);
  expect(tiles(host).map((tile) => tile.tabIndex)).toEqual([-1, -1, 0]);
  await act(async () => tiles(host)[0]!.focus());
  await press(document.activeElement!, "ArrowRight");
  await press(document.activeElement!, "ArrowRight");
  expect(document.activeElement).toBe(tiles(host)[2]!);
  await press(document.activeElement!, "ArrowLeft");
  expect(document.activeElement).toBe(tiles(host)[1]!);
  expect(host.querySelector(".chart-tip")!.textContent).toBe("DateSep 20Open12.00High13.00Low7.00Close8.00");
  expect(host.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
});

test("of more than 260 bars the newest are drawn and the caption says so; a bar with no price is none of them", async () => {
  bars([...Array.from({ length: 400 }, (_, i): Ohlc => [String(100 + i), String(101 + i), String(99 + i), String(100 + i)]), [null, "1", "1", "1"]]);
  const host = await draw(<Candles of={{ product: "bars", words: NVDA }} />);
  expect(tiles(host)).toHaveLength(260);
  expect(tiles(host)[0]!.getAttribute("aria-label")).toContain("Open 240.00");
  expect(notes(host)[0]).toBe("NVDA, Jan 4 to Sep 20 · The last 260 of 400 bars");
});

test("a level is a line in its tone named with its price, always inside the prices drawn; one nobody serves draws none and says why", async () => {
  bars([["10", "14", "6", "12"]]);
  details({ high_52w: "26", low_52w: "6", target: null });
  const refused = { label: "Pivot", value: { product: "statistics", words: { symbols: "equity:NVDA" }, column: "price" } };
  const host = await draw(<Candles of={{ product: "bars", words: NVDA }} levels={[level("52-week high", "high_52w", "accent"), level("52-week low", "low_52w"), level("Target", "target", "up"), refused]} />);
  await refuse("statistics", "no linked provider serves statistics");
  expect(key(host)).toEqual(["52-week high 26.00", "52-week low 6.00", "Target not served", "Pivot not served"]);
  expect([...host.querySelectorAll('[data-eid="view.candles.level"] [data-tip]')].map((one) => one.getAttribute("data-tip"))).toEqual(["No linked provider serves statistics"]);
  expect(lines(host).map((line) => [line.dataset.tone, Number.parseFloat(line.style.top).toFixed(2)])).toEqual([["accent", "3.70"], ["muted", "96.30"]]);
  expect(tiles(host)).toHaveLength(1);
  expect(host.querySelectorAll('[data-eid="view.by"]')).toHaveLength(1);
});

test("a level that streams moves its line and its price, and draws no bar again while it stays among them", async () => {
  bars([["10", "14", "6", "12"], ["12", "13", "7", "8"]]);
  const host = await draw(<Candles of={{ product: "bars", words: NVDA }} levels={[{ label: "Last", tone: "blue", value: { product: "quotes", words: { symbols: "equity:NVDA" }, column: "last" } }]} />);
  expect([key(host), lines(host)]).toEqual([["Last …"], []]);
  const quote = async (last: string) => {
    const stream = () => sent.findLast((one) => one.type === "stream");
    await until(() => stream() !== undefined);
    const day = { symbol: "NVDA", last, change_pct: null, as_of: NOW, prev_close: null, change: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: null, ask: null, bid_size: null, ask_size: null };
    await act(async () => live().frame({ type: "rows", id: stream()!.id, history: false }, dayQuotesArrow([day as never])));
  };
  await quote("10");
  const [was, drawn] = [lines(host)[0]!.style.top, paths(host)];
  await quote("12");
  expect(key(host)).toEqual(["Last 12.00"]);
  expect(lines(host)[0]!.style.top).not.toBe(was);
  expect(paths(host)).toEqual(drawn);
  await quote("20");
  expect(paths(host)).not.toEqual(drawn);
});

test("one bar whose prices are all the same is drawn halfway up", async () => {
  bars([["50", "50", "50", "50"]]);
  const host = await draw(<Candles of={{ product: "bars", words: NVDA }} />);
  expect(paths(host)[0]).toEqual([UP, null, "M193 120L208 120L208 121L193 121Z"]);
  expect(notes(host)[0]).toBe("NVDA, Sep 21");
});

test("bars within the day are told apart by their clock, over several days by both", async () => {
  const hourly = { symbols: "equity:NVDA", timeframe: "1h" };
  bars(Array.from({ length: 30 }, (): Ohlc => ["10", "14", "6", "12"]), hourly, { step: 3_600, end: NOW - 3_600 });
  const host = await draw(<Candles of={{ product: "bars", words: hourly }} />);
  expect(tiles(host).slice(-2).map((tile) => tile.getAttribute("aria-label")!.split(", Open")[0])).toEqual(["Date Mon, Sep 21 · 11:00 AM", "Date Mon, Sep 21 · 12:00 PM"]);
});

test("a price prints at its symbol's own decimals", async () => {
  const euro = { symbols: "future:6EZ6", timeframe: "D" };
  bars([["1.08525", "1.0861", "1.084", "1.0855"]], euro);
  const host = await draw(<Candles of={{ product: "bars", words: euro }} />);
  expect(tiles(host)[0]!.getAttribute("aria-label")).toBe("Date Sep 21, Open 1.08525, High 1.0861, Low 1.084, Close 1.0855");
});

test("it says so while it reads, where nothing is served and where there are no bars, and never a level alone", async () => {
  details({ high_52w: "26" });
  const words = { ...NVDA, limit: "5" };
  const host = await draw(<Candles of={{ product: "bars", words }} levels={[level("52-week high", "high_52w")]} />);
  expect(host.querySelector("[role=status]")!.textContent).toBe("Reading the chart…");
  await refuse("bars", "no linked provider serves bars");
  expect([...host.querySelectorAll(".unserved p")].map((line) => line.textContent)).toEqual(["The chart is not served by your linked providers", "No linked provider serves bars"]);
  expect(host.querySelector('[data-eid="view.by"]')).toBeNull();
  bars([]);
  const none = await draw(<Candles of={{ product: "bars", words: NVDA }} />);
  expect(none.textContent).toBe("No bars for NVDA");
});

test("several symbols are refused by name and nothing is asked", async () => {
  const host = await draw(<Candles of={{ product: "bars", words: { symbols: "equity:SPY,equity:QQQ", timeframe: "D" } }} />);
  expect(host.textContent).toBe("Candles draw one symbol, not SPY, QQQ");
  expect(sent.filter((one) => one.type === "get")).toEqual([]);
});

test("a spread is one symbol: its bars are drawn, and followed by its own price", async () => {
  const spread = { symbols: "spread:buy:1:SPY261218C00500000,sell:1:SPY261218C00505000", timeframe: "D" };
  bars([["2.1", "2.4", "2", "2.3"]], spread);
  const host = await draw(<Candles of={{ product: "bars", words: spread }} />);
  expect(tiles(host)).toHaveLength(1);
  await until(() => sent.some((one) => one.type === "stream"));
  expect(sent.filter((one) => one.type === "stream").map((one) => one.symbols)).toEqual([[spread.symbols]]);
  const beside = await draw(<Candles of={{ product: "bars", words: { symbols: `equity:SPY,${spread.symbols}` } }} />);
  expect(beside.textContent).toStartWith("Candles draw one symbol, not SPY, buy:1:SPY261218C00500000,sell:1:SPY261218C00505000");
});

test("another symbol's words keep no bar of the last one's, and the same symbol's dim them until theirs are in; a card's foot says whose once", async () => {
  bars([["10", "14", "6", "12"]]);
  details({ high_52w: "26" });
  let ask = (_: Record<string, string>) => {};
  function Asked() {
    const [words, set] = useState<Record<string, string>>(NVDA);
    ask = set;
    return (
      <Card title="Bars">
        <Candles of={{ product: "bars", words }} levels={[level("52-week high", "high_52w")]} />
      </Card>
    );
  }
  const host = await draw(<Asked />);
  expect([...host.querySelectorAll('[data-eid="view.by"]')].map((line) => line.textContent)).toEqual(["Yahoo Finance"]);
  await act(async () => ask({ ...NVDA, limit: "9" }));
  expect(host.querySelector(".vw-held")!.querySelectorAll(".chart-tile")).toHaveLength(1);
  await act(async () => ask({ symbols: "equity:AMD", timeframe: "D" }));
  expect(tiles(host)).toEqual([]);
  expect(host.querySelector("[role=status]")!.textContent).toBe("Reading the chart…");
});

test("a read the kernel cut at its page says once that bars are missing, never that its own are the last", async () => {
  const words = { symbols: "equity:NVDA", timeframe: "5m", from: "2026-01-02" };
  const of = { product: "bars", words };
  const host = await draw(<><Candles of={of} /><Card title="Bars"><Candles of={of} /></Card></>);
  const ask = () => sent.find((one) => one.type === "get" && one.product === "bars");
  await until(() => ask() !== undefined);
  const t = Array.from({ length: 5_000 }, (_, i) => Date.UTC(2026, 0, 2, 14, 30) / 1000 + i * 300);
  const all = (n: number) => t.map(() => n);
  await act(async () => live().frame({ type: "rows", id: ask()!.id, cursor: "abc" }, barsArrow({ parts: [{ symbol: "NVDA", provider: "yahoo", rows: { timeframe: "5m", t, o: all(10), h: all(12), l: all(9), c: all(11), v: all(1) } }] }, new URLSearchParams(words))));
  await answered(queryClient);
  const line = "Yahoo Finance · Jan 19 · Only the first 5,000 bars: ask for fewer";
  expect([...host.querySelectorAll('[data-eid="view.by"]')].map((one) => one.textContent)).toEqual([line, line]);
  expect(host.textContent).not.toContain("The last");
});

for (const [n, px] of [[252, 160], [100, 290]] as const)
  test(`no pixel column is painted by two candles: ${n} bars on ${px} px`, async () => {
    width = px;
    bars(Array.from({ length: n }, (_, i): Ohlc => (i % 2 ? ["10", "14", "6", "12"] : ["12", "14", "6", "10"])));
    const host = await draw(<Candles of={{ product: "bars", words: NVDA }} />);
    // Each body is `M left top L right top …`.
    const columns = paths(host).filter(([fill]) => fill !== "none").flatMap(([, , d]) => [...d!.matchAll(/M([\d.]+) [\d.]+L([\d.]+) /g)]).flatMap(([, from, to]) => Array.from({ length: Number(to) - Number(from) }, (_, i) => Number(from) + i));
    expect(columns.length).toBeGreaterThan(90);
    expect(columns.length).toBe(new Set(columns).size);
    expect(tiles(host)).toHaveLength(n);
  });

test("bars that share a pixel column are one candle: the first's open, the last's close, the highest high and the lowest low", async () => {
  width = 1;
  bars([["10", "11", "9", "9"], ["9", "14", "8", "13"], ["13", "13", "6", "12"]]);
  const host = await draw(<Candles of={{ product: "bars", words: NVDA }} />);
  const at = (price: number) => ((14.32 - price) / 8.64) * 240;
  expect(paths(host)).toEqual([
    [UP, null, `M0 ${Math.round(at(12))}L1 ${Math.round(at(12))}L1 ${Math.round(at(10))}L0 ${Math.round(at(10))}Z`],
    ["none", UP, `M0.5 ${at(14)}L0.5 ${at(6)}`],
  ]);
});

for (const [words, said] of [
  [{ timeframe: "5m" }, "NVDA, 5m, Sep 21"],
  [{ timeframe: "W" }, "NVDA, 1W, Sep 21"],
  [{ timeframe: "1d" }, "NVDA, Sep 21"],
  [{ timeframe: "D", style: "heikin" }, "NVDA, 1D Heikin Ashi, Sep 21 · Worked-out prices"],
  [{ timeframe: "1h", style: "point_figure", box: "1" }, "NVDA, 1h Point & figure, Sep 21 · Worked-out prices"],
] as const)
  test(`the caption says which bars they are, as the chart does: ${Object.values(words).join(" ")}`, async () => {
    const asked = { symbols: "equity:NVDA", ...words };
    bars([["10", "14", "6", "12"]], asked);
    const host = await draw(<Candles of={{ product: "bars", words: asked }} />);
    expect(notes(host)[0]).toBe(said);
  });
