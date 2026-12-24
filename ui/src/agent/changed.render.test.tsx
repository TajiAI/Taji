// What a request changed, under its answer: the kernel's row in each state it can be in, its button's one press, and a
// row's Show, over a fake kernel that answers the reads a press rereads.
import { answered, press, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, spyOn, test } from "bun:test";
import type { Request } from "./request";

registerDom("http://localhost/app/");
// The clock a button that just changed holds its press by, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);

type Frames = (event: string, data: unknown) => void;
const subscriptions: { onFrame: Frames }[] = [];
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (_session: string, onFrame: Frames) => void subscriptions.push({ onFrame }) }));
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient: client } = await import("@taji/plugin/window");
const { heard } = await import("@taji/plugin/test");
const { default: Changed } = await import("./Changed");
const { default: Agent } = await import("./Agent");
const { default: Chat, useChat } = await import("./Chat");

const DESK = "d1";
const ours = (text: string, pane: number | null = null) => ({ text, state: "ours" as const, why: null, now: null, desk: DESK, pane });
/** Two levels, the interval and an added view, with an alert no Undo reaches. */
const DONE: Request = { id: "r1", session: "s1", undo: 4, redo: 0, changed: [ours("Level at 151.00", 1), ours("Level at 138.50", 1), ours("Chart to 5m", 1), ours("View: Gap days", 7)], stays: [{ text: "Alert at 142.30" }] };
/** The trader dragged the first level. */
const MOVED: Request = { ...DONE, undo: 3, changed: [{ ...DONE.changed[0]!, state: "stays", why: "changed", now: "151.60" }, ...DONE.changed.slice(1)] };
const TAKEN: Request = { ...MOVED, undo: 0, redo: 3, changed: [MOVED.changed[0]!, ...MOVED.changed.slice(1).map((one) => ({ ...one, state: "back" as const }))] };

/** What the kernel holds, and how it answers `agent/undo`: `then` it holds, or a refusal, once `gate` opens. */
let rows: Request[] = [];
let then: Request[] | { status: number; body: unknown } = [];
let gate: Promise<void> = Promise.resolve();
let layouts: unknown[] = [];
let posts: [string, unknown][] = [];
let root: ReturnType<typeof createRoot>;
let mount: HTMLElement;

beforeEach(() => {
  posts = [];
  gate = Promise.resolve();
  layouts = [{ id: 1, name: "Layout 1", active: true, symbol: null, timeframe: null, panes: [1, 7] }];
  subscriptions.length = 0;
  const fake = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (init?.method !== "POST") {
      if (path.endsWith("/read/agent/requests")) return Response.json({ rows });
      if (path.endsWith("/layouts")) return Response.json(layouts);
      return new Response("{}", { status: 404 });
    }
    if (path.endsWith("/agent/start")) return Response.json({ session: "s1", agent: "claude", config: [] });
    if (path.endsWith("/ui/settings/set")) return Response.json({});
    posts.push([path.replace(/^.*\/verb\//, ""), JSON.parse(String(init.body))]);
    if (!path.endsWith("/agent/undo")) return Response.json({ node: `desk/${DESK}/layout` });
    await gate;
    if (!Array.isArray(then)) return Response.json(then.body, { status: then.status });
    rows = then;
    return Response.json(rows[0]);
  }) as typeof fetch;
  globalThis.fetch = fake;
  window.fetch = fake;
});
afterEach(async () => {
  await act(async () => root.unmount());
  mount.remove();
  client.clear();
});

const at = (eid: string) => mount.querySelector<HTMLElement>(`[data-eid="agent.changed${eid}"]`);
const lines = () => [...mount.querySelectorAll(".cp-changed-row")].map((row) => [...row.children].map((part) => part.textContent).join(" | "));

async function draw(row: Request | null, deskId = DESK) {
  rows = row ? [row] : [];
  client.setQueryData(["read", "agent/requests"], { rows });
  client.setQueryData(["read", `desk/${deskId}/layouts`], layouts);
  mount = document.body.appendChild(document.createElement("div"));
  root = createRoot(mount);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Changed request="r1" deskId={deskId} />
      </QueryClientProvider>,
    ),
  );
  clock += 500;
}

/** The kernel now holds `row`, and says so. */
async function framed(row: Request) {
  rows = [row];
  await act(async () => heard("changed", { type: "changed", paths: [{ path: "agent/requests" }] }));
  await answered(client);
}

test("a request the kernel holds no row for draws nothing", async () => {
  await draw({ ...DONE, id: "another" });
  expect(mount.textContent).toBe("");
});

