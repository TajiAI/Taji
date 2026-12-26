// The position's TP and SL chips by keyboard: Enter shows the leg at the nearest price it may take, the arrows move it
// (Shift: ten steps), Enter again drops it as the pointer's release does, Escape or leaving the chip lets it go. A drop,
// or the staged line's send, whose legs only Taji would hold asks again with the kernel's reason, and that confirm
// arms or places with `held: true`.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { live, loadSettings, sent, watchPositions } = await import("@taji/plugin/test");
const { EQUITY } = await import("@taji/kit/chart/instrument");
const { signal } = await import("./frames");
const { default: Orders } = await import("./orders");

const ACCOUNT = "alpaca_paper_0000107";
const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL) => (String(input) === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 }))) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const y = Object.assign((price: number) => 400 - price, { invert: (px: number) => 400 - px });
const key = (el: HTMLElement, name: string, shiftKey = false) => act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key: name, shiftKey, bubbles: true, cancelable: true })));
const ghost = (cls: string) => document.querySelector(`[data-ghost="${cls}"]`)?.textContent;

/** AAPL long 100 at 182.10 on the chart, One-click trading off, `draft` and `ticket` staged, `orders` working and `legs` the plan's. */
async function charted(draft: unknown = null, ticket?: unknown, orders: object[] = [], legs: object[] = []) {
  const client = new QueryClient();
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: orders },
    [`trading/${ACCOUNT}/draft`]: draft,
    [`trading/${ACCOUNT}/plans`]: legs.length ? [{ symbol: "equity:AAPL", side: "Buy", basis: "182.10", held: false, legs }] : [],
    ...(ticket ? { [`trading/${ACCOUNT}/ticket`]: ticket } : {}),
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const stop = watchPositions(ACCOUNT);
  await act(async () => {});
  const ask = sent.findLast((one) => one.product === "positions" && one.accounts?.[0] === ACCOUNT)!;
  const row = { account: ACCOUNT, symbol: "AAPL", item: "equity:AAPL", net: "100", basis: "182.10", mark: "185.22", unrealized: "312.00", day_pnl: "312.00", pct: "1.71", ticks: "312", pnl_per_point: "100", tick: "0.01", as_of: null, liveness: "live", unconfirmed: false };
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${ACCOUNT}/AAPL`, body: row }] });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(Orders, { account: ACCOUNT, item: "equity:AAPL", last: () => 185.22, y, below: 0, digits: 2, spec: EQUITY, camera: signal(), onGesture: () => {}, buttonsTop: null, onButtons: () => {} }),
      ),
    ),
  );
  return async () => {
    await act(async () => root.unmount());
    stop();
  };
}

test("a chip's keys: Enter places its ghost at the nearest price, the arrows move it, Enter again asks to place the leg, Escape lets it go", async () => {
  const done = await charted();
  const sl = at("ch.add.sl")!;
  const tp = at("ch.add.tp")!;
  expect(ghost("sl")).toBeUndefined();
  await key(sl, "Enter");
  expect(ghost("sl")).toBe("182.09");
  await key(sl, "ArrowUp");
  expect(ghost("sl")).toBe("182.09");
  await key(sl, "ArrowDown");
  expect(ghost("sl")).toBe("182.08");
  await key(sl, "ArrowDown", true);
  expect(ghost("sl")).toBe("181.98");
  await key(sl, "Escape");
  expect(ghost("sl")).toBeUndefined();

  await key(tp, " ");
  expect(ghost("tp")).toBe("182.11");
  await key(tp, "ArrowUp");
  await key(tp, "ArrowUp");
  expect(ghost("tp")).toBe("182.13");
  await key(sl, "Enter");
  expect(ghost("tp")).toBeUndefined();
  expect(ghost("sl")).toBe("182.09");
  await key(sl, "ArrowDown", true);
  await key(sl, "Enter");
  expect(ghost("sl")).toBeUndefined();
  expect(at("ch.confirm.leg")?.querySelector(".num")?.textContent).toBe("Stop loss at 181.99");
  await done();
});

test("a stop the kernel would hold itself asks again with its reason; that confirm arms with held: true, Keep arms nothing", async () => {
  const reason = "Taji would hold SL1: it works only while Taji runs with a live feed";
  const verbs: { path: string; body: { held?: boolean; [field: string]: unknown } }[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url === `/read/trading/${ACCOUNT}/plans`) return Response.json([{ symbol: "equity:AAPL", side: "Buy", basis: "182.10", held: false, legs: [], rev: 4 }]);
    if (!url.startsWith("/verb/")) return url === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 });
    const body = JSON.parse(String(init?.body));
    verbs.push({ path: url.slice(`/verb/trading/${ACCOUNT}/`.length), body });
    return url.endsWith("/plans/arm") && !body.held ? Response.json({ error: "held_exits", reason, legs: ["SL1"] }, { status: 409 }) : Response.json({});
  }) as typeof fetch;
  const done = await charted();
  const drop = async () => {
    await key(at("ch.add.sl")!, "Enter");
    await key(at("ch.add.sl")!, "Enter");
    await act(async () => at("ch.confirm.leg.confirm")!.click());
    await act(async () => {});
  };
  await drop();
  expect(verbs.map((one) => [one.path, one.body.held])).toEqual([
    ["plans/legs/create", undefined],
    ["plans/arm", undefined],
  ]);
  expect(at("ch.confirm.leg.held")?.textContent).toBe(reason);
  await act(async () => at("ch.confirm.leg.confirm")!.click());
  await act(async () => {});
  expect(verbs.slice(2)).toEqual([{ path: "plans/arm", body: { symbol: "equity:AAPL", plan_rev: 4, live: false, held: true } }]);
  expect(at("ch.confirm.leg")).toBeNull();

  verbs.length = 0;
  await drop();
  await act(async () => at("ch.confirm.leg.keep")!.click());
  expect(verbs.map((one) => one.body.held)).toEqual([undefined, undefined]);
  await done();
});

test("a staged bracket the kernel would hold the pair of asks again with its reason; that confirm places the same revs with held: true", async () => {
  const reason = "Taji would hold TP1, SL1: they work only while Taji runs with a live feed";
  const rev = "01a1d1b3-aa55-76d7-a9a4-000000000002";
  const draft = { rev, symbol: "equity:AAPL", price: "185.00", spot: "185.22", qty: "10", side: "Buy", order_type: "limit", trail: null, pairs: [{ take: "190.00", stop: "180.00", qty: "10" }], risk_budget: null, notional: null, tif: "DAY", session: "regular" };
  const ticket = {
    staged: true,
    rev,
    header: "AAPL · Buy limit",
    class: "Equity",
    prices: { entry: "185.00", pairs: [], next_pair_qty: "10", defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account: ACCOUNT, alias: "Alpaca paper", live: false, rule: "auto", why: "", fee: null },
    stats: [],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: "Send — Buy 10 AAPL limit 185.00",
    can_send: true,
  };
  const places: { rev: string; held?: boolean }[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (!url.endsWith("/draft/place")) return url === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 });
    const body = JSON.parse(String(init?.body));
    places.push(body);
    return body.held ? Response.json({}, { status: 202 }) : Response.json({ error: "held_exits", reason, legs: ["TP1", "SL1"] }, { status: 409 });
  }) as typeof fetch;
  const done = await charted(draft, ticket);
  await act(async () => at("ch.side")!.click());
  await act(async () => at("ch.confirm.send.send")!.click());
  await act(async () => {});
  expect(places.map((one) => [one.rev, one.held])).toEqual([[rev, undefined]]);
  expect(at("ch.confirm.held.why")?.textContent).toBe(reason);
  await act(async () => at("ch.confirm.held.send")!.click());
  await act(async () => {});
  expect(places.map((one) => [one.rev, one.held])).toEqual([
    [rev, undefined],
    [rev, true],
  ]);
  expect(at("ch.confirm.held")).toBeNull();
  await done();
});

test("a spread staged on its underlying's chart is sent as what its net makes it, not as its draft's buy", async () => {
  const rev = "01a1d1b3-aa55-76d7-a9a4-000000000002";
  const legs = [{ instrument: "option:AAPL261218P00180000", side: "Sell", ratio: 1 }, { instrument: "option:AAPL261218P00175000", side: "Buy", ratio: 1 }];
  const said = async (net: object | string) => {
    const draft = { rev, symbol: "equity:AAPL", price: "0", spot: "185.22", qty: "3", side: "Buy", order_type: "limit", trail: null, pairs: [], legs, net, exits: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" };
    const ticket = { staged: true, rev, header: "AAPL · SPREAD", class: "Option", prices: { entry: "0.50", pairs: [], next_pair_qty: "3", defaults: null, funds_pct: null }, order_type: "limit", trail: null, route: { account: ACCOUNT, alias: "Alpaca paper", live: false, rule: "auto", why: "", fee: null }, stats: [], disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" }, drops: null, notice: null, send: "Send — 3 combos AAPL 0.50", can_send: true };
    const done = await charted(draft, ticket);
    const button = at("ch.side")!;
    const words = [button.textContent, button.className, button.getAttribute("aria-label")];
    await act(async () => button.click());
    words.push(at("ch.confirm.send.send")!.textContent);
    await done();
    return words;
  };
  expect(await said({ Credit: "0.50" })).toEqual(["Sell", "ol-side sell", "Send sell order", "Sell"]);
  expect(await said({ Debit: "0.50" })).toEqual(["Buy", "ol-side buy", "Send buy order", "Buy"]);
  expect(await said("Even")).toEqual(["Buy", "ol-side buy", "Send buy order", "Buy"]);
});

test("Reverse and Close say which orders they cancel: the account's own on the symbol, one Taji holds for a rule among them, and its plan's at the venue", async () => {
  const own = (intent_id: string, symbol: string, side: string, entry: object, price_now: string | null) => ({ intent_id, line_state: "WORKING", filled_qty: "0", resting_qty: "10", price_now, intent: { kind: { Order: { instrument: { Equity: { symbol } }, side, qty: "10", entry, tif: "Day" } } } });
  const theirs = { venue_held: true, order_id: "v1", symbol: "AAPL", side: "BUY", exec: "LMT", price: "150", limit: "150", stop: null, qty: "7", state: "accepted", cancelable: true };
  const waits = { intent_id: "h1", symbol: "AAPL", state: "held", held_by: "taji", kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "5", entry: { Limit: "160" }, tif: "Day" } } };
  const leg = (label: string, kind: string, price: string, state: string) => ({ id: `AAPL:tp1:${kind}`, symbol: "AAPL", label, leg: kind, price, qty: "100", state, seat: null });
  const orders = [own("o1", "AAPL", "Buy", { Limit: "170" }, "170"), own("o2", "AAPL", "Sell", { TrailingStop: { Percent: "2" } }, null), own("o3", "MSFT", "Buy", { Limit: "300" }, "300"), waits, theirs];
  const done = await charted(null, undefined, orders, [leg("TP1", "Take", "190", "WORKING"), leg("SL1", "Stop", "175", "SUPERVISED")]);
  for (const open of ["ch.rev", "ch.pill.pos.x"]) {
    await act(async () => at(open)!.click());
    expect([...at("ch.confirm.pos")!.querySelectorAll(".cf-lines > *")].map((one) => one.textContent)).toEqual([
      "AAPL · Long 100 @ 182.10",
      "Cancels 4 orders:",
      "Buy Limit 10 @ 170.00",
      "Sell Trailing stop (2%) 10",
      "Sell Limit 5 @ 160.00, held by Taji",
      "Sell Limit 100 @ 190.00",
    ]);
    await act(async () => at("ch.confirm.pos.keep")!.click());
  }
  await done();
});
