// The conversation is one child of the frame wherever it is drawn or hidden: floating, placed over its `agent` pane,
// floated again by the pane's Float, under a page, behind an inactive tab and across a layout switch, `Frame` adds or
// removes no node for it and its transcript stays the same element.
import { registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";
import type { Dir, LayoutNode, Node as Split } from "@taji/kit/shell/layout";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

type Frames = (event: string, data: unknown) => void;
const subscriptions: { session: string; onFrame: Frames }[] = [];
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (session: string, onFrame: Frames) => void subscriptions.push({ session, onFrame }) }));
// The frame's bars and dock read half the kernel; this file is about the conversation's place.
const at = (spec: string) => Bun.resolveSync(spec, import.meta.dir);
// The left bar's New conversation is its `onChat`.
let onChat: (ask: null) => void = () => {};
await mockModule(at("../shell/LeftBar"), () => ({ default: (props: { onChat: typeof onChat }) => {
    onChat = props.onChat;
    return null;
  },
  useBar: () => ({ drawer: false, shown: false, toggle() {}, close() {} }) }));
await mockModule(at("../shell/Toolbar"), () => ({ default: () => null }));
// The dock's Agent app is its `onAgent`.
let onAgent: () => void = () => {};
await mockModule(at("../shell/Dock"), () => ({ default: (props: { onAgent: typeof onAgent }) => {
    onAgent = props.onAgent;
    return null;
  } }));
await mockModule(at("../trade/Ticket"), () => ({ default: () => null }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
// The window's own client: a layout act's cache update lands in it.
const { keep, setting } = await import("@taji/plugin");
const { queryClient: client } = await import("@taji/plugin/window");
const { agentPane } = await import("./plugin");
const { default: Approvals } = await import("../shell/Approvals");
host.register([{ id: "place-stub", commands: { "chart.wantSelected@1": () => {} }, panes: [agentPane, { kind: "chart", label: "Chart", Icon: () => <i />, Body: () => <i data-eid="chart.body" /> }] }]);
const { default: Frame } = await import("../shell/Frame");

const PATH = "desk/d/layout";
const stack = (panes: number[]): Split => ({ stack: { panes, active: panes[0]! } });
const split = (id: number, dir: Dir, a: Split, b: Split): Split => ({ split: { id, dir, at: 12, a, b } });
const layout = (root: Split, kinds: Record<number, string>): LayoutNode =>
  ({ layout: { kind: "tree", value: { root, focused: 1 } }, panes: Object.entries(kinds).map(([id, kind]) => ({ paneId: Number(id), kind })), popup: null, chart_pane_id: 1, sync: {} }) as unknown as LayoutNode;
const CHART = layout(stack([1]), { 1: "chart" });
const BESIDE = layout(split(10, "row", stack([1]), stack([2])), { 1: "chart", 2: "agent" });
// The `agent` pane a tab behind the chart.
const TABBED = layout(stack([1, 2]), { 1: "chart", 2: "agent" });
// Another layout of the desk, picked: two charts, no `agent` pane.
const OTHER = layout(split(20, "col", stack([5]), stack([6])), { 5: "chart", 6: "chart" });

/** The frame on desk `d` over `first`, `taji.agent` at `at`; `look` runs with the conversation, then asserts that no
 *  `.agent` node was added to or removed from the frame on the way. */
async function frameOver(first: LayoutNode, at: "float" | "", look: (it: { conversation: HTMLElement; lay: (node: LayoutNode) => Promise<void>; view: (view: "desk" | "connections") => Promise<void>; settle: () => Promise<void> }) => Promise<void>) {
  const fake = (async (url: string) => {
    // A layout act rereads the layout: the cache's own.
    if (String(url).endsWith(`/read/${PATH}`)) return Response.json(client.getQueryData(["read", PATH]));
    if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
    return new Response(JSON.stringify(String(url).endsWith("agent/start") ? { session: "s1", agent: "claude", config: [] } : {}), { status: 200 });
  }) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  client.setQueryData(["read", "agent/chats/d"], []);
  client.setQueryData(["read", PATH], first);
  keep("taji.agent", at);
  const mount = document.body.appendChild(document.createElement("div"));
  mount.className = "app";
  const root = createRoot(mount);
  // Reads stay held here, so no fetch count says "done": three timer turns carry a verb's answer and the cache's notice of it to the render.
  const settle = () => {
    let turns = 0;
    return until(() => ++turns >= 3);
  };
  const draw = async (view: "desk" | "connections") => {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view={view} onView={() => {}} undecided={false} refused={null} />
          <Approvals />
        </QueryClientProvider>,
      ),
    );
    await settle();
  };
  try {
    await draw("desk");
    const frame = mount.querySelector(".frame")!;
    const conversation = frame.querySelector<HTMLElement>(':scope > [data-eid="agent"]')!;
    const touched: Node[] = [];
    const observer = new MutationObserver((records) => records.forEach((one) => touched.push(...one.addedNodes, ...one.removedNodes)));
    observer.observe(frame, { childList: true });
    const lay = async (node: LayoutNode) => {
      await act(async () => client.setQueryData(["read", PATH], node));
      await settle();
      expect(frame.querySelector(':scope > [data-eid="agent"]')).toBe(conversation);
    };
    await look({ conversation, lay, view: draw, settle });
    expect(frame.querySelector(':scope > [data-eid="agent"]')).toBe(conversation);
    expect(observer.takeRecords().flatMap((one) => [...one.addedNodes, ...one.removedNodes]).concat(touched).filter((node) => (node as Element).matches?.(".agent"))).toEqual([]);
    observer.disconnect();
  } finally {
    [globalThis.fetch, window.fetch] = prev;
    await act(async () => root.unmount());
    mount.remove();
  }
}

