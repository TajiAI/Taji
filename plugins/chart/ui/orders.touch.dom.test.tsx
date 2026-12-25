// The chart's order lines on the phone: no ✕ on a pill, a tap on a line shows its acts, and its chips drag out a leg; a
// line's drag and its Cancel always ask, and while the link refuses orders nothing posts. On either, a release that
// moved a line by no tick posts nothing.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { live, loadSettings, sent, watchPositions } = await import("@taji/plugin/test");
const { LinkNow } = await import("@taji/kit/state/link");
const { previewTrading } = await import("@taji/plugin/window");
const { TRADING } = await import("@taji/plugin/window");
const { EQUITY, specOf } = await import("@taji/kit/chart/instrument");
const { signal } = await import("./frames");
const { default: Orders } = await import("./orders");

const ACCOUNT = "alpaca_paper_0000107";
const ORDER = "0199a1b2-0000-7000-8000-00000000057f";
/** A working sell stop on AAPL at 180.50, as the kernel serves it. */
const STOP = {
  intent_id: ORDER,
  intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "100", entry: { Stop: "180.50" }, tif: "Gtc" } } },
  state: "Acked",
  line_state: "WORKING",
  filled_qty: "0",
  limit_now: null,
  stop_now: "180.50",
  price_now: "180.50",
  resting_qty: "100",
  held: null,
  account: ACCOUNT,
  live: false,
};

/** Every verb the page posts, path and body; a leg's create answers 202, as on a plan already armed. */
const verbs: { path: string; body: unknown }[] = [];
/** Each `onGesture` the stop line's grip raised. */
const gestures: boolean[] = [];
const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url === "/read/ui/settings") return Response.json({});
    if (!url.startsWith("/verb/")) return new Response("{}", { status: 404 });
    verbs.push({ path: url.slice("/verb/".length), body: JSON.parse(String(init?.body)) });
    return Response.json({}, { status: 202 });
  }) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const press = (el: HTMLElement, type: string, clientY = 220) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, pointerType: "touch", clientY }));
/** A price at `y`'s client y. */
const y = Object.assign((price: number) => 400 - price, { invert: (px: number) => 400 - px });

test("on the phone a working line's pill draws no ✕, and a tap on it shows Modify and Cancel, a second hides them", async () => {
  const client = new QueryClient();
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: [STOP] },
    [`trading/${ACCOUNT}/draft`]: null,
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(Orders, { account: ACCOUNT, item: "equity:AAPL", last: () => 185.22, y, below: 0, digits: 2, spec: EQUITY, camera: signal(), onGesture: () => {}, buttonsTop: null, onButtons: () => {}, touch: true }),
      ),
    ),
  );
  const line = `entry:${ORDER}`;
  const pill = at(`ch.pill.${line}`)!;
  expect(pill).not.toBeNull();
  expect(document.querySelector('[data-eid^="ch.pill."][data-eid$=".x"]')).toBeNull();
  expect(document.querySelector('[data-eid^="ch.add."]')).toBeNull();

  const tap = async () => {
    await act(async () => press(pill, "pointerdown"));
    await act(async () => press(pill, "pointerup"));
  };
  await tap();
  expect([...document.querySelectorAll(`[data-eid="ch.acts.${line}"] button`)].map((one) => one.textContent)).toEqual(["Modify", "Cancel"]);
  await tap();
  expect(at(`ch.acts.${line}`)).toBeNull();
  await act(async () => root.unmount());
});

