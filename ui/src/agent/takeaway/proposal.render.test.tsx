// The agent's proposal card over a fake kernel: what it draws off the book account's agent draft and nothing off a
// hand's, Not now's one post, Review's focus on the real ticket from which Enter does not place, and the placed line off
// the account's orders alone.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { AccountRow } from "@taji/plugin";
import type { components } from "@taji/wire";
import type { ReactNode } from "react";

registerDom("http://localhost/app/");
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

type PlacedOrder = components["schemas"]["PlacedOrder"];
const ACCOUNT = "robinhood_4417";
const TICKET = `trading/${ACCOUNT}/ticket`;
const ORDERS = `trading/${ACCOUNT}/orders`;

/** The fake kernel's reads by path, the verbs posted to it, and the status `draft/clear` answers (a 2xx clears the face). */
const reads: Record<string, unknown> = {};
const posted: { path: string; body: unknown }[] = [];
let clearing = 200;
globalThis.fetch = (async (url: unknown, init?: RequestInit) => {
  const path = String(url);
  if (!path.startsWith("/verb/")) return Response.json(reads[path.replace(/^\/read\//, "")] ?? {});
  posted.push({ path, body: JSON.parse(String(init?.body)) });
  if (!path.endsWith("/draft/clear")) return Response.json({});
  if (clearing !== 200) return Response.json({ error: "settling", reason: "an order is settling" }, { status: clearing });
  reads[TICKET] = { staged: false };
  return Response.json({});
}) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { chooseBook, legTicketDrawn, queryClient } = await import("@taji/plugin/window");
const { TicketBody } = await import("../../trade/Ticket");
const { ProposalCard, useProposed } = await import("./Proposal");

const ROW = { id: ACCOUNT, brokerage: "robinhood-agentic", alias: "Robinhood ····4417", tail: "4417", live: false, bound: true, state: "bound", classes: ["equity"] } as AccountRow;
const REV = "01a1d1b3-aa55-76d7-a9a4-000000000001";
/** The sent order's id, fresh per test: a forgotten order stays hidden for the window's life. */
let ORDER = "";
const ORIGIN = { name: "mine@2", lead: "Read mine@2, written on this desk: ", said: null, origin: "yours", badge: { text: "tested 15 of 19", tested: true, study: "s1", at_utc: 1_000 } } as const;
const ACTOR = { chip: "PROPOSAL · agent", rationale: "Short under the call wall", verbatim: "The agent stages through the same catalog your click uses; sending waits for you or an approval.", origin: [ORIGIN] };
const stat = (label: string, value: string) => ({ label, value, basis: `${label} basis` });
const FACE = {
  staged: true,
  rev: REV,
  header: "AAPL · Sell limit",
  class: "Equity",
  prices: { entry: "185.00", pairs: [], next_pair_qty: "100", defaults: null, funds_pct: null },
  order_type: "limit",
  trail: null,
  route: { account: ACCOUNT, alias: ACCOUNT, live: false, rule: "auto", why: "", fee: null },
  stats: [stat("Reward to take", "$680.00"), stat("Notional", "$18,500.00"), stat("Quantity", "100 shares"), stat("Risk to stop", "$340.00"), stat("R multiple", "2.00")],
  disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" },
  drops: null,
  notice: null,
  send: "Send — Sell 100 AAPL limit 185.00",
  can_send: true,
  actor: ACTOR,
};
const DRAFT = { rev: REV, symbol: "AAPL", price: "185.00", spot: "185.22", qty: "100", side: "Sell", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" };
const AGENT = { Agent: "claude" };
/** One of the account's orders: a working agent's limit sent from the draft `REV`, at `at_utc`, unless `over` says otherwise. */
const order = (at_utc: number, over: Record<string, unknown> = {}) =>
  ({
    intent_id: ORDER,
    item: "equity:AAPL",
    at_utc,
    intent: { source: AGENT, kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Sell", qty: "100", entry: { Limit: "1185.00" }, tif: "Day" } } },
    state: "Acked",
    line_state: "WORKING",
    price_now: "1185.00",
    draft_rev: REV,
    account: ACCOUNT,
    ...over,
  }) as unknown as PlacedOrder;
/** An order that ended: no line. */
const ended = { state: "Canceled", line_state: null, price_now: null };

function seed(path: string, answer: unknown) {
  reads[path] = answer;
  queryClient.setQueryData(["read", path], answer);
}

let forgets = 0;
function Harness() {
  const { proposed, forget } = useProposed();
  return proposed && createElement(ProposalCard, { key: proposed.account, proposed, onForget: () => void (forgets++, forget()) });
}

let roots: ReturnType<typeof createRoot>[] = [];
/** The account's orders, newest first as the kernel serves them. */
const listed = (...rows: PlacedOrder[]) => ({ rows, rows_total: rows.length });

async function mount(face: unknown, beside: ReactNode = null, orders: unknown = listed()) {
  seed("ui", { stage: "paper" });
  seed("link", { accounts: [ROW] });
  seed(TICKET, face);
  seed(`trading/${ACCOUNT}/draft`, DRAFT);
  seed(ORDERS, orders);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  await act(async () => root.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Harness), beside)));
}
/** What the face and orders read now: a frame's re-read, landed. */
async function frame(path: string, answer: unknown) {
  seed(path, answer);
  await until(() => true);
}
const card = () => document.querySelector<HTMLElement>('[data-eid="agent.proposal"]');
const button = (eid: string) => document.querySelector<HTMLButtonElement>(`button[data-eid="${eid}"]`)!;
const verbs = () => posted.map(({ path }) => path);

beforeEach(async () => {
  document.body.innerHTML = "";
  for (const key of Object.keys(reads)) delete reads[key];
  posted.length = 0;
  clearing = 200;
  forgets = 0;
  ORDER = crypto.randomUUID();
  await act(async () => chooseBook(ACCOUNT, "paper"));
});
afterEach(async () => {
  await act(async () => {
    for (const root of roots) root.unmount();
    chooseBook(null, "paper");
  });
  roots = [];
  queryClient.clear();
});

test("(a) a draft the hand staged draws no proposal", async () => {
  await mount({ ...FACE, actor: null });
  expect(card()).toBeNull();
  await frame(TICKET, { ...FACE, actor: undefined });
  expect(card()).toBeNull();
});

test("(b) an agent's draft draws its header, the three figures in face order with their bases, what it read, the verbatim and two acts", async () => {
  await mount(FACE);
  expect(card()!.dataset.state).toBe("proposed");
  expect(card()!.dataset.dock).toBe("left");
  expect(card()!.getAttribute("aria-label")).toBe("Agent's proposal");
  expect(card()!.querySelector(".ta-head")!.textContent).toBe("PROPOSAL · agent");
  expect(card()!.querySelector(".ta-headline")!.textContent).toBe("AAPL · Sell limit");
  const figs = [...card()!.querySelectorAll<HTMLElement>('[data-eid="agent.proposal.fig"]')];
  expect(figs.map((fig) => [fig.querySelector("dt")!.textContent, fig.querySelector("dd")!.textContent, fig.dataset.tip])).toEqual([
    ["Reward to take", "$680.00", "Reward to take basis"],
    ["Quantity", "100 shares", "Quantity basis"],
    ["Risk to stop", "$340.00", "Risk to stop basis"],
  ]);
  expect(card()!.querySelector(".ta-aside")!.textContent).toBe("Short under the call wall");
  const origin = card()!.querySelector('[data-eid="agent.proposal.origin"]')!;
  expect(origin.textContent).toBe("Read mine@2, written on this desk: tested 15 of 19");
  expect(origin.querySelector(".badge")!.textContent).toBe("tested 15 of 19");
  expect(card()!.querySelector(".ta-verbatim")!.textContent).toBe(ACTOR.verbatim);
  expect(button("agent.proposal.review").textContent).toBe("Review");
  expect(button("agent.proposal.dismiss").textContent).toBe("Not now");
});

test("(b2) a pane's draft draws the kernel's chip and verbatim, its own label, no rationale or origin", async () => {
  const pane = { plugin: "scalper", version: "1.2.0", written: false };
  await mount({ ...FACE, actor: { chip: "STAGED · scalper 1.2.0's pane", rationale: "", verbatim: "scalper 1.2.0's pane staged this; sending is yours.", origin: [], instruments: null, pane } });
  expect(card()!.getAttribute("aria-label")).toBe("scalper 1.2.0's pane's draft");
  expect(card()!.querySelector(".ta-head")!.textContent).toBe("STAGED · scalper 1.2.0's pane");
  expect(card()!.querySelector(".ta-verbatim")!.textContent).toBe("scalper 1.2.0's pane staged this; sending is yours.");
  expect(card()!.querySelector(".ta-aside")).toBeNull();
  expect(card()!.querySelector('[data-eid="agent.proposal.origin"]')).toBeNull();
  expect(card()!.querySelector('[data-eid="agent.proposal.instrument"]')).toBeNull();
  expect(button("agent.proposal.review")).toBeTruthy();
  await frame(TICKET, { ...FACE, actor: { ...ACTOR, chip: "STAGED · mine@2's pane", rationale: "", pane: { ...pane, plugin: "mine", version: "2", written: true } } });
  expect(card()!.getAttribute("aria-label")).toBe("mine@2's pane's draft");
});

test("(c) Not now posts only the by-hand clear: refused, the card stands and Not now is pressable again; answered, the card is forgotten", async () => {
  await mount(FACE);
  clearing = 409;
  await act(async () => button("agent.proposal.dismiss").click());
  expect(card()!.dataset.state).toBe("proposed");
  expect(button("agent.proposal.dismiss").disabled).toBe(false);
  expect(forgets).toBe(0);
  clearing = 200;
  await act(async () => button("agent.proposal.dismiss").click());
  expect(forgets).toBe(1);
  await until(() => card() === null);
  expect(posted).toEqual([
    { path: `/verb/trading/${ACCOUNT}/draft/clear`, body: {} },
    { path: `/verb/trading/${ACCOUNT}/draft/clear`, body: {} },
  ]);
});

test("(d) Review focuses a field of the drawn ticket, not an inert one's, and Enter there places nothing", async () => {
  const inert = document.body.appendChild(document.createElement("div"));
  inert.setAttribute("inert", "");
  inert.innerHTML = '<div data-eid="tk"><input data-eid="tk.qty"></div>';
  await mount(FACE, createElement(TicketBody, { chart: null }));
  const ticket = [...document.querySelectorAll('[data-eid="tk"]')].find((root) => !root.closest("[inert]"))!;
  expect(ticket).toBeDefined();
  await act(async () => button("agent.proposal.review").click());
  expect(document.activeElement!.tagName).toBe("INPUT");
  expect(ticket.contains(document.activeElement)).toBe(true);
  for (const repeat of [false, true]) {
    await act(async () => void document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat, bubbles: true, cancelable: true })));
  }
  expect(verbs().filter((path) => path.endsWith("/draft/place"))).toEqual([]);
});

