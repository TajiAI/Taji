// A question is the desk's it was asked on: another desk shown before its chat starts, or before the kernel refuses it,
// finds nothing of it in its composer or its chat, and the desk it was asked on has it whole when next shown.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

const host = await import("@taji/plugin/host");
type Frames = (event: string, data: unknown) => void;
/** Each session's frames, as its stream hands them over. */
const hear: Record<string, Frames> = {};
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (session: string, onFrame: Frames) => void (hear[session] = onFrame) }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { keep } = await import("@taji/plugin");
const { default: Chat, useChat } = await import("./Chat");
const { draftOf, flushDrafts } = await import("./drafts");

const IMAGE = "data:image/png;base64,iVBORw0KGgo=";
const CHIP = { uri: "taji://desk/a/chart/1/view", name: "SPY chart", path: "desk/a/chart/1/view", text: "{}" };
const QUOTE = { text: "Support is 185", messageId: "m1" };
const prev = [globalThis.fetch, window.fetch] as const;
let undo = async () => {};
afterEach(async () => {
  await undo();
  flushDrafts();
  for (const desk of ["a", "b"]) keep(`taji.agent.draft.${desk}`, null);
  [globalThis.fetch, window.fetch] = prev;
});

/** The chat on a desk, `answer` what a verb answers where it is not a start's at once. */
function chat(answer: (path: string, desk: unknown) => Promise<Response> | null) {
  const posted: { path: string; body: Record<string, unknown> }[] = [];
  globalThis.fetch = window.fetch = (async (url: string, init?: RequestInit) => {
    if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
    const path = String(url).split("/verb/")[1]!;
    const body = JSON.parse(String(init?.body ?? "{}"));
    if (path.startsWith("agent/")) posted.push({ path, body });
    return answer(path, body.desk) ?? (path === "agent/start" ? started(body.desk) : Response.json({}));
  }) as unknown as typeof fetch;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  let latest!: ReturnType<typeof useChat>;
  const Probe = () => ((latest = useChat()), null);
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  undo = async () => {
    await act(async () => root.unmount());
    mount.remove();
  };
  const composer = () => latest.runtime.thread.composer;
  const thread = () => latest.runtime.thread;
  return {
    posted,
    chat: () => latest,
    composer,
    /** What the composer in view holds. */
    holds: () => {
      const { text, quote, attachments } = composer().getState();
      return { text, quote, images: attachments.map((one) => one.name), chips: latest.chips, line: latest.refusal };
    },
    send: (text: string) => act(async () => (composer().setText(text), composer().send())),
    /** The questions the thread in view draws. */
    questions: () => thread().getState().messages.filter((one) => one.role === "user").map((one) => one.content.map((part) => (part.type === "text" ? part.text : "")).join("")),
    /** Session `session`'s chat replayed: one question, its turn running or ended. */
    replay: async (session: string, text: string, running = false) => {
      await act(async () => {
        latest.setDrawn(true);
        for (const [event, data] of [["open", {}], ["prompt", { text }], ...(running ? [] : [["done", { stopReason: "end_turn" }]]), ["replayed", {}]] as [string, unknown][]) hear[session]!(event, data);
      });
      await until(() => true);
    },
    /** The first question asked again as `text`. */
    edit: (text: string) =>
      act(async () => {
        const { composer } = thread().getMessageByIndex(0);
        composer.beginEdit();
        composer.setText(text);
        composer.send();
      }),
    draw: (deskId: string) =>
      act(async () =>
        root.render(
          <QueryClientProvider client={client}>
            <Chat deskId={deskId}>
              <Probe />
            </Chat>
          </QueryClientProvider>,
        ),
      ),
  };
}
const started = (desk: unknown) => Response.json({ session: `s-${desk}`, agent: "claude", config: [], images: true });
const NOTHING = { text: "", quote: undefined, images: [], chips: [], line: null };

test("a question held for desk A's starting chat waits on A when desk B is shown, and reaches no session", async () => {
  let answerA: (() => void) | null = null;
  // A's first start is held, its next answered.
  const at = chat((path, desk) => (path === "agent/start" && desk === "a" && !answerA ? new Promise((done) => (answerA = () => done(started("a")))) : null));
  await at.draw("a");
  await at.send("Where is support?");
  await until(() => at.posted.length > 0);
  expect(at.posted.map((one) => [one.path, one.body.desk])).toEqual([["agent/start", "a"]]);
  expect(at.composer().getState().text).toBe("");

  await at.draw("b");
  await act(async () => answerA!());
  await until(() => at.chat().session === "s-b");
  expect(at.holds()).toEqual(NOTHING);
  await at.draw("a");
  await until(() => at.chat().session === "s-a");
  expect(at.holds().text).toBe("Where is support?");
  expect(at.posted.map((one) => one.path)).not.toContain("agent/prompt");
});

