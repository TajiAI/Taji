// A press in the chat answers at once, whatever the kernel takes: a sent question is drawn before any read or post, Stop says
// so until the turn ends, and what the kernel refuses or hands back is in the composer again.
import { press, quiet, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

type Frames = (event: string, data: unknown) => void;
let hear!: Frames;
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (_session: string, onFrame: Frames) => void (hear = onFrame) }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Agent } = await import("./Agent");
const { default: Chat, useChat } = await import("./Chat");

const STARTED = { session: "s1", agent: "claude", config: [] };
const posted: { path: string; body: Record<string, unknown> }[] = [];
/** What each verb answers; one missing never does. */
let answers: Record<string, () => Response> = {};
globalThis.fetch = window.fetch = ((url: string, init?: RequestInit) => {
  const [, path] = String(url).split("/verb/");
  if (!path) return new Promise<Response>(() => {});
  if (path.startsWith("agent/")) posted.push({ path, body: JSON.parse(String(init?.body ?? "{}")) });
  return answers[path] ? Promise.resolve(answers[path]()) : path.startsWith("agent/") ? new Promise<Response>(() => {}) : Promise.resolve(Response.json({}));
}) as unknown as typeof fetch;

let undo = async () => {};
afterEach(async () => {
  await undo();
  posted.length = 0;
});

/** The panel on desk d1, its chat not yet asked for. */
async function panel() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  let chat!: ReturnType<typeof useChat>;
  const Probe = () => ((chat = useChat()), null);
  const frame = document.body.appendChild(document.createElement("div"));
  frame.className = "fr-center";
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  undo = async () => {
    await act(async () => chat.setChips([]));
    await act(async () => root.unmount());
    mount.remove();
    frame.remove();
  };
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
  const composer = () => chat.runtime.thread.composer;
  return {
    chat: () => chat,
    text: () => composer().getState().text,
    /** One act: what is drawn when it ends is drawn in the press's own frame. */
    send: (words: string, how?: { steer?: boolean }) =>
      act(async () => {
        composer().setText(words);
        composer().send(how);
      }),
    panel: () => mount.querySelector<HTMLElement>('[data-eid="agent"]')!,
    bubbles: () => [...mount.querySelectorAll('[data-role="user"]')].map((one) => one.textContent),
    find: (selector: string) => mount.querySelector<HTMLElement>(selector),
    frames: async (...frames: [string, unknown][]) => {
      await act(async () => frames.forEach(([event, data]) => hear(event, data)));
      await until(() => true);
    },
  };
}
type Panel = Awaited<ReturnType<typeof panel>>;
/** The panel on its open chat, the frames `kept` replayed. */
async function open(...kept: [string, unknown][]): Promise<Panel> {
  answers = { "agent/start": () => Response.json(STARTED) };
  const at = await panel();
  await until(() => at.chat().session === "s1");
  await at.frames(["open", {}], ...kept, ["replayed", {}]);
  return at;
}
const CHIP = { uri: "taji://desk/d1/chart/1/view", name: "SPY chart", path: "desk/d1/chart/1/view" };
const update = (update: object): [string, unknown] => ["update", { update }];
const says = (text: string) => update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text } });
const RUNNING: [string, unknown][] = [["prompt", { text: "Where is support?" }], says("Reading")];

test("a sent question is drawn in the press's own frame, before its mention is read or its post answered", async () => {
  const at = await open();
  await act(async () => at.chat().mention(CHIP));
  await at.send("Where is support?");
  expect(at.bubbles()).toEqual([expect.stringMatching(/SPY chart.*Where is support\?/)]);
  expect(at.find('[data-role="user"] [data-pending]')).not.toBeNull();
  // Its mention's read is still held, so nothing was posted; its chip left the composer with its words.
  expect(posted.map((one) => one.path)).not.toContain("agent/prompt");
  expect([at.text(), at.chat().chips]).toEqual(["", []]);
});

test("its frame takes the place of a sent question: one bubble, no longer pending", async () => {
  const at = await open();
  answers["agent/prompt"] = () => Response.json({});
  await at.send("Where is support?");
  await until(() => posted.some((one) => one.path === "agent/prompt"));
  expect(at.bubbles()).toHaveLength(1);
  await at.frames(["prompt", { text: "Where is support?" }]);
  expect(at.bubbles()).toEqual(["Where is support?"]);
  expect(at.find('[data-role="user"] [data-pending]')).toBeNull();
});

test("a question sent with no chat open is drawn above Starting until the chat holds it", async () => {
  answers = {};
  const at = await panel();
  await at.send("Where is support?");
  const waiting = at.find('[data-eid="agent.starting"]')!;
  expect(waiting.textContent).toMatch(/Where is support\?.*Starting Claude Code/);
  expect(posted.map((one) => one.path)).toEqual(["agent/start"]);
});

