// A chart returned to draws the bars it left with until its load lands: they are no price of now, so no last-price tag
// states one and no order takes its side or price from them; a refusal takes their place.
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
const VIEW = "desk/d/chart/1/view";
const viewOf = (symbol: string, timeframe = "1m") => ({
  symbol: `equity:${symbol}`,
  timeframe,
  instrument: { item: `equity:${symbol}`, class: "equity", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.01" }] }, trades_as: { Equity: { symbol } } },
});
const posts: { route: string; body: Record<string, unknown> }[] = [];
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      posts.push({ route: url.slice("/verb/".length), body: JSON.parse(String(init?.body ?? "{}")) });
      return Response.json({});
    }
    if (url === "/read/ui/settings") return Response.json({});
    return new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const barsAt = (symbol: string, c: number, timeframe = "1m") => barRows(Array.from({ length: 8 }, (_, i) => ({ symbol, timeframe, t: T0 + 60 * i, o: c, h: c + 1, l: c - 1, c, v: 10, closed: true })));
const asked = (symbol: string, timeframe = "1m") => sent.findLast((ask) => ask.type === "stream" && ask.product === "bars" && ask.symbols?.[0] === `equity:${symbol}` && ask.timeframe === timeframe);
/** The last-price tag's words, null while none is drawn. */
const tag = () => document.querySelector('[data-eid="pane.last"]')?.textContent ?? null;
const staged = () => posts.filter((one) => one.route.endsWith("/draft/stage"));

/** A pane that drew `symbol` at 100, left it for MSFT and came back: its kept bars drawn, its new load out. */
async function returned(symbol: string) {
  posts.length = sent.length = 0;
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  const reads: Record<string, unknown> = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/draft`]: null,
    [`trading/${ACCOUNT}/ticket`]: { staged: false },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: [] },
    [`trading/${ACCOUNT}/plans`]: [],
    [VIEW]: viewOf(symbol),
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const show = (view: object) => act(async () => client.setQueryData(["read", VIEW], view));
  const load = (symbol: string, c: number) => act(async () => live().frame({ type: "rows", id: asked(symbol)!.id, history: true, load: true }, barsAt(symbol, c)));
  await until(() => asked(symbol) !== undefined);
  await load(symbol, 100);
  await until(() => tag() !== null);
  await show(viewOf("MSFT"));
  await until(() => asked("MSFT") !== undefined);
  await load("MSFT", 400);
  await until(() => tag()?.includes("400") === true);
  sent.length = 0;
  await show(viewOf(symbol));
  await until(() => asked(symbol) !== undefined);
  return { show, load, leave: () => act(async () => root.unmount()) };
}
const pressTicket = () => act(async () => void window.dispatchEvent(new Event(TICKET)));

test("kept bars are drawn with no last-price tag and give ⇧T no price; their load gives both", async () => {
  const at = await returned("AAPL");
  expect(document.querySelector("[data-last-x]")).not.toBeNull();
  expect(tag()).toBeNull();
  await pressTicket();
  await until(() => document.body.textContent!.includes("Not sent: The last price is still loading"));
  expect(staged()).toEqual([]);

  await at.load("AAPL", 105);
  await until(() => tag() !== null);
  expect(tag()).toContain("105");
  await pressTicket();
  await until(() => staged().length > 0);
  expect(staged()[0]!.body).toMatchObject({ price: "105.00", spot: "105.00" });
  await at.leave();
});

test("kept bars a change of interval holds on are still no price", async () => {
  const at = await returned("NVDA");
  await at.show(viewOf("NVDA", "5m"));
  await until(() => asked("NVDA", "5m") !== undefined);
  expect(tag()).toBeNull();
  await pressTicket();
  await until(() => document.body.textContent!.includes("Not sent: The last price is still loading"));
  expect(staged()).toEqual([]);
  await at.leave();
});

test("a load refused while its bars are kept shows its refusal in their place", async () => {
  const at = await returned("AMD");
  expect(document.querySelector('[data-eid="state.pane.dead"]')).toBeNull();
  await act(async () => live().frame({ type: "status", id: asked("AMD")!.id, symbol: "equity:AMD", provider: "failed", liveness: "disconnected", delay_s: null, last_tick_utc: null, session: null, adjusted: null, error: "alpaca: not linked", code: "not_served" }));
  await until(() => document.querySelector('[data-eid="state.pane.dead"]') !== null);
  expect(tag()).toBeNull();
  await at.leave();
});
