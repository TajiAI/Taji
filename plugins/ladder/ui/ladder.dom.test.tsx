// The ladder in a DOM across renders: its pending frame, then its view answering, draws the whole ladder with every hook in
// the same order (a hook after the frame's early return threw "Rendered more hooks" and left the pane empty); and its
// last off the market socket, which a lapsed print or a delayed quote never is.
import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { answerSettings, registerDom } from "@taji/kit/test/dom";
import { install } from "@taji/plugin/test";

registerDom();
install();
globalThis.ResizeObserver = class {
  observe() {}
  disconnect() {}
  unobserve() {}
} as unknown as typeof ResizeObserver;
/** Every POST the page makes: a staged draft is one. */
const posted: string[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  if (init?.method === "POST") posted.push(String(url));
  return new Response(JSON.stringify({ error: "not_found" }), { status: 404 });
}) as unknown as typeof fetch;
answerSettings();
const { barsArrow, dayQuotesArrow, live, ROW_ARROWS, sent } = await import("@taji/plugin/test");
const { previewTrading } = await import("@taji/plugin/window");
const { DEFAULT_ZONE } = await import("@taji/plugin");
const { TRADING } = await import("@taji/plugin/window");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Ladder } = await import("./Ladder");

const CHART = "desk/d/chart/1";
const AAPL = { symbol: "equity:AAPL", timeframe: "1D", instrument: { class: "equity", price_format: "decimal", trades_as: { Equity: { symbol: "AAPL" } }, facts: { ticks: [{ from: "0", increment: "0.01" }], qty_step: "1", min_qty: "1" } } };

test("a pending view's frame, then the view answering, draws the whole ladder", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/1" />
      </QueryClientProvider>,
    ),
  );
  expect(document.querySelector('[data-eid="ladder"][data-pending]')).not.toBeNull();
  await act(async () => {
    client.setQueryData(["read", `${CHART}/view`], AAPL);
    await new Promise((done) => setTimeout(done, 0));
  });
  expect(document.querySelector('[data-eid="ladder.symbol"]')).not.toBeNull();
  await act(async () => root.unmount());
});

const PAPER = { id: "sim_paper_1", brokerage: "sim", alias: "Paper", tail: "1", live: false, bound: true, state: "bound", classes: ["equity"] };
const settle = () => act(async () => void (await new Promise((done) => setTimeout(done, 20))));
const streamId = (product: string) => sent.findLast((one) => one.type === "stream" && one.product === product)!.id;
const print = (price: string) => live().frame({ type: "rows", id: streamId("trades"), history: false }, ROW_ARROWS["get/trades"]({ rows: [{ symbol: "AAPL", price, size: "1" }] }));
const lapse = () => live().frame({ type: "status", id: streamId("trades"), liveness: "disconnected", error: "feed lapsed" });
const quote = (last: string, book_ts?: number) =>
  live().frame({ type: "rows", id: streamId("quotes"), history: false }, dayQuotesArrow([{ symbol: "AAPL", last, last_ts: 1_790_000_000, book_ts, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: "94.99", ask: "95.01" }]));
const delayed = () => live().frame({ type: "status", id: streamId("quotes"), symbol: "AAPL", provider: "massive", liveness: "delayed", delay_s: 900 });
const stale = () => live().frame({ type: "status", id: streamId("quotes"), symbol: "AAPL", provider: "massive", liveness: "stale", delay_s: null });
const close = (c: number) => live().frame({ type: "rows", id: streamId("bars"), history: true, load: true }, barsArrow({ parts: [{ symbol: "AAPL", rows: { t: [1_790_000_000], o: [c], h: [c], l: [c], c: [c], v: [1] } }] }, new URLSearchParams({ timeframe: "1D" })));
const lastRow = () => document.querySelector<HTMLElement>('[data-eid="ladder.row"][data-last]');

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  unmount = async () => {};
});

