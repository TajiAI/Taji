import { stageOrder } from "@taji/plugin/window";
import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { hold, limitAt, plusAt, useChartOrders } from "./AxisMenu";
import { EQUITY, fmtPrice, specOf, type Spec } from "@taji/kit/chart/instrument";
import { LinkNow, type Link } from "@taji/kit/state/link";

/** A linear price scale drawing `[low, high]` over a 691 px price pane. */
const scale = (low: number, high: number) => {
  const at = (price: number) => ((high - price) / (high - low)) * 691;
  at.invert = (y: number) => high - (y / 691) * (high - low);
  return at;
};
const inPrice = (y: number) => y >= 0 && y <= 691;
const ON = "AAPL|5m";
const DIGITS = 2;
const words = (price: number) => fmtPrice(price, EQUITY, DIGITS);

test("with the pointer resting on the axis +, its tag, its rows' stage and the trading keys read one price through a rescale", () => {
  // A refit under the still pointer: the ticket opening (a 0.4 px move), a live tick's autoscale.
  const before = scale(180.1, 186.4);
  const after = scale(180.09, 186.41);
  // Pointer y's on and a hair either side of each tick boundary from 183.005 to 183.205.
  const ys = Array.from({ length: 21 }, (_, n) => before(183.005 + n * 0.01)).flatMap((y) => [y - 0.01, y, y + 0.01]);
  for (const y of ys) {
    // The pointer on the + aims the crosshair at its y too, and that y stays where the pointer left it.
    const follow = { py: y, held: hold(y, before, ON), lastY: before(185.22) };
    const read = plusAt(follow, before, inPrice, ON, EQUITY, DIGITS);
    // The menu opens at the price the + reads; its row's act posts that (`useChartOrders`'s `order`), and the
    // ticket's place posts no price: the kernel places the draft.
    const staged = stageOrder("taji_sim", { symbol: "equity:AAPL", price: read.px.toFixed(DIGITS), spot: "185.22", side: "buy", order_type: "limit", live: false }).body as { price: string };
    // After the refit the tag and ⌥⇧B (Pane's `limit` key) read `plusAt` on the same follow.
    const now = plusAt(follow, after, inPrice, ON, EQUITY, DIGITS);
    expect({ y, tag: words(now.px) }).toEqual({ y, tag: words(Number(staged.price)) });
    expect(now.off).toBe(false);
  }
});

test("a hold off the price pane or from another chart stands nowhere and orders nothing", () => {
  const before = scale(180.1, 186.4);
  const held = hold(before(183.12), before, ON);
  // The range refit above the held price: it would draw under the price pane, over the time axis.
  const off = plusAt({ py: null, held, lastY: 100 }, scale(184, 190), inPrice, ON, EQUITY, DIGITS);
  expect(off).toMatchObject({ off: true, y: 100 });
  // A symbol or interval change: AAPL's hold is not TSLA's.
  const other = plusAt({ py: null, held, lastY: 100 }, before, inPrice, "TSLA|5m", EQUITY, DIGITS);
  expect(other.off).toBe(true);
  // The same hold on its own chart and range stands at its price.
  expect(words(plusAt({ py: null, held, lastY: 100 }, before, inPrice, ON, EQUITY, DIGITS).px)).toBe("183.12");
});

test("the + snaps an order price on the tick at that price, not at the last's: a cent over $1 with the last under", () => {
  const spec = specOf({ item: "equity:SNDL", class: "equity", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }] } });
  const at = scale(0.9, 1.1);
  const px = (price: number) => plusAt({ py: at(price), held: null, lastY: at(0.98) }, at, inPrice, ON, spec, 4).px;
  expect([px(1.0537), px(0.98537)]).toEqual([1.05, 0.9854]);
});

/** `useChartOrders` on `item` as the chart renders it, on the paper stage with no account picked (the router's). */
function chartOrders(item: string, spec: Spec, last: number | null, link: Link = { state: "on", heard: null, stale: false }) {
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { stage: "paper" });
  client.setQueryData(["read", "link"], { accounts: [] });
  let orders: ReturnType<typeof useChartOrders> | null = null;
  const Probe = () => ((orders = useChartOrders(item, spec, 2, () => last)), null);
  renderToStaticMarkup(createElement(LinkNow.Provider, { value: link }, createElement(QueryClientProvider, { client }, createElement(Probe))));
  return orders!;
}

const real = globalThis.fetch;
afterEach(() => void (globalThis.fetch = real));

