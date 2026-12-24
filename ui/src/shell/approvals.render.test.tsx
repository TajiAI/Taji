// The approvals column in a DOM over a fake kernel that answers `read/approvals`, `read/link` and each verb as the test
// sets: pending rows alone, one open and the rest folded, a post per press and none for a press on what has just moved, a
// refusal's words on the card, the stage's tag, a line per Desk custom the agent read, the item's price now, the end of a
// card on screen and where the focus goes.
import { answered, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, setSystemTime, spyOn, test } from "bun:test";

registerDom("http://localhost/app/");
// The card's clock, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
const { dayQuotesArrow, live: socket, sent } = await import("@taji/plugin/test");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { bindShell } = await import("@taji/plugin/host");
const { default: Approvals, tileOf } = await import("./Approvals");
const { publishGates } = await import("../agent/place");
const { LinkNow } = await import("@taji/kit/state/link");

// The clock stands at a whole second, so an age, a minutes-left and an expiry are the test's to set.
const NOW = 1_800_000_000;
const LIVE = "acme_live_0000";
const PAPER = "acme_paper_xxxx";
const LINK = {
  accounts: [
    { id: LIVE, brokerage: "acme", alias: "Acme live", tail: "0000", live: true, approvals: true },
    { id: PAPER, brokerage: "acme", alias: "Acme paper", tail: "xxxx", live: false },
  ],
  venues: {},
};
const MISSED = "Regular hours ended before this was approved; nothing was sent";
const row = (id: string, account: string, state = "pending") => ({
  id,
  route: account === LIVE ? "trading/orders/equity/place" : `trading/${account}/plans/arm`,
  body: account === LIVE ? { account, symbol: "AAPL", side: "buy", qty: "1" } : { symbol: "AAPL", plan_rev: 3 },
  account,
  act: id,
  summary: `${id} on ${account}`,
  preview: account === LIVE ? { venue: null, fill: { model: "last", verdict: "fills", price: "185.10", bar_utc: NOW }, net: null, natural: null, payoff: null, contract: null, warnings: [] } : null,
  state,
  parked_at: NOW - 2 * 60,
  expires_at: NOW + 58 * 60,
  missed: MISSED,
  editable: false,
  by: null,
  result: null,
  agent: { session: "s1", agent: "claude", name: "Claude Code" },
  client: null as unknown,
  pane: null,
  item: null as string | null,
  stakes: {
    verb: account === LIVE ? "Place order" : "Arm plan",
    sentence: account === LIVE ? `Buy 1 AAPL at market · about $185.10 · ${id}` : `Arm the AAPL plan · ${id}`,
    side: account === LIVE ? "live" : "paper",
    standing: false,
    notional: null,
    buying_power_pct: null,
    stops: [],
    risk: null,
    fee: null,
    rationale: null,
    details: [],
  },
  why: account === LIVE ? "Approvals are on for this live account." : "Approvals are on for this account.",
  origin: [] as unknown[],
});
const sourced = (name: string, text: string, tested: boolean) => ({
  origin: "yours",
  name,
  badge: { tested, text, study: tested ? "s1" : null, at_utc: tested ? 1_700_000_000 : null },
  lead: `Read ${name}, written on this desk: `,
  said: `Read ${name}, written on this desk: ${text}`,
});

