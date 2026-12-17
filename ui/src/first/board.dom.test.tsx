// The first run's board leads with Connect your agent: the agent apps card, whose Connect posts `agent/connect`, then the
// providers; with no agent app found the step says so and the providers follow all the same.
import { afterEach, expect, test } from "bun:test";
import { press, registerDom } from "@taji/kit/test/dom";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";

registerDom();
const posts: { url: string; body: unknown }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method !== "POST") return new Promise<Response>(() => {});
  posts.push({ url: String(url), body: JSON.parse(String(init.body)) });
  return Promise.resolve(Response.json(root.agent));
}) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Connections } = await import("../connections/Page");

let mounted: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  document.body.innerHTML = "";
  mounted = null;
  posts.length = 0;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
async function board(agent: unknown) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, gcTime: Infinity, staleTime: Infinity } } });
  client.setQueryData(["read", "agent"], agent);
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  client.setQueryData(["read", "data/coverage"], JSON.parse(JSON.stringify(coverage), (name, value) => (name === "linked" ? false : value)));
  const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;
  mounted = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Connections link={none} board onAgent={() => {}} />
      </QueryClientProvider>,
    ),
  );
}

test("the board's first step is Connect your agent, the agent apps card, whose Connect posts agent/connect", async () => {
  await board(root.agent);
  const step = find("first.link")!.firstElementChild as HTMLElement;
  expect(step.dataset.eid).toBe("agentapps.step");
  expect(step.querySelector("h2")!.textContent).toBe("Connect your agent");
  expect(document.querySelectorAll('[data-eid="agentapps.list"]')).toHaveLength(1);
  await press(find("agentapp.codex.connect")!);
  expect(posts.filter((one) => one.url.endsWith("/verb/agent/connect")).map((one) => one.body)).toEqual([{ platforms: ["codex"] }]);
});

test("no agent app found: the step says so and the providers follow", async () => {
  await board({ ...root.agent, platforms: [] });
  expect(find("agentapps.step")!.textContent).toContain("Taji found no agent app on this device.");
  expect(find("first.brokerages")).not.toBeNull();
});
