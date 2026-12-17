// A question held for a starting chat is the desk's it was asked on: another desk shown before the start answers hands it
// back to the composer, never into that desk's chat.
import { registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Chat, useChat } = await import("./Chat");

test("a question held for desk A's starting chat comes back to the composer when desk B is shown, and reaches no session", async () => {
  const posted: { path: string; body: Record<string, unknown> }[] = [];
  let answerA!: () => void;
  const fake = (async (url: string, init?: RequestInit) => {
    if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
    const path = String(url).split("/verb/")[1]!;
    const body = JSON.parse(String(init?.body ?? "{}"));
    if (path.startsWith("agent/")) posted.push({ path, body });
    if (path !== "agent/start") return new Response("{}", { status: 200 });
    const started = () => new Response(JSON.stringify({ session: `s-${body.desk}`, agent: "claude", config: [] }), { status: 200 });
    return body.desk === "a" ? new Promise<Response>((done) => (answerA = () => done(started()))) : started();
  }) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  let latest!: ReturnType<typeof useChat>;
  const Probe = () => ((latest = useChat()), null);
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  const text = () => latest.runtime.thread.composer.getState().text;
  const draw = (deskId: string) =>
    act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId={deskId}>
            <Probe />
          </Chat>
        </QueryClientProvider>,
      ),
    );
  try {
    await draw("a");
    await act(async () => {
      latest.runtime.thread.composer.setText("Where is support?");
      latest.runtime.thread.composer.send();
    });
    await until(() => posted.length > 0);
    expect(posted.map((one) => [one.path, one.body.desk])).toEqual([["agent/start", "a"]]);
    expect(text()).toBe("");

    await draw("b");
    await act(async () => answerA());
    await until(() => latest.session === "s-b" && text() === "Where is support?");
    expect(posted.map((one) => one.path)).not.toContain("agent/prompt");
  } finally {
    [globalThis.fetch, window.fetch] = prev;
    await act(async () => root.unmount());
    mount.remove();
  }
});