let approvals: unknown[] = [];
/** `trading/<LIVE>/draft`, the rev of the draft its ticket holds. */
let draft: { rev: string } | null = null;
let posts: string[] = [];
let answer: (init?: RequestInit) => Promise<Response> = async () => Response.json({ status: 200 });

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  setSystemTime(new Date(NOW * 1000));
  posts = [];
  draft = null;
  queryClient.clear();
  document.body.innerHTML = "";
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (path === "/read/approvals") return Response.json(approvals);
    if (path === "/read/link") return Response.json(LINK);
    if (path === "/read/ui") return Response.json({ stage: "paper" });
    if (path === `/read/trading/${LIVE}/draft`) return Response.json(draft);
    posts.push(path);
    return answer(init);
  }) as typeof fetch;
});
afterEach(async () => {
  publishGates(null);
  await act(async () => root?.unmount());
  root = null;
  jest.useRealTimers();
  setSystemTime();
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
  await answered(queryClient);
  clock += 500;
}
/** `open` with the timers held, on the approvals as already read. */
async function openHeld(rows: unknown[]) {
  approvals = rows;
  jest.useFakeTimers({ now: NOW * 1000, doNotFake: ["performance"] });
  queryClient.setQueryData(["read", "approvals"], approvals);
  await act(async () => {
    root = createRoot(document.body.appendChild(document.createElement("div")));
    root.render(
      <QueryClientProvider client={queryClient}>
        <Approvals />
      </QueryClientProvider>,
    );
  });
  clock += 500;
}
test("an approval's life is told on the kernel's clock: on a phone two hours fast its card still shows, its minutes left right", async () => {
  approvals = [row("a1", LIVE)];
  const { read } = await import("@taji/plugin");
  const told = async (at: number) => {
    const serve = globalThis.fetch;
    globalThis.fetch = (async () => Response.json({}, { headers: { date: new Date(at * 1000).toUTCString() } })) as unknown as typeof fetch;
    await read("ui/settings");
    globalThis.fetch = serve;
  };
  setSystemTime(new Date((NOW + 2 * 3600) * 1000));
  await told(NOW);
  await open();
  expect(cards()).toHaveLength(1);
  expect(card("a1").textContent).toContain("58 min");
  setSystemTime(new Date(NOW * 1000));
  await told(NOW);
});

/** The open card and each folded row, in the column's order. */
const cards = () => [...document.querySelectorAll('[data-eid="approvals.card"],[data-eid="approvals.fold"]')];
const fold = (id: string) => document.querySelector<HTMLElement>(`[data-eid="approvals.fold"][data-id="${id}"]`)!;
const unfold = async (id: string) => {
  await act(async () => fold(id).click());
  clock += 500;
};
/** The kernel's next read of `read/approvals`. */
const reread = async (next: unknown[]) => {
  approvals = next;
  await act(async () => void (await queryClient.invalidateQueries()));
  await answered(queryClient);
};
/** Each approval on screen: open as `[id]`, folded as `id`. */
const drawn = () => cards().map((one) => (one.getAttribute("data-eid") === "approvals.card" ? `[${one.getAttribute("data-id")}]` : one.getAttribute("data-id")));
const card = (id: string) => document.querySelector(`[data-eid="approvals.card"][data-id="${id}"]`)!;
const press = (id: string, eid: string) => act(async () => (card(id).querySelector(`[data-eid="${eid}"]`) as HTMLElement).click());

test("only pending rows show, oldest first, under the count", async () => {
  approvals = [row("a", LIVE), row("b", PAPER, "done"), row("c", PAPER)];
  await open();
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["a", "c"]);
  expect(document.querySelector(".apv-head")?.textContent).toBe("2 requests awaiting approval");
  expect(card("a").textContent).toContain("would fill at 185.10");
  expect(card("a").textContent).toContain("58 min left");
  expect(document.body.textContent).not.toContain("trading/");
  expect(document.body.textContent).not.toContain("plan_rev");
});

test("two pending draw one open card, the oldest, and one folded row: its tag, its agent, its minutes left and its sentence, the whole on its tip", async () => {
  approvals = [row("a", LIVE), row("c", PAPER)];
  await open();
  expect(document.querySelectorAll('[data-eid="approvals.card"]')).toHaveLength(1);
  expect(card("a")).not.toBeNull();
  const folded = fold("c");
  expect(folded.tagName).toBe("BUTTON");
  expect(folded.getAttribute("aria-expanded")).toBe("false");
  expect(folded.textContent).toBe("PaperClaude Code58 min leftArm the AAPL plan · c");
  expect(folded.getAttribute("data-tip")).toBe("Arm the AAPL plan · c");
});

test("pressing a folded row opens its card and folds the one that was open", async () => {
  approvals = [row("a", LIVE), row("c", PAPER)];
  await open();
  await unfold("c");
  expect(cards().map((one) => [one.getAttribute("data-eid"), one.getAttribute("data-id")])).toEqual([
    ["approvals.fold", "a"],
    ["approvals.card", "c"],
  ]);
});

test("Review opens a folded chat's card and lands on it", async () => {
  approvals = [row("a", LIVE), { ...row("c", PAPER), agent: { session: "s2", agent: "codex", name: "Codex" } }];
  await open();
  const tile = await act(async () => tileOf("s2"));
  expect(tile).toBe(card("c") as HTMLElement);
  tile!.focus();
  expect(document.activeElement).toBe(card("c"));
  expect(fold("a")).not.toBeNull();
});

test("five pending draw the open card, three folded rows and +1 more, which unfolds the rest", async () => {
  approvals = ["a", "b", "c", "d", "e"].map((id) => row(id, PAPER));
  await open();
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["a", "b", "c", "d"]);
  const more = document.querySelector<HTMLElement>('[data-eid="approvals.more"]')!;
  expect(more.textContent).toBe("+1 more");
  await act(async () => more.click());
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["a", "b", "c", "d", "e"]);
  expect(document.querySelector('[data-eid="approvals.more"]')).toBeNull();
});

