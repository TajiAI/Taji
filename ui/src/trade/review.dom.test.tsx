// The phone's ticket in its sheet: Review, then the one commit, which places once through the ticket's own send; the
// step-up over the review past five minutes and none inside them; Back off the step-up and off the review. And the kit
// Confirm in the same sheet, its commit carrying the reverse's `expect`; both refused while the link is down. The answer's
// Cancel order, its confirm in the same sheet and its one cancel; View positions onto the bar's Positions.
import { press, registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";

registerDom("https://taji.tail-test.ts.net/app/");
// The phone: a touch screen under 700px wide.
window.matchMedia = ((media: string) => ({ media, matches: media.includes("max-width") || media.includes("coarse"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
// happy-dom's history has no traversal: its `back()` here pops the entry and fires `popstate` a task later, as a browser does.
// The page's own entry lies under every sheet's, so a sheet's back always lands on one and fires its `popstate`.
const entries: unknown[] = [null];
const replace = history.replaceState.bind(history);
history.pushState = (state: unknown) => void (entries.push(state), replace(state, ""));
history.replaceState = (state: unknown) => void ((entries[entries.length - 1] = state), replace(state, ""));
history.back = () =>
  void setTimeout(() => {
    if (entries.length < 2) return;
    entries.pop();
    replace(entries.at(-1), "");
    dispatchEvent(new PopStateEvent("popstate", { state: entries.at(-1) }));
  });
// happy-dom has no visual viewport, which the open sheet follows.
Object.defineProperty(globalThis, "visualViewport", { value: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }), configurable: true });

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { askPasskey, holdToken } = await import("@taji/plugin/host");
const { chooseBook, reversePosition } = await import("@taji/plugin/window");
const { queryClient, send } = await import("@taji/plugin/window");
const { default: OrderConfirm } = await import("@taji/kit/trade/Confirm");
const { default: StepUp, stepUp } = await import("../remote/StepUp");
const { TicketBody } = await import("./Ticket");
const { showTab, useTab } = await import("../shell/tab");
const { LinkNow } = await import("@taji/kit/state/link");
const { default: Notices } = await import("../shell/Notices");

const OFF = { state: "off", heard: "2:41 PM", stale: false } as const;
const REFUSED = "Can't reach your device · last heard 2:41 PM. Orders at your broker keep working. Alerts and your agent need your device. Orders are refused, not queued.";

const PAPER = "alpaca_paper_0000000";
const REV = "01a1d1b3-aa55-76d7-a9a4-000000000001";
const PLACE = `/verb/trading/${PAPER}/draft/place`;
const STEP_UP = { status: 401, body: { error: "passkey", reason: "Face ID again to do this" } };
const SENT = { status: 202, body: { node: `trading/${PAPER}`, intent_id: "0199a1b2-0000-7000-8000-000000000001" } };
const ORDERS = `trading/${PAPER}/orders`;
const CANCEL = `/verb/${ORDERS}/${SENT.body.intent_id}/cancel`;
/** The placed order's row, working at 185.00. */
const WORKING = {
  intent_id: SENT.body.intent_id,
  intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "100", entry: { Limit: "185.00" }, tif: "Day" } } },
  state: "Acked",
  line_state: "WORKING",
  limit_now: "185.00",
  stop_now: null,
  price_now: "185.00",
  resting_qty: "100",
};
const LIVE = "alpaca_live_0000009";
const listed = (row: Record<string, unknown>) => ({ rows: [row], rows_total: 1 });

