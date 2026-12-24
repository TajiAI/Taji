// The window's answers in a DOM over a fake kernel: a chip per answer in the order they opened, the shown one's frame,
// a recall posting `focus_pane`, Escape and the shown chip collapsing it with nothing posted, Keep posting `layout/keep`
// and saying the layers it released, Dismiss `close_pane`, a faulted answer's fault view, a written pane's mark (C1) on its head, and a
// framed answer keeping its frame while hidden.
import { answered, mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import { beforeEach, expect, spyOn, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Answer, LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
// The clock a button that just changed holds its press by, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
globalThis.ResizeObserver = class {
  observe() {}
  disconnect() {}
  unobserve() {}
} as unknown as typeof ResizeObserver;

const PATH = "desk/d1/layout";
const posted: { path: string; body: unknown }[] = [];
let node: LayoutNode;
/** The kernel hears each verb and never answers: what the window drew is its own paint. */
let held = false;
/** The lease layers `layout/keep` answers it bound on no chart. */
let released: string[] = [];
/** The Desk's stored tables by id, read at `desk/d1/tables/<id>`. */
let tables: Record<string, unknown> = {};
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  const path = String(url);
  const table = tables[path.replace("/read/desk/d1/tables/", "")];
  if (!path.startsWith("/verb/")) {
    const read = path === `/read/${PATH}` ? node : table;
    return Response.json(read ?? { error: "not_found" }, { status: read ? 200 : 404 });
  }
  posted.push({ path: path.replace("/verb/desk/d1/layout/", ""), body: init?.body ? JSON.parse(String(init.body)) : null });
  return held ? new Promise<Response>(() => {}) : Response.json(path.endsWith("/keep") ? { node: PATH, released } : {});
}) as unknown as typeof fetch;

const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { useNode } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");
register([
  {
    id: "answers-stub",
    panes: [
      { kind: "taji.card", label: "Card", Icon: () => <i />, Body: ({ paneId }) => <p data-eid="answer.body">{paneId}</p> },
      { kind: "taji.table", label: "Table", Icon: () => <i />, Body: () => <p data-eid="answer.table" /> },
    ],
  },
]);
const { default: Answers } = await import("./Answers");
const { paneBox, shooting } = await import("./capture");
const { keepAnswer } = await import("./layout");

/** Eight answers opened out of id order, the third opened focused last. */
const ANSWERS: Answer[] = [17, 12, 15, 10, 16, 11, 14, 13].map((pane_id, i) => ({
  pane_id,
  kind: "taji.card",
  props: { study: `s${pane_id}` },
  title: `Answer ${pane_id}`,
  chat: null,
  at_utc: 1_000 + pane_id,
  last_focus_utc: pane_id === 12 ? 9_000 : 2_000 + i,
  lease: null,
  badge: null,
  origin: null,
  state: null,
  sentence: null,
}));

/** The largest chart's right edge. */
let right = 1200;

function Live() {
  const read = useNode<LayoutNode>(PATH).data;
  return read ? <Answers deskId="d1" node={read} canvas={{ w: 1200, h: 800 }} right={right} /> : null;
}

async function mount(answers = ANSWERS) {
  node = { layout: { kind: "empty" }, popup: null, chart_pane_id: null, sync: { symbol: false, interval: false, crosshair: false }, panes: [], answers, shown: 12 };
  queryClient.setQueryData(["read", PATH], node);
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <Live />
    </QueryClientProvider>,
  );
  await until(() => !!host.querySelector('[data-eid="answers"]'));
  clock += 500;
  return host;
}

// What a channel ask's picture crops: the shown frame by its answer's id, nothing once collapsed.
const boxOf = (pane: string) => paneBox(document.querySelectorAll<HTMLElement>("[data-pane-id]"), pane);
const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const chips = () => [...document.querySelectorAll<HTMLElement>(".ans-chip")];

beforeEach(() => {
  queryClient.clear();
  // Held since boot, as in the window.
  queryClient.setQueryData(["read", "plugins"], []);
  posted.length = 0;
  held = false;
  released = [];
  tables = {};
});

