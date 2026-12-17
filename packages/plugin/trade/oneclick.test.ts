import { afterEach, expect, test } from "bun:test";
import { keyAct } from "../../../plugins/chart/ui/gesture";
import { asOneClick, cancelOrder, closePosition, oneClickOff, type Draft } from "./acts";
import { trade } from "./oneclick";
import { ONE_CLICK_TIP, previewTrading, TRADING } from "./settings";

/** Each verb the helper posts, answered as the kernel does: a stage 200, a place 202. */
function wire() {
  const posts: { path: string; body: Record<string, unknown> }[] = [];
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const path = String(url).replace("/verb/", "");
    posts.push({ path, body: JSON.parse(String(init.body)) });
    return new Response("{}", { status: path.endsWith("/place") ? 202 : 200 });
  }) as typeof fetch;
  return posts;
}

const real = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = real;
  previewTrading(null);
});

/** A place's deadline, `send.test.ts`'s to check. */
const EXPIRES = { expires_at: expect.any(Number) };

/** What the pane's ⇧B asks of `useChartOrders`: a market buy of the ticket's size at the ask. */
const buy = (live: boolean): Draft => ({ symbol: "SPY", price: "100.05", spot: "100.05", side: "buy", order_type: "market", live, qty: "1" });

test("⇧B on taji_sim with One-click trading on places a market order", async () => {
  expect(keyAct({ key: "B", code: "KeyB", metaKey: false, ctrlKey: false, altKey: false, shiftKey: true }, 120, { bid: 100.00, ask: 100.05, trade: null })).toEqual({ market: "Buy" });
  previewTrading({ ...TRADING, one_click: true });
  const posts = wire();
  expect(await trade("taji_sim", buy(false))).toBeNull();
  expect(posts.map((one) => one.path)).toEqual(["trading/taji_sim/draft/stage", "trading/taji_sim/draft/place"]);
  expect(posts[0]!.body).toMatchObject({ order_type: "market", side: "buy", qty: "1" });
  expect(posts[1]!.body).toEqual({ one_click: true, ...EXPIRES });
});

test("the one-click place names the rev its stage answered, never one read since", async () => {
  previewTrading({ ...TRADING, one_click: true });
  const placed: unknown[] = [];
  globalThis.fetch = (async (url: string, init?: RequestInit) => {
    const path = String(url);
    if (path.endsWith("/draft/place")) placed.push(JSON.parse(String(init!.body)));
    const rev = path.endsWith("/draft/stage") ? "staged" : "foreign";
    return new Response(JSON.stringify({ node: "trading/taji_sim/draft", rev }), { status: path.endsWith("/place") ? 202 : 200 });
  }) as typeof fetch;
  expect(await trade("taji_sim", buy(false))).toBeNull();
  expect(placed).toEqual([{ rev: "staged", one_click: true, ...EXPIRES }]);
});

test("with One-click trading off (the default) the act opens the ticket on Market and places nothing", async () => {
  expect(TRADING.one_click).toBe(false);
  const posts = wire();
  expect(await trade("taji_sim", buy(false))).toBeNull();
  expect(posts.map((one) => one.path)).toEqual(["trading/taji_sim/draft/stage"]);
  expect(posts[0]!.body.order_type).toBe("market");
});

test("⇧B with One-click trading on places on a live row too, the place repeating live; off, it stops at the ticket", async () => {
  previewTrading({ ...TRADING, one_click: true });
  const posts = wire();
  expect(await trade("alpaca_live_0000124", buy(true))).toBeNull();
  expect(posts.map((one) => one.path)).toEqual(["trading/alpaca_live_0000124/draft/stage", "trading/alpaca_live_0000124/draft/place"]);
  expect(posts[1]!.body).toEqual({ live: true, one_click: true, ...EXPIRES });
  previewTrading(null);
  posts.length = 0;
  expect(await trade("alpaca_live_0000124", buy(true))).toBeNull();
  expect(posts.map((one) => one.path)).toEqual(["trading/alpaca_live_0000124/draft/stage"]);
});

test("a one-click place says so to the kernel; a confirmed one does not, and none places nothing", async () => {
  const posts = wire();
  for (const place of ["one_click", "confirmed", "none"] as const) expect(await trade("taji_sim", buy(false), place)).toBeNull();
  expect(posts.map((one) => [one.path, one.path.endsWith("/place") ? one.body : null])).toEqual([
    ["trading/taji_sim/draft/stage", null],
    ["trading/taji_sim/draft/place", { one_click: true, ...EXPIRES }],
    ["trading/taji_sim/draft/stage", null],
    ["trading/taji_sim/draft/place", EXPIRES],
    ["trading/taji_sim/draft/stage", null],
  ]);
});

test("a one-click place the kernel refuses as off leaves the draft staged and places nothing", async () => {
  globalThis.fetch = (async (url: string) =>
    String(url).endsWith("/place")
      ? new Response(JSON.stringify({ error: "one_click_off", reason: "One-click trading is off: confirm the order, or turn it on in the chart's settings" }), { status: 409 })
      : new Response("{}", { status: 200 })) as typeof fetch;
  let placed = false;
  expect(await trade("taji_sim", buy(false), "one_click", undefined, () => (placed = true))).toBeNull();
  expect(placed).toBe(false);
});

test("a one-click act carries the key over its post's own body; only the kernel's 409 one_click_off is its refusal", () => {
  expect(asOneClick(closePosition("taji_sim", "BTC/USD", true, "1"))).toEqual({ path: "trading/taji_sim/positions/BTC%2FUSD/close", body: { live: true, expect: "1", one_click: true }, account: "taji_sim" });
  expect(asOneClick(cancelOrder("taji_sim", "o1")).body).toEqual({ one_click: true });
  expect(oneClickOff({ status: 409, body: { error: "one_click_off", reason: "One-click trading is off" } })).toBe(true);
  for (const answer of [{ status: 409, body: { error: "live_intent" } }, { status: 400, body: { error: "one_click_off" } }, { status: 202, body: null }]) expect(oneClickOff(answer)).toBe(false);
});

test("a refused stage places nothing and says the kernel's words as a sentence", async () => {
  previewTrading({ ...TRADING, one_click: true });
  const posts: string[] = [];
  globalThis.fetch = (async (url: string) => {
    posts.push(String(url));
    return new Response(JSON.stringify({ error: "not_bound" }), { status: 409 });
  }) as typeof fetch;
  expect(await trade("taji_sim", buy(false))).toBe("Not bound");
  expect(posts).toEqual(["/verb/trading/taji_sim/draft/stage"]);
});

test("`staged` is told once the stage holds, though the place is refused; a refused stage tells it nothing", async () => {
  let told = 0;
  globalThis.fetch = (async (url: string) => new Response(JSON.stringify({ error: "insufficient_buying_power" }), { status: String(url).endsWith("/place") ? 422 : 200 })) as typeof fetch;
  expect(await trade("taji_sim", buy(false), "confirmed", () => told++)).toBe("Insufficient buying power");
  expect(told).toBe(1);
  globalThis.fetch = (async (_: string) => new Response(JSON.stringify({ error: "not_bound" }), { status: 409 })) as typeof fetch;
  expect(await trade("taji_sim", buy(false), "confirmed", () => told++)).toBe("Not bound");
  expect(told).toBe(1);
});

test("One-click trading is off by default and its ⓘ carries the setting's sentence", () => {
  expect(TRADING.one_click).toBe(false);
  expect(ONE_CLICK_TIP).toBe("Instantly place, edit, cancel orders, or close positions without confirmation");
});
