// The window keys on an answer over the desk: ⌘S keeps the shown answer only while its frame is open, and ⌘⇧K asks about
// that answer, not the grid pane under it. A DOM over a fake kernel that answers every verb and no read.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterAll, beforeAll, expect, spyOn, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
// The clock a button that just changed holds its press by, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { mac } = await import("@taji/kit/shell/keymap");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");

register([
  {
    id: "stub",
    panes: [
      { kind: "book", label: "Book", Icon: () => <i />, Body: () => <i data-eid="test.book" /> },
      { kind: "taji.card", label: "Card", Icon: () => <i />, Body: () => <i data-eid="test.card" /> },
      { kind: "taji.table", label: "Table", Icon: () => <i />, Body: () => <i data-eid="test.table" /> },
    ],
    commands: { "chart.wantSelected@1": () => {} },
  },
]);
const { default: Frame } = await import("./Frame");

const LAYOUT: LayoutNode = {
  chart_pane_id: null,
  popup: null,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: 1, root: { stack: { panes: [1], active: 1 } } } },
  panes: [{ paneId: 1, kind: "book" }],
  answers: [{ pane_id: 12, kind: "taji.card", props: { study: "s12" }, title: "Answer 12", chat: null, at_utc: 1_000, last_focus_utc: 1_000, lease: null, badge: null, origin: null, state: null, sentence: null }],
  shown: 12,
};

const VERSIONS = { follow: true, head: 3, seated: 3, versions: [1, 2, 3].map((version) => ({ version, at_utc: 0, from: null, hosts: [], note: "", sha256: "" })) };
const posted: string[] = [];
const reported = console.error;
const measured = HTMLElement.prototype.getBoundingClientRect;
beforeAll(() => {
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return String(url).endsWith("/plugins/levels/versions") ? Promise.resolve(Response.json(VERSIONS)) : new Promise<Response>(() => {});
    posted.push(String(url));
    return Promise.resolve(Response.json(String(url).endsWith("/keep") ? { node: "desk/d/layout", released: [] } : {}));
  }) as typeof fetch;
  // The answers draw on a measured canvas; the DOM measures every box 0x0.
  HTMLElement.prototype.getBoundingClientRect = () => ({ x: 0, y: 0, left: 0, top: 0, right: 1200, bottom: 800, width: 1200, height: 800, toJSON: () => ({}) });
  console.error = () => {};
});
afterAll(() => {
  HTMLElement.prototype.getBoundingClientRect = measured;
  console.error = reported;
});

const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const press = (on: EventTarget, key: string, code: string, shift = false, alt = false) =>
  act(async () => void on.dispatchEvent(new KeyboardEvent("keydown", { key, code, shiftKey: shift, altKey: alt, metaKey: mac(), ctrlKey: !mac(), bubbles: true, cancelable: true })));

async function mount(layout: LayoutNode = LAYOUT) {
  queryClient.setQueryData(["read", "desk/d/layout"], layout);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view="desk" onView={() => {}} undecided={false} refused={null} />,
      ),
    ),
  );
  clock += 500;
  return root;
}

test("⌘S keeps the shown answer while its frame is open, and does nothing once it is collapsed", async () => {
  const root = await mount();
  expect(at("answer")).not.toBeNull();
  await press(window, "s", "KeyS");
  expect(posted.filter((url) => url.endsWith("/keep"))).toHaveLength(1);
  await press(at("test.card")!, "Escape", "Escape");
  expect(at("answer")).toBeNull();
  await press(window, "s", "KeyS");
  expect(posted.filter((url) => url.endsWith("/keep"))).toHaveLength(1);
  await act(async () => root.unmount());
});

test("⌘⇧K asks about the shown answer while its frame is open, and about the focused grid pane once it is collapsed", async () => {
  const root = await mount();
  const asked: (string | undefined)[] = [];
  const hear = (event: Event) => {
    const ask = (event.target as Element).closest<HTMLElement>('[data-eid="pane.ask"]');
    if (ask) asked.push(ask.closest<HTMLElement>("[data-pane-id]")?.dataset.paneId);
  };
  document.addEventListener("click", hear, true);
  await press(window, "K", "KeyK", true);
  await press(at("test.card")!, "Escape", "Escape");
  await press(window, "K", "KeyK", true);
  document.removeEventListener("click", hear, true);
  expect(asked).toEqual(["12", "1"]);
  await act(async () => root.unmount());
});

