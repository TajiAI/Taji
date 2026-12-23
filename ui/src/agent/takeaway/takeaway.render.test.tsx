// The agent's takeaway card over a fake kernel: where it docks, which panes it lights, what it draws for the shown Desk
// and nothing else, its facts revealed in turn (at once under reduced motion), Dismiss and Escape clearing it, and the
// island's cards: the working card over the proposal, the proposal beside the takeaway, which folds where no dock clears it; a note fact pinned beside its found anchor, and bars.
import { mountIn, press, reduceMotion, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, setSystemTime, test } from "bun:test";
import type { AccountRow } from "@taji/plugin";
import type { components } from "@taji/wire";

registerDom("http://localhost/app/");
// happy-dom's Web Animations reject a cancelled one's `finished`, which nothing awaits: motion's own frame loop instead.
delete (Element.prototype as { animate?: unknown }).animate;
/** Each ResizeObserver's callback and what it observes, so a test can resize an element. */
const sizers: { told: () => void; els: Set<Element> }[] = [];
globalThis.ResizeObserver = class {
  one: { told: () => void; els: Set<Element> };
  constructor(told: () => void) {
    sizers.push((this.one = { told, els: new Set() }));
  }
  observe(el: Element) {
    this.one.els.add(el);
  }
  unobserve(el: Element) {
    this.one.els.delete(el);
  }
  disconnect() {
    this.one.els.clear();
  }
} as unknown as typeof ResizeObserver;

/** The fake kernel's reads by path, so a refetch reads what a test seeded. */
const reads: Record<string, unknown> = {};
const posted: { path: string; body: unknown }[] = [];
let prompted = 200;
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  const path = String(url);
  if (!path.startsWith("/verb/")) return Response.json(reads[path.replace(/^\/read\//, "")] ?? {});
  if (path.startsWith("/verb/")) posted.push({ path, body: init?.body ? JSON.parse(String(init.body)) : null });
  if (path === "/verb/agent/prompt" && prompted !== 200) return Response.json({ error: "no_chat", reason: "gone" }, { status: prompted });
  return Response.json({});
}) as unknown as typeof fetch;

const { act, useState } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { chooseBook, queryClient } = await import("@taji/plugin/window");
const { default: Takeaway, Spotlight, dockOf, foldLine, litOf } = await import("./Takeaway");
const { draftOf, keepDraft } = await import("../drafts");

type Node = components["schemas"]["Takeaway"];
type Dock = import("./Takeaway").Dock;
type Turn = import("./turn").Turn;
const UNSET: Node = { desk: null, headline: null, tally: null, facts: [], aside: null, next: null, asks: [], chat: null, spotlight: [], at_utc: null };
const HELD: Node = {
  desk: "d1",
  headline: "NQ holds **the call wall**",
  tally: "14 inputs · 3 matter",
  facts: [
    { tone: "up", label: "Call wall", value: "21,480 tested 15 of 19", to: [{ pane: 1, price: 21480 }], note: false, bars: [], sketch: null },
    { tone: "ink", label: "Breadth", value: "**flat** on the day", to: [], note: false, bars: [], sketch: null },
  ],
  aside: { items: ["CPI", "VIX"], why: "neither moved the open" },
  next: "Ask where the stop sits",
  asks: [],
  chat: null,
  spotlight: [1],
  at_utc: 1_000,
};

let shows = 0;
const onShow = () => void shows++;
/** The island's own reads (the book account's and the takeaway's sources), seeded from the fake kernel's answers:
 * fetched instead, one lands after `act` and React fails the test on its warning. */
function islandReads() {
  for (const path of ["link", "ui", "ui/sources"]) seed(path, reads[path] ?? {});
}
/** `answer` as the fake kernel's read of `path`, and already read. */
function seed(path: string, answer: unknown) {
  reads[path] = answer;
  queryClient.setQueryData(["read", path], answer);
}
async function mount(node: Node, deskId = "d1", turn?: Turn, conversation?: boolean) {
  islandReads();
  queryClient.setQueryData(["read", `desk/${deskId}/takeaway`], node);
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Takeaway deskId={deskId} turn={turn} conversation={conversation} onShow={onShow} onOpen={() => {}} />
    </QueryClientProvider>,
  );
}
const thread = () => document.querySelector<HTMLElement>('[data-eid="agent.thread"]');
// The dim is an adopted sheet: the page's CSP (`style-src 'self'`) refuses a rendered <style>.
const sheets = () => document.adoptedStyleSheets.map((sheet) => [...sheet.cssRules].map((rule) => rule.cssText).join("\n"));
const spot = () => sheets().find((text) => text.includes("data-pane-id")) ?? null;
const card = () => document.querySelector<HTMLElement>('[data-eid="agent.takeaway"]');
const rows = () => [...document.querySelectorAll<HTMLElement>(".ta-fact")];
const later = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));

beforeEach(() => {
  queryClient.clear();
  for (const key of Object.keys(reads)) delete reads[key];
  posted.length = shows = 0;
  prompted = 200;
});
afterEach(() => jest.useRealTimers());

const CANVAS = { left: 0, right: 1200 };
// At a 420×200 card whose foot is at 800: center spans x 390–810, left 6–426, right 774–1194; all y 600–800.
test.each([
  ["no obstacles", [], "center"],
  ["one under center", [[500, 650, 50, 50]], "left"],
  ["under center and left", [[500, 650, 50, 50], [100, 650, 50, 50]], "right"],
  ["all covered, left least", [[500, 650, 50, 50], [100, 650, 20, 20], [900, 650, 30, 30]], "left"],
] as [string, [number, number, number, number][], Dock][])("dockOf, %s", (_, obstacles, dock) => {
  expect(dockOf([420, 200], CANVAS, 800, obstacles)).toEqual({ dock, width: 420 });
});

test("dockOf with a box to clear: the least covered dock clear of it, else null", () => {
  expect(dockOf([420, 200], CANVAS, 800, [[900, 650, 30, 30]], [[6, 700, 300, 100]])?.dock).toBe("center");
  expect(dockOf([420, 200], CANVAS, 800, [[500, 650, 50, 50]], [[6, 700, 300, 100]])?.dock).toBe("right");
  expect(dockOf([420, 200], { left: 0, right: 700 }, 800, [], [[6, 700, 300, 100]])).toBeNull();
});

