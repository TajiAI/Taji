// What a frame of the chat's stream draws: the message it lands in and nothing else, however long the chat; a replay of any
// length in one commit, over what was drawn until it is whole.
import { answered, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, mock, test } from "bun:test";

registerDom("http://localhost/app/");

/** The fields read of a React fiber: a component that rendered in a commit carries the `PerformedWork` flag (1), and a subtree left alone keeps its `child`. */
type Fiber = { type: unknown; flags: number; child: Fiber | null; sibling: Fiber | null; alternate: Fiber | null };
/** A component that rendered, and the message it is in, numbered, if any. */
type Render = { name: string; message: number | null };
let commits: Render[][] = [];
const nameOf = (type: unknown): string => {
  const at = type as { displayName?: string; name?: string; type?: unknown; render?: unknown } | null;
  return at?.displayName ?? at?.name ?? (at?.type || at?.render ? nameOf(at.type ?? at.render) : "");
};
// A component's two fibers take turns: a message is known by the first of its two seen.
const seen = new WeakMap<Fiber, number>();
let messages = 0;
const once = (fiber: Fiber) => {
  const one = seen.get(fiber) ?? (fiber.alternate && seen.get(fiber.alternate)) ?? ++messages;
  seen.set(fiber, one);
  return one;
};
function rendered(fiber: Fiber, message: number | null = null, out: Render[] = []): Render[] {
  const name = typeof fiber.type === "string" ? "" : nameOf(fiber.type);
  const within = /^(User|Assistant)Message$/.test(name) ? once(fiber) : message;
  if (fiber.type && typeof fiber.type !== "string" && fiber.flags & 1) out.push({ name, message: within });
  if (fiber.child !== fiber.alternate?.child) for (let child = fiber.child; child; child = child.sibling) rendered(child, within, out);
  return out;
}
const messagesIn = (renders: Render[]) => new Set(renders.flatMap((one) => one.message ?? [])).size;
// React tells its developer tools of each commit: the one count of renders that needs no change to what renders.
Object.assign(globalThis, {
  __REACT_DEVTOOLS_GLOBAL_HOOK__: { supportsFiber: true, inject: () => 1, checkDCE() {}, onCommitFiberUnmount() {}, onPostCommitFiberRoot() {}, onCommitFiberRoot: (_id: number, root: { current: Fiber }) => void commits.push(rendered(root.current)) },
});

type Frames = (event: string, data: unknown) => void;
let hear!: Frames;
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (_session: string, onFrame: Frames) => void (hear = onFrame) }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Agent } = await import("./Agent");
const { default: Chat, useChat, useTranscript } = await import("./Chat");

globalThis.fetch = window.fetch = (async (url: string) =>
  String(url).endsWith("agent/start") ? Response.json({ session: "s1", agent: "claude", config: [] }) : Response.json({}, { status: String(url).includes("/verb/") ? 200 : 404 })) as unknown as typeof fetch;

type Frame = [event: string, data: unknown];
const chunk = (text: string): Frame => ["update", { update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text } } }];
const prompt = (text: string): Frame => ["prompt", { text }];
const DONE: Frame = ["done", { stopReason: "end_turn" }];
/** `count` messages, half of them questions, the last answer still running. */
const chat = (count: number): Frame[] => Array.from({ length: count / 2 }, (_, n) => [prompt(`Question ${n}`), chunk(`Answer ${n}`), DONE]).flat().slice(0, -1);
const replay = (frames: Frame[]): Frame[] => [["open", {}], ...frames, ["replayed", {}]];

let undo = async () => {};
afterEach(() => undo());

