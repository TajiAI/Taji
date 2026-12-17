// The link card over the composer: the open chat's hand-off as its flow's title, mark, Live tag, done steps and state
// words; a press opens the link sheet on the flow's form; it leaves with the hand, and shows no other chat's.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const opened: string[] = [];
const sheet = await import("../link/Sheet");
mock.module("../link/Sheet", () => ({ ...sheet, openLink: (form: string) => opened.push(form) }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Chat, useChat } = await import("./Chat");
const { ComposerOver } = await import("./composer");
const { default: FlowCard } = await import("./FlowCard");

type Hand = import("../link/flows").Hand;
type Flow = import("../link/flows").Flow;

const step = (id: string, done: boolean) => ({ id, kind: "do" as const, title: id, say: "", open: null, fails: [], done, yours: false });
const flow = (form: string, more: Partial<Flow> = {}): Flow => ({
  title: "Link Alpaca",
  plugin: "alpaca",
  form,
  prompt: null,
  steps: [step("signup", true), step("keys", false), step("paste", false)],
  carried: [],
  done: false,
  at: null,
  after: null,
  after_open: null,
  can: null,
  hand: null,
  ...more,
});
const hand = (more: Partial<Hand> = {}): Hand => ({ session: "s1", agent: "claude", name: "Claude Code", state: "working", why: null, last: { text: "Opening the dashboard", at_utc: 1 }, flow: "alpaca-paper", ...more });
const FORMS = { forms: [{ form: "alpaca-paper", plugin: "alpaca", env: "paper" }, { form: "alpaca-live", plugin: "alpaca", env: "live" }] };

const fake = (async (url: string) => {
  if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
  const path = String(url).split("/verb/")[1]!;
  if (path === "agent/start") return new Response(JSON.stringify({ session: "s1", agent: "claude", config: [] }), { status: 200 });
  return new Response("{}", { status: 200 });
}) as unknown as typeof fetch;
globalThis.fetch = fake;
window.fetch = fake;

const mount = document.body.appendChild(document.createElement("div"));
const root = createRoot(mount);
let client = new QueryClient();

function serve(hands: Hand[], flows: Flow[]) {
  client.setQueryData(["read", "agent"], { hands });
  client.setQueryData(["read", "link/forms"], FORMS);
  for (const one of flows) client.setQueryData(["read", `flows?flow=${one.form}`], { [one.form]: one });
}

async function draw(session: string | null, hands: Hand[], flows: Flow[]) {
  await act(async () => root.render(null));
  client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  serve(hands, flows);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <FlowCard session={session} />
      </QueryClientProvider>,
    ),
  );
}

const card = () => mount.querySelector<HTMLButtonElement>('[data-eid="agent.flowcard"]');
const state = () => mount.querySelector('[data-eid="agent.flowcard.state"]')?.textContent;
const done = () => [...mount.querySelectorAll(".flow-card-steps i")].map((one) => one.hasAttribute("data-done"));

afterEach(async () => {
  await act(async () => root.render(null));
  opened.length = 0;
});

test("a working hand-off shows its flow's title, mark, one segment per step filled as done, and its last act; a press opens the sheet on its form", async () => {
  await draw("s1", [hand()], [flow("alpaca-paper")]);
  expect(card()?.querySelector(".flow-card-title")?.textContent).toBe("Link Alpaca");
  expect(card()?.querySelector('[data-brokerage="alpaca"]')).not.toBeNull();
  expect(card()?.textContent).not.toContain("Live");
  expect(done()).toEqual([true, false, false]);
  expect(state()).toBe("Opening the dashboard");
  await act(async () => card()!.click());
  expect(opened).toEqual(["alpaca-paper"]);
});

test("the state words: Working with no act yet, Waiting on you with its why, a failure's why; a live form carries the Live tag", async () => {
  await draw("s1", [hand({ last: null })], [flow("alpaca-paper")]);
  expect(state()).toBe("Working");
  await draw("s1", [hand({ state: "needs_you", why: "Type your password in the sheet" })], [flow("alpaca-paper")]);
  expect(state()).toBe("Waiting on you: Type your password in the sheet");
  await draw("s1", [hand({ state: "asking", why: null })], [flow("alpaca-paper")]);
  expect(state()).toBe("Waiting on you");
  await draw("s1", [hand({ state: "failed", why: "Alpaca refused the key" })], [flow("alpaca-paper")]);
  expect(state()).toBe("Alpaca refused the key");
  await draw("s1", [hand({ flow: "alpaca-live" })], [flow("alpaca-live")]);
  expect(card()?.querySelector(".acct-stage.live")?.textContent).toBe("Live");
});

test("no card for another chat's hand-off or a hand with no flow, and the card leaves when the hand does", async () => {
  await draw("s2", [hand()], [flow("alpaca-paper")]);
  expect(card()).toBeNull();
  await draw("s1", [hand({ flow: null })], [flow("alpaca-paper")]);
  expect(card()).toBeNull();
  await draw("s1", [hand()], [flow("alpaca-paper")]);
  expect(card()).not.toBeNull();
  await act(async () => client.setQueryData(["read", "agent"], { hands: [] }));
  await until(() => card() === null);
});

test("over the composer, the card is the open chat's: none before a chat opens, its hand-off's once one does", async () => {
  client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  client.setQueryData(["read", "agent/chats/d"], [{ session: "s1", agent: "claude", title: null, at: null, pinned: false }]);
  serve([hand()], [flow("alpaca-paper")]);
  let ensure!: () => void;
  const Opener = () => ((ensure = useChat().ensure), null);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Chat deskId="d">
          <Opener />
          <ComposerOver />
        </Chat>
      </QueryClientProvider>,
    ),
  );
  expect(card()).toBeNull();
  await act(async () => ensure());
  await until(() => card() !== null);
  expect(state()).toBe("Opening the dashboard");
});

test("a flow whose form link/forms does not list, the kernel's first, draws its card inert: no button, and a press opens nothing", async () => {
  const first = flow("first", { title: "Link your first provider", plugin: null, steps: [] });
  await draw("s1", [hand({ flow: "first", state: "needs_you", why: "Pick a provider" })], [first]);
  const inert = mount.querySelector<HTMLElement>('[data-eid="agent.flowcard"]');
  expect(inert?.querySelector(".flow-card-title")?.textContent).toBe("Link your first provider");
  expect(state()).toBe("Waiting on you: Pick a provider");
  expect(mount.querySelector("button")).toBeNull();
  await act(async () => inert!.click());
  expect(opened).toEqual([]);
});