/** The reads the fetch answers, as the kernel would: a buy limit staged on Alpaca paper. */
const READS = (): Record<string, unknown> => ({
  ui: { stage: "paper" },
  link: { accounts: [{ id: PAPER, brokerage: "alpaca", alias: "Alpaca paper ····0000", tail: "0000", live: false, bound: true, state: "bound", classes: ["equity"] }] },
  [`trading/${PAPER}/ticket`]: {
    staged: true,
    rev: REV,
    header: "AAPL · Buy limit",
    class: "Equity",
    prices: { entry: "185.00", pairs: [], next_pair_qty: "100", defaults: null, funds_pct: null },
    order_type: "limit",
    trail: null,
    route: { account: PAPER, alias: PAPER, live: false, rule: "auto", why: "", fee: null },
    stats: [{ label: "Notional", value: "$18,500.00", basis: "" }],
    disposition: { chip: "ADVISORY · CLEAR", tone: "ok", note: "" },
    drops: null,
    notice: null,
    send: "Send — Buy 100 AAPL limit 185.00",
    can_send: true,
  },
  [`trading/${PAPER}/draft`]: { rev: REV, symbol: "AAPL", price: "185.00", spot: "185.22", qty: "100", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" },
});

/** `READS` moved onto a live row the user renamed "Main", the stage live. */
const LIVE_READS = (): Record<string, unknown> => ({
  ...Object.fromEntries(Object.entries(READS()).map(([path, node]) => [path.replace(PAPER, LIVE), node])),
  ui: { stage: "live" },
  link: { accounts: [{ id: LIVE, brokerage: "alpaca", alias: "Main", tail: "0000", live: true, bound: true, state: "bound", classes: ["equity"] }] },
});

let reads: Record<string, unknown> = {};
let posts: { path: string; body: Record<string, unknown>; token: string | null }[] = [];
/** `draft/place`'s and the cancel's answers in turn; past the last, the post waits on `answer`. */
let placed: { status: number; body: unknown }[] = [];
let cancels: { status: number; body: unknown }[] = [];
let answer = (_: Response) => {};

beforeEach(() => {
  reads = READS();
  posts = [];
  placed = [];
  cancels = [];
  showTab("desk");
  entries.splice(0, entries.length, null);
  replace(null, "");
  holdToken("held-token");
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (!init?.method) return path.slice("/read/".length) in reads ? Response.json(reads[path.slice("/read/".length)]) : new Promise<Response>(() => {});
    const body = JSON.parse(String(init.body ?? "{}")) as Record<string, unknown>;
    posts.push({ path, body, token: new Headers(init.headers).get("x-taji-token") });
    if (path === "/verb/remote/challenge") return Response.json({ id: "a1", publicKey: { challenge: "c2", rpId: "taji.tail-test.ts.net", allowCredentials: [] } });
    if (path === "/app/token") return Response.json({ token: "fresh", rp_id: "taji.tail-test.ts.net", user_id: "u1", accepted: ["cred1"], frames: "f".repeat(64) });
    if (path.endsWith("/draft/clear")) {
      reads[`trading/${PAPER}/ticket`] = { staged: false };
      reads[`trading/${PAPER}/draft`] = null;
      return Response.json({});
    }
    const next = path === PLACE ? placed.shift() : path === CANCEL ? cancels.shift() : { status: 200, body: {} };
    return next ? Response.json(next.body, { status: next.status }) : new Promise<Response>((done) => (answer = done));
  }) as typeof fetch;
  (globalThis as { PublicKeyCredential?: unknown }).PublicKeyCredential = { parseRequestOptionsFromJSON: (options: unknown) => options };
  Object.defineProperty(navigator, "credentials", { configurable: true, value: { get: async () => ({ toJSON: () => ({ id: "cred1", type: "public-key", response: {} }) }) } });
  askPasskey(stepUp);
  chooseBook(PAPER, "paper");
});

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  unmount = async () => {};
  // A dropped sheet's entry goes back a task or more later: the next test's sheet must not open while it is still going.
  for (let i = 0; i < 50 && entries.length > 1; i++) await new Promise((wake) => setTimeout(wake, 2));
  document.body.innerHTML = "";
  queryClient.clear();
});

const tick = () => act(() => new Promise<void>((wake) => setTimeout(wake, 0)));
const $ = <T extends HTMLElement = HTMLButtonElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);
const places = () => posts.filter((one) => one.path === PLACE);
const cancelled = () => posts.filter((one) => one.path === CANCEL);
/** The sheet's title words, and the stage tag after them. */
const title = () => document.querySelector(".ks-title > span")?.textContent;
const stage = () => document.querySelector(".ks-title .acct-stage")?.textContent;
/** The commit's label, and the account line under it. */
const label = () => $("tk.review.commit")?.firstElementChild?.textContent;
/** The bar's tab, as the frame's bar reads it. */
function Tab() {
  return <i data-eid="test.tab" data-tab={useTab()} />;
}
const back = async () => {
  await act(async () => history.back());
  await tick();
};

