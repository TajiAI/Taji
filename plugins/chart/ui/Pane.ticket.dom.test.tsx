// ⇧T opens or shuts the ticket by what the ticket shows: open only while `trading/<acct>/ticket` and `draft` are both set, so
// a draft left staged after the ticket closed is not "open", and the next ⇧T opens a ticket rather than clearing a draft nobody sees.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
const { TICKET } = await import("@taji/kit/trade/ticket");
const { default: Pane } = await import("./Pane");

const ACCOUNT = "alpaca_paper_0000107";
const T0 = 1_791_878_400;
const instrument = { item: "equity:AAPL", class: "equity", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.01" }] }, trades_as: { Equity: { symbol: "AAPL" } } };
const draft = { rev: 1, symbol: "equity:AAPL", price: "185.00", spot: "185.22", qty: "10", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" };
const posts: string[] = [];
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      posts.push(url.slice("/verb/".length));
      return Response.json({});
    }
    if (url === "/read/desk/d/chart/1/view") return Response.json({ symbol: "equity:AAPL", timeframe: "1m", instrument });
    if (url === "/read/ui/settings") return Response.json({});
    return new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const bar = (i: number) => ({ symbol: "AAPL", timeframe: "1m", t: T0 + 60 * i, o: 185, h: 186, l: 184, c: 185.22, v: 10, closed: true });

test("⇧T with a draft staged and no ticket open opens the ticket, not clears the draft", async () => {
  const client = new QueryClient();
  const reads: Record<string, unknown> = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/draft`]: draft,
    // The kernel's closed ticket, as it serves it: a read, never null.
    [`trading/${ACCOUNT}/ticket`]: { staged: false },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: [] },
    [`trading/${ACCOUNT}/plans`]: [],
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const asked = () => sent.findLast((ask) => ask.product === "bars" && ask.timeframe === "1m");
  await until(() => asked() !== undefined);
  await act(async () => live().frame({ type: "rows", id: asked()!.id, history: true, load: true }, barRows(Array.from({ length: 8 }, (_, i) => bar(i)))));
  posts.length = 0;
  await act(async () => void window.dispatchEvent(new Event(TICKET)));
  await until(() => posts.length > 0);
  expect(posts.some((route) => route.endsWith("/draft/clear"))).toBe(false);
  expect(posts.some((route) => route.includes("/draft"))).toBe(true);
  await act(async () => root.unmount());
});
