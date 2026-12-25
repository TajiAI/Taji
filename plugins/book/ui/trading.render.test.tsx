import { afterEach, expect, test } from "bun:test";
import { texts } from "@taji/kit/test/texts";
import { until, turn } from "@taji/kit/test/until";
import { readFileSync } from "node:fs";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { live, sent, watchPositions } from "@taji/plugin/test";
import { type LinkNode, Refused } from "@taji/plugin";
import { setTab } from "./panel";
import Trading from "./Trading";

const PLACE = "d1/1";
const ACCOUNT = "alpaca_paper_1";
const LINK = { vault: { state: "unlocked" }, accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, alias: "", tail: "1", state: "bound", bound: true, approved: true, kind: "paper", reason: null, classes: ["equity"] }], venues: {} } as unknown as LinkNode;

/** The pane over a kernel whose reads at the seeded paths answered (an `Error` refused it); every other read
 *  pending, as a server render fetches none. */
function shown(answers: Record<string, unknown>) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries({ link: LINK, ...answers })) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, fetchStatus: "idle" });
    else client.setQueryData(["read", path], answer);
  }
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Trading chart={null} place={PLACE} />
    </QueryClientProvider>,
  );
}

// A tab picked keeps its setting through `/verb`: answered here, nothing to keep it.
globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
// A turn of the event loop, which drains the microtask that unsubscribes a stopped stream.
const stops: (() => void)[] = [];
afterEach(async () => {
  for (const stop of stops.splice(0)) stop();
  await turn();
  sent.length = 0;
  setTab(PLACE, "positions");
});

/** The book's positions stream answered with `header` (a rows frame's fields, or an error frame's). */
async function streamed(header: object) {
  stops.push(watchPositions(ACCOUNT));
  await until(() => sent.some((one) => one.product === "positions"));
  const ask = sent.find((one) => one.product === "positions")!;
  live().frame({ id: ask.id, ...header });
}
const NONE_HELD = { type: "rows", view: "positions", rows: [{ id: `${ACCOUNT}/*`, body: { unrealized: "0", day: { realized: "0", unrealized: "0", pnl: "0" } } }] };
const unstated = { equity: [], cash: [], day_pnl: [], open_risk: [], realized_today: [], unrealized: [] };
/** The kernel's book over the one account: its totals, which the strip reads. */
const BOOK = { stage: "paper", since_utc: 0, accounts: [], positions: [], placed: [], totals: { accounts: 1, positions: 0, equity: "1000", cash: "1000", day_pnl: "0", day_pct: "0", realized_today: "0", unrealized: "0", open_risk: null, capital_allocated_usd: "0", unstated } };
const ANSWERED = { ui: { stage: "paper" }, [`trading/${ACCOUNT}/account`]: { money: { cash: "1000", equity: "1000", buying_power: "2000" } }, "trading/book?stage=paper": BOOK };

const strip = (markup: string) => /data-eid="trading.money">(.*?)<div[^>]*class="tp-tabs"/.exec(markup)?.[1] ?? "";

test("while ui and the book's account are read, the figures are blank and the table says no empty line", () => {
  for (const answers of [{}, { ui: { stage: "paper" } }]) {
    const markup = shown(answers);
    expect(strip(markup)).toContain("Account balance");
    expect(strip(markup)).not.toContain("—");
    expect(markup).not.toContain("There is no trading data here yet");
    expect(markup).not.toContain('class="tp-n"');
    expect(markup).not.toContain('data-eid="trading.refused"');
  }
});

test("answered, the figures are the kernel's book's and an empty tab says its line", async () => {
  await streamed(NONE_HELD);
  const markup = shown(ANSWERED);
  expect(strip(markup)).toContain("$1,000.00");
  expect(markup).toContain("There is no trading data here yet");
  expect(markup).toContain('<span class="tp-n">0</span>');
});

