import { afterEach, expect, test } from "bun:test";
import type { AccountRow, PositionRow } from "@taji/plugin";
import { scaleLinear } from "d3-scale";
import { clearOfTags, priceTicks, tagSpan } from "./axes";
import { refusalLine } from "@taji/kit/trade/refusal";
import { heldWhy } from "@taji/plugin/window";
import { chartAccounts, chartLegs, heldLegs, clearOf, meetsButtons, planLine, pnl, positionChips, protect, protectPost, reprice, seedLines, stack, stackOn, tapped, unseated, withLive, workingLines, type OrderWire } from "./orders";

test("a drag on a live row states live; on a paper row it states not", () => {
  expect(withLive({ price: "101.25" }, "live")).toEqual({ price: "101.25", live: true });
  expect(withLive({ price: "101.25" }, "paper")).toEqual({ price: "101.25", live: false });
});

const limit = (id: string, side: "Buy" | "Sell", price: string, resting = "10", line_state = "WORKING", acct = "taji_sim"): OrderWire & { acct: string } => ({
  acct,
  intent_id: id,
  intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side, qty: resting, entry: { Limit: price }, tif: "Day" } as { entry: unknown } } },
  line_state,
  filled_qty: "0",
  resting_qty: resting,
  price_now: price,
});

test("every working order is its own line, one pill each", () => {
  const lines = workingLines([limit("a", "Buy", "180.00"), limit("b", "Sell", "190.00", "5")]);
  expect(lines.map(({ id, node, px, qty, state, word }) => ({ id, node, px, qty, state, word }))).toEqual([
    { id: "entry:a", node: "trading/taji_sim/orders/a", px: 180, qty: "10", state: "working", word: "Buy limit" },
    { id: "entry:b", node: "trading/taji_sim/orders/b", px: 190, qty: "5", state: "working", word: "Sell limit" },
  ]);
});

test("one intent is one line, at one price or not; its tranches are its held legs", () => {
  const exits = (tranche: number) => [
    { leg: "take", tranche, side: "SELL", exec: "LMT", price: String(190 + tranche) },
    { leg: "stop", tranche, side: "SELL", exec: "STP", price: "170.00" },
  ];
  const three = { ...limit("a", "Buy", "180.00", "30"), held: [0, 1, 2].flatMap(exits) };
  const lines = workingLines([three, limit("b", "Buy", "180.00", "50", "PENDING")]);
  expect(lines.map(({ id, node, qty, state, word }) => ({ id, node, qty, state, word }))).toEqual([
    { id: "entry:a", node: "trading/taji_sim/orders/a", qty: "30", state: "working", word: "Buy limit · 3 tranches" },
    { id: "entry:b", node: "trading/taji_sim/orders/b", qty: "50", state: "sending", word: "Buy limit" },
  ]);
});

test("TP and SL chips sit beside a plain working entry, and not where Taji holds exits for it", () => {
  const entry = limit("a", "Buy", "180.00");
  const plan = (legs: { id: string; state: string }[]) => ({ symbol: "equity:AAPL", side: "Buy", basis: "180", held: true, legs: legs.map((l) => ({ label: "TP1", leg: "Take", price: "190", qty: "10", symbol: "AAPL", seat: null, ...l })) });
  const seeded = (p: ReturnType<typeof plan> | null, acct = "taji_sim") => [...seedLines([entry], false, p, acct, null).keys()];
  expect(seeded(null)).toEqual(["entry:a"]);
  expect(seeded(plan([]))).toEqual(["entry:a"]);
  expect(seeded(plan([{ id: "x1", state: "WORKING" }]))).toEqual(["entry:a"]);
  expect(seeded(plan([{ id: "x1", state: "SUPERVISED" }]))).toEqual([]);
  expect(seeded(plan([{ id: "x1", state: "SUPERVISED" }]), "other")).toEqual(["entry:a"]);
  expect([...seedLines([{ ...entry, held: [{ tranche: 0 }] }], false, null, "taji_sim", null).keys()]).toEqual([]);
  expect([...seedLines([{ ...entry, adopted: true }], false, null, "taji_sim", null).keys()]).toEqual([]);
});

