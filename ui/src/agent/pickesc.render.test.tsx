// Esc closes the floating picker on its first press: the picker is the topmost overlay while no agent is chosen.
import { answered, registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { closeTopmost } = await import("@taji/plugin/host");
const { default: Agent } = await import("./Agent");
const { default: Chat } = await import("./Chat");

test("the floating picker closes on the first Esc", async () => {
  const fake = (async () => new Response("{}", { status: 404 })) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: false }]);
  document.body.appendChild(document.createElement("div")).className = "fr-center";
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  let closed = 0;
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId="d1">
            <Agent at="float" onAt={() => {}} onClose={() => void closed++} />
          </Chat>
        </QueryClientProvider>,
      ),
    );
    await answered(client);
    expect(mount.querySelector('[data-eid="agent.picker"]')).not.toBeNull();
    expect(closeTopmost()).toBe(true);
    expect(closed).toBe(1);
  } finally {
    [globalThis.fetch, window.fetch] = prev;
    await act(async () => root.unmount());
    mount.remove();
  }
});