test("four pending fold all three, with no more row", async () => {
  approvals = ["a", "b", "c", "d"].map((id) => row(id, PAPER));
  await open();
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["a", "b", "c", "d"]);
  expect(document.querySelector('[data-eid="approvals.more"]')).toBeNull();
});

test("the open card's foot, with both buttons, is outside its scrolling middle", async () => {
  approvals = [row("a", LIVE)];
  await open();
  const foot = card("a").querySelector(".ask-foot")!;
  expect(foot.closest(".ask-body")).toBeNull();
  expect(card("a").querySelector(".ask-body .ask-foot")).toBeNull();
  expect(foot.querySelector('[data-eid="approvals.approve"]')?.textContent).toBe("Place order");
  expect(foot.querySelector('[data-eid="approvals.decline"]')?.textContent).toBe("Decline");
});

test("a card draws the kernel's verb and sentence, never its act's words, and the account once", async () => {
  approvals = [{ ...row("a", LIVE), act: "cancel_all: withdraws 1 order placed outside Taji (i1)" }];
  await open();
  expect(card("a").querySelector(".ask-verb")?.textContent).toBe("Place order");
  expect(card("a").querySelector(".ask-sentence")?.textContent).toBe("Buy 1 AAPL at market · about $185.10 · a");
  expect(card("a").textContent).not.toContain("cancel_all");
  expect(card("a").textContent?.split("Acme live").length).toBe(2);
});

test("a card lists one line per Desk custom the agent read, under its why, each the served lead then the badge cut to its tip", async () => {
  const tested = "tested on 6 names, crosses above 0: Long the cross: 54% up over 5 days, 88 events";
  approvals = [{ ...row("a", LIVE), origin: [sourced("tilt_20@2", "untested", false), sourced("gap_fill@1", tested, true)] }];
  await open();
  const lines = [...card("a").querySelectorAll('[data-eid="approvals.origin"]')];
  expect(lines.map((line) => line.textContent)).toEqual(["Read tilt_20@2, written on this desk: untested", `Read gap_fill@1, written on this desk: ${tested}`]);
  expect(lines[0]!.previousElementSibling?.className).toBe("ask-why");
  expect(lines.map((line) => line.querySelector(".badge")?.getAttribute("data-tip"))).toEqual(["untested", tested]);
});

test("an origin line draws the served lead, whatever form the kernel's said takes", async () => {
  approvals = [{ ...row("a", LIVE), origin: [{ ...sourced("tilt_20@2", "untested", false), lead: "From this desk, tilt_20@2: ", said: "tilt_20@2 from this desk, untested" }] }];
  await open();
  expect(card("a").querySelector('[data-eid="approvals.origin"]')?.textContent).toBe("From this desk, tilt_20@2: untested");
});

test("an origin line of a written plugin, which carries no badge, draws the kernel's said whole: its version and the hosts it reaches", async () => {
  const lead = (name: string) => `Read ${name}, written on this machine: `;
  const reach = "Reaches a.example.com, b.example.com. New in mine@2: b.example.com.";
  const written = (name: string, reach: string | null, said: string) => ({ origin: "yours", name, badge: null, lead: lead(name), said, reach });
  approvals = [
    {
      ...row("a", LIVE),
      origin: [
        written("mine@2", reach, `${lead("mine@2")}Reaches a.example.com, b.example.com. New in mine@2: b.example.com`),
        written("calc@1", null, "Read calc@1, written on this machine"),
      ],
    },
  ];
  await open();
  const lines = [...card("a").querySelectorAll('[data-eid="approvals.origin"]')];
  expect(lines.map((line) => line.textContent)).toEqual([
    "Read mine@2, written on this machine: Reaches a.example.com, b.example.com. New in mine@2: b.example.com",
    "Read calc@1, written on this machine",
  ]);
  expect(card("a").querySelector(".badge")).toBeNull();
});

test("a card whose agent read no Desk custom draws no origin line", async () => {
  approvals = [row("a", LIVE)];
  await open();
  expect(card("a").querySelector('[data-eid="approvals.origin"]')).toBeNull();
  expect(card("a").querySelector(".badge")).toBeNull();
});

test("a card's preview is headed by its age, and says where the order would fill for its first five minutes alone", async () => {
  approvals = [row("a", LIVE), row("b", LIVE), row("c", LIVE), row("d", LIVE)].map((one, i) => ({ ...one, parked_at: NOW - [42 * 60, 300, 299, 20][i]! }));
  await open();
  const said = (id: string) => [...card(id).querySelectorAll(".apv-lines span")].map((one) => one.textContent);
  expect(said("a")).toEqual(["Estimated 42 min ago"]);
  await unfold("b");
  expect(said("b")).toEqual(["Estimated 5 min ago"]);
  await unfold("c");
  expect(said("c")).toEqual(["Estimated 4 min ago", "would fill at 185.10"]);
  await unfold("d");
  expect(said("d")).toEqual(["Estimated just now", "would fill at 185.10"]);
});

