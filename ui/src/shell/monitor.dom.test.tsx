// A mini-monitor's page over the fake kernel (`mock/app/kernel.ts`), opened on `?view=monitor&desk=d&pane=<n>`: the asked pane alone,
// on a desk that is not the active one, a written plugin's in its frame under its mark, the sentence for a pane gone, and Stay on top.
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import { allowConsoleError } from "@taji/kit/test/quiet";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";
import type { Scene } from "../../mock/app/scenes";
import type { PluginRow } from "./installed";

registerDom("http://localhost/app/?n=mock");
allowConsoleError(/mock kernel: no GET/);
const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { say } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { boot, connect, register } = await import("@taji/plugin/host");
const { install } = await import("../../mock/app/kernel");
const { readOpening } = await import("./asked");
const { askPrompt } = await import("../agent/composer");
const { openLink } = await import("../link/Sheet");
const { default: Monitor } = await import("./Monitor");

const stub = (kind: string, bare?: true) => ({
  kind,
  label: kind,
  Icon: () => <i />,
  ...(bare && { bare }),
  Body: ({ chart, paneId }: { chart: string | null; paneId: number }) => <i data-eid={`body.${kind}`} data-chart={chart} data-id={paneId} />,
});
register([{ id: "monitor-stub", panes: [stub("chart", true), stub("watchlist")] }]);

const WRITTEN: PluginRow = {
  id: "levels",
  source: "written",
  enabled: true,
  claims: ["levels"],
  verbs: [],
  ui: { frame: "/plugin/levels/frame", name: "Taji", panes: [{ kind: "levels.main", label: "Levels", icon: null }], items: [], reads: [], trades: true },
};
const stack = (paneId: number) => ({ stack: { panes: [paneId], active: paneId } });
const LAYOUT: LayoutNode = {
  chart_pane_id: 1,
  popup: null,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: { kind: "tree", value: { focused: 1, root: { split: { id: 10, dir: "row", at: 12, a: stack(1), b: { split: { id: 11, dir: "col", at: 12, a: stack(2), b: { split: { id: 12, dir: "col", at: 18, a: stack(3), b: stack(4) } } } } } } } },
  panes: [
    { paneId: 1, kind: "chart", symbol: "equity:SPY", timeframe: "5m" },
    { paneId: 2, kind: "chart", symbol: "equity:QQQ", timeframe: "1h" },
    { paneId: 3, kind: "watchlist" },
    { paneId: 4, kind: "levels.main" },
  ],
};
/** The fake kernel lists each layout's panes off its node, a shelved one's at `layout@<id>`. */
const row = (id: number, active: boolean) => ({ id, name: `Layout ${id}`, active, symbol: null, timeframe: null });
const holding = (pane: number): LayoutNode => ({ ...LAYOUT, layout: { kind: "tree", value: { focused: pane, root: stack(pane) } }, panes: LAYOUT.panes.filter((one) => one.paneId === pane) });

let uninstall = () => {};
let asks: unknown[] = [];
const posts: string[] = [];
const mock = () => window as unknown as { __tree: Record<string, unknown>; __push(event: string, data: unknown): void };
const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

async function open(query: string) {
  const tree = {
    plugins: [WRITTEN],
    ui: { stage: "paper" },
    desks: [{ id: "other", name: "Other", active: true, notes: 0 }, { id: "d", name: "Day", active: false, notes: 0 }],
    "desk/d/layout": LAYOUT,
    "desk/d/layouts": [row(1, true), row(2, false)],
  };
  history.replaceState(null, "", `/app/?n=mock&view=monitor&${query}`);
  uninstall = install({ id: "monitor-test", title: "", url: "", tree } as unknown as Scene);
  const send = globalThis.fetch;
  globalThis.fetch = ((input, init) => {
    if (init?.method === "POST") posts.push(String(input));
    return send(input, init);
  }) as typeof fetch;
  const taji = (window as unknown as { taji: Record<string, unknown> }).taji;
  taji.monitor = { open: async () => null, setOnTop: async (...ask: unknown[]) => void asks.push(ask) };
  readOpening();
  await boot();
  connect();
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Monitor />
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  queryClient.clear();
  asks = [];
  posts.length = 0;
});
afterEach(() => uninstall());