test("eight chips in the order the answers opened, the shown one current and its frame drawn with its body", async () => {
  await mount();
  expect(chips().map((chip) => chip.textContent)).toEqual([10, 11, 12, 13, 14, 15, 16, 17].map((id) => `Answer ${id}`));
  expect(chips().map((chip) => chip.getAttribute("aria-current"))).toEqual(["false", "false", "true", "false", "false", "false", "false", "false"]);
  expect(find("answer.title")!.textContent).toBe("Answer 12");
  expect(find("answer.body")!.textContent).toBe("12");
  expect(boxOf("12")).not.toBeNull();
  expect(boxOf("15")).toBeNull();
  expect(posted).toEqual([]);
});

test("a shown answer the kernel badges draws the badge after its title, the whole sentence in its tip; a null badge draws none", async () => {
  const text = "tested on 6 names, top 2 by rank each week: Top two: 57% beat the list over 5 days, 104 picks";
  await mount(ANSWERS.map((one) => (one.pane_id === 12 ? { ...one, badge: { tested: true, text, study: "s1", at_utc: 1_700_000_000 } } : one)));
  const badge = find("answer.title")!.nextElementSibling!;
  expect(badge.className).toBe("badge");
  expect(badge.textContent).toBe(text);
  expect(badge.getAttribute("data-tip")).toBe(text);
  await press(find("answers.chip.15")!);
  await until(() => find("answer.title")!.textContent === "Answer 15");
  expect(find("answer")!.querySelector(".badge")).toBeNull();
});

test("a shown answer over a stored table prints, after its badge's line, the hosts each written plugin it folds reaches; a table no written plugin computed prints none", async () => {
  const reach = "Reaches a.example.com, b.example.com. New in levels@2: b.example.com.";
  const column = (name: string, origin: unknown) => ({ name, label: name, unit: null, how: "", origin });
  tables = {
    t1: { columns: [column("close", { origin: "yours", name: "levels@2", badge: null, lead: "Read levels@2, written on this machine: ", said: null, reach }), column("score", null)] },
    t2: { columns: [column("score", null)] },
  };
  const badge = { tested: false, text: "untested", study: null, at_utc: null };
  await mount(ANSWERS.map((one) => (one.pane_id === 12 ? { ...one, kind: "taji.table", props: { source: { table: "t1" } }, badge } : one.pane_id === 15 ? { ...one, kind: "taji.table", props: { source: { table: "t2" } }, badge } : one)));
  await until(() => !!find("answer")!.querySelector('[data-eid="pane.reach"]'));
  const printed = find("answer")!.querySelector('[data-eid="answer.title"] + .badge + [data-eid="pane.reach"]')!;
  expect(printed.textContent).toBe(reach);
  expect(printed.getAttribute("data-tip")).toBe(reach);
  await press(find("answers.chip.15")!);
  await until(() => find("answer.title")!.textContent === "Answer 15");
  // t2's read answered and drawn: before it, no line would print whatever the table holds.
  await answered(queryClient);
  expect(find("answer")!.querySelector(".badge")).not.toBeNull();
  expect(find("answer")!.querySelector('[data-eid="pane.reach"]')).toBeNull();
});

test("a faulted answer over a written product draws the fault view in place of its body: its sentence, Fix, Show as table and Revert", async () => {
  const sentence = "levels@3 threw at main.py:12: ZeroDivisionError: division by zero";
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  const versions = { follow: true, head: 3, seated: 3, versions: [1, 2, 3].map((version) => ({ version, at_utc: 0, from: null, hosts: [], note: `v${version}`, sha256: "" })) };
  queryClient.setQueryData(["read", "plugins/levels/versions"], versions);
  await mount(ANSWERS.map((one) => (one.pane_id === 12 ? { ...one, kind: "taji.table", props: { source: { product: "levels.levels" } }, origin, state: "fault" as const, sentence } : one)));
  await until(() => !!find("pane.fault.revert"));
  expect(find("answer")!.querySelector('[data-eid="pane.fault.sentence"]')!.textContent).toBe(sentence);
  const acts = ["fix", "table", "revert"].map((eid) => find(`pane.fault.${eid}`)!);
  expect(acts.map((act) => act.textContent!.slice(0, act.textContent!.length - act.querySelector("kbd")!.textContent!.length))).toEqual(["Fix ", "Show as table ", "Revert to @2 "]);
  expect(find("answer.body")).toBeNull();
});

