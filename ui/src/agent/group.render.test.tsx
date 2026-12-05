// A turn's pane cards sit under its tool group's summary row, folded or open, and a tool row in the open group does not
// repeat its card.
import { registerDom } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

type Frames = (event: string, data: unknown) => void;
const subscriptions: { onFrame: Frames }[] = [];
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (_session: string, onFrame: Frames) => void subscriptions.push({ onFrame }) }));
host.register([{ id: "group-stub", panes: [{ kind: "chain", label: "Option chain", Icon: () => <svg />, Body: () => null }] }]);
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Agent } = await import("./Agent");
const { default: Chat, useChat } = await import("./Chat");

const update = (one: object) => ({ update: one });
const done = (id: string, route: string, body: object, answer: object) => [
  update({ sessionUpdate: "tool_call", toolCallId: id, title: "mcp__taji__call", status: "pending", rawInput: { route, body }, _meta: { claudeCode: { toolName: "mcp__taji__call" } } }),
  update({ sessionUpdate: "tool_call_update", toolCallId: id, status: "completed", content: [{ type: "content", content: { type: "text", text: JSON.stringify(answer) } }] }),
];
const acted = (call: string) => ({ kind: "acted", call, desk: "d1", node: "desk/d1/layout" });

test("a folded tool group shows its pane cards under its summary, in call order, and the open group repeats none", async () => {
  const fake = (async (url: string) =>
    String(url).endsWith("agent/start") ? new Response(JSON.stringify({ session: "s1", agent: "claude", config: [] }), { status: 200 }) : new Response("{}", { status: String(url).endsWith("/ui/settings/set") ? 200 : 404 })) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: false }]);
  client.setQueryData(["read", "events"], { seq: 2, rows: [acted("t1"), acted("t2")] });
  client.setQueryData(["read", "desk/d1/layouts"], [{ id: 1, name: "Layout 1", active: true, symbol: null, timeframe: null, panes: [1, 7] }]);
  client.setQueryData(["read", "desk/d1/layout"], {
    layout: { kind: "tree", value: { root: { stack: { panes: [1, 7], active: 1 } }, focused: 1 } },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    panes: [
      { paneId: 1, kind: "chart", symbol: "equity:NVDA", timeframe: "D" },
      { paneId: 7, kind: "chain" },
    ],
  });
  let latest!: ReturnType<typeof useChat>;
  const Probe = () => ((latest = useChat()), null);
  document.body.appendChild(document.createElement("div")).className = "fr-center";
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 20))));
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId="d1">
            <Probe />
            <Agent at="float" onAt={() => {}} onClose={() => {}} />
          </Chat>
        </QueryClientProvider>,
      ),
    );
    await act(async () => void (await latest.start("claude")));
    const frames = [
      ...done("t1", "verb/desk/d1/layout/add_pane", { kind: "chain", symbol: "AAPL" }, { node: "desk/d1/layout", pane_ids: [7] }),
      ...done("t2", "verb/desk/d1/chart/1/set_symbol", { symbol: "equity:NVDA" }, { node: "desk/d1/chart/view" }),
      ...done("t3", "verb/desk/d1/layout/popup", { kind: "alerts" }, { node: "desk/d1/layout", pane_ids: [8] }),
    ];
    await act(async () => {
      for (const frame of frames) subscriptions[0]!.onFrame("update", frame);
      subscriptions[0]!.onFrame("done", { stopReason: "end_turn" });
    });
    await settle();
    const cards = () => [...mount.querySelectorAll('[data-eid="agent.pane.card"]')].map((card) => card.textContent);
    const trigger = mount.querySelector<HTMLElement>('[data-slot="tool-group-trigger"]')!;
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    expect(mount.querySelectorAll('[data-eid="agent.tool"]')).toHaveLength(0);
    expect(cards()).toEqual(["Option chain AAPLShow", "Chart NVDAShow"]);
    await act(async () => trigger.click());
    await settle();
    expect(mount.querySelectorAll('[data-eid="agent.tool"]')).toHaveLength(3);
    expect(cards()).toEqual(["Option chain AAPLShow", "Chart NVDAShow"]);
  } finally {
    [globalThis.fetch, window.fetch] = prev;
    await act(async () => root.unmount());
    mount.remove();
  }
});