test("an order that seats a plan's pair is drawn as its legs; one no leg names keeps its own pill", () => {
  const seat = limit("seat", "Sell", "170.00");
  const other = limit("other", "Sell", "171.00");
  const legs = [{ id: "v5", label: "SL1", leg: "Stop", price: "170.00", qty: "10", state: "WORKING", symbol: "AAPL", seat: "seat" }];
  expect(unseated([seat, other], legs).map((one) => one.intent_id)).toEqual(["other"]);
  expect(unseated([seat, other], [{ ...legs[0], seat: null }]).map((one) => one.intent_id)).toEqual(["seat", "other"]);
});

test("pills within a pill's height stack; apart ones stay on their lines", () => {
  expect(stack([100, 300], 20)).toEqual([0, 0]);
  expect(stack([108, 100, 300], 20)).toEqual([12, 0, 0]);
  expect(stack([100, 100, 105], 20)).toEqual([0, 20, 35]);
});

test("the position's group stacks with the lines' pills, so none is drawn over it", () => {
  // The position at 100, a stop 5 px under it and a take far off: the stop's pill drops a pill's height under the position's.
  expect(stackOn(100, [105, 300], 19)).toEqual({ pos: 0, lifts: [14, 0] });
  // A line on the position's own price and one 10 px above it: the one above holds, then the position, then the tie.
  expect(stackOn(100, [100, 90], 19)).toEqual({ pos: 9, lifts: [28, 0] });
  // No position: the lines stack among themselves.
  expect(stackOn(null, [100, 105], 19)).toEqual({ pos: 0, lifts: [0, 14] });
});

test("axis tags of near-equal prices stack like their pills", () => {
  expect(stack([343, 349], 18)).toEqual([0, 12]);
});

test("a standalone stop is drawn as a stop loss; a limit as an order", () => {
  const stop: OrderWire & { acct: string } = {
    ...limit("s", "Sell", "180.50"),
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "10", entry: { Stop: "180.50" }, tif: "Gtc" } as { entry: unknown } } },
  };
  expect(workingLines([stop, limit("b", "Buy", "184.20")]).map((line) => [line.cls, line.word])).toEqual([
    ["sl", "Sell stop"],
    ["entry", "Buy limit"],
  ]);
});

const account = (id: string, brokerage: string): AccountRow => ({ id, brokerage, live: false, bound: true }) as AccountRow;

test("the chart draws every bound row of the stage's orders, each line posting to its own row", () => {
  const rows = [account("taji_sim", "sim"), account("tradestation_paper_000098", "tradestation"), { ...account("alpaca_live_999000001", "alpaca"), live: true }, { ...account("alpaca_paper_999000008", "alpaca"), bound: false }];
  expect(chartAccounts(rows, "paper")).toEqual(["taji_sim", "tradestation_paper_000098"]);
  expect(chartAccounts(rows, "live")).toEqual(["alpaca_live_999000001"]);
  expect(chartAccounts(rows, null)).toEqual([]);
  const lines = workingLines([
    limit("a", "Buy", "6800.00"),
    limit("b", "Buy", "6800.00", "10", "WORKING", "tradestation_paper_000098"),
  ]);
  expect(lines.map((line) => line.node)).toEqual(["trading/taji_sim/orders/a", "trading/tradestation_paper_000098/orders/b"]);
});

