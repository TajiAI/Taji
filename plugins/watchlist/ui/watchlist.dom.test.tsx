// The kernel's added columns: drawn after the figures in served order under their labels, a null cell empty, a refused
// one its refusal, a sort on raw values with nulls last, a remove row per column in the column menu, the label and table
// in a cell's stamps; and each row's company its own symbol's, whatever the order.
import { afterEach, expect, test } from "bun:test";
import { fixture as kernel, install } from "@taji/plugin/test";
import { setProviders } from "@taji/kit/link/forms";
import { press, registerDom, until } from "@taji/kit/test/dom";

registerDom();
let compact = false;
window.matchMedia = ((media: string) => ({ media, matches: compact && media.includes("max-width"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
const posted: { path: string; body: unknown }[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  if (String(url).startsWith("/verb/")) posted.push({ path: String(url), body: JSON.parse(String(init?.body ?? "null")) });
  return new Response("{}");
}) as unknown as typeof fetch;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Watchlist } = await import("./Watchlist");
const { queryOf } = await import("./hotlists");
const { dayQuotesArrow, live, sent } = await import("@taji/plugin/test");

setProviders([{ id: "one", name: "One Data" }, { id: "two", name: "Two Data" }]);
const PATH = "desk/d/watchlist";
type Node = { columns: unknown[]; rows: { symbol: string; added?: unknown[] }[] };
const FIXTURE = kernel("wire/desk-watchlist.json") as Node;
const TABLE = "6f1c2a40-5b7e-4d21-9a3c-0e8b7d5f4a12";

const realRect = Element.prototype.getBoundingClientRect;
const realObserver = globalThis.ResizeObserver;
let root: ReturnType<typeof createRoot> | null = null;
/** The watchlist `node` mounted with its grid `width` px wide: a measured pane fits its columns to it. */
async function mount(node: Node = FIXTURE, width = 640) {
  Element.prototype.getBoundingClientRect = function (this: Element) {
    return this.matches(".wl-grid") ? ({ x: 0, y: 0, left: 0, top: 0, width, height: 400, right: width, bottom: 400 } as DOMRect) : realRect.call(this);
  };
  globalThis.ResizeObserver = class {
    observe() {}
    disconnect() {}
    unobserve() {}
  } as unknown as typeof ResizeObserver;
  install();
  queryClient.setQueryData(["read", PATH], node);
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity } });
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () =>
    root!.render(
      <QueryClientProvider client={queryClient}>
        <Watchlist deskId="d" chart={null} />
      </QueryClientProvider>,
    ),
  );
  await until(() => document.querySelector('[data-eid="watchlist.row"]') !== null);
}
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
  queryClient.clear();
  posted.length = 0;
  compact = false;
  Element.prototype.getBoundingClientRect = realRect;
  globalThis.ResizeObserver = realObserver;
});

const heads = () => [...document.querySelectorAll(".wl-cols .wl-colname")].map((one) => one.textContent);
const row = (symbol: string) => document.querySelector(`[data-eid="watchlist.row"][data-symbol="${symbol}"]`)!;
const added = (symbol: string) => [...row(symbol).querySelectorAll('[data-eid="watchlist.added"]')];
const symbols = () => [...document.querySelectorAll('[data-eid="watchlist.row"]')].map((one) => one.getAttribute("data-symbol"));

test("a list carrying added columns mounts and draws them after the figures, in served order, under the kernel's labels", async () => {
  await mount();
  expect(heads()).toEqual(["Symbol", "Last", "Chg", "Chg%", "Ext", "Call wall", "Movers · Gap"]);
  expect(added("equity:AAPL").map((cell) => cell.textContent)).toEqual(["240", "10"]);
  const [product, tool] = added("equity:AAPL").map((cell) => cell.getAttribute("data-tip")!.split("\n"));
  expect(product![0]).toBe("Call wall");
  expect(product).toContain("From toy");
  expect(tool!.slice(0, 2)).toEqual(["Movers · Gap", `Table ${TABLE}`]);
});

test("the foot names each provider its rows are read from, once, and a row's tip its own by name", async () => {
  const by: Record<string, string> = { "equity:AAPL": "one", "crypto:BTC/USD": "two", "index:$SPX": "one" };
  await mount({ ...FIXTURE, rows: FIXTURE.rows.map((one) => ("section" in one ? one : { ...one, refused: null, source: by[one.symbol] ?? null })) });
  expect(document.querySelector('[data-eid="watchlist.source"]')?.textContent).toBe("One Data and Two Data");
  expect(row("crypto:BTC/USD").querySelector(".wl-live")?.getAttribute("data-tip")).toBe("Live from Two Data");
});

test("an added cell's tip names its provider, and Taji where the kernel worked it out", async () => {
  const cell = (provider: string) => ({ value: 1, provider, at_utc: 1_800_000_000 });
  await mount({ ...FIXTURE, rows: FIXTURE.rows.map((one) => (one.symbol === "equity:AAPL" ? { ...one, added: [cell("one"), cell("taji")] } : one)) });
  const [stated, worked] = added("equity:AAPL").map((one) => one.getAttribute("data-tip")!.split("\n"));
  expect(stated).toContain("From One Data");
  expect(worked).toContain("Worked out by Taji");
});

test("a null cell draws empty, never a dash or a zero", async () => {
  await mount();
  expect(added("continuous:ES.c.0").map((cell) => cell.textContent)).toEqual(["", ""]);
});

test("a refused product cell draws its refusal, the hub's words in its tip, not an empty cell", async () => {
  await mount();
  const [product] = added("index:$SPX");
  expect(product!.textContent).toBe("Unavailable");
  expect(product!.getAttribute("data-tip")!.split("\n")).toEqual(["Call wall", "toy serves no index toy-k7.levels"]);
});

