// A horizontal line selected on the real chart, then the chart head's Ask pressed: the press keeps the selection, so the
// ask box takes the chart's view and the selected line, and with no agent linked it offers Is this real? on that line.
// The same line selected, then the sibling tab of the chart's stack clicked: the hidden chart's bar closes and deselects.
import { quiet, registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom("http://localhost/app/");
// happy-dom has no layout, no popover API and no 2d context: the chart reads its size off the box and measures its labels on one.
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
HTMLElement.prototype.togglePopover = function (this: HTMLElement) {
  this.dataset.shown = "";
  return true;
};
window.matchMedia = ((media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

mock.module("../agent/chimes", () => ({ chime: () => {} }));
const at = (spec: string) => Bun.resolveSync(spec, import.meta.dir);
await mockModule(at("./LeftBar"), () => ({ default: () => null, useBar: () => ({ drawer: false, shown: false, toggle() {}, close() {} }) }));
await mockModule(at("./Toolbar"), () => ({ default: () => null }));
await mockModule(at("./Dock"), () => ({ default: () => null }));
await mockModule(at("../trade/Ticket"), () => ({ default: () => null }));
const host = await import("@taji/plugin/host");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
install();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { keep } = await import("@taji/plugin");
const { queryClient: client } = await import("@taji/plugin/window");
const { keepDraft } = await import("../agent/drafts");
const { agentPane } = await import("../agent/plugin");
const { default: ChartPane } = await import("../../../plugins/chart/ui/Pane");
const { wantSelected } = await import("../../../plugins/chart/ui/focus");
host.register([
  {
    id: "ask-selection",
    commands: { "chart.wantSelected@1": wantSelected },
    panes: [agentPane, { kind: "blank", label: "Blank", Icon: () => <i />, Body: () => <p>blank</p> }, { kind: "chart", label: "Chart", Icon: () => <i />, Body: ({ deskId, paneId }) => <ChartPane deskId={deskId!} paneId={paneId} active watched />, keep: true }],
  },
]);
const { default: Frame } = await import("./Frame");

const CHART = { layout: { kind: "tree", value: { root: { stack: { panes: [1], active: 1 } }, focused: 1 } }, panes: [{ paneId: 1, kind: "chart", symbol: "equity:AAPL", timeframe: "5m" }], popup: null, chart_pane_id: 1, sync: {} } as unknown as LayoutNode;
/** The chart and a blank pane as two tabs of one stack, the chart's showing. */
const TABBED = { ...CHART, layout: { kind: "tree", value: { root: { stack: { panes: [1, 2], active: 1 } }, focused: 1 } }, panes: [...CHART.panes, { paneId: 2, kind: "blank" }] } as unknown as LayoutNode;
const PLAYBOOKS = [{ id: "is-this-real", question: "Does this pattern, level or print have an edge?", params: { when: { about: null, default: null, fills: "signal" }, horizons: { about: null, default: [5, 20] } }, origin: "taji", needs: [], readiness: [] }];
const T0 = 1_791_878_400;
const bar = (i: number) => ({ symbol: "equity:AAPL", timeframe: "5m", t: T0 + 300 * i, o: 185, h: 186, l: 184, c: 185, v: 10, closed: true });

/** The desk on `layout` mounted with the chart's bars in and its horizontal `h` selected, its bar up; `cursor()` is `ui/cursor`. */
async function withSelected(layout: LayoutNode, body: (cursor: () => Record<string, unknown>) => Promise<void>) {
  keepDraft("d", { chips: [] });
  /** `ui/cursor` as the kernel holds it: what the chart last posted. */
  let cursor: Record<string, unknown> = { desk: "d", pane: 1, selection: [], time: null, price: null, at_utc: 1 };
  const served: Record<string, unknown> = {
    "desk/d/layouts": [{ id: 1, name: "Main", active: true, symbol: null, timeframe: null }],
    "desk/d/layout": layout,
    "desk/d/chart/1/view": { symbol: "equity:AAPL", timeframe: "5m" },
    "desk/d/chart/1/objects": [{ id: "h", kind: "horizontal", node: "desk/d/chart/1/objects/h" }],
    "desk/d/chart/1/objects/h": { id: "h", primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 185.5 } } }, scope: { kind: "desk" }, source: { owner: "user" }, visible: true, z_index: 0 },
    "desk/d/playbooks": PLAYBOOKS,
    "agent/adapters": [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }],
    // A desk's past chat: its empty box offers playbooks, not the first prompts.
    "agent/chats/d": [{ session: "s0", agent: "claude", title: "Earlier", at: null, pinned: false }],
  };
  const fake = (async (url: string, init?: RequestInit) => {
    const reading = String(url).split("/read/")[1];
    // Answered a turn later: in a browser the click's own document listeners, and the posts they cause, run before Ask's.
    if (reading === "ui/cursor") return new Promise<Response>((answer) => setTimeout(() => answer(Response.json(cursor)), 0));
    if (reading !== undefined) return reading in served ? Response.json(served[reading]) : new Response("{}", { status: 404 });
    const path = String(url).split("/verb/")[1];
    if (path === "ui/cursor") cursor = { ...JSON.parse(String(init?.body)), at_utc: 1 };
    return Response.json({});
  }) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  for (const [path, body] of Object.entries(served)) client.setQueryData(["read", path], body);
  await act(async () => {
    keep("taji.agent", "");
    keep("taji.composer.hide", false);
  });
  const mount = document.body.appendChild(document.createElement("div"));
  mount.className = "app";
  const root = createRoot(mount);
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view="desk" onView={() => {}} undecided={false} refused={null} />
        </QueryClientProvider>,
      ),
    );
    const asked = () => sent.findLast((ask) => ask.product === "bars" && ask.timeframe === "5m");
    await until(() => asked() !== undefined);
    await act(async () => live().frame({ type: "rows", id: asked()!.id, history: true, load: true }, barRows(Array.from({ length: 8 }, (_, i) => bar(i)))));

    // The line selected as a click on it selects it: its bar up, the kernel told.
    await until(() => document.querySelector(".chart") !== null);
    await act(async () => wantSelected("h"));
    await until(() => document.querySelector('[data-eid="pane.drawing.bar"]') !== null && (cursor.selection as string[]).includes("h"));
    await body(() => cursor);
  } finally {
    await act(async () => {
      keep("taji.composer.hide", true);
      root.unmount();
    });
    mount.remove();
    keepDraft("d", { chips: [] });
    [globalThis.fetch, window.fetch] = prev;
  }
}

