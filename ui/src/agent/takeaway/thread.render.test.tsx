// The working card and the turn it draws: `Thread`'s head and rows, and `useTurn` following a desk's busy hand's chat by
// subscription with the float closed, through its hush, with no `agent/start`.
import { fakeTimers } from "@taji/kit/test/clock";
import { mountIn, played, registerDom, until } from "@taji/kit/test/dom";
import { beforeEach, expect, jest, mock, test } from "bun:test";
import type { Hand } from "../../link/flows";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
// happy-dom's Web Animations reject a cancelled one's `finished`, which nothing awaits: motion's own frame loop instead.
delete (Element.prototype as { animate?: unknown }).animate;

const CHATS = [{ session: "s1", agent: "claude", title: null, at: null, pinned: false }];
const reads: string[] = [];
const posted: string[] = [];
globalThis.fetch = (async (url: string) => {
  const path = String(url);
  if (path === "/verb/agent/start") return posted.push(path), Response.json({ session: "s9" });
  if (path.startsWith("/verb/")) return posted.push(path), Response.json({});
  reads.push(path);
  return path === "/read/agent/chats/a" ? Response.json(CHATS) : new Promise<Response>(() => {});
}) as unknown as typeof fetch;

const opened: { session: string; onFrame: (event: string, data: unknown) => void }[] = [];
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (session: string, onFrame: (event: string, data: unknown) => void) => void opened.push({ session, onFrame }) }));
const { act, useState } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Chat } = await import("../Chat");
const { Thread, useTurn } = await import("./Thread");
const { Island, default: Takeaway } = await import("./Takeaway");
const { working } = await import("./working");
const { HUSH_MS } = await import("./turn");
type Turn = import("./turn").Turn;
type ChatAsk = import("../chats").ChatAsk;

const hand = (session: string, state: Hand["state"], why: string | null = null): Hand => ({ session, agent: "claude", name: "Claude Code", state, why, last: null, flow: null });
const hands = (...held: Hand[]) => act(async () => void queryClient.setQueryData(["read", "agent"], { hands: held }));
const frame = (event: string, data: unknown) => act(async () => opened.at(-1)!.onFrame(event, data));
const update = (update: object) => frame("update", { sessionId: "s1", update });

let turn!: Turn;
const Probe = () => {
  turn = useTurn("a");
  return turn.live && turn.row ? <Thread turn={turn} onOpen={() => {}} /> : null;
};
async function follow(held: Hand[], chatAsk: ChatAsk | null = null) {
  queryClient.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  queryClient.setQueryData(["read", "agent/chats/a"], CHATS);
  queryClient.setQueryData(["read", "agent"], { hands: held });
  queryClient.setQueryData(["read", "desk/a/layout"], { layout: { kind: "empty" }, popup: null, chart_pane_id: 1, sync: {}, panes: [{ paneId: 1, kind: "chart" }] });
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Chat deskId="a" chatAsk={chatAsk}>
        <Probe />
      </Chat>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  queryClient.clear();
  reads.length = posted.length = opened.length = 0;
});

const section = () => document.querySelector<HTMLElement>('[data-eid="agent.thread"]')!;
const rowEls = () => [...section().querySelectorAll<HTMLElement>(".ta-row")];

