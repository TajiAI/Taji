import { holdWire, quiet, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { AccountRow } from "@taji/plugin";

registerDom("http://localhost/app/");
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
holdWire();
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { closeTopmost } = await import("@taji/plugin/host");
const { chooseBook } = await import("@taji/plugin/window");
const { default: Ticket, TicketBody } = await import("./Ticket");
const { LinkNow } = await import("@taji/kit/state/link");
const { default: ChainMode } = await import("../../../plugins/options/ui/ChainMode");

const SCHWAB = "schwab_live_999000011";
const ROW = { id: SCHWAB, brokerage: "schwab", alias: "Schwab live ····999000011", tail: "999000011", live: true, bound: true, state: "bound", classes: ["equity"] } as AccountRow;

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(async () => {
  document.body.innerHTML = "";
  await act(async () => chooseBook(SCHWAB, "live"));
});
afterEach(async () => {
  await act(async () => {
    chooseBook(null, "live");
    root?.unmount();
  });
  root = null;
});

const BASE_DRAFT = {
  rev: "01a1d1b3-aa55-76d7-a9a4-000000000001",
  symbol: "AAPL",
  price: "185.00",
  spot: "185.22",
  qty: "100",
  side: "Buy",
  order_type: "limit",
  trail: null,
  pairs: [] as { stop: string; take?: string }[],
  risk_budget: null,
  notional: null,
  tif: "DAY",
  session: "regular",
};

/** The kernel's 75-tick take off 185.00. */
const DEFAULT_TAKE = "185.75";
const BY = { ticks: "75", pct: "0.41", usd: "75.00", balance_pct: null };

async function mountTicket(pairs: { stop: string; take?: string }[] = [], link?: { state: "on" | "off"; heard: string | null; stale: boolean; window: boolean }) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "ui"], { stage: "live" });
  client.setQueryData(["read", "link"], { accounts: [ROW] });
  client.setQueryData(["read", `trading/${SCHWAB}/ticket`], {
    staged: true,
    rev: "01a1d1b3-aa55-76d7-a9a4-000000000001",
    header: "AAPL · Buy limit",
    class: "Equity",
    prices: { entry: "185.00", pairs: [], next_pair_qty: "100", defaults: { take: DEFAULT_TAKE, stop: "184.75", take_by: BY, stop_by: BY }, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account: SCHWAB, alias: SCHWAB, live: true, rule: "auto", why: "", fee: null },
    stats: [],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: "Send — Buy 100 AAPL limit 185.00",
    can_send: true,
  });
  client.setQueryData(["read", `trading/${SCHWAB}/draft`], { ...BASE_DRAFT, pairs });
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(LinkNow.Provider, { value: link ?? { state: "on", heard: null, stale: false } }, createElement(QueryClientProvider, { client }, createElement(TicketBody, { chart: null })))));
  return client;
}

const typeInto = async (input: HTMLInputElement, value: string) => {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

const qty = () => document.querySelector<HTMLInputElement>('input[data-eid="tk.qty"]')!;
const key = (input: HTMLInputElement, name: string) => act(async () => void input.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true })));
const focus = (input: HTMLInputElement) => act(async () => input.focus());
const blur = (input: HTMLInputElement) => act(async () => input.blur());
const flagged = (input: HTMLInputElement) => input.getAttribute("aria-invalid") === "true";
const REASON = "Enter a number above 0.";

test("a ticket field flags on blur and Enter, re-checks while flagged, and says why in the ticket's note line", async () => {
  await mountTicket();
  const input = qty();
  expect(input.closest(".tk-box")!.getAttribute("aria-invalid")).toBeNull();
  expect(flagged(input)).toBe(false);
  expect(input.getAttribute("aria-describedby")).toBeNull();

  // Typing invalid text before blur/Enter does not flag yet.
  await focus(input);
  await typeInto(input, "0");
  expect(flagged(input)).toBe(false);

  // Enter flags without blurring; the reason is the ticket's own note line, no line under the field.
  await key(input, "Enter");
  expect(document.activeElement).toBe(input);
  expect(flagged(input)).toBe(true);
  const note = document.querySelector('[data-eid="tk.said"]')!;
  expect(note.textContent).toBe(REASON);
  expect(note.getAttribute("data-tone")).toBe("bad");
  expect(input.getAttribute("aria-describedby")).toBe(note.id);
  expect(input.closest(".tk-box")!.parentElement!.textContent).not.toContain(REASON);

  // Once flagged, typing valid clears and typing invalid flags again immediately.
  await typeInto(input, "25");
  expect(flagged(input)).toBe(false);
  expect(input.getAttribute("aria-describedby")).toBeNull();
  expect(document.querySelector('[data-eid="tk.said"]')!.textContent).toBe("");
  await typeInto(input, "0");
  expect(flagged(input)).toBe(true);

  // Escape resets; typing invalid again waits for blur, which keeps the text.
  await key(input, "Escape");
  expect(input.value).toBe("100");
  expect(flagged(input)).toBe(false);
  await focus(input);
  await typeInto(input, "0");
  expect(flagged(input)).toBe(false);
  await blur(input);
  expect(flagged(input)).toBe(true);
  expect(input.value).toBe("0");
});