test("dockOf seats a side dock on the pane under its docked edge: as wide as it, its gutter kept, and up to its top, so none of the pane shows past the card", () => {
  // Chapter 5's foot: the head 6–411 under the left dock, the anchored nearest days beside it from 417; center is covered.
  const panes: [number, number, number, number][] = [[6, 549, 405, 293], [417, 549, 406, 293], [829, 549, 581, 293]];
  expect(dockOf([420, 206], { left: 6, right: 1434 }, 840, [[413, 545, 414, 301]], [], [], 320, panes)).toEqual({ dock: "left", width: 393, top: 549 });
  // A pane wider than the card, which would show beside it, or one that would leave it under the least width, does not seat it.
  expect(dockOf([420, 200], CANVAS, 800, [[500, 650, 50, 50]], [], [], 320, [[0, 500, 600, 310]])).toEqual({ dock: "left", width: 420 });
  expect(dockOf([420, 200], CANVAS, 800, [[500, 650, 50, 50]], [], [], 320, [[0, 500, 300, 310]])).toEqual({ dock: "left", width: 420 });
  // Nor does a pane under the centre wider than the card.
  expect(dockOf([420, 200], CANVAS, 800, [], [], [], 320, [[300, 500, 600, 310]])).toEqual({ dock: "center", width: 420 });
});

test("dockOf seats a center dock on the pane under its centre, 6 px in each side, up to its top", () => {
  // Chapter 4's foot: Order flow 595–995 under the centre takes the card whole, not across its price column.
  const panes: [number, number, number, number][] = [[6, 549, 581, 291], [595, 549, 400, 291], [1005, 549, 405, 291]];
  expect(dockOf([420, 200], { left: 6, right: 1434 }, 840, [], [], [], 320, panes)).toEqual({ dock: "center", width: 388, top: 549 });  // A chart's price axis on that pane would cut a seated card about its centre: it keeps the unseated span, which clears the axis.
  expect(dockOf([420, 200], { left: 6, right: 1434 }, 840, [], [], [[935, 549, 60, 291]], 320, [[595, 549, 400, 291]])).toEqual({ dock: "center", width: 420 });
});

test("dockOf narrows a dock off a strip its rows meet, its docked edge kept, and drops one it would leave under the least width", () => {
  // Beside a chart whose axis ends at the pane seam, 1022: the right dock starts there.
  expect(dockOf([420, 278], { left: 252, right: 1434 }, 840, [], [[258, 536, 420, 304]], [[964, 50, 58, 792]])).toEqual({ dock: "right", width: 406 });
  // Over a chart: the left dock's right edge stops at the plot's edge, 360; the center dock keeps its centre.
  expect(dockOf([420, 200], CANVAS, 800, [[500, 650, 50, 50]], [], [[360, 0, 60, 800]])).toEqual({ dock: "left", width: 354 });
  expect(dockOf([420, 200], { left: 0, right: 700 }, 800, [], [], [[100, 0, 60, 800]])).toEqual({ dock: "center", width: 380 });
  // A strip above the card's rows narrows nothing; one leaving 294 px drops the dock under a least of 320.
  expect(dockOf([420, 200], CANVAS, 800, [], [], [[500, 0, 60, 500]])).toEqual({ dock: "center", width: 420 });
  expect(dockOf([420, 200], CANVAS, 800, [[500, 650, 50, 50]], [], [[300, 0, 60, 800]], 320)).toEqual({ dock: "right", width: 420 });
});

test("dockOf drops a dock over more than a quarter of a pane the card is about, and docks over a quarter or less", () => {
  // Center covers 100×200 of the pane, 90,000 px² where it is 300 high and 75,000 where 250.
  expect(dockOf([420, 200], CANVAS, 800, [], [], [], 320, [], [[710, 500, 300, 300]])?.dock).toBe("center");
  expect(dockOf([420, 200], CANVAS, 800, [], [], [], 320, [], [[710, 550, 300, 250]])?.dock).toBe("left");
  expect(dockOf([420, 200], CANVAS, 800, [], [], [], 320, [], [[0, 550, 1200, 250]])).toBeNull();
});

test("litOf: nothing without a spotlight; with one, it and each anchored pane, once", () => {
  expect(litOf({ ...HELD, spotlight: [] })).toEqual([]);
  expect(litOf({ ...HELD, spotlight: [1, 2], facts: [...HELD.facts, { tone: "down", label: "Flow", value: "puts", to: [{ pane: 3, price: null }, { pane: 2, price: null }], note: false, bars: [], sketch: null }] })).toEqual([1, 2, 3]);
});

test("nothing for an unset takeaway or another Desk's", async () => {
  await mount(UNSET, "d2");
  expect(card()).toBeNull();
  queryClient.setQueryData(["read", "desk/d1/takeaway"], HELD);
  await until(() => true);
  expect(card()).toBeNull();
});

test("two desks hold different takeaways: the shown desk's own is drawn", async () => {
  await mount({ ...HELD, desk: "d2", headline: "ES fades **the put wall**", at_utc: 2_000 }, "d2");
  queryClient.setQueryData(["read", "desk/d1/takeaway"], HELD);
  queryClient.setQueryData(["read", "ui/takeaway"], HELD);
  await until(() => true);
  expect(card()!.querySelector("[aria-live='polite'] em")!.textContent).toBe("the put wall");
});

