import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { act } from "react";
import { registerDom } from "@taji/kit/test/dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import type { AccountRow } from "@taji/plugin";
import type { DraftNode, TicketNode } from "@taji/kit/trade/ticket";

// Base UI picks its layout effect when it loads, so the DOM is registered before the ticket is imported.
if (!("document" in globalThis)) registerDom();
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
// The fake market socket is installed before the ticket opens the page's one.
const { barsArrow, chainsArrow, dayQuotesArrow, live: socket, ROW_ARROWS, sent } = await import("@taji/plugin/test");
const { DEFAULT_ZONE } = await import("@taji/plugin");
const { createRoot } = await import("react-dom/client");
const { chooseBook, hold, routeBook, stageBook } = await import("@taji/plugin/window");
const { routerPick, TicketBody, weighsOf } = await import("./Ticket");

/** The ticket over the reads `seeded` answers (an `Error` a refusal); any read it leaves out is still pending. */
function rendered(seeded: Record<string, unknown>): string {
  // A refusal as a mounted ticket holds it once its retries are spent: not asked again on this render.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries(seeded)) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, data: undefined, fetchStatus: "idle" });
    else client.setQueryData(["read", path], answer);
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <TicketBody chart={null} />
    </QueryClientProvider>,
  );
}

const [IBKR, SCHWAB] = ["ibkr_live_999000010", "schwab_live_999000011"];
const live = (id: string, brokerage: string, alias: string, tail: string) => ({ id, brokerage, alias, tail, live: true, bound: true, state: "bound", classes: ["equity"] }) as AccountRow;
const ROWS = [live(IBKR, "ibkr", "IBKR live ····999000010", "999000010"), live(SCHWAB, "schwab", "Schwab live ····999000011", "999000011")];
/** A buy limit staged on `account`, as the kernel's ticket and draft read it. */
const staged = (account: string, rows: AccountRow[]) => ({
  ui: { stage: "live" },
  link: { accounts: rows },
  [`trading/${account}/ticket`]: {
    staged: true,
    rev: "01a1d1b3-aa55-76d7-a9a4-000000000001",
    header: "AAPL · Buy limit",
    class: "Equity",
    prices: { entry: "185.00", pairs: [], next_pair_qty: "100", defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account, alias: account, live: true, rule: "auto", why: "", fee: null },
    stats: [],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: "Send — Buy 100 AAPL limit 185.00",
    can_send: true,
  },
  [`trading/${account}/draft`]: { rev: "01a1d1b3-aa55-76d7-a9a4-000000000001", symbol: "AAPL", price: "185.00", spot: "185.22", qty: "100", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" },
});
/** The ticket's target line: what follows `trade.ticket.to`, to its row's end. */
const target = (markup: string) => markup.split('data-eid="trade.ticket.to"')[1]?.split("</div>")[0] ?? "";

test("the ticket names where its order goes under Buy and Sell: the routed account's mark, short name and tail", () => {
  try {
    chooseBook(SCHWAB, "live");
    const line = target(rendered(staged(SCHWAB, ROWS)));
    expect(line).toContain("→");
    expect(line).toContain('data-brokerage="schwab"');
    expect(line).toContain(">Schwab<");
    expect(line).toContain("····999000011");
    expect(line).toContain('data-tip="Orders go to Schwab live ····999000011"');
    expect(line).toContain('<span class="acct-stage live">Live</span>');
    expect(line).not.toContain("Intelligent routing");
  } finally {
    chooseBook(null, "live");
  }
});

/** `staged` with `over` laid on the draft: a modify's `replaces`, a spread's legs. */
const drafted = (account: string, over: Record<string, unknown>) => {
  const seeded = staged(account, ROWS);
  const draft = seeded[`trading/${account}/draft`] as Record<string, unknown>;
  return { ...seeded, [`trading/${account}/draft`]: { ...draft, ...over } };
};
const LEGS = [
  { instrument: "option:AMD261218C00150000", side: "Buy", ratio: 1 },
  { instrument: "option:AMD261218C00160000", side: "Sell", ratio: 1 },
];

test("under all, a draft the router has not placed names the account it sits on: the router not yet answered, or refused", () => {
  try {
    chooseBook("all", "live");
    const line = target(rendered(staged(IBKR, ROWS)));
    expect(line).toContain('data-brokerage="ibkr"');
    expect(line).toContain("····999000010");
    expect(line).not.toContain("Intelligent routing");
  } finally {
    chooseBook(null, "live");
  }
});

test("under all, a modify and a spread are never routed: each names the account it is sent to", () => {
  try {
    chooseBook("all", "live");
    // The agent staged them on Schwab: under all the book follows the drafted row.
    stageBook(SCHWAB, "live");
    for (const over of [{ replaces: "ord-1" }, { legs: LEGS, net: { debit: "2.10" } }]) {
      const line = target(rendered(drafted(SCHWAB, over)));
      expect(line).toContain('data-brokerage="schwab"');
      expect(line).toContain("····999000011");
      expect(line).not.toContain("Intelligent routing");
    }
  } finally {
    chooseBook(null, "live");
  }
});

/** The router's key for the draft `staged` puts on `account`. */
const keyOf = (account: string) => {
  const seeded = staged(account, ROWS);
  return weighsOf(seeded[`trading/${account}/draft`] as DraftNode, seeded[`trading/${account}/ticket`] as TicketNode);
};

test("under all, the draft the router answered for says Intelligent routing, then the account it picked and the stage", () => {
  try {
    chooseBook("all", "live");
    routeBook(keyOf(IBKR), IBKR, "live");
    const line = target(rendered(staged(IBKR, ROWS)));
    expect(line.indexOf("Intelligent routing")).toBeLessThan(line.indexOf("→"));
    expect(line).toContain("lucide-route");
    expect(line).toContain('data-brokerage="ibkr"');
    expect(line).toContain("····999000010");
    expect(line.indexOf("····999000010")).toBeLessThan(line.indexOf("acct-stage live"));
    // An answer for another draft, or for another row than the draft sits on, is not this one's.
    routeBook("MSFT|Buy|limit|day|0", IBKR, "live");
    expect(target(rendered(staged(IBKR, ROWS)))).toContain('data-brokerage="ibkr"');
    routeBook(keyOf(IBKR), SCHWAB, "live");
    expect(target(rendered(staged(IBKR, ROWS)))).toContain('data-brokerage="ibkr"');
  } finally {
    chooseBook(null, "live");
  }
});

test("a router answer picks a row only on a 200 naming one; a refusal leaves the draft where it sits", () => {
  expect(routerPick({ status: 200, body: { account: IBKR } })).toBe(IBKR);
  expect(routerPick({ status: 409, body: { error: "no_route", account: IBKR } })).toBeNull();
  expect(routerPick({ status: 503, body: null })).toBeNull();
  expect(routerPick({ status: 200, body: {} })).toBeNull();
});

test("with one account there is nothing to pick, and the ticket still names it", () => {
  const one = [ROWS[1]!];
  const line = target(rendered(staged(SCHWAB, one)));
  expect(line).toContain('data-brokerage="schwab"');
  expect(line).toContain("····999000011");
  expect(line).not.toContain("Intelligent routing");
});

test("ticket labels exit prices with <label for>, names unit-picked qty and exit distances, gives slider aria-valuetext, and keeps aria-invalid on inputs alone", () => {
  try {
    chooseBook(SCHWAB, "live");
    const seeded: Record<string, unknown> = staged(SCHWAB, [ROWS[1]!]);
    const tkt = seeded[`trading/${SCHWAB}/ticket`] as Record<string, unknown>;
    const drf = seeded[`trading/${SCHWAB}/draft`] as Record<string, unknown>;
    seeded[`trading/${SCHWAB}/ticket`] = {
      ...tkt,
      prices: { entry: "185.00", pairs: [{ take: "190.00", stop: "180.00", take_by: { ticks: "500" }, stop_by: { ticks: "500" } }], next_pair_qty: "100", defaults: null, funds_pct: "42" },
    };
    seeded[`trading/${SCHWAB}/draft`] = { ...drf, pairs: [{ take: "190.00", stop: "180.00" }] };
    const markup = rendered(seeded);
    expect(markup).toContain('<label class="tk-label" for="tk.exit.take.price">Take profit price</label>');
    expect(markup).toContain('<label class="tk-label" for="tk.exit.stop.price">Stop loss price</label>');
    expect(markup).toMatch(/<input id="tk\.qty"[^>]*aria-label="Shares"/);
    expect(markup).toMatch(/<input id="tk\.exit\.take\.distance"[^>]*aria-label="Take profit distance"/);
    expect(markup).toMatch(/<input id="tk\.exit\.stop\.distance"[^>]*aria-label="Stop loss distance"/);
    expect(markup).toMatch(/<input type="range"[^>]*aria-valuetext="42%"/);
    expect(markup).not.toMatch(/<span class="tk-box[^"]*"[^>]*aria-invalid/);

    const spreadMarkup = rendered(drafted(SCHWAB, { legs: LEGS, net: { debit: "2.10" }, exits: [{ take: "3.00", stop: "1.50" }] }));
    expect(spreadMarkup).toContain('<label class="tk-label" for="tk.exit.take.price">Take profit price</label>');
    expect(spreadMarkup).toContain('<label class="tk-label" for="tk.exit.stop.price">Stop loss price</label>');
  } finally {
    chooseBook(null, "live");
  }
});

test("the ticket keeps tk.said mounted with role=status even before a refusal or notice arrives", () => {
  const markup = rendered(staged(IBKR, ROWS));
  expect(markup).toMatch(/<div role="status"[^>]*data-eid="tk\.said"[^>]*><\/div>/);
});

test("the order kinds are Tabs picked manually: the arrows move focus, picking one edits the draft", async () => {
  const realFetch = globalThis.fetch;
  const asked: string[] = [];
  globalThis.fetch = (async (url: unknown) => {
    asked.push(String(url));
    return new Response("{}");
  }) as unknown as typeof fetch;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [path, answer] of Object.entries(staged(SCHWAB, [ROWS[1]!]))) client.setQueryData(["read", path], answer);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    chooseBook(SCHWAB, "live");
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <TicketBody chart={null} />
        </QueryClientProvider>,
      ),
    );
    expect(host.querySelector('[role="tablist"]')?.getAttribute("aria-label")).toBe("Order type");
    const tabs = () => [...host.querySelectorAll<HTMLElement>('[role="tab"]')];
    expect(tabs().map((one) => one.dataset.eid)).toEqual(["tk.tab.market", "tk.tab.limit", "tk.tab.stop", "tk.tab.stop_limit", "tk.tab.trailing_stop"]);
    const selected = () => tabs().filter((one) => one.getAttribute("aria-selected") === "true").map((one) => one.dataset.eid);
    const key = (key: string) => act(async () => void document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })));
    const edits = () => asked.filter((url) => url.includes("draft/edit")).length;
    expect(selected()).toEqual(["tk.tab.limit"]);
    await act(async () => tabs()[1]!.focus());
    await key("ArrowRight");
    expect(document.activeElement).toBe(tabs()[2]!);
    expect(selected()).toEqual(["tk.tab.limit"]);
    expect(edits()).toBe(0);
    // A button's Enter and Space are its click; happy-dom does not synthesize one.
    await act(async () => (document.activeElement as HTMLElement).click());
    expect(edits()).toBe(1);
  } finally {
    await act(async () => {
      chooseBook(null, "live");
      root.unmount();
    });
    host.remove();
    globalThis.fetch = realFetch;
  }
});