test("a sort on an added column orders raw values, nulls last both ways", async () => {
  const value = (n: number) => ({ value: n, provider: null, at_utc: 1_800_000_000 });
  const cells: Record<string, unknown[]> = { "crypto:BTC/USD": [value(230), null], "index:$SPX": [value(250), null] };
  await mount({ ...FIXTURE, rows: FIXTURE.rows.map((one) => (cells[one.symbol] ? { ...one, added: cells[one.symbol] } : one)) });
  const callWall = () => [...document.querySelectorAll<HTMLButtonElement>(".wl-colname")].find((one) => one.textContent?.endsWith("Call wall"))!;
  await act(async () => callWall().click());
  // AAPL leads its own block; the Futures section's rows sort under it.
  expect(symbols()).toEqual(["equity:AAPL", "crypto:BTC/USD", "index:$SPX", "continuous:ES.c.0", "option:AAPL260925C00120000"]);
  await act(async () => callWall().click());
  expect(symbols()).toEqual(["equity:AAPL", "index:$SPX", "crypto:BTC/USD", "continuous:ES.c.0", "option:AAPL260925C00120000"]);
});

test("the column menu holds a remove row per added column, which posts watchlist/set with the list less that column", async () => {
  await mount();
  await press(document.querySelector('[data-eid="watchlist.more"]')!);
  await until(() => document.querySelector('[data-eid="watchlist.column.remove"]') !== null);
  const removes = [...document.querySelectorAll('[data-eid="watchlist.column.remove"]')];
  expect(removes.map((one) => one.textContent)).toEqual(["Remove Call wall", "Remove Movers · Gap"]);
  await press(removes[0]!);
  await until(() => posted.length === 1);
  expect(posted).toEqual([{ path: `/verb/${PATH}/set`, body: { columns: FIXTURE.columns.filter((_, i) => i !== 4) } }]);
});

test("a row whose quote the kernel marks delayed wears the D, named by its provider and delay; live again, none", async () => {
  await mount();
  await until(() => sent.some((one) => one.type === "stream" && one.product === "quotes" && (one.symbols as string[])?.includes("equity:AAPL")));
  const id = sent.findLast((one) => one.type === "stream" && one.product === "quotes" && (one.symbols as string[]).includes("equity:AAPL"))!.id;
  const mark = () => row("equity:AAPL").querySelector<HTMLElement>('[data-eid="watchlist.delayed"]');
  const day = dayQuotesArrow([{ symbol: "AAPL", last: "231.50", prev_close: "230.75", change: "0.75", change_pct: "0.3250", session: "regular", session_change: null, session_change_pct: null, next: null }]);
  await act(async () => live().frame({ type: "rows", id, history: false }, day));
  expect(mark()).toBeNull();
  await act(async () => live().frame({ type: "status", id, symbol: "AAPL", provider: "yahoo", liveness: "delayed", delay_s: 900 }));
  await until(() => mark() !== null);
  expect([mark()!.textContent, mark()!.getAttribute("aria-label")]).toEqual(["D", "Delayed data: yahoo is 15 min delayed"]);
  await act(async () => live().frame({ type: "status", id, symbol: "AAPL", provider: "yahoo", liveness: "live", delay_s: null }));
  await until(() => mark() === null);
});

const COMPANIES: Record<string, string> = { "equity:AAPL": "Apple Inc.", "equity:MSFT": "Microsoft Corporation" };
/** A list of AAPL then MSFT shown by name, each one's details read. */
async function named() {
  for (const [symbol, name] of Object.entries(COMPANIES)) queryClient.setQueryData(["read", `get/details?symbols=${encodeURIComponent(symbol)}`], { rows: [{ symbol, name }] });
  const stock = FIXTURE.rows.find((one) => one.symbol === "equity:AAPL")!;
  await mount({ ...FIXTURE, show: "name", columns: ["last"], rows: Object.keys(COMPANIES).map((symbol) => ({ ...stock, symbol, added: [] })) } as Node);
}
const companies = () => [...document.querySelectorAll('[data-eid="watchlist.row"]')].map((one) => [one.getAttribute("data-symbol"), Object.values(COMPANIES).filter((name) => one.textContent!.includes(name))]);

test("a list sorted another way keeps each symbol its own company's name", async () => {
  await named();
  const head = document.querySelector('[data-col="symbol"] button')!;
  await press(head);
  await press(head);
  expect(companies()).toEqual([["equity:MSFT", ["Microsoft Corporation"]], ["equity:AAPL", ["Apple Inc."]]]);
});

test.each([
  ["the window", false],
  ["the phone", true],
])("a hotlist on %s names the companies of the list's own symbols, and none on another", async (_, onPhone) => {
  compact = onPhone;
  await named();
  queryClient.setQueryData(["screener", queryOf("Percent Change Gainers", "US Exchanges")], { rows: ["ABCD", "MSFT"].map((symbol) => ({ symbol, item: `equity:${symbol}`, price: 4.12 })), provider: "one" });
  await press(document.querySelector('[data-eid="watchlist.lists"]')!);
  await until(() => document.querySelector(".wl-menu") !== null);
  await press([...document.querySelectorAll(".wl-menu [role=menuitem]")].find((one) => one.textContent!.startsWith("Open list"))!);
  await until(() => document.querySelector('[data-eid="watchlists.hotlists"]') !== null);
  await press(document.querySelector('[data-eid="watchlists.hotlists"]')!);
  await press(document.querySelector('[data-name="Percent Change Gainers"]')!);
  await until(() => symbols().includes("equity:ABCD"));
  expect(companies()).toEqual([["equity:ABCD", []], ["equity:MSFT", ["Microsoft Corporation"]]]);
});