test("an @NQ chart's rows name the contract it trades as and route and stage that contract", async () => {
  const roll: Spec = { ...EQUITY, class: "future", tick: 0.25, multiplier: 20, trades_as: { Future: { root: "NQ", year: 2026, month: 12 } } };
  const orders = chartOrders("continuous:@NQ", roll, 20_000);
  expect(orders.kinds.map((kind) => orders.word(kind, 20_000))).toEqual(["Buy 1 NQZ26 @ 20,000.00 limit", "Sell 1 NQZ26 @ 20,000.00 stop"]);
  const posts: { path: string; body: Record<string, unknown> }[] = [];
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const path = String(url).replace("/verb/", "");
    posts.push({ path, body: JSON.parse(String(init.body)) });
    return new Response(JSON.stringify(path.endsWith("/route") ? { account: "tradestation_paper_0000168" } : {}), { status: 200 });
  }) as typeof fetch;
  expect(await orders.order("limit", 20_000, undefined, "none")).toBeNull();
  expect(posts.map((one) => one.path)).toEqual(["trading/orders/future/route", "trading/tradestation_paper_0000168/draft/stage"]);
  expect(posts[0]!.body.kind).toMatchObject({ Order: { instrument: { Future: { root: "NQ", year: 2026, month: 12 } } } });
  expect(posts[1]!.body).toMatchObject({ symbol: "future:NQZ26", price: "20000.00", order_type: "limit" });
});

test("a roll whose contract is still being read, or trades as none, offers no order row", () => {
  const roll: Spec = { ...EQUITY, class: "future", tick: 0.25 };
  for (const trades_as of [undefined, null]) expect(chartOrders("continuous:@NQ", { ...roll, trades_as }, 20_000).kinds).toEqual([]);
});

test("while the link is down or stale a row's order is refused in its words and nothing posts", async () => {
  const posts: string[] = [];
  globalThis.fetch = (async (url: string) => (posts.push(String(url)), new Response("{}", { status: 200 }))) as typeof fetch;
  for (const link of [{ state: "off", heard: "3:45 PM", stale: true }, { state: "on", heard: "3:45 PM", stale: true }] as Link[]) {
    const said = await chartOrders("equity:AAPL", { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } }, 185, link).order("limit", 184, undefined, "none");
    expect(said).toContain("Orders are refused, not queued.");
  }
  expect(posts).toEqual([]);
});

test("a market order stages the quote it is sent at as its spot, never the last close, so the ticket's cost is at that quote", async () => {
  const posts: Record<string, unknown>[] = [];
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const path = String(url).replace("/verb/", "");
    if (!path.endsWith("/route")) posts.push(JSON.parse(String(init.body)));
    return new Response(JSON.stringify(path.endsWith("/route") ? { account: "taji_sim" } : {}), { status: 200 });
  }) as typeof fetch;
  // The chart's last close 100, the quote's ask 100.5.
  const orders = chartOrders("equity:AAPL", { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } }, 100);
  expect(await orders.order("market", 100.5, "Buy", "none")).toBeNull();
  expect(posts[0]).toMatchObject({ price: "100.50", spot: "100.50", order_type: "market" });
});

test("a limit key with the pointer off the price pane opens at the side's natural price, never the last close; a price under the pointer is kept", () => {
  const at = scale(180.1, 186.4);
  const off = plusAt({ py: null, held: null, lastY: at(185.22) }, at, inPrice, ON, EQUITY, DIGITS);
  const book = { bid: 185.12, ask: 185.14, trade: { price: 185.3 } };
  expect([limitAt(off, book, "Buy", 185.22), limitAt(off, book, "Sell", 185.22)]).toEqual([185.14, 185.12]);
  expect(limitAt(off, { bid: null, ask: null, trade: { price: 185.3 } }, "Buy", null)).toBe(185.3);
  expect(limitAt(off, { bid: null, ask: null, trade: null }, "Buy", 185.22)).toBe(185.22);
  // While the last is not known, no quote is no price.
  expect(limitAt(off, { bid: null, ask: null, trade: null }, "Buy", null)).toBeNull();
  const typed = plusAt({ py: at(183.12), held: null, lastY: at(185.22) }, at, inPrice, ON, EQUITY, DIGITS);
  expect(limitAt(typed, book, "Buy", null)).toBe(183.12);
});

test("while the last is not known a row names no side, waits and posts nothing; an order with its own side and price goes, stating no old price", async () => {
  const posts: Record<string, unknown>[] = [];
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    if (!String(url).endsWith("/route")) posts.push(JSON.parse(String(init.body)));
    return new Response(JSON.stringify(String(url).endsWith("/route") ? { account: "taji_sim" } : {}), { status: 200 });
  }) as typeof fetch;
  const orders = chartOrders("equity:AAPL", { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } }, null);
  expect(orders.wait).toBe("The last price is still loading");
  expect(orders.kinds.map((kind) => orders.word(kind, 103))).toEqual(["1 AAPL @ 103.00 limit", "1 AAPL @ 103.00 stop"]);
  expect(await orders.order("limit", 103)).toBe("Not sent: The last price is still loading");
  // ⇧T with no quote: no price of its own.
  expect(await orders.order("market", null, "Buy", "none")).toBe("Not sent: The last price is still loading");
  expect(posts).toEqual([]);
  expect(await orders.order("market", 105.1, "Buy", "none")).toBeNull();
  expect(await orders.order("limit", 104.5, "Buy", "none")).toBeNull();
  expect(posts).toMatchObject([
    { price: "105.10", spot: "105.10", side: "buy", order_type: "market" },
    { price: "104.50", spot: "104.50", side: "buy", order_type: "limit" },
  ]);
});