/** The proposal seen, its draft then gone, `orders` read: the placed line's text, null for none. */
async function sent(orders: unknown) {
  await mount(FACE);
  expect(card()!.dataset.state).toBe("proposed");
  await frame(TICKET, { staged: false });
  expect(card()).toBeNull();
  await frame(ORDERS, orders);
  return card()?.querySelector(".ta-placed")?.textContent ?? null;
}
/** A reload or a restart, no draft staged, over `orders`: the placed line's text, null for none. */
async function reloaded(orders: unknown) {
  await act(async () => roots.splice(0).forEach((root) => root.unmount()));
  await mount({ staged: false }, null, orders);
  return card()?.querySelector(".ta-placed")?.textContent ?? null;
}

test("(e) once sent, the agent's working order reads as the placed line, led by its side and qty, and Dismiss forgets it for the window's life", async () => {
  expect(await sent(listed(order(1_000)))).toBe("Sell 100 · AAPL Limit · 1,185.00");
  expect(card()!.dataset.state).toBe("placed");
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="agent.proposal.forget"]')!.click());
  expect(card()).toBeNull();
  expect(await reloaded(listed(order(1_000)))).toBeNull();
});

test("(e) a restart, the events log empty and the agent's order working with its draft's rev, draws the placed line off the order", async () => {
  expect(await reloaded(listed(order(1_000)))).toBe("Sell 100 · AAPL Limit · 1,185.00");
});

