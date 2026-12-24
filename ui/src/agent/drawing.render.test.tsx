// A view drawn while its agent writes it, from the chat's frames to the answer: the parts drawn stay the same mounted parts,
// each read asked once and the frame opened once; what fails or stops leaves nothing; a part added renders nothing else.
import { answered, mountIn, press as click, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, spyOn, test } from "bun:test";
import { useEffect } from "react";
import type { Answer, LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
// The clock a button that just changed holds its press by, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
let compact = false;
window.matchMedia = ((media: string) => ({ media, matches: compact && media.includes("max-width"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
Object.assign(globalThis, { visualViewport: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }) });
globalThis.ResizeObserver = class {
  observe() {}
  disconnect() {}
  unobserve() {}
} as unknown as typeof ResizeObserver;

type Frames = (event: string, data: unknown) => void;
/** The chat last followed, and where its frames go. */
let followed = "";
let hear!: Frames;
const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (session: string, onFrame: Frames) => void ([followed, hear] = [session, onFrame]) }));
/** The parts each opening of a frame grew. */
const grown: number[] = [];
const float = await import("@taji/kit/ui/Float");
mock.module("@taji/kit/ui/Float", () => ({ ...float, grow: (parts: unknown[]) => (grown.push(parts.length), []) }));
// `mine.levels` is a written plugin's pane, which a hidden answer keeps mounted.
const installed = await import("../shell/installed");
mock.module("../shell/installed", () => ({ ...installed, writtenBy: (kind: string) => (kind === "mine.levels" ? "mine" : null) }));

const { act, useState } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { useNode } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { default: Answers } = await import("../shell/Answers");
const { default: Agent } = await import("./Agent");
const { default: Chat, useChat } = await import("./Chat");

type Param = { type: string; default: unknown; max?: number; options?: { value: string }[] };
type Shape = { title?: string; params?: { growth: Param; days?: Param }; root: { type: string; children: { label: string }[] } };
const mounts: string[] = [];
let written = 0;
let icons = 0;
/** A part of a view: its mount counted, its read asked by its name. */
function Part({ label }: { label: string }) {
  const read = useNode<{ said: string }>(`part/${label}`).data;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a mount is counted once, whatever the part is then drawn with
  useEffect(() => void mounts.push(label), []);
  return <p data-part={label}>{read?.said}</p>;
}
type OnParam = (name: string, value: number | string) => void;
/** Every value the view's param was drawn with, in order. */
const growths: unknown[] = [];
/** The view's param as its control holds it: a press sets 15, or picks AMD where it is a symbol. */
function Growth({ at, onParam }: { at: unknown; onParam?: OnParam }) {
  useEffect(() => void growths.push(at), [at]);
  return <button type="button" data-eid="growth" disabled={!onParam} onClick={() => onParam?.("growth", typeof at === "string" ? "equity:AMD" : 15)}>{String(at)}</button>;
}
/** A second param: a press sets 30. */
const Days = ({ at, onParam }: { at: unknown; onParam?: OnParam }) => <button type="button" data-eid="days" onClick={() => onParam?.("days", 30)}>{String(at)}</button>;
const notes: string[] = [];
host.bindShell({ say: (note: string) => void notes.push(note) } as never);
host.register([
  {
    id: "drawing-stub",
    panes: [
      { kind: "taji.view", label: "View", Icon: () => <svg />, Body: ({ props, onParam }) => [(props as Shape).params && <Growth key="growth" at={(props as Shape).params!.growth.default} onParam={onParam} />, (props as Shape).params?.days && <Days key="days" at={(props as Shape).params!.days!.default} onParam={onParam} />, ...(props as Shape).root.children.map((child, n) => <Part key={n} label={child.label} />)] },
      { kind: "mine.levels", label: "Levels", Icon: () => <svg />, Body: () => (written++, (<p data-eid="mine.body">Levels</p>)) },
      { kind: "chain", label: "Option chain", Icon: () => (icons++, (<svg />)), Body: () => null },
    ],
  },
]);