test("the headline accents its **words** and a value bolds only its **words**; facts come in at 0.6 and 1.6 s, a chip where it points and a label where not; the aside and next after them, at 2.6 s", async () => {
  reduceMotion(false);
  jest.useFakeTimers();
  await mount(HELD);
  expect(card()!.getAttribute("aria-label")).toBe("Agent's takeaway");
  expect(card()!.querySelector("[aria-live='polite'] em")!.textContent).toBe("the call wall");
  expect(rows()).toHaveLength(0);
  await later(599);
  expect(rows()).toHaveLength(0);
  await later(1);
  expect(rows()).toHaveLength(1);
  await later(1_000);
  expect(rows()).toHaveLength(2);
  expect(rows()[0]!.querySelector(".pt-chip")!.textContent).toBe("Call wall");
  expect(rows()[1]!.querySelector(".pt-chip")).toBeNull();
  expect(rows()[1]!.querySelector(".ta-label")!.textContent).toBe("Breadth");
  expect(rows()[0]!.querySelector("strong, b")).toBeNull();
  expect(rows()[1]!.querySelector("strong")!.textContent).toBe("flat");
  expect(rows()[1]!.textContent).toBe("Breadthflat on the day");
  expect(card()!.querySelector(".ta-aside")).toBeNull();
  expect(card()!.querySelector(".ta-next")).toBeNull();
  await later(999);
  expect(card()!.querySelector(".ta-aside")).toBeNull();
  await later(1);
  expect(card()!.querySelector(".ta-aside")!.textContent).toBe("Set aside: CPIVIX · neither moved the open");
  expect([...card()!.querySelectorAll(".ta-aside s")].map((s) => s.textContent)).toEqual(["CPI", "VIX"]);
  expect(card()!.querySelector(".ta-next")!.textContent).toBe("→ Ask where the stop sits");
});

test("under reduced motion every fact, the aside and next show at once", async () => {
  await mount(HELD);
  expect(rows()).toHaveLength(2);
  expect(card()!.querySelector(".ta-aside")).not.toBeNull();
  expect(card()!.querySelector(".ta-next")).not.toBeNull();
});

test("Dismiss and Escape post the shown desk and the at_utc of the takeaway they saw", async () => {
  await mount(HELD);
  await press(document.querySelector('[data-eid="agent.takeaway.dismiss"]')!);
  await press(card()!, "Escape");
  expect(posted).toEqual([
    { path: "/verb/ui/takeaway", body: { desk: "d1", at_utc: 1_000 } },
    { path: "/verb/ui/takeaway", body: { desk: "d1", at_utc: 1_000 } },
  ]);
});

test("Spotlight renders no <style> (the CSP refuses one) but adopts one sheet, and none for no panes", async () => {
  const host = await mountIn(<Spotlight panes={[1, 3]} />);
  expect(host.querySelector("style")).toBeNull();
  expect(spot()).toContain(':is([data-pane-id="1"],[data-pane-id="3"])');
  const none = await mountIn(<Spotlight panes={[]} />);
  expect(none.innerHTML).toBe("");
  expect(sheets()).toHaveLength(1);
});

/** The pane ids of a grid of panes 1 and 2 the spotlight `panes` dims. */
async function dimmedOf(panes: number[]): Promise<string[]> {
  const center = document.body.appendChild(document.createElement("div"));
  center.className = "fr-center";
  center.innerHTML = '<div class="grid"><div class="pane" data-pane-id="1"></div><div class="pane" data-pane-id="2"></div></div>';
  await mountIn(<Spotlight panes={panes} />);
  const rule = document.adoptedStyleSheets.flatMap((sheet) => [...sheet.cssRules]).find((one) => one.cssText.includes("brightness")) as CSSStyleRule;
  const dimmed = [...document.querySelectorAll<HTMLElement>(rule.selectorText)].map((el) => el.dataset.paneId!);
  center.remove();
  return dimmed;
}

test("Spotlight dims the grid's panes it does not light", async () => {
  expect(await dimmedOf([1])).toEqual(["2"]);
});

test("Spotlight dims nothing on a grid that shows none of its lit panes: a held takeaway over another layout", async () => {
  expect(await dimmedOf([5])).toEqual([]);
});

const LIVE: Turn = { live: true, ask: "Where is support?", row: { text: "Reading bars", running: true }, lit: [2], wrote: [], at: null, answered: false, sourced: false, images: [], chat: { session: "s1", agent: "claude" } };

test("a live turn with a row draws the working card with its ask and lights its panes; beside the conversation, neither", async () => {
  await mount(UNSET, "d1", LIVE);
  expect(thread()!.querySelector(".ta-ask")!.textContent).toBe("Where is support?");
  expect(spot()).toContain(':is([data-pane-id="2"])');
  await mount(UNSET, "d2", LIVE, true);
  expect(document.querySelectorAll('[data-eid="agent.thread"]')).toHaveLength(1);
  expect(sheets()).toHaveLength(1);
});

const ASKING: Node = { ...HELD, asks: ["Where does the stop sit?"], chat: { session: "s1", agent: "claude", name: "Claude" } };
const RECOUNT: Turn = { ...LIVE, ask: "Where does the stop sit?", lit: [] };

test("a recount (the held takeaway's ask, its chat) that has named no pane dims off the takeaway's spotlight", async () => {
  await mount(ASKING, "d1", RECOUNT);
  expect(thread()).not.toBeNull();
  expect(spot()).toContain(':is([data-pane-id="1"])');
});

test("a working turn with another question, or another chat, dims nothing", async () => {
  await mount(ASKING, "d1", { ...RECOUNT, ask: "Something else" });
  expect(spot()).toBeNull();
  await mount(ASKING, "d2", { ...RECOUNT, chat: { session: "s2", agent: "claude" } });
  expect(spot()).toBeNull();
});

test("a recount that has named a pane uses its own", async () => {
  await mount(ASKING, "d1", { ...RECOUNT, lit: [2] });
  expect(spot()).toContain(':is([data-pane-id="2"])');
  expect(spot()).not.toContain('data-pane-id="1"');
});

test("a takeaway gives way to a live turn that has not posted one; once it does, the card shows and the working card leaves", async () => {
  islandReads();
  queryClient.setQueryData(["read", "desk/d1/takeaway"], { ...HELD, spotlight: [] });
  let set!: (turn: Turn) => void;
  const Held = () => {
    const [turn, setTurn] = useState(LIVE);
    set = setTurn;
    return <Takeaway deskId="d1" turn={turn} onShow={onShow} onOpen={() => {}} />;
  };
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Held />
    </QueryClientProvider>,
  );
  expect(thread()).not.toBeNull();
  expect(card()).toBeNull();
  await act(async () => set({ ...LIVE, answered: true }));
  expect(card()).not.toBeNull();
  expect(spot()).toBeNull();
  await until(() => thread() === null);
  await act(async () => set({ ...LIVE, live: false }));
  expect(card()).not.toBeNull();
  expect(thread()).toBeNull();
});