test("(e) the newest order ended draws nothing, an older agent order still working beside it", async () => {
  const older = order(900, { intent_id: crypto.randomUUID() });
  expect(await reloaded(listed(order(1_000, ended), older))).toBeNull();
});

test("(e) the newest by its time is the line, a later reprice moving its price", async () => {
  const older = order(900, { intent_id: crypto.randomUUID(), price_now: "187.00" });
  const newer = order(1_000, { price_now: "186.00", intent: { source: AGENT, kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "2", entry: { Limit: "185.00" }, tif: "Day" } } } });
  expect(await reloaded(listed(older, newer))).toBe("Buy 2 · AAPL Limit · 186.00");
});

test("(f) an order sent by hand, or by the agent without a draft, draws no line, however it works", async () => {
  expect(await reloaded(listed(order(1_000, { intent: { source: "Human", kind: order(0).intent.kind } })))).toBeNull();
  expect(await reloaded(listed(order(1_000, { draft_rev: null })))).toBeNull();
});

test("(e) Dismiss on the newest order covers every earlier one still working", async () => {
  const older = order(900, { intent_id: crypto.randomUUID() });
  expect(await reloaded(listed(order(1_000), older))).toBe("Sell 100 · AAPL Limit · 1,185.00");
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="agent.proposal.forget"]')!.click());
  expect(card()).toBeNull();
});