const LAYOUT = "desk/d1/layout";
const node = (answers: Answer[] = [], shown: number | null = answers.at(-1)?.pane_id ?? null): LayoutNode => ({
  layout: { kind: "tree", value: { root: { stack: { panes: [1, 7], active: 1 } }, focused: 1 } },
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: [
    { paneId: 1, kind: "chart", symbol: "equity:NVDA", timeframe: "D" },
    { paneId: 7, kind: "chain" },
  ],
  answers,
  shown,
});
const answer = (pane_id: number, kind: string, props: unknown, title: string): Answer => ({ pane_id, kind, props, title, chat: null, at_utc: pane_id, last_focus_utc: pane_id, lease: null, badge: null, origin: null, state: null, sentence: null });
const view = (...labels: string[]): Shape => ({ title: "Gap days", root: { type: "stack", children: labels.map((label) => ({ label })) } });
const landed = (pane = 10, props = view("a", "b", "c")) => answer(pane, "taji.view", props, props.title!);

const update = (one: object): [string, unknown] => ["update", { sessionId: "s1", update: one }];
const begun = (id: string) => update({ sessionUpdate: "tool_call", toolCallId: id, title: "mcp__taji__call", status: "pending", rawInput: {}, _meta: { claudeCode: { toolName: "mcp__taji__call" } } });
/** The kernel's frame of call `id` as far as it is written. */
const grew = (id: string, props: Shape) => update({ sessionUpdate: "tool_call_update", toolCallId: id, rawInput: { route: `verb/${LAYOUT}/add_pane`, body: { kind: "taji.view", provisional: true, props } } });
const ended = (id: string, status: "completed" | "failed", pane = 10) =>
  update({ sessionUpdate: "tool_call_update", toolCallId: id, status, content: [{ type: "content", content: { type: "text", text: JSON.stringify(status === "failed" ? { error: "bad_props" } : { node: LAYOUT, pane_ids: [pane] }) } }] });

const asked: string[] = [];
/** The props posted to an answer, and what the kernel says to them. */
const posts: { pane: number; props: Shape }[] = [];
let refused = false;
/** The panes a Dismiss closed. */
const closed: number[] = [];
globalThis.fetch = window.fetch = (async (url: string, init?: RequestInit) => {
  const path = String(url).replace(/^\/(read|verb)\//, "");
  if (path.startsWith("part/")) return asked.push(path.slice(5)), Response.json({ said: `read ${path.slice(5)}` });
  if (path === `${LAYOUT}/set_props`) {
    const post = JSON.parse(String(init!.body)) as (typeof posts)[number];
    posts.push(post);
    const { days } = post.props.params ?? {};
    if (days?.max !== undefined && (days.default as number) > days.max) return Response.json({ error: "bad_props", reason: `params.days: ${days.default} is outside min and max` }, { status: 400 });
    return Response.json(refused ? { error: "bad_props", reason: "15 is outside min and max" } : {}, { status: refused ? 400 : 200 });
  }
  if (path === `${LAYOUT}/close_pane`) closed.push(JSON.parse(String(init!.body)).pane_id);
  if (path === "agent/start") return Response.json({ session: JSON.parse(String(init!.body)).desk === "d2" ? "s2" : "s1", agent: "claude", config: [] });
  return Response.json({}, { status: String(url).startsWith("/verb/") ? 200 : 404 });
}) as unknown as typeof fetch;

/** The window's desk: its answers over the canvas, which the phone has none of. */
function Desk() {
  const read = useNode<LayoutNode>(LAYOUT).data;
  return read && !compact ? <Answers deskId="d1" node={read} canvas={{ w: 1200, h: 800 }} right={1200} /> : null;
}

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const all = (eid: string) => [...document.querySelectorAll<HTMLElement>(`[data-eid="${eid}"]`)];
const part = (label: string) => document.querySelectorAll<HTMLElement>(`[data-part="${label}"]`);
/** The frame on show: the drawing's, an answer's pane id, or none. Plain values alone reach an `expect`: a node printed by a failing one is the whole document. */
const front = () => (find("answer.drawing") ? "drawing" : (find("answer")?.dataset.paneId ?? null));
const drawingChip = () => find("answers.chip.drawing")?.getAttribute("aria-expanded");
const said = () => find("agent.drawing.said")!.textContent;

const send = async (...frames: [string, unknown][]) => {
  await act(async () => frames.forEach(([event, data]) => hear(event, data)));
  await answered(queryClient);
};
const lay = async (next: LayoutNode) => {
  await act(async () => void queryClient.setQueryData(["read", LAYOUT], next));
  await answered(queryClient);
};

/** A press, and the reads what it opens asks. */
const press = async (target: Element) => {
  await click(target);
  await answered(queryClient);
};

let show!: (desk: string) => void;
/** Desk `desk` shown, its chat replayed as `frames`. */
async function shown(desk: string, ...frames: [string, unknown][]) {
  followed = "";
  await act(async () => show(desk));
  await until(() => followed !== "");
  await send(["open", {}], ...frames, ["replayed", {}]);
}
/** A chat whose turn runs over `at`'s answers; on the window both the desk and the conversation are drawn. */
async function open(at: LayoutNode = node()) {
  document.body.appendChild(document.createElement("div")).className = "fr-center";
  queryClient.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: false }]);
  queryClient.setQueryData(["read", "events"], { seq: 1, rows: [{ kind: "acted", call: "t0", desk: "d1", node: LAYOUT }] });
  queryClient.setQueryData(["read", "desk/d1/layouts"], [{ id: 1, name: "Layout 1", active: true, symbol: null, timeframe: null, panes: [1, 7] }]);
  queryClient.setQueryData(["read", LAYOUT], at);
  let chat!: ReturnType<typeof useChat>;
  const Probe = () => ((chat = useChat()), null);
  function Window() {
    const [desk, setDesk] = useState("d1");
    show = setDesk;
    return (
      <QueryClientProvider client={queryClient}>
        <Chat deskId={desk}>
          {desk === "d1" && <Desk />}
          <Probe />
          <Agent at={compact ? "sheet" : "float"} shown onAt={() => {}} onClose={() => {}} />
        </Chat>
      </QueryClientProvider>
    );
  }
  await mountIn(<Window />);
  await act(async () => void (await chat.start("claude")));
  await send(["open", {}], ["replayed", {}], ["prompt", { text: "Show me gap days" }]);
  // The conversation's own opening.
  grown.length = 0;
}

