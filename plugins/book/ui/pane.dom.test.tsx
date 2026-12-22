// The pane over live frames: its activity is not recomputed by a positions frame, and a confirm closes when the position it asked about changes.
import { afterEach, expect, jest, setSystemTime, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import { turn } from "@taji/kit/test/until";

registerDom();
window.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
// Every read the test does not seed stays pending.
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { live, sent, watchPositions } = await import("@taji/plugin/test");
const { setTab } = await import("./panel");
const { default: Trading } = await import("./Trading");

const ACCOUNT = "alpaca_paper_1";
const LINK = { vault: { state: "unlocked" }, accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, alias: "", tail: "1", state: "bound", bound: true, approved: true, kind: "paper", reason: null, classes: ["equity"] }], venues: {} };
const ROW = { account: ACCOUNT, symbol: "AAPL", item: "equity:AAPL", net: "100", basis: "182.10", mark: "185.22", unrealized: "312.00", day_pnl: "312.00", pct: "1.71", ticks: "312", pnl_per_point: "100", tick: "0.01", as_of: null, liveness: "live", unconfirmed: false };
const unstated = { equity: [], cash: [], day_pnl: [], open_risk: [], realized_today: [], unrealized: [] };
const book = (net: string) => ({
  stage: "paper",
  since_utc: 0,
  accounts: [],
  positions: [{ symbol: "AAPL", item: "equity:AAPL", net, legs: [{ account: ACCOUNT, net }] }],
  placed: [],
  totals: { accounts: 1, positions: 1, equity: "1000", cash: "1000", day_pnl: "0", day_pct: "0", realized_today: "0", unrealized: "0", open_risk: null, capital_allocated_usd: "0", unstated },
});
// Drains the microtask that unsubscribes a stopped stream.
const asked = () => until(() => sent.some((one) => one.product === "positions"));

let cleanup: (() => Promise<void>)[] = [];
afterEach(async () => {
  for (const one of cleanup.splice(0).reverse()) await one();
  document.body.innerHTML = "";
});

async function pane(tab: "positions" | "activity", seeded: Record<string, unknown>) {
  setTab("d1/1", tab);
  const stop = watchPositions(ACCOUNT);
  await asked();
  const ask = sent.find((one) => one.product === "positions")!;
  const frame = (mark: string) => live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${ACCOUNT}/AAPL`, body: { ...ROW, mark } }] });
  frame("185.22");
  sent.length = 0;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [path, answer] of Object.entries({ link: LINK, ui: { stage: "paper" }, ...seeded })) client.setQueryData(["read", path], answer);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Trading chart={null} place="d1/1" />
      </QueryClientProvider>,
    ),
  );
  cleanup.push(async () => {
    await act(async () => root.unmount());
    stop();
    await turn();
    sent.length = 0;
  });
  return { host, client, frame };
}

test("a positions frame does not recompute the Activity log", async () => {
  let reads = 0;
  const row = { intent_id: "o1", intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "1", entry: "Market", tif: "Day" } } }, state: "Filled", at_utc: 1, acked_utc: 1 };
  const fill = { at: 2, instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "1", price: "185.00", fee: null, realized: null, order_id: "v1", closed: null, multiplier: null, basis_at_close: null };
  Object.defineProperty(fill, "id", { get: () => (reads++, "o1"), enumerable: true });
  const { host, frame } = await pane("activity", { [`trading/${ACCOUNT}/orders`]: { rows: [row], rows_total: 1 }, [`trading/${ACCOUNT}/fills`]: [fill] });
  expect(host.textContent).toContain("Order o1 successfully placed");
  const before = reads;
  expect(before).toBeGreaterThan(0);
  await act(async () => frame("186.00"));
  expect(reads).toBe(before);
});

test("a confirm closes unsent when the position it asked about changes under it", async () => {
  const path = "trading/book?stage=paper";
  const { host, client } = await pane("positions", { [path]: book("100") });
  await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label^="Close AAPL"]')!.click());
  expect(document.querySelector('[data-eid="trading.confirm"]')).not.toBeNull();
  // The same net again leaves it open.
  await act(async () => client.setQueryData(["read", path], book("100")));
  expect(document.querySelector('[data-eid="trading.confirm"]')).not.toBeNull();
  await act(async () => client.setQueryData(["read", path], book("60")));
  await until(() => document.querySelector('[data-eid="trading.confirm"]') === null);
});

test("Close position names each working order at its account that it cancels, and no other", async () => {
  const row = (id: string, over: object) => ({ intent_id: id, item: "equity:AAPL", line_state: "WORKING", state: "Acked", resting_qty: "40", price_now: "190.00", at_utc: 1, intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "100", entry: { Limit: { limit: "190" } }, tif: "Day" } } }, ...over });
  const other = { intent: { kind: { Order: { instrument: { Equity: { symbol: "MSFT" } }, side: "Buy", qty: "1", entry: "Market", tif: "Day" } } } };
  const rows = [row("o1", {}), row("o2", { state: "Filled", line_state: null, resting_qty: "0" }), row("o3", { item: "equity:MSFT", ...other })];
  const { host } = await pane("positions", { "trading/book?stage=paper": book("100"), [`trading/${ACCOUNT}/orders`]: { rows, rows_total: 3 } });
  await act(async () => host.querySelector<HTMLButtonElement>('button[aria-label^="Close AAPL"]')!.click());
  const said = document.querySelector('[data-eid="trading.confirm"]')!.textContent!;
  expect(said).toContain("Cancels 1 working order:");
  expect(said).toContain("Sell Limit 40 @ 190.00");
  expect(said).not.toContain("MSFT");
});

test("the stale warning turns at 120 s without any other re-render", async () => {
  const t0 = Date.parse("2026-10-05T14:00:00Z");
  const asOf = "2026-10-05T13:59:59Z";
  setSystemTime(new Date(t0));
  const stop = watchPositions(ACCOUNT);
  await asked();
  const ask = sent.find((one) => one.product === "positions")!;
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${ACCOUNT}/AAPL`, body: ROW }] });
  sent.length = 0;

  jest.useFakeTimers();
  setSystemTime(new Date(t0));
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [path, answer] of Object.entries({
    link: LINK,
    ui: { stage: "paper" },
    "trading/book?stage=paper": book("100"),
    [`trading/${ACCOUNT}/account`]: { money: { cash: "1000", equity: "1000", buying_power: "2000" }, as_of: asOf, paused_until: null, refresh_failed: null },
  })) {
    client.setQueryData(["read", path], answer);
  }
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    setTab("d1/1", "positions");
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Trading chart={null} place="d1/1" />
        </QueryClientProvider>,
      ),
    );
    expect(host.querySelector('[data-eid="trading.fresh"]')).toBeNull();
    await act(async () => jest.advanceTimersByTime(119_000));
    expect(host.querySelector('[data-eid="trading.fresh"]')).toBeNull();
    await act(async () => jest.advanceTimersByTime(1_000));
    expect(host.querySelector('[data-eid="trading.fresh"]')?.textContent).toContain("As of");
  } finally {
    await act(async () => root.unmount());
    jest.useRealTimers();
    setSystemTime();
    stop();
    await turn();
    sent.length = 0;
  }
});
