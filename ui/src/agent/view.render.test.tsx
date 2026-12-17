// The conversation reads only the focused chart's symbol: a pan or zoom, which rewrites the chart's view node, renders
// nothing under it (each render re-measures the window composer's text box, a layout per pan frame).
import { registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Chat, useChat } = await import("./Chat");

test("a chart's view changing but its symbol renders the conversation not again; a new symbol does", async () => {
  const fake = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  const VIEW = ["read", "chart/1/view"];
  client.setQueryData(["read", "agent/adapters"], []);
  client.setQueryData(VIEW, { symbol: "equity:SPY", from: 0, to: 100 });
  let renders = 0;
  let symbol: string | null = null;
  const Probe = () => ((symbol = useChat().symbol), renders++, null);
  // react-query tells its observers on a timer: the turn queued after a write comes after that notice.
  const write = async (view: object) => {
    await act(async () => client.setQueryData(VIEW, view));
    await until(() => true);
  };
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId="a" chart="chart/1">
            <Probe />
          </Chat>
        </QueryClientProvider>,
      ),
    );
    const before = renders;
    for (const from of [10, 20, 30]) await write({ symbol: "equity:SPY", from, to: from + 100 });
    expect(renders).toBe(before);

    await write({ symbol: "equity:QQQ", from: 30, to: 130 });
    expect(renders).toBeGreaterThan(before);
    expect(symbol).not.toBeNull();
  } finally {
    await act(async () => root.unmount());
    [globalThis.fetch, window.fetch] = prev;
  }
});