test("the window's Buy is disabled with Taji's words while the link is down or stale, and live again once it is up", async () => {
  await mountTicket([], { state: "off", heard: "2:41 PM", stale: false, window: true });
  const buy = document.querySelector<HTMLButtonElement>('button[data-eid="tk.place"]')!;
  expect(buy.disabled).toBe(true);
  const line = document.querySelector('p[role="status"]')!;
  expect(line.textContent).toContain("Taji isn't answering · last heard 2:41 PM");
  expect(buy.getAttribute("aria-describedby")).toBe(line.id);
  await act(async () => root!.unmount());
  await mountTicket([], { state: "on", heard: "2:41 PM", stale: true, window: true });
  expect(document.querySelector<HTMLButtonElement>('button[data-eid="tk.place"]')!.disabled).toBe(true);
  expect(document.querySelector('p[role="status"]')!.textContent).toContain("Taji has not answered since 2:41 PM");
});

test("a flagged field withdraws the send: Buy is disabled while the note says why, and a valid value enables it", async () => {
  await mountTicket();
  const input = qty();
  const buy = document.querySelector<HTMLButtonElement>('button[data-eid="tk.place"]')!;
  expect(buy.disabled).toBe(false);
  await focus(input);
  await typeInto(input, "0");
  await blur(input);
  expect(flagged(input)).toBe(true);
  expect(buy.disabled).toBe(true);
  expect(document.querySelector('[data-eid="tk.said"]')!.textContent).toBe(REASON);
  await typeInto(input, "25");
  expect(buy.disabled).toBe(false);
});

test("a blur that passes clears the flag: the next edit is not checked until blur or Enter", async () => {
  await mountTicket();
  const input = qty();
  await focus(input);
  await typeInto(input, "0");
  await blur(input);
  expect(flagged(input)).toBe(true);
  await focus(input);
  await typeInto(input, "100");
  await blur(input);
  expect(flagged(input)).toBe(false);
  await focus(input);
  await typeInto(input, "0");
  expect(flagged(input)).toBe(false);
});

test("an Enter that passes clears the flag", async () => {
  await mountTicket();
  const input = qty();
  await focus(input);
  await typeInto(input, "0");
  await key(input, "Enter");
  expect(flagged(input)).toBe(true);
  await typeInto(input, "25");
  await key(input, "Enter");
  await blur(input);
  await focus(input);
  await typeInto(input, "0");
  expect(flagged(input)).toBe(false);
});

test("blur after a commit shows the node's value, not the typed text", async () => {
  await mountTicket();
  const input = document.querySelector<HTMLInputElement>('input[data-eid="tk.price"]')!;
  await focus(input);
  await typeInto(input, "185");
  await blur(input);
  expect(input.value).toBe("185.00");
});

test("a field that turns disabled drops its unposted text and resets checking", async () => {
  const client = await mountTicket([{ stop: "184.00", take: DEFAULT_TAKE }]);
  const take = document.querySelector<HTMLInputElement>('input[data-eid="tk.exit.take.price"]')!;
  expect(take.disabled).toBe(false);
  expect(take.value).toBe(DEFAULT_TAKE);

  await focus(take);
  await typeInto(take, "abc");
  await blur(take);
  expect(flagged(take)).toBe(true);
  expect(take.value).toBe("abc");

  await act(async () => {
    client.setQueryData(["read", `trading/${SCHWAB}/draft`], { ...BASE_DRAFT, pairs: [{ stop: "184.00" }] });
    await new Promise((r) => setTimeout(r, 0));
  });
  expect(take.disabled).toBe(true);
  expect(flagged(take)).toBe(false);
  expect(take.value).toBe(DEFAULT_TAKE);

  await act(async () => {
    client.setQueryData(["read", `trading/${SCHWAB}/draft`], { ...BASE_DRAFT, pairs: [{ stop: "184.00", take: DEFAULT_TAKE }] });
    await new Promise((r) => setTimeout(r, 0));
  });
  expect(take.disabled).toBe(false);
  expect(take.value).toBe(DEFAULT_TAKE);
  await focus(take);
  await typeInto(take, "abc");
  expect(flagged(take)).toBe(false);
});