test("an answer over a written product states its checking, waiting and stale condition as a pane does: the sentence, and no body for stale", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  for (const [state, body] of [["checking", true], ["waiting", true], ["stale", false]] as const) {
    const sentence = `levels@3 is ${state}`;
    await mount(ANSWERS.map((one) => (one.pane_id === 12 ? { ...one, origin, state, sentence } : one)));
    await until(() => find("pane.state")?.textContent?.includes(sentence) ?? false);
    expect(!!find("answer")!.querySelector(".pane-body")).toBe(body);
    expect(!!find("answer.body")).toBe(body);
    document.body.innerHTML = "";
  }
});

test("an answer this Taji cannot read draws its sentence, then why, as a pane does, and no body", async () => {
  const [sentence, unread] = ["This Taji cannot read this pane as it was saved", "root: unknown variant `gauge`"];
  await mount(ANSWERS.map((one) => (one.pane_id === 12 ? { ...one, props: null, title: null, state: "unread" as const, sentence, unread } : one)));
  await until(() => !!find("answer"));
  expect([...(find("pane.state")?.children ?? [])].map((line) => line.textContent)).toEqual([sentence, unread]);
  expect(find("answer.body")).toBeNull();
});

test("a chip recalls its answer: focus_pane posted, its frame shown, the chips where they were", async () => {
  await mount();
  await press(find("answers.chip.15")!);
  await until(() => find("answer.title")!.textContent === "Answer 15");
  expect(posted).toEqual([{ path: "focus_pane", body: { pane_id: 15 } }]);
  expect(chips().map((chip) => chip.dataset.answer)).toEqual(["10", "11", "12", "13", "14", "15", "16", "17"]);
});

test("Escape collapses the frame and posts nothing; the shown chip opens it again, and collapses it again", async () => {
  await mount();
  await press(find("answer.body")!, "Escape");
  expect(find("answer")).toBeNull();
  expect(boxOf("12")).toBeNull();
  expect(find("answers.chip.12")!.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(find("answers.chip.12"));
  await press(find("answers.chip.12")!);
  expect(find("answer.title")!.textContent).toBe("Answer 12");
  await press(find("answers.chip.12")!);
  expect(find("answer")).toBeNull();
  expect(posted).toEqual([]);
});

test("the frame opens clear of a chart's price axis; a move leaves its height its own, and its corner sets one from the height drawn, until its double click", async () => {
  await mount();
  const answers = find("answers")!;
  // A view's frame as the page lays it out: 200px of parts in a rectangle 560px high.
  const down = () => parseInt(answers.style.getPropertyValue("--ans-down"), 10);
  Object.defineProperty(document.querySelector(".ans-strip")!, "offsetTop", { get: down });
  Object.defineProperties(find("answer")!.closest(".ans-room")!, { offsetTop: { get: () => down() + 34 }, offsetHeight: { value: 200 } });
  const box = () => [...(["left", "top", "width", "height"] as const).map((side) => parseInt(answers.style[side], 10)), down(), answers.hasAttribute("data-sized")];
  const at = (type: string, on: EventTarget, x: number, y: number) => act(async () => void on.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, button: 0, bubbles: true })));
  const drag = async (eid: string, x: number, y: number) => {
    const on = find(eid)!;
    await at("pointerdown", on, 0, 0);
    await at("pointermove", on, x, y);
    await at("pointerup", on, x, y);
  };
  expect(box()).toEqual([604, 120, 528, 560, 0, false]);
  await drag("answer.title", -100, 60);
  expect(box()).toEqual([504, 180, 528, 560, 0, false]);
  await drag("answer.title", 0, 1_000);
  // Let down in a rectangle that keeps the whole height for the next answer.
  expect(box()).toEqual([504, 240, 528, 560, 326, false]);
  await drag("answer.title", 0, -186);
  await drag("answer.resize", 20, 50);
  expect(box()).toEqual([504, 380, 548, 284, 0, true]);
  await act(async () => void find("answer.resize")!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  expect(box()).toEqual([604, 120, 528, 560, 0, false]);
});

