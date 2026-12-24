import { answered, press, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, expect, spyOn, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
// The clock a button that just changed holds its press by, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
globalThis.ResizeObserver = class {
  observe() {}
  disconnect() {}
  unobserve() {}
} as unknown as typeof ResizeObserver;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient: client } = await import("@taji/plugin/window");
const host = await import("@taji/plugin/host");
host.register([{ id: "cards-stub", panes: [{ kind: "chain", label: "Option chain", Icon: () => <svg data-icon="chain" />, Body: () => null }, { kind: "taji.view", label: "View", Icon: () => <svg data-icon="view" />, Body: ({ place }) => <p data-eid="view.body">{place}</p> }] }]);
const { PaneCard } = await import("./cards");
const { default: Answers } = await import("../shell/Answers");
const { useNode } = await import("@taji/plugin");

const DESK = "d";
const LAYOUT: LayoutNode = {
  layout: { kind: "tree", value: { root: { split: { id: 9, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [7], active: 7 } } } }, focused: 1 } },
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: [
    { paneId: 1, kind: "chart", symbol: "equity:NVDA", timeframe: "D" },
    { paneId: 7, kind: "chain" },
  ],
};
const ADD = { route: `desk/${DESK}/layout/add_pane`, body: { kind: "chain", symbol: "AAPL" }, panes: [7] };
const acted = (call: string) => ({ kind: "acted", call, desk: DESK, node: `desk/${DESK}/layout` });

const posts: { url: string; body: unknown }[] = [];
let mount: HTMLElement;
let root: ReturnType<typeof createRoot>;

const FIRST = { id: 1, name: "Layout 1", active: true, symbol: null, timeframe: null, panes: [1, 7] };

/** The desk's answers over the canvas, beside the card. */
function Beside() {
  const node = useNode<LayoutNode>(`desk/${DESK}/layout`).data;
  return node?.answers ? <Answers deskId={DESK} node={node} canvas={{ w: 1200, h: 800 }} right={1200} /> : null;
}

/** The kernel's refusals by verb path, each taken once. */
const refusals = new Map<string, unknown>();

async function draw(call: string, posted: typeof ADD, layout = LAYOUT, rows = [acted("t1")], strip: unknown[] = [FIRST]) {
  const fake = (async (url: string, init?: RequestInit) => {
    if (init?.method !== "POST") return Response.json(String(url).endsWith("/layouts") ? strip : layout);
    posts.push({ url: String(url), body: init.body ? JSON.parse(String(init.body)) : null });
    const path = String(url).replace(/^.*\/verb\//, "");
    const refused = refusals.get(path);
    refusals.delete(path);
    if (refused) return Response.json(refused, { status: 409 });
    return Response.json({ node: `desk/${DESK}/layout` });
  }) as unknown as typeof fetch;
  globalThis.fetch = fake;
  window.fetch = fake;
  client.setQueryData(["read", "events"], { seq: rows.length, rows });
  client.setQueryData(["read", `desk/${DESK}/layout`], layout);
  client.setQueryData(["read", `desk/${DESK}/layouts`], strip);
  mount = document.body.appendChild(document.createElement("div"));
  root = createRoot(mount);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <PaneCard deskId={DESK} call={call} posted={posted} />
        <Beside />
      </QueryClientProvider>,
    ),
  );
  return mount;
}

/** Show pressed, until its `count` posts and the reads they started are answered: the card's last word lands inside the act. */
async function show(at: HTMLElement, count: number) {
  await press(at.querySelector('[data-eid="agent.pane.show"]')!);
  await until(() => posts.length === count);
  await answered(client);
}

afterEach(async () => {
  await act(async () => root.unmount());
  mount.remove();
  posts.length = 0;
  client.clear();
});

test("a tool call an acted row names draws one card: the kind's icon and label, the symbol, Show", async () => {
  const at = await draw("t1", ADD);
  const cards = at.querySelectorAll('[data-eid="agent.pane.card"]');
  expect(cards.length).toBe(1);
  expect(cards[0]!.querySelector('[data-icon="chain"]')).not.toBeNull();
  expect(cards[0]!.textContent).toBe("Option chain AAPLShow");
  expect(cards[0]!.getAttribute("data-pane")).toBe("7");
});