test("done: the count of what changed, Undo with its own, and the rows on a press, what stays last", async () => {
  await draw(DONE);
  expect(at(".open")!.textContent).toBe("Changed 5 things");
  expect(at(".open")!.getAttribute("aria-expanded")).toBe("false");
  expect(at(".undo")!.textContent).toBe("Undo 4");
  expect(lines()).toEqual([]);
  await press(at(".open")!);
  expect(at(".open")!.getAttribute("aria-expanded")).toBe("true");
  expect(lines()).toEqual(["Level at 151.00 | Show", "Level at 138.50 | Show", "Chart to 5m | Show", "View: Gap days | Show", "Alert at 142.30"]);
  expect(mount.querySelector(".cp-changed-cap")!.textContent).toBe("Stays");
  await press(at(".open")!);
  expect(lines()).toEqual([]);
});

test("opened or undone, the row comes into view; its row moving by itself scrolls nothing", async () => {
  const seen: unknown[] = [];
  const scroll = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = function (this: Element, how) {
    seen.push([this.getAttribute("data-eid"), how]);
  };
  try {
    const into = ["agent.changed", { block: "nearest" }];
    await draw(DONE);
    await press(at(".open")!);
    await until(() => seen.length === 1);
    await framed(MOVED);
    clock += 500;
    then = [TAKEN];
    await press(at(".undo")!);
    await until(() => seen.length === 2);
    expect(seen).toEqual([into, into]);
  } finally {
    Element.prototype.scrollIntoView = scroll;
  }
});

test("one thing is one thing; a request that only set an alert has no button", async () => {
  await draw({ ...DONE, undo: 0, changed: [] });
  expect(at(".open")!.textContent).toBe("Changed 1 thing");
  expect(mount.querySelectorAll("button")).toHaveLength(1);
});

test("a part the trader moves turns Undo's count at once, and its row says why it stays and its value now", async () => {
  await draw(DONE);
  await press(at(".open")!);
  await framed(MOVED);
  expect(at(".open")!.textContent).toBe("Changed 5 things");
  expect(at(".undo")!.textContent).toBe("Undo 3");
  expect(lines()).toEqual(["Level at 138.50 | Show", "Chart to 5m | Show", "View: Gap days | Show", "Level at 151.00: changed since | Now 151.60 | Show", "Alert at 142.30"]);
});

test("each reason a part stays is said in words", async () => {
  const why = (["changed", "drawn", "alert", "layout"] as const).map((one) => ({ text: one, state: "stays" as const, why: one, now: null, desk: DESK, pane: null }));
  await draw({ ...DONE, undo: 0, changed: why, stays: [] });
  await press(at(".open")!);
  expect(lines()).toEqual(["changed: changed since", "drawn: you drew on it", "alert: an alert reads it", "layout: in another layout"]);
});

test("Undo posts the request once, takes no second press while it waits, then reads Took back with Redo and what stays in view", async () => {
  await draw(MOVED);
  await press(at(".open")!);
  let open!: () => void;
  gate = new Promise((resolve) => void (open = resolve));
  then = [TAKEN];
  const button = at(".undo")!;
  await press(button);
  expect(button.textContent).toBe("Undoing…");
  expect(button.getAttribute("aria-disabled")).toBe("true");
  await press(button);
  open();
  await until(() => at(".redo") !== null);
  await answered(client);
  expect(posts).toEqual([["agent/undo", { request: "r1" }]]);
  // The one button throughout, so the keyboard's focus stays on it.
  expect(at(".redo")).toBe(button);
  expect(button.textContent).toBe("Redo");
  expect(at(".open")!.textContent).toBe("Took back 3");
  expect(at(".open")!.getAttribute("aria-expanded")).toBe("false");
  expect(mount.querySelector(".cp-changed-cap")!.textContent).toBe("Stays");
  expect(lines()).toEqual(["Level at 151.00: changed since | Now 151.60 | Show", "Alert at 142.30"]);
  await press(at(".open")!);
  expect(lines().slice(0, 3)).toEqual(["Level at 138.50", "Chart to 5m", "View: Gap days"]);
});

test("Redo posts the request with redo and the row reads as before Undo", async () => {
  await draw(TAKEN);
  then = [MOVED];
  await press(at(".redo")!);
  await until(() => at(".undo") !== null);
  await answered(client);
  expect(posts).toEqual([["agent/undo", { request: "r1", redo: true }]]);
  expect(at(".undo")!.textContent).toBe("Undo 3");
  expect(at(".open")!.textContent).toBe("Changed 5 things");
});

test("a part ⌘Z brought back after Undo is Undo 1, in view among what stays", async () => {
  await draw({ ...TAKEN, undo: 1, redo: 2, changed: [TAKEN.changed[0]!, { ...TAKEN.changed[1]!, state: "ours" }, ...TAKEN.changed.slice(2)] });
  expect(at(".undo")!.textContent).toBe("Undo 1");
  expect(lines()).toEqual(["Level at 138.50 | Show", "Level at 151.00: changed since | Now 151.60 | Show", "Alert at 142.30"]);
});