test("buying power reads per account, never a sum, and every tab leads with the account", async () => {
  await streamed(NONE_HELD);
  for (const tab of ["positions", "orders", "history", "trades", "balance", "activity"] as const) {
    setTab(PLACE, tab);
    const markup = shown({ ...ANSWERED, [`trading/${ACCOUNT}/orders`]: [], [`trading/${ACCOUNT}/fills`]: [], [`trading/${ACCOUNT}/trades`]: { rows: [], rows_total: 0 } });
    expect([tab, /<th[^>]*>(<button[^>]*>)?Account</.test(markup)]).toEqual([tab, true]);
    expect(strip(markup)).toContain('data-eid="trading.per-account"');
    expect(strip(markup)).not.toContain("$2,000.00");
  }
});

test("one account's available funds are its own buying power, in the currency it is kept in", async () => {
  await streamed(NONE_HELD);
  for (const [currency, funds] of [[undefined, "$2,000.00"], ["JPY", "¥2,000"]] as const) {
    const book = { ...BOOK, accounts: [{ id: ACCOUNT, buying_power: "2000", currency }] };
    expect(strip(shown({ ...ANSWERED, "trading/book?stage=paper": book }))).toContain(`>${funds}<`);
  }
});

test("the sim, stating no balance, is named beside the totals that leave it out", async () => {
  await streamed(NONE_HELD);
  const book = { ...BOOK, totals: { ...BOOK.totals, unstated: { ...unstated, cash: [ACCOUNT], equity: [ACCOUNT] } } };
  // One account alone states nothing to exclude it from.
  expect(shown({ ...ANSWERED, "trading/book?stage=paper": book })).not.toContain('data-eid="trading.excluded"');
  // One kept in euros states a balance the dollar totals cannot show, so its dashes say why.
  const euros = shown({ ...ANSWERED, "trading/book?stage=paper": { ...book, accounts: [{ id: ACCOUNT, buying_power: "2000", currency: "EUR" }] } });
  expect(euros).toContain("it states no balance in dollars");
});

test("with ui and the account answered, a tab whose own reads pend shows no count, no 0 and no empty line", async () => {
  // Positions pend on their stream, orders on their read: each tab's count and table wait on its own.
  for (const tab of ["positions", "orders"] as const) {
    setTab(PLACE, tab);
    const markup = shown(ANSWERED);
    expect(strip(markup)).toContain("$1,000.00");
    expect(markup).not.toContain("There is no trading data here yet");
    expect(markup).not.toContain('class="tp-n"');
  }
  // The stream answered, Positions counts its 0 and says its empty line; Orders, its read pending, still neither.
  await streamed(NONE_HELD);
  setTab(PLACE, "positions");
  expect(shown(ANSWERED)).toContain("There is no trading data here yet");
  setTab(PLACE, "orders");
  const orders = shown(ANSWERED);
  expect(orders).not.toContain("There is no trading data here yet");
  expect(orders.match(/class="tp-n"/g)?.length).toBe(1);
  // Nor do its status filters count a 0 before the orders answer.
  expect(orders).not.toMatch(/class="tp-sub"[^>]*>[A-Za-z]+ 0</);
  expect(shown({ ...ANSWERED, [`trading/${ACCOUNT}/orders`]: [] })).toMatch(/class="tp-sub"[^>]*>All 0</);
});

test("a refused positions stream says its words in the strip, its PnL blank", async () => {
  await streamed({ type: "error", status: 500, error: { error: "io", reason: "positions unreadable" } });
  const markup = shown(ANSWERED);
  expect(markup).toContain('data-eid="trading.refused"');
  expect(strip(markup)).toMatch(/positions unreadable/i);
  expect(strip(markup)).not.toContain("—");
});

test("a refused ui or account says the kernel's words in the strip, never the frame forever", () => {
  const ui = shown({ ui: new Refused("ui", 500, { error: "io", reason: "ui unreadable" }) });
  expect(ui).toContain('data-eid="trading.refused"');
  expect(ui).toMatch(/ui unreadable/i);
  const account = shown({ ui: { stage: "paper" }, [`trading/${ACCOUNT}/account`]: new Refused("account", 500, { error: "io", reason: "account unreadable" }) });
  expect(account).toMatch(/account unreadable/i);
  expect(strip(account)).not.toContain("—");
});

