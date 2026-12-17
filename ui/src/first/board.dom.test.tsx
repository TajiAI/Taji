// The first run's board, one step at a time: Connect your AI app (the likely apps first, the rest behind More apps, whose
// Connect posts `agent/connect`), then a few providers; the vendors' terms only on the Terms & disclosures page.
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
const { default: TermsLink } = await import("../connections/Terms");

let mounted: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  document.body.innerHTML = "";
  mounted = null;
  posts.length = 0;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
async function board(agent: unknown, step: "agent" | "link" = "agent") {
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
        <Connections link={none} board step={step} onAgent={() => {}} />
        <TermsLink eid="first.terms" />
      </QueryClientProvider>,
    ),
  );
}

const app = (id: string, name: string, over: object = {}) => ({ command: null, config: `~/.${id}`, current: false, id, name, registered: false, ...over });

test("the agent step asks one thing: its title, one line, the agent apps, and nothing the full page keeps besides", async () => {
  await board(root.agent);
  expect(find("page.title")!.textContent).toBe("Connect your AI app");
  expect(find("page.purpose")!.textContent).toBe("It reads Taji and asks before it places an order.");
  expect(document.querySelectorAll('[data-eid="agentapps.list"]')).toHaveLength(1);
  for (const eid of ["first.link", "vault.list", "remote.list", "recorder.list", "voice.list", "chan.list"]) expect(find(eid)).toBeNull();
  await press(find("agentapp.codex.connect")!);
  expect(posts.filter((one) => one.url.endsWith("/verb/agent/connect")).map((one) => one.body)).toEqual([{ platforms: ["codex"] }]);
});

test("the apps set up or likeliest come first, four of them; More apps shows the rest", async () => {
  const platforms = [app("zed", "Zed"), app("goose", "Goose"), app("cursor", "Cursor"), app("junie", "Junie", { registered: true }), app("codex", "Codex"), app("claude-code", "Claude Code")];
  await board({ ...root.agent, platforms });
  const shown = () => [...document.querySelectorAll<HTMLElement>('[data-eid="agentapps.list"] tr.prov')].map((row) => row.dataset.eid);
  expect(shown()).toEqual(["agentapp.junie", "agentapp.claude-code", "agentapp.codex", "agentapp.cursor"]);
  await press(find("agentapps.more")!);
  expect(shown()).toEqual(["agentapp.junie", "agentapp.claude-code", "agentapp.codex", "agentapp.cursor", "agentapp.zed", "agentapp.goose"]);
  expect(find("agentapps.more")).toBeNull();
});

test("no agent app found: the step says so", async () => {
  await board({ ...root.agent, platforms: [] });
  expect(find("agentapps.step")!.textContent).toContain("Taji found no agent app on this device.");
});

test("Data terms opens Terms & disclosures: each source that states terms, by name, with its text", async () => {
  await board(root.agent, "link");
  expect(find("terms.page")).toBeNull();
  await press(find("first.terms")!);
  const page = find("terms.page")!;
  expect(page.querySelector("h2")!.textContent).toBe("Terms & disclosures");
  const stated = (root.plugins as { id: string; terms?: string }[]).filter((row) => row.terms);
  expect([...page.querySelectorAll("dt")].map((one) => one.textContent)).toEqual(["SSGA", "Kraken", "Yahoo Finance"]);
  expect([...page.querySelectorAll("dd")].map((one) => one.textContent)).toEqual(stated.map((row) => row.terms!));
  // Nowhere but this page: the board under it draws none.
  const under = find("connections")!.textContent!;
  for (const row of stated) expect(under).not.toContain(row.terms!);
});
