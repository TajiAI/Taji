// A start refused for want of a sign-in that opens in the browser is a sheet with one act: Open sign-in page runs it
// (`agent/sign_in`), Open again while it runs, and its landing reads as connected with the agent's start; a sign-in in a
// terminal stays the refusal's words.
import { answered, registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Agent } = await import("./Agent");
const { default: Chat } = await import("./Chat");

const BROWSER = "Sign in to Codex in your browser from the Agent panel, then start again.";
const TERMINAL = "Sign in to Claude Code in the Terminal window that opened, then start again.";

async function drawn(agent: { id: string; name: string; sign_in: unknown }, reason: string) {
  const posted: { path: string; body: Record<string, unknown> }[] = [];
  const fake = (async (url: string, init?: RequestInit) => {
    if (!String(url).includes("/verb/")) return new Response("{}", { status: 404 });
    const path = String(url).split("/verb/")[1]!;
    posted.push({ path, body: JSON.parse(String(init?.body ?? "{}")) });
    if (path === "agent/start") return new Response(JSON.stringify({ error: "login", reason }), { status: 401 });
    return new Response(JSON.stringify({ state: "opening", url: null, why: null }), { status: 200 });
  }) as unknown as typeof fetch;
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  const offers = (sign_in: unknown) => [{ id: agent.id, name: agent.name, installed: true, why: null, last: true, sign_in }];
  client.setQueryData(["read", "agent/adapters"], offers(agent.sign_in));
  document.body.appendChild(document.createElement("div")).className = "fr-center";
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Chat deskId="d1">
          <Agent at="float" onAt={() => {}} />
        </Chat>
      </QueryClientProvider>,
    ),
  );
  await answered(client);
  const text = () => mount.querySelector('[data-eid="agent.failed"]')?.textContent ?? "";
  const press = (eid: string) => act(async () => mount.querySelector<HTMLButtonElement>(`[data-eid="${eid}"]`)!.click());
  const run = (sign_in: unknown) => act(async () => client.setQueryData(["read", "agent/adapters"], offers(sign_in)));
  const done = async () => {
    await act(async () => root.unmount());
    mount.remove();
  };
  return { posted, text, press, run, done, mount };
}

test("Codex's refused start is its sign-in sheet: Open sign-in page runs it, Open again while it runs, Start Codex once it lands", async () => {
  const { posted, text, press, run, done, mount } = await drawn({ id: "codex", name: "Codex", sign_in: { state: "asked", url: null, why: null } }, BROWSER);
  try {
    await until(() => text().includes("Sign in to Codex"));
    expect(text()).toContain("Codex signs in on its own page in your browser.");
    expect(text()).not.toContain(BROWSER);
    expect(mount.querySelector('[data-eid="agent.signin.open"]')!.textContent).toBe("Open sign-in page");
    await press("agent.signin.open");
    await until(() => posted.some((one) => one.path === "agent/sign_in"));
    expect(posted.find((one) => one.path === "agent/sign_in")!.body).toEqual({ agent: "codex" });

    await run({ state: "open", url: "https://auth.openai.com/oauth/authorize?state=s", why: null });
    await until(() => mount.querySelector('[data-eid="agent.signin.open"]')?.textContent === "Open again");
    expect(text()).toContain("Finish signing in on the page in your browser.");

    await run({ state: "landed", url: "https://auth.openai.com/oauth/authorize?state=s", why: null });
    await until(() => text().includes("Signed in to Codex"));
    expect(text()).toContain("Codex is connected.");
    const starts = posted.filter((one) => one.path === "agent/start").length;
    await press("agent.signin.start");
    await until(() => posted.filter((one) => one.path === "agent/start").length === starts + 1);
  } finally {
    await done();
  }
});

test("a sign-in in a terminal stays the refusal's words with Try again", async () => {
  const { text, mount, done } = await drawn({ id: "claude", name: "Claude Code", sign_in: null }, TERMINAL);
  try {
    await until(() => text().includes("did not start"));
    expect(text()).toContain(TERMINAL);
    expect(mount.querySelector('[data-eid="agent.signin.open"]')).toBeNull();
  } finally {
    await done();
  }
});