test("the card heads Agent and the ask; a running row draws dots, a done one a check; a new row keeps the last, leaving, with neither dots nor an eid", async () => {
  let set!: (turn: Turn) => void;
  const Held = () => {
    const [shown, setShown] = useState<Turn>({ live: true, ask: "Where is support?", row: { text: "Reading bars", running: true }, lit: [], wrote: [], at: null, answered: false, sourced: false, images: [], chat: null });
    set = setShown;
    return <Thread turn={shown} onOpen={() => {}} />;
  };
  await mountIn(<Held />);
  expect(section().getAttribute("aria-label")).toBe("Agent's progress");
  expect([...section().querySelector(".ta-head")!.children].map((one) => one.textContent)).toEqual(["Agent", "Where is support?"]);
  const [row] = rowEls();
  expect(row!.dataset.eid).toBe("agent.thread.row");
  expect(row!.hasAttribute("data-running")).toBe(true);
  expect(row!.querySelector(".cp-dots")).not.toBeNull();
  expect(row!.querySelector("svg")).toBeNull();

  await act(async () => set({ live: true, ask: "Where is support?", row: { text: "Reading bars", running: false }, lit: [], wrote: [], at: null, answered: false, sourced: false, images: [], chat: null }));
  expect(rowEls()).toHaveLength(1);
  expect(rowEls()[0]!.querySelector(".cp-dots")).toBeNull();
  expect(rowEls()[0]!.querySelector("svg")).not.toBeNull();

  await act(async () => set({ live: true, ask: "Where is support?", row: { text: "Finding the walls", running: true }, lit: [], wrote: [], at: null, answered: false, sourced: false, images: [], chat: null }));
  const [gone, now] = rowEls();
  expect(gone!.textContent).toBe("Reading bars");
  expect(gone!.hasAttribute("data-gone")).toBe(true);
  expect(gone!.getAttribute("aria-hidden")).toBe("true");
  expect(gone!.dataset.eid).toBeUndefined();
  expect(gone!.querySelector(".cp-dots")).toBeNull();
  expect(now!.textContent).toBe("Finding the walls");
  expect(now!.dataset.eid).toBe("agent.thread.row");
  expect(section().querySelectorAll('[data-eid="agent.thread.row"]')).toHaveLength(1);
});

test("with the float closed, the turn follows the desk's working hand's chat by its frames, with no start, and folds HUSH_MS after it ends", async () => {
  await follow([hand("s1", "working")]);
  expect(opened.map((one) => one.session)).toEqual(["s1"]);
  await frame("open", {});
  await frame("replayed", {});
  await frame("prompt", { text: "Where is support?", mentions: [] });
  await update({ sessionUpdate: "plan", entries: [{ content: "Reading bars", status: "in_progress", priority: "medium" }] });
  expect(turn).toMatchObject({ live: true, ask: "Where is support?", row: { text: "Reading bars", running: true }, lit: [], answered: false, chat: { session: "s1", agent: "claude" } });

  await update({ sessionUpdate: "tool_call", toolCallId: "r", title: "mcp__taji__read", status: "completed", rawInput: { route: "read/desk/a/chart/1/indicators" } });
  expect(turn.lit).toEqual([1]);
  await update({ sessionUpdate: "tool_call", toolCallId: "t", title: "mcp__taji__call", status: "completed", rawInput: { route: "verb/ui/takeaway", body: {} } });
  expect(turn.answered).toBe(true);

  await hands(hand("s1", "done"));
  // The hush on a fake clock: a wall clock read after the act that arms it drifts by that act's length on a loaded machine.
  fakeTimers();
  try {
    await frame("done", { stopReason: "end_turn" });
    expect(turn.live).toBe(true);
    await act(async () => void jest.advanceTimersByTime(HUSH_MS - 1));
    expect(turn.live).toBe(true);
    await act(async () => void jest.advanceTimersByTime(1));
    expect(turn.live).toBe(false);
  } finally {
    jest.useRealTimers();
  }
  expect(posted).not.toContain("/verb/agent/start");
});

test("a token that moves nothing the card draws leaves its turn as it was", async () => {
  await follow([hand("s1", "working")]);
  await frame("open", {});
  await frame("replayed", {});
  await frame("prompt", { text: "Where is support?", mentions: [] });
  await update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "At" } });
  const before = turn;
  await update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: " 512" } });
  expect(turn).toMatchObject({ live: true, ask: "Where is support?" });
  expect(Object.is(turn, before)).toBe(true);
});

test("the turn names the panes its posts wrote, one the layout has not told of yet included, and still does once it is over", async () => {
  await follow([hand("s1", "working")]);
  await frame("open", {});
  await frame("replayed", {});
  await frame("prompt", { text: "Show me flow", mentions: [] });
  const text = JSON.stringify({ node: "desk/a/layout", pane_ids: [9] });
  await update({ sessionUpdate: "tool_call", toolCallId: "t", title: "mcp__taji__call", status: "completed", rawInput: { route: "verb/desk/a/layout/add_pane", body: { kind: "taji.view" } }, content: [{ type: "content", content: { type: "text", text } }] });
  expect(turn).toMatchObject({ live: true, lit: [], wrote: [9] });
  await frame("done", {});
  await hands(hand("s1", "done"));
  expect(turn.wrote).toEqual([9]);
});