test("a row's act names its symbol and side, and no head claims a sort before one is picked", async () => {
  await streamed(NONE_HELD);
  setTab(PLACE, "orders");
  const order = { order_id: "v9", venue_held: true, symbol: "TSLA", side: "Sell", exec: "STP", price: "425.00", qty: "10", tif: "Day", state: "accepted", cancelable: true };
  const markup = shown({ ...ANSWERED, [`trading/${ACCOUNT}/orders`]: { rows: [order] } });
  expect(markup).toContain('aria-label="Cancel TSLA sell"');
  expect(markup).not.toContain("aria-sort");
});

test("the orders table has a Filled column and says Partially filled for a part-filled order", async () => {
  await streamed(NONE_HELD);
  setTab(PLACE, "orders");
  const order = {
    intent_id: "i1",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "100", entry: { Limit: "180.00" }, tif: "Day" } } },
    state: "PartiallyFilled",
    line_state: "WORKING",
    filled_qty: "60",
    resting_qty: "40",
  };
  const markup = shown({ ...ANSWERED, [`trading/${ACCOUNT}/orders`]: { rows: [order] } });
  expect(markup).toMatch(/<th[^>]*>(<button[^>]*>)?Filled</);
  expect(markup).toContain("Partially filled");
  expect(markup).toContain(">60<");
});

test("a closed trade's PnL is headed as the gross figure it is, beside the fees the kernel states", async () => {
  await streamed(NONE_HELD);
  setTab(PLACE, "trades");
  const trade = { id: "t1", instrument: { Equity: { symbol: "AAPL" } }, side: "long", qty: "1", entry_price: "100", exit_price: "105", opened_at: 1_700_000_000, closed_at: 1_700_000_600, last_at: 1_700_000_600, pnl: "5", fees: "4.5", return_pct: "5", fills: ["x1", "x2"] };
  const cells = (fees: string | null) => {
    const markup = shown({ ...ANSWERED, [`trading/${ACCOUNT}/orders`]: [], [`trading/${ACCOUNT}/trades`]: { rows: [{ ...trade, fees }], rows_total: 1 } });
    const heads = texts(markup, ".tp-table th");
    const body = texts(markup, ".tp-table tbody td");
    const pnl = heads.indexOf("PnL");
    return [0, 1, 2].map((row) => (row ? body.slice((row - 1) * heads.length) : heads).slice(pnl, pnl + 2));
  };
  // The exit's row states the trade's money; the entry's states none.
  expect(cells("4.5")).toEqual([["PnL", "Fees"], ["+5.00 USD", "4.50"], ["", ""]]);
  expect(cells(null)).toEqual([["PnL", "Fees"], ["+5.00 USD", "—"], ["", ""]]);
});

test("two places keep separate tabs, and a new place opens on the last pick", () => {
  const activeTab = (place: string) => {
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
    client.setQueryData(["read", "link"], LINK);
    client.setQueryData(["read", "ui"], { stage: "paper" });
    const markup = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Trading chart={null} place={place} />
      </QueryClientProvider>,
    );
    return /data-tab="([^"]+)"[^>]*aria-selected="true"/.exec(markup)?.[1] ?? /aria-selected="true"[^>]*data-tab="([^"]+)"/.exec(markup)?.[1];
  };
  setTab("d1/1", "orders");
  setTab("d1/2", "history");
  expect(activeTab("d1/1")).toBe("orders");
  expect(activeTab("d1/2")).toBe("history");
  expect(activeTab("d1/9")).toBe("history");
});

test("a mounted pane without its own key snapshots the last pick at mount and does not follow another pane live", async () => {
  const { registerDom } = await import("@taji/kit/test/dom");
  if (!globalThis.document) registerDom();
  globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const { act } = await import("react");
  const { createRoot } = await import("react-dom/client");
  setTab("d1/1", "positions");
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link"], LINK);
  client.setQueryData(["read", "ui"], { stage: "paper" });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <Trading chart={null} place="d1/3" />
      </QueryClientProvider>,
    );
  });
  const selected = () => host.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.dataset.tab;
  expect(selected()).toBe("positions");
  await act(async () => setTab("d1/1", "orders"));
  expect(selected()).toBe("positions");
  await act(async () => setTab("d1/3", "history"));
  expect(selected()).toBe("history");
  await act(async () => root.unmount());
  host.remove();
});