let calls = 0;
/** A call id of this test's own: one answered is never drawn again. */
let t: string;
beforeEach(() => {
  t = `c${++calls}`;
  queryClient.clear();
  compact = false;
  written = icons = 0;
  refused = false;
  growths.length = posts.length = notes.length = closed.length = 0;
  for (const list of [mounts, asked, grown]) list.length = 0;
});
// The surfaces portalled past the mounted root's own div.
afterEach(() => {
  for (const left of document.querySelectorAll(".fr-center")) left.remove();
});

test("three growing updates, then the answer: each part mounts once and its read is asked once, in one frame that opened once", async () => {
  await open();
  await send(begun(t));
  expect(front()).toBeNull();
  await send(grew(t, view("a")));
  const [frame, a, chip] = [find("answer.drawing")!, part("a")[0]!, find("answers.chip.drawing")!];
  expect([a.textContent, frame.querySelector(".pane-body")!.hasAttribute("data-writing"), chip.textContent]).toEqual(["read a", true, "Gap days"]);
  expect(frame.querySelector(".pane-head")!.textContent).toBe("Gap daysDrawing");
  expect(["answer", "answer.keep", "answer.dismiss", "pane.ask", "answer.collapse"].map((eid) => !!find(eid))).toEqual([false, false, false, false, true]);
  await send(grew(t, view("a", "b")));
  await send(grew(t, view("a", "b", "c")));
  const card = all("agent.pane.card").map((one) => one.textContent);
  expect(card).toEqual(["Gap days"]);
  // The kernel hands the props back with their keys in its own order.
  await lay(node([landed(10, { root: view("a", "b", "c").root, title: "Gap days" })]));
  await send(ended(t, "completed"));

  expect([find("answer") === frame, part("a")[0] === a, find("answers.chip.10") === chip]).toEqual([true, true, true]);
  expect([front(), drawingChip(), frame.querySelector(".pane-body")!.hasAttribute("data-writing"), !!find("answer.keep")]).toEqual(["10", undefined, false, true]);
  expect({ mounts, asked, grown: grown.length }).toEqual({ mounts: ["a", "b", "c"], asked: ["a", "b", "c"], grown: 1 });
  expect(all("agent.pane.card").map((one) => one.textContent)).toEqual(["Gap daysShow"]);
});

