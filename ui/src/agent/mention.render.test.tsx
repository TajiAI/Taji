// A live desk's composer reads the desk's watchlist for `@`'s rows and no node the kernel does not serve.
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { expect, mock, test } from "bun:test";

GlobalRegistrator.register({ url: "http://localhost/app/" });
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Chat, useChat } = await import("./Chat");

const urls: string[] = [];
const fake = (async (url: string) => {
  urls.push(String(url));
  if (String(url).includes("/verb/agent/start")) return new Response(JSON.stringify({ session: "s-a", agent: "claude", config: [] }), { status: 200 });
  if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
  return new Response("{}", { status: 200 });
}) as unknown as typeof fetch;
globalThis.fetch = fake;
window.fetch = fake;

let latest!: ReturnType<typeof useChat>;
const Probe = () => ((latest = useChat()), null);
const root = createRoot(document.body.appendChild(document.createElement("div")));
const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);

test("the composer of a live desk reads its watchlist and no signals node", async () => {
  await act(async () => root.render(<QueryClientProvider client={client}><Chat deskId="a"><Probe /></Chat></QueryClientProvider>));
  await act(async () => latest.ensure());
  await act(async () => void (await new Promise((done) => setTimeout(done, 20))));
  expect(latest.session).toBe("s-a");
  expect(urls.some((url) => url.includes("/read/desk/a/watchlist"))).toBe(true);
  expect(urls.filter((url) => url.includes("/signals"))).toEqual([]);
});
