// An empty desk's composer offers first prompts: a press sends its title as a typed question would; with no agent app
// connected it offers Connections and the brokerage picker instead; a desk that has chats offers none. ↑ in the empty box reaches them, ↑/↓ step
// through them, and Escape and a send return the keys to the box.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const views: string[] = [];
const shell = await import("@taji/plugin/window");
mock.module("@taji/plugin/window", () => ({ ...shell, openView: (view: string) => views.push(view) }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Chat, useChat } = await import("./Chat");
const { ComposerOver } = await import("./composer");
const { flushDrafts } = await import("./drafts");
const { agentAppsAsked } = await import("../shell/asked");

const posted: { path: string; body: Record<string, unknown> }[] = [];
const fake = (async (url: string, init?: RequestInit) => {
  if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
  const path = String(url).split("/verb/")[1]!;
  const body = JSON.parse(String(init?.body ?? "{}"));
  posted.push({ path, body });
  if (path === "agent/start") return new Response(JSON.stringify({ session: "s1", agent: "claude", config: [] }), { status: 200 });
  return new Response("{}", { status: 200 });
}) as unknown as typeof fetch;
globalThis.fetch = fake;
window.fetch = fake;

const claude = (installed: boolean) => [{ id: "claude", name: "Claude Code", installed, why: installed ? null : "Install Claude Code", last: installed }];
/** `GET /read/agent`: Claude Code found, connected to this Taji or not. */
const apps = (connected: boolean) => ({ platforms: [{ id: "claude-code", name: "Claude Code", config: "~/.claude.json", registered: connected, command: null, current: connected }] });
const sim = { brokerage: "sim" };

/** The chat's status line, which says "Sent" once a prompt's answer is handled. */
const Said = () => <output data-eid="test.said">{useChat().said?.text}</output>;

const mount = document.body.appendChild(document.createElement("div"));
const root = createRoot(mount);

async function draw({ installed = true, connected = undefined as boolean | undefined, chats = [] as unknown[], accounts = [sim] as unknown[] } = {}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], claude(installed));
  client.setQueryData(["read", "agent"], apps(connected ?? installed));
  client.setQueryData(["read", "agent/chats/d"], chats);
  client.setQueryData(["read", "link"], { accounts, venues: {} });
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Chat deskId="d">
          <div data-slot="aui_composer-shell">
            <ComposerOver />
            <textarea aria-label="Message input" />
          </div>
          <Said />
        </Chat>
      </QueryClientProvider>,
    ),
  );
}

const titles = () => [...mount.querySelectorAll('[data-eid="agent.starters"] b')].map((one) => one.textContent);
const press = (eid: string) => act(async () => mount.querySelector<HTMLButtonElement>(`[data-eid="agent.starter.${eid}"]`)!.click());
/** A pressed starter's prompt is answered. It emptied the composer, whose draft keeps on a 300 ms timer: kept now, its redraw lands inside the act. */
async function sent() {
  await until(() => mount.querySelector('[data-eid="test.said"]')!.textContent === "Sent");
  await act(async () => flushDrafts());
}

afterEach(async () => {
  await act(async () => root.render(null));
  posted.length = 0;
  views.length = 0;
});

test("an empty desk offers the three starters, and a press sends its title as the chat's first prompt", async () => {
  await draw();
  expect(titles()).toEqual(["Link my broker", "Paper-buy 1 SPY", "Build me a pane"]);
  await press("buy");
  await sent();
  const agent = posted.filter((one) => one.path.startsWith("agent/"));
  expect(agent.map((one) => one.path)).toEqual(["agent/start", "agent/prompt"]);
  expect(agent[1]!.body).toMatchObject({ session: "s1", text: "Paper-buy 1 SPY" });
});

test("↑ in the empty box reaches the last starter, ↑/↓ step through them, ↓ past the last and Escape return to the box, and a sent starter leaves the keys there", async () => {
  await draw();
  const field = mount.querySelector("textarea")!;
  const starter = (eid: string) => mount.querySelector<HTMLButtonElement>(`[data-eid="agent.starter.${eid}"]`)!;
  const key = (key: string) => act(async () => void document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })));
  field.focus();
  await key("ArrowUp");
  expect(document.activeElement).toBe(starter("pane"));
  starter("broker").focus();
  await key("ArrowUp");
  expect(document.activeElement).toBe(starter("broker"));
  await key("ArrowDown");
  expect(document.activeElement).toBe(starter("buy"));
  await key("ArrowDown");
  expect(document.activeElement).toBe(starter("pane"));
  await key("ArrowDown");
  expect(document.activeElement).toBe(field);
  starter("buy").focus();
  await key("Escape");
  expect(document.activeElement).toBe(field);
  await press("pane");
  expect(document.activeElement).toBe(field);
  await sent();
});

test("a linked non-sim account drops Link my broker", async () => {
  await draw({ accounts: [sim, { brokerage: "alpaca" }] });
  expect(titles()).toEqual(["Paper-buy 1 SPY", "Build me a pane"]);
});

test("with no agent app connected Connect an agent opens its agent apps, Link a brokerage the brokerage picker, and nothing is sent", async () => {
  await draw({ installed: false });
  expect(titles()).toEqual(["Connect an agent", "Link a brokerage"]);
  await press("connect");
  expect(agentAppsAsked()).toBe(true);
  await press("brokerage");
  expect(agentAppsAsked()).toBe(false);
  expect(views).toEqual(["connections"]);
  expect(document.querySelector('[data-eid="brokerage.pick"]')).not.toBeNull();
  expect(posted).toEqual([]);
});

test("an agent installed but no app connected still offers Connect an agent", async () => {
  await draw({ installed: true, connected: false });
  expect(titles()).toEqual(["Connect an agent", "Link a brokerage"]);
});

test("a desk that already has a chat offers no starters", async () => {
  await draw({ chats: [{ session: "s0", agent: "claude", title: "Earlier", at: null, pinned: false }] });
  expect(mount.querySelector('[data-eid="agent.starters"]')).toBeNull();
});
