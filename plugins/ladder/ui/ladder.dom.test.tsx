// The ladder in a DOM across renders: its pending frame, then its view answering, draws the whole ladder with every hook in
// the same order (a hook after the frame's early return threw "Rendered more hooks" and left the pane empty); and its
// last off the market socket, which a lapsed print or a delayed quote never is.
import { afterEach, expect, jest, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fakeTimers } from "@taji/kit/test/clock";
import { answerSettings, registerDom, until } from "@taji/kit/test/dom";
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
const { barsArrow, bindShell, dayQuotesArrow, live, ROW_ARROWS, sent } = await import("@taji/plugin/test");
const { previewTrading } = await import("@taji/plugin/window");
const { DEFAULT_ZONE, PaneSource } = await import("@taji/plugin");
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
  await act(async () => client.setQueryData(["read", `${CHART}/view`], AAPL));
  await until(() => document.querySelector('[data-eid="ladder.symbol"]') !== null);
  expect(document.querySelector('[data-eid="ladder.symbol"]')).not.toBeNull();
  await act(async () => root.unmount());
});

const PAPER = { id: "sim_paper_1", brokerage: "sim", alias: "Paper", tail: "1", live: false, bound: true, state: "bound", classes: ["equity"] };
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

/** The ladder on AAPL over a paper row with its `orders`, One-click trading on, unmounted after the test. */
async function mounted(orders: unknown[] = []) {
  previewTrading({ ...TRADING, one_click: true });
  sent.length = 0;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], AAPL);
  client.setQueryData(["read", "ui"], { stage: "paper" });
  client.setQueryData(["read", "link"], { accounts: [PAPER] });
  client.setQueryData(["read", `trading/${PAPER.id}/orders?working=1`], { rows: orders });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/1" />
      </QueryClientProvider>,
    ),
  );
  await until(() => ["trades", "quotes", "bars"].every((product) => sent.some((one) => one.type === "stream" && one.product === product)));
  unmount = async () => {
    await act(async () => root.unmount());
    previewTrading(null);
    posted.length = 0;
  };
}

test("with no book the head names who serves the quote, live or late, and how late; a book, its own provider alone", async () => {
  await mounted();
  const head = () => document.querySelector<HTMLElement>('[data-eid="ladder.head"] [data-eid="ladder.source"]');
  expect(head()).toBeNull();
  await act(async () => (refuseBook("one: streams no equity depth"), quote("95.00")));
  expect(head()?.textContent).toBe("alpaca");
  await act(async () => delayed());
  expect([head()?.textContent, head()?.querySelector(".chip")?.getAttribute("data-tip")]).toEqual(["massiveD· Delayed 15m", "Delayed data: massive is 15 min delayed"]);
  await act(async () => live().frame({ type: "status", id: streamId("quotes"), symbol: "AAPL", provider: "massive", liveness: "live", delay_s: null }));
  expect(head()?.textContent).toBe("alpaca");
  await act(async () => (live().frame({ type: "status", id: streamId("depth"), symbol: "AAPL", provider: "deep", liveness: "live", delay_s: null }), bookOf(streamId("depth"), "11")));
  expect(head()?.textContent).toBe("deep");
});

test("past the close the head's live last reads beside its own move since that close, not the regular session's", async () => {
  await mounted();
  const night = { symbol: "AAPL", last: "95.00", last_ts: 1_790_000_000, prev_close: "97.00", change: "3.00", change_pct: "3.0928", session_close: "100.00", session: "overnight", session_change: "-5.00", session_change_pct: "-5.0000", next: null, bid: "94.99", ask: "95.01" };
  await act(async () => live().frame({ type: "rows", id: streamId("quotes"), history: false }, dayQuotesArrow([night])));
  expect(document.querySelector('[data-eid="ladder.last"]')?.textContent).toBe("95.00");
  expect(document.querySelector('[data-eid="ladder.change"]')?.textContent).toBe("−5.00 (−5.00%)");
  expect(document.querySelector('[data-eid="ladder.change"]')?.classList.contains("down")).toBe(true);
});

test("a lapsed print gives way to the live quote's last", async () => {
  await mounted();
  await act(async () => (print("100.00"), quote("95.00")));
  expect(lastRow()?.dataset.price).toBe("100.00");
  await act(async () => lapse());
  expect(document.querySelector('[data-eid="ladder.last"]')?.textContent).toBe("95.00");
  expect(lastRow()?.dataset.price).toBe("95.00");
  expect(document.querySelector('[data-eid="ladder.last_off"]')).toBeNull();
});