test("nothing left to take back: no button, and what the trader took back by hand says so", async () => {
  await draw({ ...DONE, undo: 0, changed: DONE.changed.map((one) => ({ ...one, state: "back" as const })) });
  expect(at(".undo")).toBeNull();
  expect(at(".redo")).toBeNull();
  await press(at(".open")!);
  expect(lines()[0]).toBe("Level at 151.00 | Taken back");
});

test("a refused press says the kernel's words and leaves the button to press again", async () => {
  await draw(DONE);
  then = { status: 404, body: { error: "not_found", reason: "Taji no longer holds that request." } };
  await press(at(".undo")!);
  await until(() => at(".said")!.textContent !== "");
  expect(at(".said")!.textContent).toBe("Taji no longer holds that request.");
  expect(at(".said")!.getAttribute("role")).toBe("alert");
  expect(at(".undo")!.textContent).toBe("Undo 4");
  then = [TAKEN];
  await press(at(".undo")!);
  await until(() => at(".redo") !== null);
  expect(at(".said")!.textContent).toBe("");
});

test("a row's press focuses its pane, first picking the layout that holds it", async () => {
  layouts = [
    { id: 1, name: "Layout 1", active: true, symbol: null, timeframe: null, panes: [1] },
    { id: 2, name: "Layout 2", active: false, symbol: null, timeframe: null, panes: [7] },
  ];
  await draw(DONE);
  await press(at(".open")!);
  const [level, , , view] = [...mount.querySelectorAll('[data-eid="agent.changed.show"]')];
  await press(level!);
  await until(() => posts.length === 1);
  await press(view!);
  await until(() => posts.length === 3);
  await answered(client);
  expect(posts).toEqual([
    [`desk/${DESK}/layout/focus_pane`, { pane_id: 1 }],
    [`desk/${DESK}/layouts/pick`, { id: 2 }],
    [`desk/${DESK}/layout/focus_pane`, { pane_id: 7 }],
  ]);
});

test("a row of another desk, or with no pane, is words and no button", async () => {
  await draw(DONE, "d2");
  await press(at(".open")!);
  expect(at(".show")).toBeNull();
  expect(lines()[0]).toBe("Level at 151.00");
});

test("every act of the row is a button the keyboard reaches", async () => {
  await draw(MOVED);
  await press(at(".open")!);
  const acts = [...mount.querySelectorAll<HTMLElement>("button")];
  expect(acts.map((one) => one.dataset.eid)).toEqual(["agent.changed.open", "agent.changed.undo", ...Array(4).fill("agent.changed.show")]);
  expect(acts.every((one) => one.tabIndex === 0)).toBe(true);
});

test("in the chat the row comes under the answer once its turn ends", async () => {
  rows = [DONE];
  client.setQueryData(["read", "agent/requests"], { rows });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: false }]);
  client.setQueryData(["read", `desk/${DESK}/layouts`], layouts);
  let latest!: ReturnType<typeof useChat>;
  const Probe = () => ((latest = useChat()), null);
  document.body.appendChild(document.createElement("div")).className = "fr-center";
  mount = document.body.appendChild(document.createElement("div"));
  root = createRoot(mount);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Chat deskId={DESK}>
          <Probe />
          <Agent at="float" onAt={() => {}} onClose={() => {}} />
        </Chat>
      </QueryClientProvider>,
    ),
  );
  await act(async () => void (await latest.start("claude")));
  const { onFrame } = subscriptions[0]!;
  await act(async () => {
    onFrame("prompt", { text: "Mark the levels", mentions: [], images: [], request: "r1" });
    onFrame("update", { update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Marked." } } });
  });
  await until(() => mount.textContent!.includes("Marked."));
  expect(at("")).toBeNull();
  await act(async () => onFrame("done", { stopReason: "end_turn" }));
  await until(() => at("") !== null);
  expect(at(".open")!.textContent).toBe("Changed 5 things");
});

test("a double click on Undo takes the changes back once: Redo, in its place, takes a press once it has stood half a second", async () => {
  await draw(MOVED);
  then = [TAKEN];
  const button = at(".undo")!;
  await press(button);
  await until(() => at(".redo") === button);
  clock += 499;
  await press(button);
  await answered(client);
  expect(posts).toEqual([["agent/undo", { request: "r1" }]]);
  clock += 1;
  await press(button);
  await answered(client);
  expect(posts.slice(1)).toEqual([["agent/undo", { request: "r1", redo: true }]]);
});