test("a position's P&L in each Trading settings unit is the kernel's figure as served, a dash where it states none", () => {
  const long = { unrealized: "312.00", pct: "1.71", ticks: "312" };
  expect(pnl("money", long)).toEqual({ text: "+312.00", sign: 1 });
  expect(pnl("percent", long)).toEqual({ text: "+1.71%", sign: 1 });
  expect(pnl("ticks", long)).toEqual({ text: "+312 ticks", sign: 1 });
  const short = { unrealized: "-0.4100000001", pct: "-0.05", ticks: "-4141.5" };
  expect(pnl("money", short)).toEqual({ text: "\u22120.41", sign: -1 });
  expect(pnl("percent", short)).toEqual({ text: "\u22120.05%", sign: -1 });
  expect(pnl("ticks", short)).toEqual({ text: "\u22124141.5 ticks", sign: -1 });
  const unmarked = { unrealized: null, pct: null, ticks: null };
  const dash = { text: "\u2014", sign: 0 };
  expect([pnl("money", unmarked), pnl("percent", unmarked), pnl("ticks", unmarked)]).toEqual([dash, dash, dash]);
  // Coloured by the figure shown: a loss that rounds to 0.00 is flat.
  expect(pnl("money", { ...unmarked, unrealized: "-0.001" })).toEqual({ text: "0.00", sign: 0 });
  expect(pnl("percent", { ...unmarked, pct: "0.004" })).toEqual({ text: "0.00%", sign: 0 });
});

test("a stop limit, a trailing stop and a venue's stop limit draw as stops, with their words", () => {
  const own = (entry: unknown) => ({ ...limit("a", "Sell", "99"), intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "10", entry, tif: "Day" } as { entry: unknown } } } });
  const venue = { acct: "taji_sim", venue_held: true, order_id: "v1", symbol: "AAPL", side: "SELL", exec: "STP LMT", price: "99", limit: "98", stop: "99", qty: "10", state: "accepted", cancelable: true } as unknown as OrderWire & { acct: string };
  const [a, b, c] = workingLines([own({ StopLimit: { stop: "99", limit: "98" } }), own({ TrailingStop: { Amount: "1" } }), venue]);
  expect([a!.cls, b!.cls, c!.cls]).toEqual(["sl", "sl", "sl"]);
  expect([a!.word, b!.word, c!.word]).toEqual(["Sell stop limit", "Sell trailing stop (1.00)", "Sell stop limit"]);
});

test("a trailing stop with no price yet has no line of its own: its pill sits at the spot as a market order's, saying its trail", () => {
  const unpriced = (entry: unknown) => ({ ...limit("a", "Sell", "99"), price_now: null, intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "10", entry, tif: "Day" } as { entry: unknown } } } });
  const lines = workingLines([unpriced({ TrailingStop: { Percent: "2" } }), unpriced("Market")], 185);
  expect(lines.map((line) => [line.word, line.px, line.fixed])).toEqual([
    ["Sell trailing stop (2%)", 185, true],
    ["Sell market", 185, true],
  ]);
});

test("a pill group in the legend's band moves right of its keys; one under or past them stays", () => {
  const box = (left: number, top: number, right: number, bottom: number) => ({ left, top, right, bottom });
  // A quarter pane's Sell and Buy at 70..182, its status dot at 212..238 a row up; the plot ends at 500.
  const keys = [box(70, 141, 182, 175), box(212, 82, 238, 106)];
  expect(clearOf(box(60, 154, 305, 173), keys, 8, 500)).toBe(130);
  expect(clearOf(box(60, 365, 305, 384), keys, 8, 500)).toBe(0);
  expect(clearOf(box(200, 154, 445, 173), keys, 8, 500)).toBe(0);
  // Past one control into the next in its band: past both.
  expect(clearOf(box(60, 90, 100, 109), [box(70, 85, 120, 110), box(125, 85, 160, 110)], 8, 500)).toBe(108);
  // Too little room: as far as the plot's edge allows.
  expect(clearOf(box(60, 154, 305, 173), keys, 8, 350)).toBe(45);
});

test("planLine draws a suspended held leg disabled with its reason", () => {
  const leg = { id: "a", label: "SL2", leg: "Stop", price: "179.80", qty: "50", state: "SUPERVISED", symbol: "AAPL", seat: null };
  const why = "crossed 179.80 at 2026-11-03T14:31:00Z while Taji was closed";
  const held = { id: "sl2", cls: "sl", px: 179.8, qty: "50", state: "held", fixed: false } as const;
  expect(planLine({ ...leg, suspended: why })).toEqual({
    ...held,
    word: "Stop · suspended",
    suspended: `Suspended: ${why}. Move it to watch it again; still past the market, it sends at market on the next bar.`,
  });
  expect(planLine({ ...leg, suspended: null })).toEqual({ ...held, word: "Stop · Taji holds" });
});