test("beside a watchlist the frame opens over the chart, clear of its axis, not over the list", async () => {
  right = 950;
  await mount();
  right = 1200;
  expect(parseInt(find("answers")!.style.left, 10)).toBe(950 - 68 - 528);
});

test("a view's frame is as high as its parts while no corner sized it, and one being written keeps the whole rectangle", () => {
  const css = readFileSync(join(import.meta.dir, "answers.css"), "utf8");
  const [, room, view] = /^(\.ans:not\(\[data-sized\]\)>\.ans-room):has\((>.*)\)\{flex:0 1 auto;/m.exec(css)!;
  const drawn = (sized: string, writing: string, body: string) => {
    document.body.innerHTML = `<div class="ans" ${sized}><div class="ans-room"><section class="ans-frame"><div class="pane-body" ${writing}><section class="${body}"></section></div></section></div></div>`;
    return document.querySelector(`${room}${view}`) !== null;
  };
  expect([drawn("", "", "stv"), drawn("data-sized", "", "stv"), drawn("", "data-writing", "stv"), drawn("", "", "card")]).toEqual([true, false, false, false]);
});

test("Keep posts layout/keep for the shown answer", async () => {
  await mount();
  await press(find("answer.keep")!);
  await until(() => posted.length > 0);
  expect(posted).toEqual([{ path: "keep", body: { pane: 12 } }]);
});

test("Keep says the lease layers the kernel bound on no chart, in words; with every one bound it says nothing", async () => {
  expect(await keepAnswer("d1", 12)).toBeNull();
  released = ["taji.path_bands", "taji.session_levels"];
  expect(await keepAnswer("d1", 12)).toBe("Kept; not drawn on its chart: Path bands, Session levels");
});

test("Dismiss posts close_pane for the shown answer; before the kernel answers its chip goes and the answer focused last before it is shown", async () => {
  await mount();
  held = true;
  await press(find("answer.dismiss")!);
  await until(() => chips().length === 7);
  expect(posted).toEqual([{ path: "close_pane", body: { pane_id: 12 } }]);
  expect(find("answer.title")!.textContent).toBe("Answer 13");
});

test("a shot hides the floats but keeps the answer's glass, which is the frame's own ground", async () => {
  await mount();
  const hat = document.createElement("div");
  hat.className = "float";
  document.body.append(hat);
  const seen = await shooting(async () => ({ hat: hat.style.visibility, glass: document.querySelector<HTMLElement>(".ans-glass")!.style.visibility }));
  expect(seen).toEqual({ hat: "hidden", glass: "" });
  expect(hat.style.visibility).toBe("");
});

test("a written plugin's answer wears its mark on the head, saying Taji does not check what it draws, whether or not it reads a product, and beside it that it may trade; Taji's own wears none", async () => {
  const { default: Installed } = await import("./installed");
  const row = (id: string, reads: string[]) => ({ id, source: "written", enabled: true, claims: [], verbs: [], ui: { frame: `/plugin/${id}/frame`, name: "Taji", panes: [{ kind: `${id}.levels`, label: "Levels", icon: null }], items: [], reads, trades: id === "reader" } });
  queryClient.setQueryData(["read", "plugins"], [row("mine", []), row("reader", ["reader.levels"])]);
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Installed />
    </QueryClientProvider>,
  );
  for (const id of ["mine", "reader"]) {
    await mount([{ ...ANSWERS[1]!, kind: `${id}.levels` }]);
    const mark = find("answer")!.querySelector<HTMLElement>('[data-eid="pane.written"]');
    expect(mark?.dataset.tip).toBe(`${id}, written by your agent. Taji does not check the figures it draws.`);
    expect(mark?.nextElementSibling?.getAttribute("data-eid")).toBe(id === "reader" ? "pane.trades" : "answer.title");
    document.body.innerHTML = "";
  }
  await mount([ANSWERS[1]!]);
  expect(find("answer")!.querySelector('[data-eid="pane.written"]')).toBeNull();
});