/** The phone's frame as far as the ticket goes: the ticket's sheet over the staged draft, and the step-up. */
async function phone(link: { state: "on" | "off" | "nonet"; heard: string | null; stale: boolean } = { state: "on", heard: null, stale: false }) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [path, node] of Object.entries(reads)) client.setQueryData(["read", path], node);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <LinkNow.Provider value={link}>
          <TicketBody chart={null} sheet />
          <StepUp />
          <Tab />
        </LinkNow.Provider>
      </QueryClientProvider>,
    ),
  );
  unmount = () => act(async () => root.unmount());
  return client;
}

/** The ticket's Review, then the review's commit. */
async function commit() {
  await press($("tk.review")!);
  expect(title()).toBe("Review order");
  expect($("tk.review.summary")?.textContent).toContain("Buy 100 AAPL @ 185.00");
  await press($("tk.review.commit")!);
  await tick();
}

test("Review, then the commit, posts draft/place once on the rev the review showed; the sheet keeps its answer", async () => {
  placed = [SENT];
  await phone();
  await commit();
  expect(places().map((one) => one.body.rev)).toEqual([REV]);
  expect($("tk.answer.state")?.textContent).toBe("Sent");
  expect($("tk.answer")?.textContent).toContain("Buy 100 AAPL @ 185.00");
  expect(document.querySelector("dialog.step-up")).toBeNull();
});

test("the commit while the draft read trails the ticket's rev places nothing: the review showed the old terms", async () => {
  placed = [SENT];
  reads[`trading/${PAPER}/ticket`] = { ...(reads[`trading/${PAPER}/ticket`] as object), rev: "01a1d1b3-aa55-76d7-a9a4-000000000002", send: "Send — Buy 1,000 AAPL limit 185.00" };
  await phone();
  await commit();
  expect(places()).toEqual([]);
});

/** A Modify's draft: it replaces the working order `OLD`, whose row the kernel keeps or hands on, never the minted id the 202 names. */
const OLD = "0199a1b2-0000-7000-8000-0000000000aa";
const MODIFIED = { ...WORKING, intent_id: OLD, limit_now: "186.00", price_now: "186.00", answer: "REPRICED 186.00" };
const UNRESOLVED = "UNRESOLVED · replace PATCH errored: rate limited, retry after 5 s; the next pass resolves it";

async function modify(rows: Record<string, unknown>[]) {
  placed = [SENT];
  reads[`trading/${PAPER}/draft`] = { ...(reads[`trading/${PAPER}/draft`] as object), replaces: OLD };
  reads[ORDERS] = { rows, rows_total: rows.length };
  await phone();
  await press($("tk.review")!);
  await press($("tk.review.commit")!);
  await tick();
}

test("a Modify the venue replaces in place answers with the order it moved, not Sent", async () => {
  await modify([MODIFIED]);
  expect($("tk.answer.state")?.textContent).toBe("REPRICED 186.00");
});

test("a Modify the kernel could not resolve says its words, not the old price's Working", async () => {
  await modify([{ ...MODIFIED, limit_now: null, price_now: "185.00", answer: UNRESOLVED }]);
  expect($("tk.answer.state")?.textContent).toBe(UNRESOLVED);
});

test("a plain place reads its row's state, not its answer", async () => {
  placed = [SENT];
  reads[ORDERS] = listed({ ...WORKING, answer: "PLACED BUY LMT 185.00" });
  await phone();
  await commit();
  expect($("tk.answer.state")?.textContent).toBe("Working");
});

test("a Modify re-placed anew answers with the successor's state", async () => {
  const NEW = "0199a1b2-0000-7000-8000-0000000000bb";
  await modify([{ ...MODIFIED, line_state: null, state: "Canceled", successor: NEW }, { ...WORKING, intent_id: NEW, state: "Filled", line_state: null, avg_fill_price: "186.00", answer: "FILLED 100 at 186.00" }]);
  expect($("tk.answer.state")?.textContent).toBe("FILLED 100 at 186.00");
});