test("chartLegs leaves out a stop judged on another symbol", () => {
  const leg = { id: "a", label: "SL1", leg: "Stop", price: "179.80", qty: "50", state: "SUPERVISED", symbol: "AAPL", seat: null };
  const spx = { ...leg, id: "b", label: "SL2", price: "5790", on: { symbol: "index:$SPX" } };
  expect(chartLegs([leg, spx, { ...leg, id: "c", on: null }]).map((one) => one.id)).toEqual(["a", "c"]);
});

test("a press on the flip word with no movement, or dropped on the line's own price, flips; a drag to another price reprices", () => {
  expect(tapped({ tap: true, px: null }, 185)).toBe(true);
  expect(tapped({ tap: true, px: 185 }, 185)).toBe(true);
  expect(tapped({ tap: true, px: 185.5 }, 185)).toBe(false);
  expect(tapped({ tap: false, px: null }, 185)).toBe(false);
});

const real = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = real;
});

/** Each verb posted, answered by `status` off its path's last two words (`legs/create`, `plans/arm`), else 200; a read of
 *  the plans, AAPL's at `PLAN_REV`. */
function wire(status: Record<string, { status: number; body?: unknown }> = {}) {
  const posts: { path: string; body: unknown }[] = [];
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    if (String(url).startsWith("/read/")) return new Response(JSON.stringify([{ symbol: "equity:AAPL", rev: PLAN_REV }]));
    const path = String(url).replace("/verb/", "");
    posts.push({ path, body: JSON.parse(String(init.body)) });
    const got = status[path.split("/").slice(-2).join("/")] ?? { status: 200 };
    return new Response(JSON.stringify(got.body ?? {}), { status: got.status });
  }) as typeof fetch;
  return posts;
}

const ACCOUNT = "alpaca_paper_0000107";
const PLAN_REV = 7;
const BASE = `trading/${ACCOUNT}`;

test("a position offers the chip its management lacks: both bare, TP beside a stop, none beside a pair", () => {
  expect(positionChips([])).toEqual(["tp", "sl"]);
  expect(positionChips([{ leg: "Stop" }])).toEqual(["tp"]);
  expect(positionChips([{ leg: "Take" }, { leg: "Stop" }])).toEqual([]);
});

test("a TP dropped on a bare position writes its pair, then arms the plan that left unarmed at the rev it reads, live as the stage states", async () => {
  const posts = wire({ "plans/arm": { status: 202 } });
  expect(await protect(ACCOUNT, "equity:AAPL", { take: "190.00" }, "paper")).toBeNull();
  expect(posts).toEqual([
    { path: `${BASE}/plans/legs/create`, body: { symbol: "equity:AAPL", take: "190.00" } },
    { path: `${BASE}/plans/arm`, body: { symbol: "equity:AAPL", plan_rev: PLAN_REV, live: false } },
  ]);
  posts.length = 0;
  await protect("alpaca_live_0000124", "equity:AAPL", { stop: "180.00" }, "live");
  expect(posts[1]).toEqual({ path: "trading/alpaca_live_0000124/plans/arm", body: { symbol: "equity:AAPL", plan_rev: PLAN_REV, live: true } });
});

test("on an armed plan the create's 202 is the venue's re-seat: nothing is armed again", async () => {
  const posts = wire({ "legs/create": { status: 202 } });
  expect(await protect(ACCOUNT, "equity:AAPL", { take: "190.00" }, "paper")).toBeNull();
  expect(posts.map((one) => one.path)).toEqual([`${BASE}/plans/legs/create`]);
});