test("a stop limit's limit price is its own field: it shows the draft's limit and an edit posts `limit`", async () => {
  const realFetch = globalThis.fetch;
  const posted: [string, unknown][] = [];
  globalThis.fetch = (async (url: unknown, init?: RequestInit) => {
    if (String(url).includes("draft/edit")) posted.push([String(url), JSON.parse(String(init?.body)).limit]);
    return new Response("{}");
  }) as unknown as typeof fetch;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const seeded = drafted(SCHWAB, { order_type: "stop_limit", limit: "185.10" });
  const ticket = seeded[`trading/${SCHWAB}/ticket`] as Record<string, unknown>;
  for (const [path, answer] of Object.entries({ ...seeded, [`trading/${SCHWAB}/ticket`]: { ...ticket, order_type: "stop_limit" } })) client.setQueryData(["read", path], answer);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    chooseBook(SCHWAB, "live");
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <TicketBody chart={null} />
        </QueryClientProvider>,
      ),
    );
    const limit = host.querySelector<HTMLInputElement>('input[data-eid="tk.limit"]');
    expect(limit?.value).toBe("185.10");
    expect(host.querySelector('label[for="tk.price"]')?.textContent).toBe("Stop price");
    await act(async () => {
      limit!.focus();
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(limit, "185.20");
      limit!.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => void limit!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
    expect(posted).toEqual([[`/verb/trading/${SCHWAB}/draft/edit`, "185.20"]]);
  } finally {
    await act(async () => {
      chooseBook(null, "live");
      root.unmount();
    });
    host.remove();
    globalThis.fetch = realFetch;
  }
});