test("the card's fill line goes as its estimate turns five minutes old, not at the next minute's tick", async () => {
  await openHeld([{ ...row("a", LIVE), parked_at: NOW - 299 }]);
  expect(card("a").textContent).toContain("would fill at 185.10");
  await act(async () => jest.advanceTimersByTime(1050));
  expect(card("a").textContent).not.toContain("would fill");
});

test("one pending says one request, whatever it holds", async () => {
  approvals = [{ ...row("a", PAPER), route: "link/venue/link", account: null }];
  await open();
  expect(document.querySelector(".apv-head")?.textContent).toBe("1 request awaiting approval");
});

test("a pending row past its life shows no card: the kernel settles it on its next read", async () => {
  approvals = [{ ...row("a", LIVE), expires_at: NOW - 1 }, row("c", PAPER)];
  await open();
  expect(cards().map((one) => one.getAttribute("data-id"))).toEqual(["c"]);
});

test("the open card's own expiry ends it in place, not at the next minute's tick: why, Done and no primary; a folded one leaves", async () => {
  await openHeld([{ ...row("a", LIVE), expires_at: NOW + 1 }, { ...row("b", LIVE), expires_at: NOW + 1 }, row("c", PAPER)]);
  // Its own timer fires 50 ms past the expiry.
  await act(async () => jest.advanceTimersByTime(1049));
  expect(drawn()).toEqual(["[a]", "b", "c"]);
  // Pressed in the 50 ms between: the act's time is up, whatever is still drawn.
  await press("a", "approvals.approve");
  expect(posts).toEqual([]);
  await act(async () => jest.advanceTimersByTime(1));
  expect(drawn()).toEqual(["[a]", "c"]);
  expect([...card("a").querySelectorAll(".ask-foot > *")].map((one) => one.textContent)).toEqual([MISSED, "Done"]);
  expect(document.querySelector(".apv-head")?.textContent).toBe("1 request awaiting approval");
  expect(document.querySelector('[data-eid="approvals.said"]')?.textContent).toBe(`Place order: ${MISSED}`);
  clock += 500;
  await press("a", "approvals.done");
  expect(drawn()).toEqual(["[c]"]);
});

test("an open card that ends with its order still editable offers it beside Done, and a refusal of that is said there", async () => {
  await openHeld([{ ...row("a", LIVE), expires_at: NOW + 1, editable: true }]);
  await act(async () => jest.advanceTimersByTime(1050));
  expect([...card("a").querySelectorAll(".ask-foot > p, .ask-foot button")].map((one) => one.textContent)).toEqual([MISSED, "Open in ticket", "Done"]);
  clock += 500;
  answer = async () => Response.json({ error: "draft_occupied", reason: "the ticket holds a draft; send or clear it first" }, { status: 409 });
  await act(async () => edit().click());
  await act(async () => {});
  expect(said()).toBe("The ticket holds a draft; send or clear it first");
});

test("an approve on its way as the time runs out is never said not sent: the kernel's row alone says how it ended", async () => {
  answer = () => new Promise(() => {});
  await openHeld([{ ...row("a", LIVE), expires_at: NOW + 1 }, row("c", PAPER)]);
  await press("a", "approvals.approve");
  await act(async () => jest.advanceTimersByTime(1050));
  expect(drawn()).toEqual(["[a]", "c"]);
  expect(card("a").querySelector('[data-eid="approvals.approve"]')?.hasAttribute("disabled")).toBe(true);
  expect(document.body.textContent).not.toContain(MISSED);
});

test("an ended card says why as the kernel words it, keeps its place through the kernel's own reread, and is the last to go", async () => {
  const over = { ...row("a", LIVE), expires_at: NOW + 1, missed: "An hour passed before this was approved; nothing was sent" };
  approvals = [over];
  await open();
  setSystemTime(new Date((NOW + 2) * 1000));
  await reread([{ ...over, expires_at: NOW, state: "expired" }]);
  expect(card("a").querySelector('[data-eid="approvals.ended"]')?.textContent).toBe(over.missed);
  expect(document.querySelector(".apv-head")?.textContent).toBe("Nothing awaiting approval");
  expect(card("a").querySelector('[data-eid="approvals.approve"]')).toBeNull();
  clock += 500;
  await press("a", "approvals.done");
  expect(document.querySelector('[data-eid="approvals"]')).toBeNull();
});