test("the card counts as on screen until it has faded out, not from the render its turn's row goes", async () => {
  let set!: (turn: Turn) => void;
  const live: Turn = { live: true, ask: "Where is support?", row: { text: "Reading bars", running: true }, lit: [], wrote: [], at: null, answered: false, sourced: false, images: [], chat: null };
  const Held = () => {
    const [shown, setShown] = useState<Turn>(live);
    set = setShown;
    return <QueryClientProvider client={queryClient}><Takeaway deskId="a" turn={shown} onShow={() => {}} onOpen={() => {}} /></QueryClientProvider>;
  };
  await mountIn(<Held />);
  expect(working()).toBe(true);
  await played(() => section().style.opacity === "1");
  await act(async () => set({ ...live, row: null }));
  expect(section()).not.toBeNull();
  expect(working()).toBe(true);
  await played(() => document.querySelector('[data-eid="agent.thread"]') === null);
  expect(working()).toBe(false);
});

test("a hand asking while its chat runs no turn is not live", async () => {
  await follow([hand("s1", "asking")]);
  await until(() => true);
  expect(turn.live).toBe(false);
});

test("a working hand on a session the cached chats lack rereads them once", async () => {
  await follow([hand("s1", "done"), hand("s2", "working")]);
  await until(() => reads.includes("/read/agent/chats/a"));
  await hands(hand("s1", "done"), hand("s2", "working"));
  await until(() => true);
  expect(reads.filter((one) => one === "/read/agent/chats/a")).toHaveLength(1);
  expect(opened).toHaveLength(0);
});

test("the turn names the chat it draws: the open <Chat>'s session, else the followed one, else none", async () => {
  await follow([hand("s1", "done")]);
  expect(turn.chat).toBeNull();
  document.body.innerHTML = "";
  await follow([hand("s1", "done")], { desk: "a", agent: "claude", session: "s9" });
  await until(() => turn.chat !== null);
  expect(turn.chat).toEqual({ session: "s9", agent: "claude" });
});

test("a running turn whose hand asks reads what it waits on, with neither dots nor a check", async () => {
  await follow([hand("s1", "working")]);
  await frame("open", {});
  await frame("replayed", {});
  await frame("prompt", { text: "Commit it?", mentions: [] });
  await hands(hand("s1", "asking", "commit"));
  await until(() => turn.row?.waiting === true);
  expect(turn).toMatchObject({ live: true, row: { text: "Waiting for you · commit", running: false, waiting: true } });
  const [row] = rowEls();
  expect(row!.textContent).toBe("Waiting for you · commit");
  expect(row!.hasAttribute("data-waiting")).toBe(true);
  expect(row!.querySelector(".cp-dots")).toBeNull();
  expect(row!.querySelector("svg")).toBeNull();
});

test("the working card's open button, named and reachable by Tab, opens the conversation on the chat it follows", async () => {
  const asked: unknown[] = [];
  queryClient.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  queryClient.setQueryData(["read", "agent/chats/a"], CHATS);
  queryClient.setQueryData(["read", "agent"], { hands: [hand("s1", "working")] });
  queryClient.setQueryData(["read", "desk/a/layout"], { layout: { kind: "empty" }, popup: null, chart_pane_id: 1, sync: {}, panes: [{ paneId: 1, kind: "chart" }] });
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Chat deskId="a">
        <Island deskId="a" conversation={false} onChat={(ask) => void asked.push(ask)} onShow={() => {}} />
      </Chat>
    </QueryClientProvider>,
  );
  await frame("open", {});
  await frame("replayed", {});
  await frame("prompt", { text: "Where is support?", mentions: [] });
  await update({ sessionUpdate: "plan", entries: [{ content: "Reading bars", status: "in_progress", priority: "medium" }] });
  await until(() => document.querySelector('[data-eid="agent.thread.open"]') !== null);
  const open = document.querySelector<HTMLButtonElement>('[data-eid="agent.thread.open"]')!;
  expect(open.tagName).toBe("BUTTON");
  expect(open.tabIndex).toBe(0);
  expect(open.disabled).toBe(false);
  // Its name holds its visible word, so a voice command naming what is seen reaches it (WCAG 2.5.3).
  expect(open.getAttribute("aria-label")).toBe("Agent, open the conversation");
  expect(open.getAttribute("aria-label")!.startsWith(open.textContent!)).toBe(true);
  await act(async () => open.click());
  expect(asked).toEqual([{ desk: "a", agent: "claude", session: "s1" }]);
  expect(posted).not.toContain("/verb/agent/start");
});