test("a question refused once desk B is shown leaves B's composer alone, and is whole in A's, after A's words, when A is next shown", async () => {
  let refuse!: () => void;
  const at = chat((path) => (path === "agent/prompt" ? new Promise((done) => (refuse = () => done(Response.json({ error: "ended", reason: "The agent has quit" }, { status: 410 })))) : null));
  await at.draw("a");
  await act(async () => at.chat().ensure());
  await until(() => at.chat().session === "s-a");
  await act(async () => {
    at.chat().mention(CHIP);
    at.composer().setQuote(QUOTE);
    await at.composer().addAttachment(new File([Uint8Array.from(atob(IMAGE.split(",")[1]!), (c) => c.charCodeAt(0))], "chart.png", { type: "image/png" }));
  });
  await at.send("Where is support?");
  await until(() => at.posted.some((one) => one.path === "agent/prompt"));
  await act(async () => at.composer().setText("Mine since"));

  await at.draw("b");
  await until(() => at.chat().session === "s-b");
  await act(async () => at.composer().setText("B's own"));
  await act(async () => refuse());
  await until(() => draftOf("a").text !== "Mine since");
  expect(at.holds()).toEqual({ ...NOTHING, text: "B's own" });
  expect(at.chat().said?.text).not.toBe("The agent has quit");

  await at.draw("a");
  await until(() => at.chat().session === "s-a" && at.holds().images.length > 0);
  expect(at.holds()).toEqual({ text: "Mine since\nWhere is support?", quote: QUOTE, images: ["chart.png"], chips: [CHIP], line: "The agent has quit" });
  // Once: B shown and left again finds no second copy.
  await at.draw("b");
  await until(() => at.chat().session === "s-b");
  expect(at.holds()).toMatchObject({ text: "B's own", quote: undefined, images: [], chips: [] });
});

test("messages a Stop hands back once desk B is shown wait on A", async () => {
  let stopped!: () => void;
  const at = chat((path) => (path === "agent/cancel" ? new Promise((done) => (stopped = () => done(Response.json({ queued: [{ id: "q1", text: "And the trend?" }] })))) : null));
  await at.draw("a");
  await act(async () => at.chat().ensure());
  await until(() => at.chat().session === "s-a");
  await act(async () => void at.chat().stop());
  await at.draw("b");
  await until(() => at.chat().session === "s-b");
  await act(async () => stopped());
  await until(() => draftOf("a").text !== "");
  expect([at.holds().text, draftOf("a").text]).toEqual(["", "And the trend?"]);
});

test("an edit answered once desk B is shown leaves B on its own chat, free to ask, and A opens on the fork", async () => {
  let fork!: () => void;
  let current = "s-a";
  const at = chat((path, desk) => {
    if (path === "agent/edit") return new Promise((done) => (fork = () => done(Response.json({ session: (current = "s-fork") }))));
    return path === "agent/start" && desk === "a" ? Promise.resolve(Response.json({ session: current, agent: "claude", config: [], images: true })) : null;
  });
  await at.draw("a");
  await act(async () => at.chat().ensure());
  await until(() => at.chat().session === "s-a");
  await at.replay("s-a", "Where is support?");
  await at.edit("Where is resistance?");
  await until(() => at.posted.some((one) => one.path === "agent/edit"));
  expect(at.chat().editing).toBe(true);

  await at.draw("b");
  await until(() => at.chat().session === "s-b");
  await at.replay("s-b", "What moved?");
  const { editing } = at.chat();
  await act(async () => fork());
  await until(() => true);
  expect({ editing, session: at.chat().session, questions: at.questions() }).toEqual({ editing: false, session: "s-b", questions: ["What moved?"] });
  await at.send("And why?");
  await until(() => at.posted.some((one) => one.path === "agent/prompt"));
  expect(at.posted.findLast((one) => one.path === "agent/prompt")!.body).toMatchObject({ session: "s-b", text: "And why?" });

  await at.draw("a");
  await until(() => at.chat().session === "s-fork");
});

test("a question whose post is never answered is whole in A's composer, once desk B is shown", async () => {
  let drop!: () => void;
  const at = chat((path) => (path === "agent/prompt" ? new Promise((_, fail) => (drop = () => fail(new TypeError("network")))) : null));
  await at.draw("a");
  await act(async () => at.chat().ensure());
  await until(() => at.chat().session === "s-a");
  await at.send("Where is support?");
  await until(() => at.posted.some((one) => one.path === "agent/prompt"));
  await at.draw("b");
  await until(() => at.chat().session === "s-b");
  await act(async () => drop());
  await until(() => true);
  expect(at.holds()).toEqual(NOTHING);
  await at.draw("a");
  await until(() => at.chat().session === "s-a" && at.holds().line !== null);
  expect(at.holds()).toEqual({ ...NOTHING, text: "Where is support?", line: "Taji did not answer" });
});

test("what A's question and A's Stop are answered once desk B is shown says nothing on B, whose own Stop stands", async () => {
  const answers: Record<string, (() => void)[]> = { "agent/prompt": [], "agent/cancel": [] };
  const at = chat((path) => (answers[path] ? new Promise((done) => answers[path]!.push(() => done(path === "agent/prompt" ? Response.json({}) : Response.json({ error: "session", reason: "That chat is not open" }, { status: 404 })))) : null));
  await at.draw("a");
  await act(async () => at.chat().ensure());
  await until(() => at.chat().session === "s-a");
  await at.replay("s-a", "Where is support?", true);
  await at.send("And the trend?");
  await act(async () => void at.chat().stop());
  await until(() => answers["agent/prompt"]!.length === 1 && answers["agent/cancel"]!.length === 1);

  await at.draw("b");
  await until(() => at.chat().session === "s-b");
  await at.replay("s-b", "What moved?", true);
  await act(async () => void at.chat().stop());
  expect(at.chat().stopping).toBe(true);
  await act(async () => answers["agent/prompt"]![0]!());
  await act(async () => answers["agent/cancel"]![0]!());
  await until(() => true);
  expect([at.chat().stopping, at.chat().said?.text ?? null, at.holds().line]).toEqual([true, null, null]);
});