test("⌘⌥G shows a faulted shown answer as its stored table, its Show the fault naming the key, and back to the fault", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  queryClient.setQueryData(["read", "plugins/levels/versions"], VERSIONS);
  const [card] = LAYOUT.answers!;
  const faulted = { ...card!, kind: "taji.table", props: { source: { product: "levels.levels", words: {} } }, origin, state: "fault" as const, sentence: "levels@3 threw" };
  const root = await mount({ ...LAYOUT, answers: [faulted] });
  expect(at("pane.fault.sentence")).not.toBeNull();
  expect(["fix", "table", "revert"].map((eid) => at(`pane.fault.${eid}`)?.getAttribute("data-tip-keys"))).toEqual(["⌘ ⇧ K", "⌘ ⌥ G", "⌘ ⌥ R"]);
  expect(at("answer")!.querySelectorAll(".pane-fault kbd")).toHaveLength(3);
  await press(window, "©", "KeyG", false, true);
  expect(at("pane.fault.sentence")).toBeNull();
  expect(at("pane.state")?.textContent).toContain("levels@3 threw");
  // Its way back names its key, as the fault view's acts do.
  expect(at("pane.fault.table")?.getAttribute("data-tip-keys")).toBe("⌘ ⌥ G");
  expect(at("pane.fault.table")?.querySelector("kbd")?.textContent).toBeTruthy();
  await press(window, "©", "KeyG", false, true);
  expect(at("pane.fault.sentence")).not.toBeNull();
  await act(async () => root.unmount());
});

test("⌘⌥R reverts the shown faulted answer's tool to the version before", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  queryClient.setQueryData(["read", "plugins/levels/versions"], VERSIONS);
  const [card] = LAYOUT.answers!;
  const faulted = { ...card!, kind: "taji.table", props: { source: { product: "levels.levels", words: {} } }, origin, state: "fault" as const, sentence: "levels@3 threw" };
  const root = await mount({ ...LAYOUT, answers: [faulted] });
  await press(window, "®", "KeyR", false, true);
  expect(posted.filter((url) => url.endsWith("/seat"))).toHaveLength(1);
  await act(async () => root.unmount());
});

test("⌘⌥V opens the shown written answer's versions, its trigger naming the key", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: "Reads example.com", reach: null };
  queryClient.setQueryData(["read", "plugins/levels/versions"], VERSIONS);
  const [card] = LAYOUT.answers!;
  const root = await mount({ ...LAYOUT, answers: [{ ...card!, origin }] });
  expect(at("pane.reach")?.getAttribute("data-tip-keys")).toBe("⌘ ⌥ V");
  expect(at("versions")).toBeNull();
  await press(window, "√", "KeyV", false, true);
  await until(() => at("versions") !== null);
  expect(document.querySelectorAll('[data-eid="version"]')).toHaveLength(3);
  await act(async () => root.unmount());
});

test("⌘⌥G over an open answer no written plugin draws shows the focused faulted pane as its stored table, and back to the fault", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  queryClient.setQueryData(["read", "plugins/levels/versions"], VERSIONS);
  const faulted = { paneId: 1, kind: "taji.table", props: { source: { product: "levels.levels", words: {} } }, origin, state: "fault" as const, sentence: "levels@3 threw" };
  const root = await mount({ ...LAYOUT, panes: [faulted] });
  expect(at("answer")).not.toBeNull();
  const grid = () => document.querySelector<HTMLElement>('[data-pane-id="1"]')!;
  const fault = () => grid().querySelector('[data-eid="pane.fault.sentence"]') !== null;
  expect(fault()).toBe(true);
  await press(window, "©", "KeyG", false, true);
  expect(fault()).toBe(false);
  expect(grid().querySelector('[data-eid="pane.state"]')?.textContent).toContain("levels@3 threw");
  await press(window, "©", "KeyG", false, true);
  expect(fault()).toBe(true);
  await act(async () => root.unmount());
});

test("⌘⌥V over an open answer no written plugin draws opens the focused written grid pane's versions, its trigger naming the key", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: "Reads example.com", reach: null };
  queryClient.setQueryData(["read", "plugins/levels/versions"], VERSIONS);
  const written = { paneId: 1, kind: "taji.table", props: { source: { product: "levels.levels", words: {} } }, origin, state: null, sentence: null };
  const root = await mount({ ...LAYOUT, panes: [written] });
  expect(at("answer")).not.toBeNull();
  const trigger = document.querySelector<HTMLElement>('[data-pane-id="1"] [data-eid="pane.reach"]')!;
  expect(trigger.getAttribute("data-tip-keys")).toBe("⌘ ⌥ V");
  await press(window, "√", "KeyV", false, true);
  await until(() => at("versions") !== null);
  expect(trigger.hasAttribute("data-popup-open")).toBe(true);
  await act(async () => root.unmount());
});