const CHAT = { session: "s1", agent: "claude", name: "Claude Code" };
const ASKED: Node = { ...HELD, asks: ["Where does the stop sit?", "Size it for 1% risk"], chat: CHAT };
const asks = () => [...document.querySelectorAll<HTMLButtonElement>('[data-eid="agent.takeaway.ask"]')];
const prompts = () => posted.filter((one) => one.path === "/verb/agent/prompt");

test("the agent's asks draw after the tail as buttons in a list named Ask next", async () => {
  reduceMotion(false);
  jest.useFakeTimers();
  await mount(ASKED);
  await later(2_599);
  expect(asks()).toHaveLength(0);
  await later(1);
  expect(asks().map((one) => one.textContent)).toEqual(ASKED.asks);
  expect(asks()[0]!.closest("ul")!.getAttribute("aria-label")).toBe("Ask next");
});

test("under reduced motion the asks show at once; a takeaway with none draws no list", async () => {
  await mount(ASKED);
  expect(asks()).toHaveLength(2);
  queryClient.setQueryData(["read", "desk/d1/takeaway"], { ...HELD, at_utc: 2_000 });
  await until(() => card()!.querySelector(".ta-next") !== null);
  expect(card()!.querySelector(".ta-asks")).toBeNull();
});

test("an ask posts its words to the chat that posted the card, to run next, and disables every ask", async () => {
  await mount(ASKED);
  await act(async () => asks()[1]!.click());
  await until(() => prompts().length > 0);
  expect(prompts()).toEqual([{ path: "/verb/agent/prompt", body: { session: "s1", text: "Size it for 1% risk", when: "next" } }]);
  await until(() => true);
  expect(asks().every((one) => one.disabled)).toBe(true);
  expect(shows).toBe(0);
  expect(posted.some((one) => one.path === "/verb/agent/start")).toBe(false);
});

test("a refused ask goes before the desk's draft, shows the conversation and enables the asks again", async () => {
  prompted = 409;
  keepDraft("d1", { text: "mine" });
  await mount(ASKED);
  await act(async () => asks()[0]!.click());
  await until(() => shows === 1);
  expect(draftOf("d1").text).toBe("Where does the stop sit?\nmine");
  await until(() => asks().every((one) => !one.disabled));
  keepDraft("d1", { text: "" });
});

test("with no chat that posted it, an ask posts nothing: it goes onto the desk's draft and the conversation shows", async () => {
  await mount({ ...ASKED, chat: null });
  await act(async () => asks()[0]!.click());
  await until(() => shows === 1);
  expect(prompts()).toEqual([]);
  expect(draftOf("d1").text).toBe("Where does the stop sit?");
  keepDraft("d1", { text: "" });
});

const ACCOUNT = "robinhood_4417";
const TICKET = `trading/${ACCOUNT}/ticket`;
const ROW = { id: ACCOUNT, brokerage: "robinhood-agentic", alias: "Robinhood ····4417", tail: "4417", live: false, bound: true, state: "bound", classes: ["equity"] } as AccountRow;
const AGENT_FACE = {
  staged: true,
  rev: "01a1d1b3-aa55-76d7-a9a4-000000000001",
  header: "AAPL · Sell limit",
  stats: [{ label: "Risk to stop", value: "$340.00", basis: "17 points" }],
  actor: { chip: "PROPOSAL · agent", rationale: "", verbatim: "The agent stages through the same catalog your click uses; sending waits for you or an approval.", origin: [] },
};
const proposal = () => document.querySelector<HTMLElement>('[data-eid="agent.proposal"]');
/** The book on `ACCOUNT`, its ticket `face` and no orders, each already read as `islandReads`' are. */
async function book(face: unknown) {
  seed("ui", { stage: "paper" });
  seed("link", { accounts: [ROW] });
  seed(TICKET, face);
  seed(`trading/${ACCOUNT}/orders`, { rows: [], rows_total: 0 });
  await act(async () => chooseBook(ACCOUNT, "paper"));
}
afterEach(async () => act(async () => chooseBook(null, "paper")));

test("a live working turn with a row hides the proposal; a live turn with no row to draw does not", async () => {
  await book(AGENT_FACE);
  queryClient.setQueryData(["read", "desk/d1/takeaway"], UNSET);
  let set!: (turn: Turn) => void;
  const Live = () => {
    const [turn, setTurn] = useState(LIVE);
    set = setTurn;
    return <Takeaway deskId="d1" turn={turn} onShow={onShow} onOpen={() => {}} />;
  };
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Live />
    </QueryClientProvider>,
  );
  expect(thread()).not.toBeNull();
  expect(proposal()).toBeNull();
  await act(async () => set({ ...LIVE, row: null }));
  await until(() => thread() === null);
  expect(proposal()!.dataset.state).toBe("proposed");
});

test("a staged draft and a held takeaway: both cards show", async () => {
  await book(AGENT_FACE);
  await mount(HELD);
  expect(proposal()!.querySelector(".ta-headline")!.textContent).toBe("AAPL · Sell limit");
  expect(card()!.querySelector(".ta-headline")!.textContent).toBe("NQ holds the call wall");
  expect(rows()).toHaveLength(2);
});

test("the takeaway's head names its chat's agent, else Agent", async () => {
  await mount({ ...HELD, chat: { agent: "antigravity", name: "Antigravity", session: "s1" } });
  expect(card()!.querySelector(".ta-who")!.firstChild!.textContent).toBe("Antigravity");
});

test("the head says when the takeaway was posted, never the time it is: its time where that is today, else its day; the full date on its tip", async () => {
  const at = Date.UTC(2026, 8, 30, 19, 45) / 1000;
  const when = () => card()!.querySelector<HTMLElement>(".ta-head .ta-when")!;
  try {
    setSystemTime(new Date((at + 3_600) * 1000));
    seed("ui", { stage: "paper", display_tz: "America/New_York" });
    await mount({ ...HELD, at_utc: at });
    expect(when().textContent).toBe("3:45 PM");
    expect(when().dataset.tip).toBe("Wed, Sep 30 · 3:45 PM");
    expect(when().closest(".ta-who")!.textContent).toBe("Agent3:45 PM");
    await act(async () => queryClient.setQueryData(["read", "desk/d1/takeaway"], { ...HELD, at_utc: at - 86_400 }));
    await until(() => when().textContent !== "3:45 PM");
    expect(when().textContent).toBe("Sep 29");
  } finally {
    setSystemTime();
  }
});

