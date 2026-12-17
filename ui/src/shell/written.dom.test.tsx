// ⌘⌥R and ⌘⌥V on each written thing (`writtenTarget`): a written plugin pane, a chart's focused or one faulted Desk custom, a
// `taji.card` over a custom's source, and a Catalog `yours` row; a chart with no one custom to name says so and seats nothing.
// A DOM over a fake kernel that serves each base's versions and answers every verb.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { mac } = await import("@taji/kit/shell/keymap");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient, useUndoNote } = await import("@taji/plugin/window");
const { bindShell, register } = await import("@taji/plugin/host");

/** The chart stub's legend: a row per custom, its versions trigger inside, as `plugins/chart/ui/Legend.tsx` draws one. */
let legend: { base: string; fault?: boolean }[] = [];
register([
  {
    id: "stub",
    panes: [
      {
        kind: "chart",
        label: "Chart",
        Icon: () => <i />,
        Body: () => (
          <div>
            {legend.map((row) => (
              <div key={row.base} data-versions-base={row.base} data-fault={row.fault ? "true" : undefined}>
                <button type="button" data-eid="pane.legend.versions">
                  {row.base}
                </button>
              </div>
            ))}
          </div>
        ),
      },
      { kind: "taji.card", label: "Card", Icon: () => <i />, Body: () => <i data-eid="test.card" /> },
      { kind: "taji.table", label: "Table", Icon: () => <i />, Body: () => <i data-eid="test.table" /> },
    ],
    commands: { "chart.wantSelected@1": () => {} },
  },
]);
const { default: Frame } = await import("./Frame");

const layoutOf = (pane: LayoutNode["panes"][number]): LayoutNode => ({
  chart_pane_id: null,
  popup: null,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: pane.paneId, root: { stack: { panes: [pane.paneId], active: pane.paneId } } } },
  panes: [pane],
  answers: [],
  shown: null,
});
const CHART = layoutOf({ paneId: 1, kind: "chart" });

const version = (n: number, runs = true) => ({ version: n, note: `v${n}`, at_utc: 0, from: null, runs });
/** Every base's versions: three, @3 seated, each running unless a test says otherwise. */
const listed = new Map<string, unknown>();
const seats: { path: string; body: unknown }[] = [];
const said: string[] = [];
const CATALOG = [
  { kind: "indicator", id: "pulse", title: "Pulse", about: "", origin: "yours" },
  { kind: "playbook", id: "open", title: "Open", about: "", origin: "yours" },
];
const measured = HTMLElement.prototype.getBoundingClientRect;
const reported = console.error;
beforeAll(() => {
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (init?.method === "POST") {
      if (url.endsWith("/seat")) seats.push({ path: url.slice("/verb/".length), body: JSON.parse(String(init.body)) });
      return Promise.resolve(Response.json({}));
    }
    const path = new URL(url, "http://localhost").pathname.slice("/read/".length);
    if (path.endsWith("/versions")) return Promise.resolve(Response.json(listed.get(path.slice(0, -"/versions".length)) ?? { seated: 3, versions: [1, 2, 3].map((n) => version(n)) }));
    if (path === "desk/d/catalog") return Promise.resolve(Response.json({ rows: CATALOG }));
    return new Promise<Response>(() => {});
  }) as typeof fetch;
  bindShell({ say: (line) => void said.push(line) });
  HTMLElement.prototype.getBoundingClientRect = () => ({ x: 0, y: 0, left: 0, top: 0, right: 1200, bottom: 800, width: 1200, height: 800, toJSON: () => ({}) });
  console.error = () => {};
});
afterAll(() => {
  HTMLElement.prototype.getBoundingClientRect = measured;
  console.error = reported;
});
beforeEach(() => {
  seats.length = 0;
  said.length = 0;
  listed.clear();
  legend = [];
  queryClient.clear();
});

let note: string | null = null;
function Note() {
  note = useUndoNote()?.text ?? null;
  return null;
}

const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const chord = (on: EventTarget, key: string, code: string) =>
  act(async () => void on.dispatchEvent(new KeyboardEvent("keydown", { key, code, altKey: true, metaKey: mac(), ctrlKey: !mac(), bubbles: true, cancelable: true })));
const revert = (on: EventTarget = window) => chord(on, "®", "KeyR");
const versions = (on: EventTarget = window) => chord(on, "√", "KeyV");

async function mount(layout: LayoutNode, view: "desk" | "catalog" = "desk") {
  queryClient.setQueryData(["read", "desk/d/layout"], layout);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        <>
          <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view={view} onView={() => {}} undecided={false} refused={null} />
          <Note />
        </>,
      ),
    ),
  );
  return root;
}
const seated = () => until(() => seats.length > 0 || said.length > 0);
/** The legend's versions trigger each click reached, by its row's base. */
function clicked(): string[] {
  const bases: string[] = [];
  document.addEventListener("click", (event) => {
    const base = (event.target as Element).closest?.('[data-eid="pane.legend.versions"]')?.closest<HTMLElement>("[data-versions-base]")?.dataset.versionsBase;
    if (base) bases.push(base);
  }, true);
  return bases;
}

