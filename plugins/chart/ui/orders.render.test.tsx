import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { live, sent, watchPositions } from "@taji/plugin/test";
import { previewTrading, chooseBook, sendDraft, TRADING } from "@taji/plugin/window";
import type { DraftNode, TicketNode } from "@taji/kit/trade/ticket";
import { EQUITY, type Spec } from "@taji/kit/chart/instrument";
import { signal } from "./frames";
import Orders, { SendLines, sendAsked } from "./orders";

const ACCOUNT = "alpaca_paper_0000107";

afterEach(() => previewTrading(null));

// A line fades by `--dur-2`, read off the document as it first renders (`durOf`).
const globals = globalThis as Record<string, unknown>;
const had = { document: globals.document, getComputedStyle: globals.getComputedStyle, matchMedia: globals.matchMedia };
beforeAll(() => {
  // An EventTarget: the sockets bind their wake listeners on it.
  globals.document = Object.assign(new EventTarget(), { documentElement: {} });
  globals.getComputedStyle = () => ({ getPropertyValue: () => "120ms" });
  globals.matchMedia = () => ({ addEventListener: () => {} });
});
afterAll(() => Object.assign(globals, had));

/** The staged draft as the chart's line draws it: an order of `type` on AAPL, `can_send` and its refusal as the kernel serves them. */
function staged(type: string, o: { can_send?: boolean; disposition?: TicketNode["disposition"]; side?: string } = {}) {
  const draft = { rev: "01a1d1b3-aa55-76d7-a9a4-000000000001", symbol: "equity:AAPL", price: "185.00", spot: "185.22", qty: "10", side: o.side ?? "Buy", order_type: type, trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" } satisfies DraftNode;
  const ticket = {
    staged: true,
    rev: "01a1d1b3-aa55-76d7-a9a4-000000000001",
    header: `AAPL · Buy ${type}`,
    class: "Equity",
    prices: { entry: "185.00", pairs: [], next_pair_qty: "10", defaults: null, funds_pct: null },
    order_type: type,
    trail: null,
    route: { account: ACCOUNT, alias: "Alpaca paper", live: false, rule: "auto", why: "", fee: null },
    stats: [],
    disposition: o.disposition ?? { chip: "ADVISORY · CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: `Send — Buy 10 AAPL ${type}`,
    can_send: o.can_send ?? true,
  } satisfies TicketNode;
  return html({ [`trading/${ACCOUNT}/draft`]: draft, [`trading/${ACCOUNT}/ticket`]: ticket });
}

function html(seeded: Record<string, unknown>): string {
  const client = new QueryClient();
  const reads = { ui: { stage: "paper" }, link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["equity"] }] }, ...seeded };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const y = Object.assign((price: number) => 400 - price, { invert: (px: number) => 400 - px });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Orders account={ACCOUNT} item="equity:AAPL" last={() => 185.22} y={y} below={0} digits={2} spec={EQUITY} camera={signal()} onGesture={() => {}} buttonsTop={null} onButtons={() => {}} />
    </QueryClientProvider>,
  );
}

const side = (markup: string) => markup.match(/<button[^>]*data-eid="ch\.side"[^>]*>/)?.[0] ?? "";

test("the staged line's Buy is a button that names its act, enabled while the draft can be sent", () => {
  const chip = side(staged("limit"));
  expect(chip).toContain('aria-label="Send buy order"');
  expect(chip).not.toContain("disabled");
  expect(side(staged("limit", { side: "Sell" }))).toContain('aria-label="Send sell order"');
});

test("a draft that cannot be sent disables the chip with the ticket's reason", () => {
  const chip = side(staged("limit", { can_send: false, disposition: { chip: "REFUSED · over buying power", tone: "bad", note: "" } }));
  expect(chip).toContain("disabled");
  expect(chip).toContain('data-tip="Over buying power"');
});

test("only market and limit words flip, each naming its other", () => {
  expect(staged("market")).toContain('data-tip="Switch to limit"');
  expect(staged("limit")).toContain('data-tip="Switch to market"');
  expect(staged("stop")).not.toContain("data-flip");
  expect(staged("trailing_stop")).not.toContain("data-flip");
});

