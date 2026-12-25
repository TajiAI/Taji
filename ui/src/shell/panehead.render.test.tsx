// The host's head on every pane: tabs of its stack, the ⋮ rows and the ✕, over a fetch that records the posts.
import { keyText, mac } from "@taji/kit/shell/keymap";
import { registerDom, until } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type { Dir, LayoutNode, Node } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { bindShell, register, setInstalled } = await import("@taji/plugin/host");
const { useUndoNote } = await import("@taji/plugin/window");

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
const { default: Installed } = await import("./installed");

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
        <Note />
      </QueryClientProvider>,
    );
  });
}
const Note = () => <output data-refused={useUndoNote()?.refused}>{useUndoNote()?.text}</output>;
const pane = (id: number) => host.querySelector(`section.pane[data-pane-id="${id}"]`)!;

async function openMenu(id: number) {
  await act(async () => (pane(id).querySelector('[data-eid="pane.menu"]') as HTMLElement).click());
  await until(() => document.querySelector('[data-eid="pane.actions"]') !== null);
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

test("a pane the kernel titles wears its title, alone or as a tab; null leaves its kind's word", async () => {
  await draw({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1, 3], 3), stack([2])) } },
    panes: [chart(1, "equity:AAPL"), { paneId: 2, kind: "ladder", title: "Value screen: lowest P/E first" }, { paneId: 3, kind: "watchlist", title: null }],
  });
  const kind = pane(2).querySelector('[data-eid="pane.kind"]')!;
  expect(kind.textContent).toBe("Value screen: lowest P/E first");
  expect(kind.getAttribute("data-tip")).toBe("Value screen: lowest P/E first");
  expect(kind.hasAttribute("data-tip-cut")).toBe(true);
  expect([...pane(3).querySelectorAll('[role="tab"]')].map((tab) => tab.textContent)).toEqual(["AAPL · 5m", "Watchlist"]);
});

test("a pane the kernel badges draws the badge after its title, the whole sentence in its tip; a null badge draws none", async () => {
  const text = "tested on 40 names, top 5 by rank each week: Top five: 58% beat the list over 5 days, 312 picks";
  await draw({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } },
    panes: [
      { paneId: 1, kind: "ladder", title: "Momentum: ranked", badge: { tested: true, text, study: "s1", at_utc: 1_700_000_000 } },
      { paneId: 2, kind: "watchlist", title: null, badge: null },
    ],
  });
  const badge = pane(1).querySelector('[data-eid="pane.kind"] ~ .badge')!;
  expect(badge.textContent).toBe(text);
  expect(badge.getAttribute("data-tip")).toBe(text);
  expect(pane(2).querySelector(".badge")).toBeNull();

  await draw({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: stack([1]) } },
    panes: [{ paneId: 1, kind: "ladder", title: "Momentum: ranked", badge: { tested: true, text, short: "tested", study: "s1", at_utc: 1_700_000_000 } }],
  });
  const short = pane(1).querySelector(".badge")!;
  expect([short.textContent, short.getAttribute("data-tip")]).toEqual(["tested", text]);
});

test("a pane the kernel says was built from a tool draws that tool's chip; one without draws none", async () => {
  await draw({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } },
    panes: [
      { paneId: 1, kind: "ladder", from: "Thinkorswim" },
      { paneId: 2, kind: "watchlist" },
    ],
  });
  const chip = pane(1).querySelector('[data-eid="pane.from"]')!;
  expect([chip.textContent, chip.getAttribute("data-tip")]).toEqual(["Thinkorswim", "Built from Thinkorswim"]);
  expect(pane(2).querySelector('[data-eid="pane.from"]')).toBeNull();
});

test("a stored table's head prints, after its badge's line, the hosts each written plugin it folds reaches, once each; a table no written plugin computed prints none", async () => {
  const written = (name: string, reach: string | null) => ({ origin: "yours", name, badge: null, lead: `Read ${name}, written on this machine: `, said: null, reach });
  const column = (name: string, origin: unknown) => ({ name, label: name, unit: null, how: "", origin });
  const added = "Reaches a.example.com, b.example.com. New in levels@2: b.example.com.";
  client.setQueryData(["read", "desk/d/tables/t1"], {
    columns: [column("close", written("levels@2", added)), column("high", written("levels@2", added)), column("calc", written("calc@1", null)), column("score", null)],
  });
  client.setQueryData(["read", "desk/d/tables/t2"], { columns: [column("score", null)] });
  const badge = { tested: false, text: "untested", study: null, at_utc: null };
  await draw({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } },
    panes: [
      { paneId: 1, kind: "ladder", title: "Levels: ranked", props: { source: { table: "t1" } }, badge },
      { paneId: 2, kind: "ladder", title: "Value screen", props: { source: { table: "t2" } }, badge },
    ],
  });
  const reach = pane(1).querySelector('[data-eid="pane.kind"] ~ .badge + [data-eid="pane.reach"]')!;
  expect(reach.textContent).toBe(added);
  expect(reach.getAttribute("data-tip")).toBe(added);
  expect(pane(2).querySelector('[data-eid="pane.reach"]')).toBeNull();
});

