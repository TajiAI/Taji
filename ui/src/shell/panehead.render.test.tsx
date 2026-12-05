// The host's head on every pane: tabs of its stack, the ⋮ rows and the ✕, over a fetch that records the posts.
import { keyText, mac } from "@taji/kit/shell/keymap";
import { registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type { Dir, LayoutNode, Node } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { register } = await import("@taji/plugin/host");

register([
  {
    id: "head-stub",
    panes: [
      { kind: "chart", label: "Chart", Icon: () => <i />, link: true, bare: true, keep: true, Body: () => <i data-eid="bare.body" /> },
      { kind: "watchlist", label: "Watchlist", Icon: () => <i />, link: true, Body: () => <i data-eid="plain.body" /> },
      { kind: "ladder", label: "Ladder", Icon: () => <i />, Body: () => <i data-eid="plain.body" /> },
    ],
  },
]);
const { default: Canvas } = await import("./Canvas");

const stack = (panes: number[], active = panes[0]!): Node => ({ stack: { panes, active } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
const base = { popup: null, chart_pane_id: 1, sync: { symbol: false, interval: false, crosshair: false } };
const chart = (paneId: number, symbol: string) => ({ paneId, kind: "chart" as const, symbol, timeframe: "5m" });

let client: InstanceType<typeof QueryClient>;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let posts: { path: string; body: unknown }[] = [];
const realFetch = globalThis.fetch;

beforeAll(() => {
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    posts.push({ path: String(url).replace("/verb/", ""), body: JSON.parse(String(init.body)) });
    return Promise.resolve(new Response(JSON.stringify({ node: "desk/d/layout", pane_ids: [] }), { status: 200 }));
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  posts = [];
  client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function draw(node: LayoutNode) {
  client.setQueryData(["read", "desk/d/layout"], node);
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <Canvas deskId="d" maximized={false} onMaximize={() => {}} />
      </QueryClientProvider>,
    );
  });
}
const pane = (id: number) => host.querySelector(`section.pane[data-pane-id="${id}"]`)!;
const settle = (done: () => boolean) => act(async () => { for (let i = 0; i < 50 && !done(); i++) await new Promise((wake) => setTimeout(wake, 20)); });

async function openMenu(id: number) {
  await act(async () => (pane(id).querySelector('[data-eid="pane.menu"]') as HTMLElement).click());
  await settle(() => document.querySelector('[data-eid="pane.actions"]') !== null);
  const rows = [...document.querySelectorAll('[data-eid="pane.actions"] [role="menuitem"]')] as HTMLElement[];
  const word = (row: HTMLElement) => row.querySelector(".lb")?.textContent;
  return {
    labels: rows.map(word),
    disabled: rows.filter((row) => row.hasAttribute("data-disabled")).map(word),
    row: (label: string) => rows.find((row) => word(row) === label)!,
  };
}

// A stack of two charts left of a watchlist.
const stacked: LayoutNode = {
  ...base,
  layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1, 3], 3), stack([2])) } },
  panes: [chart(1, "equity:AAPL"), { paneId: 2, kind: "watchlist" }, chart(3, "equity:MSFT")],
};

test("a stack's head is a tablist of its panes, the active one selected; a click posts focus_pane", async () => {
  await draw(stacked);
  const tabs = [...pane(3).querySelectorAll('[role="tablist"] [role="tab"]')] as HTMLElement[];
  expect(tabs.map((tab) => tab.textContent)).toEqual(["AAPL · 5m", "MSFT · 5m"]);
  expect(tabs.map((tab) => tab.getAttribute("aria-selected"))).toEqual(["false", "true"]);
  // A pane alone in its stack wears its kind's word, not a tablist.
  expect(pane(2).querySelector('[role="tablist"]')).toBeNull();
  expect(pane(2).querySelector('[data-eid="pane.kind"]')?.textContent).toBe("Watchlist");

  await act(async () => tabs[0]!.click());
  expect(posts).toEqual([{ path: "desk/d/layout/focus_pane", body: { pane_id: 1 } }]);
});