test("a sent line's word is not clickable", () => {
  expect(html({ [`trading/${ACCOUNT}/ticket`]: { staged: false }, [`trading/${ACCOUNT}/draft`]: null })).not.toContain("data-flip");
});

/** AAPL long 100 at 182.10 on the account's positions stream, as the kernel frames it; the stream's stop. The ask is
 *  taken out of `sent`, which the other files' tests read in a run without `--isolate`. */
async function held(): Promise<() => Promise<void>> {
  const stop = watchPositions(ACCOUNT);
  await tick();
  const ask = sent.find((one) => one.product === "positions" && one.accounts?.[0] === ACCOUNT)!;
  const row = { account: ACCOUNT, symbol: "AAPL", item: "equity:AAPL", net: "100", basis: "182.10", mark: "185.22", unrealized: "312.00", day_pnl: "312.00", pct: "1.71", ticks: "312", pnl_per_point: "100", tick: "0.01", as_of: null, liveness: "live", unconfirmed: false };
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${ACCOUNT}/AAPL`, body: row }] });
  sent.length = 0;
  return async () => {
    stop();
    await tick();
    sent.length = 0;
  };
}
const tick = () => new Promise((wake) => setTimeout(wake, 0));

/** The position's line, its chips' grip words in order. */
const posChips = (markup: string) => [...(markup.split('class="ol o-pos"')[1]?.split('class="tag o-pos"')[0] ?? "").matchAll(/data-eid="ch\.add\.(tp|sl)"/g)].map((one) => one[1]);
const leg = (label: string, kind: string, price: string) => ({ id: `AAPL:tp1:${kind}`, symbol: "AAPL", label, leg: kind, price, qty: "100", state: "WORKING" });
const managed = (legs: object[]) => ({ [`trading/${ACCOUNT}/ticket`]: { staged: false }, [`trading/${ACCOUNT}/draft`]: null, [`trading/${ACCOUNT}/plans`]: [{ symbol: "equity:AAPL", side: "Buy", basis: "182.10", held: false, legs }] });

test("an open position's pill carries TP and SL; one with a stop TP only; one with both neither", async () => {
  const stop = await held();
  expect(posChips(html({ [`trading/${ACCOUNT}/ticket`]: { staged: false }, [`trading/${ACCOUNT}/draft`]: null }))).toEqual(["tp", "sl"]);
  expect(posChips(html(managed([leg("SL1", "Stop", "180.50")])))).toEqual(["tp"]);
  expect(posChips(html(managed([leg("TP1", "Take", "186.00"), leg("SL1", "Stop", "180.50")])))).toEqual([]);
  await stop();
});

test("a TP or SL chip's name holds its word (WCAG 2.5.3): a voice user says what they see", async () => {
  const stop = await held();
  const markup = html({ [`trading/${ACCOUNT}/ticket`]: { staged: false }, [`trading/${ACCOUNT}/draft`]: null });
  await stop();
  const chips = [...markup.matchAll(/<span class="chip add add-(?:tp|sl)"[^>]*aria-label="([^"]+)"[^>]*>(TP|SL)<\/span>/g)].map(([, name, word]) => [name, word]);
  expect(chips).toEqual([
    ["Drag out a take, TP", "TP"],
    ["Drag out a stop, SL", "SL"],
  ]);
});

test("a position's pill is a named group, not a bare generic", async () => {
  const stop = await held();
  const markup = html({ [`trading/${ACCOUNT}/ticket`]: { staged: false }, [`trading/${ACCOUNT}/draft`]: null });
  await stop();
  const pill = markup.match(/<div[^>]*data-eid="ch\.pill\.pos"[^>]*>/)?.[0] ?? "";
  expect(pill).toContain('role="group"');
  expect(pill).toContain('aria-label="Long 100 at 182.10"');
});

const IBKR = "ibkr_paper_0000133";

/** AMD held at both accounts off each one's positions stream, `[account, net, basis]`; the stream's stop. */
async function heldAt(legs: ([string, string, string] | [string, string, string, string])[]): Promise<() => Promise<void>> {
  const stops = legs.map(([account]) => watchPositions(account));
  await tick();
  for (const [account, net, basis, unrealized = null] of legs) {
    const ask = sent.find((one) => one.product === "positions" && one.accounts?.[0] === account)!;
    const row = { account, symbol: "AMD", item: "equity:AMD", net, basis, mark: "100.00", unrealized, day_pnl: null, pct: null, ticks: null, pnl_per_point: net, tick: "0.01", as_of: null, liveness: "live", unconfirmed: false };
    live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${account}/AMD`, body: row }] });
  }
  sent.length = 0;
  return async () => {
    stops.forEach((stop) => stop());
    await tick();
    sent.length = 0;
  };
}

