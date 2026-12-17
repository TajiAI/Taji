// The agent chip's Started by Taji: its unread count, a row opening its chat on its desk, a skipped row's reason, a running
// row's live standing, and no section with no rows.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import type { Hand } from "../link/flows";
import type { Wake, WakeLog } from "./Wakes";
import type { ChatAsk } from "./chats";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { default: AgentChip } = await import("../shell/AgentChip");

const posts: { path: string; body: unknown }[] = [];
const real = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) posts.push({ path: url.slice("/verb/".length), body: JSON.parse(String(init?.body ?? "{}")) });
    return Response.json({});
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const NOW = Math.floor(Date.now() / 1000);
const wake = (over: Partial<Wake>): Wake => ({
  id: "a1",
  kind: "watch",
  subject: "desk/d1/watches/w1",
  title: "NVDA crossed 190",
  at_utc: NOW - 120,
  desk: "d1",
  agent: "claude",
  session: "s1",
  state: "done",
  why: null,
  read: false,
  folded: 0,
  ...over,
});
const log = (rows: Wake[]): WakeLog => ({ rows, unread: rows.filter((row) => !row.read).length });

async function opened(wakes: WakeLog, hands: Hand[] = []) {
  document.body.innerHTML = "";
  posts.length = 0;
  const asks: (ChatAsk | null)[] = [];
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent"], { hands });
  client.setQueryData(["read", "agent/adapters"], []);
  client.setQueryData(["read", "agent/wakes"], wakes);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Toolbar.Root>
          <AgentChip deskId="d1" onChat={(ask) => void asks.push(ask)} />
        </Toolbar.Root>
      </QueryClientProvider>,
    ),
  );
  const chip = document.querySelector<HTMLButtonElement>('[data-eid="toolbar.agent"]');
  if (chip) await act(async () => chip.click());
  return { chip, asks, section: () => document.querySelector<HTMLElement>('[data-eid="toolbar.agent.wakes"]'), cleanup: () => act(async () => root.unmount()) };
}

test("the chip shows itself for an unread wake alone, its count named", async () => {
  const { chip, cleanup } = await opened(log([wake({}), wake({ id: "a2" }), wake({ id: "a3", read: true })]));
  expect(chip!.querySelector('[aria-label="2 unread"]')!.textContent).toBe("2");
  await cleanup();
});

test("a row on another desk switches to it, posts its read and asks for its chat", async () => {
  const { section, asks, cleanup } = await opened(log([wake({ id: "b7", desk: "d2", session: "s9", agent: "codex" })]));
  await act(async () => section()!.querySelector<HTMLButtonElement>('button[data-eid="toolbar.agent.wake"]')!.click());
  await until(() => asks.length > 0);
  expect(posts).toEqual([
    { path: "agent/wakes/read", body: { ids: ["b7"] } },
    { path: "desk/d2/switch", body: {} },
  ]);
  expect(asks).toEqual([{ desk: "d2", agent: "codex", session: "s9" }]);
  await cleanup();
});

test("Mark all read posts every row's read", async () => {
  const { cleanup } = await opened(log([wake({})]));
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="toolbar.agent.wakes.read"]')!.click());
  expect(posts).toEqual([{ path: "agent/wakes/read", body: {} }]);
  await cleanup();
});

test("a skipped row says why and is no button", async () => {
  const why = "No agent is set up to start.";
  const { section, cleanup } = await opened(log([wake({ state: "skipped", why, session: null, agent: null, desk: null })]));
  const row = section()!.querySelector<HTMLElement>('[data-eid="toolbar.agent.wake"]')!;
  expect(row.tagName).toBe("DIV");
  expect(row.textContent).toContain("Not started");
  expect(row.querySelector(".wakes-why")!.textContent).toBe(why);
  await cleanup();
});

test("a running row shows its hand's live standing, and folded events their count", async () => {
  const hands: Hand[] = [{ session: "s1", agent: "claude", name: "Claude Code", state: "asking", why: null, last: null, flow: null }];
  const { section, cleanup } = await opened(log([wake({ state: "running", folded: 2 })]), hands);
  const row = section()!.querySelector<HTMLElement>('[data-eid="toolbar.agent.wake"]')!;
  expect(row.querySelector(".hand-thread")!.getAttribute("data-state")).toBe("asking");
  expect(row.textContent).toContain("+2 more");
  await cleanup();
});

test("no rows draw no section", async () => {
  const hands: Hand[] = [{ session: "s1", agent: "claude", name: "Claude Code", state: "working", why: null, last: null, flow: null }];
  const { section, cleanup } = await opened(log([]), hands);
  expect(section()).toBeNull();
  await cleanup();
});