test("(e) an orders read without rows draws no line and throws nothing", async () => {
  expect(await sent({})).toBeNull();
});

test("(f) a staged agent draft is the card while an earlier send works, and the send's line once it departs", async () => {
  await mount(FACE, null, listed(order(1_000)));
  expect(card()!.dataset.state).toBe("proposed");
  await frame(TICKET, { staged: false });
  expect(card()!.querySelector(".ta-placed")?.textContent).toBe("Sell 100 · AAPL Limit · 1,185.00");
});

test("(g) Review waits while an Option chain's ticket is drawn", async () => {
  await mount(FACE);
  expect(button("agent.proposal.review").disabled).toBe(false);
  let release = () => {};
  await act(async () => void (release = legTicketDrawn()));
  expect(button("agent.proposal.review").disabled).toBe(true);
  await act(async () => release());
  expect(button("agent.proposal.review").disabled).toBe(false);
});

const COST = {
  fees: "3.50",
  slippage: { points: "0.2000", usd: "4.00" },
  fills: 40,
  fill_rate: "0.64",
  limits: 25,
  all_in: "7.50",
  paper: true,
  basis: "fees $3.50 both ways + exit slippage 0.2000 pts ($4.00), mean of the last 40 stop fills, paper",
};
const ROUTE = {
  account: ACCOUNT,
  alias: "Robinhood ····4417",
  live: false,
  rule: "auto",
  why: "lowest fee",
  fee: "1.75",
  rows: [
    { account: ACCOUNT, alias: "Robinhood ····4417", verdict: "chosen", reason: null, fee: "1.75", cost: COST },
    { account: "alpaca_p1", alias: "Alpaca", verdict: "skipped", reason: "does not trade future", fee: null, cost: null },
  ],
};
const TERMS = { took: { n: 9, usd: "520.00" }, stopped: { n: 4, usd: "-400.00" }, between: { n: 2, avg: "35.00" }, net: "202.50" };
const INSTRUMENTS = {
  id: "cmp-3",
  study: "s-1",
  idea: "Sell AAPL 185 · stop 190 · take 170",
  sessions: 15,
  basis: "Each session's path from the entry close",
  staged: 0,
  rows: [
    { label: "AAPL · short 100 shares", symbol: "equity:AAPL", pays: "bracket", at_risk: "400.00", reward: "520.00", costs: "7.50", account: ACCOUNT, ev_per_usd: "0.51", terms: TERMS, why: null },
    { label: "Event · AAPL under 180", symbol: null, pays: "binary", at_risk: null, reward: null, costs: null, account: null, ev_per_usd: null, terms: null, why: "no linked provider quotes event contracts" },
  ],
};
const table = (eid: string) => document.querySelector<HTMLElement>(`table[data-eid="${eid}"]`);
const cells = (root: Element) => [...root.querySelectorAll("tbody tr")].map((tr) => [...tr.children].map((td) => td.querySelector(".acct-nm")?.textContent ?? td.textContent));