test("legs on opposite sides have no one average: each draws at its own basis under its account's tag, never neither (chart-position-opposite)", async () => {
  const stop = await heldAt([
    [ACCOUNT, "400", "98.00"],
    [IBKR, "-200", "101.00"],
  ]);
  const leg = (account: string, net: string, basis: string) => ({ account, net, basis, mark: "100.00", unrealized: null, day_pnl: null, pct: null, liveness: "live", realized_today: null, stopped: "0", stops: [] });
  // The kernel's merged row across opposite sides states no blended basis.
  const book = { stage: "paper", positions: [{ item: "equity:AMD", symbol: "AMD", net: "200", basis: null, mark: "100.00", unrealized: null, day_pnl: null, realized_today: null, stopped: "0", gross: "600", accounts: 2, legs: [leg(ACCOUNT, "400", "98.00"), leg(IBKR, "-200", "101.00")] }] };
  const client = new QueryClient();
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [ACCOUNT, IBKR].map((id) => ({ id, brokerage: id.split("_")[0], alias: id, tail: "", live: false, bound: true, classes: ["equity"] })) },
    [`trading/${ACCOUNT}/ticket`]: { staged: false },
    [`trading/${ACCOUNT}/draft`]: null,
    "trading/book?stage=paper": book,
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const y = Object.assign((price: number) => 400 - price, { invert: (px: number) => 400 - px });
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Orders account={ACCOUNT} item="equity:AMD" last={() => 100} y={y} below={0} digits={2} spec={EQUITY} camera={signal()} onGesture={() => {}} buttonsTop={null} onButtons={() => {}} />
    </QueryClientProvider>,
  );
  await stop();
  // No merged pill at a blended basis the kernel does not state.
  expect(markup).not.toContain("data-accounts=");
  const line = (account: string) => markup.match(new RegExp(`<div class="ol o-pos"[^>]*data-eid="ch\\.pos\\.loose\\.${account}"[^>]*>`))?.[0] ?? "";
  // Each leg at its own basis (y = 400 − price), its own size.
  expect(line(ACCOUNT)).toContain('data-qty="400"');
  expect(line(ACCOUNT)).toContain("top:302px");
  expect(line(IBKR)).toContain('data-qty="-200"');
  expect(line(IBKR)).toContain("top:299px");
  // Each under its own account's tag.
  for (const account of [ACCOUNT, IBKR]) expect(markup).toContain(`data-eid="ch.acct.pos.${account}" data-account="${account}"`);
  // Each pill reads its own side: the long leg signed up, the short one with the typographic minus.
  const pill = (account: string) => markup.split(`data-eid="ch.pos.loose.${account}"`)[1]?.match(/<span class="q">([^<]*)<\/span>/)?.[1];
  expect(pill(ACCOUNT)).toBe("+400");
  expect(pill(IBKR)).toBe("\u2212200");
  // Each loose pill is a group named by its side, size, basis and account, as the merged one is.
  const named = (account: string, alias: string) => markup.split(`data-eid="ch.pos.loose.${account}"`)[1]?.match(/<div[^>]*data-eid="ch\.pill\.pos"[^>]*>/)?.[0] ?? `no pill for ${alias}`;
  expect(named(ACCOUNT, "long")).toContain('role="group"');
  expect(named(ACCOUNT, "long")).toContain(`aria-label="Long 400 at 98.00, ${ACCOUNT}"`);
  expect(named(IBKR, "short")).toContain(`aria-label="Short 200 at 101.00, ${IBKR}"`);
});