const stagedSeed = (account = SCHWAB, over: { draft?: Record<string, unknown>; ticket?: Record<string, unknown> } = {}) => ({
  ui: { stage: "live" },
  link: { accounts: [ROW, { ...ROW, id: "ibkr_live_999000010", brokerage: "ibkr", alias: "IBKR live ····999000010", tail: "999000010" }] },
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
    ...over.ticket,
  },
  [`trading/${account}/draft`]: { ...BASE_DRAFT, pairs: [], ...over.draft },
});

test("TicketBody in a pane keeps tk.head (without data-drag), tk.close and Escape discard, omits duplicate region role, and shows No order staged when empty", async () => {
  const realFetch = globalThis.fetch;
  const posted: string[] = [];
  globalThis.fetch = ((url: unknown) => {
    const path = String(url);
    if (!path.startsWith("/verb/")) return new Promise<Response>(() => {});
    posted.push(path);
    return Promise.resolve(new Response("{}"));
  }) as unknown as typeof fetch;
  try {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
    for (const [k, v] of Object.entries(stagedSeed())) client.setQueryData(["read", k], v);
    const host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    await act(async () => root!.render(createElement(QueryClientProvider, { client }, createElement(TicketBody, { chart: null, paneId: 2 }))));
    const tk = host.querySelector<HTMLElement>('[data-eid="tk"]')!;
    expect(tk.classList.contains("float")).toBe(false);
    expect(tk.hasAttribute("role")).toBe(false);
    expect(tk.hasAttribute("aria-label")).toBe(false);
    const head = host.querySelector('[data-eid="tk.head"]')!;
    expect(head).not.toBeNull();
    expect(head.hasAttribute("data-drag")).toBe(false);
    expect(host.querySelector('[data-eid="tk.symbol"]')?.textContent).toBe("AAPL");

    await act(async () => host.querySelector<HTMLElement>('[data-eid="tk.close"]')!.click());
    await act(async () => void tk.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
    await act(async () => void closeTopmost());
    expect(posted).toEqual([
      `/verb/trading/${SCHWAB}/draft/clear`,
      `/verb/trading/${SCHWAB}/draft/clear`,
      `/verb/trading/${SCHWAB}/draft/clear`,
    ]);

    await act(async () => {
      client.setQueryData(["read", `trading/${SCHWAB}/ticket`], { staged: false });
      client.setQueryData(["read", `trading/${SCHWAB}/draft`], null);
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(host.querySelector('[data-eid="tk.none"]')?.textContent).toContain("No order staged");
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("Ticket visibility mirrors Canvas without moving focus: two charts, maximized chart, tabbed behind watchlist, and book Modify on another account", async () => {
  const { queryClient } = await import("@taji/plugin/window");
  const realFetch = globalThis.fetch;
  const posted: string[] = [];
  globalThis.fetch = ((url: unknown) => {
    const path = String(url);
    if (!path.startsWith("/verb/")) return new Promise<Response>(() => {});
    posted.push(path);
    return Promise.resolve(new Response("{}"));
  }) as unknown as typeof fetch;
  try {
    queryClient.clear();
    const IBKR = "ibkr_live_999000010";
    for (const [k, v] of Object.entries({ ...stagedSeed(SCHWAB), ...stagedSeed(IBKR, { draft: { symbol: "MSFT", replaces: "ord-9" }, ticket: { header: "MSFT · Buy limit" } }) })) {
      queryClient.setQueryData(["read", k], v);
    }
    const twoChartsAndTicket = {
      popup: null,
      chart_pane_id: 1,
      sync: { symbol: false, interval: false, crosshair: false },
      layout: {
        kind: "tree",
        value: {
          focused: 2,
          root: { split: { id: 10, dir: "row", at: 16, a: { split: { id: 11, dir: "col", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, b: { stack: { panes: [3], active: 3 } } } },
        },
      },
      panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "chart" }, { paneId: 3, kind: "ticket" }],
    };
    queryClient.setQueryData(["read", "desk/d1/layout"], twoChartsAndTicket);
    const host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    const renderAt = (maximized: boolean) =>
      act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Ticket, { deskId: "d1", chart: null, maximized }))));

    // 1. Two charts with the non-primary (2) focused and a visible ticket pane (3): float stays closed, focus never moves.
    await renderAt(false);
    expect(host.querySelector('[data-eid="tk"]')).toBeNull();
    expect((queryClient.getQueryData(["read", "desk/d1/layout"]) as typeof twoChartsAndTicket).layout.value.focused).toBe(2);
    expect(posted).toEqual([]);

    // 2. Maximized chart (focused 2, not the ticket pane 3): the floating ticket draws.
    await renderAt(true);
    expect(host.querySelector('[data-eid="tk"]')?.classList.contains("float")).toBe(true);
    expect(posted).toEqual([]);

    // 3. Ticket tabbed behind watchlist (unmaximized): float draws on staged draft (never hidden in both places).
    await act(async () => {
      queryClient.setQueryData(["read", "desk/d1/layout"], {
        ...twoChartsAndTicket,
        layout: { kind: "tree", value: { focused: 2, root: { split: { id: 10, dir: "row", at: 16, a: { stack: { panes: [2], active: 2 } }, b: { stack: { panes: [4, 3], active: 4 } } } } } },
        panes: [{ paneId: 2, kind: "chart" }, { paneId: 4, kind: "watchlist" }, { paneId: 3, kind: "ticket" }],
      });
    });
    await renderAt(false);
    expect(host.querySelector('[data-eid="tk"]')?.classList.contains("float")).toBe(true);

    // 4. Book Modify on another account: float draws that account's modify when ticket pane is hidden, and yields with no focus move when visible.
    await act(async () => chooseBook(IBKR, "live"));
    expect(host.querySelector('[data-eid="tk.modify"]')?.getAttribute("data-replaces")).toBe("ord-9");
    // The modify's title names the order by side, qty and price, never its id.
    await act(async () => {
      queryClient.setQueryData(["read", `trading/${IBKR}/orders?working=1`], {
        rows: [{ intent_id: "ord-9", intent: { kind: { Order: { instrument: { Equity: { symbol: "MSFT" } }, side: "Buy", qty: "10", entry: { Limit: "410" }, tif: "Day" } } }, state: "Acked", line_state: "WORKING", resting_qty: "10", limit_now: "410" }],
      });
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(host.querySelector('[data-eid="tk.symbol"]')?.textContent).toBe("MSFT · Buy 10 @ 410.00");
    // A market order rests at no price: its title names none.
    await act(async () => {
      queryClient.setQueryData(["read", `trading/${IBKR}/orders?working=1`], {
        rows: [{ intent_id: "ord-9", intent: { kind: { Order: { instrument: { Equity: { symbol: "MSFT" } }, side: "Buy", qty: "10", entry: "Market", tif: "Day" } } }, state: "Acked", line_state: "WORKING", resting_qty: "10" }],
      });
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(host.querySelector('[data-eid="tk.symbol"]')?.textContent).toBe("MSFT · Buy 10");
    expect(host.querySelector('[data-eid="tk.modify"]')?.textContent).toBe("Buy Market 10");
    await act(async () => {
      queryClient.setQueryData(["read", "desk/d1/layout"], twoChartsAndTicket);
      await new Promise((r) => setTimeout(r, 0));
    });
    expect(host.querySelector('[data-eid="tk"]')).toBeNull();
    expect(posted).toEqual([]);
  } finally {
    globalThis.fetch = realFetch;
    queryClient.clear();
  }
});

test("Chain mode with no strike picked keeps the equity ticket; with LegTicket drawn, neither float nor pane ticket draws", async () => {
  const { queryClient } = await import("@taji/plugin/window");
  queryClient.clear();
  const equitySeed = stagedSeed(SCHWAB);
  for (const [k, v] of Object.entries(equitySeed)) queryClient.setQueryData(["read", k], v);
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () =>
    root!.render(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(ChainMode, { underlying: "equity:AAPL", onUnderlying: () => {} }),
        createElement(Ticket, { deskId: null, chart: null }),
        createElement(TicketBody, { chart: null, paneId: 2 }),
      ),
    ),
  );
  // No strike picked: LegTicket is absent, both float and pane TicketBody draw the equity draft.
  expect(host.querySelector('[data-eid="options.ticket"]')).toBeNull();
  expect(host.querySelectorAll('[data-eid="tk"]').length).toBe(2);

  // Strike picked: LegTicket mounts, chainShown becomes true, neither float nor pane TicketBody draws.
  await act(async () => {
    queryClient.setQueryData(["read", `trading/${SCHWAB}/draft`], {
      ...BASE_DRAFT,
      symbol: "option:AAPL261218C00180000",
      pairs: [],
    });
    await new Promise((r) => setTimeout(r, 0));
  });
  expect(host.querySelector('[data-eid="options.ticket"]')).not.toBeNull();
  expect(host.querySelectorAll('[data-eid="tk"]').length).toBe(0);
  queryClient.clear();
});

test("Ticket shows Order status unknown on a rejected fetch or 503 HTML, re-enables Send, and keeps a 4xx JSON refusal", async () => {
  const realFetch = globalThis.fetch;
  const { queryClient } = await import("@taji/plugin/window");
  const { inflight } = await import("@taji/plugin/window");
  await inflight.track(Promise.resolve({ status: 200, body: null }));
  queryClient.clear();
  const seed = stagedSeed(SCHWAB) as Record<string, unknown>;
  for (const [k, v] of Object.entries(seed)) queryClient.setQueryData(["read", k], v);
  const readReply = (url: string) => new Response(JSON.stringify(seed[url.slice("/read/".length)] ?? {}), { status: 200 });
  globalThis.fetch = (async (url: string) => {
    if (String(url).startsWith("/read/")) return readReply(String(url));
    throw new TypeError("network down");
  }) as unknown as typeof fetch;

  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(TicketBody, { chart: null }))));
  const sendBtn = () => host.querySelector<HTMLButtonElement>('button[data-eid="tk.place"]')!;
  const noteText = () => host.querySelector('[data-eid="tk.said"]')?.textContent ?? "";

  const clickSend = async () => {
    await act(async () => sendBtn().click());
    await until(() => !sendBtn().disabled);
  };

  try {
    await clickSend();
    expect(noteText()).toBe("Order status unknown. Check Positions.");
    expect(sendBtn().disabled).toBe(false);

    globalThis.fetch = (async (url: string) =>
      String(url).startsWith("/read/") ? readReply(String(url)) : new Response("<html>503</html>", { status: 503 })) as unknown as typeof fetch;
    await clickSend();
    expect(noteText()).toBe("Order status unknown. Check Positions.");
    expect(sendBtn().disabled).toBe(false);

    globalThis.fetch = (async (url: string) =>
      String(url).startsWith("/read/")
        ? readReply(String(url))
        : new Response(JSON.stringify({ error: "insufficient_buying_power", reason: "Over buying power" }), { status: 422 })) as unknown as typeof fetch;
    await clickSend();
    expect(noteText()).toBe("Over buying power");
    expect(sendBtn().disabled).toBe(false);
  } finally {
    globalThis.fetch = realFetch;
    queryClient.clear();
  }
});

const IBKR = "ibkr_live_999000010";
const NEXT = "01a1d1b3-aa55-76d7-a9a4-000000000002";
/** A ticket the router is asked for: its instrument names what it trades as. */
const ROUTABLE = { instrument: { item: "equity:AAPL", class: "equity", price_format: "decimal", trades_as: { Equity: { symbol: "AAPL" } }, facts: { ticks: [{ from: "0", increment: "0.01" }], qty_step: "1", min_qty: "1" } } };

/** The ticket over `seed`, its reads answered from it; every verb recorded, a place answered 202 and the router's ask
 *  held until `route` is called with the row it names. */
async function wired(seed: Record<string, unknown>) {
  const { queryClient } = await import("@taji/plugin/window");
  const { inflight } = await import("@taji/plugin/window");
  await inflight.track(Promise.resolve({ status: 200, body: null }));
  queryClient.clear();
  for (const [k, v] of Object.entries(seed)) queryClient.setQueryData(["read", k], v);
  const posts: { path: string; body: Record<string, unknown> }[] = [];
  let route = (_: string) => {};
  const routed = new Promise<string>((done) => (route = done));
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    const path = String(url);
    if (path.startsWith("/read/")) return Response.json(seed[path.slice("/read/".length)] ?? {});
    posts.push({ path: path.slice("/verb/".length), body: JSON.parse(String(init?.body ?? "{}")) });
    if (path.endsWith("/route")) return Response.json({ account: await routed });
    return Response.json({}, { status: path.endsWith("/place") ? 202 : 200 });
  }) as unknown as typeof fetch;
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(TicketBody, { chart: null }))));
  const press = (eid: string) => act(async () => host.querySelector<HTMLButtonElement>(`[data-eid="${eid}"]`)!.click());
  // The stub answers at once: settled once three turns pass with no further verb posted.
  const settle = () => quiet(() => String(posts.length));
  return { host, posts, route, press, settle, client: queryClient };
}