test("a refused create arms nothing and its words are the position's refusal", async () => {
  const refusal = { error: "declined", reason: "refused: a take rests past the entry" };
  const posts = wire({ "legs/create": { status: 409, body: refusal } });
  const got = await protect(ACCOUNT, "equity:AAPL", { take: "170.00" }, "paper");
  expect(posts.map((one) => one.path)).toEqual([`${BASE}/plans/legs/create`]);
  expect(got?.status).toBe(409);
  expect(refusalLine(got!.status, got!.body)).toBe("409 · declined: refused: a take rests past the entry");
});

test("a refused read of the plan's rev is the drop's refusal, nothing armed", async () => {
  const locked = { error: "vault_locked", reason: "the vault is locked" };
  const posts: string[] = [];
  globalThis.fetch = (async (url: string) => {
    if (String(url).startsWith("/read/")) return new Response(JSON.stringify(locked), { status: 423 });
    posts.push(String(url));
    return new Response("{}", { status: 200 });
  }) as typeof fetch;
  expect(await protect(ACCOUNT, "equity:AAPL", { take: "190.00" }, "paper")).toEqual({ status: 423, body: locked });
  expect(posts).toEqual([`/verb/${BASE}/plans/legs/create`]);
});

test("a refused arm is the drop's refusal", async () => {
  const noFeed = { error: "no_feed", reason: "no live stream would judge SL1" };
  wire({ "plans/arm": { status: 409, body: noFeed } });
  const got = await protect(ACCOUNT, "equity:AAPL", { take: "190.00" }, "paper");
  expect(got).toEqual({ status: 409, body: noFeed });
  expect(heldWhy(got)).toBeNull();
});

test("an arm refused for legs only Taji would hold asks with the kernel's reason; its accept arms with held: true", async () => {
  const held = { error: "held_exits", reason: "1 legs would be held by Taji (SL1 · StandaloneStop); they trip only while Taji runs with a live feed; arm with held: true to accept", legs: ["SL1"] };
  wire({ "plans/arm": { status: 409, body: held } });
  expect(heldWhy(await protect(ACCOUNT, "equity:AAPL", { stop: "180.00" }, "live"))).toBe(held.reason);
  const posts = wire();
  expect(await protect(ACCOUNT, "equity:AAPL", { stop: "180.00" }, "live", undefined, "hold")).toBeNull();
  expect(posts).toEqual([{ path: `${BASE}/plans/arm`, body: { symbol: "equity:AAPL", plan_rev: PLAN_REV, live: true, held: true } }]);
});

test("a reprice that never answers ends as Order status unknown, posted once, live as the stage states", async () => {
  const posts: { path: string; body: unknown }[] = [];
  globalThis.fetch = ((url: string, init: RequestInit) => {
    if (String(url).startsWith("/verb/")) posts.push({ path: String(url).replace("/verb/", ""), body: JSON.parse(String(init.body)) });
    return new Promise<Response>((_, fail) => init.signal?.addEventListener("abort", () => fail(init.signal!.reason)));
  }) as typeof fetch;
  const got = await reprice([["entry:o1", `${BASE}/orders/o1`, "101.00"]], "paper", false, async () => {}, 20);
  expect(got).toEqual([["entry:o1", { status: 0, body: { error: "no_answer", reason: "Order status unknown. Check Positions." } }]]);
  expect(posts).toEqual([{ path: `${BASE}/orders/o1/reprice`, body: { price: "101.00", live: false } }]);
});

test("a drop's posts: the leg written, then the plan armed live as the stage states; a one-click act's flag each", () => {
  const take = { take: "190.00" };
  expect(protectPost("equity:AAPL", take, "paper", "create", false)).toEqual({ path: "plans/legs/create", body: { symbol: "equity:AAPL", take: "190.00" } });
  expect(protectPost("equity:AAPL", take, "live", "arm", false, 3)).toEqual({ path: "plans/arm", body: { symbol: "equity:AAPL", plan_rev: 3, live: true } });
  expect(protectPost("equity:AAPL", take, "paper", "create", true).body).toEqual({ symbol: "equity:AAPL", take: "190.00", one_click: true });
  expect(protectPost("equity:AAPL", take, "paper", "arm", true, 3).body).toEqual({ symbol: "equity:AAPL", plan_rev: 3, live: false, one_click: true });
});