/** The chart's orders over AMD held at both accounts, the kernel's book row `merged` as served. */
function heldMarkup(merged: object): string {
  const client = new QueryClient();
  const reads = {
    ui: { stage: "paper" },
    link: { accounts: [ACCOUNT, IBKR].map((id) => ({ id, brokerage: id.split("_")[0], alias: id, tail: "", live: false, bound: true, classes: ["equity"] })) },
    [`trading/${ACCOUNT}/ticket`]: { staged: false },
    [`trading/${ACCOUNT}/draft`]: null,
    "trading/book?stage=paper": { stage: "paper", positions: [merged] },
  };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const y = Object.assign((price: number) => 400 - price, { invert: (px: number) => 400 - px });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Orders account={ACCOUNT} item="equity:AMD" last={() => 100} y={y} below={0} digits={2} spec={EQUITY} camera={signal()} onGesture={() => {}} buttonsTop={null} onButtons={() => {}} />
    </QueryClientProvider>,
  );
}

test("a position held across accounts wears its P&L's hue, Brief B's: the merged pill green up with its dollars signed, each loose leg its own", async () => {
  const bookLeg = (account: string, net: string, basis: string, unrealized: string) => ({ account, net, basis, mark: "100.00", unrealized, day_pnl: null, pct: null, liveness: "live", realized_today: null, stopped: "0", stops: [] });
  let stop = await heldAt([
    [ACCOUNT, "400", "98.00", "800.00"],
    [IBKR, "200", "101.00", "-200.00"],
  ]);
  const merged = heldMarkup({ item: "equity:AMD", symbol: "AMD", net: "600", basis: "99.00", mark: "100.00", unrealized: "600.00", day_pnl: null, realized_today: null, stopped: "0", gross: "600", accounts: 2, legs: [bookLeg(ACCOUNT, "400", "98.00", "800.00"), bookLeg(IBKR, "200", "101.00", "-200.00")] });
  await stop();
  const line = merged.match(/<div class="ol o-pos"[^>]*data-accounts="2"[^>]*>/)?.[0] ?? "";
  expect(line).toContain('data-pl="up"');
  expect(merged).toMatch(/<span class="tag o-pos"[^>]*data-pl="up"/);
  expect(merged.split('data-accounts="2"')[1]).toContain("+$600.00");

  stop = await heldAt([
    [ACCOUNT, "400", "98.00", "800.00"],
    [IBKR, "-200", "101.00", "-200.00"],
  ]);
  const opposite = heldMarkup({ item: "equity:AMD", symbol: "AMD", net: "200", basis: null, mark: "100.00", unrealized: "600.00", day_pnl: null, realized_today: null, stopped: "0", gross: "600", accounts: 2, legs: [bookLeg(ACCOUNT, "400", "98.00", "800.00"), bookLeg(IBKR, "-200", "101.00", "-200.00")] });
  await stop();
  const loose = (account: string) => opposite.match(new RegExp(`<div class="ol o-pos"[^>]*data-eid="ch\\.pos\\.loose\\.${account}"[^>]*>`))?.[0] ?? "";
  expect(loose(ACCOUNT)).toContain('data-pl="up"');
  expect(loose(IBKR)).toContain('data-pl="down"');
});

const SCHWAB = "schwab_live_999000011";
const SCHWAB_ROW = { id: SCHWAB, brokerage: "schwab", alias: "Schwab live ····999000011", tail: "999000011" };

test("the chart's send confirm names the account it places at, under Intelligent routing too: the router is not asked there", async () => {
  const real = globalThis.fetch;
  const posts: string[] = [];
  globalThis.fetch = (async (url: string) => {
    posts.push(String(url).replace("/verb/", ""));
    return new Response("{}", { status: 202 });
  }) as typeof fetch;
  try {
    chooseBook("all", "live");
    const ask = { account: SCHWAB, stage: "live" as const };
    const client = new QueryClient();
    const rows = [SCHWAB_ROW, { id: "ibkr_live_999000010", brokerage: "ibkr", alias: "IBKR live ····999000010", tail: "999000010" }].map((row) => ({ ...row, live: true, bound: true, classes: ["equity"] }));
    client.setQueryData(["read", "ui"], { stage: "live" });
    client.setQueryData(["read", "link"], { accounts: rows });
    const markup = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <SendLines line="Buy 10 AAPL limit" row={SCHWAB_ROW} live />
      </QueryClientProvider>,
    );
    const line = markup.split('data-eid="ch.confirm.send.to"')[1] ?? "";
    expect(line).toContain('data-brokerage="schwab"');
    expect(line).toContain("····999000011");
    expect(line).toContain('<span class="acct-stage live">Live</span>');
    expect(line).not.toContain("Intelligent routing");
    await sendAsked(ask, (at, live) => sendDraft(at, "01a1d1b3-aa55-76d7-a9a4-63c9d7b2b56a", "01a1d1b3-aa55-76d7-a9a4-63c9d7b2b56a", live));
    expect(posts).toEqual([`trading/${SCHWAB}/draft/place`]);
  } finally {
    chooseBook(null, "live");
    globalThis.fetch = real;
  }
});