test("a flipped stop limit posts only its side, so the kernel mirrors its limit about the stop", async () => {
  const realFetch = globalThis.fetch;
  const posted: Record<string, unknown>[] = [];
  globalThis.fetch = (async (url: unknown, init?: RequestInit) => {
    if (String(url).includes("/verb/")) posted.push(JSON.parse(String(init?.body)));
    return new Response("{}");
  }) as unknown as typeof fetch;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const seeded = drafted(SCHWAB, { order_type: "stop_limit", limit: "185.10" });
  const ticket = seeded[`trading/${SCHWAB}/ticket`] as Record<string, unknown>;
  for (const [path, answer] of Object.entries({ ...seeded, [`trading/${SCHWAB}/ticket`]: { ...ticket, order_type: "stop_limit" } })) client.setQueryData(["read", path], answer);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    chooseBook(SCHWAB, "live");
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <TicketBody chart={null} />
        </QueryClientProvider>,
      ),
    );
    await act(async () => void host.querySelector<HTMLButtonElement>('button[data-eid="tk.side.sell"]')!.click());
    expect(posted.map(({ rev: _, ...body }) => body)).toEqual([{ side: "sell" }]);
  } finally {
    await act(async () => {
      chooseBook(null, "live");
      root.unmount();
    });
    host.remove();
    globalThis.fetch = realFetch;
  }
});