test.each([
  [2, 1, true, "2 facts · 1 ask · open"],
  [1, 2, false, "1 fact · 2 asks"],
  [0, 1, false, "1 ask"],
  [3, 0, true, "3 facts · open"],
])("foldLine, %i facts, %i asks, open %p", (facts, asks, open, line) => {
  expect(foldLine(facts, asks, open)).toBe(line);
});

/** Each element drawn at the box of the first selector it matches, read at each measure, any other at its own; undone by the returned call. */
function lay(boxes: [selector: string, box: () => DOMRect][]) {
  const was = HTMLElement.prototype.getBoundingClientRect;
  HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    const hit = boxes.find(([selector]) => this.matches(selector));
    return hit ? hit[1]() : was.call(this);
  };
  return () => void (HTMLElement.prototype.getBoundingClientRect = was);
}
/** `el` resized: each observer watching it told. */
const resized = (el: Element) => act(async () => sizers.forEach((one) => one.els.has(el) && one.told()));
/** A canvas `width` wide whose foot is at 800, the proposal docked left, a takeaway 420×200 there, or folded 420×90 over the proposal. */
const beside = (width: () => number) =>
  lay([
    [".fr-center", () => new DOMRect(0, 0, width(), 800)],
    [".ta-proposal", () => new DOMRect(6, 420, 420, 380)],
    ['.ta[data-folded="proposal"]', () => new DOMRect(6, 322, 420, 90)],
    [".ta", () => new DOMRect(140, 600, 420, 200)],
  ]);
const narrow = () => beside(() => 700);

test("with no dock clear of the proposal the takeaway folds to its head, headline and what follows; once the proposal goes it unfolds", async () => {
  canvas();
  const restore = narrow();
  try {
    await book(AGENT_FACE);
    await mount({ ...HELD, asks: ["Where does the stop sit?"] });
    await until(() => card()?.dataset.folded !== undefined);
    expect(rows()).toHaveLength(0);
    expect(card()!.querySelector(".ta-asks")).toBeNull();
    expect(card()!.querySelector(".ta-next")!.textContent).toBe("→ 2 facts · 1 ask");
    seed(TICKET, { staged: false });
    await until(() => proposal() === null);
    await until(() => card()?.dataset.folded === undefined);
    expect(rows()).toHaveLength(2);
    expect(card()!.querySelector(".ta-next")!.textContent).toBe("→ Ask where the stop sits");
  } finally {
    restore();
  }
});

test("a folded takeaway, tested at its unfolded size, stays folded at a resize that clears no dock, and unfolds and docks once the window widens to clear one", async () => {
  canvas();
  let width = 700;
  const restore = beside(() => width);
  try {
    await book(AGENT_FACE);
    await mount(HELD);
    await until(() => card()?.dataset.folded !== undefined);
    await act(async () => void dispatchEvent(new Event("resize")));
    expect(card()!.dataset.folded).toBe("proposal");
    width = 1440;
    await act(async () => void dispatchEvent(new Event("resize")));
    await until(() => card()?.dataset.folded === undefined);
    expect(card()!.dataset.dock).toBe("center");
    expect(rows()).toHaveLength(2);
  } finally {
    restore();
  }
});

test("the proposal widening (its Route table open) docks the takeaway again, clear of it", async () => {
  canvas();
  let wide = 420;
  const restore = lay([
    [".fr-center", () => new DOMRect(0, 0, 1280, 800)],
    [".ta-proposal", () => new DOMRect(6, 420, wide, 380)],
    [".ta", () => new DOMRect(430, 600, 420, 200)],
  ]);
  try {
    await book(AGENT_FACE);
    await mount(HELD);
    await until(() => card()?.dataset.dock === "center");
    wide = 720;
    await resized(proposal()!);
    expect(card()!.dataset.dock).toBe("right");
  } finally {
    restore();
  }
});

test("while the agent's float shows the proposal yields; placed in a pane, or hidden, it does not", async () => {
  const float = document.body.appendChild(document.createElement("div"));
  float.className = "agent float";
  try {
    await book(AGENT_FACE);
    await mount(HELD);
    expect(card()).not.toBeNull();
    expect(proposal()).toBeNull();
    await act(async () => void (float.dataset.place = "pane"));
    expect(proposal()).not.toBeNull();
    await act(async () => void delete float.dataset.place);
    expect(proposal()).toBeNull();
    await act(async () => void (float.inert = true));
    expect(proposal()).not.toBeNull();
  } finally {
    float.remove();
  }
});

test("a row anchor's pane is an obstacle: the card docks off the table it points into", async () => {
  canvas();
  desk!.querySelector(".pane")!.innerHTML = '<div data-row="NVDA"></div>';
  const restore = lay([
    [".fr-center", () => new DOMRect(0, 0, 1200, 800)],
    [".pane", () => new DOMRect(300, 400, 600, 400)],
    ["[data-row]", () => new DOMRect(300, 420, 600, 20)],
    [".ta", () => new DOMRect(390, 600, 420, 200)],
  ]);
  try {
    await mount({ ...HELD, facts: [{ tone: "up", label: "Leader", value: "NVDA", to: [{ pane: 2, price: null, row: "NVDA" }], note: false, bars: [], sketch: null }], spotlight: [] });
    expect(card()!.dataset.dock).toBe("left");
  } finally {
    restore();
  }
});

test("a dock never covers a chart's price axis: beside the chart the card starts at the pane seam, narrowed", async () => {
  canvas();
  desk!.querySelector(".pane")!.innerHTML = '<div data-eid="pane.axis"></div>';
  const restore = lay([
    [".fr-center", () => new DOMRect(252, 50, 1182, 844)],
    ['[data-eid="pane.axis"]', () => new DOMRect(964, 78, 58, 697)],
    [".pane", () => new DOMRect(252, 50, 770, 792)],
    [".ta-proposal", () => new DOMRect(258, 536, 420, 304)],
    [".ta", () => new DOMRect(1008, 562, 420, 278)],
  ]);
  try {
    await book(AGENT_FACE);
    await mount(HELD);
    await until(() => card()?.style.width === "406px");
    expect(card()!.dataset.dock).toBe("right");
  } finally {
    restore();
  }
});