test("(h) a comparison and a routed route draw Instrument, Route and All-in after the figures, each a closed button", async () => {
  await mount({ ...FACE, route: ROUTE, actor: { ...ACTOR, instruments: INSTRUMENTS } });
  const picks = ["instrument", "route", "allin"].map((id) => button(`agent.proposal.${id}`));
  expect(picks.map((b) => b.textContent)).toEqual(["InstrumentAAPL · short 100 shares", "RouteRobinhood ····4417", "All-in est.$7.50 est."]);
  expect(picks.map((b) => b.dataset.tip)).toEqual(["Each session's path from the entry close", "lowest fee", COST.basis]);
  expect(picks.map((b) => b.getAttribute("aria-expanded"))).toEqual(["false", "false", "false"]);
  const figs = card()!.querySelector(".ta-figs")!;
  expect(figs.compareDocumentPosition(picks[0]!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(table("agent.proposal.instruments")).toBeNull();
});

test("(i) Instrument opens the comparison, the staged row lit, a why across the figures and the staged row's terms beneath; again closes it", async () => {
  await mount({ ...FACE, route: ROUTE, actor: { ...ACTOR, instruments: INSTRUMENTS } });
  await act(async () => button("agent.proposal.instrument").click());
  const t = table("agent.proposal.instruments")!;
  expect(button("agent.proposal.instrument").getAttribute("aria-expanded")).toBe("true");
  expect([...t.querySelectorAll('th[scope="col"]')].map((th) => th.textContent)).toEqual(["Instrument", "At risk", "Reward", "Pays", "Costs est.", "EV per $1"]);
  expect(cells(t)).toEqual([
    ["AAPL · short 100 shares", "$400.00", "$520.00", "bracket", "$7.50", "0.51"],
    ["Event · AAPL under 180", "no linked provider quotes event contracts"],
  ]);
  expect([...t.querySelectorAll("tbody tr")].map((tr) => tr.getAttribute("aria-current"))).toEqual(["true", null]);
  expect(t.querySelector("tbody tr:nth-child(2) td[colspan]")!.getAttribute("colspan")).toBe("5");
  expect(card()!.querySelector('[data-eid="agent.proposal.terms"]')!.textContent).toBe(
    "9 took +$520.00 · 4 stopped −$400.00 · 2 in between (avg $35.00) − costs $7.50 = net $202.50 on $400.00 at risk",
  );
  await act(async () => button("agent.proposal.instrument").click());
  expect(table("agent.proposal.instruments")).toBeNull();
  expect(button("agent.proposal.instrument").getAttribute("aria-expanded")).toBe("false");
});

test("(m) the terms and basis lines are the card's own, not the pinned note's (note.css `.ta-note` floats); a negative EV reads −", async () => {
  const rows = INSTRUMENTS.rows.map((row, at) => (at === 0 ? { ...row, ev_per_usd: "-0.01" } : row));
  await mount({ ...FACE, route: ROUTE, actor: { ...ACTOR, instruments: { ...INSTRUMENTS, rows } } });
  await act(async () => button("agent.proposal.instrument").click());
  expect(cells(table("agent.proposal.instruments")!)[0]!.at(-1)).toBe("−0.01");
  expect(card()!.querySelector('[data-eid="agent.proposal.terms"]')!.classList.contains("ta-note")).toBe(false);
  await act(async () => button("agent.proposal.route").click());
  expect(card()!.querySelector('[data-eid="agent.proposal.routes.basis"]')!.classList.contains("ta-note")).toBe(false);
});

test("(j) Route and All-in open the routes table, one table at a time; a skipped row spans its reason and the footnote is the chosen basis", async () => {
  await mount({ ...FACE, route: ROUTE, actor: { ...ACTOR, instruments: INSTRUMENTS } });
  await act(async () => button("agent.proposal.instrument").click());
  await act(async () => button("agent.proposal.route").click());
  expect(table("agent.proposal.instruments")).toBeNull();
  const t = table("agent.proposal.routes")!;
  expect(button("agent.proposal.route").getAttribute("aria-expanded")).toBe("true");
  expect(button("agent.proposal.allin").getAttribute("aria-expanded")).toBe("true");
  expect([...t.querySelectorAll('th[scope="col"]')].map((th) => th.textContent)).toEqual(["Brokerage", "Fees est.", "Exit slippage est.", "Limit fills", "All-in est."]);
  expect(cells(t)).toEqual([
    ["Robinhood ····4417", "$3.50", "0.2000 pts · $4.00", "64%", "$7.50"],
    ["Alpaca", "does not trade future"],
  ]);
  expect([...t.querySelectorAll("tbody tr")].map((tr) => tr.getAttribute("aria-current"))).toEqual(["true", null]);
  expect(t.querySelector("tbody tr:nth-child(2) td[colspan]")!.getAttribute("colspan")).toBe("4");
  expect(card()!.querySelector('[data-eid="agent.proposal.routes.basis"]')!.textContent).toBe(COST.basis);
  expect(card()!.querySelector('[data-eid="agent.proposal.terms"]')).toBeNull();
  await act(async () => button("agent.proposal.allin").click());
  expect(table("agent.proposal.routes")).toBeNull();
  await act(async () => button("agent.proposal.allin").click());
  expect(table("agent.proposal.routes")).not.toBeNull();
});

test("(k) no comparison draws no Instrument row, and a draft matching no row the same", async () => {
  await mount({ ...FACE, route: ROUTE, actor: { ...ACTOR, instruments: null } });
  expect(document.querySelector('[data-eid="agent.proposal.instrument"]')).toBeNull();
  expect(button("agent.proposal.route")).toBeDefined();
  await frame(TICKET, { ...FACE, route: ROUTE, actor: { ...ACTOR, instruments: { ...INSTRUMENTS, staged: null } } });
  expect(document.querySelector('[data-eid="agent.proposal.instrument"]')).toBeNull();
});

test("(l) a refused route reads — with its refusal as the tip and draws no All-in row", async () => {
  await mount({ ...FACE, route: { error: "no_route", reason: "no account takes it" }, actor: { ...ACTOR, instruments: INSTRUMENTS } });
  expect(button("agent.proposal.route").textContent).toBe("Route—");
  expect(button("agent.proposal.route").dataset.tip).toBe("no account takes it");
  expect(document.querySelector('[data-eid="agent.proposal.allin"]')).toBeNull();
});