test("with no live last the ladder sits on the bar's close, its last row says why, and a one-click bar sends nothing", async () => {
  await mounted();
  await act(async () => (close(97), quote("95.00"), delayed()));
  expect(lastRow()?.dataset.price).toBe("97.00");
  expect(lastRow()?.querySelector('[data-eid="ladder.last_delayed"]')).not.toBeNull();
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="ladder.bid"]')!.click());
  expect(posted).toEqual([]);
  expect(document.querySelector(".dm-said")?.textContent).toBe("No live last price");
  // A live print is the last again; once it lapses, the row says so in the kernel's words.
  await act(async () => print("100.00"));
  expect(lastRow()?.dataset.price).toBe("100.00");
  expect(lastRow()?.querySelector(".chip")).toBeNull();
  await act(async () => lapse());
  expect(lastRow()?.dataset.price).toBe("97.00");
  expect(lastRow()?.querySelector('[data-eid="ladder.last_off"]')?.getAttribute("data-tip")).toBe("feed lapsed");
});

test("a delayed print is no live last: its rung and the head carry the prints' D, and a one-click bar sends nothing", async () => {
  await mounted();
  const late = () => live().frame({ type: "status", id: streamId("trades"), symbol: "AAPL", provider: "yahoo", liveness: "delayed", delay_s: 600 });
  await act(async () => (close(97), late(), print("100.00")));
  expect(lastRow()?.dataset.price).toBe("100.00");
  expect(lastRow()?.querySelector('[data-eid="ladder.last_delayed"]')?.getAttribute("aria-label")).toMatch(/is 10 min delayed$/);
  expect(document.querySelector('[data-eid="ladder.head"] [data-eid="ladder.source"]')?.textContent).toBe("yahooD· Delayed 10m");
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="ladder.bid"]')!.click());
  expect(posted).toEqual([]);
  expect(document.querySelector(".dm-said")?.textContent).toBe("No live last price");
  // Live prints again: the mark goes and the print is the live last.
  await act(async () => (live().frame({ type: "status", id: streamId("trades"), symbol: "AAPL", provider: "yahoo", liveness: "live", delay_s: null }), print("101.00")));
  expect(lastRow()?.dataset.price).toBe("101.00");
  expect(lastRow()?.querySelector(".chip")).toBeNull();
  expect(document.querySelector('[data-eid="ladder.head"] [data-eid="ladder.source"]')).toBeNull();
});

test("the head names a late book's own provider beside the late quote's", async () => {
  await mounted();
  await act(async () => (quote("95.00"), delayed(), live().frame({ type: "status", id: streamId("depth"), symbol: "AAPL", provider: "deep", liveness: "delayed", delay_s: 900 })));
  expect(document.querySelector('[data-eid="ladder.source"]')?.textContent).toBe("deep and massiveD· Delayed 15m");
});

test("a stale quote is not a live last: the ladder sits on the bar's close, dims the price, and a one-click bar sends nothing", async () => {
  await mounted();
  await act(async () => (close(97), quote("95.00")));
  expect(lastRow()?.dataset.price).toBe("95.00");
  expect(document.querySelector('[data-eid="ladder.last"]')?.hasAttribute("data-off")).toBe(false);
  await act(async () => stale());
  expect(lastRow()?.dataset.price).toBe("97.00");
  expect(document.querySelector('[data-eid="ladder.last"]')?.hasAttribute("data-off")).toBe(true);
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="ladder.bid"]')!.click());
  expect(posted).toEqual([]);
  expect(document.querySelector(".dm-said")?.textContent).toBe("No live last price");
});

