// The approvals column in a DOM over a fake kernel that answers `read/approvals`, `read/link` and each verb as the test
// sets: pending rows alone, a post per press, a refusal's words on the card, a live account's badge.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Approvals, tileOf } = await import("./Approvals");
const { publishGates } = await import("../agent/place");
const { LinkNow } = await import("@taji/kit/state/link");

const LIVE = "acme_live_0000";
const PAPER = "acme_paper_xxxx";
const LINK = {
  accounts: [
    { id: LIVE, brokerage: "acme", alias: "Acme live", tail: "0000", live: true, approvals: true },
    { id: PAPER, brokerage: "acme", alias: "Acme paper", tail: "xxxx", live: false },
  ],
  venues: {},
};
const row = (id: string, account: string, state = "pending") => ({
  id,
  route: account === LIVE ? "trading/orders/equity/place" : `trading/${account}/plans/arm`,
  body: account === LIVE ? { account, symbol: "AAPL", side: "buy", qty: "1" } : { symbol: "AAPL", plan_rev: 3 },
  account,
  summary: `${id} on ${account}`,
  preview: account === LIVE ? { venue: null, fill: { model: "last", verdict: "fills", price: "185.10", bar_utc: "" }, net: null, natural: null, payoff: null, contract: null, warnings: [] } : null,
  state,
  parked_at: Math.floor(Date.now() / 1000) - 2 * 60,
  expires_at: Math.floor(Date.now() / 1000) + 58 * 60,
  by: null,
  result: null,
  agent: { session: "s1", agent: "claude", name: "Claude Code" },
  why: account === LIVE ? "Approvals are on for this live account." : "Approvals are on for this account.",
});

let approvals: unknown[] = [];
let posts: string[] = [];
let answer: (init?: RequestInit) => Promise<Response> = async () => Response.json({ status: 200 });

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  posts = [];
  queryClient.clear();
  document.body.innerHTML = "";
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (path === "/read/approvals") return Response.json(approvals);
    if (path === "/read/link") return Response.json(LINK);
    posts.push(path);
    return answer(init);
  }) as typeof fetch;
});
afterEach(async () => {
  publishGates(null);
  await act(async () => root?.unmount());
  root = null;
});

async function open(answerMs?: number, link: { state: "on" | "off"; heard: string | null; stale: boolean } = { state: "on", heard: null, stale: false }) {
  await act(async () => root?.unmount());
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      <QueryClientProvider client={queryClient}>
        <LinkNow.Provider value={link}>
          <Approvals answerMs={answerMs} />
        </LinkNow.Provider>
      </QueryClientProvider>,
    ),
  );
  await act(() => new Promise<void>((wake) => setTimeout(wake, 20)));
}
const cards = () => [...document.querySelectorAll('[data-eid="approvals.card"]')];
const card = (id: string) => document.querySelector(`[data-eid="approvals.card"][data-id="${id}"]`)!;
const press = (id: string, eid: string) => act(async () => (card(id).querySelector(`[data-eid="${eid}"]`) as HTMLElement).click());

test("only pending rows show, oldest first, under the count", async () => {
  approvals = [row("a", LIVE), row("b", PAPER, "done"), row("c", PAPER)];
  await open();
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["a", "c"]);
  expect(document.querySelector(".apv-head")?.textContent).toBe("Agent · 2 requests awaiting approval");
  expect(card("a").textContent).toContain("would fill at 185.10");
  expect(card("a").textContent).toContain("58 min left");
  expect(card("c").textContent).toContain("routetrading/acme_paper_xxxx/plans/arm");
  expect(card("c").textContent).toContain("plan_rev3");
});

test("a card's preview is headed by its age: minutes since it parked, 'just now' under a minute", async () => {
  const at = Math.floor(Date.now() / 1000);
  approvals = [{ ...row("a", LIVE), parked_at: at - 42 * 60 }, { ...row("b", LIVE), parked_at: at - 20 }];
  await open();
  expect(card("a").querySelector(".apv-lines span")?.textContent).toBe("Estimated 42 min ago");
  expect(card("b").querySelector(".apv-lines span")?.textContent).toBe("Estimated just now");
});

test("one pending says one request, whatever it holds", async () => {
  approvals = [{ ...row("a", PAPER), route: "link/venue/link", account: null }];
  await open();
  expect(document.querySelector(".apv-head")?.textContent).toBe("Agent · 1 request awaiting approval");
});

test("a pending row past its life shows no card: the kernel settles it on its next read", async () => {
  approvals = [{ ...row("a", LIVE), expires_at: Math.floor(Date.now() / 1000) - 1 }, row("c", PAPER)];
  await open();
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["c"]);
});