test("the call completing before the layout is read holds the drawing until the answer is there, by its pane id where its props differ", async () => {
  await open();
  await send(begun(t), grew(t, view("a")));
  const a = part("a")[0];
  await send(ended(t, "completed", 12));
  expect(part("a")[0] === a).toBe(true);
  await lay(node([landed(12, view("a", "b"))]));
  expect([front(), part("a")[0] === a]).toEqual(["12", true]);
  expect(mounts).toEqual(["a", "b"]);
});

test("a failed call and a stopped turn each leave no frame, and the answer shown before comes back", async () => {
  await open(node([answer(8, "mine.levels", {}, "Levels")]));
  const stopped: [string, unknown] = ["done", { stopReason: "cancelled" }];
  for (const [call, last] of [[`${t}-failed`, ended(`${t}-failed`, "failed")], [`${t}-stopped`, stopped]] as const) {
    await send(["prompt", { text: "Again" }], begun(call), grew(call, view("a")));
    expect(front()).toBe("drawing");
    expect([...document.querySelectorAll(".ans-chip")].map((chip) => [chip.textContent, chip.getAttribute("aria-current")])).toEqual([["Levels", "false"], ["Gap days", "true"]]);
    await send(last);
    expect([front(), drawingChip(), part("a").length]).toEqual(["8", undefined, 0]);
    expect(said()).toBe("");
  }
});

test("a drawing collapsed stays collapsed as it lands, and its chip opens the answer", async () => {
  await open();
  await send(begun(t), grew(t, view("a")));
  clock += 500;
  await press(find("answer.collapse")!);
  expect([front(), drawingChip()]).toEqual([null, "false"]);
  await send(grew(t, view("a", "b", "c")));
  expect(front()).toBeNull();
  await lay(node([landed()]));
  expect([front(), find("answers.chip.10")!.getAttribute("aria-expanded")]).toEqual([null, "false"]);
  await press(find("answers.chip.10")!);
  expect(front()).toBe("10");
});

test("another answer's chip shows it over the drawing, whose own chip brings it back", async () => {
  await open(node([answer(8, "mine.levels", {}, "Levels")]));
  await send(begun(t), grew(t, view("a")));
  await press(find("answers.chip.8")!);
  expect(front()).toBe("8");
  await press(find("answers.chip.drawing")!);
  expect(front()).toBe("drawing");
});

test("a call answered is never drawn again, and one of equal props opened before is not its answer", async () => {
  await open(node([landed(9)]));
  await send(begun(t), grew(t, view("a", "b", "c")));
  expect(front()).toBe("drawing");
  await lay(node([landed(9), landed(10)]));
  expect(front()).toBe("10");
  // Dismissed while the call still runs.
  await lay(node([landed(9)]));
  await send(grew(t, view("a", "b", "c", "d")));
  expect([front(), drawingChip()]).toEqual(["9", undefined]);
});

test("two calls written in one turn are drawn in their order, the second once the first has its answer", async () => {
  await open();
  const next = `${t}-next`;
  await send(begun(t), grew(t, view("a")), begun(next), grew(next, view("b")));
  // On the desk alone: an answer covered there draws in its own chat card.
  const desk = () => [...document.querySelectorAll<HTMLElement>('[data-eid="answers"] [data-part]')].map((one) => one.dataset.part);
  expect([front(), desk()]).toEqual(["drawing", ["a"]]);
  await lay(node([landed(10, view("a"))]));
  expect([front(), desk(), !!find("answers.chip.10")]).toEqual(["drawing", ["b"], true]);
  await lay(node([landed(10, view("a")), landed(11, view("b"))]));
  expect([front(), desk()]).toEqual(["11", ["b"]]);
  expect(mounts.filter((one) => one === "b")).toHaveLength(1);
});