test("⋮ lists Split out for a stack of two or more, and Move left disabled where nothing lies left", async () => {
  await draw(stacked);
  const menu = await openMenu(3);
  expect(menu.labels).toEqual(["Split out", "Split right", "Move left", "Move right", "Move up", "Move down", "Maximize", "Close"]);
  expect(menu.disabled).toEqual(["Move left", "Move up", "Move down"]);

  await act(async () => menu.row("Split out").click());
  expect(posts).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 3, position: "right", anchor_pane_id: 3 } }]);
});

test("⋮ on a pane alone in its stack has no Split out; Move rows post move_pane to the neighbour's side, disabled with none", async () => {
  await draw(stacked);
  const menu = await openMenu(2);
  expect(menu.labels).toEqual(["Split right", "Move left", "Move right", "Move up", "Move down", "Maximize", "Close"]);
  expect(menu.disabled).toEqual(["Move right", "Move up", "Move down"]);

  await act(async () => menu.row("Move left").click());
  expect(posts).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 2, position: "left", anchor_pane_id: 3 } }]);
});

test("⋮ Split right adds a pane of its kind on its right, and shows ⌘\\ on the focused pane alone", async () => {
  await draw(stacked);
  expect((await openMenu(1)).row("Split right").querySelector(".kb")?.textContent).toBe(keyText("⌘ \\"));
  await act(async () => void document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  const menu = await openMenu(2);
  expect(menu.row("Split right").querySelector(".kb")).toBeNull();
  await act(async () => menu.row("Split right").click());
  expect(posts).toEqual([{ path: "desk/d/layout/add_pane", body: { kind: "watchlist", position: "right", anchor_pane_id: 2 } }]);
});

test("a vertical neighbour is Move up and Move down, and Maximize is disabled while the layout holds one pane", async () => {
  await draw({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "col", 12, stack([1]), stack([2])) } },
    panes: [chart(1, "equity:AAPL"), { paneId: 2, kind: "ladder" }],
  });
  const menu = await openMenu(1);
  expect(menu.disabled).toEqual(["Move left", "Move right", "Move up"]);
  await act(async () => menu.row("Move down").click());
  expect(posts).toEqual([{ path: "desk/d/layout/move_pane", body: { pane_id: 1, position: "below", anchor_pane_id: 2 } }]);
});

test("a lone chart's head draws no title, its legend's words; two charts each keep theirs", async () => {
  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } }, panes: [chart(1, "equity:AAPL"), { paneId: 2, kind: "watchlist" }] });
  expect(['[data-eid="pane.kind"]', '[data-eid="pane.item"]'].map((one) => pane(1).querySelector(one) !== null)).toEqual([false, false]);
  expect(pane(2).querySelector('[data-eid="pane.kind"]')?.textContent).toBe("Watchlist");

  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } }, panes: [chart(1, "equity:AAPL"), chart(2, "equity:MSFT")] });
  expect([1, 2].map((id) => pane(id).querySelector('[data-eid="pane.item"]')?.textContent)).toEqual(["AAPL · 5m", "MSFT · 5m"]);
});

test("the last pane of a layout has its ✕, and it posts close_pane", async () => {
  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1]) } }, panes: [chart(1, "equity:AAPL")] });
  const close = pane(1).querySelector('[data-eid="pane.close"]') as HTMLElement;
  expect(close).not.toBeNull();
  await act(async () => close.click());
  expect(posts).toEqual([{ path: "desk/d/layout/close_pane", body: { pane_id: 1 } }]);
});