/** A chat open on `frames`, its surface shown or hidden. */
async function open(frames: Frame[], shown = true) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: false }]);
  let chat!: ReturnType<typeof useChat>;
  let transcript!: ReturnType<typeof useTranscript>;
  const Probe = () => ((chat = useChat()), (transcript = useTranscript()), null);
  const frame = document.body.appendChild(document.createElement("div"));
  frame.className = "fr-center";
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  undo = async () => {
    await act(async () => root.unmount());
    mount.remove();
    frame.remove();
  };
  const show = (on: boolean) =>
    act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId="d1">
            <Probe />
            <Agent at="float" shown={on} onAt={() => {}} onClose={() => {}} />
          </Chat>
        </QueryClientProvider>,
      ),
    );
  await show(shown);
  await act(async () => void (await chat.start("claude")));
  const send = async (...frames: Frame[]) => {
    await act(async () => frames.forEach(([event, data]) => hear(event, data)));
    await until(() => true);
  };
  await send(...replay(frames));
  await answered(client);
  const thread = () => mount.querySelector<HTMLElement>(".cp-body")!;
  /** The components each commit of `run` renders. */
  const drawn = async (run: () => Promise<unknown>) => {
    await until(() => true);
    commits = [];
    await run();
    return commits.filter((one) => one.length > 0);
  };
  return { send, show, drawn, thread, transcript: () => transcript };
}

test("a token renders the one message it lands in, and as many components at 300 messages as at 10", async () => {
  const counts: Record<string, number>[] = [];
  for (const length of [10, 300]) {
    const at = await open(chat(length));
    expect(at.thread().querySelectorAll('[data-slot="aui_user-message-root"]')).toHaveLength(length / 2);
    const renders = (await at.drawn(() => at.send(chunk(" and more")))).flat();
    expect(at.thread().textContent).toContain(`Answer ${length / 2 - 1} and more`);
    expect(messagesIn(renders)).toBe(1);
    const names = renders.map((one) => one.name).sort();
    counts.push(Object.fromEntries(names.map((name) => [name, names.filter((one) => one === name).length])));
    await undo();
    undo = async () => {};
  }
  expect(counts[1]).toEqual(counts[0]!);
}, 60_000);

/** How many commits rendered the chat's provider. */
const folds = (commits: Render[][]) => commits.filter((renders) => renders.some((one) => one.name === "Chat")).length;

test("the frames that come within one animation frame are one commit", async () => {
  const at = await open(chat(10));
  const real = globalThis.requestAnimationFrame;
  const held: FrameRequestCallback[] = [];
  globalThis.requestAnimationFrame = (run) => held.push(run);
  try {
    const before = await at.drawn(async () => {
      for (let n = 0; n < 50; n++) await at.send(chunk(` w${n}`));
    });
    expect(folds(before)).toBe(0);
    expect(folds(await at.drawn(() => act(async () => held.splice(0).forEach((run) => run(0)))))).toBe(1);
  } finally {
    globalThis.requestAnimationFrame = real;
  }
  await until(() => true);
  expect(at.thread().textContent).toContain("w48 w49");
});

test("a hidden surface folds its chat without rendering the thread, and shown again draws all of it", async () => {
  const at = await open(chat(10));
  await at.show(false);
  const renders = (await at.drawn(() => at.send(chunk(" while hidden")))).flat();
  expect(messagesIn(renders)).toBe(0);
  expect(at.transcript().items.at(-1)).toMatchObject({ text: "Answer 4 while hidden" });
  expect(at.thread().textContent).not.toContain("while hidden");
  await at.show(true);
  expect(at.thread().textContent).toContain("Answer 4 while hidden");
});

test("a 5,000-frame replay is one commit of the chat, the old transcript drawn until it", async () => {
  const at = await open(chat(10));
  const before = at.thread().textContent!;
  const words = Array.from({ length: 5_000 - 1 }, (_, n) => chunk(` w${n}`));
  // The kernel's kept frames arrive over many turns of the page.
  const during = await at.drawn(async () => {
    await at.send(["open", {}], prompt("Question 0"), ...words.slice(0, 2_500));
    await at.send(...words.slice(2_500));
  });
  expect(folds(during)).toBe(0);
  expect(at.thread().textContent).toBe(before);
  expect(folds(await at.drawn(() => at.send(["replayed", {}])))).toBe(1);
  expect(at.transcript().items).toHaveLength(2);
  expect(at.thread().textContent).toContain("w4997 w4998");
  expect(at.thread().textContent).not.toContain("Question 1");
});

test("a chat gone by the reconnect keeps what was drawn, its end under it", async () => {
  const at = await open(chat(10));
  await at.send(["open", {}], ["error", { error: "This chat is no longer open." }], ["closed", {}]);
  expect(at.thread().textContent).toContain("Question 0");
  expect(at.thread().textContent).toContain("This chat is no longer open.");
  expect(at.transcript().ended).toBe(true);
});