test("a pane id a restarted kernel gives again is the new answer's", async () => {
  await open();
  for (const call of [t, `${t}-again`]) {
    await send(["prompt", { text: "Again" }], begun(call), grew(call, view("a")));
    await lay(node([landed(10, view("a"))]));
    expect(front()).toBe("10");
    await send(["done", { stopReason: "end_turn" }]);
    await lay(node());
  }
});

test("a part added renders no other call's card and no answer kept under the drawing", async () => {
  await open(node([answer(8, "mine.levels", {}, "Levels")]));
  await send(begun("t0"), update({ sessionUpdate: "tool_call_update", toolCallId: "t0", status: "completed", rawInput: { route: `verb/${LAYOUT}/add_pane`, body: { kind: "chain" } } }), begun(t), grew(t, view("a")));
  expect([all("agent.pane.card").length, icons > 0, written > 0]).toEqual([2, true, true]);
  const before = { icons, written };
  await send(grew(t, view("a", "b")));
  await send(grew(t, view("a", "b", "c")));
  expect(mounts).toEqual(["a", "b", "c"]);
  expect({ icons, written }).toEqual(before);
});

test("a screen reader hears the drawing once, however it grows, then its title as it lands", async () => {
  await open();
  const heard: string[] = [];
  const region = find("agent.drawing.said")!;
  const watch = new MutationObserver(() => void heard.push(region.textContent!));
  watch.observe(region, { childList: true, subtree: true, characterData: true });
  await send(begun(t), grew(t, view("a")));
  await send(grew(t, view("a", "b")));
  await send(grew(t, view("a", "b", "c")));
  await lay(node([landed()]));
  watch.disconnect();
  expect(region.getAttribute("role")).toBe("status");
  expect(heard).toEqual(["Drawing Gap days", "Gap days"]);
});

/** `view` with a param of 12, as the agent writes it. */
const tuned = (...labels: string[]): Shape => ({ ...view(...labels), params: { growth: { type: "number", default: 12 } } });
const picks = (...labels: string[]): Shape => ({ ...view(...labels), params: { growth: { type: "symbol", default: "equity:NVDA" } } });
const growth = () => find("growth")!;

for (const [on, written, was, now] of [
  ["window", tuned, 12, 15],
  ["phone", tuned, 12, 15],
  ["window", picks, "equity:NVDA", "equity:AMD"],
] as const)
  test(`a param you set while the view is drawn stays as it grows, and is on the answer before it takes its place: ${on}, ${now}`, async () => {
    compact = on === "phone";
    await open();
    await send(begun(t), grew(t, written("a")));
    await press(growth());
    expect([growth().textContent, posts.length]).toEqual([String(now), 0]);
    await send(grew(t, written("a", "b")));
    await send(grew(t, written("a", "b", "c")));
    const own = growth();
    await lay(node([landed(10, written("a", "b", "c"))]));
    await send(ended(t, "completed"));
    await until(() => !document.querySelector("[data-writing]"));
    expect(posts).toEqual([{ pane: 10, props: { ...written("a", "b", "c"), params: { growth: { ...written().params!.growth, default: now } } } }]);
    expect([growth() === own, growths, mounts]).toEqual([true, [was, now], ["a", "b", "c"]]);
  });

test("a param you set stays where the call is refused and the view written again, and no later turn has it", async () => {
  await open();
  await send(begun(`${t}-1`), grew(`${t}-1`, tuned("a")));
  await press(growth());
  await send(ended(`${t}-1`, "failed"), begun(`${t}-2`), grew(`${t}-2`, tuned("a", "b")));
  expect(growth().textContent).toBe("15");
  await lay(node([landed(10, tuned("a", "b"))]));
  await until(() => front() === "10");
  expect(posts.map((one) => one.props.params!.growth.default)).toEqual([15]);
  await send(["done", { stopReason: "end_turn" }], ["prompt", { text: "Again" }], begun(`${t}-3`), grew(`${t}-3`, tuned("a")));
  expect([front(), growth().textContent]).toEqual(["drawing", "12"]);
});

test("a param set in a drawing collapsed since is on its answer", async () => {
  await open();
  await send(begun(t), grew(t, tuned("a")));
  await press(growth());
  clock += 500;
  await press(find("answer.collapse")!);
  await lay(node([landed(10, tuned("a"))]));
  await until(() => find("answers.chip.10") !== null);
  expect(posts.map((one) => one.props.params!.growth.default)).toEqual([15]);
  await press(find("answers.chip.10")!);
  expect(growth().textContent).toBe("15");
});