test("a question sent into a running turn is drawn in it at once, the view brought down to it", async () => {
  const at = await open(...RUNNING);
  let scrolls = 0;
  at.find('[data-slot="aui_thread-viewport"]')!.scrollTo = () => void scrolls++;
  await at.send("also check QQQ", { steer: true });
  expect(at.find('[data-eid="agent.steer"][data-pending]')?.textContent).toBe("Sending…also check QQQ");
  expect(scrolls).toBeGreaterThan(0);
  await at.frames(["prompt", { text: "also check QQQ", steer: true }]);
  expect(at.find('[data-eid="agent.steer"]')!.textContent).toBe("Sent while workingalso check QQQ");
  expect(at.find('[data-eid="agent.steer"][data-pending]')).toBeNull();
});

test("a refused question goes back to the composer with its mentions, the kernel's words by it", async () => {
  const at = await open();
  answers["agent/prompt"] = () => Response.json({ error: "queue", reason: "Eight messages wait already" }, { status: 409 });
  const chip = { ...CHIP, text: "{}" };
  await act(async () => at.chat().mention(chip));
  await at.send("Where is support?");
  await until(() => posted.some((one) => one.path === "agent/prompt"));
  await quiet(at.text);
  expect(at.text()).toBe("Where is support?");
  expect(at.chat().chips).toEqual([chip]);
  expect(at.bubbles()).toEqual([]);
  expect(at.panel().textContent).toContain("Eight messages wait already");
});

test("a post left unanswered whose question the stream framed is in the chat, not handed back", async () => {
  const at = await open();
  let drop!: () => void;
  const lost = new Promise<Response>((_, fail) => (drop = () => fail(new TypeError("network"))));
  answers["agent/prompt"] = () => lost as unknown as Response;
  await at.send("Where is support?");
  await until(() => posted.some((one) => one.path === "agent/prompt"));
  await at.frames(["prompt", { text: "Where is support?" }]);
  await act(async () => drop());
  await until(() => true);
  expect([at.text(), at.bubbles()]).toEqual(["", ["Where is support?"]]);
});

test("Stop says Stopping from the press to the end of the turn", async () => {
  const at = await open(...RUNNING);
  expect(at.find('[data-eid="agent.stopping"]')).toBeNull();
  await press(at.panel().querySelector('[aria-label="Stop generating"]')!);
  const said = at.find('[data-eid="agent.stopping"]')!;
  expect([said.textContent, said.getAttribute("role")]).toEqual(["Stopping…", "status"]);
  expect(at.panel().querySelector('[aria-label="Stop generating"]')).toBeNull();
  await at.frames(says(" the tape"));
  expect(at.find('[data-eid="agent.stopping"]')).not.toBeNull();
  await at.frames(["done", { stopReason: "cancelled" }]);
  expect(at.find('[data-eid="agent.stopping"]')).toBeNull();
});

test("a refused Stop says why, and Stop is there again", async () => {
  const at = await open(...RUNNING);
  answers["agent/cancel"] = () => Response.json({ error: "session", reason: "That chat is not open" }, { status: 404 });
  await press(at.panel().querySelector('[aria-label="Stop generating"]')!);
  await until(() => at.panel().querySelector('[aria-label="Stop generating"]') !== null);
  expect(at.panel().textContent).toContain("That chat is not open");
});

test("Esc stops the turn as Stop does: the queued messages come back to the composer", async () => {
  const at = await open(...RUNNING, ["queue", { queue: [{ id: "q1", text: "And the trend?" }] }]);
  answers["agent/cancel"] = () => Response.json({ queued: [{ id: "q1", text: "And the trend?" }] });
  await press(at.panel(), "Escape");
  await quiet(at.text);
  expect(at.text()).toBe("And the trend?");
  expect(at.find('[data-eid="agent.stopping"]')).not.toBeNull();
  expect(posted.filter((one) => one.path === "agent/cancel")).toHaveLength(1);
});

test("a question queued behind a turn is in the queue from the press, with nothing to remove it by until the kernel holds it", async () => {
  const at = await open(...RUNNING);
  await at.send("And the trend?", { steer: false });
  const row = () => at.find('[data-slot="message-queue"]');
  expect(row()?.textContent).toContain("And the trend?");
  expect(row()!.querySelector('[aria-label*="Remove"], [aria-label*="Cancel"]')).toBeNull();
  await at.frames(["queue", { queue: [{ id: "q1", text: "And the trend?" }] }]);
  expect(row()!.textContent!.split("And the trend?")).toHaveLength(2);
  expect(row()!.querySelectorAll("button").length).toBeGreaterThan(0);
});