/** A mouse's press and click on `target`. */
async function press(target: HTMLElement) {
  const at = { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: "mouse", isPrimary: true };
  await act(async () => {
    for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup"]) target.dispatchEvent(new (type.startsWith("pointer") ? PointerEvent : MouseEvent)(type, at));
    target.click();
  });
}

test("a line selected on the chart, then the head's Ask pressed: the box takes the chart and the selected line, and offers Is this real?", () =>
  withSelected(CHART, async (cursor) => {
    await press(document.querySelector<HTMLElement>('[data-pane-id="1"] [data-eid="pane.ask"]')!);
    const chips = () => [...document.querySelectorAll('[data-eid="agent.mention.chip"]')].map((one) => one.textContent);
    await quiet(() => chips().join() + String(cursor().selection));
    expect(chips()).toEqual(["Chart · AAPL", "Selected horizontal"]);
    expect(document.querySelector('[data-eid="agent.offer.is-this-real"]')).not.toBeNull();
  }));

test("a line selected on a chart in a stack, then the sibling tab clicked: the drawing bar is gone and the selection empty", () =>
  withSelected(TABBED, async (cursor) => {
    await press(document.querySelector<HTMLElement>('[data-eid="pane.tab"][data-pane="2"]')!);
    await until(() => document.querySelector<HTMLElement>('[data-pane-id="1"]')!.inert);
    await quiet(() => String(!!document.querySelector('[data-eid="pane.drawing.bar"]')) + String(cursor().selection));
    expect(document.querySelector('[data-eid="pane.drawing.bar"]') !== null).toBe(false);
    expect(cursor().selection).toEqual([]);
  }));