test("the page draws the asked pane alone on a desk that is not the active one, a chart following itself, and switches no desk", async () => {
  await open("desk=d&pane=2");
  await until(() => at("body.chart") !== null);
  expect(document.querySelectorAll('[data-eid="pane"]').length).toBe(1);
  expect([at("body.chart")!.dataset.id, at("body.chart")!.dataset.chart, at("pane.kind")!.textContent]).toEqual(["2", "desk/d/chart/2", "QQQ · 1h"]);
  expect(at("body.watchlist")).toBeNull();
  // A bare body is the pane's own child, after its head, as `shell.css` places a chart under one.
  expect(at("body.chart")!.parentElement).toBe(at("pane"));
  expect(posts.filter((path) => path.includes("desk/"))).toEqual([]);
});

test("a pane that is no chart follows the desk's focused one", async () => {
  await open("desk=d&pane=3");
  await until(() => at("body.watchlist") !== null);
  expect(at("body.watchlist")!.dataset.chart).toBe("desk/d/chart/1");
  expect(at("pane.written")).toBeNull();
});

test("a written plugin's pane draws its frame under its mark, and beside it that it may trade", async () => {
  await open("desk=d&pane=4");
  await until(() => document.querySelector("iframe.framed") !== null && queryClient.isFetching() === 0);
  // The frame reads as it mounts, and a read's answer is drawn a turn after it lands.
  await until(() => true);
  expect(at("pane.head")!.querySelector('[data-eid="pane.written"]')?.getAttribute("aria-label")).toBe("levels, written by your agent. Taji does not check the figures it draws.");
  expect(at("pane.written")!.nextElementSibling?.getAttribute("data-eid")).toBe("pane.trades");
});

test("a pane closed, now or since, says so in one sentence; one on a layout not showing names it and the way back", async () => {
  await open("desk=d&pane=3");
  await until(() => at("body.watchlist") !== null);
  Object.assign(mock().__tree, { "desk/d/layout": holding(1), "desk/d/layout@2": holding(3) });
  await act(async () => mock().__push("changed", { path: "desk/d/layout" }));
  await until(() => at("monitor.gone") !== null);
  expect(at("body.watchlist")).toBeNull();
  expect(at("monitor.gone")!.textContent).toBe("This pane is on Layout 2, which its desk is not showing. Click that layout's tab on the desk to see it here.");
  mock().__tree["desk/d/layout@2"] = holding(2);
  await act(async () => mock().__push("changed", { path: "desk/d/layouts" }));
  await until(() => at("monitor.gone")?.textContent === "This pane was closed.");
});

test("Stay on top starts as the window is and turns that pane's window", async () => {
  await open("desk=d&pane=3&top=1");
  const top = () => at("monitor.top")!;
  expect(top().getAttribute("aria-pressed")).toBe("true");
  await press(top());
  expect(top().getAttribute("aria-pressed")).toBe("false");
  await press(top());
  expect(asks).toEqual([[3, false], [3, true]]);
});

test("reloaded under other windows, Stay on top reads off", async () => {
  await open("desk=d&pane=3&top=0");
  await until(() => at("body.watchlist") !== null);
  expect(at("monitor.top")!.getAttribute("aria-pressed")).toBe("false");
});

test("the head says a pane's note in plain words, and marks as refused where to do what only the main window can", async () => {
  await open("desk=d&pane=3");
  const said = () => [document.querySelector(".ph-said")?.textContent, document.querySelector(".ph-said")?.hasAttribute("data-plain")];
  await until(() => at("body.watchlist") !== null);
  for (const elsewhere of [askPrompt, () => openLink("vault")]) {
    await act(async () => say("Levels: no rows"));
    expect(said()).toEqual(["Levels: no rows", true]);
    await act(async () => elsewhere());
    expect(said()).toEqual(["Do this in Taji's main window.", false]);
  }
});