test("the order's result lands in a status region already in the sheet before the commit", async () => {
  placed = [SENT];
  await phone();
  await press($("tk.review")!);
  const region = $("tk.answer.live")!;
  expect(region.getAttribute("role")).toBe("status");
  expect(region.textContent).toBe("");
  await press($("tk.review.commit")!);
  await tick();
  expect($("tk.answer.live")).toBe(region);
  expect(region.textContent).toContain("Sent");
  expect($("tk.answer")!.querySelector('[role="status"]')).toBeNull();
});

test("a second tap while the commit is out posts nothing; the commit reads Sending…", async () => {
  await phone();
  await press($("tk.review")!);
  const button = $("tk.review.commit")!;
  await act(async () => {
    button.click();
    button.click();
  });
  await tick();
  expect(places()).toHaveLength(1);
  expect(label()).toBe("Sending…");
  expect($("tk.review.commit")?.disabled).toBe(true);
  // The send's one-at-a-time guard is the module's: the place answers before the next test.
  await act(async () => answer(Response.json(SENT.body, { status: SENT.status })));
  await tick();
  expect($("tk.answer.state")?.textContent).toBe("Sent");
  expect(places()).toHaveLength(1);
});

test("a 401 passkey raises the step-up over the review; its Continue sends the place once more, on the fresh token", async () => {
  placed = [STEP_UP, SENT];
  await phone();
  await commit();
  const asked = document.querySelector<HTMLDialogElement>("dialog.step-up")!;
  expect(asked.open).toBe(true);
  // The review stays open under it, held.
  expect(document.querySelector<HTMLDialogElement>("dialog.ksheet")!.open).toBe(true);
  expect(label()).toBe("Sending…");
  await press($("phone.step-up.go")!);
  for (let i = 0; i < 5 && !$("tk.answer.state"); i++) await tick();
  expect(places().map((one) => one.token)).toEqual(["held-token", "fresh"]);
  expect($("tk.answer.state")?.textContent).toBe("Sent");
});

test("inside the five minutes the kernel places on the first post: no step-up rises", async () => {
  placed = [SENT];
  await phone();
  await commit();
  expect(document.querySelector("dialog.step-up")).toBeNull();
  expect(places()).toHaveLength(1);
});

test("Back off the step-up returns to the review, nothing sent; Back off the review closes the sheet and clears the draft", async () => {
  placed = [STEP_UP];
  await phone();
  await commit();
  expect(history.state).toEqual({ sheet: 1, stepUp: true });
  await back();
  expect(document.querySelector("dialog.step-up")).toBeNull();
  const sheet = document.querySelector<HTMLDialogElement>("dialog.ksheet")!;
  expect(sheet.open).toBe(true);
  expect(title()).toBe("Review order");
  expect($("tk.said")?.textContent).toBe("Face ID again to do this");
  expect($("tk.review.commit")?.disabled).toBe(false);
  expect(places()).toHaveLength(1);

  await back();
  for (let i = 0; i < 5 && sheet.open; i++) await tick();
  expect(posts.some((one) => one.path === `/verb/trading/${PAPER}/draft/clear`)).toBe(true);
  expect(sheet.open).toBe(false);
});

test("on the phone the reverse's confirm is the sheet's review: its commit posts the reverse with the net it showed", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <OrderConfirm open onClose={() => {}} onConfirm={async () => void (await send(reversePosition(PAPER, "AAPL", false, "100")))} title="Reverse position" eid="cf" keep="Cancel" act="Reverse position" tone="danger">
        AAPL · Long 100 @ 182.10
      </OrderConfirm>,
    ),
  );
  unmount = () => act(async () => root.unmount());
  const dialog = document.querySelector<HTMLDialogElement>("dialog.ksheet")!;
  expect(dialog.open).toBe(true);
  expect(dialog.querySelector(".ks-title")?.textContent).toBe("Reverse position");
  expect($("cf.confirm")?.hasAttribute("data-commit")).toBe(true);
  await press($("cf.confirm")!);
  await tick();
  const reversed = posts.filter((one) => one.path === `/verb/trading/${PAPER}/positions/AAPL/reverse`);
  expect(reversed).toHaveLength(1);
  expect(reversed[0]!.body.expect).toBe("100");
});