test("a pane over a written plugin's product prints, after its title, the kernel's sentence naming its version and the hosts it reaches; a pane with no origin prints none", async () => {
  const lead = "Read levels@2, written on this machine: ";
  const said = `${lead}Reaches a.example.com, b.example.com. New in levels@2: b.example.com`;
  const origin = { origin: "yours" as const, name: "levels@2", badge: null, lead, said, reach: "Reaches a.example.com, b.example.com. New in levels@2: b.example.com." };
  await draw({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } },
    panes: [
      { paneId: 1, kind: "ladder", title: "Levels", props: { source: { product: "levels.levels" } }, badge: null, origin },
      { paneId: 2, kind: "ladder", title: "Bars", props: { source: { product: "bars" } }, badge: null, origin: null },
    ],
  });
  const reach = pane(1).querySelector('[data-eid="pane.kind"] ~ [data-eid="pane.reach"]')!;
  expect(reach.textContent).toBe(said);
  expect(reach.getAttribute("data-tip")).toBe(said);
  expect(pane(1).querySelector(".badge")).toBeNull();
  expect(pane(2).querySelector('[data-eid="pane.reach"]')).toBeNull();

  // A lone chart wears no title, but a written plugin's layer on it is named all the same.
  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1]) } }, panes: [{ ...chart(1, "equity:AAPL"), origin }] });
  expect(pane(1).querySelector('[data-eid="pane.kind"]')).toBeNull();
  expect(pane(1).querySelector('[data-eid="pane.reach"]')?.textContent).toBe(said);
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

test("a lone chart's head draws no title, its legend's words; a chart beside any other pane wears its kind word and item", async () => {
  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1]) } }, panes: [chart(1, "equity:AAPL")] });
  expect(['[data-eid="pane.kind"]', '[data-eid="pane.item"]'].map((one) => pane(1).querySelector(one) !== null)).toEqual([false, false]);

  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } }, panes: [chart(1, "equity:AAPL"), { paneId: 2, kind: "watchlist" }] });
  expect([pane(1).querySelector('[data-eid="pane.kind"]')?.textContent, pane(1).querySelector('[data-eid="pane.item"]')?.textContent]).toEqual(["Chart", "AAPL · 5m"]);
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

test("a written plugin's pane leads its head with a focusable mark naming its id, alone or in a stack; an installed one's has none", async () => {
  const row = (id: string, source: string) => ({
    id,
    source,
    enabled: true,
    claims: [],
    verbs: [],
    ui: { frame: `/plugin/${id}/frame`, name: "Taji", panes: [{ kind: `${id}.pane`, label: "Levels", icon: null }], items: [], reads: [] },
  });
  client.setQueryData(["read", "plugins"], [row("mine", "written"), row("theirs", "installed")]);
  const installed = document.body.appendChild(document.createElement("div"));
  const beside = createRoot(installed);
  await act(async () =>
    beside.render(
      <QueryClientProvider client={client}>
        <Installed />
      </QueryClientProvider>,
    ),
  );
  try {
    const mine = { paneId: 1, kind: "mine.pane" as const };
    const theirs = { paneId: 2, kind: "theirs.pane" as const };
    await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } }, panes: [mine, theirs] });
    const mark = pane(1).querySelector('[data-eid="pane.written"]') as HTMLElement;
    expect([mark.dataset.tip, mark.getAttribute("aria-label"), mark.tabIndex]).toEqual(["mine, written by your agent. Taji does not check the figures it draws.", "mine, written by your agent. Taji does not check the figures it draws.", 0]);
    expect(pane(1).querySelector('[data-eid="pane.kind"]')?.hasAttribute("data-tip")).toBe(false);
    expect(pane(2).querySelector('[data-eid="pane.written"]')).toBeNull();
    expect(pane(2).querySelector('[data-eid="pane.kind"]')?.getAttribute("data-tip")).toBe("Taji, an installed plugin");

    await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1, 2], 1) } }, panes: [mine, theirs] });
    expect(pane(1).querySelector('[data-eid="pane.written"]')).not.toBeNull();
  } finally {
    await act(async () => beside.unmount());
    installed.remove();
    await act(async () => void setInstalled([]));
  }
});