test("where no dock clears the agent's float the takeaway folds beside it, saying what follows its close; once the float hides it unfolds", async () => {
  canvas();
  const float = document.body.appendChild(document.createElement("div"));
  float.className = "agent float";
  const restore = lay([
    [".fr-center", () => new DOMRect(252, 50, 1182, 844)],
    [".agent.float", () => new DOMRect(633, 232, 420, 560)],
    ['.ta[data-folded="float"]', () => new DOMRect(258, 693, 367, 147)],
    [".ta", () => new DOMRect(633, 562, 420, 278)],
  ]);
  try {
    await mount(HELD);
    await until(() => card()?.dataset.folded === "float");
    expect(card()!.dataset.dock).toBe("left");
    expect(card()!.style.width).toBe("367px");
    expect(rows()).toHaveLength(0);
    expect(card()!.querySelector(".ta-next")!.textContent).toBe("→ 2 facts");
    await act(async () => void (float.inert = true));
    await until(() => card()?.dataset.folded === undefined);
    expect(card()!.style.width).toBe("");
    expect(rows()).toHaveLength(2);
  } finally {
    restore();
    float.remove();
  }
});

/** HELD pointing its call wall at pane 2, the canvas's: the pane at the canvas's top right, down to `foot`, the proposal docked
 * left. Unfolded (420×200, foot at 800) every dock clear of the proposal (right) covers the pane; folded (420×90) the right
 * dock clears it above 706. */
const POINTED: Node = { ...HELD, facts: [{ ...HELD.facts[0]!, to: [{ pane: 2, price: null }] }, HELD.facts[1]!], asks: ["Where does the stop sit?"], spotlight: [2] };
const pointedAt = (foot = 650) =>
  lay([
    [".fr-center", () => new DOMRect(0, 0, 1200, 800)],
    [".pane", () => new DOMRect(800, 0, 400, foot)],
    [".ta-proposal", () => new DOMRect(6, 420, 420, 380)],
    ['.ta[data-folded="anchor"]', () => new DOMRect(774, 710, 420, 90)],
    [".ta", () => new DOMRect(774, 600, 420, 200)],
  ]);
const opener = () => card()!.querySelector<HTMLButtonElement>('[data-eid="agent.takeaway.open"]');
const ringsOn = () => document.querySelectorAll('[data-eid="agent.takeaway.ring"]').length;

test("where a dock clears the proposal but none clears an anchor too, the takeaway folds in place, its rings and spotlight kept, its line neutral", async () => {
  canvas();
  const restore = pointedAt();
  try {
    await book(AGENT_FACE);
    await mount(POINTED);
    await until(() => card()?.dataset.folded === "anchor");
    expect(card()!.dataset.dock).toBe("right");
    expect(rows()).toHaveLength(0);
    expect(card()!.querySelector(".ta-asks")).toBeNull();
    expect(card()!.querySelector(".ta-next")!.textContent).toBe("→ 2 facts · 1 ask · open");
    expect(ringsOn()).toBeGreaterThan(0);
    expect(spot()).toContain('[data-pane-id="2"]');
    expect(opener()!.getAttribute("aria-expanded")).toBe("false");
  } finally {
    restore();
  }
});

test("opening a card folded in place docks it at the least covered dock, unseated on the pane it points at; folding it again keeps the takeaway", async () => {
  canvas();
  // The pane down to the card's foot, narrower than it: unanchored, the right dock would be seated on it up to its top.
  // Folded, no dock clears it either: the card stands on the proposal.
  const restore = pointedAt(800);
  try {
    await book(AGENT_FACE);
    await mount(POINTED);
    await until(() => card()?.dataset.over === "proposal");
    expect(card()!.dataset.folded).toBe("anchor");
    expect(card()!.dataset.dock).toBeUndefined();
    await press(opener()!);
    await until(() => card()?.dataset.folded === undefined);
    expect(card()!.dataset.dock).toBe("right");
    expect(card()!.style.minHeight).toBe("");
    expect(rows()).toHaveLength(2);
    expect(card()!.querySelector(".ta-asks")).not.toBeNull();
    expect(opener()!.getAttribute("aria-expanded")).toBe("true");
    await press(opener()!);
    await until(() => card()?.dataset.folded === "anchor");
    expect(card()!.dataset.over).toBe("proposal");
    expect(rows()).toHaveLength(0);
    expect(ringsOn()).toBeGreaterThan(0);
    expect(posted.filter(({ path }) => path === "/verb/ui/takeaway")).toHaveLength(0);
  } finally {
    restore();
  }
});

/** The canvas of the audit's runs, 176–810 px across at half scale, its pane 2 at `box`; a card 420×278 at its foot, 90 px tall folded. */
const ranOver = (box: DOMRect) =>
  lay([
    [".fr-center", () => new DOMRect(352, 50, 1268, 910)],
    [".pane", () => box],
    [".ta[data-folded]", () => new DOMRect(776, 870, 420, 90)],
    [".ta", () => new DOMRect(776, 682, 420, 278)],
  ]);
/** A turn of `CHAT` that posted its takeaway and is over, having written `wrote`. */
const wroteTurn = (...wrote: number[]): Turn => ({ ...LIVE, live: false, answered: true, lit: wrote, wrote });
/** HELD by `CHAT`, pointing at nothing; each test its own `at_utc`, which what a turn wrote is kept by. */
const plain = (at_utc: number): Node => ({ ...HELD, facts: [HELD.facts[1]!], spotlight: [], chat: CHAT, at_utc });

test("over a full-width pane its turn made at the canvas's foot, the takeaway folds in place, and opens on a press", async () => {
  canvas();
  const restore = ranOver(new DOMRect(352, 640, 1268, 320));
  try {
    await mount(plain(3_001), "d1", wroteTurn(2));
    expect(card()!.dataset.folded).toBe("anchor");
    expect(rows()).toHaveLength(0);
    expect(card()!.querySelector(".ta-next")!.textContent).toBe("→ 1 fact · open");
    await press(opener()!);
    expect(card()!.dataset.folded).toBeUndefined();
    expect(rows()).toHaveLength(1);
  } finally {
    restore();
  }
});