test("the focused pane's ✕ and Close row show ⌘W, another pane's ✕ none", async () => {
  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1, 2]) } }, panes: [chart(1, "equity:AAPL"), chart(2, "equity:MSFT")] });
  const close = pane(1).querySelector('[data-eid="pane.close"]') as HTMLElement;
  expect([close.dataset.tip, close.dataset.tipKeys, close.getAttribute("aria-keyshortcuts")]).toEqual(["Close the Chart pane", "⌘ W", mac() ? "Meta+W" : "Control+W"]);
  // ⌘W closes the focused pane: another pane's ✕ names no key.
  const other = pane(2).querySelector('[data-eid="pane.close"]') as HTMLElement;
  expect([other.dataset.tipKeys, other.getAttribute("aria-keyshortcuts")]).toEqual([undefined, null]);
  expect((await openMenu(1)).row("Close").querySelector(".kb")?.textContent).toBe(keyText("⌘ W"));
});

test("a popup has its title and ✕ and no ⋮", async () => {
  await draw({
    ...base,
    popup: 9,
    layout: { kind: "tree", value: { focused: 1, root: stack([1]) } },
    panes: [chart(1, "equity:AAPL"), { paneId: 9, kind: "ladder" }],
  });
  expect(pane(9).querySelector('[data-eid="pane.close"]')).not.toBeNull();
  expect(pane(9).querySelector('[data-eid="pane.menu"]')).toBeNull();
});

const keyOf = (id: number) => pane(id).querySelector('[data-eid$=".link"]') as HTMLElement | null;

// A chart in 🔶, a watchlist in 🔶, a watchlist in 💧 with no 💧 chart, and a ladder, which draws no key.
const linked: LayoutNode = {
  ...base,
  layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), split(11, "col", 12, stack([2]), split(12, "col", 18, stack([3]), stack([4])))) } },
  panes: [{ ...chart(1, "equity:AAPL"), link: "rhomb" }, { paneId: 2, kind: "watchlist", link: "rhomb" }, { paneId: 3, kind: "watchlist", link: "drop" }, { paneId: 4, kind: "ladder", link: "rhomb" }],
};

test("a kind that follows a chart leads its tools with the link key: its group's emoji, an idle group's dimmed and worded, an empty disc in none; a kind that does not has none", async () => {
  await draw(linked);
  expect(keyOf(1)?.textContent).toBe("🔶");
  expect(keyOf(1)?.hasAttribute("data-idle")).toBe(false);
  expect(keyOf(2)?.textContent).toBe("🔶");
  expect(keyOf(3)?.textContent).toBe("💧");
  expect(keyOf(3)?.hasAttribute("data-idle")).toBe(true);
  expect(keyOf(3)?.getAttribute("aria-label")).toBe("No 💧 chart on this layout: following the focused chart");
  expect(keyOf(4)).toBeNull();
  expect(keyOf(1)?.parentElement?.className).toBe("ph-tools");
  expect(keyOf(1)?.closest('[role="toolbar"]')).toBeNull();

  await draw({ ...linked, panes: linked.panes.map((one) => ({ paneId: one.paneId, kind: one.kind })) });
  expect(keyOf(2)?.textContent).toBe("");
  expect(keyOf(2)?.querySelector(".ch-link-dot")).not.toBeNull();
});

test("a pick on the key posts layout/set_link for its own pane, and the joined group again leaves", async () => {
  await draw(linked);
  const pick = async (id: number, label: string) => {
    await act(async () => keyOf(id)!.click());
    await settle(() => document.querySelector(`[data-eid="w.${id}.link.menu"]`) !== null);
    await act(async () => (document.querySelector(`[data-eid="w.${id}.link.menu"] [aria-label="${label}"]`) as HTMLElement).click());
  };
  await pick(2, "Chart syncing with leaf icon");
  await pick(2, "Chart syncing with rhomb icon");
  await pick(1, "Chart syncing with drop icon");
  expect(posts).toEqual([
    { path: "desk/d/layout/set_link", body: { pane_id: 2, link: "leaf" } },
    { path: "desk/d/layout/set_link", body: { pane_id: 2, link: null } },
    { path: "desk/d/layout/set_link", body: { pane_id: 1, link: "drop" } },
  ]);
});