test("a pane of a plugin granted trades wears an order glyph named Trades beside the mark, its tip adding what the grant allows; one without the grant wears none", async () => {
  const row = (id: string, source: string, trades: boolean) => ({
    id,
    source,
    enabled: true,
    claims: [],
    verbs: [],
    ui: { frame: `/plugin/${id}/frame`, name: "Taji", panes: [{ kind: `${id}.pane`, label: "Levels", icon: null }], items: [], reads: [], trades },
  });
  client.setQueryData(["read", "plugins"], [row("mine", "written", true), row("theirs", "installed", false), row("vendor", "installed", true)]);
  const installed = document.body.appendChild(document.createElement("div"));
  const beside = createRoot(installed);
  await act(async () =>
    beside.render(
      <QueryClientProvider client={client}>
        <Installed />
      </QueryClientProvider>,
    ),
  );
  try {
    const panes = [{ paneId: 1, kind: "mine.pane" as const }, { paneId: 2, kind: "theirs.pane" as const }, { paneId: 3, kind: "vendor.pane" as const }];
    await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), split(11, "row", 12, stack([2]), stack([3]))) } }, panes });
    const grant = (id: number) => pane(id).querySelector('[data-eid="pane.trades"]') as HTMLElement | null;
    const tip = " · reads every account, stages orders in your ticket and asks to send them; each send waits for you";
    expect([grant(1)?.getAttribute("aria-label"), grant(1)?.dataset.tip]).toEqual(["Trades", `Trades${tip}`]);
    // Beside the mark: after it, ahead of the title.
    const head = [...pane(1).querySelector('[data-eid="pane.head"]')!.children].map((one) => one.getAttribute("data-eid"));
    expect(head.slice(0, 3)).toEqual(["pane.written", "pane.trades", "pane.kind"]);
    expect(grant(2)).toBeNull();
    expect(pane(3).querySelector('[data-eid="pane.written"]')).toBeNull();
    expect(grant(3)).not.toBeNull();
  } finally {
    await act(async () => beside.unmount());
    installed.remove();
    await act(async () => void setInstalled([]));
  }
});

test("a fork's mark says what it was forked from; once Taji's has changed it says so, and its act drafts the question for the agent", async () => {
  const upstream = (diverged: boolean) => ({ id: "chain", title: "Option chain", from: "chain@0123456789ab", now: diverged ? "chain@ba9876543210" : "chain@0123456789ab", diverged });
  const row = (diverged: boolean) => ({
    id: "mychain",
    source: "written",
    enabled: true,
    claims: [],
    verbs: [],
    written: { upstream: upstream(diverged) },
    ui: { frame: "/plugin/mychain/frame", name: "My option chain", panes: [{ kind: "mychain.chain", label: "My option chain", icon: null }], items: [], reads: [] },
  });
  const asked: unknown[] = [];
  const unbind = bindShell({ ask: (...args: unknown[]) => (asked.push(args), "drafted") } as never);
  const installed = document.body.appendChild(document.createElement("div"));
  const beside = createRoot(installed);
  const show = async (diverged: boolean) => {
    client.setQueryData(["read", "plugins"], [row(diverged)]);
    await act(async () =>
      beside.render(
        <QueryClientProvider client={client}>
          <Installed />
        </QueryClientProvider>,
      ),
    );
    await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1]) } }, panes: [{ paneId: 1, kind: "mychain.chain" }] });
  };
  try {
    await show(false);
    const mark = () => pane(1).querySelector('[data-eid="pane.written"]') as HTMLElement;
    expect(mark().getAttribute("aria-label")).toBe("mychain, written by your agent, forked from Option chain. Taji does not check the figures it draws.");
    expect(pane(1).querySelector('[data-eid="pane.upstream"]')).toBeNull();

    await show(true);
    const said = "mychain, written by your agent, forked from Option chain. Taji's has changed since. Taji does not check the figures it draws.";
    expect([mark().getAttribute("aria-label"), mark().dataset.tip]).toEqual([said, said]);
    await act(async () => (pane(1).querySelector('[data-eid="pane.upstream"]') as HTMLElement).click());
    expect(asked).toEqual([["taji", "What changed in Taji's option chain since I forked mychain, and should my fork take it?", null]]);

    // No composer in this window: `ask` answers "none".
    unbind();
    await act(async () => (pane(1).querySelector('[data-eid="pane.upstream"]') as HTMLElement).click());
    await act(async () => {});
    expect(pane(1).querySelector(".ph-said")?.textContent).toBe("Open the Agent panel to ask.");
  } finally {
    unbind();
    await act(async () => beside.unmount());
    installed.remove();
    await act(async () => void setInstalled([]));
  }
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
    await until(() => document.querySelector(`[data-eid="w.${id}.link.menu"]`) !== null);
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