test("beside a pane its turn made in the canvas's right half, the takeaway docks left, open", async () => {
  canvas();
  const restore = ranOver(new DOMRect(990, 505, 630, 455));
  try {
    await mount(plain(3_002), "d1", wroteTurn(2));
    expect(card()!.dataset.dock).toBe("left");
    expect(card()!.dataset.folded).toBeUndefined();
  } finally {
    restore();
  }
});

test("with no pane its turn wrote, or one another chat's turn wrote, the takeaway docks center, open", async () => {
  canvas();
  const restore = ranOver(new DOMRect(352, 640, 1268, 320));
  try {
    await mount(plain(3_003), "d1", wroteTurn());
    expect(card()!.dataset.dock).toBe("center");
    expect(card()!.dataset.folded).toBeUndefined();
    await mount(plain(3_004), "d2", { ...wroteTurn(2), chat: { session: "s2", agent: "claude" } });
    const other = [...document.querySelectorAll<HTMLElement>('[data-eid="agent.takeaway"]')].at(-1)!;
    expect(other.dataset.dock).toBe("center");
    expect(other.dataset.folded).toBeUndefined();
  } finally {
    restore();
  }
});

test("a pane the takeaway spotlights is docked off as one its turn made is", async () => {
  canvas();
  const restore = ranOver(new DOMRect(990, 505, 630, 455));
  try {
    await mount({ ...plain(3_005), spotlight: [2] });
    expect(card()!.dataset.dock).toBe("left");
  } finally {
    restore();
  }
});

test("the panes a takeaway's turn wrote are kept for its life: past the next turn, and a desk switched away and back", async () => {
  canvas();
  const restore = ranOver(new DOMRect(990, 505, 630, 455));
  islandReads();
  queryClient.setQueryData(["read", "desk/d1/takeaway"], plain(3_006));
  queryClient.setQueryData(["read", "desk/d2/takeaway"], UNSET);
  let set!: (at: { desk: string; turn?: Turn }) => void;
  const Held = () => {
    const [{ desk, turn }, setAt] = useState<{ desk: string; turn?: Turn }>({ desk: "d1", turn: wroteTurn(2) });
    set = setAt;
    return <Takeaway key={desk} deskId={desk} turn={turn} onShow={onShow} onOpen={() => {}} />;
  };
  try {
    await mountIn(
      <QueryClientProvider client={queryClient}>
        <Held />
      </QueryClientProvider>,
    );
    expect(card()!.dataset.dock).toBe("left");
    await act(async () => set({ desk: "d1", turn: { ...LIVE, live: false, wrote: [] } }));
    expect(card()!.dataset.dock).toBe("left");
    await act(async () => set({ desk: "d2" }));
    expect(card()).toBeNull();
    await act(async () => set({ desk: "d1" }));
    expect(card()!.dataset.dock).toBe("left");
  } finally {
    restore();
  }
});