test("a param the kernel refuses as the view lands goes back to the agent's, and says why", async () => {
  refused = true;
  await open();
  await send(begun(t), grew(t, tuned("a")));
  await press(growth());
  await lay(node([landed(10, tuned("a"))]));
  await until(() => front() === "10" && notes.length > 0);
  expect([growth().textContent, posts.length, notes]).toEqual(["12", 1, ["15 is outside min and max"]]);
});

for (const [how, on, status, stopReason] of [
  ["the turn ends", "window", "completed", "end_turn"],
  ["the turn ends", "phone", "completed", "end_turn"],
  ["Stop is pressed", "window", "completed", "cancelled"],
  ["Stop is pressed before the call says its answer", "window", null, "cancelled"],
] as const)
  test(`a param you set is on an answer the layout first shows after ${how}: ${on}`, async () => {
    compact = on === "phone";
    await open();
    await send(begun(t), grew(t, tuned("a")));
    await press(growth());
    if (status) await send(ended(t, status));
    await send(["done", { stopReason }]);
    expect(find("growth") === null).toBe(true);
    await lay(node([landed(10, tuned("a"))]));
    await until(() => find("growth") !== null);
    expect([growth().textContent, posts.map((one) => one.props.params!.growth.default)]).toEqual(["15", [15]]);
  });

const ASKED: [string, unknown] = ["prompt", { text: "Show me gap days" }];
const RUNS: [string, unknown] = ["turn", { busy: true, done: null }];
const OVER: [string, unknown] = ["turn", { busy: false, done: { stopReason: "end_turn" } }];
for (const other of ["idle", "busy"] as const) {
  // Of a call still being written, a replay holds its first frame alone.
  test(`a param you set is still on the drawing where you look at another desk, its chat ${other}, and come back as it is written`, async () => {
    await open();
    await send(begun(t), grew(t, tuned("a")));
    await press(growth());
    await shown("d2", ...(other === "busy" ? [ASKED, RUNS] : [OVER]));
    await shown("d1", ASKED, begun(t), RUNS);
    expect(front()).toBeNull();
    await send(grew(t, tuned("a", "b")));
    expect([front(), growth().textContent]).toEqual(["drawing", "15"]);
    await lay(node([landed(10, tuned("a", "b"))]));
    await send(ended(t, "completed"));
    await until(() => front() === "10");
    expect([growth().textContent, posts.map((one) => one.props.params!.growth.default)]).toEqual(["15", [15]]);
  });

  for (const turn of [RUNS, OVER])
    test(`a param you set is on an answer finished while you looked at another desk, its chat ${other}, ${turn === RUNS ? "the turn running on" : "the turn over"}`, async () => {
      await open();
      await send(begun(t), grew(t, tuned("a")));
      await press(growth());
      await shown("d2", ...(other === "busy" ? [ASKED, RUNS] : [OVER]));
      queryClient.setQueryData(["read", LAYOUT], node([landed(10, tuned("a", "b"))]));
      const whole = grew(t, tuned("a", "b"));
      await shown("d1", ASKED, begun(t), whole, ended(t, "completed"), turn);
      expect(front()).toBe("10");
      expect([growth().textContent, posts.map((one) => one.props.params!.growth.default)]).toEqual(["15", [15]]);
    });
}

test("a param you set is let go as the next turn begins, its answer not read by then", async () => {
  await open();
  await send(begun(t), grew(t, tuned("a")));
  await press(growth());
  await send(ended(t, "completed"), ["done", { stopReason: "end_turn" }]);
  await send(["prompt", { text: "Again" }]);
  await lay(node([landed(10, tuned("a"))]));
  await until(() => front() === "10");
  expect([growth().textContent, posts.length]).toEqual(["12", 0]);
});

