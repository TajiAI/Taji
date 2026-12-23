// The late bodies in the window: every pane's and the shell's own pages', each drawn in the commit that opens it once
// loaded, under its title or the pane's pending line before, with the page's heading focused either way.
import { mountIn, press, quiet, registerDom, until } from "@taji/kit/test/dom";
import { beforeAll, expect, mock, test } from "bun:test";
import { globSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

registerDom("http://localhost/app/?view=desk");
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
const { act, createElement, Suspense } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient, openView } = await import("@taji/plugin/window");
const { Contained, panes, register } = await import("@taji/plugin/host");
const { late } = await import("@taji/plugin");
mock.module("../art/exchange", () => ({ mountExchange: () => ({ dispose() {} }) }));

const files = globSync("plugins/*/ui/plugin.tsx", { cwd: fileURLToPath(new URL("../../..", import.meta.url)) });
register(await Promise.all(files.map(async (file) => (await import(new URL(`../../../${file}`, import.meta.url).href)).default)));
const { default: Shell } = await import("./Shell");
const { Reloadable } = await import("../failed");
const { default: Opening } = await import("./Opening");
const { loadOf } = await import("./warm");

type Late = React.ComponentType<object> & { load?: () => Promise<void> };
const LATE = panes().flatMap((pane) =>
  (["Body", "Tools", "Preview"] as const).flatMap((part) => ((pane[part] as Late | undefined)?.load ? [[`${pane.kind} ${part}`, pane[part] as Late] as const] : [])),
);

beforeAll(() => {
  queryClient.setQueryData(["read", "desks"], [{ id: "d1", name: "Morning", active: true, notes: 0 }]);
  queryClient.setQueryData(["read", "link"], { vault: { state: "unlocked" }, accounts: [], venues: {} });
});

const LAYOUT = {
  chart_pane_id: null,
  popup: null,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: 1, root: { stack: { panes: [1], active: 1 } } } },
  panes: [{ paneId: 1, kind: "ladder" }],
};
const at = (selector: string) => document.querySelector<HTMLElement>(selector);
const shell = () => mountIn(createElement(QueryClientProvider, { client: queryClient }, <Shell />));

// First, while no test has loaded Connections.
test("pointing at the account menu's row loads its page: the open draws it in its own commit, its heading focused", async () => {
  await shell();
  await press(at('[data-eid="side.account"]')!);
  const row = at('[data-eid="side.account.connections"]')!;
  act(() => void row.dispatchEvent(new PointerEvent("pointerover", { bubbles: true })));
  await act(async () => void (await import("../connections/Page")));
  act(() => row.click());
  expect(at('[data-eid="connections"]')).not.toBeNull();
  // The title `Frame` gives a cold open is the page's own.
  expect(readFileSync(new URL("./Frame.tsx", import.meta.url), "utf8")).toContain(`page="connections" title="${at(".fr-center h1")?.textContent}"`);
  await until(() => at('[data-eid="side.account.menu"]') === null);
  expect(document.activeElement).toBe(at('[data-eid="connections"] h1'));
});

test("the panes with a late body are the ones the plugins declare", () => {
  expect(LATE.map(([name]): string => name).filter((name) => name.endsWith(" Body")).sort()).toEqual(
    ["book", "calendar", "chain", "filings", "ladder", "screener", "taji.card", "taji.levels", "taji.profile", "taji.table", "taji.view"].map((kind) => `${kind} Body`),
  );
});

test.each(LATE)("%s, once loaded, renders in the commit that opens it", async (_, Body) => {
  await Body.load!();
  let waited = 0;
  const Waiting = () => (waited++, null);
  const root = createRoot(document.createElement("div"));
  const said = console.error;
  console.error = () => {};
  try {
    // A body its fake props make throw has still been rendered: only the wait is judged.
    act(() =>
      root.render(
        <QueryClientProvider client={queryClient}>
          <Contained>
            <Suspense fallback={<Waiting />}>
              <Body {...{ deskId: "d1", chart: null, place: "d1/1", paneId: 1, active: true, maximized: false, onMaximize: null, linked: false }} />
            </Suspense>
          </Contained>
        </QueryClientProvider>,
      ),
    );
    act(() => root.unmount());
  } finally {
    console.error = said;
  }
  expect(waited).toBe(0);
});