/** The ladder on AAPL over a paper row, One-click trading on, unmounted after the test. */
async function mounted() {
  previewTrading({ ...TRADING, one_click: true });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], AAPL);
  client.setQueryData(["read", "ui"], { stage: "paper" });
  client.setQueryData(["read", "link"], { accounts: [PAPER] });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/1" />
      </QueryClientProvider>,
    ),
  );
  await settle();
  unmount = async () => {
    await act(async () => root.unmount());
    previewTrading(null);
    posted.length = 0;
  };
}

test("a lapsed print gives way to the live quote's last", async () => {
  await mounted();
  await act(async () => (print("100.00"), quote("95.00")));
  await settle();
  expect(lastRow()?.dataset.price).toBe("100.00");
  await act(async () => lapse());
  await settle();
  expect(document.querySelector('[data-eid="ladder.last"]')?.textContent).toBe("95.00");
  expect(lastRow()?.dataset.price).toBe("95.00");
  expect(document.querySelector('[data-eid="ladder.last_off"]')).toBeNull();
});

test("with no live last the ladder sits on the bar's close, its last row says why, and a one-click bar sends nothing", async () => {
  await mounted();
  await act(async () => (close(97), quote("95.00"), delayed()));
  await settle();
  expect(lastRow()?.dataset.price).toBe("97.00");
  expect(lastRow()?.querySelector('[data-eid="ladder.last_delayed"]')).not.toBeNull();
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="ladder.bid"]')!.click());
  await settle();
  expect(posted).toEqual([]);
  expect(document.querySelector(".dm-said")?.textContent).toBe("No live last price");
  // A live print is the last again; once it lapses, the row says so in the kernel's words.
  await act(async () => print("100.00"));
  await settle();
  expect(lastRow()?.dataset.price).toBe("100.00");
  expect(lastRow()?.querySelector(".chip")).toBeNull();
  await act(async () => lapse());
  await settle();
  expect(lastRow()?.dataset.price).toBe("97.00");
  expect(lastRow()?.querySelector('[data-eid="ladder.last_off"]')?.getAttribute("data-tip")).toBe("feed lapsed");
});

test("a stale quote is not a live last: the ladder sits on the bar's close, dims the price, and a one-click bar sends nothing", async () => {
  await mounted();
  await act(async () => (close(97), quote("95.00")));
  await settle();
  expect(lastRow()?.dataset.price).toBe("95.00");
  expect(document.querySelector('[data-eid="ladder.last"]')?.hasAttribute("data-off")).toBe(false);
  await act(async () => stale());
  await settle();
  expect(lastRow()?.dataset.price).toBe("97.00");
  expect(document.querySelector('[data-eid="ladder.last"]')?.hasAttribute("data-off")).toBe(true);
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="ladder.bid"]')!.click());
  await settle();
  expect(posted).toEqual([]);
  expect(document.querySelector(".dm-said")?.textContent).toBe("No live last price");
});