for (const [how, days] of [
  ["no longer allows by its range", { type: "number", default: 7, max: 20 }],
  ["no longer has among its options", { type: "select", default: "7", options: [{ value: "7" }] }],
  ["no longer has", undefined],
] as const)
  test(`of two params you set, one the finished view ${how} is left out and named, and the other is on the answer`, async () => {
    const whole = (days?: Param): Shape => ({ ...view("a"), params: { growth: { type: "number", default: 12 }, ...(days && { days }) } });
    const last = whole(days as Param | undefined);
    await open();
    await send(begun(t), grew(t, whole({ type: "number", default: 7, max: 60 })));
    await press(growth());
    await press(find("days")!);
    expect([growth().textContent, find("days")!.textContent]).toEqual(["15", "30"]);
    await send(grew(t, last));
    await lay(node([landed(10, last)]));
    await send(ended(t, "completed"));
    await until(() => front() === "10" && notes.length > 0);
    expect({ growth: growth().textContent, posts, notes }).toEqual({
      growth: "15",
      posts: [{ pane: 10, props: { ...last, params: { ...last.params!, growth: { type: "number", default: 15 } } } }],
      notes: ["The finished view does not take days 30"],
    });
  });

test("on the phone the chat card draws it, and the answer's card is the same mounted parts", async () => {
  compact = true;
  await open();
  await send(begun(t), grew(t, view("a")));
  const [box, a] = [document.querySelector(".cp-pane-view")!, part("a")[0]!];
  expect([box.hasAttribute("data-writing"), a.textContent, find("agent.pane.card")!.textContent]).toEqual([true, "read a", "Gap days"]);
  await send(grew(t, view("a", "b")));
  await send(grew(t, view("a", "b", "c")));
  await lay(node([landed()]));
  await send(ended(t, "completed"));
  expect([document.querySelector(".cp-pane-view") === box, part("a")[0] === a, box.hasAttribute("data-writing"), find("agent.pane.card")!.textContent]).toEqual([true, true, false, "Gap daysKeepPop out"]);
  expect({ mounts, asked }).toEqual({ mounts: ["a", "b", "c"], asked: ["a", "b", "c"] });

  const next = `${t}-next`;
  await send(begun(next), grew(next, view("a")), ended(next, "failed"));
  expect(all("agent.pane.view")).toHaveLength(1);
});

for (const [how, away, at] of [
  ["closed while you looked at another desk", true, node()],
  ["kept while you looked at another desk", true, { ...node(), layout: { kind: "tree", value: { root: { stack: { panes: [1, 7, 10], active: 10 } }, focused: 10 } }, panes: [...node().panes, { paneId: 10, kind: "taji.view", props: view("a", "b") }] }],
  ["in no layout read since it finished", false, { ...node(), popup: 7 }],
] as [string, boolean, LayoutNode][])
  test(`a view ${how} is not drawn as being written, and the turn's next view is, with nothing you set in the first`, async () => {
    await open();
    await send(begun(t), grew(t, tuned("a")));
    await press(growth());
    if (away) {
      await shown("d2", OVER);
      queryClient.setQueryData(["read", LAYOUT], at);
      await shown("d1", ASKED, begun(t), grew(t, tuned("a", "b")), ended(t, "completed"), RUNS);
    } else {
      await send(ended(t, "completed"));
      expect(front()).toBe("drawing");
      await lay(at);
    }
    const back = [front(), drawingChip()];
    const next = `${t}-next`;
    await send(begun(next), grew(next, tuned("c")));
    expect({ back, next: [front(), part("c").length, find("growth")?.textContent] }).toEqual({ back: [null, undefined], next: ["drawing", 1, "12"] });
  });

test("a press where Collapse stood as the drawing lands does not end the answer; one once Dismiss has stood half a second does", async () => {
  await open();
  await send(begun(t), grew(t, view("a")));
  const end = () => [...find("answers")!.querySelectorAll<HTMLElement>(".pane-head button")].at(-1)!;
  clock += 500;
  expect(end().dataset.eid).toBe("answer.collapse");
  await lay(node([landed(10, view("a"))]));
  await send(ended(t, "completed"));
  expect(end().dataset.eid).toBe("answer.dismiss");
  clock += 499;
  await press(end());
  expect(closed).toEqual([]);
  clock += 1;
  await press(end());
  expect(closed).toEqual([10]);
});