test("a page opened before it is loaded shows its own title, focused; its body lands with the same words and the focus", async () => {
  await shell();
  act(() => openView("settings"));
  const title = at(".fr-center h1");
  expect([title?.textContent, title?.closest("[data-pending]") !== null]).toEqual(["Settings", true]);
  expect(document.activeElement).toBe(title);
  await until(() => at('[data-eid="settings"]') !== null);
  expect([...document.querySelectorAll(".fr-center h1")].map((one) => one.textContent)).toEqual(["Settings"]);
  expect(document.activeElement).toBe(at('[data-eid="settings"] h1'));
});

test("focus the reader moved while a page loaded stays where they put it", async () => {
  let land: (module: { default: () => React.ReactElement }) => void = () => {};
  const Page = late(() => new Promise<{ default: () => React.ReactElement }>((done) => (land = done)));
  const host = await mountIn(
    <main className="fr-center">
      <input />
      <Opening page="settings" title="Settings"><Page /></Opening>
    </main>,
  );
  act(() => host.querySelector("h1")!.focus());
  act(() => host.querySelector("input")!.focus());
  await act(async () => land({ default: () => <h1 tabIndex={-1} data-eid="landed">Settings</h1> }));
  await until(() => at('[data-eid="landed"]') !== null);
  expect(document.activeElement).toBe(host.querySelector("input"));
});

test("once the desk is drawn, and not before, the late bodies nobody opened load, each after 200 ms", async () => {
  let loads = 0;
  late(async () => (loads++, { default: () => <i /> }));
  /** The waits for an idle page, the test's to end: a timer here, as in a WebKit window. */
  const waits: (() => void)[] = [];
  const set = globalThis.setTimeout;
  globalThis.setTimeout = ((fn: () => void, ms?: number, ...args: unknown[]) => (ms === 200 ? waits.push(fn) : set(fn, ms, ...args))) as unknown as typeof setTimeout;
  try {
    await shell();
    await quiet(() => String(waits.length));
    expect([waits.length, loads]).toEqual([0, 0]);
    act(() => void queryClient.setQueryData(["read", "desk/d1/layout"], LAYOUT));
    await quiet(() => String(waits.length));
    expect([waits.length, loads]).toEqual([1, 0]);
    await until(() => (waits.shift()?.(), loads === 1));
  } finally {
    globalThis.setTimeout = set;
  }
});

test("the pointer or the focus on a row that opens a late body loads it", () => {
  const loads: string[] = [];
  const Body = Object.assign(late(async () => ({ default: () => <i /> })), { load: async () => void loads.push("pane") });
  register([{ id: "test-late", panes: [{ kind: "test.late", label: "Late", Icon: () => <i />, Body }] }]);
  const pages = { settings: async () => void loads.push("settings") };
  for (const eid of ["dock.app.test.late", "gallery.card.test.late", "gallery.card.test.late.menu", "side.account.settings", "ph.more.settings"]) void loadOf(eid, pages)?.();
  expect(loads).toEqual(["pane", "pane", "pane", "settings", "settings"]);
  expect([loadOf("side.account.quit", pages), loadOf("dock.app.chart", pages), loadOf("toolbar.side", pages)]).toEqual([undefined, undefined, undefined]);
});

test("a pane's body still loading says so under its head", () => {
  const Body = late(() => new Promise<{ default: () => null }>(() => {}));
  const host = document.createElement("div");
  const root = createRoot(host);
  act(() => root.render(<Reloadable><Body /></Reloadable>));
  expect(host.querySelector('[role="status"][data-pending]')?.textContent).toBe("Loading…");
  act(() => root.unmount());
});