test("the last price's tip names the time the vendor dated the quote, in the display zone", async () => {
  await mounted();
  await act(async () => quote("95.00"));
  await settle();
  expect(document.querySelector('[data-eid="ladder.last"]')?.getAttribute("data-tip")).toBeNull();
  await act(async () => quote("95.00", 1_790_000_042));
  await settle();
  const clock = new Intl.DateTimeFormat("en-GB", { timeZone: DEFAULT_ZONE, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(1_790_000_042_000);
  expect(document.querySelector('[data-eid="ladder.last"]')?.getAttribute("data-tip")).toBe(`Quote at ${clock}`);
});

test("the rows hold under the pointer while the last leaves them, and recentre on the last once it leaves", async () => {
  await mounted();
  await act(async () => print("100.00"));
  await settle();
  const rows = () => document.querySelector<HTMLElement>('[data-eid="ladder.rows"]')!;
  const shown = () => [...document.querySelectorAll<HTMLElement>('[data-eid="ladder.row"]')].map((row) => row.dataset.price);
  expect(shown()).toEqual(["100.00"]);
  // React derives enter and leave from `pointerover` and `pointerout`.
  await act(async () => void rows().dispatchEvent(new PointerEvent("pointerover", { bubbles: true })));
  await act(async () => print("110.00"));
  await settle();
  expect(shown()).toEqual(["100.00"]);
  await act(async () => void rows().dispatchEvent(new PointerEvent("pointerout", { bubbles: true })));
  await settle();
  expect(shown()).toEqual(["110.00"]);
});

test("a zoom change keeps drawing the old zoom's served rows until the new stream's first frame, then the new ones", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], AAPL);
  sent.length = 0;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/9" />
      </QueryClientProvider>,
    ),
  );
  const asks = () => sent.filter((one) => one.type === "stream" && one.product === "depth");
  const bids = () => [...document.querySelectorAll('[data-eid="ladder.bid"] .dm-size')].map((el) => el.textContent);
  const book = (size: string) => ROW_ARROWS["get/depth"]({ rows: [{ symbol: "AAPL", side: "bid", level: 0, price: "100.00", size, step: "0.01" }] });
  const trades = sent.find((one) => one.type === "stream" && one.product === "trades")!;
  await act(async () => {
    live().frame({ type: "rows", id: trades.id, history: false }, ROW_ARROWS["get/trades"]({ rows: [{ symbol: "AAPL", price: "100.00", size: "1" }] }));
    live().frame({ type: "rows", id: asks()[0]!.id, history: false }, book("11"));
  });
  expect(asks().map((one) => one.ticks)).toEqual([1]);
  expect(bids()).toEqual(["11"]);
  await act(async () => (document.querySelector('[data-eid="ladder.zoom_out"]') as HTMLElement).click());
  expect(asks().map((one) => one.ticks)).toEqual([1, 2]);
  expect(bids()).toEqual(["11"]);
  await act(async () => live().frame({ type: "rows", id: asks()[1]!.id, history: false }, book("30")));
  expect(bids()).toEqual(["30"]);
  await act(async () => root.unmount());
});

test("served rows draw on the kernel's grid, a row's step, not the DOM's own tick: no row between them is empty", async () => {
  // A pair with no served tick, last 0.9999: the DOM's own tick is 0.0001, the kernel folded on 0.01 at 5 ticks a row.
  const PAIR = { symbol: "crypto:XYZ-USD", timeframe: "1D", instrument: { class: "crypto", price_format: "decimal", facts: { qty_step: "1", min_qty: "1" } } };
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], PAIR);
  sent.length = 0;
  Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 168 });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/8" />
      </QueryClientProvider>,
    ),
  );
  for (let i = 0; i < 2; i++) await act(async () => (document.querySelector('[data-eid="ladder.zoom_out"]') as HTMLElement).click());
  const depth = sent.filter((one) => one.type === "stream" && one.product === "depth").at(-1)!;
  expect(depth.ticks).toBe(5);
  const trades = sent.find((one) => one.type === "stream" && one.product === "trades")!;
  const row = (side: string, price: string, size: string) => ({ symbol: "XYZ-USD", side, level: 0, price, size, step: "0.05" });
  await act(async () => {
    live().frame({ type: "rows", id: trades.id, history: false }, ROW_ARROWS["get/trades"]({ rows: [{ symbol: "XYZ-USD", price: "0.9999", size: "1" }] }));
    live().frame({ type: "rows", id: depth.id, history: false }, ROW_ARROWS["get/depth"]({ rows: [row("ask", "1.00", "3"), row("ask", "1.05", "4"), row("bid", "0.95", "7"), row("bid", "0.90", "9")] }));
  });
  const text = (el: Element, eid: string) => el.querySelector(`[data-eid="${eid}"] .dm-size`)?.textContent ?? null;
  const drawn = [...document.querySelectorAll('[data-eid="ladder.row"]')].map((el) => [(el as HTMLElement).dataset.price, text(el, "ladder.ask"), text(el, "ladder.bid")]);
  expect(drawn).toEqual([
    ["1.1500", null, null],
    ["1.1000", null, null],
    ["1.0500", "4", null],
    ["1.0000", "3", null],
    ["0.9500", null, "7"],
    ["0.9000", null, "9"],
    ["0.8500", null, null],
  ]);
  await act(async () => root.unmount());
  delete (HTMLElement.prototype as { clientHeight?: number }).clientHeight;
});