test("a card no dock clears of its anchor is not seated on a narrow pane at full width: wrapped tall there, it would meet an axis, dock left, shrink and seat again without end", async () => {
  desk = document.body.appendChild(document.createElement("div"));
  // A chart top left, its axis 340–400 down to 500; the anchored pane 2 bottom right; a pane 100 px wide under the centre.
  desk.innerHTML = '<div class="fr-center"><div class="grid"><div class="pane" data-pane-id="1"><div data-eid="pane.axis"></div></div><div class="pane" data-pane-id="2"></div><div class="pane" data-pane-id="3"></div></div></div>';
  // The card's text wraps to 360 px tall under 300 px wide, and stands 200 px tall at 300 or more.
  const tall = () => (parseFloat(card()?.style.width ?? "") || 420) < 300;
  const restore = lay([
    [".fr-center", () => new DOMRect(0, 0, 700, 800)],
    ['[data-eid="pane.axis"]', () => new DOMRect(340, 0, 60, 500)],
    ['[data-pane-id="1"]', () => new DOMRect(0, 0, 400, 500)],
    ['[data-pane-id="2"]', () => new DOMRect(400, 600, 300, 200)],
    ['[data-pane-id="3"]', () => new DOMRect(280, 520, 100, 280)],
    [".ta", () => new DOMRect(0, tall() ? 440 : 600, parseFloat(card()?.style.width ?? "") || 420, tall() ? 360 : 200)],
  ]);
  const errors: unknown[] = [];
  const was = console.error;
  console.error = (...args: unknown[]) => void errors.push(args.join(" "));
  try {
    await mount(POINTED);
    for (let k = 0; k < 5; k++) await act(async () => {});
    expect(errors.filter((one) => /Maximum update depth|#185/.test(String(one)))).toEqual([]);
    // No dock clears the anchor at full width: it folds in place at the left dock, as any such card does.
    expect(card()!.dataset.folded).toBe("anchor");
    expect(card()!.dataset.dock).toBe("left");
    expect(card()!.style.minHeight).toBe("");
  } finally {
    console.error = was;
    restore();
  }
});

test("a fact grows in: its row from no height, so the card's height animates; under reduced motion it lands whole", async () => {
  // What each style was before it changed: happy-dom lays nothing out, so the growth itself is over in one frame.
  const styles = (into: string[]) => new MutationObserver((records) => records.forEach((one) => one.oldValue && into.push(one.oldValue)));
  reduceMotion(false);
  jest.useFakeTimers();
  await mount(HELD);
  const grown: string[] = [];
  styles(grown).observe(card()!, { subtree: true, attributeFilter: ["style"], attributeOldValue: true });
  await later(600);
  expect(rows()).toHaveLength(1);
  expect(grown.some((style) => style.includes("height: 0px"))).toBe(true);
  jest.useRealTimers();
  reduceMotion(true);
  const still: string[] = [];
  styles(still).observe(document.body, { subtree: true, attributeFilter: ["style"], attributeOldValue: true });
  await mount({ ...HELD, desk: "d2" }, "d2");
  expect(rows().length).toBeGreaterThan(1);
  expect(still.some((style) => style.includes("height: 0px"))).toBe(false);
  expect(rows().map((row) => row.parentElement!.style.height)).not.toContain("0px");
});

const NOTED: Node = {
  ...HELD,
  facts: [
    { tone: "ink", label: "How they meet", value: "Turned back", to: [], note: false, bars: [{ tone: "up", label: "γ+ days", hits: 15, of: 19 }], sketch: null },
    { tone: "up", label: "Positive gamma", value: "Moves stall.", to: [{ pane: 2, price: null }], note: true, bars: [], sketch: { path: [0, 2, -1, 0], level: null } },
  ],
  spotlight: [],
};
const notes = () => [...document.querySelectorAll<HTMLElement>('[data-eid="agent.takeaway.note"]')];
const eid = (name: string) => document.querySelectorAll(`[data-eid="${name}"]`);
let desk: HTMLElement | null = null;
/** The canvas holding pane 2, for a note's anchor. */
function canvas() {
  desk = document.body.appendChild(document.createElement("div"));
  desk.innerHTML = '<div class="fr-center"><div class="grid"><div class="pane" data-pane-id="2"></div></div></div>';
}
/** `node` mounted over the canvas. */
async function noted(node: Node) {
  canvas();
  await mount(node);
}
afterEach(() => {
  desk?.remove();
  desk = null;
});

test("a note fact on a found pane draws no row: at its step, a note after the card and its ring, but no connector", async () => {
  reduceMotion(false);
  jest.useFakeTimers();
  canvas();
  await mount(NOTED);
  await later(1_599);
  expect(rows()).toHaveLength(1);
  expect(notes()).toHaveLength(0);
  await later(1);
  expect(rows().map((row) => row.textContent)).toEqual(["How they meetTurned backγ+ days15 of 19"]);
  expect(notes()).toHaveLength(1);
  expect(notes()[0]!.getAttribute("aria-label")).toBe("Positive gamma");
  expect(card()!.compareDocumentPosition(notes()[0]!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(eid("agent.takeaway.ring")).toHaveLength(1);
  expect(eid("agent.takeaway.wire")).toHaveLength(0);
});

test("a note fact whose pane is absent reads as a row with its chip", async () => {
  await noted({ ...NOTED, facts: [NOTED.facts[0]!, { ...NOTED.facts[1]!, to: [{ pane: 9, price: null }] }] });
  expect(notes()).toHaveLength(0);
  expect(rows()).toHaveLength(2);
  expect(rows()[1]!.querySelector(".pt-chip")!.textContent).toBe("Positive gamma");
});

test("a fact's bars draw inside its row", async () => {
  await noted(NOTED);
  expect(rows()[0]!.querySelector(".ta-bars")!.textContent).toBe("γ+ days15 of 19");
  expect(card()!.querySelectorAll(".ta-bars")).toHaveLength(1);
});

test("under reduced motion the notes and bars show at once", async () => {
  await noted(NOTED);
  expect(notes()).toHaveLength(1);
  expect(card()!.querySelector(".ta-bars")).not.toBeNull();
});

test("Dismiss clears the takeaway, and its notes leave with the card", async () => {
  await noted(NOTED);
  expect(notes()).toHaveLength(1);
  await press(document.querySelector('[data-eid="agent.takeaway.dismiss"]')!);
  expect(posted).toEqual([{ path: "/verb/ui/takeaway", body: { desk: "d1", at_utc: 1_000 } }]);
  queryClient.setQueryData(["read", "desk/d1/takeaway"], UNSET);
  await until(() => card() === null);
  expect(notes()).toHaveLength(0);
});

const attention = () => document.querySelectorAll<HTMLElement>('[data-eid="agent.attention"]');

test("a working turn draws one rim at the box of the pane its latest call worked in", async () => {
  canvas();
  desk!.querySelector<HTMLElement>(".pane")!.getBoundingClientRect = () => new DOMRect(10, 20, 300, 200);
  await mount(UNSET, "d1", { ...LIVE, at: { pane: 2, wrote: false, call: 0 } });
  expect(attention()).toHaveLength(1);
  expect(attention()[0]!.style.cssText).toContain("left: 10px");
  expect(attention()[0]!.style.cssText).toContain("width: 300px");
  expect(attention()[0]!.hasAttribute("data-wrote")).toBe(false);
});

test("a write's rim carries data-wrote", async () => {
  canvas();
  await mount(UNSET, "d1", { ...LIVE, at: { pane: 2, wrote: true, call: 0 } });
  expect(attention()).toHaveLength(1);
  expect(attention()[0]!.hasAttribute("data-wrote")).toBe(true);
});

test("no rim without a working turn, without a worked-in pane, or over a pane the layout lacks", async () => {
  canvas();
  await mount(UNSET, "d1", { ...LIVE, live: false, at: { pane: 2, wrote: false, call: 0 } });
  expect(attention()).toHaveLength(0);
  await mount(UNSET, "d1", { ...LIVE, at: null });
  expect(attention()).toHaveLength(0);
  await mount(UNSET, "d1", { ...LIVE, at: { pane: 9, wrote: false, call: 0 } });
  expect(attention()).toHaveLength(0);
});

test("the spotlight's sheet leaves with it", async () => {
  const { act } = await import("react");
  const { createRoot } = await import("react-dom/client");
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(<Spotlight panes={[1]} />));
  expect(spot()).not.toBeNull();
  await act(async () => root.unmount());
  expect(spot()).toBeNull();
});

test("the spotlight's dim is light", async () => {
  const host = await mountIn(<Spotlight panes={[1]} />);
  expect(host.querySelector("style")).toBeNull();
  expect(spot()).toContain("brightness(.82)");
});

test("two successive writes on one pane re-key the pulse", async () => {
  canvas();
  const Writes = () => {
    const [call, setCall] = useState(0);
    return (
      <QueryClientProvider client={queryClient}>
        <Takeaway deskId="d1" turn={{ ...LIVE, at: { pane: 2, wrote: true, call } }} onShow={onShow} onOpen={() => {}} />
        <button type="button" data-eid="test.next" onClick={() => setCall(call + 1)} />
      </QueryClientProvider>
    );
  };
  islandReads();
  queryClient.setQueryData(["read", "desk/d1/takeaway"], UNSET);
  await mountIn(<Writes />);
  const first = attention()[0]!.querySelector("i");
  expect(first).not.toBeNull();
  await press(document.querySelector('[data-eid="test.next"]')!);
  const second = attention()[0]!.querySelector("i");
  expect(second).not.toBeNull();
  expect(second).not.toBe(first);
});