test("the last price's tip names the time the vendor dated the quote, in the display zone", async () => {
  await mounted();
  await act(async () => quote("95.00"));
  expect(document.querySelector('[data-eid="ladder.last"]')?.getAttribute("data-tip")).toBeNull();
  await act(async () => quote("95.00", 1_790_000_042));
  const clock = new Intl.DateTimeFormat("en-GB", { timeZone: DEFAULT_ZONE, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(1_790_000_042_000);
  expect(document.querySelector('[data-eid="ladder.last"]')?.getAttribute("data-tip")).toBe(`Quote at ${clock}`);
});

test("the rows hold under the pointer while the last leaves them, and recentre on the last once it leaves", async () => {
  await mounted();
  await act(async () => print("100.00"));
  const rows = () => document.querySelector<HTMLElement>('[data-eid="ladder.rows"]')!;
  const shown = () => [...document.querySelectorAll<HTMLElement>('[data-eid="ladder.row"]')].map((row) => row.dataset.price);
  expect(shown()).toEqual(["100.00"]);
  // React derives enter and leave from `pointerover` and `pointerout`.
  await act(async () => void rows().dispatchEvent(new PointerEvent("pointerover", { bubbles: true })));
  await act(async () => print("110.00"));
  expect(shown()).toEqual(["100.00"]);
  await act(async () => void rows().dispatchEvent(new PointerEvent("pointerout", { bubbles: true })));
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

/** A depth frame of one bid and one ask around 100, each carrying `feed` and `confirmed` as the hub's held stage stamps them. */
const feedFrame = (feed: string | null, confirmed: number | null) => {
  const depth = sent.findLast((one) => one.type === "stream" && one.product === "depth")!;
  const row = (side: string, price: string) => ({ symbol: "AAPL", side, level: 0, price, size: "5", step: "0.01", feed, confirmed });
  live().frame({ type: "rows", id: depth.id, history: false }, ROW_ARROWS["get/depth"]({ rows: [row("bid", "99.99"), row("ask", "100.01")] }));
};
/** Room for seven rows, as the zoom test below gives its own. */
const tall = () => {
  Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 168 });
  return () => delete (HTMLElement.prototype as { clientHeight?: number }).clientHeight;
};
const cells = () => [...document.querySelectorAll<HTMLButtonElement>('[data-eid="ladder.bid"],[data-eid="ladder.ask"]')];
const stampNs = (agoS: number) => (Date.now() - agoS * 1000) * 1_000_000;

test("a stale book dims, shows its age, disables the cells and a click places nothing; a live frame restores both", async () => {
  const untall = tall();
  await mounted();
  await act(async () => (print("100.00"), quote("100.00")));
  await act(async () => feedFrame(null, null));
  expect(cells().length).toBeGreaterThan(0);
  expect(cells().every((cell) => !cell.disabled)).toBe(true);
  expect(document.querySelector('[data-eid="ladder.stale"]')).toBeNull();
  await act(async () => feedFrame("stale", stampNs(4)));
  const line = document.querySelector('[data-eid="ladder.stale"]');
  expect(line?.textContent).toMatch(/^The book is stale: last update [45] s ago$/);
  expect(document.querySelector('[data-eid="ladder.rows"]')?.hasAttribute("data-stale")).toBe(true);
  expect(cells().every((cell) => cell.disabled && cell.getAttribute("data-tip") === "The book is stale")).toBe(true);
  await act(async () => cells()[0]!.click());
  expect(posted).toEqual([]);
  await act(async () => feedFrame(null, null));
  expect(document.querySelector('[data-eid="ladder.stale"]')).toBeNull();
  expect(document.querySelector('[data-eid="ladder.rows"]')?.hasAttribute("data-stale")).toBe(false);
  expect(cells().length).toBeGreaterThan(0);
  expect(cells().every((cell) => !cell.disabled)).toBe(true);
  untall();
});

test("a live feed whose rows stop says how long the book has had no update, and still trades; a depth or trade row clears it", async () => {
  const untall = tall();
  await mounted();
  await act(async () => (print("100.00"), quote("100.00")));
  fakeTimers();
  try {
    const pass = (s: number) => act(async () => void jest.advanceTimersByTime(s * 1000));
    const said = () => document.querySelector('[data-eid="ladder.quiet"]')?.textContent;
    await act(async () => feedFrame(null, null));
    await pass(4);
    expect(said()).toBeUndefined();
    await pass(1);
    expect(said()).toBe("No book update for 5 s");
    // The streams' status changes nothing: only a row does.
    await act(async () => live().frame({ type: "status", id: streamId("depth"), symbol: "AAPL", provider: "massive", liveness: "live", delay_s: null }));
    await pass(55);
    expect(said()).toBe("No book update for 60 s");
    expect(cells().length).toBeGreaterThan(0);
    expect(cells().every((cell) => !cell.disabled)).toBe(true);
    await act(async () => print("100.01"));
    await pass(1);
    expect(said()).toBeUndefined();
    await pass(5);
    expect(said()).toMatch(/for [56] s$/);
    await act(async () => feedFrame(null, null));
    await pass(1);
    expect(said()).toBeUndefined();
  } finally {
    jest.useRealTimers();
    untall();
  }
});

test("a lost feed names the time the book is as of and refuses the same", async () => {
  const untall = tall();
  await mounted();
  await act(async () => (print("100.00"), quote("100.00")));
  await act(async () => feedFrame("lost", 1_790_000_042_000_000_000));
  const clock = new Intl.DateTimeFormat("en-GB", { timeZone: DEFAULT_ZONE, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(1_790_000_042_000);
  expect(document.querySelector('[data-eid="ladder.stale"]')?.textContent).toBe(`Feed lost: the book is as of ${clock}`);
  expect(cells().length).toBeGreaterThan(0);
  expect(cells().every((cell) => cell.disabled)).toBe(true);
  untall();
});

test("a behind feed says so and still trades", async () => {
  const untall = tall();
  await mounted();
  await act(async () => (print("100.00"), quote("100.00")));
  await act(async () => feedFrame("behind", stampNs(1)));
  expect(document.querySelector('[data-eid="ladder.behind"]')?.textContent).toBe("The feed is behind");
  expect(document.querySelector('[data-eid="ladder.rows"]')?.hasAttribute("data-stale")).toBe(false);
  expect(cells().length).toBeGreaterThan(0);
  expect(cells().every((cell) => !cell.disabled)).toBe(true);
  untall();
});

test("the ladder's depth stream message carries no composite: it reads one provider's book", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], AAPL);
  sent.length = 0;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Ladder deskId="d" chart={CHART} place="d/10" />
      </QueryClientProvider>,
    ),
  );
  await until(() => sent.some((one) => one.type === "stream" && one.product === "depth"));
  const depth = sent.filter((one) => one.type === "stream" && one.product === "depth");
  expect(depth.every((one) => !JSON.stringify(one).includes("composite"))).toBe(true);
  await act(async () => root.unmount());
});