const sourcesNode = (over: object = {}) => ({
  desk: "a",
  items: [
    { name: "TradingView", image: 0, parts: ["Chart layout · 14 parts", "Drawing tools · 110"] },
    { name: "Thinkorswim", image: 9, parts: ["Active Trader ladder"] },
  ],
  chat: { session: "s1", agent: "claude", name: "Claude Code" },
  at_utc: 1,
  ...over,
});
const PIC = { mimeType: "image/png", data: "AAAA" };
async function sourced(node: object, post = true) {
  queryClient.setQueryData(["read", "ui/sources"], node);
  queryClient.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  queryClient.setQueryData(["read", "agent/chats/a"], CHATS);
  queryClient.setQueryData(["read", "agent"], { hands: [hand("s1", "working")] });
  queryClient.setQueryData(["read", "desk/a/layout"], { layout: { kind: "empty" }, popup: null, chart_pane_id: 1, sync: {}, panes: [{ paneId: 1, kind: "chart" }] });
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Chat deskId="a">
        <Island deskId="a" conversation={false} onChat={() => {}} onShow={() => {}} />
      </Chat>
    </QueryClientProvider>,
  );
  await frame("open", {});
  await frame("replayed", {});
  await frame("prompt", { text: "Read my tools", mentions: [], images: [PIC] });
  await update({ sessionUpdate: "plan", entries: [{ content: "Reading TradingView", status: "in_progress", priority: "medium" }] });
  if (post) await update({ sessionUpdate: "tool_call", toolCallId: "s", title: "mcp__taji__call", status: "completed", rawInput: { route: "verb/ui/sources", body: {} } });
  await until(() => document.querySelector('[data-eid="agent.thread"]') !== null);
}
const cards = () => [...document.querySelectorAll<HTMLElement>('[data-eid="agent.source"]')];

test("a sourced turn on the node's desk and chat draws a card per tool: its indexed picture, name and parts; a bad index draws the blank well", async () => {
  await sourced(sourcesNode());
  const list = document.querySelector('[data-eid="agent.sources"]')!;
  expect(list.getAttribute("aria-label")).toBe("Sources read");
  expect(cards()).toHaveLength(2);
  const [first, second] = cards();
  const img = first!.querySelector("img")!;
  expect(img.getAttribute("alt")).toBe("TradingView's screen");
  expect(img.getAttribute("src")).toBe("data:image/png;base64,AAAA");
  expect(first!.textContent).toContain("TradingView");
  expect([...first!.querySelectorAll(".ta-part")].map((one) => one.textContent)).toEqual(["Chart layout · 14 parts", "Drawing tools · 110"]);
  expect(first!.querySelectorAll(".ta-part svg")).toHaveLength(2);
  expect(second!.querySelector("img")).toBeNull();
  expect(second!.querySelector(".ta-well")).not.toBeNull();
  expect(second!.textContent).toContain("Thinkorswim");
});

test("no cards for another desk", async () => {
  await sourced(sourcesNode({ desk: "b" }));
  expect(cards()).toHaveLength(0);
});

test("no cards for another chat", async () => {
  await sourced(sourcesNode({ chat: { session: "s2", agent: "claude", name: "Claude Code" } }));
  expect(cards()).toHaveLength(0);
});

test("no cards for a turn that posted no sources", async () => {
  await sourced(sourcesNode(), false);
  expect(cards()).toHaveLength(0);
});
