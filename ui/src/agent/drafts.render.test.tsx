// A desk's draft in its composer: it returns with its desk, survives a session landing, and never takes a focused
// field's words.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { ComposerPrimitive } = await import("@assistant-ui/react");
const { keep } = await import("@taji/plugin");
const { default: Chat, useChat } = await import("./Chat");
const { flushDrafts } = await import("./drafts");

let answerStart: (() => void) | null = null;
const fake = (async (url: string, init?: RequestInit) => {
  if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
  const path = String(url).split("/verb/")[1]!;
  const body = JSON.parse(String(init?.body ?? "{}"));
  if (path !== "agent/start") return new Response("{}", { status: 200 });
  const started = () => new Response(JSON.stringify({ session: `s-${body.desk}`, agent: "claude", config: [] }), { status: 200 });
  return new Promise<Response>((done) => (answerStart = () => done(started())));
}) as unknown as typeof fetch;
globalThis.fetch = fake;
window.fetch = fake;

const chip = { uri: "taji://desk/b/pane/1", name: "AAPL chart", path: "desk/b/pane/1" };
let latest!: ReturnType<typeof useChat>;
const Probe = () => ((latest = useChat()), null);
const mount = document.body.appendChild(document.createElement("div"));
const root = createRoot(mount);
const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
const settle = () => act(async () => void (await new Promise((done) => setTimeout(done, 20))));
const draw = (deskId: string) =>
  act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Chat deskId={deskId}>
          <div data-slot="aui_composer-shell">
            <ComposerPrimitive.Input />
          </div>
          <Probe />
        </Chat>
      </QueryClientProvider>,
    ),
  );
const text = () => latest.runtime.thread.composer.getState().text;

afterEach(async () => {
  await act(async () => root.render(null));
  flushDrafts();
  for (const desk of ["a", "b"]) keep(`taji.agent.draft.${desk}`, null);
  answerStart = null;
});

test("a desk switch shows that desk's draft and chips", async () => {
  keep("taji.agent.draft.b", { text: "Is the gap filled?", chips: [chip] });
  await draw("a");
  await act(async () => latest.runtime.thread.composer.setText("Where is support?"));
  expect(latest.chips).toEqual([]);

  await draw("b");
  expect(text()).toBe("Is the gap filled?");
  expect(latest.chips).toEqual([chip]);

  await draw("a");
  expect(text()).toBe("Where is support?");
  expect(latest.chips).toEqual([]);
});

test("text typed while a chat starts is there when the session lands", async () => {
  await draw("a");
  await act(async () => latest.ensure());
  expect(latest.phase.at).toBe("starting");
  await act(async () => latest.runtime.thread.composer.setText("What changed overnight?"));
  await act(async () => answerStart!());
  await settle();
  expect(latest.session).toBe("s-a");
  expect(text()).toBe("What changed overnight?");
});

test("an outside change does not overwrite a focused field holding text", async () => {
  await draw("a");
  const field = mount.querySelector("textarea")!;
  await act(async () => latest.runtime.thread.composer.setText("Mine"));
  flushDrafts();

  await act(async () => field.focus());
  await act(async () => keep("taji.agent.draft.a", { text: "Theirs", chips: [] }));
  expect(text()).toBe("Mine");

  await act(async () => field.blur());
  await act(async () => keep("taji.agent.draft.a", { text: "Theirs again", chips: [] }));
  expect(text()).toBe("Theirs again");
});