test("the header names the one venue a book's scope states, and none otherwise", async () => {
  const untall = tall();
  await mounted();
  await act(async () => (print("100.00"), quote("100.00")));
  const depth = () => sent.findLast((one) => one.type === "stream" && one.product === "depth")!;
  const rows = () => ROW_ARROWS["get/depth"]({ rows: [{ symbol: "AAPL", side: "bid", level: 0, price: "99.99", size: "5", step: "0.01" }] });
  const venue = () => document.querySelector('[data-eid="ladder.venue"]')?.textContent ?? null;
  await act(async () => live().frame({ type: "rows", id: depth().id, history: false }, rows()));
  expect(venue()).toBeNull();
  await act(async () => live().frame({ type: "rows", id: depth().id, history: false, scope: { levels: null, venues: ["XNAS"] } } as never, rows()));
  expect(venue()).toBe("1 venue · XNAS");
  await act(async () => live().frame({ type: "rows", id: depth().id, history: false, scope: { levels: null, venues: ["XNAS", "ARCX"] } } as never, rows()));
  expect(venue()).toBeNull();
  untall();
});

/** Ladders on AAPL, one a pane, each pane's pick a provider (null Auto); `told` what each pane heard refused. */
async function panes(...picks: (string | null)[]) {
  sent.length = 0;
  const told: (Error | null)[] = [];
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", `${CHART}/view`], AAPL);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        {picks.map((provider, i) => (
          <PaneSource key={i} value={{ deskId: "d", paneId: i, product: "depth", provider, tell: ({ refusal }) => void told.push(refusal) }}>
            <Ladder deskId="d" chart={CHART} place={`d/pick-${i}`} />
          </PaneSource>
        ))}
      </QueryClientProvider>,
    ),
  );
  await until(() => ["depth", "trades", "quotes"].every((product) => sent.some((one) => one.type === "stream" && one.product === product)));
  unmount = () => act(async () => root.unmount());
  return told;
}
const asksOf = (product: string) => sent.filter((one) => one.type === "stream" && one.product === product);
const bookOf = (id: string, size: string) => live().frame({ type: "rows", id, history: false }, ROW_ARROWS["get/depth"]({ rows: [{ symbol: "AAPL", side: "bid", level: 0, price: "95.00", size, step: "0.01" }] }));
const drawn = () => document.querySelectorAll('[data-eid="ladder.row"]').length;

test("two ladders on one item with two pins make two depth streams, and the quote and prints beside them name no provider", async () => {
  await panes("one", "two");
  expect(asksOf("depth").map((one) => one.provider)).toEqual(["one", "two"]);
  expect([...asksOf("quotes"), ...asksOf("trades")].map((one) => "provider" in one)).toEqual([false, false]);
});