test("the ticket's side prices tip the time the vendor dated the quote, and dim on the stream's own word that it is not live; the mark after the symbol says who and, delayed, how late", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [path, answer] of Object.entries(drafted(SCHWAB, {}))) client.setQueryData(["read", path], answer);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const streamId = () => sent.findLast((one) => one.type === "stream" && one.product === "quotes")!.id;
  const sell = () => host.querySelector<HTMLElement>('button[data-eid="tk.side.sell"] .px');
  try {
    chooseBook(SCHWAB, "live");
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <TicketBody chart={null} />
        </QueryClientProvider>,
      ),
    );
    const row = (book_ts?: number) => dayQuotesArrow([{ symbol: "AAPL", last: "185.22", book_ts, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: "185.21", ask: "185.23" }]);
    await act(async () => socket().frame({ type: "rows", id: streamId(), history: false }, row()));
    expect(sell()?.getAttribute("data-tip")).toBeNull();
    await act(async () => socket().frame({ type: "rows", id: streamId(), history: false }, row(1_790_000_042)));
    const clock = new Intl.DateTimeFormat("en-GB", { timeZone: DEFAULT_ZONE, hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }).format(1_790_000_042_000);
    expect(sell()?.getAttribute("data-tip")).toBe(`Quote at ${clock}`);
    expect(sell()?.hasAttribute("data-off")).toBe(false);
    const mark = () => host.querySelector<HTMLElement>('[data-eid="tk.source"]');
    expect(mark()?.textContent).toBe("alpaca");
    await act(async () => socket().frame({ type: "status", id: streamId(), symbol: "AAPL", provider: "alpaca", liveness: "delayed", delay_s: 900 }));
    expect([mark()?.textContent, mark()?.querySelector(".chip")?.getAttribute("data-tip"), sell()?.hasAttribute("data-off")]).toEqual(["alpacaD· Delayed 15m", "Delayed data: alpaca is 15 min delayed", true]);
    // In the head, the symbol's next word, where its tip is reached: not laid over the Sell and Buy halves.
    expect(mark()?.parentElement?.dataset.eid).toBe("tk.head");
    expect(mark()?.previousElementSibling?.getAttribute("data-eid")).toBe("tk.symbol");
    await act(async () => socket().frame({ type: "status", id: streamId(), symbol: "AAPL", provider: "massive", liveness: "stale", delay_s: null }));
    expect(sell()?.hasAttribute("data-off")).toBe(true);
    expect(mark()?.textContent).toBe("alpaca");
  } finally {
    await act(async () => {
      chooseBook(null, "live");
      root.unmount();
    });
    host.remove();
  }
});

