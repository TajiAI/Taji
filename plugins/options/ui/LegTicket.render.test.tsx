import { expect, test } from "bun:test";
import { act } from "react";
import { registerDom, until } from "@taji/kit/test/dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import type { DraftNode, SpreadLeg } from "@taji/kit/trade/ticket";
import type { AccountRow, ChainRow } from "@taji/plugin";
import LegTicket from "./LegTicket";

const ROW = { id: "acct", brokerage: "schwab", live: true, alias: "Roth", tail: "0000", state: "bound", bound: true, approved: true } as unknown as AccountRow;
const DRAFT = { rev: "r1", symbol: "AAPL", price: "2.50", spot: "180.00", qty: "1", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" } as unknown as DraftNode;
const LEGS: SpreadLeg[] = [{ instrument: "option:AAPL261218C00180000", side: "Buy", ratio: 1 }];
const draw = () =>
  renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } })}>
      <LegTicket row={ROW} stage="live" draft={DRAFT} legs={LEGS} rowOf={() => undefined} onDrop={() => {}} />
    </QueryClientProvider>,
  );

test("the desktop ticket names its account and its stage above the foot", () => {
  const markup = draw();
  expect(markup).toContain('data-eid="options.ticket.to"');
  expect(markup).toContain("Roth");
  expect(markup.indexOf('data-eid="options.ticket.to"')).toBeLessThan(markup.indexOf("oxt-foot"));
  expect(markup).toContain('<span class="acct-stage live">Live</span>');
});

test("the phone sheet names its account and titles itself with the stage", async () => {
  if (!("document" in globalThis)) registerDom();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const { createRoot } = await import("react-dom/client");
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (_url: string) => Response.json({})) as unknown as typeof fetch;
  // happy-dom has no visual viewport, which the open sheet follows.
  Object.defineProperty(globalThis, "visualViewport", { value: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }), configurable: true });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={new QueryClient()}>
          <LegTicket row={ROW} stage="live" draft={DRAFT} legs={LEGS} rowOf={() => undefined} onDrop={() => {}} sheet={{ open: true, onClose: () => {} }} />
        </QueryClientProvider>,
      ),
    );
    expect(document.querySelector('[data-eid="options.ticket.to"]')?.textContent).toContain("Roth");
    expect(document.querySelector(".ks-title .acct-stage.live")?.textContent).toBe("Live");
  } finally {
    await act(async () => root.unmount());
    host.remove();
    globalThis.fetch = realFetch;
  }
});

test("LegTicket stepper inputs set inputMode=decimal and spellCheck=false", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const draft = {
    rev: "r1",
    symbol: "AAPL",
    price: "2.50",
    spot: "180.00",
    qty: "1",
    side: "Buy",
    order_type: "limit",
    trail: null,
    pairs: [],
    risk_budget: null,
    notional: null,
    tif: "DAY",
    session: "regular",
  } as unknown as DraftNode;
  const legs: SpreadLeg[] = [{ instrument: "option:AAPL261218C00180000", side: "Buy", ratio: 1 }];
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LegTicket row={ROW} stage="paper" draft={draft} legs={legs} rowOf={() => undefined} onDrop={() => {}} />
    </QueryClientProvider>,
  );
  const inputs = [...markup.matchAll(/<input[^>]*>/g)].map((m) => m[0]).filter((tag) => !tag.includes('aria-hidden="true"'));
  expect(inputs.length).toBe(2);
  for (const input of inputs) {
    expect(input).toContain('inputMode="decimal"');
    expect(input).toContain('spellCheck="false"');
  }
});