test("a one-click drop flags its write and its arm; a confirmed one flags neither", async () => {
  const posts = wire();
  const asked: string[] = [];
  expect(await protect(ACCOUNT, "equity:AAPL", { stop: "180.00" }, "paper", (from) => asked.push(from))).toBeNull();
  expect(await protect(ACCOUNT, "equity:AAPL", { stop: "180.00" }, "paper")).toBeNull();
  expect(posts.map((one) => (one.body as { one_click?: boolean }).one_click ?? false)).toEqual([true, true, false, false]);
  expect(asked).toEqual([]);
});

test("a one-click drop the kernel refuses as off posts nothing more and asks from that step; the confirm resumes there unflagged", async () => {
  const off = { status: 409, body: { error: "one_click_off", reason: "One-click trading is off" } };
  const asked: string[] = [];
  let posts = wire({ "legs/create": off });
  expect(await protect(ACCOUNT, "equity:AAPL", { take: "190.00" }, "paper", (from) => asked.push(from))).toBeNull();
  expect(posts.map((one) => one.path)).toEqual([`${BASE}/plans/legs/create`]);
  posts = wire({ "plans/arm": off });
  expect(await protect(ACCOUNT, "equity:AAPL", { take: "190.00" }, "paper", (from) => asked.push(from))).toBeNull();
  expect(posts.map((one) => one.path)).toEqual([`${BASE}/plans/legs/create`, `${BASE}/plans/arm`]);
  expect(asked).toEqual(["create", "arm"]);
  // The confirm at the arm arms the leg the refused act already wrote, and writes it no second time.
  posts = wire();
  expect(await protect(ACCOUNT, "equity:AAPL", { take: "190.00" }, "paper", undefined, "arm")).toBeNull();
  expect(posts).toEqual([{ path: `${BASE}/plans/arm`, body: { symbol: "equity:AAPL", plan_rev: PLAN_REV, live: false } }]);
});

test("the charted symbol's position is a leg in each account holding it, in the stage's order; a flat row is none", () => {
  const row = (symbol: string, net: string) => ({ symbol, net }) as PositionRow;
  const held = [{ rows: [row("AMD", "400"), row("AAPL", "150")] }, undefined, { rows: [row("AMD", "200"), row("NVDA", "300")] }, { rows: [row("AMD", "0")] }];
  expect(heldLegs(["schwab", "robinhood", "ibkr", "tradovate"], held, "AMD").map((leg) => [leg.account, leg.net])).toEqual([
    ["schwab", "400"],
    ["ibkr", "200"],
  ]);
  expect(heldLegs(["schwab"], held, "NVDA")).toEqual([]);
  expect(heldLegs(["schwab", "robinhood", "ibkr"], held, null)).toEqual([]);
});

test("a pill group under the pane buttons' row makes them give way; one clear of it does not", () => {
  expect(meetsButtons(null, [10])).toBe(false);
  // The row spans 4..28; a 24px group centred at 10 spans -2..22.
  expect(meetsButtons(4, [10])).toBe(true);
  expect(meetsButtons(4, [40])).toBe(false);
  expect(meetsButtons(4, [52, 16])).toBe(true);
});

test("a stacked tag hides the tick label it is drawn over, not the one at its price", () => {
  const y = scaleLinear().domain([100, 200]).range([400, 0]);
  // A position at 145 and a stop at 145.10 stand on one row, 220: the stop's tag stacks 18 px under, over 140's label at 240.
  const rows = [220, Math.round(y(145.1))];
  const { pos, lifts } = stackOn(rows[0]!, [rows[1]!], 18);
  const spans = [tagSpan(rows[0]! + pos), tagSpan(rows[1]! + lifts[0]!)];
  expect(rows[1]! + lifts[0]!).toBe(238);
  expect(clearOfTags(priceTicks(y), y, spans)).not.toContain(140);
  // The tags at their prices alone would leave it drawn.
  expect(clearOfTags(priceTicks(y), y, [tagSpan(220), tagSpan(rows[1]!)])).toContain(140);
});