test("with the link down the review's commit is refused over the link's line, and a tap posts nothing", async () => {
  placed = [SENT];
  await phone(OFF);
  await press($("tk.review")!);
  const commit = $("tk.review.commit")!;
  expect(commit.disabled).toBe(true);
  const line = document.getElementById(commit.getAttribute("aria-describedby")!)!;
  expect(line.dataset.eid).toBe("ph.refusal");
  expect(line.textContent).toBe(REFUSED);
  await act(async () => commit.click());
  await tick();
  expect(places()).toHaveLength(0);
});

test("with the socket open but silent for 15 s the review's commit is refused over the stale line, and a tap posts nothing", async () => {
  placed = [SENT];
  await phone({ state: "on", heard: "2:41 PM", stale: true });
  await press($("tk.review")!);
  const commit = $("tk.review.commit")!;
  expect(commit.disabled).toBe(true);
  expect(document.getElementById(commit.getAttribute("aria-describedby")!)!.textContent).toBe(
    "Your device has not been heard from since 2:41 PM. Orders are refused, not queued.",
  );
  await act(async () => commit.click());
  await tick();
  expect(places()).toHaveLength(0);
});

test("with the link down the kit OrderConfirm in the sheet is refused over the link's line, and a tap posts nothing", async () => {
  let confirmed = 0;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <LinkNow.Provider value={OFF}>
        <OrderConfirm open onClose={() => {}} onConfirm={() => void confirmed++} title="Reverse position" eid="cf" keep="Cancel" act="Reverse position" tone="danger">
          AAPL · Long 100 @ 182.10
        </OrderConfirm>
      </LinkNow.Provider>,
    ),
  );
  unmount = () => act(async () => root.unmount());
  const commit = $("cf.confirm")!;
  expect(commit.disabled).toBe(true);
  expect(document.getElementById(commit.getAttribute("aria-describedby")!)?.textContent).toBe(REFUSED);
  await act(async () => commit.click());
  expect(confirmed).toBe(0);
  expect(posts).toHaveLength(0);
});

test("the answer's Cancel order asks in the same sheet; its commit posts the cancel once, a second tap nothing; the sheet keeps the row's new state", async () => {
  placed = [SENT];
  reads[ORDERS] = listed(WORKING);
  const client = await phone();
  await commit();
  expect($("tk.answer.state")?.textContent).toBe("Working");
  expect($("tk.answer.positions")).not.toBeNull();
  await press($("tk.answer.cancel")!);
  expect(title()).toBe("Cancel order");
  expect($("tk.cancel")?.textContent).toContain("AAPL / Buy Limit 100 @ 185.00");
  const confirm = $("tk.cancel.confirm")!;
  expect(confirm.hasAttribute("data-commit")).toBe(true);
  expect(confirm.textContent).toBe("Cancel order");
  await act(async () => {
    confirm.click();
    confirm.click();
  });
  await tick();
  expect(cancelled()).toHaveLength(1);
  expect($("tk.cancel.confirm")?.textContent).toBe("Sending…");
  expect($("tk.cancel.confirm")?.disabled).toBe(true);
  await act(async () => answer(Response.json({}, { status: 200 })));
  await tick();
  expect(title()).toBe("Order");
  expect($("tk.answer.cancel")).toBeNull();
  reads[ORDERS] = listed({ ...WORKING, line_state: null, state: "Cancelled" });
  await act(async () => client.setQueryData(["read", ORDERS], reads[ORDERS]));
  await tick();
  expect($("tk.answer.state")?.textContent).toBe("Cancelled");
  expect(cancelled()).toHaveLength(1);
});

