// Connections' agent apps: Connect posts `agent/connect` with the picked platform and the row says the kernel's answer.
import { afterEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { press, registerDom } from "@taji/kit/test/dom";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";

registerDom();
const posts: { url: string; body: unknown }[] = [];
let answer: { status: number; body: unknown } = { status: 200, body: {} };
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method !== "POST") return new Promise<Response>(() => {});
  posts.push({ url: String(url), body: JSON.parse(String(init.body)) });
  return Promise.resolve(Response.json(answer.body, { status: answer.status }));
}) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: AgentApps } = await import("./AgentApps");

let mounted: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  document.body.innerHTML = "";
  mounted = null;
  posts.length = 0;
});

const connects = () => posts.filter((one) => !one.url.endsWith("/verb/agent/detect"));
const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
async function shown(agent: unknown) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: Infinity, staleTime: Infinity } } });
  client.setQueryData(["read", "agent"], agent);
  mounted = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => mounted!.render(<QueryClientProvider client={client}><AgentApps /></QueryClientProvider>));
}

test("Connect posts agent/connect for the picked platform and says Connected, its Connect gone", async () => {
  answer = { status: 200, body: { ...root.agent, platforms: root.agent.platforms.map((one) => (one.id === "codex" ? { ...one, registered: true, current: true } : one)) } };
  await shown(root.agent);
  expect(find("agentapp.claude-code.connect")).toBeNull();
  expect(find("agentapp.codex.state")).toBeNull();
  await press(find("agentapp.codex.connect")!);
  expect(connects()).toEqual([{ url: expect.stringMatching(/\/verb\/agent\/connect$/), body: { platforms: ["codex"] } }]);
  expect(find("agentapp.codex.state")!.textContent).toBe("Connected: start a new session in Codex");
  expect(find("agentapp.codex.connect")).toBeNull();
});

test("a refusal's sentence is the row's alert, Connect kept", async () => {
  answer = { status: 409, body: { error: "move_first", reason: "drag Taji to Applications, then open it from there" } };
  await shown(root.agent);
  await press(find("agentapp.cursor.connect")!);
  expect(connects().map((one) => one.body)).toEqual([{ platforms: ["cursor"] }]);
  expect(find("agentapp.cursor.state")!.textContent).toBe("Drag Taji to Applications, then open it from there");
  expect(find("agentapp.cursor.connect")).not.toBeNull();
});

test("mounting posts agent/detect once, so an app installed since Taji started is listed", async () => {
  await shown(root.agent);
  expect(posts.map((one) => one.url).filter((url) => url.endsWith("/verb/agent/detect"))).toHaveLength(1);
});

test("no taji-register in this build: no row", async () => {
  await shown({ ...root.agent, platforms: null });
  expect(find("agentapps.list")).toBeNull();
});

test("a row says only what its act does not: Connected once, as its state; Set up for another copy of Taji; nothing for Connect", async () => {
  await shown(root.agent);
  expect(find("agentapp.claude-code")!.textContent!.match(/Connected/g)).toHaveLength(1);
  expect(find("agentapp.claude-code.state")).toBeNull();
  expect(find("agentapp.cursor.state")!.textContent).toBe("Set up for another copy of Taji");
  expect(find("agentapp.codex.state")).toBeNull();
  expect(document.body.textContent).not.toContain("Not connected");
});

const TWELVE = ["claude-code", "codex", "cursor", "claude-desktop", "antigravity", "gemini-cli", "grok-build", "junie", "opencode", "muse", "windsurf", "zed"];
const NAMES: Record<string, string> = { "claude-desktop": "Claude Desktop", antigravity: "Antigravity", "gemini-cli": "Gemini CLI" };
const many = { ...root.agent, platforms: TWELVE.map((id) => ({ command: null, config: `~/.${id}/mcp.json`, current: false, id, name: NAMES[id] ?? id, registered: false })) };
const rows = () => [...document.querySelectorAll('[data-eid="agentapps.list"] .cx-row')].map((one) => one.getAttribute("data-eid"));

test("twelve apps, none set up: the likeliest three are rows, the rest named on the More apps line", async () => {
  await shown(many);
  expect(rows()).toEqual(["agentapp.claude-code", "agentapp.codex", "agentapp.cursor"]);
  expect(find("agentapps.rest")!.firstElementChild!.textContent).toBe("Claude Desktop, Antigravity, Gemini CLI and 6 more");
  expect(find("agentapps.more")!.textContent).toBe("More apps");
});

const css = readFileSync(join(import.meta.dir, "page.css"), "utf8");

test("the More apps line stays one line: its names give way to an ellipsis, never \"and K more\" or the act", async () => {
  await shown(many);
  const names = find("agentapps.rest")!.firstElementChild!;
  expect(names.className).toBe("cx-names");
  expect([...names.children].map((one) => one.textContent)).toEqual(["Claude Desktop, Antigravity, Gemini CLI", " and 6 more"]);
  expect(css).toContain(".connections .cx-names{display:flex;min-width:0;white-space:nowrap}");
  expect(css).toContain(".connections .cx-names>:first-child{overflow:hidden;text-overflow:ellipsis}");
  expect(css).toContain(".connections .cx-names>*+*{flex:none;white-space:pre}");
});

test("a refused Connect's sentence wraps whole under its mark, never cut by the one-line sub", () => {
  expect(css).toContain(".connections .cx-sub .mark.failed{align-items:flex-start;white-space:normal}");
});

test("a More apps pick connects that app once, and its row joins the rows with Connected", async () => {
  answer = { status: 200, body: { ...many, platforms: many.platforms.map((one) => (one.id === "junie" ? { ...one, registered: true, current: true } : one)) } };
  await shown(many);
  await press(find("agentapps.more")!);
  await press(find("agentapp.junie.connect")!);
  expect(connects().map((one) => one.body)).toEqual([{ platforms: ["junie"] }]);
  expect(rows()).toContain("agentapp.junie");
  expect(find("agentapp.junie.state")!.textContent).toBe("Connected: start a new session in junie");
  expect(find("agentapp.junie")!.querySelector(".linked")!.textContent).toBe("Connected");
});

test("a More apps pick refused: its row joins the rows with the sentence and a Connect", async () => {
  answer = { status: 409, body: { error: "move_first", reason: "drag Taji to Applications, then open it from there" } };
  await shown(many);
  await press(find("agentapps.more")!);
  await press(find("agentapp.zed.connect")!);
  expect(rows()).toContain("agentapp.zed");
  expect(find("agentapp.zed.state")!.textContent).toBe("Drag Taji to Applications, then open it from there");
  expect(find("agentapp.zed")!.querySelector('[data-eid="agentapp.zed.connect"]')).not.toBeNull();
});

test("three apps: no More apps line", async () => {
  await shown(root.agent);
  expect(rows()).toHaveLength(3);
  expect(find("agentapps.rest")).toBeNull();
});