const floats = (conversation: HTMLElement) => {
  expect(conversation.dataset.place).toBeUndefined();
  expect(conversation.style.visibility).toBe("");
  expect(conversation.inert).toBe(false);
  expect(conversation.querySelector(".cp-head")).not.toBeNull();
};
const hidden = (conversation: HTMLElement) => {
  expect(conversation.dataset.place).toBeUndefined();
  expect(conversation.style.visibility).toBe("hidden");
  expect(conversation.inert).toBe(true);
};

test("kept floating: placed over a shown pane, floating under a page, behind a tab, after the pane's Float and a layout switch; one transcript", async () => {
  await frameOver(CHART, "float", async ({ conversation, lay, view, settle }) => {
    // The desk's chat started on show; its turn's text in the transcript.
    expect(subscriptions.map((one) => one.session)).toEqual(["s1"]);
    await act(async () => subscriptions[0]!.onFrame("update", { update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Reading the tape" } } }));
    await settle();
    const transcript = conversation.querySelector('[data-slot="aui_thread-viewport"]')!;
    expect(transcript.textContent).toContain("Reading the tape");
    floats(conversation);
    expect(conversation.querySelector('[data-eid="agent.place"]')).not.toBeNull();

    await lay(BESIDE);
    expect(conversation.dataset.place).toBe("pane");
    // Placed, its acts are the pane's: no head of its own, the switcher and Float in the host's.
    expect(conversation.querySelector(".cp-head")).toBeNull();
    const pane = () => document.querySelector('[data-pane-id="2"]')!;
    expect(pane().querySelector('[data-eid="agent.slot"]')).not.toBeNull();
    expect(pane().querySelector('.pane-head [data-eid="agent.switch"]')).not.toBeNull();

    await view("connections");
    floats(conversation);
    await view("desk");
    expect(conversation.dataset.place).toBe("pane");

    await lay(TABBED);
    floats(conversation);

    await lay(BESIDE);
    await act(async () => pane().querySelector<HTMLElement>('[data-eid="agent.float"]')!.click());
    await settle();
    expect(document.querySelector('[data-pane-id="2"]')).toBeNull();
    floats(conversation);

    await lay(BESIDE);
    expect(conversation.dataset.place).toBe("pane");
    await lay(OTHER);
    floats(conversation);
    expect(conversation.querySelector('[data-slot="aui_thread-viewport"]')).toBe(transcript);
  });
});

test("kept hidden: shown only over a shown pane, hidden and inert otherwise, and New conversation floats it over a page", async () => {
  await frameOver(BESIDE, "", async ({ conversation, lay, view, settle }) => {
    expect(conversation.dataset.place).toBe("pane");
    const transcript = conversation.querySelector('[data-slot="aui_thread-viewport"]')!;
    await lay(OTHER);
    hidden(conversation);
    await lay(BESIDE);
    expect(conversation.dataset.place).toBe("pane");
    await lay(TABBED);
    hidden(conversation);
    await lay(BESIDE);
    await view("connections");
    hidden(conversation);

    await act(async () => onChat(null));
    await settle();
    floats(conversation);
    expect(conversation.querySelector('[data-slot="aui_thread-viewport"]')).toBe(transcript);
  });
});

const PARKED = { id: "a", route: "trading/orders/equity/place", body: {}, account: null, act: "buy AAPL", summary: "buy AAPL", preview: null, state: "pending", parked_at: 1_700_000_000, expires_at: 4_102_444_800, agent: { session: "s1", agent: "claude", name: "Claude Code" }, why: "Yours.", origin: [], pane: null, stakes: { verb: "Place order", sentence: "Buy 1 AAPL at market", side: "paper", standing: false, notional: null, buying_power_pct: null, stops: [], risk: null, fee: null, rationale: null, details: [] } };

test("the approvals tile docks under the drawn conversation's head and returns under the canvas when it hides, said once", async () => {
  client.setQueryData(["read", "approvals"], [PARKED]);
  await frameOver(CHART, "float", async ({ conversation, lay, settle }) => {
    const tiles = () => document.querySelectorAll('[data-eid="approvals"]');
    const said = document.querySelector('[data-eid="approvals.said"]')!;
    let lines = 0;
    new MutationObserver((records) => (lines += records.reduce((n, one) => n + one.addedNodes.length, 0))).observe(said, { childList: true });
    const gates = conversation.querySelector(".cp-gates")!;
    expect(gates.previousElementSibling).toBe(conversation.querySelector(".cp-head"));
    expect(tiles()).toHaveLength(1);
    expect(gates.contains(tiles()[0]!)).toBe(true);

    await lay(BESIDE);
    expect(conversation.dataset.place).toBe("pane");
    expect(gates.contains(tiles()[0]!)).toBe(true);

    // Hidden: no conversation drawn, so the tile is the canvas's.
    await act(async () => keep("taji.agent", ""));
    await lay(OTHER);
    hidden(conversation);
    expect(tiles()).toHaveLength(1);
    expect(conversation.contains(tiles()[0]!)).toBe(false);

    await act(async () => keep("taji.agent", "float"));
    await settle();
    expect(gates.contains(tiles()[0]!)).toBe(true);
    expect(lines).toBe(0);
    expect(said.textContent).toBe("Place order: Buy 1 AAPL at market");
  });
  client.setQueryData(["read", "approvals"], []);
});

test("Place as pane clears the float: the pane's close hides the conversation instead of floating it", async () => {
  await frameOver(CHART, "float", async ({ conversation, lay, settle }) => {
    await act(async () => conversation.querySelector<HTMLElement>('[data-eid="agent.place"]')!.click());
    await settle();
    expect(setting("taji.agent", "float")).toBe("");

    await lay(BESIDE);
    expect(conversation.dataset.place).toBe("pane");
    await act(async () => document.querySelector<HTMLElement>('[data-pane-id="2"] [data-eid="pane.close"]')!.click());
    await settle();
    await lay(CHART);
    hidden(conversation);
  });
});

test("the dock's Agent app with no pane drawn: a click floats the hidden conversation, the next hides it", async () => {
  await frameOver(CHART, "", async ({ conversation, settle }) => {
    hidden(conversation);
    await act(async () => onAgent());
    await settle();
    floats(conversation);
    expect(setting("taji.agent", "")).toBe("float");
    await act(async () => onAgent());
    await settle();
    hidden(conversation);
    expect(setting("taji.agent", "float")).toBe("");
  });
});

test("the thread's footer, found by its slot, is the docked column's floor: its height is `--cp-need`", async () => {
  await frameOver(CHART, "float", async ({ conversation }) => {
    expect(conversation.querySelector('[data-slot="aui_thread-viewport-footer"]')).not.toBeNull();
    expect(conversation.querySelector<HTMLElement>(".cp-body")!.style.getPropertyValue("--cp-need")).toBe("0px");
  });
});