test("the head names who serves a live book, on Auto as on a pin", async () => {
  await panes(null);
  const mark = () => document.querySelector('[data-eid="ladder.source"]')?.textContent;
  expect(mark()).toBeUndefined();
  await act(async () => live().frame({ type: "status", id: streamId("depth"), symbol: "AAPL", provider: "deep", liveness: "live", delay_s: null }));
  await until(() => mark() !== undefined);
  expect(mark()).toBe("deep");
});

const refuseBook = (reason: string) => live().frame({ type: "error", id: streamId("depth"), status: 501, error: { error: "not_served", reason } });
const refusal = () => document.querySelector('[data-eid="ladder.refused"]')?.textContent ?? null;
const sized = () => document.querySelector('[data-eid="ladder.bid"] .dm-size')?.textContent ?? null;

test("a pin the book's stream refuses says why and draws no row, not the last book's nor the quote's; the pane hears it, and a taken stream draws again", async () => {
  const untall = tall();
  const told = await panes("one");
  await act(async () => (print("95.00"), quote("95.00"), bookOf(streamId("depth"), "11")));
  await until(() => sized() === "11");
  await act(async () => refuseBook("one: serves no equity depth"));
  await until(() => refusal() !== null);
  expect([drawn(), refusal()]).toEqual([0, "One: serves no equity depth"]);
  expect(told.map((one) => one?.constructor.name)).toContain("Refused");
  await act(async () => (live().frame({ type: "status", id: streamId("depth"), symbol: "AAPL", provider: "one", liveness: "live", delay_s: null }), bookOf(streamId("depth"), "12")));
  await until(() => sized() === "12");
  expect(refusal()).toBeNull();
  // A zoom asks the pin afresh: refused, it never falls back on the book of the zoom before.
  await act(async () => document.querySelector<HTMLElement>('[data-eid="ladder.zoom_out"]')!.click());
  expect(sized()).toBe("12");
  await act(async () => refuseBook("one: serves no equity depth"));
  await until(() => refusal() !== null);
  expect(drawn()).toBe(0);
  untall();
});

test("on Auto a book nobody linked streams says so with the way to link one, over the quote's best bid and ask; a source that streams it clears the line", async () => {
  const untall = tall();
  const opened: string[] = [];
  const unbind = bindShell({ openView: (view) => void opened.push(view) });
  const told = await panes(null);
  await act(async () => (print("95.00"), quote("95.00"), refuseBook("one: streams no equity depth; two: streams no equity depth")));
  await until(() => drawn() > 0);
  expect(refusal()).toBe("No linked source streams a book for AAPLLink a source");
  // The pane's own bar is a refused pick's.
  expect(told).toEqual([]);
  await act(async () => document.querySelector<HTMLElement>('[data-eid="ladder.link"]')!.click());
  expect(opened).toEqual(["connections"]);
  await act(async () => (live().frame({ type: "status", id: streamId("depth"), symbol: "AAPL", provider: "one", liveness: "live", delay_s: null }), bookOf(streamId("depth"), "12")));
  await until(() => sized() === "12");
  expect(refusal()).toBeNull();
  unbind();
  untall();
});

test("on Auto any other refusal of the book is said in the kernel's words", async () => {
  const untall = tall();
  await panes(null);
  await act(async () => (print("95.00"), quote("95.00"), live().frame({ type: "error", id: streamId("depth"), status: 502, error: { error: "vendor", reason: "one: the book stream closed" } })));
  await until(() => drawn() > 0);
  expect(refusal()).toBe("One: the book stream closed");
  expect(document.querySelector('[data-eid="ladder.link"]')).toBeNull();
  untall();
});

test("an order Taji holds for a rule rests at no row; one the venue works sits in its own", async () => {
  const untall = tall();
  const limit = (price: string) => ({ Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "1", entry: { Limit: price }, tif: "Day" } });
  const works = { intent_id: "w", account: PAPER.id, intent: { kind: limit("94.99") }, state: "Acked", line_state: "WORKING", resting_qty: "1" };
  const waits = { intent_id: "h", account: PAPER.id, symbol: "AAPL", kind: limit("94.98"), state: "held", held_by: "taji" };
  await mounted([works, waits]);
  await act(async () => print("95.00"));
  expect([...document.querySelectorAll<HTMLElement>('[data-eid="ladder.order"]')].map((one) => [one.dataset.key, one.dataset.price])).toEqual([["w", "94.99"]]);
  untall();
});