test("nothing drawn takes a press in the half second after a card arrives, ends or is answered elsewhere, or another is opened", async () => {
  const [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map((id) => row(id, PAPER)) as [ReturnType<typeof row>, ...ReturnType<typeof row>[]];
  const all = () => [...document.querySelectorAll<HTMLElement>('[data-eid="approvals"] button')];
  const moves: [string, () => Promise<unknown>][] = [
    ["arrives", () => reread([a, b!, c!, d!, e!])],
    ["ends", () => reread([{ ...a, state: "expired" }, b!, c!, d!, e!])],
    ["is answered elsewhere", () => reread([{ ...a, state: "declined" }, b!, c!, d!, e!])],
    ["is opened", () => act(async () => fold("b").click())],
  ];
  for (const [name, move] of moves) {
    approvals = name === "arrives" ? [a, b, c, d] : [a, b, c, d, e];
    queryClient.clear();
    await open();
    await move();
    const now = drawn();
    clock += 499;
    for (const button of all()) await act(async () => button.click());
    expect([name, posts, drawn()]).toEqual([name, [], now]);
    clock += 1;
    await act(async () => all().at(-1)!.click());
    expect([name, drawn()]).not.toEqual([name, now]);
  }
});

test("the keys stay in the column: a card gone or folded with the focus in it hands it to the open card, the last one back where it was, and a refusal back to its button", async () => {
  const field = document.body.appendChild(document.createElement("input"));
  approvals = [row("a", LIVE), row("c", PAPER)];
  await open();
  field.focus();
  const decline = card("a").querySelector<HTMLElement>('[data-eid="approvals.decline"]')!;
  decline.focus();
  let land = () => {};
  answer = () => new Promise((done) => (land = () => done(Response.json({ error: "state", reason: "not now", state: "pending" }, { status: 409 }))));
  await act(async () => decline.click());
  // A browser takes the focus off a button that goes off; happy-dom does not.
  field.focus();
  field.blur();
  await act(async () => land());
  await until(() => !decline.hasAttribute("disabled"));
  expect(card("a").querySelector('[data-eid="approvals.refused"]')?.textContent).toBe("Not now");
  expect(document.activeElement).toBe(decline);
  await reread([row("a", LIVE, "declined"), row("c", PAPER)]);
  expect(document.activeElement).toBe(card("c"));
  await reread([]);
  expect(document.activeElement).toBe(field);

  await reread([row("a", LIVE), row("c", PAPER)]);
  clock += 500;
  fold("c").focus();
  await unfold("c");
  expect(document.activeElement).toBe(card("c"));
});

const names = (id: string) => [...card(id).querySelectorAll(".ask-foot button")].map((one) => one.textContent);
const edit = () => document.querySelector<HTMLElement>('[data-eid="approvals.edit"]')!;
const said = () => card("a").querySelector('[data-eid="approvals.refused"]')?.textContent;

test("an order the kernel serves editable goes to the ticket, shown on its desk and stage: one post, none in the card's first half second, the focus back where it was", async () => {
  const views: string[] = [];
  const unbind = bindShell({ openView: (view: string) => void views.push(view) });
  const field = document.body.appendChild(document.createElement("input"));
  const a = { ...row("a", LIVE), editable: true };
  approvals = [a, row("c", LIVE)];
  await open();
  field.focus();
  expect(names("a")).toEqual(["Decline", "Edit in ticket", "Place order"]);
  await reread([a]);
  edit().focus();
  await act(async () => edit().click());
  expect(posts).toEqual([]);
  clock += 500;
  answer = async () => ((approvals = [{ ...a, state: "declined" }]), Response.json(approvals[0]));
  await act(async () => (edit().click(), edit().click()));
  await until(() => views.length > 0);
  expect(posts).toEqual(["/verb/approvals/a/edit", "/verb/ui/stage"]);
  expect(views).toEqual(["desk"]);
  await reread(approvals);
  expect(drawn()).toEqual([]);
  expect(document.activeElement).toBe(field);
  await reread([row("c", LIVE)]);
  expect(names("c")).toEqual(["Decline", "Place order"]);
  unbind();
});

test("with a draft in the ticket Edit in ticket is off, why on its tip and said on a press, until the ticket is free; the draft it is of is its own", async () => {
  const a = { ...row("a", LIVE), editable: true, body: { rev: "r1" } };
  const off = () => [edit().getAttribute("aria-disabled"), edit().getAttribute("data-tip")];
  approvals = [a];
  draft = { rev: "r2" };
  await open();
  const why = "The ticket holds a draft; send or clear it first";
  expect(off()).toEqual(["true", why]);
  await act(async () => edit().click());
  expect([posts, said()]).toEqual([[], why]);
  draft = null;
  await reread([a]);
  expect([off(), said()]).toEqual([["false", null], ""]);
  draft = { rev: "r1" };
  await reread([a]);
  expect(off()).toEqual(["false", null]);
  answer = async () => Response.json({ error: "stale_draft", reason: "the draft changed since it was read" }, { status: 409 });
  await act(async () => edit().click());
  await until(() => said() !== "");
  expect([posts, said(), names("a")]).toEqual([["/verb/approvals/a/edit"], "The draft changed since it was read", ["Decline", "Edit in ticket", "Place order"]]);
});

test("a card that goes takes no focus it did not hold", async () => {
  const field = document.body.appendChild(document.createElement("input"));
  approvals = [row("a", LIVE), row("c", PAPER)];
  await open();
  card("a").querySelector<HTMLElement>('[data-eid="approvals.decline"]')!.focus();
  field.focus();
  field.blur();
  await reread([row("c", PAPER)]);
  expect(document.activeElement).toBe(document.body);
});

test("an order's price now stands over its estimate, marked where it is late, and no quote, or a feed gone down, draws no line", async () => {
  approvals = [{ ...row("a", LIVE), item: "equity:AAPL" }];
  await open();
  const id = () => sent.findLast((one) => one.type === "stream" && one.product === "quotes")!.id;
  const tick = (over: object) =>
    act(async () =>
      socket().frame(
        { type: "rows", id: id(), history: false },
        dayQuotesArrow([{ symbol: "AAPL", last: null, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: null, ask: null, ...over }]),
      ),
    );
  const status = (over: object) => act(async () => socket().frame({ type: "status", id: id(), symbol: "AAPL", provider: "alpaca", ...over }));
  const lines = () => [...card("a").querySelectorAll(".apv-lines > *")].map((one) => one.textContent);
  const estimate = ["Estimated 2 min ago", "would fill at 185.10"];
  expect(lines()).toEqual(estimate);
  await tick({});
  expect(lines()).toEqual(estimate);
  await tick({ last: "185.05", last_ts: NOW, bid: "185.04", ask: "185.06" });
  expect(lines()).toEqual(["Now 185.05 · Bid 185.04 · Ask 185.06", ...estimate]);
  await status({ liveness: "delayed", delay_s: 900 });
  expect(card("a").querySelector('[data-eid="approvals.now"] [data-eid="approvals.delayed"]')).not.toBeNull();
  await status({ liveness: "stale", delay_s: null });
  expect(lines()[0]).toBe("Last 185.05 · Bid 185.04 · Ask 185.06");
  await status({ liveness: "disconnected", error: "the feed closed" });
  expect(lines()).toEqual(estimate);
});

test("a second press 150 ms after the next order's card opens posts nothing; one at 500 ms posts it", async () => {
  approvals = [row("a", LIVE), row("c", PAPER)];
  answer = async () => Response.json({ status: 200 });
  await open();
  clock += 500;
  await press("a", "approvals.approve");
  approvals = [row("a", LIVE, "done"), row("c", PAPER)];
  await act(async () => void (await queryClient.invalidateQueries()));
  await answered(queryClient);
  clock += 150;
  await press("c", "approvals.approve");
  expect(posts).toEqual(["/verb/approvals/a/approve"]);
  clock += 350;
  await press("c", "approvals.approve");
  expect(posts).toEqual(["/verb/approvals/a/approve", "/verb/approvals/c/approve"]);
});

test("Approve pressed twice posts once: both buttons wait for the kernel's answer", async () => {
  approvals = [row("a", LIVE)];
  let land = () => {};
  answer = () => new Promise((done) => (land = () => done(Response.json({ status: 200 }))));
  await open();
  clock += 500;
  await press("a", "approvals.approve");
  await press("a", "approvals.approve");
  expect(posts).toEqual(["/verb/approvals/a/approve"]);
  expect(card("a").querySelector('[data-eid="approvals.decline"]')?.hasAttribute("disabled")).toBe(true);
  await act(async () => land());
  await until(() => card("a").querySelector('[data-eid="approvals.approve"]')?.hasAttribute("disabled") === false);
  expect(card("a").querySelector('[data-eid="approvals.approve"]')?.hasAttribute("disabled")).toBe(false);
});

test("two clicks inside one render post once", async () => {
  approvals = [row("a", LIVE)];
  answer = () => new Promise(() => {});
  await open();
  clock += 500;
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
  clock += 500;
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
  expect(card("a").querySelector(".ask-said")?.textContent).toBe("Approval a is declined");
});

test("an Approve with no answer says its status is unknown once the budget is out, and the card's buttons work again", async () => {
  approvals = [row("a", LIVE)];
  answer = (init) => new Promise((_, fail) => init?.signal?.addEventListener("abort", () => fail(init.signal!.reason)));
  await open(20);
  jest.useFakeTimers({ now: NOW * 1000, doNotFake: ["performance"] });
  clock += 500;
  await press("a", "approvals.approve");
  await act(async () => jest.advanceTimersByTime(20));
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

test("each card wears its stakes' stage: Live on a live account's, Paper on a paper one's", async () => {
  approvals = [row("a", LIVE), row("c", PAPER)];
  await open();
  expect(card("a").querySelector(".acct-stage.live")?.textContent).toBe("Live");
  expect(card("a").getAttribute("data-level")).toBe("live");
  expect(card("a").textContent).toContain("Acme live");
  await unfold("c");
  expect(card("c").querySelector(".acct-stage")?.textContent).toBe("Paper");
  expect(card("c").getAttribute("data-level")).toBe("plain");
  expect(card("c").textContent).not.toContain("Acme paper");
});

test("each card is a region named by its verb and described by its sentence", async () => {
  approvals = [row("a", LIVE)];
  await open();
  const region = card("a");
  expect(region.getAttribute("role")).toBe("region");
  expect(document.getElementById(region.getAttribute("aria-labelledby") ?? "")?.textContent).toBe("Place order");
  expect(document.getElementById(region.getAttribute("aria-describedby") ?? "")?.textContent).toBe("Buy 1 AAPL at market · about $185.10 · a");
});

test("an arrival is said once, never again on a reread; a second arrival is said once more", async () => {
  approvals = [row("a", LIVE)];
  await open();
  const said = document.querySelector('[data-eid="approvals.said"]')!;
  expect(said.getAttribute("role")).toBe("status");
  let lines = 0;
  new MutationObserver((records) => (lines += records.reduce((n, one) => n + one.addedNodes.length, 0))).observe(said, { childList: true });
  expect(said.textContent).toBe("Place order: Buy 1 AAPL at market · about $185.10 · a");
  await act(async () => void (await queryClient.invalidateQueries()));
  await answered(queryClient);
  expect(lines).toBe(0);
  approvals = [row("a", LIVE), row("c", PAPER)];
  await act(async () => void (await queryClient.invalidateQueries()));
  await answered(queryClient);
  expect(lines).toBe(1);
  expect(said.textContent).toBe("Arm plan: Arm the AAPL plan · c");
});

test("an arrival leaves focus where the user was typing", async () => {
  approvals = [];
  const field = document.body.appendChild(document.createElement("input"));
  field.focus();
  await open();
  approvals = [row("a", LIVE)];
  await act(async () => void (await queryClient.invalidateQueries()));
  await answered(queryClient);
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
  clock += 500;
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
  expect(card("a").querySelector(".ask-why")!.textContent).toBe("Approvals are on for this live account.");
  await unfold("c");
  expect(who("c").textContent).toBe("Your agent");
  expect(who("c").querySelector("img")).toBeNull();
  expect(card("c").querySelector(".ask-why")!.textContent).toBe("Links and their settings are yours to approve.");
});

test("an outside agent is named as it calls itself and tagged as one, open and folded, with no mark: its name proves nothing", async () => {
  const outside = (id: string, name: string) => ({
    ...row(id, LIVE),
    agent: null,
    client: { mark: null, name, session: id, title: null, version: "2.1.0" },
    stakes: { ...row(id, LIVE).stakes, rationale: "Breakout." },
  });
  approvals = [outside("a", "claude-code"), outside("c", "codex\u202e-cli")];
  await open();
  expect(card("a").querySelector(".apv-who")?.textContent).toBe("claude-codeoutside agent");
  expect(card("a").querySelector('[data-eid="approvals.client"]')?.getAttribute("data-tip")).toBe("An agent outside Taji that calls itself claude-code");
  expect(card("a").querySelector(".ask-reason .ask-cap")?.textContent).toBe("claude-code's reason");
  const folded = fold("c").querySelector(".apv-who")!;
  expect(folded.querySelector(".apv-pane")?.textContent).toBe("outside agent");
  expect(folded.textContent).not.toContain("\u202e");
  expect(document.querySelector('[data-eid="approvals"] :is(img,svg)')).toBeNull();
});

test("a pane's card names the pane, written or installed, by mark, who, tag and tip, with the kernel's why and the account's tag, never Your agent", async () => {
  const pane = (id: string, written: boolean) => ({
    ...row(id, LIVE),
    agent: null,
    preview: null,
    pane: { plugin: "scalper", version: "2", written },
    why: `Asked from scalper${written ? "@" : " "}2's pane. A pane's order always waits for you.`,
  });
  approvals = [pane("w", true), pane("i", false)];
  await open();
  expect(document.querySelector(".apv-head")?.textContent).toBe("2 requests awaiting approval");
  for (const [id, who, how] of [["w", "scalper@2", "written by your agent"], ["i", "scalper 2", "installed"]] as const) {
    if (id === "i") await unfold("i");
    const by = card(id).querySelector(".apv-who")!;
    expect(by.querySelector("img")?.getAttribute("src")).toBe("/plugin/scalper/mark");
    expect(by.textContent).toBe(`${who}pane`);
    expect(by.querySelector(".apv-pane")?.textContent).toBe("pane");
    expect(by.querySelector("[data-eid='approvals.pane']")?.getAttribute("data-tip")).toBe(`Asked from ${who}'s pane, ${how}`);
    expect(card(id).querySelector(".ask-why")?.textContent).toBe(`Asked from ${who}'s pane. A pane's order always waits for you.`);
    expect(card(id).textContent).not.toContain("Your agent");
    expect(card(id).textContent).toContain("Acme live");
    expect(card(id).textContent).toContain("Live");
    expect(card(id).textContent).not.toContain("Estimated");
  }
});

test("a pane whose plugin serves no mark draws Taji's plugin glyph", async () => {
  approvals = [{ ...row("a", LIVE), agent: null, preview: null, pane: { plugin: "scalper", version: "2", written: true } }];
  await open();
  const img = card("a").querySelector(".apv-who img")!;
  await act(async () => void img.dispatchEvent(new Event("error")));
  expect(card("a").querySelector(".apv-who img")).toBeNull();
  expect(card("a").querySelector(".apv-who svg")).not.toBeNull();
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
  expect(said.textContent).toBe("Place order: Buy 1 AAPL at market · about $185.10 · a");
});

const ARM = {
  by_hand: true,
  digest: "d".repeat(64),
  lines: [
    { n: 1, text: "orb trades with real money." },
    { n: 2, text: "It may risk 1000 USD." },
    { n: 2, text: "AAPL: at most 10 shares." },
  ],
  refusals: [],
  says: "Long only, flat by the close.",
};
const parkedArm = (id: string, account: string, form = ARM) => {
  const parked = row(id, account);
  return {
    ...parked,
    route: "strategies/d1/trend/orb/arm",
    body: { digest: form.digest },
    preview: form,
    stakes: { ...parked.stakes, verb: "Arm strategy", sentence: "Arm orb · up to $1,000.00 at a time", standing: true, notional: "1000.00" },
  };
};

test("an arm approval draws the form's lines grouped by number and its says, with no Estimated", async () => {
  approvals = [parkedArm("a", LIVE)];
  await open();
  const lines = [...card("a").querySelectorAll(".apv-line")];
  expect(lines.map((one) => one.textContent)).toEqual(["1orb trades with real money.", "2It may risk 1000 USD. AAPL: at most 10 shares."]);
  expect(card("a").querySelector(".apv-says")!.textContent).toBe("Long only, flat by the close.");
  expect(card("a").textContent).not.toContain("Estimated");
  expect(card("a").querySelector('[data-eid="approvals.live"]')!.textContent).toBe("LIVE");
});

test("an arm on a live account takes two presses; on paper it wears no LIVE mark and takes one", async () => {
  approvals = [parkedArm("a", LIVE), parkedArm("b", PAPER)];
  await open();
  expect(card("a").getAttribute("data-level")).toBe("standing");
  clock += 500;
  await press("a", "approvals.approve");
  expect(posts).toEqual([]);
  clock += 500;
  await press("a", "approvals.approve");
  expect(posts).toEqual(["/verb/approvals/a/approve"]);
  await unfold("b");
  expect(card("b").querySelector('[data-eid="approvals.live"]')).toBeNull();
  clock += 500;
  await press("b", "approvals.approve");
  expect(posts).toEqual(["/verb/approvals/a/approve", "/verb/approvals/b/approve"]);
});

test("a resume approval draws who holds the row and its conditions", async () => {
  const held = { plugin: "trend", holds: { person: null, agent: "halted by your agent", source: "wants a look", kernel: null }, conditions: ["plugin_off"] };
  approvals = [{ ...row("a", LIVE), route: "strategies/d1/trend/orb/resume", body: {}, preview: held }];
  await open();
  const lines = [...card("a").querySelectorAll('[data-eid="approvals.resume"] span')].map((one) => one.textContent);
  expect(lines).toEqual(["Your agent: halted by your agent", "trend: wants a look", "Conditions: plugin off"]);
  expect(card("a").textContent).not.toContain("Estimated");
});

test("an order approval keeps its estimate", async () => {
  approvals = [row("a", LIVE)];
  await open();
  expect(card("a").textContent).toContain("Estimated 2 min ago");
  expect(card("a").querySelector('[data-eid="approvals.arm"]')).toBeNull();
});