test("a ticket drafted from a floating view opens over it: drawn after the canvas the answers lie on, it is on their layer or a higher one", () => {
  const layer = (path: string, rule: string) => Number(readFileSync(new URL(path, import.meta.url), "utf8").split(`\n${rule}{`)[1]!.match(/z-index:(\d+)/)![1]);
  expect(layer("./trade.css", ".ticket.float")).toBeGreaterThanOrEqual(layer("../shell/answers.css", ".ans"));
});

test("the kinds' sideways scroll and the gap above the next row sit on the list and the Tabs root", () => {
  const css = readFileSync(new URL("./trade.css", import.meta.url), "utf8");
  expect(css).toContain(".tk-kinds+.tk-row{");
  expect(css).not.toContain(".tk-tabs+.tk-row");
});

/** The ticket staged on `over`'s ticket and draft, mounted in a DOM; `frame` feeds a market stream by product. */
async function mounted(over: { ticket?: Record<string, unknown>; draft?: Record<string, unknown> } = {}) {
  const seed = staged(SCHWAB, ROWS);
  const [ticketAt, draftAt] = [`trading/${SCHWAB}/ticket`, `trading/${SCHWAB}/draft`];
  Object.assign(seed, { [ticketAt]: { ...(seed[ticketAt] as object), ...over.ticket }, [draftAt]: { ...(seed[draftAt] as object), ...over.draft } });
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [path, answer] of Object.entries(seed)) client.setQueryData(["read", path], answer);
  chooseBook(SCHWAB, "live");
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <TicketBody chart={null} />
      </QueryClientProvider>,
    ),
  );
  const asked = (product: string) => sent.findLast((one) => one.type === "stream" && one.product === product)!;
  return {
    host,
    asked,
    frame: (product: string, arrow: Uint8Array) => act(async () => socket().frame({ type: "rows", id: asked(product).id, history: false }, arrow)),
    rows: (side: "ask" | "bid") => [...host.querySelectorAll(`[data-eid="tk.book"] [data-eid="book.${side}"]`)].map((row) => [row.querySelector(".bk-px")!.textContent, row.querySelector(".bk-size")?.textContent ?? null, row.querySelector(".bk-bar") !== null]),
    figure: (name: string) => host.querySelector(`[data-eid="tk.stats"] [data-figure="${name}"] dd`)?.textContent,
    done: async () => {
      await act(async () => {
        chooseBook(null, "live");
        root.unmount();
      });
      host.remove();
    },
  };
}

const quoteRow = (over: Record<string, string | null>) =>
  dayQuotesArrow([{ symbol: "AAPL", last: "100.00", prev_close: "99.00", change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: "100.00", ask: "100.05", ...over }]);
const level = (side: string, price: string, size: string | null, at: number) => ({ symbol: "AAPL", side, level: at, price, size, step: "0.01" });
/** One daily bar of `symbol` at `t`, its high, low and volume as given. */
const dayBar = (symbol: string, t: number, h: number, l: number, v: number) => barsArrow({ parts: [{ symbol, rows: { t: [t], o: [l], h: [h], l: [l], c: [h], v: [v] } }] }, new URLSearchParams("timeframe=D"));

test("the book strip draws the depth stream's best levels, asks over bids, each bar its size against the largest shown, asked as the DOM asks", async () => {
  const one = await mounted();
  try {
    expect(one.asked("depth")).toMatchObject({ symbols: ["AAPL"], ticks: 1, session: "24h" });
    await one.frame("quotes", quoteRow({ bid_size: "1", ask_size: "1" }));
    await one.frame("depth", ROW_ARROWS["get/depth"]({ rows: [level("ask", "100.05", "20", 0), level("ask", "100.10", "10", 1), level("bid", "100.00", "40", 0), level("bid", "99.95", null, 1)] }));
    expect(one.rows("ask")).toEqual([
      ["Ask 100.10", "10", true],
      ["Ask 100.05", "20", true],
    ]);
    // A level whose size the source states none of is its price alone: no zero bar.
    expect(one.rows("bid")).toEqual([
      ["Bid 100.00", "40", true],
      ["Bid 99.95", null, false],
    ]);
    const bars = [...one.host.querySelectorAll<HTMLElement>('[data-eid="tk.book"] .bk-bar')].map((bar) => bar.style.getPropertyValue("--f"));
    expect(bars).toEqual(["0.25", "0.5", "1"]);
  } finally {
    await one.done();
  }
});