test("on the phone the position's bar drags out a stop: the ghost clamped as clampLeg clamps, its confirm posting the one leg once", async () => {
  const client = new QueryClient();
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: [] },
    [`trading/${ACCOUNT}/draft`]: null,
    [`trading/${ACCOUNT}/plans`]: [],
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const stop = watchPositions(ACCOUNT);
  await act(async () => {});
  // The last ask: the first test's stream was let go.
  const ask = sent.findLast((one) => one.product === "positions" && one.accounts?.[0] === ACCOUNT)!;
  const row = { account: ACCOUNT, symbol: "AAPL", item: "equity:AAPL", net: "100", basis: "182.10", mark: "185.22", unrealized: "312.00", day_pnl: "312.00", pct: "1.71", ticks: "312", pnl_per_point: "100", tick: "0.01", as_of: null, liveness: "live", unconfirmed: false };
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${ACCOUNT}/AAPL`, body: row }] });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(Orders, { account: ACCOUNT, item: "equity:AAPL", last: () => 185.22, y, below: 0, digits: 2, spec: EQUITY, camera: signal(), onGesture: () => {}, buttonsTop: null, onButtons: () => {}, touch: true }),
      ),
    ),
  );
  expect(document.querySelector('[data-eid^="ch.add."]')).toBeNull();
  await act(async () => at("ch.pill.pos")!.click());
  const bar = at("ch.acts.pos")!;
  expect([...bar.querySelectorAll("button, [role=button]")].map((one) => one.textContent)).toEqual(["Reverse", "Close", "TP", "SL"]);

  /** The SL chip pressed and dragged to client y `to`: the ghost's price meanwhile, then the confirm's words once released. */
  const drag = async (to: number) => {
    const sl = at("ch.add.sl")!;
    await act(async () => press(sl, "pointerdown", 0));
    await act(async () => press(sl, "pointermove", to));
    await act(() => new Promise((done) => requestAnimationFrame(() => done(undefined))));
    const ghost = document.querySelector('[data-ghost="sl"]')?.textContent;
    expect(at("ch.acts.pos")!.dataset.dragging).toBe("true");
    await act(async () => press(sl, "pointerup", to));
    expect(at("ch.acts.pos")).toBeNull();
    return { ghost, words: at("ch.confirm.leg")?.querySelector(".num")?.textContent };
  };

  expect(await drag(230)).toEqual({ ghost: "170.00", words: "Stop loss at 170.00" });
  expect(verbs).toEqual([]);
  await act(async () => at("ch.confirm.leg.confirm")!.click());
  await act(async () => {});
  expect(verbs).toEqual([{ path: `trading/${ACCOUNT}/plans/legs/create`, body: { symbol: "equity:AAPL", stop: "170.00" } }]);

  await act(async () => at("ch.pill.pos")!.click());
  expect(await drag(210)).toEqual({ ghost: "182.09", words: "Stop loss at 182.09" });
  await act(async () => at("ch.confirm.leg.keep")!.click());
  expect(verbs).toHaveLength(1);
  await act(async () => root.unmount());
  stop();
});

/** A chart's working stop `row`, its `last`, instrument, digits and scale. */
type On = { row: typeof STOP; last: () => number; kept?: boolean; spec: typeof EQUITY; digits: number; y: typeof y };
const AAPL: On = { row: STOP, last: () => 185.22, spec: EQUITY, digits: 2, y };

/** The working stop drawn under `link`, on the phone unless `touch` is false. */
async function stopLine(link: { state: "on" | "off" | "nonet"; heard: string | null; stale: boolean }, on: On = AAPL, touch = true) {
  const client = new QueryClient();
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: [on.row] },
    [`trading/${ACCOUNT}/draft`]: null,
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      h(
        LinkNow.Provider,
        { value: link },
        h(
          QueryClientProvider,
          { client },
          h(Orders, { account: ACCOUNT, item: "equity:AAPL", last: on.last, kept: on.kept, y: on.y, below: 0, digits: on.digits, spec: on.spec, camera: signal(), onGesture: (active: boolean) => void gestures.push(active), buttonsTop: null, onButtons: () => {}, touch }),
        ),
      ),
    ),
  );
  const line = `entry:${ORDER}`;
  const pill = at(`ch.pill.${line}`)!;
  /** The line dragged from 180.50 to client y `to` and released. */
  const drag = async (to: number) => {
    await act(async () => press(pill, "pointerdown", 220));
    await act(async () => press(pill, "pointermove", to));
    await act(() => new Promise((done) => requestAnimationFrame(() => done(undefined))));
    await act(async () => press(pill, "pointerup", to));
  };
  /** The tapped line's bar's `act` pressed. */
  const tapped = async (act_: "modify" | "cancel") => {
    await act(async () => press(pill, "pointerdown"));
    await act(async () => press(pill, "pointerup"));
    await act(async () => at(`ch.acts.${line}.${act_}`)!.click());
  };
  const cancel = () => tapped("cancel");
  /** A drag the browser took over: the pointer lost, no release. */
  const lose = async (to: number) => {
    await act(async () => press(pill, "pointerdown", 220));
    await act(async () => press(pill, "pointermove", to));
    await act(() => new Promise((done) => requestAnimationFrame(() => done(undefined))));
    await act(async () => press(pill, "pointercancel", to));
  };
  /** A release with no press before it, as a stale gesture would take. */
  const stray = (to: number) => act(async () => press(pill, "pointerup", to));
  return { line, drag, lose, stray, tapped, cancel, unmount: () => act(async () => root.unmount()) };
}

const ON = { state: "on", heard: null, stale: false } as const;

test("on the phone with One-click trading on, a working line's drag asks before it reprices", async () => {
  previewTrading({ ...TRADING, one_click: true });
  verbs.length = 0;
  const one = await stopLine(ON);
  await one.drag(210);
  expect(verbs).toEqual([]);
  expect(at("ch.confirm")).not.toBeNull();
  await act(async () => at("ch.confirm")!.click());
  await act(async () => {});
  expect(verbs).toEqual([{ path: `trading/${ACCOUNT}/orders/${ORDER}/reprice`, body: { price: "190.00", live: false } }]);
  await one.unmount();
  previewTrading(null);
});

test("with One-click trading on, a working line released at its own price posts nothing, on the desktop or the phone", async () => {
  previewTrading({ ...TRADING, one_click: true });
  for (const touch of [false, true]) {
    verbs.length = 0;
    const one = await stopLine(ON, AAPL, touch);
    await one.drag(y(180.5));
    expect(at("ch.confirm")).toBeNull();
    expect(verbs).toEqual([]);
    await one.unmount();
  }
  previewTrading(null);
});

test("a line's drag the browser cancels ends there: the gesture released, and a release after it asks and posts nothing", async () => {
  previewTrading({ ...TRADING, one_click: true });
  verbs.length = 0;
  gestures.length = 0;
  const one = await stopLine(ON);
  await one.lose(210);
  expect(gestures).toEqual([true, false]);
  await one.stray(210);
  expect(at("ch.confirm")).toBeNull();
  expect(verbs).toEqual([]);
  await one.unmount();
  previewTrading(null);
});

test("a working line dragged over $1 on a stock whose last is under reprices on the cent, the tick at its own price", async () => {
  previewTrading({ ...TRADING, one_click: true });
  verbs.length = 0;
  const fine = Object.assign((price: number) => (2 - price) * 10_000, { invert: (px: number) => 2 - px / 10_000 });
  const spec = specOf({ item: "equity:AAPL", class: "equity", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }] } });
  const row = { ...STOP, stop_now: "0.9900", price_now: "0.9900", intent: { kind: { Order: { ...STOP.intent.kind.Order, entry: { Stop: "0.9900" } } } } };
  const one = await stopLine(ON, { row, last: () => 0.98, spec, digits: 4, y: fine });
  await one.drag(fine(1.0537));
  await act(async () => at("ch.confirm")!.click());
  await act(async () => {});
  expect(verbs).toEqual([{ path: `trading/${ACCOUNT}/orders/${ORDER}/reprice`, body: { price: "1.0500", live: false } }]);
  await one.unmount();
  previewTrading(null);
});

test("on the phone the bar's Cancel asks in Positions' words: Keep posts nothing, Cancel order posts once", async () => {
  verbs.length = 0;
  const one = await stopLine(ON);
  await one.cancel();
  expect(verbs).toEqual([]);
  expect(at("ch.confirm.cancel")?.querySelector(".num")?.textContent).toBe("AAPL / Sell Stop 100 @ 180.50");
  await act(async () => at("ch.confirm.cancel.keep")!.click());
  await act(async () => {});
  expect(verbs).toEqual([]);
  await one.cancel();
  await act(async () => at("ch.confirm.cancel.confirm")!.click());
  await act(async () => {});
  expect(verbs).toEqual([{ path: `trading/${ACCOUNT}/orders/${ORDER}/cancel`, body: {} }]);
  await one.unmount();
});

test("on the phone with the link refused, a line's drop and its Cancel post nothing and say why on the line", async () => {
  previewTrading({ ...TRADING, one_click: true });
  verbs.length = 0;
  const one = await stopLine({ state: "off", heard: null, stale: false });
  await one.drag(210);
  expect(at("ch.confirm")).toBeNull();
  const said = () => at(`ch.said.${one.line}`)?.textContent;
  expect(said()).toContain("Can't reach your device");
  await one.cancel();
  await act(async () => at("ch.confirm.cancel.confirm")!.click());
  await act(async () => {});
  expect(verbs).toEqual([]);
  expect(said()).toContain("Orders are refused, not queued.");
  await one.unmount();
  previewTrading(null);
});

test("the chart is told where each axis tag stands, a stacked one at its lifted row, and none once the lines go", async () => {
  const client = new QueryClient();
  const NEAR = { ...STOP, intent_id: "0199a1b2-0000-7000-8000-000000000580", intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "100", entry: { Stop: "180.51" }, tif: "Gtc" } } }, stop_now: "180.51", price_now: "180.51" };
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: [STOP, NEAR] },
    [`trading/${ACCOUNT}/draft`]: null,
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const told: { price: number; lift: number }[][] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(Orders, { account: ACCOUNT, item: "equity:AAPL", last: () => 185.22, y, below: 0, digits: 2, spec: EQUITY, camera: signal(), onGesture: () => {}, buttonsTop: null, onButtons: () => {}, onTags: (marks: { price: number; lift: number }[]) => told.push(marks) }),
      ),
    ),
  );
  // The two stops stand a pixel apart, 219 and 220: the tags draw 18 px apart, as the DOM has them.
  const drawn = [...document.querySelectorAll<HTMLElement>(".tag")].map((one) => Number.parseInt(one.style.top)).sort((a, b) => a - b);
  expect(drawn).toEqual([219, 237]);
  expect(told.at(-1)!.map(({ price, lift }) => Math.round(y(price)) + lift).sort((a, b) => a - b)).toEqual(drawn);
  await act(async () => root.unmount());
  expect(told.at(-1)).toEqual([]);
});

test("on the phone with One-click trading on, the staged line's Buy places nothing while the draft it draws trails the ticket's rev", async () => {
  previewTrading({ ...TRADING, one_click: true });
  verbs.length = 0;
  const drawn = { rev: "01a1d1b3-aa55-76d7-a9a4-000000000001", symbol: "equity:AAPL", price: "185.00", spot: "185.22", qty: "10", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" };
  const ticket = {
    staged: true,
    rev: "01a1d1b3-aa55-76d7-a9a4-000000000002",
    header: "AAPL · Buy limit",
    class: "Equity",
    prices: { entry: "185.00", pairs: [], next_pair_qty: "1000", defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account: ACCOUNT, alias: "Alpaca paper", live: false, rule: "auto", why: "", fee: null },
    stats: [],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: "Send — Buy 1,000 AAPL limit 185.00",
    can_send: true,
  };
  const client = new QueryClient();
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] },
    [`trading/${ACCOUNT}/orders?working=1`]: { rows: [] },
    [`trading/${ACCOUNT}/draft`]: drawn,
    [`trading/${ACCOUNT}/ticket`]: ticket,
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      h(
        QueryClientProvider,
        { client },
        h(Orders, { account: ACCOUNT, item: "equity:AAPL", last: () => 185.22, y, below: 0, digits: 2, spec: EQUITY, camera: signal(), onGesture: () => {}, buttonsTop: null, onButtons: () => {}, touch: true }),
      ),
    ),
  );
  await act(async () => at("ch.side")!.click());
  await act(async () => new Promise((wake) => setTimeout(wake, 0)));
  expect(verbs.filter((one) => one.path.endsWith("/draft/place"))).toEqual([]);
  await act(async () => root.unmount());
  previewTrading(null);
});

test("while the bars drawn are a left series', Modify stages its draft at the order's own price, never the old close", async () => {
  for (const [kept, spot] of [[true, "180.50"], [false, "185.22"]] as const) {
    verbs.length = 0;
    const { tapped, unmount } = await stopLine(ON, { ...AAPL, kept });
    await tapped("modify");
    expect(verbs.map(({ body }) => (body as { spot: string }).spot)).toEqual([spot]);
    await unmount();
  }
});