test("a leg-ticket place whose fetch never answers shows Order status unknown. Check Positions.", async () => {
  if (!("document" in globalThis)) registerDom();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const { createRoot } = await import("react-dom/client");
  const { queryClient } = await import("@taji/plugin/window");

  const realFetch = globalThis.fetch;
  const realTimeout = AbortSignal.timeout;
  const ticket = {
    staged: true,
    rev: "r1",
    header: "AAPL · Buy limit",
    class: "Option",
    prices: { entry: "2.50", pairs: [], next_pair_qty: "1", defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account: "acct", alias: "acct", live: false, rule: "auto", why: "", fee: null },
    stats: [],
    disposition: { chip: "CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: "Buy AAPL Call",
    can_send: true,
  };
  const draft = {
    rev: "r1",
    symbol: "AAPL",
    price: "2.50",
    spot: "180.00",
    qty: "1",
    side: "Buy",
    order_type: "limit",
    trail: null,
    pairs: [],
    risk_budget: null,
    notional: null,
    tif: "DAY",
    session: "regular",
  } as unknown as DraftNode;
  const legs: SpreadLeg[] = [{ instrument: "option:AAPL261218C00180000", side: "Buy", ratio: 1 }];

  queryClient.clear();
  queryClient.setQueryData(["read", "trading/acct/ticket"], ticket);
  queryClient.setQueryData(["read", "trading/acct/account"], { money: { buying_power: "5000" } });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);

  try {
    // The kernel's answer budget runs out when the test says so, not after a time the machine may not keep.
    const budgets = new Map<AbortSignal, AbortController>();
    AbortSignal.timeout = () => {
      const budget = new AbortController();
      budgets.set(budget.signal, budget);
      return budget.signal;
    };
    let expire: (() => void) | null = null;
    globalThis.fetch = ((url: string, init?: RequestInit) => {
      const u = String(url);
      if (u.startsWith("/read/")) {
        const body = u.endsWith("/ticket") ? ticket : u.endsWith("/account") ? { money: { buying_power: "5000" } } : draft;
        return Promise.resolve(new Response(JSON.stringify(body), { status: 200 }));
      }
      expire = () => budgets.get(init!.signal!)!.abort(new DOMException("timed out", "TimeoutError"));
      return new Promise<Response>((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason)));
    }) as typeof fetch;

    await act(async () =>
      root.render(
        <QueryClientProvider client={queryClient}>
          <LegTicket row={ROW} stage="paper" draft={draft} legs={legs} rowOf={() => undefined} onDrop={() => {}} />
        </QueryClientProvider>,
      ),
    );
    const submit = () => host.querySelector<HTMLButtonElement>('button[data-eid="options.ticket.submit"]')!;
    await act(async () => submit().click());
    await until(() => expire !== null);
    expect(submit().disabled).toBe(true);
    await act(async () => expire!());
    await until(() => !submit().disabled);
    expect(host.querySelector('[data-eid="options.ticket.said"]')?.textContent).toBe("Order status unknown. Check Positions.");
    expect(submit().disabled).toBe(false);
  } finally {
    await act(async () => root.unmount());
    host.remove();
    globalThis.fetch = realFetch;
    AbortSignal.timeout = realTimeout;
    queryClient.clear();
  }
});