test("with no depth streamed, the strip is the quote's best bid and ask with their sizes, a size the quote states none of no bar", async () => {
  const one = await mounted();
  try {
    await one.frame("quotes", quoteRow({ bid_size: "10", ask_size: null }));
    expect(one.rows("ask")).toEqual([["Ask 100.05", null, false]]);
    expect(one.rows("bid")).toEqual([["Bid 100.00", "10", true]]);
  } finally {
    await one.done();
  }
});

test("the book sits under Book, open until shut, and Book and Stats stay as last set on the next ticket", async () => {
  const fold = (one: Awaited<ReturnType<typeof mounted>>, eid: string) => one.host.querySelector<HTMLDetailsElement>(`[data-eid="${eid}"]`)!;
  const first = await mounted();
  try {
    await first.frame("quotes", quoteRow({ bid_size: "10", ask_size: "20" }));
    const book = fold(first, "tk.book.fold");
    expect([book.tagName, book.open, book.querySelector("summary")?.textContent]).toEqual(["DETAILS", true, "Book"]);
    expect(book.querySelector('[data-eid="tk.book"] [data-eid="book.bid"]')).not.toBeNull();
    expect(fold(first, "tk.stats").open).toBe(false);
    await act(async () => {
      book.querySelector("summary")!.click();
      fold(first, "tk.stats").querySelector("summary")!.click();
    });
    expect([book.open, fold(first, "tk.stats").open]).toEqual([false, true]);
    // The sides still name the bid and ask with the book shut.
    expect(first.host.querySelector(".tk-sides")?.textContent).toContain("100.00");
  } finally {
    await first.done();
  }
  const next = await mounted();
  try {
    await next.frame("quotes", quoteRow({ bid_size: "10", ask_size: "20" }));
    expect([fold(next, "tk.book.fold").open, fold(next, "tk.stats").open]).toEqual([false, true]);
  } finally {
    await next.done();
    hold("taji.ticket.book", null);
    hold("taji.ticket.stats", null);
  }
});

test("Stats discloses the figures in pairs, the mark the kernel's, High, Low and Volume the daily bar's, and a figure the kernel serves none of as —", async () => {
  const one = await mounted({ ticket: { quote: { bid: "100.00", ask: "100.05", mid: "100.03", ts: "0" } } });
  try {
    await one.frame("quotes", quoteRow({ bid_size: "10", ask_size: null }));
    const stats = one.host.querySelector<HTMLDetailsElement>('[data-eid="tk.stats"]')!;
    expect(stats.tagName).toBe("DETAILS");
    expect(stats.open).toBe(false);
    expect(stats.querySelector("summary")?.textContent).toBe("Stats");
    const pairs = [...stats.querySelectorAll(".bk-figs > dl")].map((cell) => [...cell.querySelectorAll("[data-figure]")].map((one) => one.getAttribute("data-figure")));
    expect(pairs).toEqual([
      ["Bid", "Ask"],
      ["Mark", "Previous close"],
      ["High", "Low"],
      ["Last trade", "Volume"],
    ]);
    const shown = () => ["Bid", "Ask", "Mark", "Previous close", "High", "Low", "Last trade", "Volume"].map(one.figure);
    expect(shown()).toEqual(["100.00 × 10", "100.05", "100.03", "99.00", "—", "—", "100.00", "—"]);
    expect(one.asked("bars")).toMatchObject({ symbols: ["AAPL"], timeframe: "D" });
    await act(async () => socket().frame({ type: "rows", id: one.asked("bars").id, history: true, load: true }, dayBar("AAPL", 1_000_000, 101, 98, 1500)));
    expect(shown().slice(4)).toEqual(["101.00", "98.00", "100.00", "1,500"]);
    // The forming bar's live row moves them; an older reach does not.
    await one.frame("bars", dayBar("AAPL", 1_086_400, 102, 99, 2000));
    await act(async () => socket().frame({ type: "rows", id: one.asked("bars").id, history: true }, dayBar("AAPL", 1_000_000, 101, 98, 1500)));
    expect(shown().slice(4)).toEqual(["102.00", "99.00", "100.00", "2,000"]);
    // A lapsed feed's last price is no longer the last trade; the day before's close still is one.
    await act(async () => socket().frame({ type: "status", id: one.asked("quotes").id, symbol: "equity:AAPL", provider: "schwab", liveness: "disconnected", error: "the feed closed" }));
    expect([one.figure("Last trade"), one.figure("Previous close")]).toEqual(["—", "99.00"]);
  } finally {
    await one.done();
  }
});