test("a written pane's origin sentence opens its versions, each @N with its note and time, the seated one checked; picking one seats it, following, and says what runs", async () => {
  const lead = "Read levels@3, written on this machine: ";
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead, said: `${lead}untested`, reach: null };
  const at = Math.floor(Date.now() / 1000) - 3600;
  client.setQueryData(["read", "plugins/levels/versions"], {
    follow: true,
    head: 3,
    seated: 3,
    versions: [
      { version: 1, at_utc: at, from: null, hosts: [], note: "rank by momentum", sha256: "" },
      { version: 2, at_utc: at, from: null, hosts: [], note: "weight volume", sha256: "" },
      { version: 3, at_utc: at, from: "other@2", hosts: [], note: "add a cap", sha256: "" },
    ],
  });
  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1]) } }, panes: [{ paneId: 1, kind: "ladder", title: "Levels", props: { source: { product: "levels.levels" } }, badge: null, origin }] });
  const trigger = pane(1).querySelector<HTMLElement>('[data-eid="pane.reach"]')!;
  expect(trigger.tagName).toBe("BUTTON");
  expect(trigger.textContent).toBe(`${lead}untested`);
  expect(trigger.querySelector(".glass-ui-select__icon")).not.toBeNull();
  await act(async () => trigger.click());
  await until(() => document.querySelector('[data-eid="versions"]') !== null);
  const rows = [...document.querySelectorAll<HTMLElement>('[data-eid="version"]')];
  expect(rows.map((row) => row.querySelector(".pv-n")?.textContent)).toEqual(["@3", "@2", "@1"]);
  expect(rows.map((row) => row.querySelector(".pv-note")?.textContent)).toEqual(["add a cap, from other@2", "weight volume", "rank by momentum"]);
  expect(rows.map((row) => row.getAttribute("aria-checked"))).toEqual(["true", "false", "false"]);
  expect(rows.every((row) => row.querySelector(".pv-at")?.textContent === "1 hour ago")).toBe(true);
  await act(async () => rows[2]!.click());
  expect(posts).toEqual([{ path: "plugins/levels/seat", body: { version: 1 } }]);
  const note = host.querySelector("output")!;
  await until(() => note.textContent === "Now runs @1.");
  expect(note.dataset.refused).toBe("false");
});

test("a written pane's versions that could not be read say so, not that they are being read", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: "Read levels@3, written on this machine", reach: null };
  client.setDefaultOptions({ queries: { retry: false, staleTime: Infinity } });
  const held = globalThis.fetch;
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) =>
    String(url).includes("plugins/levels/versions") ? Promise.resolve(new Response(JSON.stringify({ error: "internal" }), { status: 500 })) : held(url, init)) as typeof fetch;
  await draw({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1]) } }, panes: [{ paneId: 1, kind: "ladder", title: "Levels", props: { source: { product: "levels.levels" } }, badge: null, origin }] });
  await act(async () => pane(1).querySelector<HTMLElement>('[data-eid="pane.reach"]')!.click());
  await until(() => document.querySelector('[data-eid="versions"]') !== null);
  await until(() => document.querySelector('[data-eid="versions"] [role="status"]')?.textContent !== "Reading versions");
  globalThis.fetch = held;
  expect(document.querySelector('[data-eid="versions"] [role="status"]')?.textContent).toStartWith("Could not read the versions: ");
});

test("Pop out shows in Taji's window alone, sends the pane and says why not", async () => {
  const node: LayoutNode = { ...base, layout: { kind: "tree", value: { root: stack([2]), focused: 2 } }, panes: [{ paneId: 2, kind: "watchlist" }] } as LayoutNode;
  await draw(node);
  expect(pane(2).querySelector('[data-eid="pane.popout"]')).toBeNull();
  const asks: unknown[] = [];
  const page = globalThis as { taji?: unknown };
  page.taji = { monitor: { open: async (ask: unknown) => (asks.push(ask), "4 mini-monitors are open: close one first.") } };
  try {
    await act(async () => root.render(<></>));
    await draw(node);
    await act(async () => (pane(2).querySelector('[data-eid="pane.popout"]') as HTMLElement).click());
    expect(asks).toEqual([{ desk: "d", pane: 2, title: "Watchlist" }]);
    await until(() => pane(2).querySelector(".ph-said")?.textContent === "4 mini-monitors are open: close one first.");
    // The Agent pane is a slot the main window lays the conversation over: its own tool pops that out.
    await draw({ ...node, panes: [{ paneId: 2, kind: "agent" }] } as LayoutNode);
    expect(pane(2).querySelector('[data-eid="pane.popout"]')).toBeNull();
  } finally {
    delete page.taji;
  }
});
