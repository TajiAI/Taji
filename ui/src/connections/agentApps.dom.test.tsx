// Connections' agent apps: Connect posts `agent/connect` with the picked platform and the row says the kernel's answer.
import { afterEach, expect, test } from "bun:test";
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
  expect(find("agentapp.codex.state")!.textContent).toBe("Not connected");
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

test("a connected app's row says Connected once, as its state; a row whose words the state does not say keeps them", async () => {
  await shown(root.agent);
  const current = root.agent.platforms.find((one) => one.current)!;
  expect(find(`agentapp.${current.id}`)!.textContent!.match(/Connected/g)).toHaveLength(1);
  expect(find(`agentapp.${current.id}.state`)).toBeNull();
  for (const one of root.agent.platforms.filter((row) => !row.current)) expect(find(`agentapp.${one.id}.state`)).not.toBeNull();
});