test("a card leaves when its own expiry passes, not at the next minute's tick", async () => {
  approvals = [{ ...row("a", LIVE), expires_at: Math.floor(Date.now() / 1000) + 1 }, row("c", PAPER)];
  await open();
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["a", "c"]);
  await act(() => new Promise<void>((wake) => setTimeout(wake, 1300)));
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["c"]);
});

test("Approve pressed twice posts once: both buttons wait for the kernel's answer", async () => {
  approvals = [row("a", LIVE)];
  let land = () => {};
  answer = () => new Promise((done) => (land = () => done(Response.json({ status: 200 }))));
  await open();
  await press("a", "approvals.approve");
  await press("a", "approvals.approve");
  expect(posts).toEqual(["/verb/approvals/a/approve"]);
  expect(card("a").querySelector('[data-eid="approvals.decline"]')?.hasAttribute("disabled")).toBe(true);
  await act(async () => land());
  await act(() => new Promise<void>((wake) => setTimeout(wake, 0)));
  expect(card("a").querySelector('[data-eid="approvals.approve"]')?.hasAttribute("disabled")).toBe(false);
});

test("two clicks inside one render post once", async () => {
  approvals = [row("a", LIVE)];
  answer = () => new Promise(() => {});
  await open();
  await act(async () => {
    const approve = card("a").querySelector<HTMLElement>('[data-eid="approvals.approve"]')!;
    approve.click();
    approve.click();
  });
  expect(posts).toEqual(["/verb/approvals/a/approve"]);
});

test("with the link down the column's Approve is refused over the link's line, and a tap posts nothing; Decline still posts", async () => {
  approvals = [row("a", LIVE)];
  await open(undefined, { state: "off", heard: "2:41 PM", stale: false });
  const approve = card("a").querySelector<HTMLButtonElement>('[data-eid="approvals.approve"]')!;
  expect(approve.disabled).toBe(true);
  expect(document.getElementById(approve.getAttribute("aria-describedby")!)?.textContent).toContain("Can't reach your device · last heard 2:41 PM");
  await press("a", "approvals.approve");
  expect(posts).toEqual([]);
  await press("a", "approvals.decline");
  expect(posts).toEqual(["/verb/approvals/a/decline"]);
});

test("a 409 shows the kernel's reason on the card, which stays", async () => {
  approvals = [row("a", LIVE)];
  answer = async () => Response.json({ error: "state", reason: "approval a is declined", state: "declined" }, { status: 409 });
  await open();
  await press("a", "approvals.decline");
  expect(posts).toEqual(["/verb/approvals/a/decline"]);
  expect(card("a").querySelector(".apv-said")?.textContent).toBe("Approval a is declined");
});

test("an Approve with no answer says its status is unknown once the budget is out, and the card's buttons work again", async () => {
  approvals = [row("a", LIVE)];
  answer = (init) => new Promise((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason)));
  await open(20);
  await press("a", "approvals.approve");
  await act(() => new Promise<void>((wake) => setTimeout(wake, 60)));
  expect(posts).toEqual(["/verb/approvals/a/approve"]);
  expect(card("a").querySelector('[data-eid="approvals.refused"]')?.textContent).toBe("Approval status unknown. Check Positions.");
  expect(card("a").querySelector('[data-eid="approvals.approve"]')?.hasAttribute("disabled")).toBe(false);
});

test("with none pending nothing renders", async () => {
  approvals = [row("b", PAPER, "done")];
  await open();
  expect(document.body.textContent).toBe("");
  approvals = [];
  queryClient.clear();
  await open();
  expect(document.querySelector('[data-eid="approvals"]')).toBeNull();
});

test("a live account's card carries the badge and a paper one's does not", async () => {
  approvals = [row("a", LIVE), row("c", PAPER)];
  await open();
  expect(card("a").querySelector(".acct-stage.live")?.textContent).toBe("Live");
  expect(card("a").textContent).toContain("Acme live");
  expect(card("c").querySelector(".acct-stage")).toBeNull();
  expect(card("c").textContent).toContain("Acme paper");
});

test("each card is a region named by its act, the account face naming the account", async () => {
  approvals = [row("a", LIVE)];
  await open();
  const region = card("a");
  expect(region.getAttribute("role")).toBe("region");
  expect(document.getElementById(region.getAttribute("aria-labelledby") ?? "")?.textContent).toBe("a");
});