test("a lone option's Stats add its chain row's IV, open interest and greeks, its strike alone asked on its underlying's chains stream", async () => {
  const occ = "AAPL261218C00100000";
  const instrument = { item: `option:${occ}`, underlying: "equity:AAPL", class: "option", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.01" }], multiplier: "100" } };
  const one = await mounted({ ticket: { class: "Option", instrument }, draft: { symbol: `option:${occ}`, price: "2.00", qty: "1" } });
  try {
    expect(one.asked("chains")).toMatchObject({ symbols: ["equity:AAPL"], expiry: "2026-12-18", strike_min: "100", strike_max: "100" });
    expect(["Implied volatility", "Open interest", "Delta", "Rho"].map(one.figure)).toEqual(["—", "—", "—", "—"]);
    const row = { contract: occ, root: "AAPL", expiry: "2026-12-18", strike: "100", right: "call", listed: true, bid: "2.00", ask: "2.10", mid: "2.05", last: "2.05", volume: 50, open_interest: 1200, iv: "0.25", delta: "0.5", gamma: "0.05", theta: "-0.1", vega: "0.2", rho: "0.01", computed: [] };
    await one.frame("chains", chainsArrow({ parts: [{ symbol: "equity:AAPL", rows: { rows: [row] } }] }));
    expect(one.asked("bars")).toMatchObject({ symbols: [`option:${occ}`], timeframe: "D" });
    await one.frame("bars", dayBar(`option:${occ}`, 1_000_000, 2.2, 1.9, 40));
    const pairs = [...one.host.querySelectorAll('[data-eid="tk.stats"] .bk-figs > dl')].map((cell) => [...cell.querySelectorAll("[data-figure]")].map((one) => one.getAttribute("data-figure")));
    expect(pairs.slice(0, 5)).toEqual([
      ["Bid", "Ask"],
      ["Mark", "Previous close"],
      ["High", "Low"],
      ["Last trade", "Implied volatility"],
      ["Volume", "Open interest"],
    ]);
    // Volume is the daily bar's, never the chain row's.
    expect(["Mark", "High", "Low", "Last trade", "Volume", "Implied volatility", "Open interest"].map(one.figure)).toEqual(["2.05", "2.20", "1.90", "2.05", "40", "25.00%", "1,200"]);
    expect(["Delta", "Gamma", "Theta", "Vega", "Rho"].map(one.figure)).toEqual(["0.5000", "0.0500", "−0.1000", "0.2000", "0.0100"]);
  } finally {
    await one.done();
  }
});

test("a spread's legs each disclose their figures under their name and their best bid and ask on one row", async () => {
  const one = await mounted({ draft: { legs: [LEGS[0], { ...LEGS[1], effect: "Close" }], net: { Debit: "2.00" } } });
  try {
    // A leg says whether it opens or closes where the draft states it.
    expect([...one.host.querySelectorAll(".tk-leg")].map((leg) => leg.textContent)).toEqual(["+1 AMD 18 Dec 26 150 C", "−1 AMD 18 Dec 26 160 C to close"]);
    const legs = [...one.host.querySelectorAll<HTMLDetailsElement>('[data-eid="tk.leg"]')];
    expect(legs).toHaveLength(2);
    for (const leg of legs) {
      expect(leg.querySelector('summary [data-eid="tk.leg.book"] [data-eid="book.bid"]')?.textContent).toBe("Bid —");
      expect(leg.querySelector('[data-figure="Implied volatility"] dd')?.textContent).toBe("—");
    }
    expect(one.host.querySelector('[data-eid="tk.book"]')).toBeNull();
  } finally {
    await one.done();
  }
});

const SINCE = 1_790_000_000;
/** No draft on the Schwab row, a pane beside a chart of NQZ26: the account's money and day, today's closed trades. */
async function idle() {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const seed = {
    ui: { stage: "live" },
    link: { accounts: ROWS },
    [`trading/${SCHWAB}/ticket`]: null,
    [`trading/${SCHWAB}/draft`]: null,
    [`trading/${SCHWAB}/account`]: { money: { cash: "41880", equity: "52000", buying_power: "41880" }, day: { since_utc: SINCE, pnl: "312" } },
    [`trading/${SCHWAB}/analytics?from=${SINCE}`]: { curve: [{ at: SINCE + 60, pnl: "-40" }, { at: SINCE + 120, pnl: "180" }] },
    "c1/view": { symbol: "future:NQZ26" },
  };
  for (const [path, answer] of Object.entries(seed)) client.setQueryData(["read", path], answer);
  chooseBook(SCHWAB, "live");
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <TicketBody chart="c1" paneId={5} />
      </QueryClientProvider>,
    ),
  );
  const id = sent.findLast((one) => one.type === "stream" && one.product === "quotes" && (one.symbols as string[]).includes("future:NQZ26"))!.id;
  const row = dayQuotesArrow([{ symbol: "future:NQZ26", last: "21402.25", last_ts: SINCE + 600, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: "21402.00", ask: "21402.50" }]);
  await act(async () => socket().frame({ type: "rows", id, history: false }, row));
  return {
    host,
    done: async () => {
      await act(async () => {
        chooseBook(null, "live");
        root.unmount();
      });
      host.remove();
    },
  };
}

