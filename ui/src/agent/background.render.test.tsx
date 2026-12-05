// A hidden conversation's chat keeps running: with no `Agent` mounted, `<Chat>` folds frames, and showing the surface again
// lands on that transcript with no new start; hiding posts no `agent/stop`.
import { registerDom } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";
import type { ReactNode } from "react";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

type Frames = (event: string, data: unknown) => void;
const subscriptions: { session: string; onFrame: Frames; signal: AbortSignal }[] = [];
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({
  ...host,
  agentFrames: (session: string, onFrame: Frames, signal: AbortSignal) => void subscriptions.push({ session, onFrame, signal }),
}));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Agent } = await import("./Agent");
const { default: Chat, useChat } = await import("./Chat");

test("a hidden chat folds its turn, the surface shown again lands on it without a start, and hiding stops nothing", async () => {
  const posted: string[] = [];
  const fake = (async (url: string) => {
    const path = String(url).replace("/verb/", "");
    posted.push(path);
    // The composer's `@` reads the desk's layout from the first draw: only the start is answered.
    return path === "agent/start" ? new Response(JSON.stringify({ session: "s1", agent: "claude", config: [] }), { status: 200 }) : new Response("{}", { status: String(url).endsWith("/ui/settings/set") ? 200 : 404 });
  }) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: false }]);
  let latest!: ReturnType<typeof useChat>;
  const Probe = () => ((latest = useChat()), null);
  // The floating card sizes itself against the frame's chart card.
  document.body.appendChild(document.createElement("div")).className = "fr-center";
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  const draw = (surface: ReactNode) =>
    act(async () => {
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId="d1">
            <Probe />
            {surface}
          </Chat>
        </QueryClientProvider>,
      );
      await new Promise((done) => setTimeout(done, 20));
    });
  try {
    await draw(null);
    await act(async () => {
      await latest.start("claude");
    });
    expect(latest.session).toBe("s1");
    expect(subscriptions.map((one) => one.session)).toEqual(["s1"]);

    // The turn's text arrives while no surface is mounted.
    await act(async () => subscriptions[0]!.onFrame("update", { update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Reading the tape" } } }));
    expect(latest.chat.items.map((item) => item.kind)).toEqual(["message"]);

    await draw(<Agent at="float" onAt={() => {}} onClose={() => {}} />);
    expect(mount.textContent).toContain("Reading the tape");
    expect(posted.filter((path) => path === "agent/start")).toHaveLength(1);

    await draw(null);
    expect(posted).not.toContain("agent/stop");
    expect(subscriptions).toHaveLength(1);
    expect(subscriptions[0]!.signal.aborted).toBe(false);
  } finally {
    [globalThis.fetch, window.fetch] = prev;
    await act(async () => root.unmount());
    mount.remove();
  }
});