test("a framed answer folded, or behind another, keeps its iframe, inert and no longer the shown answer, and shows that same element again; a stock one is unmounted", async () => {
  const { default: Installed } = await import("./installed");
  const row = { id: "mine", source: "written", enabled: true, claims: [], verbs: [], ui: { frame: "/plugin/mine/frame", name: "Mine", panes: [{ kind: "mine.levels", label: "Levels", icon: null }], items: [], reads: [], trades: false } };
  queryClient.setQueryData(["read", "plugins"], [row]);
  Object.assign(window, { taji: { frames: true } });
  try {
    await mountIn(
      <QueryClientProvider client={queryClient}>
        <Installed />
      </QueryClientProvider>,
    );
    await mount(ANSWERS.map((one) => (one.pane_id === 12 ? { ...one, kind: "mine.levels" } : one)));
    const frame = find("answer")!.querySelector("iframe.framed")!;
    expect(frame === null).toBe(false);
    await press(find("answers.chip.12")!);
    expect([document.querySelector("iframe.framed") === frame, find("answer") === null, boxOf("12")]).toEqual([true, true, null]);
    expect([frame.closest("section")!.hasAttribute("inert"), frame.closest(".ans-room")!.hasAttribute("inert")]).toEqual([true, true]);
    await press(find("answers.chip.12")!);
    expect(find("answer")!.querySelector("iframe.framed") === frame).toBe(true);

    await press(find("answers.chip.15")!);
    await until(() => find("answer.title")!.textContent === "Answer 15");
    expect([find("answer")!.contains(frame), frame.isConnected]).toEqual([false, true]);
    await press(find("answers.chip.15")!);
    expect(find("answer.body")).toBeNull();
    await press(find("answers.chip.12")!);
    await until(() => find("answer.title")?.textContent === "Answer 12");
    expect(find("answer")!.querySelector("iframe.framed") === frame).toBe(true);
  } finally {
    delete (window as { taji?: unknown }).taji;
  }
});

test("an answer's body reads its kind's product from the provider its row pins", async () => {
  const { PaneSource } = await import("@taji/plugin");
  const { useContext } = await import("react");
  const Body = () => {
    const at = useContext(PaneSource);
    return <p data-eid="answer.pick">{[at?.deskId, at?.paneId, at?.product, at?.provider].join(" ")}</p>;
  };
  register([{ id: "answers-pick", panes: [{ kind: "taji.about", label: "About", Icon: () => <i />, source: "filings", Body }] }]);
  await mount(ANSWERS.map((one) => (one.pane_id === 12 ? { ...one, kind: "taji.about", provider: "one" } : one)));
  await until(() => find("answer.pick") !== null);
  expect(find("answer.pick")!.textContent).toBe("d1 12 filings one");
});

test("a run's card takes its table's place in the same frame and chip", async () => {
  const one = ANSWERS.find((each) => each.pane_id === 12)!;
  await mount([{ ...one, kind: "taji.table", props: { source: { table: "t1" } }, title: "Two names" }]);
  const [frame, chip] = [find("answer")!, find("answers.chip.12")!];
  expect(find("answer.table")).not.toBeNull();

  node = { ...node, answers: [{ ...one, props: { study: "s1", table: "t1" }, title: "Do they beat the list" }] };
  await act(async () => void queryClient.setQueryData(["read", PATH], node));
  await until(() => find("answer.title")!.textContent === "Do they beat the list");
  expect(find("answer") === frame && find("answers.chip.12") === chip).toBe(true);
  expect(find("answer.table")).toBeNull();
  expect(find("answer.body")).not.toBeNull();
});