test("B5a: an unpicked book pane keeps what it opened on across remounts even after another pane picks", async () => {
  const { registerDom } = await import("@taji/kit/test/dom");
  if (!globalThis.document) registerDom();
  const posts: { key: string; value: unknown }[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    if (String(input).endsWith("/verb/ui/settings/set")) posts.push(JSON.parse(String(init?.body)));
    return new Response("{}");
  }) as unknown as typeof fetch;
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const { act } = await import("react");
  const { createRoot } = await import("react-dom/client");
  const { keep } = await import("@taji/plugin");
  keep("taji.trading.tab", null);
  keep("taji.trading.scope", null);
  posts.length = 0;

  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link"], LINK);
  client.setQueryData(["read", "ui"], { stage: "paper" });

  const mount = async (place: string) => {
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    await act(async () => {
      root.render(
        <QueryClientProvider client={client}>
          <Trading chart={null} place={place} />
        </QueryClientProvider>,
      );
    });
    return {
      selected: () => host.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.dataset.tab,
      unmount: async () => {
        await act(async () => root.unmount());
        host.remove();
      },
    };
  };

  const b = await mount("d1/20");
  expect(b.selected()).toBe("positions");
  expect(posts).toEqual([
    { key: "taji.trading.tab.d1.20", value: "positions" },
    { key: "taji.trading.scope.d1.20", value: "symbol" },
  ]);

  await act(async () => setTab("d1/21", "orders"));
  await b.unmount();

  posts.length = 0;
  const bAgain = await mount("d1/20");
  expect(bAgain.selected()).toBe("positions");
  expect(posts).toEqual([]);
  await bAgain.unmount();
});

test("a pane too short for the book scrolls the whole column under pinned tabs, so every control stays in reach", () => {
  const css = readFileSync(new URL("./trading.css", import.meta.url), "utf8");
  const rule = (selector: string) => css.match(new RegExp(`(?:^|\\n)${selector.replace(".", "\\.")}\\{([^}]*)\\}`))?.[1] ?? "";
  // The column scrolls once its parts' least heights pass the pane's: the money strip whole, the body at least its head and a row.
  expect(rule(".tp")).toContain("overflow:auto");
  expect(rule(".tp-ro")).toContain("flex:none");
  expect(rule(".tp-scroll")).toContain("min-height:84px");
  // The tabs stay on screen while it does, and a scroll into view clears them.
  expect(rule(".tp-tabs")).toContain("position:sticky");
  expect(rule(".tp")).toContain("scroll-padding-top:36px");
});

test("a refused analytics read says its words in the strip", async () => {
  await streamed(NONE_HELD);
  setTab(PLACE, "analytics");
  const markup = shown({ ...ANSWERED, [`trading/${ACCOUNT}/analytics`]: new Refused(`trading/${ACCOUNT}/analytics`, 500, { error: "io", reason: "analytics unreadable" }) });
  expect(markup).toContain('data-eid="trading.refused"');
  expect(strip(markup)).toMatch(/analytics unreadable/i);
});

test("orders the kernel cut say Latest N of M, on Orders and Order history; none cut say nothing", async () => {
  await streamed(NONE_HELD);
  const row = (id: string) => ({ intent_id: id, intent: { kind: { Order: { instrument: { Equity: { symbol: "BIL" } }, side: "Buy", qty: "1", entry: "Market", tif: "Day" } } }, state: "Filled", at_utc: 1, acked_utc: 1 });
  for (const tab of ["orders", "history"] as const) {
    setTab(PLACE, tab);
    const orders = `trading/${ACCOUNT}/orders`;
    expect(shown({ ...ANSWERED, [orders]: { rows: [row("a"), row("b")], rows_total: 5 } })).toContain("Latest 2 of 5 orders");
    expect(shown({ ...ANSWERED, [orders]: { rows: [row("a"), row("b")], rows_total: 2 } })).not.toContain("Latest");
  }
});