test("a refused cancel says the kernel's words in the answer, Cancel order still offered", async () => {
  placed = [SENT];
  cancels = [{ status: 409, body: { error: "not_cancelable", reason: "the order already filled" } }];
  reads[ORDERS] = listed(WORKING);
  await phone();
  await commit();
  await press($("tk.answer.cancel")!);
  await press($("tk.cancel.confirm")!);
  await tick();
  expect($("tk.answer.said")?.textContent).toBe("The order already filled");
  expect($("tk.answer.cancel")).not.toBeNull();
});

test("Keep order returns to the answer, nothing posted", async () => {
  placed = [SENT];
  reads[ORDERS] = listed(WORKING);
  await phone();
  await commit();
  await press($("tk.answer.cancel")!);
  await press($("tk.cancel.keep")!);
  expect(title()).toBe("Order");
  expect($("tk.answer.state")?.textContent).toBe("Working");
  expect(cancelled()).toHaveLength(0);
});

test("View positions closes the sheet and the bar shows Positions", async () => {
  placed = [SENT];
  reads[ORDERS] = listed(WORKING);
  await phone();
  await commit();
  const sheet = document.querySelector<HTMLDialogElement>("dialog.ksheet")!;
  expect($<HTMLElement>("test.tab")?.dataset.tab).toBe("desk");
  await press($("tk.answer.positions")!);
  for (let i = 0; i < 5 && sheet.open; i++) await tick();
  expect(sheet.open).toBe(false);
  expect($<HTMLElement>("test.tab")?.dataset.tab).toBe("positions");
});

test("a filled order's answer offers no Cancel order", async () => {
  placed = [SENT];
  reads[ORDERS] = listed({ ...WORKING, line_state: null, state: "Filled", filled_qty: "100", avg_fill_price: "185.00" });
  await phone();
  await commit();
  expect($("tk.answer.state")?.textContent).toBe("Filled · 100 at 185.00");
  expect($("tk.answer.cancel")).toBeNull();
  expect($("tk.answer.positions")).not.toBeNull();
});

test("a live row renamed Main says Live after the ticket's, the review's and the answer's titles, and on the commit's account line", async () => {
  reads = LIVE_READS();
  chooseBook(LIVE, "live");
  await phone();
  expect(title()).toBe("Buy AAPL");
  expect(stage()).toBe("Live");
  expect(document.querySelector(".ks-title .acct-stage.live")).not.toBeNull();
  await press($("tk.review")!);
  expect(title()).toBe("Review order");
  expect(stage()).toBe("Live");
  expect($("tk.review.commit.account")?.textContent).toBe("Main Live ····0000");
  await press($("tk.review.commit")!);
  await tick();
  expect(posts.filter((one) => one.path === `/verb/trading/${LIVE}/draft/place`)).toHaveLength(1);
  expect(title()).toBe("Order");
  expect(stage()).toBe("Live");
});

test("a paper row says Paper after the review's and the answer's titles, and on the commit's account line once", async () => {
  placed = [SENT];
  await phone();
  await press($("tk.review")!);
  expect(stage()).toBe("Paper");
  expect(document.querySelector(".ks-title .acct-stage.live")).toBeNull();
  expect($("tk.review.commit.account")?.textContent).toBe("Alpaca Paper ····0000");
  await press($("tk.review.commit")!);
  await tick();
  expect(title()).toBe("Order");
  expect(stage()).toBe("Paper");
});

test("a place refused after Back shut its sheet and the ticket left is a toast that stays, the draft cleared", async () => {
  const stack = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => stack.render(<QueryClientProvider client={queryClient}><Notices>{null}</Notices></QueryClientProvider>));
  try {
    await phone();
    await press($("tk.review")!);
    await press($("tk.review.commit")!);
    await tick();
    expect(label()).toBe("Sending…");
    await back();
    await unmount();
    unmount = async () => {};
    await act(async () => answer(Response.json({ error: "rejected", reason: "insufficient buying power" }, { status: 403 })));
    await tick();
    const toast = document.querySelector(".toast");
    expect(toast?.textContent).toContain("Buy 100 AAPL @ 185.00");
    expect(toast?.textContent).toContain("Insufficient buying power");
    expect(posts.some((one) => one.path === `/verb/trading/${PAPER}/draft/clear`)).toBe(true);
  } finally {
    await act(async () => stack.unmount());
  }
});