test("Buy pressed while the draft read trails the ticket's rev places nothing: the button showed the old terms, and the note says the draft changed", async () => {
  const realFetch = globalThis.fetch;
  try {
    const one = await wired(stagedSeed(SCHWAB, { ticket: { rev: NEXT, send: "Send — Buy 1,000 AAPL limit 185.00" } }));
    expect(one.host.querySelector('[data-eid="tk.place"]')?.textContent).toContain("100 AAPL");
    await one.press("tk.place");
    await one.settle();
    expect(one.posts.filter((post) => post.path.endsWith("/draft/place"))).toEqual([]);
    expect(one.host.querySelector('[data-eid="tk.said"]')?.textContent).toBe("The draft changed since it was read; nothing placed");
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("a place refused for legs Taji would hold asks with the kernel's reason; Buy places the same rev again with held: true, Cancel places nothing", async () => {
  const realFetch = globalThis.fetch;
  try {
    const reason = "2 legs would be held by Taji (TP1, SL1 · DepthExhausted); they trip only while Taji runs with a live feed; place with held: true to accept";
    const one = await wired(stagedSeed(SCHWAB, { draft: { pairs: [{ take: "190.00", stop: "180.00", qty: "100" }] } }));
    const answered = globalThis.fetch;
    globalThis.fetch = (async (url: string, init?: RequestInit) =>
      String(url).endsWith("/draft/place") && !JSON.parse(String(init?.body)).held
        ? (one.posts.push({ path: String(url).slice("/verb/".length), body: JSON.parse(String(init?.body)) }), Response.json({ error: "held_exits", reason, legs: ["TP1", "SL1"] }, { status: 409 }))
        : answered(url, init)) as unknown as typeof fetch;
    const places = () => one.posts.filter((post) => post.path.endsWith("/draft/place")).map((post) => [post.body.rev, post.body.held]);
    const why = () => document.querySelector('[data-eid="tk.confirm.held.why"]')?.textContent;
    const REV = "01a1d1b3-aa55-76d7-a9a4-000000000001";

    await one.press("tk.place");
    await one.settle();
    expect(why()).toBe(reason);
    await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="tk.confirm.held.keep"]')!.click());
    await one.settle();
    expect(why()).toBeUndefined();
    expect(places()).toEqual([[REV, undefined]]);

    await one.press("tk.place");
    await one.settle();
    await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="tk.confirm.held.send"]')!.click());
    await one.settle();
    expect(places()).toEqual([[REV, undefined], [REV, undefined], [REV, true]]);
    expect(why()).toBeUndefined();
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("a side flip is the kernel's draft/edit {side} on the rev the ticket read, never a restage from the window's copy", async () => {
  const realFetch = globalThis.fetch;
  try {
    const one = await wired(stagedSeed(SCHWAB, { draft: { pairs: [{ take: "190.00", stop: "180.00", qty: "100" }] } }));
    await one.press("tk.side.sell");
    await one.settle();
    expect(one.posts).toEqual([{ path: `trading/${SCHWAB}/draft/edit`, body: { side: "sell", rev: "01a1d1b3-aa55-76d7-a9a4-000000000001" } }]);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("under all, the router's answer landing after Buy restages nothing on the row it names", async () => {
  const realFetch = globalThis.fetch;
  try {
    chooseBook("all", "live");
    const one = await wired(stagedSeed(SCHWAB, { ticket: ROUTABLE }));
    expect(one.posts.map((post) => post.path)).toEqual(["trading/orders/equity/route"]);
    await one.press("tk.place");
    await one.settle();
    one.route(IBKR);
    await one.settle();
    expect(one.posts.map((post) => post.path)).toEqual(["trading/orders/equity/route", `trading/${SCHWAB}/draft/place`]);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("under all, the router's answer for a draft since edited elsewhere restages nothing over the edit", async () => {
  const realFetch = globalThis.fetch;
  try {
    chooseBook("all", "live");
    const seed = stagedSeed(SCHWAB, { ticket: ROUTABLE });
    const one = await wired(seed);
    // An agent's price edit: a new rev, the same order shape, so the router is not asked again.
    const moved = stagedSeed(SCHWAB, { ticket: { ...ROUTABLE, rev: NEXT }, draft: { rev: NEXT, price: "184.00" } });
    // React Query notifies on a timer: the edit is drawn only after a tick, and the router's answer must land after it.
    await act(async () => {
      for (const [k, v] of Object.entries(moved)) one.client.setQueryData(["read", k], v);
      await new Promise((r) => setTimeout(r, 0));
    });
    Object.assign(seed, moved);
    one.route(IBKR);
    await one.settle();
    expect(one.posts.map((post) => post.path)).toEqual(["trading/orders/equity/route"]);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("the ticket draws the kernel's spread, where its price sits against the book, and its tick value (decision 0001)", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const seed = stagedSeed(SCHWAB, {
    ticket: { spread: "0.02", price_against: "Ask − 34", stats: [{ label: "Tick", value: "$0.0001", basis: "$0.0001 = 0.0001 pt × $1" }] },
  });
  for (const [k, v] of Object.entries(seed)) client.setQueryData(["read", k], v);
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client }, createElement(TicketBody, { chart: null }))));
  expect(host.querySelector('[data-eid="tk.book.spread"]')?.textContent).toBe("Spread 0.02");
  expect(host.querySelector('[data-eid="tk.price"]')!.closest(".tk-row")!.querySelector(".tk-ann")?.textContent).toBe("Ask − 34");
  expect(host.querySelector('[data-eid="tk.info"]')?.textContent).toContain("Tick value0.0001 USD");
});

test("an exit's distance posts the kernel's {unit, value}, which prices it, and a switched-on exit starts at the kernel's default", async () => {
  const realFetch = globalThis.fetch;
  const posted: { path: string; body: Record<string, unknown> }[] = [];
  globalThis.fetch = ((url: unknown, init?: { body?: string }) => {
    const path = String(url);
    if (!path.startsWith("/verb/")) return new Promise<Response>(() => {});
    posted.push({ path, body: JSON.parse(init?.body ?? "{}") });
    return Promise.resolve(new Response("{}"));
  }) as unknown as typeof fetch;
  try {
    const by = { ticks: "25", pct: "0.14", usd: "25.00", balance_pct: null };
    const defaults = { take: "185.75", stop: "184.75", take_by: by, stop_by: by };
    const seed = stagedSeed(SCHWAB, {
      draft: { pairs: [{ stop: "184.00", qty: "100", take: null }] },
      ticket: { prices: { entry: "185.00", pairs: [{ take: null, stop: "184.00", qty: "100", reward_risk: null, take_by: null, stop_by: by }], next_pair_qty: "50", defaults, funds_pct: null } },
    });
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
    for (const [k, v] of Object.entries(seed)) client.setQueryData(["read", k], v);
    const host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    await act(async () => root!.render(createElement(QueryClientProvider, { client }, createElement(TicketBody, { chart: null }))));
    const distance = host.querySelector<HTMLInputElement>('input[data-eid="tk.exit.stop.distance"]')!;
    await focus(distance);
    await typeInto(distance, "30");
    await key(distance, "Enter");
    await act(async () => host.querySelector<HTMLElement>('[data-eid="tk.exit.take.on"]')!.click());
    const edits = posted.filter((one) => one.path.endsWith("/draft/edit")).map((one) => one.body.pairs);
    expect(edits).toEqual([[{ stop: { unit: "ticks", value: "30" } }], [{ take: "185.75", stop: "184.00" }]]);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("where the kernel serves no default exits (a coin, no known tick), a switched-on exit waits for the price typed, then stages it", async () => {
  const realFetch = globalThis.fetch;
  const posted: Record<string, unknown>[] = [];
  globalThis.fetch = ((url: unknown, init?: { body?: string }) => {
    const path = String(url);
    if (!path.startsWith("/verb/")) return new Promise<Response>(() => {});
    if (path.endsWith("/draft/edit")) posted.push(JSON.parse(init?.body ?? "{}"));
    return Promise.resolve(new Response("{}"));
  }) as unknown as typeof fetch;
  try {
    const seed = stagedSeed(SCHWAB, { draft: { symbol: "BTC/USD", price: "60000.12", spot: "60000.12" }, ticket: { header: "BTC/USD · Buy limit", class: "Crypto" } });
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
    for (const [k, v] of Object.entries(seed)) client.setQueryData(["read", k], v);
    const host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
    await act(async () => root!.render(createElement(QueryClientProvider, { client }, createElement(TicketBody, { chart: null }))));
    const stop = host.querySelector<HTMLInputElement>('input[data-eid="tk.exit.stop.price"]')!;
    expect(stop.disabled).toBe(true);
    await act(async () => host.querySelector<HTMLElement>('[data-eid="tk.exit.stop.on"]')!.click());
    expect(posted).toEqual([]);
    expect([stop.disabled, stop.value]).toEqual([false, ""]);
    expect(host.querySelector<HTMLInputElement>('input[data-eid="tk.exit.stop.distance"]')!.disabled).toBe(true);
    await focus(stop);
    await typeInto(stop, "59000");
    await key(stop, "Enter");
    expect(posted.map((one) => one.pairs)).toEqual([[{ stop: "59000" }]]);
  } finally {
    globalThis.fetch = realFetch;
  }
});

/** The ticket over a kernel that holds every `draft/edit` until `answer` is called, in the order posted. */
async function heldEdits() {
  const seed: Record<string, unknown> = stagedSeed(SCHWAB);
  const one = await wired(seed);
  const waiting: ((answer: Response) => void)[] = [];
  const stub = globalThis.fetch;
  globalThis.fetch = ((url: string, init?: RequestInit) => {
    const answered = stub(url, init);
    return String(url).endsWith("/draft/edit") ? new Promise<Response>((done) => waiting.push(done)) : answered;
  }) as unknown as typeof fetch;
  const at = <T extends HTMLElement = HTMLButtonElement>(eid: string) => one.host.querySelector<T>(`[data-eid="${eid}"]`)!;
  const answer = (body: unknown, status = 200) => act(async () => waiting.shift()!(Response.json(body, { status })));
  /** The kernel's draft moves to `rev`: its two nodes, read again from here on. */
  const seat = (rev: string, draft: Record<string, unknown>, ticket: Record<string, unknown> = {}) => Object.assign(seed, stagedSeed(SCHWAB, { draft: { rev, ...draft }, ticket: { rev, ...ticket } }));
  const side = () => ["buy", "sell"].filter((which) => at(`tk.side.${which}`).getAttribute("aria-pressed") === "true");
  const kind = () => one.host.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')!.dataset.eid;
  const places = () => one.posts.filter((post) => post.path.endsWith("/draft/place"));
  return { ...one, seed, at, answer, seat, side, kind, places, note: () => at("tk.said").textContent };
}

test("a side picked shows at the press; Buy is held, naming the draft's own side, until the draft holding it lands", async () => {
  const realFetch = globalThis.fetch;
  try {
    const one = await heldEdits();
    expect(one.at("tk.place").disabled).toBe(false);
    await one.press("tk.side.sell");
    expect(one.side()).toEqual(["sell"]);
    expect(one.at("tk.place").disabled).toBe(true);
    expect(one.at("tk.place").textContent).toStartWith("Buy");
    await act(async () => one.at("tk.head").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
    expect(one.places()).toEqual([]);
    // Accepted, its rereads out: the draft drawn is still the old one.
    const reads = globalThis.fetch;
    let land = () => {};
    const landing = new Promise<void>((done) => (land = done));
    globalThis.fetch = (async (url: string, init?: RequestInit) => (String(url).startsWith("/read/") && (await landing), reads(url, init))) as unknown as typeof fetch;
    one.seat(NEXT, { side: "Sell" });
    await one.answer({ rev: NEXT });
    await one.settle();
    expect([one.side(), one.at("tk.place").disabled]).toEqual([["sell"], true]);
    land();
    await until(() => !one.at("tk.place").disabled);
    expect(one.side()).toEqual(["sell"]);
    expect(one.at("tk.place").textContent).toStartWith("Sell");
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("a refused pick puts the kernel's value back and says why; so does one no answer came to", async () => {
  const realFetch = globalThis.fetch;
  try {
    const one = await heldEdits();
    await one.press("tk.side.sell");
    await one.answer({ error: "bad_ask", reason: "side is buy or sell" }, 400);
    await one.settle();
    expect(one.side()).toEqual(["buy"]);
    expect(one.note()).toBe("Side is buy or sell");
    expect(one.at("tk.place").disabled).toBe(false);
    globalThis.fetch = (async (url: string) => {
      if (String(url).startsWith("/read/")) return Response.json(one.seed[String(url).slice("/read/".length)] ?? {});
      throw new TypeError("network down");
    }) as unknown as typeof fetch;
    await one.press("tk.side.sell");
    await one.settle();
    expect(one.side()).toEqual(["buy"]);
    expect(one.note()).not.toBe("");
    expect(one.at("tk.place").disabled).toBe(false);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("a type and a time in force show at the press, each until its own draft lands; a refusal restores its own alone", async () => {
  const realFetch = globalThis.fetch;
  try {
    const one = await heldEdits();
    await one.press("tk.tab.stop");
    expect(one.kind()).toBe("tk.tab.stop");
    const tif = () => one.at("tk.tif").textContent;
    const was = tif();
    await one.press("tk.tif");
    await until(() => document.querySelector('[data-eid="tk.tif.menu"]') !== null);
    const gtc = [...document.querySelectorAll<HTMLElement>('[data-eid="tk.tif.menu"] [role="option"]')].find((row) => row.textContent!.includes("Good till canceled"))!;
    await act(async () => {
      gtc.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerType: "mouse" }));
      gtc.click();
    });
    expect(tif()).not.toBe(was);
    expect(one.posts).toHaveLength(1);
    one.seat(NEXT, { order_type: "stop" }, { order_type: "stop" });
    await one.answer({ rev: NEXT });
    await until(() => one.posts.length === 2);
    // The second names the first's rev, and is still out: its pick shows, the send held.
    expect(one.posts[1]!.body).toEqual({ tif: "GTC", rev: NEXT });
    expect([one.kind(), tif() !== was, one.at("tk.place").disabled]).toEqual(["tk.tab.stop", true, true]);
    await one.answer({ error: "bad_ask", reason: "a trailing stop is day or gtc" }, 400);
    await one.settle();
    expect([one.kind(), tif(), one.at("tk.place").disabled]).toEqual(["tk.tab.stop", was, false]);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("a pick the kernel's draft already held keeps its rev, and frees Buy", async () => {
  const realFetch = globalThis.fetch;
  try {
    const one = await heldEdits();
    await one.press("tk.side.sell");
    await one.answer({ rev: BASE_DRAFT.rev });
    await one.settle();
    expect([one.side(), one.at("tk.place").disabled]).toEqual([["buy"], false]);
  } finally {
    globalThis.fetch = realFetch;
  }
});