/** The chart of a continuous future NQ, whose orders and positions name the dated contract it trades as (`ui-chart-data-2`). */
const NQ_SPEC: Spec = { class: "future", tick: 0.25, multiplier: 20, qty_step: "1", min_qty: "1", price_format: "decimal", trades_as: { Future: { root: "NQ", year: 2026, month: 12 } } };

function rolled(seeded: Record<string, unknown>): string {
  const client = new QueryClient();
  const reads = { ui: { stage: "paper" }, link: { accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, bound: true, classes: ["future"] }] }, ...seeded };
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const y = Object.assign((price: number) => 30000 - price, { invert: (px: number) => 30000 - px });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Orders account={ACCOUNT} item="continuous:@NQ" last={() => 21000.25} y={y} below={0} digits={2} spec={NQ_SPEC} camera={signal()} onGesture={() => {}} buttonsTop={null} onButtons={() => {}} />
    </QueryClientProvider>,
  );
}

test("a continuous future's chart draws the draft staged on its traded contract", () => {
  const draft = { rev: "01a1d1b3-aa55-76d7-a9a4-000000000002", symbol: "future:NQZ26", price: "21000.00", spot: "21000.25", qty: "1", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" } satisfies DraftNode;
  const ticket = { staged: true, rev: draft.rev, header: "NQZ26 · Buy limit", class: "Future", prices: { entry: "21000.00", pairs: [], next_pair_qty: "1", defaults: null, funds_pct: null }, order_type: "limit", trail: null, route: { account: ACCOUNT, alias: "Alpaca paper", live: false, rule: "auto", why: "", fee: null }, stats: [], disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" }, drops: null, notice: null, send: "Send — Buy 1 NQZ26 limit", can_send: true } satisfies TicketNode;
  expect(side(rolled({ [`trading/${ACCOUNT}/draft`]: draft, [`trading/${ACCOUNT}/ticket`]: ticket }))).toContain('aria-label="Send buy order"');
});

test("a continuous future's chart draws the working order and the position of its traded contract", async () => {
  const working = { intent_id: "01a1d1b3-aa55-76d7-a9a4-000000000003", line_state: "WORKING", resting_qty: "1", price_now: "20950.00", limit_now: "20950.00", intent: { kind: { Place: { side: "Buy", tif: "DAY", entry: { Limit: {} }, instrument: { Future: { root: "NQ", year: 2026, month: 12 } } } } } };
  const stop = watchPositions(ACCOUNT);
  await tick();
  const ask = sent.find((one) => one.product === "positions" && one.accounts?.[0] === ACCOUNT)!;
  const row = { account: ACCOUNT, symbol: "NQZ26", item: "future:NQZ26", net: "2", basis: "20900.00", mark: "21000.25", unrealized: "4010.00", day_pnl: "0", pct: "0.2", ticks: "401", pnl_per_point: "40", tick: "0.25", as_of: null, liveness: "live", unconfirmed: false };
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${ACCOUNT}/NQZ26`, body: row }] });
  sent.length = 0;
  const markup = rolled({ [`trading/${ACCOUNT}/ticket`]: { staged: false }, [`trading/${ACCOUNT}/draft`]: null, [`trading/${ACCOUNT}/orders?working=1`]: { rows: [working] } });
  stop();
  await tick();
  sent.length = 0;
  expect(markup).toContain('class="ol o-pos"');
  expect(markup).toContain("o-entry");
});