test("an arrival is said once, never again on a reread; a second arrival is said once more", async () => {
  approvals = [row("a", LIVE)];
  await open();
  const said = document.querySelector('[data-eid="approvals.said"]')!;
  expect(said.getAttribute("role")).toBe("status");
  let lines = 0;
  new MutationObserver((records) => (lines += records.reduce((n, one) => n + one.addedNodes.length, 0))).observe(said, { childList: true });
  expect(said.textContent).toBe("Awaiting approval: a on acme_live_0000");
  await act(async () => void (await queryClient.invalidateQueries()));
  await act(() => new Promise<void>((wake) => setTimeout(wake, 20)));
  expect(lines).toBe(0);
  approvals = [row("a", LIVE), row("c", PAPER)];
  await act(async () => void (await queryClient.invalidateQueries()));
  await act(() => new Promise<void>((wake) => setTimeout(wake, 20)));
  expect(lines).toBe(1);
  expect(said.textContent).toBe("Awaiting approval: c on acme_paper_xxxx");
});

test("an arrival leaves focus where the user was typing", async () => {
  approvals = [];
  const field = document.body.appendChild(document.createElement("input"));
  field.focus();
  await open();
  approvals = [row("a", LIVE)];
  await act(async () => void (await queryClient.invalidateQueries()));
  await act(() => new Promise<void>((wake) => setTimeout(wake, 20)));
  expect(cards()).toHaveLength(1);
  expect(document.activeElement).toBe(field);
});

test("Tab reaches the card's real Decline and Approve buttons in the order drawn", async () => {
  approvals = [row("a", LIVE)];
  await open();
  const tabbable = [...card("a").querySelectorAll<HTMLElement>("button, [tabindex]")].filter((one) => one.tabIndex >= 0 && !one.hasAttribute("disabled"));
  expect(tabbable.map((one) => [one.tagName, one.getAttribute("data-eid")])).toEqual([
    ["BUTTON", "approvals.decline"],
    ["BUTTON", "approvals.approve"],
  ]);
});

test("a refusal is said in the card's status line", async () => {
  approvals = [row("a", LIVE)];
  answer = async () => Response.json({ error: "state", reason: "approval a is declined", state: "declined" }, { status: 409 });
  await open();
  await press("a", "approvals.approve");
  const line = card("a").querySelector('[data-eid="approvals.refused"]')!;
  expect(line.getAttribute("role")).toBe("status");
  expect(line.textContent).toBe("Approval a is declined");
});

test("a card wears the chat that parked it, mark and name, and the kernel's words on why the act is the user's", async () => {
  approvals = [row("a", LIVE), { ...row("c", PAPER), route: "link/venue/link", account: null, agent: null, why: "Links and their settings are yours to approve." }];
  await open();
  const who = (id: string) => card(id).querySelector(".apv-who")!;
  expect(who("a").textContent).toBe("Claude Code");
  expect(who("a").querySelector("img")).not.toBeNull();
  expect(card("a").getAttribute("data-session")).toBe("s1");
  expect(card("a").querySelector(".apv-why")!.textContent).toBe("Approvals are on for this live account.");
  expect(who("c").textContent).toBe("Your agent");
  expect(who("c").querySelector("img")).toBeNull();
  expect(card("c").querySelector(".apv-why")!.textContent).toBe("Links and their settings are yours to approve.");
});

test("Review lands on the chat's tile: a region focused without a tab stop", async () => {
  approvals = [row("a", LIVE)];
  await open();
  tileOf("s1")!.focus();
  expect(document.activeElement).toBe(card("a"));
  expect(card("a").getAttribute("tabindex")).toBe("-1");
  expect(tileOf("s2")).toBeNull();
});

test("docked in the conversation's gates and back under the canvas, with no second arrival said, and Review lands in both", async () => {
  approvals = [row("a", LIVE)];
  const dock = document.body.appendChild(document.createElement("div"));
  await open();
  const said = document.querySelector('[data-eid="approvals.said"]')!;
  let lines = 0;
  new MutationObserver((records) => (lines += records.reduce((n, one) => n + one.addedNodes.length, 0))).observe(said, { childList: true });
  const column = () => document.querySelectorAll('[data-eid="approvals"]');
  expect(column()).toHaveLength(1);
  expect(dock.contains(column()[0]!)).toBe(false);

  await act(async () => publishGates(dock));
  expect(column()).toHaveLength(1);
  expect(dock.contains(column()[0]!)).toBe(true);
  tileOf("s1")!.focus();
  expect(document.activeElement).toBe(card("a"));

  await act(async () => publishGates(null));
  expect(column()).toHaveLength(1);
  expect(dock.contains(column()[0]!)).toBe(false);
  tileOf("s1")!.focus();
  expect(document.activeElement).toBe(card("a"));
  expect(lines).toBe(0);
  expect(said.textContent).toBe("Awaiting approval: a on acme_live_0000");
});