test("⌘⌥R on a focused written plugin pane seats its tool's newest older version and notes what runs", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  const root = await mount(layoutOf({ paneId: 1, kind: "taji.table", props: { source: { product: "levels.levels", words: {} } }, origin, state: null, sentence: null }));
  await revert();
  await seated();
  expect(seats).toEqual([{ path: "plugins/levels/seat", body: { version: 2 } }]);
  await until(() => note !== null);
  expect(note!).toBe("Now runs @2.");
  expect(said).toEqual([]);
  await act(async () => root.unmount());
});

test("⌘⌥R skips an older version that did not compile, and says so when none runs", async () => {
  listed.set("desk/d/indicators/pulse", { seated: 3, versions: [version(1), version(2, false), version(3)] });
  listed.set("desk/d/indicators/flat", { seated: 2, versions: [version(1, false), version(2)] });
  legend = [{ base: "desk/d/indicators/pulse", fault: true }];
  let root = await mount(CHART);
  await revert();
  await seated();
  expect(seats).toEqual([{ path: "desk/d/indicators/pulse/seat", body: { version: 1 } }]);
  await act(async () => root.unmount());
  seats.length = 0;
  legend = [{ base: "desk/d/indicators/flat", fault: true }];
  root = await mount(CHART);
  await revert();
  await seated();
  expect(seats).toEqual([]);
  expect(said).toEqual(["No earlier version runs."]);
  await act(async () => root.unmount());
});

test("on a chart, ⌘⌥R and ⌘⌥V act on the focused legend row's custom, not the faulted one", async () => {
  legend = [{ base: "desk/d/indicators/pulse" }, { base: "desk/d/indicators/broken", fault: true }];
  const bases = clicked();
  const root = await mount(CHART);
  const row = document.querySelector<HTMLElement>('[data-versions-base="desk/d/indicators/pulse"] button')!;
  await act(async () => row.focus());
  await revert(row);
  await seated();
  expect(seats).toEqual([{ path: "desk/d/indicators/pulse/seat", body: { version: 2 } }]);
  await versions(row);
  expect(bases).toEqual(["desk/d/indicators/pulse"]);
  await act(async () => root.unmount());
});

test("on a chart with nothing in its legend focused, ⌘⌥R and ⌘⌥V act on its one faulted custom", async () => {
  legend = [{ base: "desk/d/indicators/pulse" }, { base: "desk/d/indicators/broken", fault: true }];
  const bases = clicked();
  const root = await mount(CHART);
  await revert();
  await seated();
  expect(seats).toEqual([{ path: "desk/d/indicators/broken/seat", body: { version: 2 } }]);
  await versions();
  expect(bases).toEqual(["desk/d/indicators/broken"]);
  await act(async () => root.unmount());
});

test("on a chart with no one custom to name, a live one alone or two faulted, ⌘⌥R and ⌘⌥V say to focus a row and seat nothing", async () => {
  const bases = clicked();
  for (const rows of [[{ base: "desk/d/indicators/pulse" }], [{ base: "desk/d/indicators/a", fault: true }, { base: "desk/d/indicators/b", fault: true }]]) {
    legend = rows;
    said.length = 0;
    const root = await mount(CHART);
    await revert();
    await versions();
    await until(() => said.length === 2);
    expect(said).toEqual(["Focus a custom indicator's row to revert it", "Focus a custom indicator's row to open its versions"]);
    await act(async () => root.unmount());
  }
  expect(seats).toEqual([]);
  expect(bases).toEqual([]);
});

test("⌘⌥R on a focused taji.card over a custom's source seats that custom, its pin dropped", async () => {
  const root = await mount(layoutOf({ paneId: 1, kind: "taji.card", props: { indicator: "pulse@2" } }));
  await revert();
  await seated();
  expect(seats).toEqual([{ path: "desk/d/indicators/pulse/seat", body: { version: 2 } }]);
  await act(async () => root.unmount());
});

test("⌘⌥V on a focused taji.card over a custom's source opens that custom's versions from the pane head, its trigger naming the key", async () => {
  const root = await mount(layoutOf({ paneId: 1, kind: "taji.card", props: { indicator: "pulse@2" } }));
  const trigger = document.querySelector<HTMLElement>('[data-pane-id="1"] [data-eid="pane.reach"]')!;
  expect(trigger.getAttribute("data-tip-keys")).toBe("⌘ ⌥ V");
  await versions();
  await until(() => document.querySelectorAll('[data-eid="version"]').length === 3);
  expect(trigger.hasAttribute("data-popup-open")).toBe(true);
  await act(async () => root.unmount());
});

test("on the Catalog, ⌘⌥R and ⌘⌥V act on the focused yours row, a custom's and a saved playbook's", async () => {
  const root = await mount(CHART, "catalog");
  await until(() => document.querySelector('[data-eid="catalog.row.indicator.pulse"]') !== null);
  for (const [row, base] of [["indicator.pulse", "desk/d/indicators/pulse"], ["playbook.open", "desk/d/playbooks/open"]] as const) {
    seats.length = 0;
    const tr = at(`catalog.row.${row}`)!;
    expect(tr.dataset.versionsBase).toBe(base);
    await act(async () => tr.focus());
    await revert(tr);
    await seated();
    expect(seats).toEqual([{ path: `${base}/seat`, body: { version: 2 } }]);
  }
  const tr = at("catalog.row.indicator.pulse")!;
  await act(async () => tr.focus());
  await versions(tr);
  await until(() => at("versions") !== null);
  expect(at("catalog.versions.pulse")!.hasAttribute("data-popup-open")).toBe(true);
  await act(async () => root.unmount());
});