test("a chart's set_symbol names its pane off the route and the layout's symbol", async () => {
  const at = await draw("t2", { route: `desk/${DESK}/chart/1/set_symbol`, body: { symbol: "equity:NVDA" } } as never, LAYOUT, [acted("t2")]);
  expect(at.querySelector('[data-eid="agent.pane.card"]')!.textContent).toBe("Chart NVDAShow");
});

test("Show posts focus_pane for its pane", async () => {
  const at = await draw("t1", ADD);
  await show(at, 1);
  expect(posts).toContainEqual({ url: expect.stringContaining(`/verb/desk/${DESK}/layout/focus_pane`), body: { pane_id: 7 } });
});

test("a refused Show says the kernel's words on its card", async () => {
  refusals.set(`desk/${DESK}/layout/focus_pane`, { error: "gone", reason: "That pane is no longer on the desk." });
  const at = await draw("t1", ADD);
  await show(at, 1);
  expect(at.querySelector('[data-eid="agent.pane.said"]')!.textContent).toBe("That pane is no longer on the desk.");
});

test("a tool call no acted row names draws no card", async () => {
  const at = await draw("t9", ADD);
  expect(at.querySelector('[data-eid="agent.pane.card"]')).toBeNull();
});

test("a pane on the desk's second layout has Show, which picks that layout, then focuses the pane", async () => {
  const strip = [{ ...FIRST, panes: [1] }, { id: 2, name: "Layout 2", active: false, symbol: null, timeframe: null, panes: [7] }];
  const at = await draw("t1", ADD, LAYOUT, [acted("t1")], strip);
  expect(at.querySelector('[data-eid="agent.pane.card"]')!.textContent).toBe("Option chain AAPLShow");
  await show(at, 2);
  expect(posts.map((post) => [post.url.replace(/^.*\/verb\//, ""), post.body])).toEqual([
    [`desk/${DESK}/layouts/pick`, { id: 2 }],
    [`desk/${DESK}/layout/focus_pane`, { pane_id: 7 }],
  ]);
});

test("a view draws in its open answer alone, in the card once that is collapsed, and Pop out opens it again", async () => {
  const answer = { pane_id: 7, kind: "taji.view", props: {}, title: "What it is worth", chat: null, at_utc: 1, last_focus_utc: 1, lease: null };
  const held = { ...LAYOUT, panes: [LAYOUT.panes[0]!], answers: [answer], shown: 7 } as LayoutNode;
  const add = { ...ADD, body: { kind: "taji.view" } } as unknown as typeof ADD;
  const at = await draw("t1", add, held, [acted("t1")], [{ ...FIRST, panes: [1] }]);
  const drawn = () => [...at.querySelectorAll('[data-eid="view.body"]')].map((body) => body.textContent);
  const card = () => at.querySelector('[data-eid="agent.pane.card"]')!.textContent;
  expect([drawn(), card()]).toEqual([["d/7"], "What it is worthShow"]);
  clock += 500;
  await press(at.querySelector('[data-eid="answer.collapse"]')!);
  expect([drawn(), card()]).toEqual([["d/7/card"], "What it is worthKeepPop out"]);
  held.answers = [{ ...answer, last_focus_utc: 2 }] as LayoutNode["answers"];
  await show(at, 1);
  expect(posts[0]!.body).toEqual({ pane_id: 7 });
  expect([drawn(), card()]).toEqual([["d/7"], "What it is worthShow"]);
});

test("a pane no layout holds says Closed in place of Show", async () => {
  const gone = { ...LAYOUT, panes: LAYOUT.panes.filter((row) => row.paneId !== 7) };
  const at = await draw("t1", ADD, gone, [acted("t1")], [{ ...FIRST, panes: [1] }]);
  const card = at.querySelector('[data-eid="agent.pane.card"]')!;
  expect(card.textContent).toBe("Option chain AAPLClosed");
  expect(card.querySelector('[data-eid="agent.pane.show"]')).toBeNull();
});
