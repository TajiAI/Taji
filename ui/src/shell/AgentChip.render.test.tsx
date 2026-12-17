import { expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import type { Hand } from "../link/flows";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { default: AgentChip } = await import("./AgentChip");

const hand = (over: Partial<Hand>): Hand => ({ session: "s1", agent: "claude", name: "Claude Code", state: "working", why: null, last: null, flow: null, ...over });
const ADAPTERS = (last: boolean) => [
  { id: "claude", name: "Claude Code", installed: true, why: null, last },
  { id: "codex", name: "Codex", installed: true, why: null, last: false },
];
// The kernel serves `hands` from a later task: a read without it has none.
const AGENT = { first_at: null, bridge: null, platforms: null };

async function mounted(reads: Record<string, unknown>, onChat = () => {}) {
  document.body.innerHTML = "";
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  for (const [path, answer] of Object.entries(reads)) client.setQueryData(["read", path], answer);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Toolbar.Root>
          <AgentChip deskId="d1" onChat={onChat} />
        </Toolbar.Root>
      </QueryClientProvider>,
    ),
  );
  return { chip: host.querySelector<HTMLButtonElement>('[data-eid="toolbar.agent"]'), cleanup: () => act(async () => root.unmount()) };
}

test("absent while no agent was ever connected and none holds a chat", async () => {
  const { chip, cleanup } = await mounted({ agent: AGENT, "agent/adapters": ADAPTERS(false) });
  expect(chip).toBeNull();
  await cleanup();
});

test("with no hand, the connected agent's quiet mark and name", async () => {
  const { chip, cleanup } = await mounted({ agent: AGENT, "agent/adapters": ADAPTERS(true) });
  expect(chip!.querySelector(".hand-quiet")!.textContent).toBe("Claude Code");
  expect(chip!.querySelector(".spin, .hand-dot")).toBeNull();
  await cleanup();
});

test("the first hand's name and label, the button named by the words it shows", async () => {
  const hands = [hand({ state: "needs_you", why: "Paste the bot token." }), hand({ session: "s2", agent: "codex", name: "Codex" })];
  const { chip, cleanup } = await mounted({ agent: { ...AGENT, hands }, "agent/adapters": ADAPTERS(false) });
  // Named by its content, so a name the chip shows cannot drift from it.
  expect(chip!.hasAttribute("aria-label")).toBe(false);
  expect(chip!.querySelector(".hand-chip")!.textContent).toBe("Claude CodeWaiting on you");
  expect(chip!.textContent).not.toContain("Codex");
  await cleanup();
});

test("the popover is labelled and holds a strip per hand, each Show chat and Open chat opening the panel", async () => {
  const hands = [hand({ state: "failed", why: "The browser tool lost its connection." }), hand({ session: "s2", agent: "codex", name: "Codex", state: "working", last: { text: "Reading", at_utc: 0 } })];
  let chats = 0;
  const { chip, cleanup } = await mounted({ agent: { ...AGENT, hands }, "agent/adapters": ADAPTERS(true) }, () => void chats++);
  await act(async () => chip!.click());
  const pop = document.body.querySelector<HTMLElement>('[data-eid="toolbar.agent.popup"]')!;
  const title = document.getElementById(pop.getAttribute("aria-labelledby")!);
  expect(title!.textContent).toBe("Agent");
  const strips = [...pop.querySelectorAll<HTMLElement>('[data-eid="hand"]')];
  expect(strips.map((one) => one.getAttribute("data-state"))).toEqual(["failed", "working"]);
  expect(strips[0]!.textContent).toContain("The browser tool lost its connection.");
  expect(strips[1]!.textContent).toContain("Reading");
  await act(async () => strips[0]!.querySelector<HTMLButtonElement>('[data-eid="hand.chat"]')!.click());
  expect(chats).toBe(1);
  await act(async () => chip!.click());
  await act(async () => document.body.querySelector<HTMLButtonElement>('[data-eid="toolbar.agent.chat"]')!.click());
  expect(chats).toBe(2);
  await cleanup();
});

test("an asking hand's Review closes the popover onto its chat's approval card", async () => {
  const hands = [hand({ state: "asking", why: "AAPL · BUY · LIMIT 185.00 · 10 shares · DAY" })];
  const { chip, cleanup } = await mounted({ agent: { ...AGENT, hands }, "agent/adapters": ADAPTERS(true) });
  const tile = document.body.appendChild(document.createElement("div"));
  Object.assign(tile, { tabIndex: -1 });
  tile.dataset.eid = "approvals.card";
  tile.dataset.session = "s1";
  await act(async () => chip!.click());
  await act(async () => document.body.querySelector<HTMLButtonElement>('[data-eid="hand.review"]')!.click());
  await until(() => document.body.querySelector('[data-eid="toolbar.agent.popup"]') === null && document.activeElement === tile);
  expect(document.body.querySelector('[data-eid="toolbar.agent.popup"]')).toBeNull();
  expect(document.activeElement).toBe(tile);
  await cleanup();
});