test("a double click on Submit places once and shows no stale-draft refusal after the good place", async () => {
  if (!("document" in globalThis)) registerDom();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const { createRoot } = await import("react-dom/client");
  const { queryClient } = await import("@taji/plugin/window");

  const realFetch = globalThis.fetch;
  const ticket = {
    staged: true,
    rev: "r1",
    header: "AAPL · Buy limit",
    class: "Option",
    prices: { entry: "2.50", pairs: [], next_pair_qty: "1", defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account: "acct", alias: "acct", live: false, rule: "auto", why: "", fee: null },
    stats: [],
    disposition: { chip: "CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: "Buy AAPL Call",
    can_send: true,
  };
  const draft = { rev: "r1", symbol: "AAPL", price: "2.50", spot: "180.00", qty: "1", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" } as unknown as DraftNode;
  const legs: SpreadLeg[] = [{ instrument: "option:AAPL261218C00180000", side: "Buy", ratio: 1 }];
  queryClient.clear();
  queryClient.setQueryData(["read", "trading/acct/ticket"], ticket);
  queryClient.setQueryData(["read", "trading/acct/account"], { money: { buying_power: "5000" } });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const places: string[] = [];
  const stale = { error: "stale_draft", reason: "the draft changed since it was read; nothing placed" };

  try {
    globalThis.fetch = (async (url: string) => {
      const u = String(url);
      if (u.startsWith("/read/")) return Response.json(u.endsWith("/ticket") ? ticket : u.endsWith("/account") ? { money: { buying_power: "5000" } } : draft);
      places.push(u);
      // The kernel refuses a second place on the rev a place is out on.
      return places.length === 1 ? Response.json({}, { status: 202 }) : Response.json(stale, { status: 409 });
    }) as typeof fetch;

    await act(async () =>
      root.render(
        <QueryClientProvider client={queryClient}>
          <LegTicket row={ROW} stage="paper" draft={draft} legs={legs} rowOf={() => undefined} onDrop={() => {}} />
        </QueryClientProvider>,
      ),
    );
    const submit = host.querySelector<HTMLButtonElement>('button[data-eid="options.ticket.submit"]')!;
    await act(async () => {
      submit.click();
      submit.click();
    });
    await until(() => !submit.disabled);
    expect(places).toEqual(["/verb/trading/acct/draft/place"]);
    expect(host.querySelector('[data-eid="options.ticket.said"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
    globalThis.fetch = realFetch;
    queryClient.clear();
  }
});

test("a lone contract's Bid, Mark and leg mark are the kernel's live quote, not the chain's snapshot row", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const quote = { bid: "2.40", ask: "2.60", mid: "2.5", ts: "2026-11-30T15:00:00Z" };
  client.setQueryData(["read", "trading/acct/ticket"], { staged: true, rev: "r1", can_send: true, route: { error: "", reason: "" }, quote });
  const draft = { rev: "r1", symbol: "option:AAPL261218C00180000", price: "2.00", qty: "1", tif: "DAY" } as unknown as DraftNode;
  const legs: SpreadLeg[] = [{ instrument: "option:AAPL261218C00180000", side: "Sell", ratio: 1 }];
  const stale = { contract: "AAPL261218C00180000", bid: "2.00", ask: "2.20", mid: "2.10" } as ChainRow;
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <LegTicket row={ROW} stage="paper" draft={draft} legs={legs} rowOf={() => stale} onDrop={() => {}} />
    </QueryClientProvider>,
  );
  expect(markup).toContain("Bid\u00a0$2.40\u00a0• Mark\u00a0$2.50");
  expect(markup).toMatch(/class="oxt-mark num">\$2\.50</);
});

const CHAIN = { contract: "AAPL261218C00180000", root: "AAPL", expiry: "2026-12-18", strike: "180", right: "call", mid: "2.50", last: "2.45", volume: 50, open_interest: 1200, iv: "0.25", delta: "0.5", gamma: "0.05", theta: "-0.1", vega: "0.2", rho: "0.01" } as ChainRow;
const figures = (markup: string) => Object.fromEntries([...markup.matchAll(/data-figure="([^"]+)"><dt>[^<]*<\/dt><dd>([^<]*)<\/dd>/g)].map((m) => [m[1], m[2]]));

test("a lone contract's leg shows its book strip and discloses its chain row's IV, open interest and greeks; an unserved figure is —", () => {
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <LegTicket row={ROW} stage="live" draft={DRAFT} legs={LEGS} rowOf={(occ) => (occ === CHAIN.contract ? CHAIN : undefined)} onDrop={() => {}} />
    </QueryClientProvider>,
  );
  expect(markup).toContain('<details class="bk-fold" data-eid="options.ticket.stats">');
  // High, Low and Volume are the daily bar's, none streamed on a static render: not the chain row's volume.
  expect(Object.entries(figures(markup))).toEqual(Object.entries({
    Bid: "—",
    Ask: "—",
    Mark: "$2.50",
    "Previous close": "—",
    High: "—",
    Low: "—",
    "Last trade": "$2.45",
    "Implied volatility": "25.00%",
    Volume: "—",
    "Open interest": "1,200",
    Delta: "0.5000",
    Gamma: "0.0500",
    Theta: "−0.1000",
    Vega: "0.2000",
    Rho: "0.0100",
  }));
});

test("a spread's legs each disclose their figures under their best bid and ask on one row, a leg with no chain row all —", () => {
  const legs: SpreadLeg[] = [LEGS[0]!, { instrument: "option:AAPL261218C00190000", side: "Sell", ratio: 1 }];
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <LegTicket row={ROW} stage="live" draft={{ ...DRAFT, legs }} legs={legs} rowOf={(occ) => (occ === CHAIN.contract ? CHAIN : undefined)} onDrop={() => {}} />
    </QueryClientProvider>,
  );
  const stats = markup.split('<details class="bk-fold" data-eid="options.ticket.stats"').slice(1);
  expect(stats).toHaveLength(2);
  for (const one of stats) expect(one).toMatch(/<summary[^>]*>.*<span class="bk one num" data-eid="options.ticket.book">/);
  expect(figures(stats[1]!)["Implied volatility"]).toBe("—");
  expect(figures(stats[1]!).Delta).toBe("—");
});

test("a spread's ticket names who quoted its legs, live or late, and Taji for a figure it worked out", () => {
  const legs: SpreadLeg[] = [LEGS[0]!, { instrument: "option:AAPL261218C00190000", side: "Sell", ratio: 1 }];
  const drawn = (feed: string | null, computed: string[]) => {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
    const preview = { venue: null, fill: null, net: { mid: "1.10" }, natural: "1.20", payoff: null, contract: null, warnings: [], feed, greeks: { provider: "one", legs: [{ contract: "AAPL261218C00180000", computed }], net: {} } };
    client.setQueryData(["read", "trading/acct/ticket"], { staged: true, rev: "r1", can_send: true, route: { error: "", reason: "" }, preview });
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <LegTicket row={ROW} stage="paper" draft={{ ...DRAFT, legs }} legs={legs} rowOf={() => undefined} onDrop={() => {}} />
      </QueryClientProvider>,
    );
  };
  expect(drawn("opra", ["breakeven"])).toMatch(/data-eid="options\.ticket\.source"[^>]*>one<\/span>/);
  expect(drawn("opra", ["delta"])).toMatch(/data-eid="options\.ticket\.source"[^>]*>one and Taji<\/span>/);
  expect(drawn("delayed", [])).toContain('data-tip="Delayed data from one"');
});