test("with no draft, the pane's ticket is the chart's symbol: its last, Buy and Sell at market, buying power and today's P&L with its line", async () => {
  const one = await idle();
  try {
    const at = (eid: string) => one.host.querySelector(`[data-eid="${eid}"]`);
    expect(at("tk.none")).toBeNull();
    expect(at("tk.idle.symbol")?.textContent).toBe("NQZ26");
    expect(at("tk.idle.last")?.textContent).toBe("21,402.25");
    expect(at("tk.idle.buy")?.textContent).toBe("Buy MKT");
    expect(at("tk.idle.sell")?.textContent).toBe("Sell MKT");
    expect(at("tk.idle.power")?.textContent).toBe("$41,880");
    expect(at("tk.idle.today")?.textContent).toBe("+$312");
    expect(at("tk.idle.line")?.querySelector("path")?.getAttribute("d")?.split(/[ML]/).filter(Boolean)).toHaveLength(4);
    expect(one.host.textContent).not.toContain("limit");
  } finally {
    await one.done();
  }
});

test("Buy MKT with no draft stages a market buy of the chart's symbol and posts nothing else", async () => {
  const realFetch = globalThis.fetch;
  const posted: { path: string; body: unknown }[] = [];
  globalThis.fetch = ((url: unknown, init?: RequestInit) => {
    const path = String(url);
    if (!path.startsWith("/verb/")) return new Promise<Response>(() => {});
    posted.push({ path, body: JSON.parse(String(init?.body)) });
    return Promise.resolve(new Response("{}"));
  }) as unknown as typeof fetch;
  const one = await idle();
  try {
    await act(async () => one.host.querySelector<HTMLElement>('[data-eid="tk.idle.buy"]')!.click());
    expect(posted).toEqual([{ path: `/verb/trading/${SCHWAB}/draft/stage`, body: { symbol: "future:NQZ26", price: "21402.5", spot: "21402.25", side: "buy", order_type: "market", live: true } }]);
  } finally {
    await one.done();
    globalThis.fetch = realFetch;
  }
});

test("a second press on Buy MKT while the first's stage is out posts nothing; a refusal frees both and is said", async () => {
  const realFetch = globalThis.fetch;
  let stages = 0;
  let answer = (_: Response) => {};
  globalThis.fetch = ((url: unknown) => {
    if (!String(url).endsWith("/draft/stage")) return new Promise<Response>(() => {});
    stages++;
    return new Promise<Response>((done) => (answer = done));
  }) as unknown as typeof fetch;
  const one = await idle();
  try {
    const at = (eid: string) => one.host.querySelector<HTMLButtonElement>(`[data-eid="${eid}"]`)!;
    await act(async () => at("tk.idle.buy").click());
    expect([at("tk.idle.buy").disabled, at("tk.idle.sell").disabled]).toEqual([true, true]);
    await act(async () => at("tk.idle.buy").click());
    expect(stages).toBe(1);
    await act(async () => answer(Response.json({ error: "bad_ask", reason: "qty is above zero" }, { status: 400 })));
    expect([at("tk.idle.buy").disabled, at("tk.idle.sell").disabled]).toEqual([false, false]);
    expect(at("tk.idle.said").textContent).toBe("Qty is above zero");
  } finally {
    await one.done();
    globalThis.fetch = realFetch;
  }
});
